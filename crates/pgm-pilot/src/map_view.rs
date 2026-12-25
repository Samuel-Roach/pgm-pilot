//! The 2D map: the world seen from above, with the XML's regions drawn on
//! top. Pans and zooms like an online map: two-finger scroll or drag to pan,
//! pinch or mouse wheel to zoom. View modes switch what the ground shows.
//!
//! The ground is drawn on the CPU into one image the size of the view, with
//! crisp block edges at any zoom. The 3D view will replace this with wgpu.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Corners, ElementId, Entity, EventEmitter, GlobalElementId, Hsla, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent,
    SharedString, Style, TextRun, Window, div, fill, point, prelude::*, px, relative, size,
};
use pgm_world::ChunkFormat;
use pgm_world::topdown::TopDown;
use pgm_xml::NodeId;
use pgm_xml::model::{MapShape, Role, Shape};

use crate::theme::{self, color, rgb3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewMode {
    Surface,
    Height,
    Chunks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Prune,
}

pub enum MapEvent {
    /// A shape was clicked (or the empty map, `None`).
    Selected(Option<NodeId>),
    /// The chunks to keep changed.
    PruneChanged,
}

struct Drag {
    last: Point<Pixels>,
    moved: bool,
    pan: bool,
    /// In prune mode: whether this drag keeps or removes chunks.
    paint: Option<bool>,
    /// In prune mode with the lasso: the loop drawn so far, in world blocks.
    lasso: Option<(Vec<(f64, f64)>, LassoMode)>,
}

/// What a finished lasso does, as in an image editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LassoMode {
    /// Keep only the chunks inside.
    Replace,
    /// ⇧: keep the chunks inside as well.
    Add,
    /// ⌥: delete the chunks inside.
    Subtract,
}

