//! The 3D view: the world's blocks, the XML's regions as translucent shapes,
//! and tools to draw new regions and reshape existing ones with handles.
//!
//! Drawing: pick a tool, press on a block and drag out the footprint, release,
//! then move the mouse to set the height and click to place it. Every change
//! is sent to the workspace as an event and lands in the XML.

pub mod camera;
pub mod gpu;
pub mod mesh;
pub mod pick;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use glam::{IVec3, Vec2, Vec3};
use gpui::{
    App, Bounds, Context, Corners, ElementId, Entity, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, PinchEvent, Pixels, Point, RenderImage, ScrollDelta,
    ScrollEvent, SharedString, Style, TextRun, Window, canvas, div, point, prelude::*, px, relative, size,
};
use pgm_world::voxels::Voxels;
use pgm_xml::NodeId;
use pgm_xml::model::{MapShape, Role, Shape};

use crate::icons::icon;
use crate::motion;
use crate::theme::{self, color, mono, rgb3};
use camera::{Camera, Preset};
use gpu::{Gpu, Uniforms};
use mesh::{TerrainMesh, Vertex, push_shape, shape_box};
use pick::{Hit, pick_block, ray_box, ray_plane_facing, ray_plane_y};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrawTool {
    Select,
    Cuboid,
    Rectangle,
    Cylinder,
    Circle,
    Sphere,
    Block,
    Point,
}

impl DrawTool {
    /// The shapes offered in the toolbar's dropdown.
    pub const SHAPES: [DrawTool; 7] = [DrawTool::Cuboid, DrawTool::Rectangle, DrawTool::Cylinder, DrawTool::Circle, DrawTool::Sphere, DrawTool::Block, DrawTool::Point];

    pub fn name(self) -> &'static str {
        match self {
            DrawTool::Select => "Select",
            DrawTool::Cuboid => "Cuboid",
            DrawTool::Rectangle => "Rectangle",
            DrawTool::Cylinder => "Cylinder",
            DrawTool::Circle => "Circle",
            DrawTool::Sphere => "Sphere",
            DrawTool::Block => "Block",
            DrawTool::Point => "Point",
        }
    }

    /// Its keyboard shortcut.
    pub fn key(self) -> &'static str {
        match self {
            DrawTool::Select => "V",
            DrawTool::Cuboid => "B",
            DrawTool::Rectangle => "R",
            DrawTool::Cylinder => "C",
            DrawTool::Circle => "O",
            DrawTool::Sphere => "S",
            DrawTool::Block => "K",
            DrawTool::Point => "P",
        }
    }

    /// What it draws, for its tooltip.
    pub fn about(self) -> &'static str {
        match self {
            DrawTool::Select => "Select and reshape regions",
            DrawTool::Cuboid => "A box: drag the footprint, then raise the top",
            DrawTool::Rectangle => "A footprint from bedrock to the sky",
            DrawTool::Cylinder => "Drag the radius, then raise the top",
            DrawTool::Circle => "A round footprint from bedrock to the sky",
            DrawTool::Sphere => "Drag the radius",
            DrawTool::Block => "One block, e.g. a wool monument",
            DrawTool::Point => "An exact spot, e.g. a spawn point",
        }
    }

    pub fn label(self) -> String {
        format!("{} ({})", self.name(), self.key())
    }

    pub fn icon(self) -> &'static str {
        match self {
            DrawTool::Select => "select",
            DrawTool::Cuboid => "cuboid",
            DrawTool::Rectangle => "rectangle",
            DrawTool::Cylinder => "cylinder",
            DrawTool::Circle => "circle",
            DrawTool::Sphere => "sphere",
            DrawTool::Block => "block",
            DrawTool::Point => "point",
        }
    }

    /// Placed with a single click rather than a drag.
    fn single_click(self) -> bool {
        matches!(self, DrawTool::Point | DrawTool::Block)
    }

    /// Placed when the drag ends, with no height step.
    fn flat(self) -> bool {
        matches!(self, DrawTool::Sphere | DrawTool::Rectangle | DrawTool::Circle)
    }
}

/// How blocks are coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Look {
    Render,
    Schematic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Layers {
    pub regions: bool,
    pub labels: bool,
    /// Label only the selected region.
    pub labels_selected: bool,
    pub spawns: bool,
    pub grid: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Layers { regions: true, labels: true, labels_selected: false, spawns: true, grid: false }
    }
}

pub enum ViewportEvent {
    Selected(Option<NodeId>),
    /// A new region was drawn.
    Create(Shape),
    /// A handle moved a region. `first` is true for the first change of a drag, so it can start one undo step.
    Reshape { element: NodeId, shape: Shape, first: bool },
    Delete(NodeId),
    /// The view's own controls changed its layers.
    LayersChanged,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    /// A cuboid corner; bit 0: max x, bit 1: max y, bit 2: max z.
    Corner(u8),
    Center,
    Radius,
    /// The top of a cylinder, or the top face of a cuboid: always moves up and down.
    Height,
    /// The bottom face of a cuboid: always moves up and down.
    Bottom,
}

enum Drag {
    Camera { last: Point<Pixels>, start: Point<Pixels>, moved: bool, pan: bool },
    Footprint,
    Handle { element: NodeId, handle: Handle, start: Shape, grab: Vec3, first: bool },
    Slice,
}

/// A region being drawn: the footprint from `anchor` to `current` (cells),
/// then a height (`top`, exclusive) once the mouse is released.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Draft {
    tool: DrawTool,
    anchor: IVec3,
    current: IVec3,
    top: Option<i32>,
}

impl Draft {
    fn radius(&self) -> f64 {
        let d = (self.current - self.anchor).as_vec3();
        ((Vec2::new(d.x, d.z).length() as f64 + 0.5) * 2.).round() / 2.
    }

