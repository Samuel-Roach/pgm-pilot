//! The window's root view: the welcome screen, then a world with its map.xml.
//!
//! The XML text is the single source of truth. The 3D view, the map, the
//! outliner and every form read from the parsed tree after each edit, and
//! write back with range edits through the editor, so typing and clicking
//! stay in sync both ways. The panels for each mode live in `panels/`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AnimationExt, SharedString, 
    App, Context, Entity, FocusHandle, Focusable, MouseButton, PathPromptOptions, Subscription, Window, actions, div,
    prelude::*, px,
};
use pgm_world::topdown::{TopDown, render_top_down};
use pgm_world::voxels::{Voxels, load_voxels};
use pgm_world::{LevelDat, read_level_dat};
use pgm_xml::edit::set_attr;
use pgm_xml::model::{self, Shape};
use pgm_xml::pgm::{self, FeatureIndex, Namespace, RenameError};
use pgm_xml::regions;
use pgm_xml::syntax::Severity;
use pgm_xml::{Document, NodeId};

use crate::editor::{Redo, Undo, XmlEditor};
use crate::icons::icon;
use crate::line_input::LineInput;
use crate::map_view::{MapEvent, MapView, Tool, ViewMode};
use crate::templates::TEMPLATES;
use crate::theme::{self, color, plural};
use crate::viewport::mesh::{TerrainMesh, build_terrain};
use crate::viewport::{DrawTool, Look, Viewport, ViewportEvent};
use crate::{mojang, recent};

actions!(pilot, [OpenWorld, SaveMap, SaveMapAs, CloseWorld, ShowPrune, ShowRegions, ShowMeta, ShowXml, ShowExport]);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Prune,
    Regions,
    Meta,
    Xml,
    Export,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Prune, Mode::Regions, Mode::Meta, Mode::Xml, Mode::Export];
    /// The name in the top bar of a narrow window.
    pub fn tiny_label(self) -> &'static str {
        match self {
            Mode::Regions => "3D",
            Mode::Meta => "Modules",
            m => m.label(),
        }
    }
    /// The name in the top bar.
    pub fn short_label(self) -> &'static str {
        match self {
            Mode::Meta => "Modules",
            m => m.label(),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Prune => "Prune",
            Mode::Regions => "Regions",
            Mode::Meta => "Metadata & Modules",
            Mode::Xml => "XML",
            Mode::Export => "Export",
        }
    }
}

/// What the centre of Regions mode shows (the Layers panel's views).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Render,
    Map,
    Height,
    Schematic,
    XRay,
}

impl View {
    /// In the Layers picker's order: the 3D views, then the flat ones.
    pub const ALL: [View; 5] = [View::Render, View::Schematic, View::XRay, View::Map, View::Height];
    pub fn label(self) -> &'static str {
        match self {
            View::Render => "Render",
            View::Map => "Map",
            View::Height => "Height",
            View::Schematic => "Schematic",
            View::XRay => "X-ray",
        }
    }
    pub fn is_3d(self) -> bool {
        matches!(self, View::Render | View::Schematic | View::XRay)
    }
}

/// What the XML dock under the viewport shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockTab {
    Xml,
    Problems,
    Outline,
}

/// What is selected, stable across re-parses: an id if it has one, else its position.
#[derive(Clone, PartialEq)]
pub struct Selection {
    pub start: usize,
    pub kind: String,
    pub id: Option<String>,
}

pub struct Project {
    pub world: PathBuf,
    pub level: Option<LevelDat>,
    pub top: Arc<TopDown>,
    pub map: Entity<MapView>,
    pub viewport: Entity<Viewport>,
    pub editor: Option<Entity<XmlEditor>>,
    pub xml_path: PathBuf,
    /// map.xml as it was when opened (empty for a new one): what Changes compares with.
    pub original: String,
    pub world_bytes: u64,
}

/// What the welcome screen found in a folder before opening it.
#[derive(Clone)]
pub struct WorldCheck {
    pub path: PathBuf,
    pub level: Option<LevelDat>,
    pub dimension: Option<pgm_world::Dimension>,
    pub region_files: usize,
    pub bytes: u64,
    pub xml: Option<(Option<String>, Option<String>)>,
}

pub enum Screen {
    Welcome(Option<WorldCheck>),
    Loading(PathBuf),
    Open(Box<Project>),
}

pub struct Problem {
    pub offset: usize,
    pub message: String,
    pub error: bool,
}

pub struct Workspace {
    pub focus: FocusHandle,
    pub screen: Screen,
    pub mode: Mode,
    pub view: View,
    pub dock: DockTab,
    pub layers_open: bool,
    /// The Layers button is being pressed, so the open panel doesn't take it as a click outside.
    pub layers_button_down: bool,
    pub selection: Option<Selection>,
    pub attr_inputs: Vec<(String, Entity<LineInput>)>,
    pub bound_inputs: Vec<Entity<LineInput>>,
    pub id_input: Entity<LineInput>,
    pub meta_inputs: Vec<(&'static str, Entity<LineInput>)>,
    pub team_inputs: Vec<(String, [Entity<LineInput>; 4])>,
    pub author_input: Entity<LineInput>,
    /// Whether people added by name go in `<contributors>` rather than `<authors>`.
    pub add_as_contributor: bool,
    /// The order people are listed in Map info, by UUID or name.
    pub people_order: Vec<String>,
    /// The month the created-date calendar shows.
    pub date_month: (i32, u32),
    pub outline_filter: Entity<LineInput>,
    /// The folder an export writes; picked with the system's save dialog.
    pub export_dest: PathBuf,
    pub rename: Entity<LineInput>,
    pub rename_target: Option<(Namespace, String)>,
    /// The proto upgrade's plan is shown in the XML view.
    pub upgrade_open: bool,
    /// What the last proto upgrade did, shown until dismissed.
    pub upgrade_report: Option<pgm_xml::protos::Upgrade>,
    /// The map's include files and where they were found.
    pub includes: crate::includes::IncludeState,
    /// An include shown read-only in the XML view, in place of map.xml.
    pub include_view: Option<(String, Entity<XmlEditor>)>,
    /// The public includes are being downloaded.
    pub includes_downloading: bool,
    /// What changed in map.xml since it was opened.
    pub xml_changes: std::sync::Arc<crate::diff::Changes>,
    /// The XML view shows Changes, not the editor.
    pub xml_show_changes: bool,
    pub show_suggestions: bool,
    /// The open section in Metadata & Modules: `info`, `teams` or a module tag.
    pub meta_section: String,
    /// Inputs of module forms, keyed by element path and attribute (`7.2@team`) or `7.2#text`.
    pub module_inputs: HashMap<String, Entity<LineInput>>,
    /// Rows whose open/closed state differs from their default.
    pub module_toggled: HashSet<String>,
    /// Rows closing right now, kept on screen while their body folds away.
    pub rows_closing: HashSet<String>,
    /// Each open row body's last measured height, so it can fold and unfold smoothly.
    pub row_heights: std::rc::Rc<std::cell::RefCell<HashMap<String, f32>>>,
    /// Unset fields the user chose to fill in.
    pub module_pending: HashSet<String>,
    /// The open option picker, by field key.
    pub module_popup: Option<String>,
    /// A picker that is closing, kept on screen for its exit transition.
    pub popup_exit: Option<String>,
    /// The picker just closed by a click outside it, and when.
    pub popup_closed: Option<(String, std::time::Instant)>,
    /// The selected kit slot: the kit's path and the slot key (`0`–`35`, `helmet`…).
    pub kit_sel: Option<(String, String)>,
    /// Where the selection ring was before, so it can move to the new slot.
    pub kit_ring_from: Option<String>,
    pub kit_flight: Option<crate::panels::kit::Flight>,
    /// The switch the user just flipped, and the animation count when they did,
    /// so only it animates, once (redrawing later doesn't replay it).
    pub flip: Option<(String, u64, std::time::Instant)>,
    /// Something that just succeeded and pulses once.
    pub pulse: Option<String>,
    /// Outliner groups folded away, and groups hidden from the 3D view.
    pub outline_collapsed: std::collections::HashSet<String>,
    pub outline_hidden: std::collections::HashSet<String>,
    /// Composite regions opened in the outliner to show their members.
    pub outline_open: std::collections::HashSet<String>,
    /// Folders, hidden regions and the map centre, kept beside the world.
    /// Export the whole world folder, not just what PGM loads.
    pub export_everything: bool,
    /// Also pack the export into a .zip beside the folder.
    pub export_zip: bool,
    /// Which picture becomes map.png.
    pub map_png: crate::panels::export::MapPng,
    /// The rendered map.png, for the kept chunks it was drawn from.
    pub map_render: Option<(usize, image::RgbaImage, std::sync::Arc<gpui::RenderImage>)>,
    pub prefs: crate::map_prefs::MapPrefs,
    /// The view settings as last saved, to save again only when they change.
    view_saved: crate::map_prefs::ViewPrefs,
    /// The outliner's right-click menu: the region's id and where it opened.
    pub region_context: Option<(String, gpui::Point<gpui::Pixels>)>,
    /// A folder's right-click menu: its index and where it opened.
    pub folder_context: Option<(usize, gpui::Point<gpui::Pixels>)>,
    /// The module sidebar's right-click menu: the module's tag and where it opened.
    pub module_context: Option<(String, gpui::Point<gpui::Pixels>)>,
    /// A region dropped on another, asking how to combine them: (dropped, target).
    pub combine_drop: Option<(Vec<String>, String)>,
    /// Regions picked with Ctrl/Cmd or Shift in the outliner, in order; empty for a single selection.
    pub region_multi: Vec<String>,
    /// Where a Shift-click range starts: the region clicked last.
    pub region_anchor: Option<String>,
    /// While a region is dragged in the outliner: the row under it, and where on that row.
    pub region_drop_hint: Option<(String, crate::panels::outliner::DropZone)>,
    /// The folder being renamed, and its name field.
    pub folder_rename: Option<usize>,
    pub folder_input: Entity<LineInput>,
    /// Ends a folder rename when its field loses focus.
    _folder_blur: Option<Subscription>,
    pub center_input: Entity<LineInput>,
    /// Whether the map.xml dock under the 3D view is folded down to its tabs.
    pub dock_collapsed: bool,
    /// The map.xml panel's width, and a resize in progress (pointer x, width at the start).
    pub xml_w: f32,
    pub xml_drag: Option<(f32, f32)>,
    /// Bumped each time map.xml opens, to replay its entrance only then.
    pub xml_anim: usize,
    /// The message the toast last showed, and a count of messages shown.
    pub toast_shown: Option<String>,
    /// Set by the tab strip: shows a world that's already open in another tab.
    pub already_open: Option<Rc<dyn Fn(&Path, &mut Window, &mut App) -> bool>>,
    /// Width of field names in module forms; narrower in the region inspector.
    pub field_label_w: f32,
    /// How far the form being drawn is indented, to narrow its labels by.
    pub field_indent: f32,
    /// The scroll of the module pages (also set by PGM_PILOT_SCROLL, for screenshots).
    pub meta_scroll: gpui::ScrollHandle,
    /// After a row near the bottom closes, the page keeps at least this height, so
    /// the view doesn't jump; it gives way as the page is scrolled back up.
    pub scroll_hold: Option<f32>,
    /// The open menu's list scroll. A closing menu is drawn again for its fade-out;
    /// sharing this keeps it where it was instead of jumping back to the top.
    pub menu_scroll: gpui::ScrollHandle,
    pub toast_n: usize,
    /// Bumped on every change; the recovery copy is written once it settles.
    autosave_n: usize,
    /// The text last written as the recovery copy, so unchanged text isn't rewritten.
    recovery_written: Option<u64>,
    /// Whether the map.xml panel is shown beside the module forms.
    pub xml_open: bool,
    /// Bumped on each animated change, to give animations fresh ids.
    pub seq: u64,
    /// The tab the mode underline is moving from.
    pub tab_from: Option<usize>,
    pub message: Option<(String, bool)>,
    pub author_names: HashMap<String, String>,
    /// Each author's face from their skin, by UUID; `None` once asked with no skin to show.
    pub author_heads: HashMap<String, Option<std::sync::Arc<gpui::RenderImage>>>,
    pub recent: Vec<PathBuf>,
    pub start_fresh: bool,
    _subs: Vec<Subscription>,
    _editor_sub: Option<Subscription>,
}

pub fn input(
    placeholder: &str,
    mono: bool,
    cx: &mut Context<Workspace>,
    on_submit: impl Fn(&mut Workspace, String, &mut Window, &mut Context<Workspace>) + 'static,
) -> Entity<LineInput> {
    let weak = cx.entity().downgrade();
    let on_submit = Rc::new(on_submit);
    cx.new(|cx| {
        let mut i = LineInput::new(placeholder, cx);
        i.mono = mono;
        i.on_submit = Some(Rc::new(move |text, window, cx| {
            let f = on_submit.clone();
            let _ = weak.update(cx, |this, cx| f(this, text, window, cx));
        }));
        i
    })
}

fn dir_size(path: &Path) -> u64 {
    std::fs::read_dir(path)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() => dir_size(&e.path()),
                    _ => e.metadata().map(|m| m.len()).unwrap_or(0),
                })
                .sum()
        })
        .unwrap_or(0)
}