/// Whether a point is inside a closed loop (even-odd rule).
fn inside(poly: &[(f64, f64)], (x, z): (f64, f64)) -> bool {
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let ((xi, zi), (xj, zj)) = (poly[i], poly[j]);
        if (zi > z) != (zj > z) && x < (xj - xi) * (z - zi) / (zj - zi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The chunks whose centres a loop encloses, among `chunks`.
pub fn chunks_in_loop<'a>(poly: &[(f64, f64)], chunks: impl Iterator<Item = &'a (i32, i32)>) -> HashSet<(i32, i32)> {
    if poly.len() < 3 {
        return HashSet::new();
    }
    chunks.filter(|&&(x, z)| inside(poly, (x as f64 * 16. + 8., z as f64 * 16. + 8.))).copied().collect()
}

#[derive(PartialEq, Clone, Copy)]
struct CacheKey {
    center: (u64, u64),
    zoom: u64,
    size: (u32, u32),
    mode: ViewMode,
    tool: Tool,
    prune_gen: u64,
}

pub struct MapView {
    pub top: Arc<TopDown>,
    /// Region labels: (shown at all, only the selected one), as in the 3D view.
    pub labels: (bool, bool),
    center: (f64, f64),
    /// Screen pixels per block.
    zoom: f64,
    pub mode: ViewMode,
    pub tool: Tool,
    /// In prune mode: draw loops instead of painting chunks.
    pub lasso: bool,
    shapes: Vec<MapShape>,
    team_colors: HashMap<String, [u8; 3]>,
    pub selected: Option<NodeId>,
    pub keep: HashSet<(i32, i32)>,
    prune_gen: u64,
    hover: Option<(f64, f64)>,
    drag: Option<Drag>,
    bounds: Option<Bounds<Pixels>>,
    cache: Option<(CacheKey, Arc<RenderImage>)>,
    fitted: bool,
}

impl EventEmitter<MapEvent> for MapView {}

const MIN_ZOOM: f64 = 0.25;
const MAX_ZOOM: f64 = 48.;

fn role_color(role: Role) -> [u8; 3] {
    match role {
        Role::Spawn => [91, 155, 255],
        Role::ObserverSpawn => [230, 230, 230],
        Role::Objective => [242, 198, 109],
        Role::Protection => [195, 166, 255],
        Role::KitArea => [120, 200, 160],
        Role::Other => [170, 176, 186],
    }
}

impl MapView {
    pub fn new(top: Arc<TopDown>) -> Self {
        let keep = top.chunks.keys().copied().collect();
        MapView {
            top,
            center: (0., 0.),
            zoom: 2.,
            mode: ViewMode::Surface,
            tool: Tool::Select,
            lasso: false,
            labels: (true, false),
            shapes: Vec::new(),
            team_colors: HashMap::new(),
            selected: None,
            keep,
            prune_gen: 0,
            hover: None,
            drag: None,
            bounds: None,
            cache: None,
            fitted: false,
        }
    }

    pub fn set_overlay(&mut self, shapes: Vec<MapShape>, team_colors: HashMap<String, [u8; 3]>, cx: &mut Context<Self>) {
        self.shapes = shapes;
        self.team_colors = team_colors;
        cx.notify();
    }

    fn shape_color(&self, s: &MapShape) -> [u8; 3] {
        s.colour_team().and_then(|t| self.team_colors.get(t)).copied().unwrap_or_else(|| role_color(s.role))
    }

    /// Centres the view on a shape (keeps the zoom unless the shape would not fit).
    pub fn center_on(&mut self, element: NodeId, cx: &mut Context<Self>) {
        let Some(s) = self.shapes.iter().find(|s| s.element == element) else { return };
        let (a, b, c, d) = s.shape.footprint();
        if ![a, b, c, d].iter().all(|v| v.is_finite()) {
            return;
        }
        self.center = ((a + c) / 2., (b + d) / 2.);
        if let Some(bounds) = self.bounds {
            let fit = (f64::from(f32::from(bounds.size.width)) / (c - a + 8.)).min(f64::from(f32::from(bounds.size.height)) / (d - b + 8.));
            if fit < self.zoom {
                self.zoom = fit.clamp(MIN_ZOOM, MAX_ZOOM);
            }
        }
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        cx.notify();
    }

    // --- Pruning -----------------------------------------------------------

    fn prune_changed(&mut self, cx: &mut Context<Self>) {
        self.prune_gen += 1;
        cx.emit(MapEvent::PruneChanged);
        cx.notify();
    }

    pub fn invert(&mut self, cx: &mut Context<Self>) {
        self.keep = self.top.chunks.keys().filter(|k| !self.keep.contains(k)).copied().collect();
        self.prune_changed(cx);
    }

    pub fn keep_all(&mut self, cx: &mut Context<Self>) {
        self.keep = self.top.chunks.keys().copied().collect();
        self.prune_changed(cx);
    }

    pub fn remove_empty(&mut self, cx: &mut Context<Self>) {
        let top = self.top.clone();
        self.keep.retain(|k| top.chunks.get(k).is_some_and(|c| c.non_air > 0));
        self.prune_changed(cx);
    }

    /// Keeps only chunks within `margin` chunks of any finite region in the XML.
    pub fn keep_near_regions(&mut self, margin: i32, cx: &mut Context<Self>) -> bool {
        let mut near = HashSet::new();
        for s in &self.shapes {
            let (a, b, c, d) = s.shape.footprint();
            if ![a, b, c, d].iter().all(|v| v.is_finite()) || matches!(s.role, Role::ObserverSpawn) {
                continue;
            }
            let (x0, z0) = ((a.floor() as i32).div_euclid(16) - margin, (b.floor() as i32).div_euclid(16) - margin);
            let (x1, z1) = ((c.floor() as i32).div_euclid(16) + margin, (d.floor() as i32).div_euclid(16) + margin);
            for x in x0..=x1 {
                for z in z0..=z1 {
                    near.insert((x, z));
                }
            }
        }
        if near.is_empty() {
            return false;
        }
        self.keep.retain(|k| near.contains(k));
        self.prune_changed(cx);
        true
    }

    // --- Coordinates -------------------------------------------------------

    fn to_world(&self, bounds: Bounds<Pixels>, p: Point<Pixels>) -> (f64, f64) {
        let mid = bounds.center();
        (
            self.center.0 + f64::from(f32::from(p.x - mid.x)) / self.zoom,
            self.center.1 + f64::from(f32::from(p.y - mid.y)) / self.zoom,
        )
    }

    fn to_screen(&self, bounds: Bounds<Pixels>, x: f64, z: f64) -> Point<Pixels> {
        let mid = bounds.center();
        point(mid.x + px(((x - self.center.0) * self.zoom) as f32), mid.y + px(((z - self.center.1) * self.zoom) as f32))
    }

    fn zoom_about(&mut self, p: Point<Pixels>, factor: f64) {
        let Some(bounds) = self.bounds else { return };
        let (wx, wz) = self.to_world(bounds, p);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let mid = bounds.center();
        self.center = (wx - f64::from(f32::from(p.x - mid.x)) / self.zoom, wz - f64::from(f32::from(p.y - mid.y)) / self.zoom);
    }

    pub fn zoom_by(&mut self, factor: f64, cx: &mut Context<Self>) {
        if let Some(b) = self.bounds {
            self.zoom_about(b.center(), factor);
            cx.notify();
        }
    }

    fn fit(&mut self, bounds: Bounds<Pixels>) {
        let Some((x0, z0, x1, z1)) = self.top.chunk_bounds() else { return };
        let (w, d) = (((x1 - x0 + 1) * 16) as f64, ((z1 - z0 + 1) * 16) as f64);
        self.center = (x0 as f64 * 16. + w / 2., z0 as f64 * 16. + d / 2.);
        let fit = (f64::from(f32::from(bounds.size.width)) / w).min(f64::from(f32::from(bounds.size.height)) / d) * 0.9;
        self.zoom = fit.clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn fit_world(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = self.bounds {
            self.fit(b);
            cx.notify();
        }
    }

    fn hit_test(&self, bounds: Bounds<Pixels>, p: Point<Pixels>) -> Option<NodeId> {
        let (wx, wz) = self.to_world(bounds, p);
        // Points first, within a few pixels.
        let near_point = self
            .shapes
            .iter()
            .filter_map(|s| match s.shape {
                Shape::Point(q) if q[0].is_finite() && q[2].is_finite() => {
                    let sp = self.to_screen(bounds, q[0], q[2]);
                    let d = f32::from(sp.x - p.x).hypot(f32::from(sp.y - p.y));
                    (d < 8.).then_some((d, s.element))
                }
                _ => None,
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, el)) = near_point {
            return Some(el);
        }
        self.shapes
            .iter()
            .filter(|s| !matches!(s.shape, Shape::Point(_)))
            .filter(|s| {
                let (a, b, c, d) = s.shape.footprint();
                [a, b, c, d].iter().all(|v| v.is_finite()) && s.shape.contains_xz(wx, wz)
            })
            .min_by(|x, y| {
                let area = |s: &MapShape| {
                    let (a, b, c, d) = s.shape.footprint();
                    (c - a) * (d - b)
                };
                area(x).total_cmp(&area(y))
            })
            .map(|s| s.element)
    }

    fn chunk_at(&self, bounds: Bounds<Pixels>, p: Point<Pixels>) -> (i32, i32) {
        let (wx, wz) = self.to_world(bounds, p);
        ((wx.floor() as i32).div_euclid(16), (wz.floor() as i32).div_euclid(16))
    }

    fn paint_chunk(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(bounds), Some(Drag { paint: Some(keep), .. })) = (self.bounds, &self.drag) else { return };
        let keep = *keep;
        let c = self.chunk_at(bounds, p);
        if !self.top.chunks.contains_key(&c) {
            return;
        }
        let changed = if keep { self.keep.insert(c) } else { self.keep.remove(&c) };
        if changed {
            self.prune_changed(cx);
        }
    }

    // --- Input -------------------------------------------------------------

    fn on_down(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let pan = e.button != MouseButton::Left || self.tool == Tool::Select;
        if !pan && self.lasso {
            let mode = if e.modifiers.alt { LassoMode::Subtract } else if e.modifiers.shift { LassoMode::Add } else { LassoMode::Replace };
            let start = self.bounds.map(|b| vec![self.to_world(b, e.position)]).unwrap_or_default();
            self.drag = Some(Drag { last: e.position, moved: false, pan, paint: None, lasso: Some((start, mode)) });
            return;
        }
        let paint = (!pan).then(|| self.bounds.map(|b| !self.keep.contains(&self.chunk_at(b, e.position)))).flatten();
        self.drag = Some(Drag { last: e.position, moved: false, pan, paint, lasso: None });
        if paint.is_some() {
            self.paint_chunk(e.position, cx);
        }
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = self.bounds {
            self.hover = Some(self.to_world(b, e.position));
        }
        if e.pressed_button.is_none() {
            self.drag = None;
        }
        let zoom = self.zoom;
        let world = self.bounds.map(|b| self.to_world(b, e.position));
        if let Some(Drag { lasso: Some((points, _)), last, moved, .. }) = &mut self.drag {
            let delta = e.position - *last;
            if let (Some(w), true) = (world, f32::from(delta.x).abs() + f32::from(delta.y).abs() > 3.) {
                points.push(w);
                *last = e.position;
                *moved = true;
            }
            return cx.notify();
        }
        if let Some(drag) = &mut self.drag {
            let delta = e.position - drag.last;
            if f32::from(delta.x).abs() + f32::from(delta.y).abs() > 2. || drag.moved {
                drag.moved = true;
                drag.last = e.position;
                if drag.pan {
                    self.center.0 -= f64::from(f32::from(delta.x)) / zoom;
                    self.center.1 -= f64::from(f32::from(delta.y)) / zoom;
                } else {
                    self.paint_chunk(e.position, cx);
                }
            }
        }
        cx.notify();
    }

    fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.take() {
            if let Some((points, mode)) = drag.lasso {
                let inside = chunks_in_loop(&points, self.top.chunks.keys());
                match mode {
                    LassoMode::Replace if points.len() >= 3 => self.keep = inside,
                    LassoMode::Add => self.keep.extend(inside),
                    LassoMode::Subtract => self.keep.retain(|c| !inside.contains(c)),
                    LassoMode::Replace => return cx.notify(),
                }
                return self.prune_changed(cx);
            }
            if !drag.moved && e.button == MouseButton::Left && self.tool == Tool::Select {
                if let Some(b) = self.bounds {
                    self.selected = self.hit_test(b, e.position);
                    cx.emit(MapEvent::Selected(self.selected));
                    cx.notify();
                }
            }
        }
    }

    fn on_scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        match e.delta {
            // Trackpads pan, like an online map.
            ScrollDelta::Pixels(d) if !e.modifiers.platform && !e.modifiers.control => {
                self.center.0 -= f64::from(f32::from(d.x)) / self.zoom;
                self.center.1 -= f64::from(f32::from(d.y)) / self.zoom;
            }
            ScrollDelta::Pixels(d) => self.zoom_about(e.position, 1.01f64.powf(f64::from(f32::from(d.y)))),
            ScrollDelta::Lines(d) => self.zoom_about(e.position, 1.2f64.powf(d.y as f64)),
        }
        cx.notify();
    }

    fn on_pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_about(e.position, 1. + e.delta as f64);
        cx.notify();
    }

    // --- Ground image ------------------------------------------------------

    fn ground_rgba(&self, w: usize, h: usize, scale: f64) -> Vec<u8> {
        let top = &*self.top;
        let mut out = vec![0u8; w * h * 4];
        let px_to_block = |p: usize, half: f64, c: f64| (c + ((p as f64 + 0.5) / scale - half) / self.zoom).floor() as i64;
        let xs: Vec<i64> = (0..w).map(|p| px_to_block(p, w as f64 / scale / 2., self.center.0)).collect();
        let (lo, hi) = (top.min_y as f32, (top.max_y as f32).max(top.min_y as f32 + 1.));
        let ramp = |t: f32| -> [f32; 3] {
            let stops = [[24., 44., 98.], [36., 140., 96.], [214., 196., 84.], [250., 250., 250.]];
            let t = t.clamp(0., 1.) * 3.;
            let i = (t.floor() as usize).min(2);
            let f = t - i as f32;
            [0, 1, 2].map(|k| stops[i][k] + (stops[i + 1][k] - stops[i][k]) * f)
        };
        let column = |x: i64, z: i64| top.column(x as i32, z as i32);
        for py in 0..h {
            let z = px_to_block(py, h as f64 / scale / 2., self.center.1);
            let row = &mut out[py * w * 4..(py + 1) * w * 4];
            let mut last: Option<(i64, [u8; 4])> = None;
            for (pxi, &x) in xs.iter().enumerate() {
                if let Some((lx, c)) = last {
                    if lx == x {
                        row[pxi * 4..pxi * 4 + 4].copy_from_slice(&c);
                        continue;
                    }
                }
                let chunk = ((x as i32).div_euclid(16), (z as i32).div_euclid(16));
                let info = top.chunks.get(&chunk);
                let mut rgb: [f32; 3] = match (info, column(x, z)) {
                    (None, _) => [12., 13., 16.],
                    (Some(_), None) => [22., 24., 30.],
                    (Some(_), Some(c)) => match self.mode {
                        ViewMode::Height => ramp((c.y as f32 - lo) / (hi - lo)),
                        _ => {
                            let base = top.colors[c.block as usize];
                            let shade = match column(x, z - 1) {
                                Some(n) if n.y < c.y => 1.12,
                                Some(n) if n.y > c.y => 0.80,
                                _ => 1.0,
                            };
                            base.map(|v| v as f32 * shade)
                        }
                    },
                };
                if let Some(info) = info {
                    if self.mode == ViewMode::Chunks {
                        let tint: [f32; 3] = match (info.non_air, info.format) {
                            (0, _) => [200., 60., 60.],
                            (_, ChunkFormat::Pre13) => [80., 140., 255.],
                            (_, ChunkFormat::Pre18) => [190., 120., 255.],
                            (_, ChunkFormat::Current) => [90., 220., 140.],
                        };
                        let grey = (rgb[0] + rgb[1] + rgb[2]) / 3.;
                        rgb = [0, 1, 2].map(|k| grey * 0.55 + tint[k] * 0.45);
                    }
                    if self.tool == Tool::Prune && !self.keep.contains(&chunk) {
                        rgb = [rgb[0] * 0.30 + 60., rgb[1] * 0.22, rgb[2] * 0.22];
                    }
                }
                let c = [rgb[2].min(255.) as u8, rgb[1].min(255.) as u8, rgb[0].min(255.) as u8, 255];
                row[pxi * 4..pxi * 4 + 4].copy_from_slice(&c);
                last = Some((x, c));
            }
        }
        out
    }

    fn image_for(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Option<Arc<RenderImage>> {
        let scale = window.scale_factor() as f64;
        let w = (f64::from(f32::from(bounds.size.width)) * scale).round().max(1.) as u32;
        let h = (f64::from(f32::from(bounds.size.height)) * scale).round().max(1.) as u32;
        let key = CacheKey {
            center: (self.center.0.to_bits(), self.center.1.to_bits()),
            zoom: self.zoom.to_bits(),
            size: (w, h),
            mode: self.mode,
            tool: self.tool,
            prune_gen: self.prune_gen,
        };
        if let Some((k, img)) = &self.cache {
            if *k == key {
                return Some(img.clone());
            }
        }
        let rgba = self.ground_rgba(w as usize, h as usize, scale);
        let buffer = image::RgbaImage::from_raw(w, h, rgba)?;
        let img = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        if let Some((_, old)) = self.cache.replace((key, img.clone())) {
            let _ = window.drop_image(old);
        }
        Some(img)
    }
}