    fn shape(&self) -> Shape {
        let (a, c) = (self.anchor, self.current);
        let top = self.top.unwrap_or(a.y + 1).max(a.y + 1);
        match self.tool {
            DrawTool::Cylinder => Shape::Cylinder { base: [a.x as f64 + 0.5, a.y as f64, a.z as f64 + 0.5], radius: self.radius().max(0.5), height: (top - a.y) as f64 },
            DrawTool::Sphere => Shape::Sphere { origin: [a.x as f64 + 0.5, a.y as f64 + 0.5, a.z as f64 + 0.5], radius: self.radius().max(0.5) },
            DrawTool::Point => Shape::Point([a.x as f64 + 0.5, a.y as f64, a.z as f64 + 0.5]),
            DrawTool::Block => Shape::Block([a.x as f64, a.y as f64, a.z as f64]),
            DrawTool::Rectangle => Shape::Rectangle { min: [a.x.min(c.x) as f64, a.z.min(c.z) as f64], max: [(a.x.max(c.x) + 1) as f64, (a.z.max(c.z) + 1) as f64] },
            DrawTool::Circle => Shape::Circle { center: [a.x as f64 + 0.5, a.z as f64 + 0.5], radius: self.radius().max(0.5) },
            _ => Shape::Cuboid {
                min: [a.x.min(c.x) as f64, a.y as f64, a.z.min(c.z) as f64],
                max: [(a.x.max(c.x) + 1) as f64, top as f64, (a.z.max(c.z) + 1) as f64],
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct FrameKey {
    camera: [u32; 6],
    size: (u32, u32),
    scene: u64,
}

pub fn role_color(role: Role) -> [u8; 3] {
    match role {
        Role::Spawn => [91, 155, 255],
        Role::ObserverSpawn => [230, 230, 230],
        Role::Objective => [242, 165, 74],
        Role::Protection => [195, 166, 255],
        Role::Other => [138, 145, 156],
    }
}

pub fn shape_color(s: &MapShape, team_colors: &HashMap<String, [u8; 3]>) -> [u8; 3] {
    s.team.as_ref().and_then(|t| team_colors.get(t)).copied().unwrap_or_else(|| role_color(s.role))
}

pub struct Viewport {
    /// The shape the toolbar offers when Select is active.
    last_shape: DrawTool,
    shape_menu: bool,
    voxels: Arc<Voxels>,
    gpu: Option<Result<Gpu, String>>,
    mesh: Option<TerrainMesh>,
    pub camera: Camera,
    pub preset: Preset,
    pub tool: DrawTool,
    pub look: Look,
    pub layers: Layers,
    pub slice_max: i32,
    pub y_range: (i32, i32),
    shapes: Vec<MapShape>,
    team_colors: HashMap<String, [u8; 3]>,
    pub selected: Option<NodeId>,
    drag: Option<Drag>,
    draft: Option<Draft>,
    hover: Option<Hit>,
    mouse: Option<Point<Pixels>>,
    bounds: Option<Bounds<Pixels>>,
    cache: Option<(FrameKey, Arc<RenderImage>)>,
    scene: u64,
    pub frame_ms: f32,
    pub mesh_faces: usize,
    pub focus: FocusHandle,
    fitted: bool,
    status: Option<String>,
    slider: Rc<Cell<Option<Bounds<Pixels>>>>,
    limit: (Vec3, Vec3),
}

impl EventEmitter<ViewportEvent> for Viewport {}

impl Focusable for Viewport {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Viewport {
    pub fn new(voxels: Arc<Voxels>, mesh: TerrainMesh, cx: &mut Context<Self>) -> Self {
        let y_range = voxels.used_y_range().unwrap_or((0, 64));
        let (x0, z0, x1, z1) = voxels.bounds().unwrap_or((0, 0, 16, 16));
        let limit = (Vec3::new(x0 as f32 - 16., y_range.0 as f32 - 4., z0 as f32 - 16.), Vec3::new(x1 as f32 + 16., y_range.1 as f32 + 12., z1 as f32 + 16.));
        Viewport {
            voxels,
            gpu: None,
            mesh_faces: (mesh.indices.len() + mesh.translucent.len()) / 6,
            mesh: Some(mesh),
            camera: Camera::new(),
            preset: Preset::Free,
            tool: DrawTool::Select,
            last_shape: DrawTool::Cuboid,
            shape_menu: false,
            look: Look::Render,
            layers: Layers::default(),
            slice_max: y_range.1,
            y_range,
            shapes: Vec::new(),
            team_colors: HashMap::new(),
            selected: None,
            drag: None,
            draft: None,
            hover: None,
            mouse: None,
            bounds: None,
            cache: None,
            scene: 0,
            frame_ms: 0.,
            focus: cx.focus_handle(),
            fitted: false,
            status: None,
            slider: Rc::new(Cell::new(None)),
            limit,
        }
    }

    /// The current shape of an element, as last parsed.
    pub fn shape_of(&self, el: NodeId) -> Option<Shape> {
        self.shapes.iter().find(|s| s.element == el).map(|s| s.shape)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.scene += 1;
        cx.notify();
    }

    pub fn set_overlay(&mut self, shapes: Vec<MapShape>, team_colors: HashMap<String, [u8; 3]>, selected: Option<NodeId>, cx: &mut Context<Self>) {
        self.shapes = shapes;
        self.team_colors = team_colors;
        self.selected = selected;
        self.changed(cx);
    }

    pub fn set_tool(&mut self, tool: DrawTool, cx: &mut Context<Self>) {
        self.tool = tool;
        if tool != DrawTool::Select {
            self.last_shape = tool;
        }
        self.draft = None;
        self.status = None;
        self.changed(cx);
    }

    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        self.look = look;
        self.changed(cx);
    }

    /// 0: every label, 1: only the selected region's, 2: none.
    fn label_mode(&self) -> usize {
        if !self.layers.labels { 2 } else if self.layers.labels_selected { 1 } else { 0 }
    }

    pub fn cycle_labels(&mut self, cx: &mut Context<Self>) {
        let next = (self.label_mode() + 1) % 3;
        let mut l = self.layers;
        l.labels = next != 2;
        l.labels_selected = next == 1;
        self.set_layers(l, cx);
        cx.emit(ViewportEvent::LayersChanged);
    }

    pub fn set_layers(&mut self, layers: Layers, cx: &mut Context<Self>) {
        self.layers = layers;
        self.changed(cx);
    }

    pub fn apply_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        self.preset = preset;
        self.camera.apply(preset);
        cx.notify();
    }

    fn world_box(&self) -> (Vec3, Vec3) {
        let (x0, z0, x1, z1) = self.voxels.bounds().unwrap_or((0, 0, 16, 16));
        (Vec3::new(x0 as f32, self.y_range.0 as f32, z0 as f32), Vec3::new(x1 as f32, self.y_range.1 as f32 + 1., z1 as f32))
    }

    pub fn frame_world(&mut self, cx: &mut Context<Self>) {
        let (a, b) = self.world_box();
        self.camera.frame(a, b);
        cx.notify();
    }

    /// Centres the camera on a shape.
    pub fn frame_element(&mut self, el: NodeId, cx: &mut Context<Self>) {
        if let Some(s) = self.shapes.iter().find(|s| s.element == el) {
            let (a, b) = shape_box(&s.shape, self.limit);
            self.camera.frame(a, b);
            self.camera.distance = self.camera.distance.max(24.);
            cx.notify();
        }
    }

    // --- Picking -----------------------------------------------------------

    fn local(&self, p: Point<Pixels>) -> Option<(Vec2, Vec2)> {
        let b = self.bounds?;
        Some((Vec2::new(f32::from(p.x - b.left()), f32::from(p.y - b.top())), Vec2::new(f32::from(b.size.width), f32::from(b.size.height))))
    }

    fn ray(&self, p: Point<Pixels>) -> Option<(Vec3, Vec3)> {
        let (lp, size) = self.local(p)?;
        Some(self.camera.ray(lp, size))
    }

    fn pick(&self, p: Point<Pixels>) -> Option<Hit> {
        let (o, d) = self.ray(p)?;
        pick_block(&self.voxels, o, d, self.slice_max, 4000.)
    }

    fn screen(&self, w: Vec3) -> Option<Point<Pixels>> {
        let b = self.bounds?;
        let s = self.camera.project(w, Vec2::new(f32::from(b.size.width), f32::from(b.size.height)))?;
        Some(point(b.left() + px(s.x), b.top() + px(s.y)))
    }

    fn pick_shape(&self, p: Point<Pixels>) -> Option<NodeId> {
        let (o, d) = self.ray(p)?;
        // Points first, by distance on screen.
        let near_point = self
            .shapes
            .iter()
            .filter(|s| matches!(s.shape, Shape::Point(_)) && self.layers.spawns)
            .filter_map(|s| {
                let Shape::Point(q) = s.shape else { return None };
                let sp = self.screen(Vec3::new(q[0] as f32, q[1] as f32 + 0.9, q[2] as f32))?;
                let dist = f32::from((sp.x - p.x).abs()) + f32::from((sp.y - p.y).abs());
                (dist < 14.).then_some((dist, s.element))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, el)) = near_point {
            return Some(el);
        }
        if !self.layers.regions {
            return None;
        }
        self.shapes
            .iter()
            .filter(|s| !matches!(s.shape, Shape::Point(_)))
            .filter_map(|s| {
                let (a, b) = shape_box(&s.shape, self.limit);
                ray_box(o, d, a, b)?;
                let v = (b - a).max(Vec3::splat(0.1));
                Some((v.x * v.y * v.z, s.element))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, el)| el)
    }

    fn handles(&self) -> Vec<(Handle, Vec3)> {
        let Some(s) = self.selected.and_then(|el| self.shapes.iter().find(|s| s.element == el)) else { return Vec::new() };
        let (a, b) = shape_box(&s.shape, self.limit);
        match s.shape {
            Shape::Cuboid { .. } => {
                // Face handles first, so they win over a corner they overlap.
                let mid = (a + b) / 2.;
                let mut v = vec![(Handle::Height, Vec3::new(mid.x, b.y, mid.z)), (Handle::Bottom, Vec3::new(mid.x, a.y, mid.z))];
                v.extend((0..8u8).map(|bits| {
                    let p = Vec3::new(if bits & 1 != 0 { b.x } else { a.x }, if bits & 2 != 0 { b.y } else { a.y }, if bits & 4 != 0 { b.z } else { a.z });
                    (Handle::Corner(bits), p)
                }));
                v
            }
            Shape::Cylinder { base, radius, height } => {
                let c = Vec3::new(base[0] as f32, base[1] as f32, base[2] as f32);
                vec![(Handle::Center, c), (Handle::Radius, c + Vec3::new(radius as f32, 0., 0.)), (Handle::Height, c + Vec3::new(0., height as f32, 0.))]
            }
            Shape::Sphere { origin, radius } => {
                let c = Vec3::new(origin[0] as f32, origin[1] as f32, origin[2] as f32);
                vec![(Handle::Center, c), (Handle::Radius, c + Vec3::new(radius as f32, 0., 0.))]
            }
            Shape::Point(p) | Shape::Block(p) => vec![(Handle::Center, Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))],
            _ => Vec::new(),
        }
    }

    fn handle_at(&self, p: Point<Pixels>) -> Option<(Handle, Vec3)> {
        self.handles().into_iter().find(|(_, w)| {
            self.screen(*w).is_some_and(|s| f32::from((s.x - p.x).abs()) < 8. && f32::from((s.y - p.y).abs()) < 8.)
        })
    }

    // --- Input -------------------------------------------------------------

    fn on_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let start_camera = |pan: bool| Drag::Camera { last: e.position, start: e.position, moved: false, pan };
        if e.button != MouseButton::Left {
            self.drag = Some(start_camera(e.button == MouseButton::Right || e.button == MouseButton::Middle));
            return;
        }
        if self.slider.get().is_some_and(|b| b.contains(&e.position)) {
            self.drag = Some(Drag::Slice);
            self.set_slice_from(e.position, cx);
            return;
        }
        match self.tool {
            DrawTool::Select => {
                if let (Some(el), Some((handle, at))) = (self.selected, self.handle_at(e.position)) {
                    if let Some(s) = self.shapes.iter().find(|s| s.element == el) {
                        self.drag = Some(Drag::Handle { element: el, handle, start: s.shape, grab: at, first: true });
                        return;
                    }
                }
                self.drag = Some(start_camera(e.modifiers.shift));
            }
            tool => {
                // The second click of a cuboid or cylinder places it at the chosen height.
                if let Some(d) = self.draft.filter(|d| d.top.is_some()) {
                    self.draft = None;
                    self.status = None;
                    cx.emit(ViewportEvent::Create(d.shape()));
                    self.changed(cx);
                    return;
                }
                let Some(hit) = self.pick(e.position) else {
                    self.status = Some("Press on a block to start drawing".into());
                    cx.notify();
                    return;
                };
                let anchor = hit.adjacent();
                self.draft = Some(Draft { tool, anchor, current: anchor, top: None });
                if tool.single_click() {
                    let d = self.draft.take().expect("set above");
                    cx.emit(ViewportEvent::Create(d.shape()));
                    self.changed(cx);
                    return;
                }
                self.drag = Some(Drag::Footprint);
                self.update_status();
                self.changed(cx);
            }
        }
    }

    fn set_slice_from(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(b) = self.slider.get() else { return };
        let f = (f32::from(b.bottom() - p.y) / f32::from(b.size.height).max(1.)).clamp(0., 1.);
        let (lo, hi) = self.y_range;
        let y = lo + ((hi - lo) as f32 * f).round() as i32;
        if y != self.slice_max {
            self.slice_max = y;
            self.changed(cx);
        }
    }

    fn update_status(&mut self) {
        self.status = self.draft.map(|d| {
            let s = d.shape();
            let (a, b) = shape_box(&s, self.limit);
            let dims = b - a;
            match (d.tool, d.top) {
                (DrawTool::Sphere | DrawTool::Circle, _) => format!("{} · radius {} · release to place", d.tool.name(), pgm_xml::regions::format_num(d.radius().max(0.5))),
                (DrawTool::Rectangle, _) => format!("Rectangle · {} × {} blocks · release to place", dims.x as i32, dims.z as i32),
                (DrawTool::Cylinder, None) => format!("Cylinder · radius {} · release, then set the height", pgm_xml::regions::format_num(d.radius().max(0.5))),
                (_, None) => format!("Cuboid · {} × {} blocks · release, then set the height", dims.x as i32, dims.z as i32),
                (t, Some(top)) => format!("{} · height {} · move the mouse up to raise the top, then click · Esc cancels", if t == DrawTool::Cylinder { "Cylinder" } else { "Cuboid" }, top - d.anchor.y),
            }
        });
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.mouse = Some(e.position);
        if e.pressed_button.is_none() && !matches!(self.drag, None) {
            self.finish_drag(e.position, cx);
        }
        let ray = self.ray(e.position);
        match &mut self.drag {
            Some(Drag::Camera { last, start, moved, pan }) => {
                let delta = e.position - *last;
                if f32::from((e.position.x - start.x).abs()) + f32::from((e.position.y - start.y).abs()) > 3. {
                    *moved = true;
                }
                *last = e.position;
                let h = self.bounds.map_or(600., |b| f32::from(b.size.height));
                if *pan {
                    self.camera.pan(f32::from(delta.x), f32::from(delta.y), h);
                } else {
                    self.camera.orbit(f32::from(delta.x), f32::from(delta.y));
                    self.preset = Preset::Free;
                }
                cx.notify();
                return;
            }
            Some(Drag::Slice) => {
                self.set_slice_from(e.position, cx);
                return;
            }
            Some(Drag::Footprint) => {
                if let (Some(d), Some((o, dir))) = (&mut self.draft, ray) {
                    if let Some(p) = ray_plane_y(o, dir, d.anchor.y as f32) {
                        d.current = IVec3::new(p.x.floor() as i32, d.anchor.y, p.z.floor() as i32);
                    }
                }
                self.update_status();
                self.changed(cx);
                return;
            }
            Some(Drag::Handle { element, handle, start, grab, first }) => {
                let Some((o, dir)) = ray else { return };
                let vertical = e.modifiers.shift || matches!(handle, Handle::Height | Handle::Bottom);
                let hit = if vertical { ray_plane_facing(o, dir, *grab) } else { ray_plane_y(o, dir, grab.y) };
                let Some(hit) = hit else { return };
                let shape = reshape(*start, *handle, *grab, hit, vertical);
                if shape != *start || !*first {
                    let ev = ViewportEvent::Reshape { element: *element, shape, first: *first };
                    *first = false;
                    self.status = Some(format!("{} · snap 1 block{}", handle_label(*handle), if vertical { "" } else { " · hold Shift to move up and down" }));
                    cx.emit(ev);
                }
                return;
            }
            None => {}
        }
        // Height stage: the top follows the mouse up and down.
        if let (Some(d), Some((o, dir))) = (&mut self.draft, ray) {
            if d.top.is_some() {
                let center = shape_box(&d.shape(), self.limit);
                let c = (center.0 + center.1) / 2.;
                if let Some(p) = ray_plane_facing(o, dir, Vec3::new(c.x, d.anchor.y as f32, c.z)) {
                    d.top = Some((p.y.floor() as i32 + 1).clamp(d.anchor.y + 1, d.anchor.y + 256));
                }
                self.update_status();
                self.changed(cx);
                return;
            }
        }
        // Say what a handle does when the pointer is over it.
        if self.tool == DrawTool::Select && self.draft.is_none() {
            let hint = self.handle_at(e.position).map(|(h, _)| {
                match h {
                    Handle::Height => "Drag up or down to move the top",
                    Handle::Bottom => "Drag up or down to move the bottom",
                    Handle::Corner(_) => "Drag to move this corner · hold Shift to move it up or down",
                    Handle::Center => "Drag to move · hold Shift to move up or down",
                    Handle::Radius => "Drag to change the radius",
                }
                .to_string()
            });
            if hint != self.status {
                self.status = hint;
                cx.notify();
            }
        }
        let hover = self.pick(e.position);
        if hover != self.hover {
            self.hover = hover;
            if self.tool != DrawTool::Select {
                self.changed(cx);
            } else {
                cx.notify();
            }
        }
    }

    fn finish_drag(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(Drag::Camera { moved: false, pan: false, .. }) if self.tool == DrawTool::Select => {
                self.selected = self.pick_shape(p);
                cx.emit(ViewportEvent::Selected(self.selected));
                self.changed(cx);
            }
            Some(Drag::Footprint) => {
                if let Some(d) = &mut self.draft {
                    match d.tool {
                        t if t.flat() => {
                            let shape = d.shape();
                            self.draft = None;
                            self.status = None;
                            cx.emit(ViewportEvent::Create(shape));
                        }
                        _ => {
                            d.top = Some(d.anchor.y + 1);
                            self.update_status();
                        }
                    }
                }
                self.changed(cx);
            }
            Some(Drag::Handle { .. }) => {
                self.status = None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.finish_drag(e.position, cx);
    }

    fn on_scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let h = self.bounds.map_or(600., |b| f32::from(b.size.height));
        match e.delta {
            ScrollDelta::Pixels(d) if e.modifiers.platform || e.modifiers.control => self.camera.zoom(1.01f32.powf(f32::from(d.y))),
            // Trackpads pan like a map; hold Option to orbit.
            ScrollDelta::Pixels(d) if e.modifiers.alt => {
                self.camera.orbit(-f32::from(d.x), -f32::from(d.y));
                self.preset = Preset::Free;
            }
            ScrollDelta::Pixels(d) => self.camera.pan(f32::from(d.x), f32::from(d.y), h),
            ScrollDelta::Lines(d) => self.camera.zoom(1.15f32.powf(d.y)),
        }
        cx.notify();
    }

    fn on_pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.camera.zoom(1. + e.delta);
        cx.notify();
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.platform || k.modifiers.control {
            return;
        }
        match k.key.as_str() {
            "escape" => {
                if self.draft.take().is_some() || self.drag.take().is_some() {
                    self.status = None;
                } else if self.selected.take().is_some() {
                    cx.emit(ViewportEvent::Selected(None));
                }
                self.changed(cx);
            }
            "backspace" | "delete" => {
                if let Some(el) = self.selected {
                    cx.emit(ViewportEvent::Delete(el));
                }
            }
            "v" => self.set_tool(DrawTool::Select, cx),
            "b" => self.set_tool(DrawTool::Cuboid, cx),
            "c" => self.set_tool(DrawTool::Cylinder, cx),
            "s" => self.set_tool(DrawTool::Sphere, cx),
            "p" => self.set_tool(DrawTool::Point, cx),
            "r" => self.set_tool(DrawTool::Rectangle, cx),
            "o" => self.set_tool(DrawTool::Circle, cx),
            "k" => self.set_tool(DrawTool::Block, cx),
            "l" => self.cycle_labels(cx),
            "f" => match self.selected {
                Some(el) => self.frame_element(el, cx),
                None => self.frame_world(cx),
            },
            _ => {}
        }
    }