pub fn check_world(path: &Path) -> WorldCheck {
    let level = read_level_dat(&path.join("level.dat")).ok();
    let region = pgm_world::find_region_dir(path);
    let region_files = region
        .as_ref()
        .and_then(|(_, d)| std::fs::read_dir(d).ok())
        .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "mca")).count())
        .unwrap_or(0);
    let xml = std::fs::read_to_string(path.join("map.xml")).ok().map(|text| {
        let doc = Document::parse(&text);
        let m = model::meta(&doc);
        (m.name, m.proto)
    });
    WorldCheck { path: path.to_path_buf(), level, dimension: region.map(|(d, _)| d), region_files, bytes: dir_size(path), xml }
}

impl Workspace {
    pub fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let meta_inputs: Vec<(&'static str, Entity<LineInput>)> = ["name", "version", "objective"]
            .into_iter()
            .map(|tag| (tag, input(tag, tag == "version", cx, move |this, text, _, cx| this.edit_doc(cx, |doc| model::set_header_text(doc, tag, text.trim()).into_iter().collect()))))
            .collect();
        let bound_inputs: Vec<Entity<LineInput>> = (0..8).map(|i| input("", true, cx, move |this, text, _, cx| this.set_bound(i, text, cx))).collect();
        let id_input = input("id", true, cx, |this, text, _, cx| this.rename_selected(text, cx));
        let author_input = input("Add by Minecraft username", false, cx, |this, text, _, cx| this.add_author(text, cx));
        let outline_filter = input("Filter regions, teams, kits…", false, cx, |_, _, _, cx| cx.notify());
        let rename = input("new id", true, cx, |this, text, _, cx| this.do_rename(text, cx));
        // These run an action, so they wait for Enter rather than saving on blur.
        for i in [&author_input, &outline_filter, &rename] {
            i.update(cx, |i, _| i.commit_on_blur = false);
        }
        // What each accepts; anything else shakes and isn't saved.
        use crate::panels::modules::checked;
        use crate::validate as v;
        let check = |f: fn(&str) -> bool| Some(Rc::new(f) as v::Check);
        for (tag, i) in &meta_inputs {
            if *tag == "version" {
                checked(i, check(v::version), cx);
            }
        }
        for i in &bound_inputs {
            checked(i, check(v::number), cx);
            i.update(cx, |i, _| i.centered = true);
        }
        checked(&id_input, check(v::id), cx);
        checked(&rename, check(v::id), cx);
        checked(&author_input, check(v::username), cx);
        let mut this = Workspace {
            focus: cx.focus_handle(),
            screen: Screen::Welcome(None),
            mode: Mode::Regions,
            view: View::Render,
            dock: DockTab::Xml,
            layers_open: false,
            layers_button_down: false,
            selection: None,
            attr_inputs: Vec::new(),
            bound_inputs,
            id_input,
            meta_inputs,
            team_inputs: Vec::new(),
            author_input,
            add_as_contributor: false,
            people_order: Vec::new(),
            date_month: { let (y, m, _) = crate::dates::today(); (y, m) },
            outline_filter,
            export_dest: PathBuf::new(),
            rename,
            rename_target: None,
            upgrade_open: false,
            includes: Default::default(),
            include_view: None,
            includes_downloading: false,
            xml_changes: Default::default(),
            xml_show_changes: false,
            upgrade_report: None,
            show_suggestions: false,
            meta_section: "info".into(),
            module_inputs: HashMap::new(),
            module_toggled: HashSet::new(),
            rows_closing: HashSet::new(),
            row_heights: Default::default(),
            module_pending: HashSet::new(),
            module_popup: None,
            popup_exit: None,
            popup_closed: None,
            kit_sel: None,
            kit_ring_from: None,
            kit_flight: None,
            flip: None,
            pulse: None,
            xml_open: false,
            toast_shown: None,
            already_open: None,
            field_label_w: theme::LABEL_W,
            field_indent: 0.,
            meta_scroll: gpui::ScrollHandle::new(),
            scroll_hold: None,
            menu_scroll: gpui::ScrollHandle::new(),
            toast_n: 0,
            autosave_n: 0,
            recovery_written: None,
            xml_w: 480.,
            xml_drag: None,
            xml_anim: 0,
            dock_collapsed: crate::ui_prefs::load().dock_collapsed,
            outline_collapsed: Default::default(),
            outline_hidden: Default::default(),
            outline_open: Default::default(),
            export_everything: false,
            export_zip: false,
            map_png: Default::default(),
            map_render: None,
            prefs: Default::default(),
            view_saved: Default::default(),
            region_context: None,
            folder_context: None,
            module_context: None,
            combine_drop: None,
            region_multi: Vec::new(),
            region_anchor: None,
            region_drop_hint: None,
            folder_rename: None,
            folder_input: input("Folder name", false, cx, |this, text, _, cx| this.rename_folder(text, cx)),
            center_input: {
                let i = input("x, z", true, cx, |this, text, _, cx| this.set_center_text(text, cx));
                checked(&i, check(v::xz), cx);
                i
            },
            seq: 0,
            tab_from: None,
            message: None,
            author_names: HashMap::new(),
            author_heads: HashMap::new(),
            recent: recent::load(),
            start_fresh: false,
            _subs: Vec::new(),
            _editor_sub: None,
            _folder_blur: None,
        };
        // Clicking away from a folder's name field keeps what was typed and ends the rename.
        let handle = this.folder_input.read(cx).focus_handle.clone();
        this._folder_blur = Some(cx.on_blur(&handle, window, |this, _, cx| {
            let text = this.folder_input.read(cx).content.clone();
            this.rename_folder(text, cx);
        }));
        if let Some(path) = start {
            this.open_world(path, false, window, cx);
        }
        this
    }

    // --- Opening and saving ------------------------------------------------