impl MapView {
    /// Lasso (draw a loop) or brush (flip chunks under the pointer).
    pub fn set_lasso(&mut self, on: bool, cx: &mut Context<Self>) {
        self.lasso = on;
        cx.notify();
    }
}

impl Render for MapView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hover = self.hover.map(|(x, z)| {
            let (bx, bz) = (x.floor() as i32, z.floor() as i32);
            let block = self.top.column(bx, bz).map(|c| format!(" · {} at y {}", self.top.block_name(c), c.y)).unwrap_or_default();
            format!("x {bx}, z {bz} · chunk {}, {}{block}", bx.div_euclid(16), bz.div_euclid(16))
        });
        let chip = |d: gpui::Div| d.bg(gpui::rgba(0x16191fe6)).border_1().border_color(color(theme::BORDER)).rounded(px(8.)).p(px(3.));
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(color(0x0c0d10))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .child(MapElement { view: cx.entity() })
            .child(
                chip(div().absolute().right(px(12.)).bottom(px(12.)).flex().gap(px(2.)))
                    .child(theme::icon_button("zoom-out", "minus").tooltip(|_, cx| cx.new(|_| crate::viewport::Tooltip("Zoom out".into())).into()).on_click(cx.listener(|this, _, _, cx| this.zoom_by(1. / 1.5, cx))))
                    .child(theme::icon_button("zoom-fit", "zoom-fit").tooltip(|_, cx| cx.new(|_| crate::viewport::Tooltip("Fit the world".into())).into()).on_click(cx.listener(|this, _, _, cx| this.fit_world(cx))))
                    .child(theme::icon_button("zoom-in", "plus").tooltip(|_, cx| cx.new(|_| crate::viewport::Tooltip("Zoom in".into())).into()).on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.5, cx)))),
            )
            .when_some(hover, |d, text| {
                d.child(
                    chip(div().absolute().left(px(if self.tool == Tool::Prune { 16. } else { 100. })).bottom(px(12.)).px(px(10.)).py(px(5.)))
                        .text_size(px(11.))
                        .text_color(color(theme::MUTED))
                        .font_family(crate::theme::MONO)
                        .child(text),
                )
            })
    }
}