    // --- Frames ------------------------------------------------------------

    fn overlay_geometry(&self) -> (Vec<Vertex>, Vec<Vertex>) {
        let mut tris = Vec::new();
        let mut lines = Vec::new();
        if self.layers.grid {
            lines.extend(mesh::chunk_grid(&self.voxels, self.slice_max.min(self.y_range.1) as f32 + 1.02, [255, 255, 255, 60]));
        }
        // Larger shapes first so smaller ones blend on top.
        let mut order: Vec<&MapShape> = self.shapes.iter().collect();
        let vol = |s: &MapShape| {
            let (a, b) = shape_box(&s.shape, self.limit);
            let v = b - a;
            v.x * v.y * v.z
        };
        order.sort_by(|a, b| vol(b).total_cmp(&vol(a)));
        for s in order {
            let is_point = matches!(s.shape, Shape::Point(_));
            if (is_point && !self.layers.spawns) || (!is_point && !self.layers.regions) {
                continue;
            }
            let selected = self.selected == Some(s.element);
            let rgb = shape_color(s, &self.team_colors);
            let unbounded = !shape_is_bounded(&s.shape);
            let (fill, line) = match () {
                _ if selected => (70, 255),
                _ if is_point => (150, 230),
                _ if unbounded => (10, 70),
                _ => (36, 190),
            };
            push_shape(&mut tris, &mut lines, &s.shape, self.limit, rgb, fill, line);
        }
        if let Some(d) = &self.draft {
            push_shape(&mut tris, &mut lines, &d.shape(), self.limit, [91, 155, 255], 80, 255);
        } else if self.tool != DrawTool::Select {
            if let Some(h) = self.hover {
                let c = h.adjacent().as_vec3();
                let s = Shape::Cuboid { min: [c.x as f64, c.y as f64, c.z as f64], max: [c.x as f64 + 1., c.y as f64 + 1., c.z as f64 + 1.] };
                push_shape(&mut tris, &mut lines, &s, self.limit, [255, 255, 255], 40, 220);
            }
        }
        (tris, lines)
    }

