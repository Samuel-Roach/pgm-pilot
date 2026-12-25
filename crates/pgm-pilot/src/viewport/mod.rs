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
use std::time::{Duration, Instant};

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
            DrawTool::Sphere => "G",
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
    /// Textured, with the natural stone and earth taken away.
    XRay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Layers {
    pub regions: bool,
    pub labels: bool,
    /// Label only the selected region.
    pub labels_selected: bool,
    pub spawns: bool,
    pub grid: bool,
    /// Wool rooms, monuments, cores, flags and hills: shown apart from other regions.
    pub objectives: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Layers { regions: true, labels: true, labels_selected: false, spawns: true, grid: false, objectives: true }
    }
}

impl Layers {
    /// Whether a shape is drawn: objectives by their own layer, then points as spawns, the rest as regions.
    pub fn shows(&self, s: &MapShape) -> bool {
        match (s.role, &s.shape) {
            (Role::Objective, _) => self.objectives,
            (_, Shape::Point(_)) => self.spawns,
            _ => self.regions,
        }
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
    /// The camera moved (at most every half second, and once when it stops).
    CameraMoved,
    /// A spawn's facing was turned: its yaw, and pitch when that changed too.
    Face { spawn: NodeId, yaw: f64, pitch: Option<f64>, first: bool },
}

/// Which way players face at a spawn whose region is `shape`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Facing {
    pub shape: NodeId,
    pub spawn: NodeId,
    /// Minecraft degrees: 0 south, 90 west, 180 north, -90 east.
    pub yaw: f64,
    /// Degrees; positive looks down.
    pub pitch: f64,
}

/// A Minecraft yaw and pitch as a direction.
pub fn facing_dir(yaw: f64, pitch: f64) -> Vec3 {
    let (y, p) = (yaw.to_radians() as f32, pitch.to_radians() as f32);
    Vec3::new(-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos())
}

/// The yaw of a direction seen from above.
pub fn yaw_of(dx: f32, dz: f32) -> f64 {
    ((-dx).atan2(dz) as f64).to_degrees()
}

/// The Minecraft yaw (-180 to 180) the orbit camera looks along.
pub fn mc_yaw(cam_yaw: f32) -> f64 {
    let y = (180. - (cam_yaw as f64).to_degrees()).rem_euclid(360.);
    if y > 180. { y - 360. } else { y }
}

fn format_yaw(yaw: f64) -> String {
    let r = yaw.round();
    // -180 and 180 are the same way; show it one way.
    pgm_xml::regions::format_num(if r == -180. { 180. } else { r })
}

/// A compass word for a yaw.
pub fn compass(yaw: f64) -> &'static str {
    const WORDS: [&str; 8] = ["south", "south-west", "west", "north-west", "north", "north-east", "east", "south-east"];
    WORDS[(((yaw.rem_euclid(360.) + 22.5) / 45.) as usize) % 8]
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    /// A cuboid corner; bit 0: max x, bit 1: max y, bit 2: max z.
    Corner(u8),
    Center,
    Radius,
    /// The top of a cylinder, or the top face of a cuboid: always moves up and down.
    Height,
    /// The tip of a spawn's facing arrow: turns the yaw.
    Yaw,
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
        Role::KitArea => [120, 200, 160],
        Role::Other => [138, 145, 156],
    }
}

pub fn shape_color(s: &MapShape, team_colors: &HashMap<String, [u8; 3]>) -> [u8; 3] {
    s.colour_team().and_then(|t| team_colors.get(t)).copied().unwrap_or_else(|| role_color(s.role))
}

pub struct Viewport {
    /// The shape the toolbar offers when Select is active.
    last_shape: DrawTool,
    shape_menu: bool,
    voxels: Arc<Voxels>,
    gpu: Option<Result<Gpu, String>>,
    mesh: Option<TerrainMesh>,
    /// The block textures, kept to rebuild the terrain (for X-ray and back).
    atlas: Option<Arc<crate::block_textures::BlockTextures>>,
    atlas_on_gpu: bool,
    /// Bumped per terrain rebuild, so only the newest one is shown.
    rebuild_n: usize,
    /// The world's blocks by how common they are, counted the first time X-ray is on.
    pub block_counts: Option<Arc<Vec<mesh::BlockCount>>>,
    /// The blocks X-ray hides, if someone has chosen; otherwise the most common ones.
    pub xray_choice: Option<std::collections::BTreeSet<String>>,
    /// The X-ray panel's block list is open.
    xray_open: bool,
    /// X-ray shows only what the objectives are made of, not everything but the most common blocks.
    pub xray_objectives: bool,
    /// The blocks the map's objectives are made of (`red_wool`, `obsidian`), from map.xml.
    objective_blocks: std::collections::BTreeSet<String>,
    /// Where hills show who holds them: wool and the like show there in Objectives only.
    objective_areas: Vec<Shape>,
    pub camera: Camera,
    /// Where to put the camera instead of framing the world (the map's last view).
    pub restore_camera: Option<[f32; 6]>,
    /// The camera last reported as moved, and when, so moves are reported at most every half second.
    camera_said: (Option<[f32; 6]>, Option<Instant>, bool),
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
    /// Handles move in half blocks rather than whole ones.
    pub snap_half: bool,
    /// Where the map centre is marked, if it is.
    center_mark: Option<[f64; 2]>,
    /// Spawn facings, drawn as arrows.
    facings: Vec<Facing>,
    /// Walk keys held down, and when the camera last moved for them.
    held: std::collections::BTreeSet<String>,
    walk_last: Option<std::time::Instant>,
}