struct MapElement {
    view: Entity<MapView>,
}

struct Overlay {
    image: Option<Arc<RenderImage>>,
    quads: Vec<gpui::PaintQuad>,
    labels: Vec<(Point<Pixels>, gpui::ShapedLine)>,
    /// The lasso being drawn: its fill and its outline.
    lasso: Option<(gpui::Path, gpui::Path, bool)>,
}

impl Element for MapElement {
    type RequestLayoutState = ();
    type PrepaintState = Overlay;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Overlay {
        self.view.update(cx, |view, _| {
            view.bounds = Some(bounds);
            if !view.fitted {
                view.fit(bounds);
                view.fitted = true;
            }
        });
        let image = self.view.update(cx, |view, _| view.image_for(bounds, window));
        let view = self.view.read(cx);
        let mut quads = Vec::new();
        let mut labels = Vec::new();

        // Chunk grid in chunk and prune views, once chunks are big enough to see.
        if (view.mode == ViewMode::Chunks || view.tool == Tool::Prune) && view.zoom * 16. >= 10. {
            let (wx0, wz0) = view.to_world(bounds, bounds.origin);
            let (wx1, wz1) = view.to_world(bounds, bounds.bottom_right());
            let line = gpui::rgba(0xffffff22);
            for cx_ in ((wx0 / 16.).floor() as i32)..=((wx1 / 16.).ceil() as i32) {
                let p = view.to_screen(bounds, cx_ as f64 * 16., 0.);
                quads.push(fill(Bounds::new(point(p.x, bounds.top()), size(px(1.), bounds.size.height)), line));
            }
            for cz_ in ((wz0 / 16.).floor() as i32)..=((wz1 / 16.).ceil() as i32) {
                let p = view.to_screen(bounds, 0., cz_ as f64 * 16.);
                quads.push(fill(Bounds::new(point(bounds.left(), p.y), size(bounds.size.width, px(1.))), line));
            }
        }

        // Regions, biggest first so small ones stay clickable on top.
        if view.tool == Tool::Select {
            let mut order: Vec<&MapShape> = view.shapes.iter().collect();
            let area = |s: &MapShape| {
                let (a, b, c, d) = s.shape.footprint();
                (c - a) * (d - b)
            };
            order.sort_by(|x, y| area(y).total_cmp(&area(x)));
            let label_font = gpui::font(crate::theme::MONO);
            for s in order {
                let (a, b, c, d) = s.shape.footprint();
                if ![a, b, c, d].iter().all(|v| v.is_finite()) {
                    continue;
                }
                let selected = view.selected == Some(s.element);
                let col = view.shape_color(s);
                let p0 = view.to_screen(bounds, a, b);
                let p1 = view.to_screen(bounds, c, d);
                let is_point = matches!(s.shape, Shape::Point(_));
                let rect = if is_point {
                    let r = if selected { px(7.) } else { px(5.) };
                    Bounds::from_corners(point(p0.x - r, p0.y - r), point(p0.x + r, p0.y + r))
                } else {
                    Bounds::from_corners(p0, point(p1.x.max(p0.x + px(2.)), p1.y.max(p0.y + px(2.))))
                };
                if !rect.intersects(&bounds) {
                    continue;
                }
                let fill_alpha = match s.role {
                    _ if selected => 0.35,
                    Role::Objective => 0.28,
                    Role::Spawn | Role::ObserverSpawn => 0.22,
                    Role::Protection | Role::KitArea | Role::Other => 0.08,
                };
                let radius = if is_point || s.shape.is_round() { rect.size.width / 2. } else { px(2.) };
                let border: Hsla = if selected { color(theme::INK) } else { rgb3(col, 0.9) };
                quads.push(
                    gpui::quad(rect, radius, rgb3(col, if is_point { 0.95 } else { fill_alpha }), if selected { px(2.5) } else { px(1.5) }, border, Default::default()),
                );
                let wide = f32::from(rect.size.width) > 70.;
                if view.labels.0 && (selected || (wide && !is_point && !view.labels.1)) {
                    let name = s.id.clone().unwrap_or_else(|| s.kind.clone());
                    let text: SharedString = name.into();
                    let run = TextRun { len: text.len(), font: label_font.clone(), color: color(theme::INK), background_color: None, underline: None, strikethrough: None };
                    let shaped = window.text_system().shape_line(text, px(11.), &[run], None);
                    let at = point(rect.left() + px(4.), rect.top() - px(17.));
                    quads.push(fill(Bounds::new(point(at.x - px(3.), at.y), size(shaped.width + px(6.), px(16.))), gpui::rgba(0x000000aa)));
                    labels.push((at, shaped));
                }
            }
        }
        // The lasso being drawn, closed back to its start.
        let lasso = view.drag.as_ref().and_then(|d| d.lasso.as_ref()).filter(|(p, _)| p.len() >= 2).and_then(|(points, mode)| {
            let screen: Vec<Point<Pixels>> = points.iter().map(|&(x, z)| view.to_screen(bounds, x, z)).collect();
            let mut fill = gpui::PathBuilder::fill();
            let mut line = gpui::PathBuilder::stroke(px(1.5));
            fill.move_to(screen[0]);
            line.move_to(screen[0]);
            for &p in &screen[1..] {
                fill.line_to(p);
                line.line_to(p);
            }
            fill.close();
            line.close();
            Some((fill.build().ok()?, line.build().ok()?, *mode == LassoMode::Subtract))
        });
        Overlay { image, quads, labels, lasso }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), o: &mut Overlay, window: &mut Window, cx: &mut App) {
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(img) = o.image.take() {
                let _ = window.paint_image(bounds, bounds, Corners::default(), img, 0, false);
            }
            for q in o.quads.drain(..) {
                window.paint_quad(q);
            }
            for (at, line) in &o.labels {
                let _ = line.paint(*at, px(16.), gpui::TextAlign::Left, None, window, cx);
            }
            if let Some((fill, line, removing)) = o.lasso.take() {
                let c = if removing { theme::ERR } else { theme::ACCENT };
                window.paint_path(fill, theme::alpha(c, 0.14));
                window.paint_path(line, color(c));
            }
        });
    }
}

#[cfg(test)]
mod lasso_tests {
    use super::*;

    #[test]
    fn a_loop_takes_the_chunks_whose_middles_it_holds() {
        let chunks: Vec<(i32, i32)> = (-2..3).flat_map(|x| (-2..3).map(move |z| (x, z))).collect();
        // A square from block 0 to 32 holds chunks (0,0), (1,0), (0,1), (1,1).
        let square = [(0., 0.), (32., 0.), (32., 32.), (0., 32.)];
        let got = chunks_in_loop(&square, chunks.iter());
        assert_eq!(got, HashSet::from([(0, 0), (1, 0), (0, 1), (1, 1)]));
        // A triangle over the top-left half leaves out (1,1).
        let tri = [(0., 0.), (40., 0.), (0., 40.)];
        assert_eq!(chunks_in_loop(&tri, chunks.iter()), HashSet::from([(0, 0), (1, 0), (0, 1)]));
        // Too few points to make a loop.
        assert!(chunks_in_loop(&[(0., 0.), (32., 32.)], chunks.iter()).is_empty());
    }
}