    fn render_frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> Option<Arc<RenderImage>> {
        let scale = window.scale_factor();
        let w = (f32::from(bounds.size.width) * scale).round().max(1.) as u32;
        let h = (f32::from(bounds.size.height) * scale).round().max(1.) as u32;
        let c = &self.camera;
        let key = FrameKey {
            camera: [c.target.x.to_bits(), c.target.y.to_bits(), c.target.z.to_bits(), c.yaw.to_bits(), c.pitch.to_bits(), c.distance.to_bits()],
            size: (w, h),
            scene: self.scene,
        };
        if let Some((k, img)) = &self.cache {
            if *k == key {
                return Some(img.clone());
            }
        }
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new().map_err(|e| format!("{e:#}")));
        }
        let (tris, lines) = self.overlay_geometry();
        let Some(Ok(gpu)) = &mut self.gpu else { return None };
        if let Some(mesh) = self.mesh.take() {
            gpu.upload_terrain(&mesh.vertices, &mesh.indices, &mesh.translucent);
            if let Some(atlas) = &mesh.atlas {
                gpu.set_atlas(atlas);
            }
        }
        let cam = self.camera;
        let fog_start = cam.distance * 1.5 + 64.;
        let uniforms = Uniforms {
            view_proj: cam.view_proj(w as f32 / h as f32).to_cols_array_2d(),
            eye: cam.eye().extend(1.).into(),
            params: [self.slice_max as f32 + 1., fog_start, fog_start + 600., if self.look == Look::Schematic { 1. } else { 0. }],
            fog_color: [0.059, 0.067, 0.082, 1.],
        };
        let t = Instant::now();
        let pixels = match gpu.render(w, h, &uniforms, [0.059, 0.067, 0.082], &tris, &lines) {
            Ok(p) => p,
            Err(e) => {
                self.gpu = Some(Err(format!("{e:#}")));
                return None;
            }
        };
        self.frame_ms = t.elapsed().as_secs_f32() * 1000.;
        let buffer = image::RgbaImage::from_raw(w, h, pixels)?;
        let img = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
        if let Some((_, old)) = self.cache.replace((key, img.clone())) {
            let _ = window.drop_image(old);
        }
        Some(img)
    }
}