    pub fn prompt_open(&mut self, _: &OpenWorld, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose world".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| this.check(path, cx));
                }
            }
        })
        .detach();
    }

    /// Takes a world off the welcome screen's Recent list.
    pub fn forget_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        recent::remove(path);
        self.recent = recent::load();
        crate::menus::install(cx);
        cx.notify();
    }

    /// Shows what a folder holds before opening it.
    pub fn check(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        self.message = None;
        let task = cx.background_spawn(async move { check_world(&path) });
        cx.spawn(async move |this, cx| {
            let checked = task.await;
            let _ = this.update(cx, |this, cx| {
                if matches!(this.screen, Screen::Welcome(_)) {
                    this.screen = Screen::Welcome(Some(checked));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A double click on a Recent world: open it if it can be opened, else show what's wrong.
    pub fn check_and_open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        self.message = None;
        let task = cx.background_spawn(async move { check_world(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let checked = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !matches!(this.screen, Screen::Welcome(_)) {
                    return;
                }
                if checked.region_files > 0 {
                    this.open_world(checked.path, false, window, cx);
                } else {
                    this.screen = Screen::Welcome(Some(checked));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_world(&mut self, path: PathBuf, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        let path = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        if let Some(already_open) = self.already_open.clone() {
            if already_open(&path, window, cx) {
                return;
            }
        }
        self.screen = Screen::Loading(path.clone());
        self.message = None;
        self.start_fresh = fresh;
        cx.notify();
        let world = path.clone();
        let task = cx.background_spawn(async move {
            let t = std::time::Instant::now();
            let level = read_level_dat(&world.join("level.dat")).ok();
            let top = render_top_down(&world)?;
            let t_top = t.elapsed();
            let voxels = load_voxels(&world)?;
            let t_voxels = t.elapsed();
            let atlas = crate::block_textures::load(&voxels.names).map(Arc::new);
            let mesh = build_terrain(&voxels, atlas);
            let faces = (mesh.indices.len() + mesh.translucent.len()) / 6;
            log::info!(
                "opened {}: {} chunks; map {:?}, blocks {:?}, textures and mesh {:?} ({}k faces)",
                world.display(),
                top.chunks.len(),
                t_top,
                t_voxels - t_top,
                t.elapsed() - t_voxels,
                faces / 1000
            );
            let xml = if fresh { None } else { std::fs::read_to_string(world.join("map.xml")).ok() };
            let bytes = dir_size(&world);
            anyhow::Ok((level, top, voxels, mesh, xml, bytes))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((level, top, voxels, mesh, xml, bytes)) => this.finish_open(path, level, top, voxels, mesh, xml, bytes, window, cx),
                Err(e) => {
                    this.screen = Screen::Welcome(None);
                    this.message = Some((format!("Couldn't open {}: {e:#}", path.display()), true));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_open(
        &mut self,
        world: PathBuf,
        level: Option<LevelDat>,
        top: TopDown,
        voxels: Voxels,
        mesh: TerrainMesh,
        xml: Option<String>,
        bytes: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        recent::push(&world);
        self.recent = recent::load();
        crate::menus::install(cx);
        let top = Arc::new(top);
        let voxels = Arc::new(voxels);
        let failures = top.failures.len();
        let map = cx.new(|_| MapView::new(top.clone()));
        let viewport = cx.new(|cx| Viewport::new(voxels.clone(), mesh, cx));
        let subs = vec![
            cx.subscribe_in(&map, window, |this, _, ev: &MapEvent, window, cx| match ev {
                MapEvent::Selected(el) => this.select_element_from_view(*el, window, cx),
                MapEvent::PruneChanged => cx.notify(),
            }),
            cx.subscribe_in(&viewport, window, |this, _, ev: &ViewportEvent, window, cx| this.on_viewport(ev, window, cx)),
        ];
        self._subs = subs;
        self._editor_sub = None;
        let xml_path = world.join("map.xml");
        let parent = world.parent().map(Path::to_path_buf).unwrap_or_default();
        let dest = parent.join(format!("{}-export", world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        self.export_dest = dest;
        self.prefs = crate::map_prefs::MapPrefs::load(&world);
        let centre = self.prefs.center.map(|c| format!("{}, {}", regions::format_num(c[0]), regions::format_num(c[1]))).unwrap_or_default();
        self.center_input.update(cx, |i, cx| i.set_content(&centre, cx));
        self.screen = Screen::Open(Box::new(Project { world, level, top, map, viewport, editor: None, xml_path, world_bytes: bytes, original: String::new() }));
        self.selection = None;
        self.attr_inputs.clear();
        self.team_inputs.clear();
        self.mode = Mode::Regions;
        self.view = View::Render;
        self.restore_view(cx);
        if let Some(text) = xml {
            self.attach_editor(text, false, window, cx);
        }
        self.recovery_written = None;
        self.offer_recovery(window, cx);
        // For screenshots and debugging: open straight into a mode and section,
        // e.g. PGM_PILOT_MODE=meta PGM_PILOT_SECTION=kits.
        if let Ok(m) = std::env::var("PGM_PILOT_MODE") {
            let mode = match m.as_str() {
                "prune" => Some(Mode::Prune),
                "meta" => Some(Mode::Meta),
                "xml" => Some(Mode::Xml),
                "export" => Some(Mode::Export),
                _ => None,
            };
            if let Some(mode) = mode {
                self.set_mode(mode, window, cx);
            }
        }
        if let Ok(section) = std::env::var("PGM_PILOT_SECTION") {
            self.meta_section = section;
        }
        // PGM_PILOT_POPUP=created opens a dropdown, for checking its layout.
        if let Ok(p) = std::env::var("PGM_PILOT_POPUP") {
            self.module_popup = Some(p);
        }
        if let Ok(rows) = std::env::var("PGM_PILOT_TOGGLE") {
            self.module_toggled.extend(rows.split(',').map(str::to_string));
        }
        if let Some((kit, slot)) = std::env::var("PGM_PILOT_KIT").ok().as_deref().and_then(|v| v.split_once(':')) {
            self.kit_sel = Some((kit.to_string(), slot.to_string()));
        }
        self.xml_open = std::env::var("PGM_PILOT_XML").is_ok();
        if let Some(y) = std::env::var("PGM_PILOT_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
            self.meta_scroll.set_offset(gpui::point(px(0.), px(-y)));
        }
        // Dev hook: open a region's right-click menu at a point (`id@x,y`).
        if let Some((id, at)) = std::env::var("PGM_PILOT_CONTEXT").ok().and_then(|v| v.split_once('@').map(|(a, b)| (a.to_string(), b.to_string()))) {
            if let Some((x, y)) = at.split_once(',').and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))) {
                self.region_context = Some((id, gpui::point(px(x), px(y))));
            }
        }
        if let Ok(id) = std::env::var("PGM_PILOT_SELECT") {
            let el = self.editor().and_then(|e| {
                let doc = e.read(cx).doc();
                FeatureIndex::build(doc).definitions.iter().find(|d| d.id == id).map(|d| d.element)
            });
            if let Some(el) = el {
                self.jump_to(el, window, cx);
            }
        }
        if failures > 0 {
            self.message = Some((format!("{} could not be read and are left out", plural(failures, "chunk", "chunks")), true));
        }
        cx.notify();
    }

    fn attach_editor(&mut self, text: String, dirty: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Open(project) = &mut self.screen else { return };
        let path = project.xml_path.clone();
        // A template or a restore with no map.xml on disk starts from nothing.
        project.original = if dirty { String::new() } else { text.clone() };
        let editor = cx.new(|cx| {
            let mut e = XmlEditor::new(text, Some(path), cx);
            e.dirty = dirty;
            e
        });
        project.editor = Some(editor.clone());
        self._editor_sub = Some(cx.observe_in(&editor, window, |this, _, window, cx| this.doc_changed(window, cx)));
        self.doc_changed(window, cx);
        self.lookup_author_names(cx);
    }

    pub fn create_from_template(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Open(project) = &self.screen else { return };
        let t = &TEMPLATES[index];
        let name = project.level.as_ref().and_then(|l| l.level_name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            project.world.file_name().map(|n| n.to_string_lossy().replace('_', " ")).unwrap_or_default()
        });
        let doc = Document::parse(t.xml);
        let mut text = match model::set_header_text(&doc, "name", &name) {
            Some(edit) => pgm_xml::apply_edits(t.xml, &[edit]),
            None => t.xml.to_string(),
        };
        // A new map was created today.
        let doc = Document::parse(&text);
        if let Some(edit) = model::set_header_text(&doc, "created", &crate::dates::format(crate::dates::today())) {
            text = pgm_xml::apply_edits(&text, &[edit]);
        }
        self.attach_editor(text, true, window, cx);
        self.message = Some((format!("Started from the {} template. Draw its spawns and objectives in Regions, then save with ⌘S.", t.name), false));
        cx.notify();
    }

    pub fn save(&mut self, _: &SaveMap, _: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let result = editor.update(cx, |e, cx| e.save_to_disk(cx));
        self.message = Some(match result {
            Ok(()) => {
                self.discard_recovery();
                self.seq += 1;
                self.pulse = Some("saved".into());
                return cx.notify();
            }
            Err(e) => (format!("Couldn't save map.xml: {e}"), true),
        });
        cx.notify();
    }

    /// File › Save As: copies the world, with the map.xml as it is now, to a new
    /// folder, and carries on editing the copy. The original is left as it was saved.
    pub fn save_as(&mut self, _: &SaveMapAs, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(editor)) = (self.project(), self.editor()) else {
            self.message = Some(("Open a world first; Save As copies it to a new folder.".into(), true));
            return cx.notify();
        };
        let world = p.world.clone();
        let xml_name = p.xml_path.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "map.xml".into());
        let text = editor.read(cx).text().to_string();
        let dir = world.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = format!("{} copy", world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let dest = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = dest.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.message = Some((format!("Copying the world to {}…", dest.display()), false));
                cx.notify();
            });
            let (from, to) = (world.clone(), dest.clone());
            let copied = cx.background_spawn(async move { copy_world(&from, &to, &xml_name, &text) }).await;
            let _ = this.update_in(cx, |this, window, cx| match copied {
                Ok(()) => {
                    // The changes now live in the copy; the original keeps its saved text.
                    this.discard_recovery();
                    this.open_world(dest.clone(), false, window, cx);
                    this.message = Some((format!("Saved a copy as {}. You're editing the copy; the original is unchanged.", dest.display()), false));
                    cx.notify();
                }
                Err(e) => {
                    this.message = Some((format!("Couldn't save a copy: {e}"), true));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Upgrades the map to the latest proto in one step (⌘Z undoes it), keeping
    /// the report of what changed and what to check.
    pub fn upgrade_proto(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let old = editor.read(cx).text().to_string();
        let up = pgm_xml::protos::upgrade(&old);
        if up.text != old {
            let edit = pgm_xml::recipes::diff_edit(&old, &up.text);
            self.edit_doc(cx, |_| vec![edit]);
        }
        let fixed: usize = up.steps.iter().map(|s| s.fixed.len()).sum();
        let check: usize = up.steps.iter().map(|s| s.check.len()).sum();
        self.message = Some((
            format!(
                "Upgraded from proto {} to {}: {}, {} to check. ⌘Z undoes it.",
                pgm_xml::protos::format(up.from),
                pgm_xml::protos::format(pgm_xml::protos::LATEST),
                plural(fixed, "fix", "fixes"),
                plural(check, "thing", "things")
            ),
            false,
        ));
        self.upgrade_open = false;
        self.upgrade_report = Some(up);
        cx.notify();
    }

    /// Help › Add to This Map: adds a common setup in one step (⌘Z undoes it all)
    /// and shows the page it lives on.
    pub fn add_recipe(&mut self, a: &crate::menus::AddRecipe, window: &mut Window, cx: &mut Context<Self>) {
        let Some(recipe) = pgm_xml::recipes::RECIPES.iter().find(|r| r.id == a.id) else { return };
        let Some(editor) = self.editor() else {
            self.message = Some(("Open a world with a map.xml first.".into(), true));
            return cx.notify();
        };
        let old = editor.read(cx).text().to_string();
        let added = pgm_xml::recipes::apply(&old, recipe.id);
        if let Some(new) = &added {
            let edit = pgm_xml::recipes::diff_edit(&old, new);
            self.edit_doc(cx, |_| vec![edit]);
        }
        self.message = Some(match added {
            Some(_) => (format!("{}. ⌘Z undoes it.", recipe.done), false),
            None => (format!("This map already has that: {}.", recipe.done.to_lowercase()), false),
        });
        self.meta_section = recipe.section.to_string();
        self.scroll_hold = None;
        self.set_mode(Mode::Meta, window, cx);
        cx.notify();
    }

    // --- Accessors -----------------------------------------------------------

    /// The world this tab has open, or is opening.
    pub fn world(&self) -> Option<&Path> {
        match &self.screen {
            Screen::Open(p) => Some(&p.world),
            Screen::Loading(p) => Some(p),
            Screen::Welcome(_) => None,
        }
    }

    /// The tab's name: the map's name once it has a map.xml, else the folder's.
    pub fn tab_title(&self, cx: &App) -> String {
        let folder = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match &self.screen {
            Screen::Open(p) => p.editor.as_ref().and_then(|e| model::meta(e.read(cx).doc()).name).unwrap_or_else(|| folder(&p.world)),
            Screen::Loading(p) => folder(p),
            Screen::Welcome(_) => "Open a world".into(),
        }
    }

    pub fn is_dirty(&self, cx: &App) -> bool {
        self.project().and_then(|p| p.editor.as_ref()).is_some_and(|e| e.read(cx).dirty)
    }

    pub fn project(&self) -> Option<&Project> {
        match &self.screen {
            Screen::Open(p) => Some(p),
            _ => None,
        }
    }

    pub fn editor(&self) -> Option<Entity<XmlEditor>> {
        self.project().and_then(|p| p.editor.clone())
    }

    pub fn map(&self) -> Option<Entity<MapView>> {
        self.project().map(|p| p.map.clone())
    }

    pub fn viewport(&self) -> Option<Entity<Viewport>> {
        self.project().map(|p| p.viewport.clone())
    }

    /// Gives the 2D map the 3D view's label setting.
    pub fn sync_map_labels(&mut self, cx: &mut Context<Self>) {
        let (Some(map), Some(vp)) = (self.map(), self.viewport()) else { return };
        let l = vp.read(cx).layers;
        map.update(cx, |m, cx| {
            m.labels = (l.labels, l.labels_selected);
            cx.notify();
        });
        cx.notify();
    }

    /// Applies edits computed from the current document.
    pub fn edit_doc(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&Document) -> Vec<pgm_xml::TextEdit>) {
        let Some(editor) = self.editor() else { return };
        editor.update(cx, |ed, cx| {
            let edits = f(ed.doc());
            ed.apply_edits(&edits, cx);
        });
    }

    pub fn resolve_selection(&self, doc: &Document) -> Option<NodeId> {
        let sel = self.selection.as_ref()?;
        if let Some(id) = &sel.id {
            if let Some(el) = doc.elements().find(|&e| doc.name(e) == Some(sel.kind.as_str()) && doc.attr_value(e, "id").as_deref() == Some(id.as_str())) {
                return Some(el);
            }
        }
        doc.elements().find(|&e| doc.node(e).range.start == sel.start && doc.name(e) == Some(sel.kind.as_str()))
    }

    pub fn problems(doc: &Document, includes: &crate::includes::IncludeState) -> Vec<Problem> {
        let index = FeatureIndex::build(doc);
        // With every include found, references are checked against them too;
        // with one missing, anything might be defined in it.
        let unchecked = !includes.complete();
        let mut out: Vec<Problem> = doc.diagnostics.iter().map(|d| Problem { offset: d.range.start, message: d.message.clone(), error: d.severity == Severity::Error }).collect();
        let proto = pgm_xml::protos::of(doc);
        // Built-in ids are known in the protos that have them; in older ones they're "too new" below.
        // Old maps (before 1.4.0) name things with `name` and find teams by display name.
        let from_include = |r: &pgm_xml::pgm::Reference| {
            let d = &includes.resolved;
            d.defines(r.ns, &r.id) || (r.ns == Namespace::Filter && (d.defines(Namespace::Region, &r.id) || d.defines(Namespace::Team, &r.id)))
        };
        for r in index.unresolved(unchecked).into_iter().filter(|r| pgm_xml::protos::built_in_since(r.ns, &r.id).is_none() && !pgm_xml::protos::defined_the_old_way(doc, r.ns, &r.id) && !from_include(r)) {
            out.push(Problem { offset: r.range.start, message: format!("unknown {} `{}`", r.ns.label(), r.id), error: true });
        }
        // Missing includes are only worth saying when there is an includes folder to miss them from.
        for r in &includes.requests {
            if r.legacy {
                out.push(Problem { offset: r.range.start, message: format!("PGM no longer reads `<include src>`; use `<include id=\"{}\"/>`", r.name.trim_end_matches(".xml")), error: false });
            } else if !includes.folders.is_empty() && includes.resolved.missing.contains(&r.name) {
                out.push(Problem { offset: r.range.start, message: format!("include `{}` isn't in your includes folder, so names it defines aren't checked", r.name), error: false });
            }
        }
        for t in pgm_xml::protos::too_new(doc, &index) {
            out.push(Problem { offset: t.range.start, message: format!("{} (this map is proto {})", t.message, pgm_xml::protos::format(proto)), error: true });
        }
        for (_, dup) in index.duplicates().into_iter().filter(|(a, b)| !pgm_xml::pgm::in_separate_branches(doc, a.element, b.element)) {
            out.push(Problem { offset: dup.range.start, message: format!("{} `{}` is defined twice", dup.ns.label(), dup.id), error: true });
        }
        out.sort_by_key(|p| p.offset);
        out
    }

    // --- Sync --------------------------------------------------------------

    /// Works out the map's includes again (all of it when `force`, as after
    /// choosing or downloading an includes folder).
    pub fn refresh_includes(&mut self, force: bool, cx: &mut Context<Self>) {
        let (Some(editor), Some(world)) = (self.editor(), self.project().map(|p| p.world.clone())) else { return };
        let doc = editor.read(cx).doc();
        self.includes.refresh(doc, Some(&world), force);
    }

    // --- Crash recovery ----------------------------------------------------

    /// Writes the recovery copy two seconds after the last change, if the map
    /// has unsaved changes.
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.autosave_n += 1;
        let n = self.autosave_n;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                if this.autosave_n == n {
                    this.write_recovery(cx);
                }
            });
        })
        .detach();
    }

    fn write_recovery(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(editor)) = (self.project(), self.editor()) else { return };
        let path = p.xml_path.clone();
        let ed = editor.read(cx);
        if !ed.dirty {
            return self.discard_recovery();
        }
        let text = ed.text();
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            h.finish()
        };
        if self.recovery_written != Some(hash) {
            crate::recovery::write(&path, text);
            self.recovery_written = Some(hash);
        }
    }

    /// Forgets this map's recovery copy: after Save, Don't Save, or Save As.
    pub fn discard_recovery(&mut self) {
        if let Some(p) = self.project() {
            crate::recovery::discard(&p.xml_path);
        }
        self.recovery_written = None;
    }

    /// On opening a world: if the app closed before its changes were saved,
    /// offer them back.
    fn offer_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project() else { return };
        let path = p.xml_path.clone();
        let Some(rec) = crate::recovery::load(&path) else { return };
        let on_disk = self.editor().map(|e| e.read(cx).text().to_string());
        if on_disk.as_deref() == Some(rec.text.as_str()) {
            return crate::recovery::discard(&path);
        }
        let name = self.tab_title(cx);
        let detail = format!(
            "PGM Pilot closed before your changes to map.xml were saved. The last copy is from {}.{}",
            crate::recovery::ago(rec.saved_at),
            if on_disk.is_none() { " The world has no map.xml on disk." } else { "" }
        );
        let answer = window.prompt(gpui::PromptLevel::Warning, &format!("Restore unsaved changes to {name}?"), Some(&detail), &["Restore", "Discard"], cx);
        cx.spawn_in(window, async move |this, cx| {
            let restore = answer.await.map(|a| a == 0).unwrap_or(false);
            let _ = this.update_in(cx, |this, window, cx| {
                // The world may have been closed while the prompt was up.
                if this.project().map(|p| &p.xml_path) != Some(&path) {
                    return;
                }
                if !restore {
                    crate::recovery::discard(&path);
                    return;
                }
                match this.editor() {
                    Some(editor) => {
                        let old = editor.read(cx).text().to_string();
                        let edit = pgm_xml::recipes::diff_edit(&old, &rec.text);
                        this.edit_doc(cx, |_| vec![edit]);
                    }
                    None => this.attach_editor(rec.text.clone(), true, window, cx),
                }
                this.message = Some(("Restored your unsaved changes. Save to keep them; ⌘Z undoes the restore.".into(), false));
                cx.notify();
            });
        })
        .detach();
    }

    /// Everything that reads the XML refreshes here, after every edit or cursor move.
    pub fn doc_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = std::time::Instant::now();
        self.doc_changed_inner(window, cx);
        log::info!("map.xml change reached the views in {:?}", t.elapsed());
    }

    fn doc_changed_inner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_autosave(cx);
        self.refresh_includes(false, cx);
        let (Some(editor), Some(map), Some(viewport)) = (self.editor(), self.map(), self.viewport()) else { return };
        let ed = editor.read(cx);
        if let Some(p) = self.project() {
            self.xml_changes = std::sync::Arc::new(crate::diff::changes(&p.original, ed.text()));
        }
        let doc = ed.doc();
        let shapes = model::shapes(doc);
        let objective_blocks = crate::catalog::objective_blocks(doc);
        let objective_areas = crate::catalog::hill_display_shapes(doc);
        let colors: HashMap<String, [u8; 3]> = model::team_colors(doc).into_iter().map(|(t, c)| (t, model::chat_color(&c))).collect();
        let selected = self.resolve_selection(doc);
        let meta = model::meta(doc);
        let cursor = ed.cursor();
        let index = FeatureIndex::build(doc);

        // Rename follows the cursor in the XML view and the selection elsewhere.
        let at = |r: &std::ops::Range<usize>| r.start <= cursor && cursor <= r.end;
        let target = if self.mode == Mode::Xml {
            index
                .definitions
                .iter()
                .find(|d| at(&d.range))
                .map(|d| (d.ns, d.id.clone()))
                .or_else(|| index.references.iter().find(|r| at(&r.range)).map(|r| (r.ns, r.id.clone())))
                .or_else(|| {
                    let el = doc.element_at(cursor)?;
                    index.definitions.iter().find(|d| d.element == el).map(|d| (d.ns, d.id.clone()))
                })
        } else {
            selected.and_then(|el| index.definitions.iter().find(|d| d.element == el)).map(|d| (d.ns, d.id.clone()))
        };

        // Attribute fields for selections without a drawable shape.
        let sel_shape = selected.and_then(|el| shapes.iter().find(|s| s.element == el)).map(|s| s.shape);
        let values: Vec<(String, String)> = selected
            .and_then(|el| doc.node(el).element.as_ref().map(|e| (el, e)))
            .map(|(el, e)| e.attrs.iter().map(|a| (doc.text[a.name.clone()].to_string(), doc.attr_value(el, &doc.text[a.name.clone()]).unwrap_or_default().into_owned())).collect())
            .unwrap_or_default();
        let sel_id = selected.and_then(|el| doc.attr_value(el, "id").map(|v| v.into_owned()));

        // Teams for the metadata table.
        let teams: Vec<(String, [String; 4])> = index
            .definitions
            .iter()
            .filter(|d| d.ns == Namespace::Team && doc.node(d.element).parent.and_then(|p| doc.name(p)) == Some("teams"))
            .map(|d| {
                let a = |n: &str| doc.attr_value(d.element, n).map(|v| v.into_owned()).unwrap_or_default();
                (d.id.clone(), [doc.simple_text(d.element).map(|t| t.trim().to_string()).unwrap_or_default(), a("color"), a("max"), a("max-overfill")])
            })
            .collect();

        // Groups hidden from the outliner's eye buttons leave the 3D view too,
        // except regions a visible objective uses (a wool's monument, a hill's capture area).
        let shapes = if self.outline_hidden.is_empty() {
            shapes
        } else {
            let groups = crate::panels::regions::outliner_groups(doc, &shapes, &colors);
            let mut hidden = std::collections::HashSet::new();
            let mut keep = std::collections::HashSet::new();
            for (name, rows) in &groups {
                let set = if self.outline_hidden.contains(*name) { &mut hidden } else { &mut keep };
                set.extend(rows.iter().map(|r| r.element));
            }
            for (name, rows) in &groups {
                if self.outline_hidden.contains(*name) {
                    continue;
                }
                for r in rows {
                    for d in &index.definitions {
                        if d.ns == Namespace::Region && doc.node(r.element).element.as_ref().is_some_and(|e| e.attrs.iter().any(|a| doc.attr_value(r.element, &doc.text[a.name.clone()]).is_some_and(|v| v.split(',').any(|x| x.trim() == d.id)))) {
                            keep.insert(d.element);
                        }
                    }
                }
            }
            shapes.into_iter().filter(|s| !hidden.contains(&s.element) || keep.contains(&s.element)).collect()
        };
        // Regions hidden one by one, with whatever they hold inline.
        let shapes: Vec<_> = if self.prefs.hidden.is_empty() && !self.prefs.folders.iter().any(|f| f.hidden) {
            shapes
        } else {
            shapes.into_iter().filter(|s| !std::iter::once(s.element).chain(doc.ancestors(s.element)).any(|e| doc.attr_value(e, "id").is_some_and(|id| self.prefs.is_hidden(id.as_ref())))).collect()
        };
        let facings: Vec<crate::viewport::Facing> = model::spawn_facings(doc).into_iter().map(|(shape, spawn, yaw, pitch)| crate::viewport::Facing { shape, spawn, yaw, pitch }).collect();
        map.update(cx, |m, cx| {
            m.set_overlay(shapes.clone(), colors.clone(), cx);
            m.selected = selected;
        });
        let center = self.prefs.center;
        viewport.update(cx, |v, cx| {
            v.set_overlay(shapes, colors, selected, cx);
            v.set_facings(facings, cx);
            v.set_objective_blocks(objective_blocks, objective_areas, cx);
            let at = center.unwrap_or_else(|| v.world_center());
            v.set_center_mark(Some(at), cx);
        });
        for (tag, inp) in &self.meta_inputs {
            let v = match *tag {
                "name" => meta.name.clone(),
                "version" => meta.version.clone(),
                "created" => meta.created.clone(),
                _ => meta.objective.clone(),
            }
            .unwrap_or_default();
            inp.update(cx, |i, cx| i.sync(&v, window, cx));
        }
        // Bound fields follow the selected shape.
        if let Some(shape) = sel_shape {
            for (i, v) in bound_values(&shape).into_iter().enumerate() {
                self.bound_inputs[i].update(cx, |inp, cx| inp.sync(&v, window, cx));
            }
        }
        let id_text = sel_id.unwrap_or_default();
        self.id_input.update(cx, |i, cx| i.sync(&id_text, window, cx));
        let names: Vec<&String> = values.iter().map(|(n, _)| n).collect();
        if names != self.attr_inputs.iter().map(|(n, _)| n).collect::<Vec<_>>() {
            self.attr_inputs = values
                .iter()
                .map(|(name, _)| {
                    let attr = name.clone();
                    (name.clone(), input(name, true, cx, move |this, text, _, cx| this.set_selected_attr(&attr, text, cx)))
                })
                .collect();
        }
        for ((_, v), (_, inp)) in values.iter().zip(&self.attr_inputs) {
            inp.update(cx, |i, cx| i.sync(v, window, cx));
        }
        let team_ids: Vec<&String> = teams.iter().map(|(id, _)| id).collect();
        if team_ids != self.team_inputs.iter().map(|(id, _)| id).collect::<Vec<_>>() {
            self.team_inputs = teams
                .iter()
                .map(|(id, _)| {
                    let field = |k: usize, cx: &mut Context<Self>| {
                        let id = id.clone();
                        let i = input(["display name", "colour", "max", "overfill"][k], k >= 2, cx, move |this, text, _, cx| this.set_team_field(&id, k, text, cx));
                        if k >= 2 {
                            crate::panels::modules::checked(&i, Some(Rc::new(|s: &str| crate::validate::whole_in(s, 0, 10_000))), cx);
                        }
                        i
                    };
                    (id.clone(), [field(0, cx), field(1, cx), field(2, cx), field(3, cx)])
                })
                .collect();
        }
        for ((_, vals), (_, inputs)) in teams.iter().zip(&self.team_inputs) {
            for (v, inp) in vals.iter().zip(inputs) {
                inp.update(cx, |i, cx| i.sync(v, window, cx));
            }
        }
        if target != self.rename_target {
            if let Some((_, id)) = &target {
                let id = id.clone();
                self.rename.update(cx, |r, cx| r.sync(&id, window, cx));
            }
            self.rename_target = target;
        }
        let title = meta.name.unwrap_or_else(|| "Untitled".into());
        window.set_window_title(&format!("{title} — PGM Pilot"));
        cx.notify();
    }

    pub fn set_selection(&mut self, el: Option<NodeId>, doc: &Document) {
        self.selection = el.map(|el| Selection {
            start: doc.node(el).range.start,
            kind: doc.name(el).unwrap_or_default().to_string(),
            id: doc.attr_value(el, "id").map(|v| v.into_owned()),
        });
    }

    fn select_element_from_view(&mut self, el: Option<NodeId>, window: &mut Window, cx: &mut Context<Self>) {
        self.region_multi.clear();
        let Some(editor) = self.editor() else { return };
        let start = {
            let ed = editor.read(cx);
            self.set_selection(el, ed.doc());
            el.map(|el| ed.doc().node(el).range.start)
        };
        if let Some(start) = start {
            editor.update(cx, |ed, cx| ed.reveal_range(start..start, cx));
        }
        self.doc_changed(window, cx);
    }

    /// From the outliner: select it and show it in the view and the XML.
    pub fn jump_to(&mut self, el: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Some(viewport)) = (self.editor(), self.viewport()) else { return };
        let start = {
            let ed = editor.read(cx);
            let doc = ed.doc();
            self.set_selection(Some(el), doc);
            doc.node(el).range.start
        };
        viewport.update(cx, |v, cx| v.frame_element(el, cx));
        if let Some(map) = self.map() {
            map.update(cx, |m, cx| m.center_on(el, cx));
        }
        editor.update(cx, |ed, cx| ed.reveal_range(start..start, cx));
        self.doc_changed(window, cx);
    }

    /// Shows an offset in the XML: the dock in Regions mode, else XML mode.
    pub fn reveal(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        // Offsets are in map.xml: leave an include being read.
        self.include_view = None;
        if self.mode == Mode::Regions {
            self.dock = DockTab::Xml;
            editor.update(cx, |e, cx| e.reveal_range(offset..offset, cx));
        } else if self.mode == Mode::Meta {
            // The XML sits beside the forms here: scroll it rather than leave the form.
            editor.update(cx, |e, cx| e.reveal_range(offset..offset, cx));
        } else {
            self.mode = Mode::Xml;
            editor.update(cx, |e, cx| e.select_range(offset..offset, window, cx));
        }
        cx.notify();
    }

    fn on_viewport(&mut self, ev: &ViewportEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ViewportEvent::Selected(el) => self.select_element_from_view(*el, window, cx),
            ViewportEvent::Create(shape) => self.create_region(*shape, window, cx),
            ViewportEvent::Reshape { element, shape, first } => {
                let Some(editor) = self.editor() else { return };
                let (el, shape, first) = (*element, *shape, *first);
                editor.update(cx, |ed, cx| {
                    let edits = regions::set_shape(ed.doc(), el, &shape);
                    ed.apply_edits_grouped(&edits, first, cx);
                });
            }
            ViewportEvent::Delete(el) => self.delete_element(*el, cx),
            ViewportEvent::LayersChanged => {
                self.sync_map_labels(cx);
                self.save_view(cx);
            }
            ViewportEvent::CameraMoved => self.save_view(cx),
            ViewportEvent::Face { spawn, yaw, pitch, first } => {
                let Some(editor) = self.editor() else { return };
                let (el, yaw, pitch, first) = (*spawn, *yaw, *pitch, *first);
                editor.update(cx, |ed, cx| {
                    let doc = ed.doc();
                    let mut edits: Vec<_> = set_attr(doc, el, "yaw", &regions::format_num(yaw)).into_iter().collect();
                    if let Some(p) = pitch {
                        edits.extend(set_attr(doc, el, "pitch", &regions::format_num(p)));
                    }
                    ed.apply_edits_grouped(&edits, first, cx);
                });
                self.doc_changed(window, cx);
            }
        }
    }

    fn create_region(&mut self, shape: Shape, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor().is_none() {
            self.message = Some(("Pick a gamemode template first (XML tab), so the region has a map.xml to go in.".into(), true));
            cx.notify();
            return;
        }
        let Some(editor) = self.editor() else { return };
        let kind = match shape {
            Shape::Cylinder { .. } => "cylinder",
            Shape::Sphere { .. } => "sphere",
            Shape::Point(_) => "point",
            Shape::Block(_) => "block",
            Shape::Rectangle { .. } => "rectangle",
            Shape::Circle { .. } => "circle",
            Shape::Cuboid { .. } => "cuboid",
        };
        let id = regions::unique_id(editor.read(cx).doc(), &format!("new-{kind}"));
        let xml = regions::shape_xml(&id, &shape);
        editor.update(cx, |ed, cx| {
            let edits: Vec<_> = regions::insert_region(ed.doc(), &xml).into_iter().collect();
            ed.apply_edits(&edits, cx);
        });
        self.selection = Some(Selection { start: 0, kind: kind.into(), id: Some(id.clone()) });
        if let Some(v) = self.viewport() {
            v.update(cx, |v, cx| v.set_tool(DrawTool::Select, cx));
        }
        self.doc_changed(window, cx);
        // Show the new line in the dock.
        let start = {
            let ed = editor.read(cx);
            self.resolve_selection(ed.doc()).map(|el| ed.doc().node(el).range.start)
        };
        if let Some(start) = start {
            editor.update(cx, |ed, cx| ed.reveal_range(start..start, cx));
        }
    }

    /// Makes a union, complement or intersection of `members` and selects it.
    pub fn create_composite(&mut self, kind: &'static str, members: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let word = match kind {
            "union" => "plus",
            "complement" => "minus",
            _ => "and",
        };
        let base = members.iter().take(2).cloned().collect::<Vec<_>>().join(&format!("-{word}-"));
        let id = regions::unique_id(editor.read(cx).doc(), &base);
        editor.update(cx, |ed, cx| {
            let xml = regions::composite_xml(ed.doc(), kind, &id, &members);
            let edits: Vec<_> = regions::insert_region(ed.doc(), &xml).into_iter().collect();
            ed.apply_edits(&edits, cx);
        });
        self.close_popup(cx);
        self.selection = Some(Selection { start: 0, kind: kind.into(), id: Some(id) });
        self.doc_changed(window, cx);
    }

    pub fn save_prefs(&self) {
        if let Some(w) = self.world() {
            self.prefs.save(w);
        }
    }

    /// The point copies turn about: the one set for this map, else the middle of the loaded world.
    pub fn map_center(&self, cx: &App) -> ([f64; 2], bool) {
        if let Some(c) = self.prefs.center {
            return (c, true);
        }
        let c = self.viewport().map(|v| v.read(cx).world_center()).unwrap_or([0., 0.]);
        (c, false)
    }

    pub fn set_map_center(&mut self, c: Option<[f64; 2]>, cx: &mut Context<Self>) {
        self.prefs.center = c;
        self.save_prefs();
        let text = c.map(|c| format!("{}, {}", regions::format_num(c[0]), regions::format_num(c[1]))).unwrap_or_default();
        self.center_input.update(cx, |i, cx| i.set_content(&text, cx));
        if let Some(v) = self.viewport() {
            let (at, _) = self.map_center(cx);
            v.update(cx, |v, cx| v.set_center_mark(Some(at), cx));
        }
        cx.notify();
    }

    fn set_center_text(&mut self, text: String, cx: &mut Context<Self>) {
        let parts: Vec<f64> = text.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect();
        match parts.as_slice() {
            [] => self.set_map_center(None, cx),
            [x, z] => self.set_map_center(Some([*x, *z]), cx),
            _ => {
                self.message = Some(("The map centre is two numbers: x, z".into(), true));
                cx.notify();
            }
        }
    }

    /// Uses the middle of a region's footprint as the map centre.
    pub fn center_on_region(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let c = model::shapes(editor.read(cx).doc()).into_iter().filter(|s| s.id.as_deref() == Some(id)).map(|s| s.shape.footprint()).fold(None, |acc: Option<(f64, f64, f64, f64)>, f| Some(acc.map_or(f, |a| (a.0.min(f.0), a.1.min(f.1), a.2.max(f.2), a.3.max(f.3)))));
        match c {
            Some((x0, z0, x1, z1)) if [x0, z0, x1, z1].iter().all(|v| v.is_finite()) => self.set_map_center(Some([(x0 + x1) / 2., (z0 + z1) / 2.]), cx),
            _ => {
                self.message = Some((format!("`{id}` has no bounded footprint to take a centre from"), true));
                cx.notify();
            }
        }
    }

    /// Copies a region, turned or mirrored about the map centre, and selects the copy.
    pub fn duplicate_region(&mut self, id: &str, turn: regions::Turn, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let (center, _) = self.map_center(cx);
        let made = {
            let doc = editor.read(cx).doc();
            let index = FeatureIndex::build(doc);
            index.definitions.iter().find(|d| d.ns == Namespace::Region && d.id == id).map(|d| d.element).and_then(|el| {
                let mut taken: Vec<String> = Vec::new();
                let mut extra = Vec::new();
                let turned = turn != regions::Turn::InPlace;
                let xml = regions::duplicate_xml(doc, el, turn, center, &mut |old| {
                    let n = regions::copy_id(doc, old, turned, &taken);
                    taken.push(n.clone());
                    n
                }, &mut extra)?;
                let kind = doc.name(el).unwrap_or_default().to_string();
                Some((xml, extra, kind, taken))
            })
        };
        let Some((xml, extra, kind, taken)) = made else {
            self.message = Some((format!("`{id}` can't be turned: only shapes and unions, subtractions and overlaps of them can"), true));
            cx.notify();
            return;
        };
        // The copy of the region itself is named first; copied members after it.
        let new_id = taken.first().cloned();
        editor.update(cx, |ed, cx| {
            let mut edits = Vec::new();
            // Each insert goes at the end of <regions>; apply them one at a time so offsets stay right.
            for piece in extra.iter().chain(std::iter::once(&xml)) {
                if let Some(e) = regions::insert_region(ed.doc(), piece) {
                    ed.apply_edits_grouped(&[e], edits.is_empty(), cx);
                    edits.push(());
                }
            }
        });
        if let Some(n) = &new_id {
            if let Some(f) = self.prefs.folder_of(id) {
                let next = self.prefs.folders[f].regions.iter().skip_while(|r| r.as_str() != id).nth(1).cloned();
                self.prefs.file_region(n, Some(f), next.as_deref());
                self.save_prefs();
            }
            self.selection = Some(Selection { start: 0, kind, id: Some(n.clone()) });
        }
        self.region_context = None;
        self.doc_changed(window, cx);
        let start = {
            let ed = editor.read(cx);
            self.resolve_selection(ed.doc()).map(|el| ed.doc().node(el).range.start)
        };
        if let Some(start) = start {
            editor.update(cx, |ed, cx| ed.reveal_range(start..start, cx));
        }
    }

    pub fn toggle_region_hidden(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prefs.hidden.remove(id) {
            self.prefs.hidden.insert(id.to_string());
        }
        self.save_prefs();
        self.doc_changed(window, cx);
    }

    pub fn new_folder(&mut self, with: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.prefs.new_folder_name();
        self.prefs.folders.push(crate::map_prefs::Folder { name: name.clone(), regions: vec![], hidden: false });
        let i = self.prefs.folders.len() - 1;
        for id in &with {
            self.prefs.file_region(id, Some(i), None);
        }
        self.save_prefs();
        self.start_folder_rename(i, window, cx);
    }

    /// Turns a folder's name into a focused field, its text selected to type over.
    pub fn start_folder_rename(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.prefs.folders.get(i).map(|f| f.name.clone()) else { return };
        self.folder_rename = Some(i);
        self.folder_input.update(cx, |inp, cx| {
            inp.set_content(&name, cx);
            inp.select_all_text(cx);
        });
        let handle = self.folder_input.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    fn rename_folder(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(f) = self.folder_rename.take().and_then(|i| self.prefs.folders.get_mut(i)) {
            let t = text.trim();
            if !t.is_empty() {
                f.name = t.to_string();
            }
        }
        self.save_prefs();
        cx.notify();
    }

    /// Removes a folder; its regions stay, unfiled.
    pub fn remove_folder(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.prefs.folders.len() {
            self.prefs.folders.remove(i);
            self.folder_rename = None;
            self.save_prefs();
        }
        cx.notify();
    }

    pub fn delete_element(&mut self, el: NodeId, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let (id, uses) = {
            let doc = editor.read(cx).doc();
            let id = doc.attr_value(el, "id").map(|v| v.into_owned());
            let uses = id.as_ref().map_or(0, |id| FeatureIndex::build(doc).uses_of(Namespace::Region, id).len());
            (id, uses)
        };
        self.edit_doc(cx, |doc| vec![regions::remove_element(doc, el)]);
        self.selection = None;
        let name = id.map(|i| format!("`{i}`")).unwrap_or_else(|| "the region".into());
        self.message = Some(if uses > 0 {
            (format!("Deleted {name}. It was still used in {}; those now show as problems. ⌘Z brings it back.", plural(uses, "place", "places")), true)
        } else {
            (format!("Deleted {name}. ⌘Z brings it back."), false)
        });
        cx.notify();
    }

    /// One of the bound fields was edited: rebuild the shape with that value.
    fn set_bound(&mut self, index: usize, text: String, cx: &mut Context<Self>) {
        let (Some(editor), Some(viewport)) = (self.editor(), self.viewport()) else { return };
        let Ok(value) = text.trim().parse::<f64>().or_else(|_| match text.trim() {
            "oo" => Ok(f64::INFINITY),
            "-oo" => Ok(f64::NEG_INFINITY),
            _ => Err(()),
        }) else {
            self.message = Some((format!("`{}` isn't a number", text.trim()), true));
            cx.notify();
            return;
        };
        let el = self.resolve_selection(editor.read(cx).doc());
        let Some(el) = el else { return };
        let Some(shape) = viewport.read(cx).shape_of(el) else { return };
        let shape = with_bound(shape, index, value);
        self.edit_doc(cx, |doc| regions::set_shape(doc, el, &shape));
    }

    fn rename_selected(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let el = self.resolve_selection(editor.read(cx).doc());
        let Some(el) = el else { return };
        let old = editor.read(cx).doc().attr_value(el, "id").map(|v| v.into_owned());
        match old {
            Some(old) => {
                let ns = FeatureIndex::build(editor.read(cx).doc()).definitions.iter().find(|d| d.element == el).map(|d| d.ns);
                if let Some(ns) = ns {
                    self.rename_target = Some((ns, old));
                    self.do_rename(text, cx);
                }
            }
            None => self.set_selected_attr("id", text, cx),
        }
    }

    fn set_team_field(&mut self, team: &str, field: usize, text: String, cx: &mut Context<Self>) {
        let team = team.to_string();
        let value = text.trim().to_string();
        self.edit_doc(cx, move |doc| {
            let index = FeatureIndex::build(doc);
            let Some(def) = index.definition(Namespace::Team, &team) else { return vec![] };
            match field {
                0 => pgm_xml::edit::set_text(doc, def.element, &value).into_iter().collect(),
                1 => set_attr(doc, def.element, "color", &value).into_iter().collect(),
                2 => set_attr(doc, def.element, "max", &value).into_iter().collect(),
                _ if value.is_empty() => pgm_xml::edit::remove_attr(doc, def.element, "max-overfill").into_iter().collect(),
                _ => set_attr(doc, def.element, "max-overfill", &value).into_iter().collect(),
            }
        });
    }

    pub fn set_selected_attr(&mut self, attr: &str, value: String, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let el = self.resolve_selection(editor.read(cx).doc());
        let Some(el) = el else { return };
        self.edit_doc(cx, |doc| set_attr(doc, el, attr, value.trim()).into_iter().collect());
        if attr == "id" {
            if let Some(sel) = &mut self.selection {
                sel.id = Some(value.trim().to_string());
            }
        }
    }

    pub fn do_rename(&mut self, new: String, cx: &mut Context<Self>) {
        let (Some(editor), Some((ns, old))) = (self.editor(), self.rename_target.clone()) else { return };
        let new = new.trim().to_string();
        if new == old {
            return;
        }
        let result = pgm::rename(editor.read(cx).doc(), ns, &old, &new);
        self.message = Some(match result {
            Ok(edits) => {
                let n = edits.len();
                editor.update(cx, |ed, cx| ed.apply_edits(&edits, cx));
                if let Some(sel) = &mut self.selection {
                    if sel.id.as_deref() == Some(old.as_str()) {
                        sel.id = Some(new.clone());
                    }
                }
                self.rename_target = Some((ns, new.clone()));
                if ns == Namespace::Region {
                    self.prefs.rename(&old, &new);
                    self.save_prefs();
                }
                (format!("Renamed {} `{old}` to `{new}` in {}", ns.label(), plural(n, "place", "places")), false)
            }
            Err(RenameError::AlreadyExists) => (format!("A {} called `{new}` already exists", ns.label()), true),
            Err(RenameError::InvalidId) => ("IDs can't be empty or contain quotes, <, >, & or commas".into(), true),
            Err(RenameError::NotFound) => (format!("`{old}` is used but never defined, so there's nothing to rename"), true),
        });
        cx.notify();
    }

    pub fn add_author(&mut self, name: String, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.message = Some((format!("Looking up {name}…"), false));
        cx.notify();
        let lookup_name = name.clone();
        let task = cx.background_spawn(async move { mojang::uuid_for_name(&lookup_name) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.message = Some(match result {
                    Ok(Some(profile)) => {
                        this.author_names.insert(profile.id.clone(), profile.name.clone());
                        let contributor = this.add_as_contributor;
                        this.edit_doc(cx, |doc| model::add_person(doc, contributor, Some(&profile.id), &profile.name, None).into_iter().collect());
                        this.author_input.update(cx, |i, cx| i.set_content("", cx));
                        this.lookup_author_heads(cx);
                        (format!("Added {} ({})", profile.name, profile.id), false)
                    }
                    Ok(None) => (format!("No Minecraft account is called {name}"), true),
                    Err(e) => (format!("Couldn't reach Mojang: {e}"), true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Fills in names for authors listed only by UUID.
    fn lookup_author_names(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let meta = model::meta(editor.read(cx).doc());
        let missing: Vec<String> = meta
            .authors
            .iter()
            .chain(&meta.contributors)
            .filter(|a| a.name.is_none())
            .filter_map(|a| a.uuid.clone())
            .filter(|u| !self.author_names.contains_key(u))
            .collect();
        self.lookup_author_heads(cx);
        if missing.is_empty() {
            return;
        }
        let task = cx.background_spawn(async move { missing.into_iter().filter_map(|u| mojang::name_for_uuid(&u).ok().flatten().map(|n| (u, n))).collect::<Vec<_>>() });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                this.author_names.extend(found);
                cx.notify();
            });
        })
        .detach();
    }

    /// Fetches the faces of people listed by UUID, once each per session.
    fn lookup_author_heads(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let meta = model::meta(editor.read(cx).doc());
        let missing: Vec<String> = meta.authors.iter().chain(&meta.contributors).filter_map(|a| a.uuid.as_ref().map(|u| u.trim().to_ascii_lowercase())).filter(|u| !self.author_heads.contains_key(u)).collect();
        if missing.is_empty() {
            return;
        }
        // Asked once: no repeats while they load, or if there's no skin.
        for u in &missing {
            self.author_heads.insert(u.clone(), None);
        }
        let task = cx.background_spawn(async move {
            missing
                .into_iter()
                .filter_map(|u| {
                    let face = mojang::head_for_uuid(&u).ok().flatten()?;
                    // Blown up without smoothing, so the pixels stay crisp; GPUI wants BGRA.
                    let mut big = image::imageops::resize(&face, 64, 64, image::imageops::FilterType::Nearest);
                    for p in big.pixels_mut() {
                        p.0.swap(0, 2);
                    }
                    Some((u, std::sync::Arc::new(gpui::RenderImage::new(vec![image::Frame::new(big)]))))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                for (u, img) in found {
                    this.author_heads.insert(u, Some(img));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Folds the Regions view's panel away or back, and remembers it for next time.
    pub fn set_dock_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.dock_collapsed != collapsed {
            self.dock_collapsed = collapsed;
            let mut prefs = crate::ui_prefs::load();
            prefs.dock_collapsed = collapsed;
            crate::ui_prefs::save(&prefs);
        }
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_from = Mode::ALL.iter().position(|&m| m == self.mode);
        self.mode = mode;
        self.layers_open = false;
        if let Some(map) = self.map() {
            map.update(cx, |m, cx| {
                m.set_tool(if mode == Mode::Prune { Tool::Prune } else { Tool::Select }, cx);
                if mode == Mode::Prune {
                    m.set_mode(ViewMode::Surface, cx);
                } else {
                    m.set_mode(view_mode(self.view), cx);
                }
            });
        }
        // Move focus to something the new mode shows, so keys and the mode
        // shortcuts keep working once the old focused element is gone.
        let focus = match mode {
            Mode::Xml => self.editor().map(|e| e.read(cx).focus_handle.clone()),
            Mode::Regions if self.view.is_3d() => self.viewport().map(|v| v.read(cx).focus.clone()),
            _ => None,
        };
        window.focus(&focus.unwrap_or_else(|| self.focus.clone()), cx);
        self.doc_changed(window, cx);
        cx.notify();
    }

    /// Opens the map as it was last viewed: collapsed groups, view mode,
    /// layers, Y slice and camera.
    fn restore_view(&mut self, cx: &mut Context<Self>) {
        let v = self.prefs.view.clone();
        self.outline_collapsed = v.collapsed.iter().cloned().collect();
        // Before the view, so X-ray builds once with the saved choice.
        if let Some(vp) = self.viewport() {
            vp.update(cx, |vp, _| {
                vp.xray_choice = v.xray_hidden.as_ref().map(|h| h.iter().cloned().collect());
                vp.xray_objectives = v.xray_objectives.unwrap_or(false);
            });
        }
        if let Some(view) = v.mode.as_deref().and_then(|m| View::ALL.into_iter().find(|x| x.label() == m)) {
            self.set_view(view, cx);
        }
        if let Some(vp) = self.viewport() {
            vp.update(cx, |vp, cx| {
                if let Some([regions, labels, labels_selected, spawns, grid]) = v.layers {
                    let objectives = v.objectives.unwrap_or(true);
                    vp.set_layers(crate::viewport::Layers { regions, labels, labels_selected, spawns, grid, objectives }, cx);
                }
                if let Some(y) = v.slice_max {
                    vp.slice_max = y.clamp(vp.y_range.0, vp.y_range.1);
                }
                vp.restore_camera = v.camera;
            });
        }
        self.sync_map_labels(cx);
        self.view_saved = v;
    }

    /// The view settings now, as they'd be saved.
    fn view_now(&self, cx: &Context<Self>) -> crate::map_prefs::ViewPrefs {
        let mut collapsed: Vec<String> = self.outline_collapsed.iter().cloned().collect();
        collapsed.sort();
        let vp = self.viewport().map(|v| v.read(cx));
        crate::map_prefs::ViewPrefs {
            collapsed,
            mode: Some(self.view.label().to_string()),
            layers: vp.map(|v| {
                let l = v.layers;
                [l.regions, l.labels, l.labels_selected, l.spawns, l.grid]
            }),
            slice_max: vp.map(|v| v.slice_max),
            camera: vp.and_then(|v| v.placed_camera()).or(self.view_saved.camera),
            objectives: vp.map(|v| v.layers.objectives),
            xray_objectives: vp.map(|v| v.xray_objectives).filter(|on| *on),
            xray_hidden: vp.and_then(|v| v.xray_choice.as_ref().map(|h| h.iter().cloned().collect())),
        }
    }

    /// Saves the view settings if they've changed.
    pub fn save_view(&mut self, cx: &Context<Self>) {
        if !matches!(self.screen, Screen::Open(_)) {
            return;
        }
        let now = self.view_now(cx);
        if now != self.view_saved {
            self.prefs.view = now.clone();
            self.view_saved = now;
            self.save_prefs();
        }
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        if let Some(v) = self.viewport() {
            let look = match view {
                View::Schematic => Look::Schematic,
                View::XRay => Look::XRay,
                _ => Look::Render,
            };
            v.update(cx, |v, cx| v.set_look(look, cx));
        }
        if let Some(m) = self.map() {
            m.update(cx, |m, cx| m.set_mode(view_mode(view), cx));
        }
        cx.notify();
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
            e.update(cx, |e, cx| e.undo(&Undo, window, cx));
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor() {
            e.update(cx, |e, cx| e.redo(&Redo, window, cx));
        }
    }
}

fn view_mode(view: View) -> ViewMode {
    match view {
        View::Height => ViewMode::Height,
        _ => ViewMode::Surface,
    }
}

/// The values shown in the eight bound fields for a shape, by field index.
pub fn bound_values(shape: &Shape) -> [String; 8] {
    let f = regions::format_num;
    let e = String::new;
    match *shape {
        Shape::Cuboid { min, max } => [f(min[0]), f(min[1]), f(min[2]), f(max[0]), f(max[1]), f(max[2]), e(), e()],
        Shape::Cylinder { base, radius, height } => [f(base[0]), f(base[1]), f(base[2]), f(radius), f(height), e(), e(), e()],
        Shape::Sphere { origin, radius } => [f(origin[0]), f(origin[1]), f(origin[2]), f(radius), e(), e(), e(), e()],
        Shape::Point(p) | Shape::Block(p) => [f(p[0]), f(p[1]), f(p[2]), e(), e(), e(), e(), e()],
        Shape::Rectangle { min, max } => [f(min[0]), f(min[1]), f(max[0]), f(max[1]), e(), e(), e(), e()],
        Shape::Circle { center, radius } => [f(center[0]), f(center[1]), f(radius), e(), e(), e(), e(), e()],
    }
}

/// The shape with bound field `i` set to `v` (the inverse of [`bound_values`]).
pub fn with_bound(shape: Shape, i: usize, v: f64) -> Shape {
    match shape {
        Shape::Cuboid { mut min, mut max } => {
            if i < 3 {
                min[i] = v;
            } else if i < 6 {
                max[i - 3] = v;
            }
            Shape::Cuboid { min, max }
        }
        Shape::Cylinder { mut base, mut radius, mut height } => {
            match i {
                0..=2 => base[i] = v,
                3 => radius = v,
                4 => height = v,
                _ => {}
            }
            Shape::Cylinder { base, radius, height }
        }
        Shape::Sphere { mut origin, mut radius } => {
            match i {
                0..=2 => origin[i] = v,
                3 => radius = v,
                _ => {}
            }
            Shape::Sphere { origin, radius }
        }
        Shape::Point(mut p) => {
            if i < 3 {
                p[i] = v;
            }
            Shape::Point(p)
        }
        Shape::Block(mut p) => {
            if i < 3 {
                p[i] = v;
            }
            Shape::Block(p)
        }
        Shape::Rectangle { mut min, mut max } => {
            match i {
                0 | 1 => min[i] = v,
                2 | 3 => max[i - 2] = v,
                _ => {}
            }
            Shape::Rectangle { min, max }
        }
        Shape::Circle { mut center, mut radius } => {
            match i {
                0 | 1 => center[i] = v,
                2 => radius = v,
                _ => {}
            }
            Shape::Circle { center, radius }
        }
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

// --- Shell -----------------------------------------------------------------

impl Workspace {
    fn render_top_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let narrow = f32::from(window.viewport_size().width) < 760.;
        let Some(project) = self.project() else { return div() };
        let editor = project.editor.clone();
        let world_name = project.world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (_name, dirty, problems, can_undo, can_redo) = match &editor {
            Some(e) => {
                let e = e.read(cx);
                let m = model::meta(e.doc());
                (m.name.unwrap_or_else(|| "Untitled".into()), e.dirty, Self::problems(e.doc(), &self.includes).len(), e.can_undo(), e.can_redo())
            }
            None => (world_name, false, 0, false, false),
        };
        let mode = self.mode;
        let tab_w: f32 = if narrow { 56. } else { 104. };
        let index = Mode::ALL.iter().position(|&m| m == mode).unwrap_or(0);
        let from = self.tab_from.unwrap_or(index);
        let tabs = Mode::ALL.iter().enumerate().map(|(i, &m)| {
            let on = m == mode;
            let tip = SharedString::from(format!("{} (⌘{})", m.label(), i + 1));
            div()
                .id(m.label())
                .w(px(tab_w))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(on, |d| d.text_color(color(theme::INK)))
                .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.text_color(color(theme::INK))))
                .active(|s| s.opacity(0.8))
                .when(narrow, |d| d.text_size(px(12.)))
                .child(if narrow { m.tiny_label() } else { m.short_label() })
                .tooltip(move |_, cx| cx.new(|_| crate::viewport::Tooltip(tip.clone())).into())
                .on_click(cx.listener(move |this, _, w, cx| this.set_mode(m, w, cx)))
        });
        // One underline shared by all tabs: it moves to the chosen one.
        let underline = div().absolute().bottom_0().h(px(2.)).w(px(tab_w - 32.)).rounded_full().bg(color(theme::ACCENT)).with_animation(
            SharedString::from(format!("tab-line-{from}-{index}")),
            gpui::Animation::new(std::time::Duration::from_millis(crate::motion::MOVE_MS)).with_easing(crate::motion::ease_in_out),
            move |d, t| d.left(px(crate::motion::lerp(from as f32, index as f32, t) * tab_w + 16.)),
        );
        let saved = self.pulse.as_deref() == Some("saved");
        let status: gpui::AnyElement = if dirty {
            div()
                .id("dirty")
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(7.)).rounded_full().bg(color(theme::WARN)))
                .tooltip(|_, cx| cx.new(|_| crate::viewport::Tooltip("Unsaved changes · ⌘S".into())).into())
                .into_any_element()
        } else if saved {
            // Saved: the dot gives way to a tick, which pulses once.
            div()
                .relative()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .child(crate::motion::icon_in(icon("check", 14.).text_color(color(theme::ACCENT)), SharedString::from(format!("saved-{}", self.seq))))
                .child(div().absolute().left(px(5.)).top(px(5.)).size(px(6.)).child(crate::motion::pulse_ring(SharedString::from(format!("saved-ring-{}", self.seq)), color(theme::ACCENT), 6.)))
                .into_any_element()
        } else {
            div().size(px(16.)).into_any_element()
        };
        div()
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(theme::S4))
            .px(px(theme::S4))
            .bg(color(theme::SURFACE))
            .border_b_1()
            .border_color(color(theme::HAIRLINE))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .items_center()
                    .gap(px(theme::S2))
                    .child(icon("logo", 18.).text_color(color(theme::ACCENT)))
                    .child(status),
            )
            .child(div().relative().h_full().flex().children(tabs).child(underline))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .items_center()
                    .gap(px(theme::S1))
                    .when(problems > 0, |d| {
                        d.child(
                            div()
                                .id("warnings")
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .h(px(28.))
                                .px(px(theme::S2))
                                .rounded(px(theme::R))
                                .text_color(color(theme::WARN))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(theme::RAISED)))
                                .child(icon("warning", 14.).text_color(color(theme::WARN)))
                                .child(problems.to_string())
                                .tooltip(move |_, cx| cx.new(|_| crate::viewport::Tooltip(plural(problems, "problem", "problems").into())).into())
                                .on_click(cx.listener(|this, _, w, cx| {
                                    if this.mode == Mode::Regions {
                                        this.dock = DockTab::Problems;
                                        cx.notify();
                                    } else {
                                        this.set_mode(Mode::Xml, w, cx);
                                    }
                                })),
                        )
                    })
                    .when(!narrow, |d| d.child(theme::icon_button("undo", "undo").when(!can_undo, |d| d.opacity(0.35)).tooltip(|_, cx| cx.new(|_| crate::viewport::Tooltip("Undo · ⌘Z".into())).into()).on_click(cx.listener(|this, _, w, cx| this.undo(&Undo, w, cx)))))
                    .when(!narrow, |d| d.child(theme::icon_button("redo", "redo").when(!can_redo, |d| d.opacity(0.35)).tooltip(|_, cx| cx.new(|_| crate::viewport::Tooltip("Redo · ⇧⌘Z".into())).into()).on_click(cx.listener(|this, _, w, cx| this.redo(&Redo, w, cx)))))
                    .when(!narrow && mode != Mode::Export, |d| d.child(div().w(px(theme::S2))))
                    // One primary action per screen: Prune has its own, Export is this page.
                    .when(!narrow && mode == Mode::Prune, |d| d.child(theme::button("export-map", "Export").on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Export, w, cx)))))
                    .when(!narrow && !matches!(mode, Mode::Prune | Mode::Export), |d| d.child(theme::primary_button("export-map", "Export").on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Export, w, cx))))),
            )
    }

    fn render_toast(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (text, err) = self.message.clone()?;
        // A new message enters once; information leaves on its own after a few
        // seconds, problems stay until dismissed.
        if self.toast_shown.as_ref() != Some(&text) {
            self.toast_shown = Some(text.clone());
            self.toast_n += 1;
            if !err {
                let (n, shown) = (self.toast_n, text.clone());
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.toast_n == n && this.message.as_ref().is_some_and(|(t, _)| *t == shown) {
                            this.message = None;
                            this.toast_shown = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        let id = SharedString::from(format!("toast-{}", self.toast_n));
        let toast = div()
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .pl(px(theme::S3))
            .pr(px(theme::S1))
            .py(px(theme::S1))
            .rounded(px(theme::R))
            .bg(color(theme::RAISED_2))
            .border_1()
            .border_color(color(theme::HAIRLINE_STRONG))
            .shadow_lg()
            .text_size(px(12.))
            .child(icon(if err { "warning" } else { "check" }, 14.).text_color(color(if err { theme::ERR } else { theme::ACCENT })))
            .child(div().max_w(px(420.)).text_color(color(theme::INK)).child(text))
            .child(theme::icon_button("dismiss", "close").on_click(cx.listener(|this, _, _, cx| {
                this.message = None;
                this.toast_shown = None;
                cx.notify();
            })));
        Some(div().absolute().bottom(px(theme::S4)).right(px(theme::S4)).child(crate::motion::enter(toast, id, 8.)).into_any_element())
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Collapsing a group or switching the view mode redraws here: keep them saved.
        self.save_view(cx);
        let root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(color(theme::BG))
            .text_color(color(theme::TEXT))
            .text_size(px(13.))
            .font_family(theme::SANS)
            .key_context("Workspace")
            .track_focus(&self.focus)
            // Escape closes an open menu (an add menu, a picker, a row's ⋯) before
            // anything else sees it: a text field keeps its text, the 3D view its selection.
            .capture_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && (this.module_popup.is_some() || this.module_context.is_some() || this.region_context.is_some() || this.layers_open) {
                    cx.stop_propagation();
                    this.module_context = None;
                    this.region_context = None;
                    this.layers_open = false;
                    this.close_popup(cx);
                }
                // Prune's tools: B brush, L lasso (Prune has no text fields to type into).
                let k = &e.keystroke;
                if this.mode == Mode::Prune && !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt) {
                    if let ("b" | "l", Some(map)) = (k.key.as_str(), this.map()) {
                        let on = k.key == "l";
                        map.update(cx, |m, cx| m.set_lasso(on, cx));
                    }
                }
            }))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::add_recipe))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &ShowPrune, w, cx| this.set_mode(Mode::Prune, w, cx)))
            .on_action(cx.listener(|this, _: &ShowRegions, w, cx| this.set_mode(Mode::Regions, w, cx)))
            .on_action(cx.listener(|this, _: &ShowMeta, w, cx| this.set_mode(Mode::Meta, w, cx)))
            .on_action(cx.listener(|this, _: &ShowXml, w, cx| this.set_mode(Mode::Xml, w, cx)))
            .on_action(cx.listener(|this, _: &ShowExport, w, cx| this.set_mode(Mode::Export, w, cx)))
            ;

        if !matches!(self.screen, Screen::Open(_)) {
            let welcome = self.render_welcome(cx);
            return root.child(welcome).children(self.render_toast(cx));
        }
        let top = self.render_top_bar(window, cx);
        let body = match self.mode {
            Mode::Regions => self.render_regions(window, cx),
            Mode::Prune => self.render_prune(cx),
            Mode::Meta => self.render_meta(window, cx),
            Mode::Xml => self.render_xml(cx),
            Mode::Export => self.render_export(cx),
        };
        root.child(top)
            // Each page rises into place as its tab is chosen.
            .child(div().flex_1().min_h(px(0.)).flex().child(crate::motion::enter(div().flex_1().min_w(px(0.)).flex().child(body), SharedString::from(format!("page-{:?}", self.mode)), 6.)))
            .children(self.render_toast(cx))
            .on_mouse_down(MouseButton::Left, |_, _, _| {})
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, w, cx| {
                // Resizing map.xml: its left edge follows the pointer.
                if let Some((start_x, start_w)) = this.xml_drag {
                    let width = f32::from(w.viewport_size().width);
                    this.xml_w = (start_w + start_x - f32::from(e.position.x)).clamp(320., (width - 420.).max(320.));
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.xml_drag.take().is_some() {
                    cx.notify();
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_takes_a_created_date() {
        for t in TEMPLATES {
            let doc = Document::parse(t.xml);
            let edit = model::set_header_text(&doc, "created", "2026-12-19").unwrap_or_else(|| panic!("{} can't take a date", t.name));
            let out = pgm_xml::apply_edits(t.xml, &[edit]);
            let doc = Document::parse(&out);
            assert!(!doc.has_errors(), "{}", t.name);
            assert_eq!(model::meta(&doc).created.as_deref(), Some("2026-12-19"), "{}", t.name);
        }
    }

    #[test]
    fn bound_fields_round_trip() {
        let shapes = [
            Shape::Cuboid { min: [0., 1., 2.], max: [3., 4., 5.] },
            Shape::Cylinder { base: [0.5, 10., 0.5], radius: 3., height: 4. },
            Shape::Sphere { origin: [1., 2., 3.], radius: 5.5 },
            Shape::Point([1.5, 64., -2.5]),
        ];
        for s in shapes {
            let vals = bound_values(&s);
            let mut rebuilt = s;
            for (i, v) in vals.iter().enumerate() {
                if let Ok(v) = v.parse::<f64>() {
                    rebuilt = with_bound(rebuilt, i, v);
                }
            }
            assert_eq!(rebuilt, s);
        }
        assert_eq!(with_bound(shapes[0], 4, 9.), Shape::Cuboid { min: [0., 1., 2.], max: [3., 9., 5.] });
    }
}

/// Copies a world folder to `to` (which must be new or empty), writing `xml`
/// as its map.xml. The lock file of a world open in Minecraft is left behind.
fn copy_world(from: &Path, to: &Path, xml_name: &std::ffi::OsStr, xml: &str) -> std::io::Result<()> {
    if to.starts_with(from) {
        return Err(std::io::Error::other("choose a folder outside the world itself"));
    }
    if to.exists() && std::fs::read_dir(to)?.next().is_some() {
        return Err(std::io::Error::other(format!("{} already has files in it; choose a new name", to.display())));
    }
    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == "session.lock" {
                continue;
            }
            let ty = entry.file_type()?;
            if ty.is_dir() {
                copy_dir(&entry.path(), &to.join(&name))?;
            } else if ty.is_file() {
                std::fs::copy(entry.path(), to.join(&name))?;
            }
        }
        Ok(())
    }
    copy_dir(from, to)?;
    std::fs::write(to.join(xml_name), xml)
}

#[cfg(test)]
mod save_as_tests {
    use super::copy_world;

    #[test]
    fn a_copy_has_the_new_map_and_leaves_the_original() {
        let base = std::env::temp_dir().join(format!("pgm-pilot-save-as-{}", std::process::id()));
        let (from, to) = (base.join("world"), base.join("world copy"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(from.join("region")).unwrap();
        std::fs::write(from.join("map.xml"), "old").unwrap();
        std::fs::write(from.join("region/r.0.0.mca"), "chunks").unwrap();
        std::fs::write(from.join("session.lock"), "lock").unwrap();
        copy_world(&from, &to, "map.xml".as_ref(), "new").unwrap();
        assert_eq!(std::fs::read_to_string(to.join("map.xml")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(to.join("region/r.0.0.mca")).unwrap(), "chunks");
        assert!(!to.join("session.lock").exists());
        assert_eq!(std::fs::read_to_string(from.join("map.xml")).unwrap(), "old");
        // Never over a folder that has things in it, or inside the world.
        assert!(copy_world(&from, &to, "map.xml".as_ref(), "x").is_err());
        assert!(copy_world(&from, &from.join("inner"), "map.xml".as_ref(), "x").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