/// Keys that move the camera while held.
const WALK_KEYS: [&str; 6] = ["w", "a", "s", "d", "q", "e"];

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
            atlas: mesh.atlas.clone(),
            atlas_on_gpu: false,
            rebuild_n: 0,
            block_counts: None,
            xray_choice: None,
            xray_open: false,
            xray_objectives: false,
            objective_blocks: Default::default(),
            objective_areas: Vec::new(),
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
            restore_camera: None,
            camera_said: (None, None, false),
            status: None,
            slider: Rc::new(Cell::new(None)),
            limit,
            snap_half: false,
            center_mark: None,
            facings: Vec::new(),
            held: Default::default(),
            walk_last: None,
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
        let rebuild = (self.look == Look::XRay) != (look == Look::XRay);
        self.look = look;
        if rebuild {
            self.rebuild_terrain(cx);
        }
        self.changed(cx);
    }

    /// Builds the terrain again in the background, with or without X-ray; the
    /// old terrain stays on screen until the new one is ready.
    fn rebuild_terrain(&mut self, cx: &mut Context<Self>) {
        self.rebuild_n += 1;
        let n = self.rebuild_n;
        let voxels = self.voxels.clone();
        let atlas = self.atlas.clone();
        let xray = self.look == Look::XRay;
        let (counts, choice) = (self.block_counts.clone(), self.xray_choice.clone());
        let only = self.xray_objectives.then(|| self.objective_blocks.clone());
        let limit = self.limit;
        let boxes: Vec<([i32; 3], [i32; 3])> = if self.xray_objectives {
            self.objective_areas
                .iter()
                .map(|s| {
                    let (a, b) = shape_box(s, limit);
                    (a.floor().as_ivec3().to_array(), (b.ceil().as_ivec3() - IVec3::ONE).max(a.floor().as_ivec3()).to_array())
                })
                .collect()
        } else {
            Vec::new()
        };
        let task = cx.background_spawn(async move {
            let t = std::time::Instant::now();
            // Counting reads every block once, so it's done the first time and kept.
            let counts = match (xray, counts) {
                (true, None) => Some(Arc::new(mesh::block_counts(&voxels))),
                (_, c) => c,
            };
            let hidden: Option<Vec<bool>> = xray.then(|| match &only {
                // Objectives only: everything else goes.
                Some(keep) => voxels.names.iter().map(|n| !keep.contains(&mesh::block_name(n))).collect(),
                None => {
                    let set = choice.unwrap_or_else(|| counts.as_deref().map(|c| mesh::xray_auto(c)).unwrap_or_default());
                    voxels.names.iter().map(|n| set.contains(&mesh::block_name(n))).collect()
                }
            });
            // Hill displays: their colour blocks show, the same blocks elsewhere don't.
            let reveal = (!boxes.is_empty()).then(|| mesh::Reveal { blocks: voxels.names.iter().map(|n| crate::catalog::colour_affected(&mesh::block_name(n))).collect(), boxes });
            let mesh = mesh::build_terrain_hiding(&voxels, atlas, hidden.as_deref(), reveal.as_ref());
            log::info!("rebuilt the 3D mesh in {:?} ({}k faces)", t.elapsed(), (mesh.indices.len() + mesh.translucent.len()) / 6000);
            (mesh, counts)
        });
        cx.spawn(async move |this, cx| {
            let (mesh, counts) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.block_counts.is_none() {
                    this.block_counts = counts;
                }
                if this.rebuild_n == n {
                    this.mesh_faces = (mesh.indices.len() + mesh.translucent.len()) / 6;
                    this.mesh = Some(mesh);
                    this.changed(cx);
                }
            });
        })
        .detach();
    }

    /// The blocks X-ray hides now: the chosen ones, else the most common
    /// (None until the blocks are counted).
    pub fn xray_hidden(&self) -> Option<std::collections::BTreeSet<String>> {
        if self.xray_objectives {
            let hills = !self.objective_areas.is_empty();
            let shown = |name: &str| self.objective_blocks.contains(name) || (hills && crate::catalog::colour_affected(name));
            return self.block_counts.as_deref().map(|c| c.iter().filter(|b| !shown(&b.name)).map(|b| b.name.clone()).collect());
        }
        self.xray_choice.clone().or_else(|| self.block_counts.as_deref().map(|c| mesh::xray_auto(c)))
    }

    /// What the map's objectives are made of, from map.xml; X-ray follows when showing only them.
    pub fn set_objective_blocks(&mut self, blocks: std::collections::BTreeSet<String>, areas: Vec<Shape>, cx: &mut Context<Self>) {
        if self.objective_blocks == blocks && self.objective_areas == areas {
            return;
        }
        self.objective_blocks = blocks;
        self.objective_areas = areas;
        if self.look == Look::XRay && self.xray_objectives {
            self.rebuild_terrain(cx);
        }
        cx.notify();
    }

    /// Shows only the objectives' blocks in X-ray, or goes back to hiding the most common.
    pub fn set_xray_objectives(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.xray_objectives == on {
            return;
        }
        self.xray_objectives = on;
        if self.look == Look::XRay {
            self.rebuild_terrain(cx);
        }
        self.changed(cx);
        cx.emit(ViewportEvent::LayersChanged);
    }

    /// Chooses what X-ray hides (`None` goes back to the most common blocks).
    pub fn set_xray_choice(&mut self, choice: Option<std::collections::BTreeSet<String>>, cx: &mut Context<Self>) {
        if self.xray_choice == choice {
            return;
        }
        self.xray_choice = choice;
        if self.look == Look::XRay {
            self.rebuild_terrain(cx);
        }
        self.changed(cx);
        cx.emit(ViewportEvent::LayersChanged);
    }

    /// Hides a block from X-ray, or shows it again.
    fn toggle_xray_block(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.xray_objectives {
            return;
        }
        let Some(mut set) = self.xray_hidden() else { return };
        if !set.remove(name) {
            set.insert(name.to_string());
        }
        self.set_xray_choice(Some(set), cx);
    }

    /// While X-ray is on: what it hides, with a list of the world's blocks to change that.
    fn xray_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let hidden = self.xray_hidden().unwrap_or_default();
        let counts = self.block_counts.clone();
        let open = self.xray_open;
        let only = self.xray_objectives;
        let summary = match &counts {
            Some(_) if only && self.objective_blocks.is_empty() && self.objective_areas.is_empty() => "No objectives in map.xml".into(),
            Some(c) if only => format!("Objectives only · {}", theme::plural(c.len() - hidden.len(), "block", "blocks")),
            Some(c) => format!("Hiding {} of {} blocks", hidden.len(), c.len()),
            None => "Counting blocks…".into(),
        };
        let head = div()
            .id("xray-head")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(32.))
            .px(px(theme::S3))
            .cursor_pointer()
            .child(div().font_weight(gpui::FontWeight::MEDIUM).child("X-ray"))
            .child(div().flex_1().text_size(px(12.)).text_color(color(theme::INK_2)).child(summary))
            .child(motion::chevron(SharedString::from(format!("xray-chev-{open}")), open, color(theme::INK_3)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.xray_open = !this.xray_open;
                cx.notify();
            }));
        let mut body = div().flex().flex_col();
        if let (true, Some(counts)) = (open, counts) {
            let total: u64 = counts.iter().map(|c| c.count).sum::<u64>().max(1);
            // Objectives only lists just what's shown; its choice comes from map.xml, not clicks.
            let rows = counts.iter().enumerate().filter(|(_, c)| !only || !hidden.contains(&c.name)).map(|(i, c)| {
                let off = hidden.contains(&c.name);
                let name = c.name.clone();
                let pct = c.count as f64 * 100. / total as f64;
                let share = if pct >= 1. { format!("{pct:.0}%") } else if pct >= 0.1 { format!("{pct:.1}%") } else { "<0.1%".into() };
                let mut words = c.name.replace('_', " ");
                if let Some(first) = words.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                div()
                    .id(("xray-block", i))
                    .flex()
                    .items_center()
                    .gap(px(theme::S2))
                    .h(px(26.))
                    .px(px(theme::S3))
                    .when(!only, |d| d.cursor_pointer().hover(|s| s.bg(color(theme::RAISED_2))))
                    .when(off, |d| d.text_color(color(theme::INK_3)))
                    .when(!off, |d| d.text_color(color(theme::INK)))
                    .child(div().size(px(10.)).flex_none().rounded(px(2.)).bg(rgb3(c.color, if off { 0.35 } else { 1. })))
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_size(px(12.)).child(words))
                    .child(mono(share).text_size(px(11.)).text_color(color(theme::INK_3)))
                    .when(!only, |d| {
                        d.child(icon(if off { "eye-off" } else { "eye" }, 14.).text_color(color(if off { theme::INK_3 } else { theme::INK_2 })))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(if off { "Hidden · click to show".into() } else { "Shown · click to hide".into() })).into())
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_xray_block(&name, cx)))
            });
            let choice = div()
                .flex_none()
                .flex()
                .m(px(theme::S2))
                .p(px(2.))
                .gap(px(2.))
                .rounded(px(theme::R))
                .bg(color(theme::RAISED))
                .child(theme::chip("xray-common", "Most common", !only).flex_1().justify_center().tooltip(|_, cx| cx.new(|_| Tooltip("Hide the blocks the map is mostly made of".into())).into()).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(|this, _, _, cx| this.set_xray_objectives(false, cx))))
                .child(theme::chip("xray-objectives", "Objectives only", only).flex_1().justify_center().tooltip(|_, cx| cx.new(|_| Tooltip("Show only wool, monument and core blocks, and flags, as map.xml names them".into())).into()).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(|this, _, _, cx| this.set_xray_objectives(true, cx))));
            body = body
                .border_t_1()
                .border_color(color(theme::HAIRLINE))
                .child(choice)
                .child(div().id("xray-list").flex_1().min_h(px(0.)).max_h(px(300.)).overflow_y_scroll().py(px(4.)).children(rows))
                .when(self.xray_choice.is_some() && !only, |d| {
                    d.child(
                        div().flex_none().border_t_1().border_color(color(theme::HAIRLINE)).p(px(theme::S2)).child(
                            theme::quiet_button("xray-auto", "undo", "Hide the most common again")
                                .tooltip(|_, cx| cx.new(|_| Tooltip("Go back to hiding the blocks the map is mostly made of".into())).into())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| this.set_xray_choice(None, cx))),
                        ),
                    )
                });
        }
        // The column it may fill stops above the Layers button; a long list scrolls.
        div().absolute().left(px(68.)).top(px(16.)).bottom(px(96.)).w(px(260.)).flex().flex_col().child(
            div()
                .id("xray-panel")
                .max_h(gpui::relative(1.))
                .flex()
                .flex_col()
                .rounded(px(theme::R))
                .overflow_hidden()
                .bg(theme::alpha(theme::SURFACE, 0.92))
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(head)
                .child(body.flex_1().min_h(px(0.))),
        )
        .into_any_element()
    }

    /// 0: every label, 1: only the selected region's, 2: none.
    fn label_mode(&self) -> usize {
        if !self.layers.labels { 2 } else if self.layers.labels_selected { 1 } else { 0 }
    }

    /// The camera as saved: target x, y, z, yaw, pitch, distance.
    pub fn camera_pose(&self) -> [f32; 6] {
        let c = self.camera;
        [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.distance]
    }

    /// The camera as saved, once the view has placed it (before that it's
    /// not where the map will open).
    pub fn placed_camera(&self) -> Option<[f32; 6]> {
        self.fitted.then(|| self.camera_pose())
    }

    /// Reports a moved camera, at most every half second; a move held back
    /// is reported once things settle.
    fn tell_camera(&mut self, cx: &mut Context<Self>) {
        if !self.fitted {
            return;
        }
        let pose = self.camera_pose();
        if self.camera_said.0 == Some(pose) {
            return;
        }
        let due = self.camera_said.1.is_none_or(|t| t.elapsed() >= Duration::from_millis(500));
        if due {
            self.camera_said = (Some(pose), Some(Instant::now()), false);
            cx.emit(ViewportEvent::CameraMoved);
        } else if !self.camera_said.2 {
            self.camera_said.2 = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(600)).await;
                let _ = this.update(cx, |v, cx| {
                    v.camera_said.2 = false;
                    v.camera_said.1 = None;
                    v.tell_camera(cx);
                });
            })
            .detach();
        }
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

    /// The middle of the loaded world (x, z), to the nearest half block.
    pub fn world_center(&self) -> [f64; 2] {
        let (a, b) = self.world_box();
        let c = (a + b) / 2.;
        [(c.x as f64 * 2.).round() / 2., (c.z as f64 * 2.).round() / 2.]
    }

    pub fn set_facings(&mut self, f: Vec<Facing>, cx: &mut Context<Self>) {
        if self.facings != f {
            self.facings = f;
            self.changed(cx);
        }
    }

    /// The selected region's spawn facing, if it's a spawn's region.
    pub fn selected_facing(&self) -> Option<Facing> {
        let el = self.selected?;
        self.facings.iter().find(|f| f.shape == el).copied()
    }

    /// Where a spawn's arrow starts (eye height over the middle of its floor) and how long it is.
    fn arrow_of(&self, f: &Facing) -> Option<(Vec3, f32)> {
        let s = self.shapes.iter().find(|s| s.element == f.shape)?;
        let flat = matches!(s.shape, Shape::Rectangle { .. } | Shape::Circle { .. });
        if !flat && !shape_is_bounded(&s.shape) {
            return None;
        }
        let (a, b) = shape_box(&s.shape, self.limit);
        let mid = (a + b) / 2.;
        let floor = if flat {
            // Flat shapes have no floor: stand on the ground in the middle.
            let (x, z) = (mid.x.floor() as i32, mid.z.floor() as i32);
            (self.voxels.min_y..self.voxels.max_y()).rev().find(|&y| self.voxels.get(x, y, z) != 0).map_or(a.y, |y| y as f32 + 1.)
        } else {
            a.y
        };
        let len = if flat { 4. } else { ((b - a).max_element() * 0.5).clamp(2.5, 8.) };
        Some((Vec3::new(mid.x, floor + 1.62, mid.z), len))
    }

    /// Marks the map centre (x, z) in the view, or clears the mark.
    pub fn set_center_mark(&mut self, at: Option<[f64; 2]>, cx: &mut Context<Self>) {
        if self.center_mark != at {
            self.center_mark = at;
            self.changed(cx);
        }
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
            .filter(|s| matches!(s.shape, Shape::Point(_)) && self.layers.shows(s))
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
        self.shapes
            .iter()
            .filter(|s| !matches!(s.shape, Shape::Point(_)) && self.layers.shows(s))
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
        // A spawn's arrow tip comes first, so it wins over a handle it overlaps.
        let mut out: Vec<(Handle, Vec3)> = self.selected_facing().and_then(|f| self.arrow_of(&f).map(|(o, len)| (Handle::Yaw, o + facing_dir(f.yaw, f.pitch) * len))).into_iter().collect();
        out.extend(self.shape_handles(s));
        out
    }

    fn shape_handles(&self, s: &MapShape) -> Vec<(Handle, Vec3)> {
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
        // Turning a spawn's facing by its arrow tip.
        if let Some(Drag::Handle { element, handle: Handle::Yaw, first, .. }) = &self.drag {
            let (el, first) = (*element, *first);
            let Some((o, dir)) = ray else { return };
            let Some(f) = self.facings.iter().find(|f| f.shape == el).copied() else { return };
            let Some((origin, _)) = self.arrow_of(&f) else { return };
            let Some(hit) = ray_plane_y(o, dir, origin.y) else { return };
            let d = hit - origin;
            if d.x.abs() + d.z.abs() < 0.2 {
                return;
            }
            // 15° steps; hold Option for single degrees.
            let step = if e.modifiers.alt { 1. } else { 15. };
            let mut yaw = (yaw_of(d.x, d.z) / step).round() * step;
            if yaw <= -180. {
                yaw += 360.;
            }
            if yaw != f.yaw || first {
                if let Some(Drag::Handle { first, .. }) = &mut self.drag {
                    *first = false;
                }
                self.status = Some(format!("Facing {} ({}°) · hold Option for single degrees", compass(yaw), yaw));
                cx.emit(ViewportEvent::Face { spawn: f.spawn, yaw, pitch: None, first });
            }
            return;
        }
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
                let step = if self.snap_half { 0.5 } else { 1. };
                let shape = reshape(*start, *handle, *grab, hit, vertical, step);
                if shape != *start || !*first {
                    let ev = ViewportEvent::Reshape { element: *element, shape, first: *first };
                    *first = false;
                    self.status = Some(format!("{} · snap {}{}", handle_label(*handle), if step < 1. { "½ block" } else { "1 block" }, if vertical { "" } else { " · hold Shift to move up and down" }));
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
                    Handle::Yaw => "Drag to turn which way players face",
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

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.platform || k.modifiers.control {
            return;
        }
        // W A S D move the camera over the map, Q and E down and up, for as long as they're held.
        if WALK_KEYS.contains(&k.key.as_str()) {
            if self.held.insert(k.key.clone()) {
                self.walk_last = Some(std::time::Instant::now());
                window.refresh();
            }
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
            "g" => self.set_tool(DrawTool::Sphere, cx),
            "n" => self.toggle_snap(cx),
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

    fn on_key_up(&mut self, e: &gpui::KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.held.remove(&e.keystroke.key) {
            cx.notify();
        }
    }

    /// Moves the camera for the walk keys held since the last frame.
    fn walk(&mut self, window: &mut Window) {
        if self.held.is_empty() {
            self.walk_last = None;
            return;
        }
        // Keys let go while focus was elsewhere would otherwise keep walking.
        if !self.focus.is_focused(window) {
            self.held.clear();
            self.walk_last = None;
            return;
        }
        let now = std::time::Instant::now();
        let dt = self.walk_last.map_or(0., |t| (now - t).as_secs_f32()).min(0.1);
        self.walk_last = Some(now);
        let axis = |pos: &str, neg: &str| (self.held.contains(pos) as i32 - self.held.contains(neg) as i32) as f32;
        self.camera.walk(axis("w", "s"), axis("d", "a"), axis("e", "q"), dt);
        window.request_animation_frame();
    }

    pub fn toggle_snap(&mut self, cx: &mut Context<Self>) {
        self.snap_half = !self.snap_half;
        self.status = Some(if self.snap_half { "Moving snaps to half blocks (N)".into() } else { "Moving snaps to whole blocks (N)".into() });
        cx.notify();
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
            if !self.layers.shows(s) {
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
        if self.layers.spawns {
            for f in &self.facings {
                let Some((o, len)) = self.arrow_of(f) else { continue };
                let selected = self.selected == Some(f.shape);
                let rgb = self.shapes.iter().find(|s| s.element == f.shape).map(|s| shape_color(s, &self.team_colors)).unwrap_or([255, 255, 255]);
                let col = if selected { [255, 255, 255, 255] } else { [rgb[0], rgb[1], rgb[2], 230] };
                let dir = facing_dir(f.yaw, f.pitch);
                let tip = o + dir * len;
                let side = dir.cross(Vec3::Y).normalize_or(Vec3::X) * 0.45;
                let back = tip - dir * 0.9;
                mesh::push_line(&mut lines, o, tip, col);
                mesh::push_line(&mut lines, tip, back + side, col);
                mesh::push_line(&mut lines, tip, back - side, col);
                // A ring at the start, so the arrow reads from far off.
                for k in 0..12 {
                    let (a0, a1) = (k as f32 / 12. * std::f32::consts::TAU, (k + 1) as f32 / 12. * std::f32::consts::TAU);
                    mesh::push_line(&mut lines, o + Vec3::new(a0.cos(), 0., a0.sin()) * 0.3, o + Vec3::new(a1.cos(), 0., a1.sin()) * 0.3, col);
                }
            }
        }
        if let Some([x, z]) = self.center_mark {
            let y = self.y_range.1.min(self.slice_max) as f32 + 1.05;
            let (x, z) = (x as f32, z as f32);
            let col = [255, 214, 102, 220];
            mesh::push_line(&mut lines, Vec3::new(x - 3., y, z), Vec3::new(x + 3., y, z), col);
            mesh::push_line(&mut lines, Vec3::new(x, y, z - 3.), Vec3::new(x, y, z + 3.), col);
            mesh::push_line(&mut lines, Vec3::new(x, y - 2., z), Vec3::new(x, y + 6., z), col);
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

    /// A fixed, near-isometric picture of the map for `map.png`: seen from
    /// the south-east at about 35°, framed to `area` (x0, z0, x1, z1 in
    /// blocks; the whole world if `None`), drawn at four times `w`×`h` and
    /// scaled down for smooth edges. `None` until the 3D view has started.
    pub fn render_map_image(&mut self, area: Option<(i32, i32, i32, i32)>, w: u32, h: u32) -> Option<image::RgbaImage> {
        const SS: u32 = 4;
        let (mut a, mut b) = self.world_box();
        if let Some((x0, z0, x1, z1)) = area {
            a.x = x0 as f32;
            a.z = z0 as f32;
            b.x = x1 as f32;
            b.z = z1 as f32;
        }
        // Long lens from far away: close to isometric, without its distortion.
        let mut cam = Camera { target: (a + b) / 2., yaw: 45f32.to_radians(), pitch: 35f32.to_radians(), distance: 1., fov_y: 8f32.to_radians() };
        let aspect = w as f32 / h as f32;
        let corners: Vec<Vec3> = (0..8).map(|i| Vec3::new(if i & 1 == 0 { a.x } else { b.x }, if i & 2 == 0 { a.y } else { b.y }, if i & 4 == 0 { a.z } else { b.z })).collect();
        // Fit the box's outline in the picture, centred.
        let dir = cam.offset().normalize();
        let right = Vec3::Y.cross(dir).normalize();
        let up = dir.cross(right);
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        let mut depth = 0f32;
        for c in &corners {
            let d = *c - cam.target;
            let p = Vec2::new(d.dot(right), d.dot(up));
            lo = lo.min(p);
            hi = hi.max(p);
            depth = depth.max(d.dot(dir).abs());
        }
        let mid = (lo + hi) / 2.;
        cam.target += right * mid.x + up * mid.y;
        let half = ((hi.y - lo.y) / 2.).max((hi.x - lo.x) / 2. / aspect) * 1.06;
        cam.distance = half / (cam.fov_y / 2.).tan() + depth;
        // Start the renderer if the 3D view hasn't been shown yet.
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new().map_err(|e| format!("{e:#}")));
        }
        let Some(Ok(gpu)) = &mut self.gpu else { return None };
        if let Some(mesh) = self.mesh.take() {
            gpu.upload_terrain(&mesh.vertices, &mesh.indices, &mesh.translucent);
            // A rebuilt mesh shares the textures already on the GPU.
            if let Some(atlas) = mesh.atlas.as_ref().filter(|_| !self.atlas_on_gpu) {
                gpu.set_atlas(atlas);
                self.atlas_on_gpu = true;
            }
        }
        let vp = cam.view_proj(aspect);
        let uniforms = Uniforms {
            view_proj: vp.to_cols_array_2d(),
            eye: cam.eye().extend(1.).into(),
            // Everything shown, no fog.
            params: [self.y_range.1 as f32 + 1., 1e7, 2e7, 0.],
            fog_color: [0.753, 0.847, 1.0, 1.],
            inv_view_proj: vp.inverse().to_cols_array_2d(),
        };
        let mut pixels = gpu.render(w * SS, h * SS, &uniforms, [0.753, 0.847, 1.0], &[], &[]).ok()?;
        // The GPU writes BGRA.
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let big = image::RgbaImage::from_raw(w * SS, h * SS, pixels)?;
        // The view's own frame is drawn again with the next render.
        self.cache = None;
        Some(image::imageops::resize(&big, w, h, image::imageops::FilterType::Triangle))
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
            // A rebuilt mesh shares the textures already on the GPU.
            if let Some(atlas) = mesh.atlas.as_ref().filter(|_| !self.atlas_on_gpu) {
                gpu.set_atlas(atlas);
                self.atlas_on_gpu = true;
            }
        }
        let cam = self.camera;
        let fog_start = cam.distance * 1.5 + 64.;
        let schematic = self.look == Look::Schematic;
        let vp = cam.view_proj(w as f32 / h as f32);
        // Textured blocks fade into the sky's horizon; the schematic look stays on the dark background.
        let fog = if schematic { [0.059, 0.067, 0.082, 1.] } else { [0.753, 0.847, 1.0, 1.] };
        let uniforms = Uniforms {
            view_proj: vp.to_cols_array_2d(),
            eye: cam.eye().extend(1.).into(),
            params: [self.slice_max as f32 + 1., fog_start, fog_start + 600., if schematic { 1. } else { 0. }],
            fog_color: fog,
            inv_view_proj: vp.inverse().to_cols_array_2d(),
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
        Handle::Yaw => "Facing",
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
/// The shape after dragging `handle` from `grab` to `hit`, snapped to `step` blocks.
fn reshape(start: Shape, handle: Handle, grab: Vec3, hit: Vec3, vertical: bool, step: f64) -> Shape {
    let snap_half = |v: f32| ((v * 2.).round() / 2.) as f64;
    let snap = |v: f32| (v as f64 / step).round() * step;
    match (start, handle) {
        (Shape::Cuboid { mut min, mut max }, Handle::Corner(bits)) => {
            let lo = [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])];
            let hi = [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])];
            min = lo;
            max = hi;
            let axes: &[usize] = if vertical { &[1] } else { &[0, 2] };
            for &axis in axes {
                let v = snap(hit[axis]);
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
            let d = [snap(d.x), snap(d.y), snap(d.z)];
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
            let y = snap(hit.y);
            let (lo, hi) = if matches!(handle, Handle::Height) { (lo, y.max(lo + step)) } else { (y.min(hi - step), hi) };
            let mut min = [min[0].min(max[0]), lo, min[2].min(max[2])];
            let mut max = [min[0].max(max[0]), hi, min[2].max(max[2])];
            (min[0], max[0]) = (min[0].min(max[0]), min[0].max(max[0]));
            (min[2], max[2]) = (min[2].min(max[2]), min[2].max(max[2]));
            Shape::Cuboid { min, max }
        }
        (Shape::Cylinder { base, radius, .. }, Handle::Height) => Shape::Cylinder { base, radius, height: snap(hit.y - base[1] as f32).max(step) },
        (s, _) => s,
    }
}

// --- View ------------------------------------------------------------------

impl Render for Viewport {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tell_camera(cx);
        self.walk(window);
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
            gpui::deferred(gpui::anchored().snap_to_window_with_margin(px(8.)).child(div().ml(px(44.)).mt(px(-36.)).occlude().child(motion::popover(menu, "shape-menu")))).with_priority(1)
        });
        let half = self.snap_half;
        let snap_button = div()
            .id("tool-snap")
            .size(px(36.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme::R))
            .cursor_pointer()
            .font_family(theme::MONO)
            .text_size(px(13.))
            .when(half, |d| d.bg(color(theme::ACCENT_FILL)).text_color(color(theme::ACCENT)))
            .when(!half, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED_2))))
            .active(|s| s.opacity(0.8))
            .child(if half { "½" } else { "1" })
            .tooltip(move |_, cx| cx.new(|_| Tooltip(if half { "Moving snaps to half blocks · click for whole blocks (N)".into() } else { "Moving snaps to whole blocks · click for half blocks (N)".into() })).into())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_snap(cx)));
        let tools = [select.into_any_element(), div().relative().child(shape_button).children(shape_menu).into_any_element(), div().mx(px(6.)).my(px(2.)).h(px(1.)).bg(color(theme::HAIRLINE)).into_any_element(), snap_button.into_any_element()];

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
            .on_key_up(cx.listener(Self::on_key_up))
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
            // A spawn's facing, when its region is selected.
            .children(self.selected_facing().map(|f| {
                let cam = self.camera;
                panel(div().absolute().top(px(12.)).left(px(64.)).rounded(px(theme::R)).pl(px(10.)).pr(px(4.)).h(px(36.)).flex().items_center().gap(px(10.)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(icon("direction", 15.).text_color(color(theme::INK_2)))
                    .child(div().text_color(color(theme::INK)).child(format!("Faces {} · yaw {}° · pitch {}°", compass(f.yaw), pgm_xml::regions::format_num(f.yaw), pgm_xml::regions::format_num(f.pitch))))
                    .child(
                        theme::quiet_button("face-camera", "target", "Use camera direction")
                            .tooltip(|_, cx| cx.new(|_| Tooltip("Players here will face where the camera looks · drag the arrow tip to turn".into())).into())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let mut yaw = (180. - (cam.yaw as f64).to_degrees()).round();
                                yaw = yaw.rem_euclid(360.);
                                if yaw > 180. {
                                    yaw -= 360.;
                                }
                                let pitch = (cam.pitch as f64).to_degrees().round().clamp(-90., 90.);
                                cx.emit(ViewportEvent::Face { spawn: f.spawn, yaw, pitch: Some(pitch), first: true });
                            })),
                    )
            }))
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
            .when(self.look == Look::XRay, |d| d.child(self.xray_panel(cx)))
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
            // Compass: which way the camera faces, as a Minecraft yaw. Click to square up.
            .child({
                let yaw = mc_yaw(self.camera.yaw);
                let tip = SharedString::from(format!("Facing {} · yaw {}° · click to turn to the nearest side", compass(yaw), format_yaw(yaw)));
                panel(div().absolute().right(px(16.)).bottom(px(12.)).rounded(px(theme::R)))
                    .child(
                        div()
                            .id("compass")
                            .h(px(32.))
                            .pl(px(6.))
                            .pr(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(theme::R))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .active(|s| s.opacity(0.8))
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |b, _, window, _| {
                                        let c = b.center();
                                        let r = b.size.width / 2.;
                                        // The ring, with north marked at the top.
                                        window.paint_quad(gpui::quad(b, r, gpui::transparent_black(), px(1.), color(theme::HAIRLINE_STRONG), Default::default()));
                                        window.paint_quad(gpui::fill(Bounds::new(point(c.x - px(1.), b.top() + px(1.)), size(px(2.), px(3.))), color(theme::INK_3)));
                                        // The needle points where the camera looks, north up.
                                        let d = facing_dir(yaw, 0.);
                                        let (dx, dy) = (d.x, d.z);
                                        let len = f32::from(r) - 4.;
                                        let mut nb = PathBuilder::stroke(px(2.));
                                        nb.move_to(point(c.x - px(dx * 3.), c.y - px(dy * 3.)));
                                        nb.line_to(point(c.x + px(dx * len), c.y + px(dy * len)));
                                        if let Ok(path) = nb.build() {
                                            window.paint_path(path, color(theme::ACCENT));
                                        }
                                    },
                                )
                                .size(px(20.)),
                            )
                            .child(div().w(px(34.)).text_right().font_family(theme::MONO).text_size(px(11.)).text_color(color(theme::INK)).child(format!("{}°", format_yaw(yaw))))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let q = std::f32::consts::FRAC_PI_2;
                                this.camera.yaw = (this.camera.yaw / q).round() * q;
                                cx.notify();
                            })),
                    )
            })
            // Status.
            .child(
                panel(div().absolute().left(px(100.)).bottom(px(12.)).rounded(px(theme::R)).px(px(10.)).py(px(6.)).flex().gap(px(14.)).font_family(theme::MONO).text_size(px(11.)).text_color(color(theme::INK)))
                    .map(|d| match hover {
                        Some((xyz, chunk, block)) => d.child(xyz).child(div().text_color(color(theme::MUTED)).child(chunk)).child(div().text_color(color(theme::MUTED)).child(block)),
                        // Idle: just the frame time; the controls and GPU are in its tooltip.
                        None => d.child(div().text_color(color(theme::INK_3)).child(gpu_info.rsplit(" · ").next().unwrap_or("").to_string())),
                    })
                    .when_some(self.status.clone(), |d, s| d.child(div().text_color(color(theme::INK_2)).child(s)))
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
                if let Some(c) = view.restore_camera.take() {
                    view.camera.target = Vec3::new(c[0], c[1], c[2]);
                    (view.camera.yaw, view.camera.pitch, view.camera.distance) = (c[3], c[4], c[5]);
                }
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
                if !view.layers.shows(s) {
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
        let s = reshape(start, Handle::Corner(7), Vec3::new(4., 4., 4.), Vec3::new(6.2, 4., 5.6), false, 1.);
        assert_eq!(s, Shape::Cuboid { min: [0., 0., 0.], max: [6., 4., 6.] });
        let s = reshape(start, Handle::Corner(7), Vec3::new(4., 4., 4.), Vec3::new(9., 7.4, 9.), true, 1.);
        assert_eq!(s, Shape::Cuboid { min: [0., 0., 0.], max: [4., 7., 4.] });
        let s = reshape(start, Handle::Corner(0), Vec3::ZERO, Vec3::new(-2., 0., 1.), false, 1.);
        let _ = s;
        // The top face handle raises only the top, and never below the bottom.
        let flat = Shape::Cuboid { min: [0., 18., 0.], max: [28., 19., 18.] };
        assert_eq!(reshape(flat, Handle::Height, Vec3::new(14., 19., 9.), Vec3::new(14., 30.2, 9.), true, 1.), Shape::Cuboid { min: [0., 18., 0.], max: [28., 30., 18.] });
        assert_eq!(reshape(flat, Handle::Height, Vec3::new(14., 19., 9.), Vec3::new(14., 5., 9.), true, 1.), Shape::Cuboid { min: [0., 18., 0.], max: [28., 19., 18.] });
        assert_eq!(reshape(flat, Handle::Bottom, Vec3::new(14., 18., 9.), Vec3::new(14., 10., 9.), true, 1.), Shape::Cuboid { min: [0., 10., 0.], max: [28., 19., 18.] });
        let s = reshape(start, Handle::Corner(0), Vec3::ZERO, Vec3::new(-2., 0., 1.), false, 1.);
        assert_eq!(s, Shape::Cuboid { min: [-2., 0., 1.], max: [4., 4., 4.] });
    }

    #[test]
    fn half_block_snapping() {
        let start = Shape::Cuboid { min: [0., 0., 0.], max: [4., 4., 4.] };
        assert_eq!(reshape(start, Handle::Corner(7), Vec3::new(4., 4., 4.), Vec3::new(6.3, 4., 5.6), false, 0.5), Shape::Cuboid { min: [0., 0., 0.], max: [6.5, 4., 5.5] });
        let p = Shape::Point([1.5, 2., 1.5]);
        assert_eq!(reshape(p, Handle::Center, Vec3::ZERO, Vec3::new(0.7, 0., 0.2), false, 0.5), Shape::Point([2., 2., 1.5]));
    }
}