fn shape_is_bounded(s: &Shape) -> bool {
    match *s {
        Shape::Cuboid { min, max } => min.iter().chain(&max).all(|v| v.is_finite()),
        Shape::Rectangle { .. } | Shape::Circle { .. } => false,
        Shape::Cylinder { radius, height, .. } => radius.is_finite() && height.is_finite(),
        Shape::Sphere { radius, .. } => radius.is_finite(),
        _ => true,
    }
}

fn handle_label(h: Handle) -> &'static str {
    match h {
        Handle::Corner(bits) if bits == 7 => "Dragging max corner",
        Handle::Corner(0) => "Dragging min corner",
        Handle::Corner(_) => "Dragging corner",
        Handle::Center => "Moving",
        Handle::Radius => "Dragging radius",
        Handle::Height => "Dragging the top",
        Handle::Bottom => "Dragging the bottom",
    }
}

/// The shape after moving one of its handles from `grab` to `hit`.
fn reshape(start: Shape, handle: Handle, grab: Vec3, hit: Vec3, vertical: bool) -> Shape {
    let snap_half = |v: f32| ((v * 2.).round() / 2.) as f64;
    match (start, handle) {
        (Shape::Cuboid { mut min, mut max }, Handle::Corner(bits)) => {
            let lo = [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])];
            let hi = [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])];
            min = lo;
            max = hi;
            let axes: &[usize] = if vertical { &[1] } else { &[0, 2] };
            for &axis in axes {
                let v = hit[axis].round() as f64;
                if bits & (1 << axis) != 0 {
                    max[axis] = v;
                } else {
                    min[axis] = v;
                }
            }
            Shape::Cuboid { min, max }
        }
        (s, Handle::Center) => {
            let mut d = hit - grab;
            if vertical {
                d.x = 0.;
                d.z = 0.;
            } else {
                d.y = 0.;
            }
            let d = [d.x.round() as f64, d.y.round() as f64, d.z.round() as f64];
            let mv = |p: [f64; 3]| [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
            match s {
                Shape::Cylinder { base, radius, height } => Shape::Cylinder { base: mv(base), radius, height },
                Shape::Sphere { origin, radius } => Shape::Sphere { origin: mv(origin), radius },
                Shape::Point(p) => Shape::Point(mv(p)),
                Shape::Block(p) => Shape::Block(mv(p)),
                other => other,
            }
        }
        (Shape::Cylinder { base, height, .. }, Handle::Radius) => {
            let r = Vec2::new(hit.x - base[0] as f32, hit.z - base[2] as f32).length();
            Shape::Cylinder { base, radius: snap_half(r).max(0.5), height }
        }
        (Shape::Sphere { origin, .. }, Handle::Radius) => {
            let r = Vec2::new(hit.x - origin[0] as f32, hit.z - origin[2] as f32).length();
            Shape::Sphere { origin, radius: snap_half(r).max(0.5) }
        }
        (Shape::Cuboid { min, max }, Handle::Height | Handle::Bottom) => {
            let (lo, hi) = (min[1].min(max[1]), min[1].max(max[1]));
            let y = hit.y.round() as f64;
            let (lo, hi) = if matches!(handle, Handle::Height) { (lo, y.max(lo + 1.)) } else { (y.min(hi - 1.), hi) };
            let mut min = [min[0].min(max[0]), lo, min[2].min(max[2])];
            let mut max = [min[0].max(max[0]), hi, min[2].max(max[2])];
            (min[0], max[0]) = (min[0].min(max[0]), min[0].max(max[0]));
            (min[2], max[2]) = (min[2].min(max[2]), min[2].max(max[2]));
            Shape::Cuboid { min, max }
        }
        (Shape::Cylinder { base, radius, .. }, Handle::Height) => Shape::Cylinder { base, radius, height: ((hit.y - base[1] as f32).round() as f64).max(1.) },
        (s, _) => s,
    }
}

// --- View ------------------------------------------------------------------

impl Render for Viewport {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = |d: gpui::Div| d.bg(theme::alpha(theme::SURFACE, 0.92));
        // Select, then one button for the shape to draw, which opens a menu of them all.
        let tool_button = |id: &'static str, t: DrawTool, on: bool| {
            div()
                .id(id)
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme::R))
                .cursor_pointer()
                .when(on, |d| d.bg(color(theme::ACCENT_FILL)))
                .when(!on, |d| d.hover(|s| s.bg(color(theme::RAISED_2))))
                .active(|s| s.opacity(0.8))
                .child(icon(t.icon(), 18.).text_color(color(if on { theme::ACCENT } else { theme::INK_2 })))
        };
        let shape = if self.tool == DrawTool::Select { self.last_shape } else { self.tool };
        let select = tool_button("tool-select", DrawTool::Select, self.tool == DrawTool::Select)
            .tooltip(|_, cx| cx.new(|_| Tooltip(format!("{} · {}", DrawTool::Select.label(), DrawTool::Select.about()).into())).into())
            .on_click(cx.listener(|this, _, _, cx| this.set_tool(DrawTool::Select, cx)));
        let shape_button = tool_button("tool-shape", shape, self.tool != DrawTool::Select)
            .relative()
            .child(div().absolute().right(px(2.)).bottom(px(2.)).child(icon("chevron", 8.).text_color(color(theme::INK_3)).with_transformation(gpui::Transformation::rotate(gpui::Radians(std::f32::consts::FRAC_PI_2)))))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(format!("Draw a region · {}", shape.label()).into())).into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.shape_menu = !this.shape_menu;
                cx.notify();
            }));
        let menu_open = self.shape_menu;
        let shape_menu = menu_open.then(|| {
            let current = self.tool;
            let menu = div()
                .w(px(260.))
                .py(px(4.))
                .rounded(px(theme::R))
                .bg(color(theme::SURFACE))
                .border_1()
                .border_color(color(theme::HAIRLINE_STRONG))
                .shadow_lg()
                .flex()
                .flex_col()
                .children(DrawTool::SHAPES.iter().enumerate().map(|(i, &t)| {
                    let on = current == t;
                    motion::stagger(
                        div()
                            .id(SharedString::from(format!("shape-{}", t.name())))
                            .flex()
                            .items_center()
                            .gap(px(theme::S2))
                            .h(px(32.))
                            .px(px(theme::S3))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .child(icon(t.icon(), 16.).text_color(color(if on { theme::ACCENT } else { theme::INK_2 })))
                            .child(div().flex_1().text_color(color(theme::INK)).child(t.name()))
                            .child(mono(t.key()).text_size(px(11.)).text_color(color(theme::INK_3)))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(t.about().into())).into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.shape_menu = false;
                                this.set_tool(t, cx);
                            })),
                        SharedString::from(format!("shape-row-{i}")),
                        i,
                    )
                }))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.shape_menu = false;
                    cx.notify();
                }));
            // It opens to the right of the toolbar, from its button.
            gpui::deferred(gpui::anchored().snap_to_window_with_margin(px(8.)).child(div().ml(px(44.)).mt(px(-36.)).child(motion::popover(menu, "shape-menu")))).with_priority(1)
        });
        let tools = [select.into_any_element(), div().relative().child(shape_button).children(shape_menu).into_any_element()];

        let gpu_info = match &self.gpu {
            Some(Ok(g)) => format!("{} · {}k faces · {:.1} ms", g.adapter_name, self.mesh_faces / 1000, self.frame_ms),
            _ => String::new(),
        };
        let gpu_error = match &self.gpu {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        let hover = self.hover.map(|h| {
            let b = h.block;
            let name = self.voxels.names[self.voxels.get(b.x, b.y, b.z) as usize].clone();
            (format!("X {}  Y {}  Z {}", b.x, b.y, b.z), format!("chunk {}, {}", b.x.div_euclid(16), b.z.div_euclid(16)), format!("block: {name}"))
        });
        let (lo, hi) = self.y_range;
        let frac = if hi > lo { (self.slice_max - lo) as f32 / (hi - lo) as f32 } else { 1. };
        let slider = self.slider.clone();
        let help = SharedString::from(format!("Drag to orbit · right-drag or scroll to pan · pinch to zoom\n{gpu_info}"));

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(color(theme::BG))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .child(ViewportElement { view: cx.entity() })
            .when_some(gpu_error, |d, e| {
                d.child(div().absolute().inset_0().flex().items_center().justify_center().child(theme::message(format!("The 3D view couldn't start: {e}"), true)))
            })
            // Tool palette.
            .child(
                panel(div().absolute().top(px(12.)).left(px(12.)).flex().flex_col().gap(px(2.)).rounded(px(8.)).p(px(4.)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(tools),
            )
            // View chip.
            // Labels: one icon that cycles all (green) → selected only (white) → off (grey, struck through). L does the same.
            .child({
                let mode = self.label_mode();
                let (ic, tint, tip) = [
                    ("tag", theme::ACCENT, "All labels · click for the selected one only (L)"),
                    ("tag-selected", theme::INK, "Selected region's label · click to hide labels (L)"),
                    ("tag-off", theme::INK_3, "Labels hidden · click to show all (L)"),
                ][mode];
                panel(div().absolute().right(px(16.)).top(px(16.)).rounded(px(theme::R)))
                    .child(
                        div()
                            .id("labels-cycle")
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::R))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .active(|s| s.opacity(0.8))
                            // Each state's icon scales and fades in over the last.
                            .child(motion::icon_in(icon(ic, 16.).text_color(color(tint)), SharedString::from(format!("labels-icon-{mode}"))))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.into())).into())
                            .on_click(cx.listener(|this, _, _, cx| this.cycle_labels(cx))),
                    )
            })
            // Y-slice.
            .child(
                panel(div().absolute().right(px(16.)).top(px(60.)).bottom(px(56.)).w(px(44.)).rounded(px(theme::R)).py(px(8.)).flex().flex_col().items_center().gap(px(6.)))
                    .child(div().text_size(px(10.)).text_color(color(theme::MUTED)).child("Y max"))
                    .child(mono(self.slice_max.to_string()).text_size(px(11.)))
                    .child(
                        div().flex_1().w(px(14.)).relative().child(
                            canvas(
                                move |bounds, _, _| slider.set(Some(bounds)),
                                move |bounds, _, window, _| {
                                    let track_x = bounds.left() + bounds.size.width / 2. - px(2.);
                                    window.paint_quad(gpui::fill(Bounds::new(point(track_x, bounds.top()), size(px(4.), bounds.size.height)), color(theme::HAIRLINE_STRONG)));
                                    let knob_y = bounds.bottom() - bounds.size.height * frac;
                                    window.paint_quad(gpui::fill(Bounds::new(point(track_x, knob_y), size(px(4.), bounds.bottom() - knob_y)), color(theme::ACCENT)));
                                    window.paint_quad(gpui::quad(
                                        Bounds::new(point(track_x - px(5.), knob_y - px(7.)), size(px(14.), px(14.))),
                                        px(7.),
                                        color(theme::ACCENT),
                                        px(0.),
                                        color(theme::ACCENT),
                                        Default::default(),
                                    ));
                                },
                            )
                            .size_full(),
                        ),
                    )
                    .child(mono(lo.to_string()).text_size(px(11.)))
                    .child(div().text_size(px(10.)).text_color(color(theme::MUTED)).child("Y min")),
            )
            // Status.
            .child(
                panel(div().absolute().left(px(100.)).bottom(px(12.)).rounded(px(theme::R)).px(px(10.)).py(px(6.)).flex().gap(px(14.)).font_family(theme::MONO).text_size(px(11.)).text_color(color(theme::INK)))
                    .map(|d| match hover {
                        Some((xyz, chunk, block)) => d.child(xyz).child(div().text_color(color(theme::MUTED)).child(chunk)).child(div().text_color(color(theme::MUTED)).child(block)),
                        // Idle: just the frame time; the controls and GPU are in its tooltip.
                        None => d.child(div().text_color(color(theme::INK_3)).child(gpu_info.rsplit(" · ").next().unwrap_or("").to_string())),
                    })
                    .when_some(self.status.clone(), |d, s| d.child(div().text_color(color(theme::ERR)).child(s)))
                    .id("vp-status")
                    .tooltip(move |_, cx| cx.new(|_| Tooltip(help.clone())).into()),
            )
    }
}

pub struct Tooltip(pub SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(8.)).py(px(4.)).rounded(px(5.)).bg(color(0x1a1e25)).border_1().border_color(color(0x333844)).text_size(px(12.)).text_color(color(theme::TEXT)).child(self.0.clone())
    }
}

struct ViewportElement {
    view: Entity<Viewport>,
}

struct Overlay {
    image: Option<Arc<RenderImage>>,
    quads: Vec<gpui::PaintQuad>,
    paths: Vec<(gpui::Path, gpui::Hsla)>,
    labels: Vec<(Point<Pixels>, gpui::ShapedLine)>,
}

impl Element for ViewportElement {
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
        let image = self.view.update(cx, |view, _| {
            view.bounds = Some(bounds);
            if !view.fitted {
                let (a, b) = view.world_box();
                view.camera.frame(a, b);
                view.fitted = true;
                // PGM_PILOT_CAMERA=x,y,z,yaw,pitch,distance places the camera, for checking renders.
                if let Some(c) = std::env::var("PGM_PILOT_CAMERA").ok().map(|v| v.split(',').filter_map(|n| n.trim().parse::<f32>().ok()).collect::<Vec<_>>()).filter(|c| c.len() == 6) {
                    view.camera.target = Vec3::new(c[0], c[1], c[2]);
                    (view.camera.yaw, view.camera.pitch, view.camera.distance) = (c[3], c[4], c[5]);
                }
            }
            view.render_frame(bounds, window)
        });
        let view = self.view.read(cx);
        let mut quads = Vec::new();
        let mut paths = Vec::new();
        let mut labels = Vec::new();
        let font = gpui::font(theme::MONO);
        let mut label = |text: String, at: Point<Pixels>, rgb: [u8; 3], quads: &mut Vec<gpui::PaintQuad>| {
            let text: SharedString = text.into();
            let run = TextRun { len: text.len(), font: font.clone(), color: rgb3(rgb, 1.), background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(text, px(11.), &[run], None);
            let at = point(at.x - shaped.width / 2., at.y - px(8.));
            quads.push(gpui::quad(Bounds::new(point(at.x - px(4.), at.y - px(1.)), size(shaped.width + px(8.), px(17.))), px(3.), gpui::rgba(0x0f1115d9), px(0.), gpui::transparent_black(), Default::default()));
            labels.push((at, shaped));
        };

        if view.layers.labels {
            for s in &view.shapes {
                let is_point = matches!(s.shape, Shape::Point(_));
                if (is_point && !view.layers.spawns) || (!is_point && !view.layers.regions) {
                    continue;
                }
                let Some(id) = s.id.clone() else { continue };
                let selected = view.selected == Some(s.element);
                if !selected && (view.layers.labels_selected || !shape_is_bounded(&s.shape)) {
                    continue;
                }
                let (a, b) = shape_box(&s.shape, view.limit);
                let top = Vec3::new((a.x + b.x) / 2., b.y, (a.z + b.z) / 2.);
                if let Some(p) = view.screen(top) {
                    if bounds.contains(&p) {
                        label(id, point(p.x, p.y - px(12.)), shape_color(s, &view.team_colors), &mut quads);
                    }
                }
            }
        }

        // The selected shape: bold edges and handles.
        if let Some(s) = view.selected.and_then(|el| view.shapes.iter().find(|s| s.element == el)) {
            let rgb = shape_color(s, &view.team_colors);
            if matches!(s.shape, Shape::Cuboid { .. } | Shape::Block(_)) {
                let (a, b) = shape_box(&s.shape, view.limit);
                let p = |bits: u8| Vec3::new(if bits & 1 != 0 { b.x } else { a.x }, if bits & 2 != 0 { b.y } else { a.y }, if bits & 4 != 0 { b.z } else { a.z });
                let mut builder = PathBuilder::stroke(px(2.));
                let mut any = false;
                for (i, j) in [(0, 1), (1, 5), (5, 4), (4, 0), (2, 3), (3, 7), (7, 6), (6, 2), (0, 2), (1, 3), (4, 6), (5, 7)] {
                    if let (Some(s0), Some(s1)) = (view.screen(p(i)), view.screen(p(j))) {
                        builder.move_to(s0);
                        builder.line_to(s1);
                        any = true;
                    }
                }
                if any {
                    if let Ok(path) = builder.build() {
                        paths.push((path, rgb3(rgb, 1.)));
                    }
                }
            }
            for (h, w) in view.handles() {
                if let Some(sp) = view.screen(w) {
                    if matches!(h, Handle::Height | Handle::Bottom) {
                        // Up/down handles: a filled dot with a short vertical bar.
                        quads.push(gpui::quad(Bounds::new(point(sp.x - px(1.), sp.y - px(12.)), size(px(2.), px(24.))), px(1.), rgb3(rgb, 1.), px(0.), rgb3(rgb, 1.), Default::default()));
                        quads.push(gpui::quad(Bounds::new(point(sp.x - px(6.), sp.y - px(6.)), size(px(12.), px(12.))), px(6.), rgb3(rgb, 1.), px(2.), color(theme::BG), Default::default()));
                    } else {
                        quads.push(gpui::quad(Bounds::new(point(sp.x - px(4.), sp.y - px(4.)), size(px(8.), px(8.))), px(1.), color(theme::BG), px(1.5), rgb3(rgb, 1.), Default::default()));
                    }
                }
            }
        }

        // Dimensions of a region being drawn.
        if let Some(d) = &view.draft {
            let (a, b) = shape_box(&d.shape(), view.limit);
            let size_v = b - a;
            let text = match d.shape() {
                Shape::Cylinder { radius, height, .. } => format!("r {} · h {}", pgm_xml::regions::format_num(radius), height),
                Shape::Sphere { radius, .. } => format!("r {}", pgm_xml::regions::format_num(radius)),
                _ => format!("{} × {} × {}", size_v.x as i32, size_v.y as i32, size_v.z as i32),
            };
            if let Some(p) = view.screen(Vec3::new((a.x + b.x) / 2., b.y, (a.z + b.z) / 2.)) {
                label(text, point(p.x, p.y - px(14.)), [255, 255, 255], &mut quads);
            }
        }
        Overlay { image, quads, paths, labels }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), o: &mut Overlay, window: &mut Window, cx: &mut App) {
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(img) = o.image.take() {
                let _ = window.paint_image(bounds, bounds, Corners::default(), img, 0, false);
            }
            for (path, c) in o.paths.drain(..) {
                window.paint_path(path, c);
            }
            for q in o.quads.drain(..) {
                window.paint_quad(q);
            }
            for (at, line) in &o.labels {
                let _ = line.paint(*at, px(16.), gpui::TextAlign::Left, None, window, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_cover_the_cells_dragged_over() {
        let d = Draft { tool: DrawTool::Cuboid, anchor: IVec3::new(5, 10, 5), current: IVec3::new(2, 10, 8), top: Some(14) };
        assert_eq!(d.shape(), Shape::Cuboid { min: [2., 10., 5.], max: [6., 14., 9.] });
        let p = Draft { tool: DrawTool::Point, anchor: IVec3::new(1, 64, -3), current: IVec3::new(1, 64, -3), top: None };
        assert_eq!(p.shape(), Shape::Point([1.5, 64., -2.5]));
        let c = Draft { tool: DrawTool::Cylinder, anchor: IVec3::new(0, 5, 0), current: IVec3::new(3, 5, 0), top: Some(8) };
        assert_eq!(c.shape(), Shape::Cylinder { base: [0.5, 5., 0.5], radius: 3.5, height: 3. });
    }

    #[test]
    fn corner_handles_move_their_corner() {
        let start = Shape::Cuboid { min: [0., 0., 0.], max: [4., 4., 4.] };
        let s = reshape(start, Handle::Corner(7), Vec3::new(4., 4., 4.), Vec3::new(6.2, 4., 5.6), false);
        assert_eq!(s, Shape::Cuboid { min: [0., 0., 0.], max: [6., 4., 6.] });
        let s = reshape(start, Handle::Corner(7), Vec3::new(4., 4., 4.), Vec3::new(9., 7.4, 9.), true);
        assert_eq!(s, Shape::Cuboid { min: [0., 0., 0.], max: [4., 7., 4.] });
        let s = reshape(start, Handle::Corner(0), Vec3::ZERO, Vec3::new(-2., 0., 1.), false);
        let _ = s;
        // The top face handle raises only the top, and never below the bottom.
        let flat = Shape::Cuboid { min: [0., 18., 0.], max: [28., 19., 18.] };
        assert_eq!(reshape(flat, Handle::Height, Vec3::new(14., 19., 9.), Vec3::new(14., 30.2, 9.), true), Shape::Cuboid { min: [0., 18., 0.], max: [28., 30., 18.] });
        assert_eq!(reshape(flat, Handle::Height, Vec3::new(14., 19., 9.), Vec3::new(14., 5., 9.), true), Shape::Cuboid { min: [0., 18., 0.], max: [28., 19., 18.] });
        assert_eq!(reshape(flat, Handle::Bottom, Vec3::new(14., 18., 9.), Vec3::new(14., 10., 9.), true), Shape::Cuboid { min: [0., 10., 0.], max: [28., 19., 18.] });
        let s = reshape(start, Handle::Corner(0), Vec3::ZERO, Vec3::new(-2., 0., 1.), false);
        assert_eq!(s, Shape::Cuboid { min: [-2., 0., 1.], max: [4., 4., 4.] });
    }
}
