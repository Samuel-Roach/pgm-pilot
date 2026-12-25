//! Regions mode (the Main board): outliner, 3D view or map with the Layers
//! panel, the XML dock, and the inspector for the selected region.

use gpui::{AnimationExt, AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px};
use pgm_xml::model::{self, MapShape, Role, Shape};
use pgm_xml::pgm::{self, FeatureIndex, Namespace};
use pgm_xml::{Document, NodeId, regions};

use crate::icons::icon;
use crate::motion;
use crate::theme::{self, chip, color, label, mono, plural, rgb3};
use crate::viewport::Tooltip;
use crate::viewport::camera::Preset;
use crate::viewport::{Layers, shape_color};
use crate::workspace::{DockTab, Mode, Problem, View, Workspace};

pub(crate) struct Row {
    pub(crate) element: NodeId,
    pub(crate) label: String,
    pub(crate) kind: String,
    pub(crate) color: [u8; 3],
}

const OBJECTIVES: &[&str] = &["wool", "destroyable", "core", "flag", "control-point", "hill", "payload", "monument"];

pub(crate) fn outliner_groups(doc: &Document, shapes: &[MapShape], colors: &std::collections::HashMap<String, [u8; 3]>) -> Vec<(&'static str, Vec<Row>)> {
    let index = FeatureIndex::build(doc);
    let muted = [138, 145, 156];
    let mut teams = Vec::new();
    let mut regions_rows = Vec::new();
    let mut kits = Vec::new();
    for d in &index.definitions {
        match d.ns {
            Namespace::Team if doc.node(d.element).parent.and_then(|p| doc.name(p)) == Some("teams") => {
                let name = doc.simple_text(d.element).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| d.id.clone());
                let max = doc.attr_value(d.element, "max").map(|m| format!(" · max {m}")).unwrap_or_default();
                let c = doc.attr_value(d.element, "color").map(|c| model::chat_color(&c)).unwrap_or(muted);
                teams.push(Row { element: d.element, label: format!("{name}{max}"), kind: "team".into(), color: c });
            }
            Namespace::Region => {
                let shape = shapes.iter().find(|s| s.element == d.element);
                let c = shape.map(|s| shape_color(s, colors)).unwrap_or(muted);
                regions_rows.push(Row { element: d.element, label: d.id.clone(), kind: doc.name(d.element).unwrap_or("").into(), color: c });
            }
            Namespace::Kit | Namespace::Filter => {
                let team_color = colors.iter().find(|(t, _)| d.id.contains(t.trim_end_matches("-team"))).map(|(_, c)| *c).unwrap_or(muted);
                kits.push(Row { element: d.element, label: d.id.clone(), kind: if d.ns == Namespace::Kit { "kit".into() } else { "filter".into() }, color: team_color });
            }
            _ => {}
        }
    }
    let mut objectives = Vec::new();
    for el in doc.elements() {
        let Some(name) = doc.name(el) else { continue };
        if !OBJECTIVES.contains(&name) {
            continue;
        }
        // Skip containers like <wools> and nested posts.
        if doc.node(el).parent.and_then(|p| doc.name(p)).is_some_and(|p| OBJECTIVES.contains(&p)) {
            continue;
        }
        let attr = |n: &str| doc.attr_value(el, n).map(|v| v.into_owned());
        let c = attr("color").map(|c| pgm_world::colors::block_color(&format!("{c}_wool"))).or_else(|| attr("team").or(attr("owner")).and_then(|t| colors.get(&t).copied())).unwrap_or(muted);
        let title = attr("name").or_else(|| attr("color").map(|c| format!("{} {name}", capitalise(&c.replace('_', " "))))).or_else(|| attr("id")).unwrap_or_else(|| name.to_string());
        objectives.push(Row { element: el, label: title, kind: name.into(), color: c });
    }
    vec![("Teams", teams), ("Regions", regions_rows), ("Objectives", objectives), ("Kits & filters", kits)]
}

/// The icon for an outliner row's kind: a region's shape, or what the thing is.
pub(crate) fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "cuboid" => "cuboid",
        "cylinder" => "cylinder",
        "sphere" => "sphere",
        "rectangle" => "rectangle",
        "circle" => "circle",
        "block" => "block",
        "point" => "point",
        "union" => "union",
        "intersect" => "intersect",
        "complement" => "subtract",
        "negative" => "negative",
        "mirror" => "mirror",
        "translate" => "translate",
        "half" => "half",
        "everywhere" | "nowhere" => "frame",
        "team" => "user",
        "kit" => "gift",
        "filter" => "filter",
        "wool" | "destroyable" | "core" | "monument" => "i-block",
        "flag" => "flag",
        "control-point" | "hill" | "payload" => "target",
        _ => "tag",
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Spawn => "Team spawn",
        Role::ObserverSpawn => "Observer spawn",
        Role::Objective => "Objective",
        Role::Protection => "Protected area",
        Role::KitArea => "Kit area",
        Role::Other => "No role yet",
    }
}

fn shape_kind(s: &Shape) -> &'static str {
    match s {
        Shape::Cuboid { .. } => "cuboid",
        Shape::Rectangle { .. } => "rectangle",
        Shape::Circle { .. } => "circle",
        Shape::Cylinder { .. } => "cylinder",
        Shape::Sphere { .. } => "sphere",
        Shape::Block(_) => "block",
        Shape::Point(_) => "point",
    }
}

/// The 72px Layers button's thumbnail: a few blocks in the view's colours.
fn thumb(view: View) -> gpui::Div {
    let (bg, cells): (u32, [u32; 6]) = match view {
        View::Render => (0x3f5fbf, [0x7fb238, 0x8f7748, 0x7fb238, 0x993333, 0x7fb238, 0x334cb2]),
        View::Map => (0x2d5f8f, [0x5d8a3c, 0x9c7a4a, 0x5d8a3c, 0x8a4a42, 0x5d8a3c, 0x4a5f8a]),
        View::Height => (0x182c62, [0x248c60, 0xd6c454, 0x248c60, 0xfafafa, 0x248c60, 0xd6c454]),
        View::Schematic => (0x0b0d10, [0x3b424c, 0x2c3139, 0x3b424c, 0xef6f6c, 0x3b424c, 0x5fcf8f]),
        View::XRay => (0x3f5fbf, [0x3f5fbf, 0xc8c8c8, 0x3f5fbf, 0xd8d8d8, 0x993333, 0x3f5fbf]),
    };
    div().size_full().bg(color(bg)).p(px(6.)).flex().flex_wrap().gap(px(3.)).children(cells.map(|c| div().w(px(16.)).h(px(12.)).rounded(px(2.)).bg(color(c))))
}

impl Workspace {
    pub fn render_regions(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let outliner = self.render_outliner(cx);
        let extras = self.render_region_extras(_window, cx);
        let inspector = self.render_region_inspector(cx).children(extras);
        let dock = self.render_dock(cx);
        let Some(project) = self.project() else { return div().into_any_element() };
        let view: AnyElement = if self.view.is_3d() { project.viewport.clone().into_any_element() } else { project.map.clone().into_any_element() };
        let no_xml = project.editor.is_none();
        let layers = self.render_layers(cx);
        div()
            .size_full()
            .flex()
            .child(outliner)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h(px(0.))
                            .child(view)
                            .children(layers)
                            .when(no_xml, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(60.))
                                        .left(px(64.))
                                        .p(px(theme::S3))
                                        .rounded(px(theme::R))
                                        .bg(theme::alpha(theme::SURFACE, 0.95))
                                        .shadow_lg()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.))
                                        .child("No map.xml yet")
                                        .child(theme::primary_button("pick-template", "Choose a gamemode").on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Xml, w, cx)))),
                                )
                            }),
                    )
                    .child(dock),
            )
            // Details settle in afresh for each selection.
            .child(motion::enter(inspector, SharedString::from(format!("insp-{}", self.selection.as_ref().map(|s| format!("{}{:?}", s.kind, s.id)).unwrap_or_default())), 6.))
            .children(self.render_region_context(cx))
            .children(self.render_folder_context(cx))
            .into_any_element()
    }

    fn render_outliner(&mut self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut panel = div()
            .id("outliner")
            .flex_none()
            .w(px(248.))
            .h_full()
            .overflow_y_scroll()
            .bg(color(theme::SURFACE))
            .border_r_1()
            .border_color(color(theme::HAIRLINE))
            .py(px(theme::S3))
            .flex()
            .flex_col()
            .child(div().px(px(theme::S3)).pb(px(theme::S2)).child(self.outline_filter.clone()));
        let (Some(editor), Some(viewport)) = (self.editor(), self.viewport()) else {
            return panel.child(div().px(px(14.)).child(label("No map.xml yet")));
        };
        let filter = self.outline_filter.read(cx).content.to_lowercase();
        let ed = editor.read(cx);
        let doc = ed.doc();
        let selected = self.resolve_selection(doc);
        let vp = viewport.read(cx);
        let shapes = model::shapes(doc);
        let colors = model::team_colors(doc).into_iter().map(|(t, c)| (t, model::chat_color(&c))).collect();
        let _ = vp;
        let groups: Vec<(&'static str, Vec<Row>)> = outliner_groups(doc, &shapes, &colors)
            .into_iter()
            .map(|(g, rows)| (g, rows.into_iter().filter(|r| filter.is_empty() || r.label.to_lowercase().contains(&filter) || r.kind.contains(&filter)).collect()))
            .collect();
        let mut region_items = None;
        let groups: Vec<(&'static str, Vec<Row>)> = groups
            .into_iter()
            .map(|(g, rows)| {
                if g == "Regions" {
                    let ids: Vec<Row> = rows.iter().map(|r| Row { element: r.element, label: r.label.clone(), kind: r.kind.clone(), color: r.color }).collect();
                    region_items = Some(crate::panels::outliner::region_items(doc, ids));
                }
                (g, rows)
            })
            .collect();
        for (gi, (group, rows)) in groups.into_iter().enumerate() {
            if rows.is_empty() {
                continue;
            }
            let collapsed = self.outline_collapsed.contains(group) && filter.is_empty();
            let hidden = self.outline_hidden.contains(group);
            let count = rows.len();
            let hover = SharedString::from(format!("og-{group}"));
            panel = panel.child(
                div()
                    .id(SharedString::from(format!("outline-group-{group}")))
                    .group(hover.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .mt(px(if gi == 0 { 0. } else { theme::S2 }))
                    .mx(px(theme::S2))
                    .px(px(theme::S1))
                    .rounded(px(theme::R))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(color(theme::INK_3))
                    .hover(|s| s.text_color(color(theme::INK_2)))
                    .child(motion::chevron(SharedString::from(format!("og-chev-{group}-{collapsed}")), !collapsed, color(theme::INK_3)))
                    .child(div().flex_1().child(group))
                    // The count, which the eye takes over on hover (and keeps while hidden).
                    .child(crate::panels::outliner::eye_slot(
                        &hover,
                        hidden,
                        crate::panels::outliner::count_mark(count),
                        div()
                            .id(SharedString::from(format!("outline-eye-{group}")))
                            .child(motion::icon_in(icon(if hidden { "eye-off" } else { "eye" }, 13.).text_color(color(theme::INK_2)), SharedString::from(format!("og-eye-{group}-{hidden}"))))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(if hidden { "Show in the 3D view".into() } else { "Hide from the 3D view".into() })).into())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                if !this.outline_hidden.remove(group) {
                                    this.outline_hidden.insert(group.to_string());
                                }
                                this.doc_changed(w, cx);
                                cx.notify();
                            })),
                    ))
                    .when(group == "Regions", |d| {
                        // Dropping a region on the group takes it out of its folder.
                        d.drag_over::<crate::panels::outliner::RegionDrag>(|s, _, _, _| s.bg(color(theme::ACCENT_FILL))).on_drop(cx.listener(|this, dr: &crate::panels::outliner::RegionDrag, _, cx| {
                            for r in &dr.ids {
                                this.prefs.file_region(r, None, None);
                            }
                            this.save_prefs();
                            cx.notify();
                        }))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.outline_collapsed.remove(group) {
                            this.outline_collapsed.insert(group.to_string());
                        }
                        cx.notify();
                    })),
            );
            if collapsed {
                continue;
            }
            if group == "Regions" {
                if let Some(items) = region_items.take() {
                    panel = panel.children(self.region_tree(items, hidden, !filter.is_empty(), cx));
                    continue;
                }
            }
            for (ri, r) in rows.into_iter().enumerate() {
                let on = selected == Some(r.element);
                let el = r.element;
                panel = panel.child(motion::stagger(
                    div()
                        .id(("row", gi * 10_000 + ri))
                        .flex()
                        .items_center()
                        .gap(px(theme::S2))
                        .h(px(28.))
                        .mx(px(theme::S2))
                        .pl(px(theme::S2))
                        .pr(px(theme::S1))
                        .rounded(px(theme::R))
                        .cursor_pointer()
                        .when(on, |d| d.bg(color(theme::RAISED_2)).text_color(color(theme::INK)))
                        .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK))))
                        .when(hidden, |d| d.opacity(0.5))
                        .child(div().w(px(14.)).flex_none().flex().justify_center().child(theme::swatch(rgb3(r.color, 1.))))
                        // The name keeps its room; the kind gives way first.
                        .child(div().flex_shrink(1.).min_w(px(40.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(r.label))
                        .child(div().flex_1())
                        .child(div().w(px(24.)).h(px(22.)).flex_none().child(crate::panels::outliner::kind_mark(&r.kind).size_full().flex().items_center().justify_end()))
                        .on_click(cx.listener(move |this, _, w, cx| this.jump_to(el, w, cx))),
                    SharedString::from(format!("orow-{group}-{ri}")),
                    ri.min(12),
                ));
            }
        }
        panel
    }

    fn render_layers(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(viewport) = self.viewport() else { return Vec::new() };
        let vp = viewport.read(cx);
        let (layers, preset) = (vp.layers, vp.preset);
        let current = self.view;
        let next = if current.is_3d() { View::Map } else { View::Render };
        let mut out = vec![
            div()
                .id("layers-button")
                .absolute()
                .left(px(12.))
                .bottom(px(12.))
                .size(px(72.))
                .rounded(px(theme::R))
                .border_2()
                .border_color(color(theme::INK))
                .shadow_lg()
                .overflow_hidden()
                .flex()
                .flex_col()
                .cursor_pointer()
                .child(div().flex_1().child(thumb(next)))
                .child(div().flex().items_center().justify_center().gap(px(4.)).bg(theme::alpha(theme::BG, 0.75)).text_size(px(11.)).font_weight(FontWeight::MEDIUM).py(px(3.)).child(icon("layers", 12.).text_color(color(theme::INK))).child("Layers"))
                // Seen before the open panel's click-outside, which would close it only for this click to open it again.
                .capture_any_mouse_down(cx.listener(|this, _, _, _| this.layers_button_down = true))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.layers_button_down = false;
                    this.layers_open = !this.layers_open;
                    cx.notify();
                }))
                .into_any_element(),
        ];
        if !self.layers_open {
            return out;
        }
        let views = View::ALL.iter().enumerate().map(|(i, &v)| {
            let on = v == current;
            div()
                .id(("view", i))
                .flex()
                .flex_col()
                .gap(px(6.))
                .cursor_pointer()
                .child(div().h(px(64.)).rounded(px(theme::R)).overflow_hidden().border_2().border_color(if on { color(theme::ACCENT) } else { theme::alpha(theme::BG, 0.) }).hover(|s| s.border_color(color(theme::HAIRLINE_STRONG))).child(thumb(v)))
                .child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .when(on, |d| d.text_color(color(theme::INK)))
                        .when(!on, |d| d.text_color(color(theme::INK_2)))
                        .child(v.label()),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(v, cx)))
        });
        let flipped = self.flip.clone();
        let toggle = |id: &'static str, text: &'static str, on: bool, f: fn(&mut Layers), cx: &Context<Self>| {
            let anim = flipped.as_ref().filter(|(k, _, when)| k == id && when.elapsed() < crate::panels::kit::FLIP_FRESH).map(|(_, at, _)| *at);
            div().flex().items_center().gap(px(theme::S2)).h(px(28.)).child(crate::panels::kit::switch(id, on, anim).on_click(cx.listener(move |this, _, _, cx| {
                this.seq += 1;
                this.flip = Some((id.to_string(), this.seq, std::time::Instant::now()));
                if let Some(v) = this.viewport() {
                    v.update(cx, |v, cx| {
                        let mut l = v.layers;
                        f(&mut l);
                        v.set_layers(l, cx);
                    });
                }
                this.sync_map_labels(cx);
                cx.notify();
            }))).child(text)
        };
        let cams = Preset::ALL.iter().map(|&p| {
            chip(p.label(), p.label(), p == preset).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(v) = this.viewport() {
                    v.update(cx, |v, cx| v.apply_preset(p, cx));
                }
                if !this.view.is_3d() {
                    this.set_view(View::Render, cx);
                }
                cx.notify();
            }))
        });
        out.push(
            div()
                .id("layers-panel")
                .absolute()
                .left(px(96.))
                .bottom(px(12.))
                .w(px(400.))
                .bg(color(theme::SURFACE))
                .border_1()
                .border_color(color(theme::HAIRLINE_STRONG))
                .rounded(px(theme::R))
                .p(px(theme::S4))
                .flex()
                .flex_col()
                .gap(px(theme::S4))
                .shadow_lg()
                // It reaches over the mode bar: hovering it mustn't show the tabs' tooltips.
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if std::mem::take(&mut this.layers_button_down) {
                        return;
                    }
                    this.layers_open = false;
                    cx.notify();
                }))
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(div().grid().grid_cols(3).gap(px(10.)).children(views))
                .child(theme::hairline())
                .child(
                    div().child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_x(px(theme::S4))
                            .child(toggle("ov-regions", "Regions", layers.regions, |l| l.regions = !l.regions, cx))
                            .child(toggle("ov-objectives", "Objectives", layers.objectives, |l| l.objectives = !l.objectives, cx))
                            .child(toggle("ov-spawns", "Spawns & points", layers.spawns, |l| l.spawns = !l.spawns, cx)),
                    ),
                )
                .child(theme::hairline())
                .child(toggle("ov-grid", "Chunk grid", layers.grid, |l| l.grid = !l.grid, cx))
                .child(theme::hairline())
                .child(div().flex().flex_wrap().p(px(2.)).gap(px(2.)).rounded(px(theme::R)).bg(color(theme::RAISED)).children(cams))
                .child(theme::hairline())
                .child(
                    div()
                        .id("map-centre")
                        .flex()
                        .items_center()
                        .gap(px(theme::S2))
                        .child(icon("target", 14.).text_color(color(theme::INK_2)))
                        .child(div().w(px(84.)).child("Map centre"))
                        .child(div().flex_1().child(self.center_input.clone()))
                        .tooltip(|_, cx| cx.new(|_| Tooltip("x, z · turned and mirrored copies of regions go about this point. Empty uses the middle of the world.".into())).into()),
                )
                // It slides out from the Layers button, its trigger.
                .with_animation("layers-in", gpui::Animation::new(std::time::Duration::from_millis(200)).with_easing(motion::ease_out), |d, t| d.left(px(96. - 12. * (1. - t))).opacity(t))
                .into_any_element(),
        );
        out
    }

    fn render_dock(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let collapsed = self.dock_collapsed;
        let dock = div().flex_none().h(px(if collapsed { 36. } else { 290. })).flex().flex_col().bg(color(theme::SURFACE)).border_t_1().border_color(color(theme::HAIRLINE));
        let Some(editor) = self.editor() else {
            return dock.child(div().p(px(theme::S4)).child(label("No map.xml yet")));
        };
        let ed = editor.read(cx);
        let doc = ed.doc();
        let problems = Self::problems(doc, &self.includes);
        let selected = self.resolve_selection(doc);
        let sync = match selected {
            Some(el) => {
                let line = ed.line_index().line_col(doc.node(el).range.start).0 + 1;
                let id = doc.attr_value(el, "id").map(|v| v.into_owned()).unwrap_or_else(|| doc.name(el).unwrap_or("").to_string());
                format!("In sync · {id} is on line {line}")
            }
            None => "In sync with the 3D view and forms".into(),
        };
        let tab = self.dock;
        let tab_button = |id: &'static str, t: DockTab, child: gpui::AnyElement, cx: &Context<Self>| {
            let on = t == tab && !collapsed;
            div()
                .id(id)
                .relative()
                .h_full()
                .flex()
                .items_center()
                .px(px(theme::S3))
                .cursor_pointer()
                .when(on, |d| d.text_color(color(theme::INK)).child(div().absolute().bottom_0().left(px(theme::S3)).right(px(theme::S3)).h(px(2.)).rounded_full().bg(color(theme::ACCENT))))
                .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.text_color(color(theme::INK))))
                .child(child)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.dock = t;
                    this.set_dock_collapsed(false, cx);
                }))
        };
        let n = problems.len();
        let header = div()
            .flex()
            .items_center()
            .h(px(36.))
            .flex_none()
            .px(px(theme::S1))
            .border_b_1()
            .border_color(color(theme::HAIRLINE))
            .child(tab_button("dock-xml", DockTab::Xml, mono("map.xml").text_size(px(12.)).into_any_element(), cx))
            .child(tab_button(
                "dock-problems",
                DockTab::Problems,
                div().flex().gap(px(6.)).child("Problems").when(n > 0, |d| d.child(div().text_color(color(theme::WARN)).child(n.to_string()))).into_any_element(),
                cx,
            ))
            .child(tab_button("dock-outline", DockTab::Outline, div().child("Outline").into_any_element(), cx))
            .child(div().flex_1())
            .child(div().id("dock-sync").size(px(20.)).flex().items_center().justify_center().child(div().size(px(6.)).rounded_full().bg(color(theme::ACCENT))).tooltip(move |_, cx| cx.new(|_| Tooltip(sync.clone().into())).into()))
            .child(
                div()
                    .id("dock-toggle")
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::R))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(theme::RAISED)))
                    // The chevron turns to show which way the panel will go.
                    .child(icon("chevron", 14.).text_color(color(theme::INK_2)).with_animation(SharedString::from(format!("dock-chev-{collapsed}")), gpui::Animation::new(std::time::Duration::from_millis(motion::MOVE_MS)).with_easing(motion::ease_in_out), move |svg, t| {
                        let (a, b) = if collapsed { (std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2) } else { (-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2) };
                        svg.with_transformation(gpui::Transformation::rotate(gpui::Radians(motion::lerp(a, b, t))))
                    }))
                    .tooltip(move |_, cx| cx.new(|_| Tooltip(if collapsed { "Show panel".into() } else { "Hide panel".into() })).into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        let c = !this.dock_collapsed;
                        this.set_dock_collapsed(c, cx);
                    })),
            );
        if collapsed {
            return dock.child(header);
        }
        let body: AnyElement = match tab {
            DockTab::Xml => editor.clone().into_any_element(),
            DockTab::Problems => self.problem_list(&problems, ed.line_index(), cx).into_any_element(),
            DockTab::Outline => {
                let items = pgm::outline(doc).into_iter().enumerate().map(|(i, item)| {
                    let off = doc.node(item.element).range.start;
                    div()
                        .id(("dock-outline-item", i))
                        .flex()
                        .items_center()
                        .h(px(26.))
                        .pl(px(16. + 12. * item.depth as f32))
                        .pr(px(16.))
                        .cursor_pointer()
                        .text_color(color(theme::INK_2))
                        .hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK)))
                        .child(div().flex_1().child(item.label))
                        .on_click(cx.listener(move |this, _, w, cx| this.reveal(off, w, cx)))
                });
                div().id("dock-outline").size_full().overflow_y_scroll().bg(color(theme::BG)).py(px(6.)).children(items).into_any_element()
            }
        };
        dock.child(header).child(div().flex_1().min_h(px(0.)).bg(color(theme::BG)).child(motion::enter(div().size_full().child(body), SharedString::from(format!("dock-body-{tab:?}")), 4.)))
    }

    pub fn problem_list(&self, problems: &[Problem], lines: &pgm_xml::syntax::LineIndex, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let rows = problems.iter().take(50).enumerate().map(|(i, p)| {
            let off = p.offset;
            let line = lines.line_col(off).0 + 1;
            motion::stagger(
                div()
                    .id(("problem", i))
                    .flex()
                    .items_start()
                    .gap(px(theme::S2))
                    .px(px(theme::S3))
                    .py(px(theme::S2))
                    .rounded(px(theme::R))
                    .line_height(px(18.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(theme::RAISED)))
                    .child(div().pt(px(2.)).child(icon(if p.error { "close" } else { "warning" }, 14.).text_color(color(if p.error { theme::ERR } else { theme::WARN }))))
                    .child(div().flex_1().child(theme::code_text(&p.message)))
                    .child(mono(line.to_string()).text_size(px(11.)).text_color(color(theme::INK_3)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.mode == Mode::Regions {
                            this.dock = DockTab::Xml;
                        }
                        this.reveal(off, w, cx);
                    })),
                ("problem-in", i),
                i,
            )
        });
        div()
            .id("problems")
            .size_full()
            .overflow_y_scroll()
            .p(px(theme::S1))
            .flex()
            .flex_col()
            .when(problems.is_empty(), |d| d.child(div().flex().items_center().gap(px(theme::S2)).p(px(theme::S3)).child(icon("check", 14.).text_color(color(theme::ACCENT))).child(label("No problems"))))
            .children(rows)
    }

    fn render_region_inspector(&mut self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let panel = div()
            .id("inspector")
            .flex_none()
            .w(px(300.))
            .h_full()
            .overflow_y_scroll()
            .bg(color(theme::SURFACE))
            .border_l_1()
            .border_color(color(theme::HAIRLINE))
            .p(px(theme::S4))
            .flex()
            .flex_col()
            .gap(px(theme::S6));
        let (Some(editor), Some(viewport)) = (self.editor(), self.viewport()) else {
            return panel.child(label("No map.xml yet. Pick a template in XML."));
        };
        let ed = editor.read(cx);
        let doc = ed.doc();
        let Some(el) = self.resolve_selection(doc) else {
            return panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(theme::S2))
                        .child(theme::h2("Nothing selected"))
                        .child(div().id("draw-help").child(icon("info", 14.).text_color(color(theme::INK_3))).tooltip(|_, cx| {
                            cx.new(|_| Tooltip("Pick a tool, drag out the footprint, release, move up to set the height and click. Esc cancels, Delete removes, F frames.".into())).into()
                        })),
                )
                .child(div().flex().flex_col().children(crate::viewport::DrawTool::SHAPES.iter().enumerate().map(|(i, &t)| {
                    let vp = viewport.clone();
                    motion::stagger(
                        div()
                            .id(SharedString::from(format!("draw-{}", t.name())))
                            .flex()
                            .items_center()
                            .gap(px(theme::S3))
                            .h(px(30.))
                            .px(px(theme::S2))
                            .mx(px(-8.))
                            .rounded(px(theme::R))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED)))
                            .child(icon(t.icon(), 16.).text_color(color(theme::INK_2)))
                            .child(div().flex_1().child(t.name()))
                            .child(mono(t.key()).text_size(px(11.)).text_color(color(theme::INK_3)))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(t.about().into())).into())
                            .on_click(move |_, _, cx| vp.update(cx, |v, cx| v.set_tool(t, cx))),
                        SharedString::from(format!("draw-row-{i}")),
                        i,
                    )
                })));
        };
        let vp = viewport.read(cx);
        let shapes = model::shapes(doc);
        let shape = shapes.iter().find(|s| s.element == el);
        let colors = model::team_colors(doc).into_iter().map(|(t, c)| (t, model::chat_color(&c))).collect();
        let id = doc.attr_value(el, "id").map(|v| v.into_owned());
        let kind = doc.name(el).unwrap_or("").to_string();
        let rgb = shape.map(|s| shape_color(s, &colors)).unwrap_or([138, 145, 156]);
        let index = FeatureIndex::build(doc);
        let _ = vp;
        let off = doc.node(el).range.start;

        let sub = match shape {
            Some(s) if kind != shape_kind(&s.shape) => format!("{kind} · {}", shape_kind(&s.shape)),
            Some(s) => shape_kind(&s.shape).to_string(),
            None => kind.clone(),
        };
        let mut panel = panel.child(
            div()
                .flex()
                .items_start()
                .gap(px(theme::S2))
                // The swatch sits on the title's line, not between title and kind.
                .child(div().h(px(22.)).flex().items_center().child(theme::swatch(rgb3(rgb, 1.))))
                .child(div().flex_1().min_w(px(0.)).flex().flex_col().child(mono(id.clone().unwrap_or_else(|| format!("<{kind}>"))).text_size(px(15.)).font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap()).child(label(sub)))
                .when(shape.is_some(), |d| {
                    d.child(theme::icon_button("frame", "frame").tooltip(|_, cx| cx.new(|_| Tooltip("Frame in view · F".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(v) = this.viewport() {
                            v.update(cx, |v, cx| v.frame_element(el, cx));
                        }
                    })))
                })
                .child(theme::icon_button("show-xml", "code").tooltip(|_, cx| cx.new(|_| Tooltip("Show in map.xml".into())).into()).on_click(cx.listener(move |this, _, w, cx| {
                    this.dock = DockTab::Xml;
                    this.reveal(off, w, cx);
                })))
                .child(theme::danger_icon_button("delete", "trash").tooltip(|_, cx| cx.new(|_| Tooltip("Delete · ⌫ (⌘Z undoes)".into())).into()).on_click(cx.listener(move |this, _, _, cx| this.delete_element(el, cx)))),
        );

        // Its properties, as one group: where it is, what it's for, its id.
        let mut props = div().flex().flex_col().gap(px(theme::GROUP_GAP));
        // Bounds.
        if let Some(s) = shape {
            let fields = &self.bound_inputs;
            let row = |name: &'static str, cells: Vec<gpui::AnyElement>| {
                // Coordinates share the whole value column in equal cells, out to the
                // panel's edge (no remove slot: a shape's bounds can't be unset).
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme::S3))
                    .min_h(px(theme::CONTROL_H + 4.))
                    .child(theme::field_label(name, theme::PANEL_LABEL_W))
                    .child(div().flex_1().min_w(px(0.)).flex().gap(px(6.)).children(cells.into_iter().map(|c| div().flex_1().min_w(px(0.)).child(c))))
            };
            let f = |i: usize| fields[i].clone().into_any_element();
            let rows: Vec<gpui::Div> = match s.shape {
                Shape::Cuboid { .. } => vec![row("Min", vec![f(0), f(1), f(2)]), row("Max", vec![f(3), f(4), f(5)])],
                Shape::Cylinder { .. } => vec![row("Base", vec![f(0), f(1), f(2)]), row("Radius", vec![f(3)]), row("Height", vec![f(4)])],
                Shape::Sphere { .. } => vec![row("Origin", vec![f(0), f(1), f(2)]), row("Radius", vec![f(3)])],
                Shape::Point(_) | Shape::Block(_) => vec![row("Position", vec![f(0), f(1), f(2)])],
                Shape::Rectangle { .. } => vec![row("Min", vec![f(0), f(1)]), row("Max", vec![f(2), f(3)])],
                Shape::Circle { .. } => vec![row("Centre", vec![f(0), f(1)]), row("Radius", vec![f(2)])],
            };
            let dims = match s.shape {
                Shape::Cuboid { min, max } => {
                    let d = [(max[0] - min[0]).abs(), (max[1] - min[1]).abs(), (max[2] - min[2]).abs()];
                    if d.iter().all(|v| v.is_finite()) { format!("{} × {} × {}", d[0], d[1], d[2]) } else { "Unbounded on a side".into() }
                }
                Shape::Cylinder { radius, height, .. } => format!("{} across · {} tall", regions::format_num(radius * 2.), regions::format_num(height)),
                Shape::Sphere { radius, .. } => format!("{} across", regions::format_num(radius * 2.)),
                Shape::Rectangle { .. } | Shape::Circle { .. } => "All heights".into(),
                _ => String::new(),
            };
            props = props.child(div().flex().flex_col().children(rows).when(!dims.is_empty(), |d| d.child(div().pl(px(theme::PANEL_LABEL_W + theme::S3)).child(label(dims)))));

            // Role.
            let role = s.role;
            let team = s.team.clone();
            let mut role_box = div().flex().flex_col().child(theme::labelled_wide(
                "Role",
                theme::PANEL_LABEL_W,
                div().flex().items_center().gap(px(theme::S2)).child(div().child(role_name(role))).when_some(team.clone(), |d, t| d.child(theme::swatch(rgb3(rgb, 1.))).child(mono(t).text_size(px(12.)).text_color(color(theme::INK_2)))),
            ));
            if matches!(role, Role::Other | Role::Protection | Role::KitArea) {
                if let Some(id) = id.clone() {
                    let teams: Vec<String> = index.definitions.iter().filter(|d| d.ns == Namespace::Team && doc.node(d.element).parent.and_then(|p| doc.name(p)) == Some("teams")).map(|d| d.id.clone()).collect();
                    if !teams.is_empty() {
                        role_box = role_box.child(
                            div().flex().flex_wrap().items_center().gap(px(theme::S1)).pl(px(theme::PANEL_LABEL_W + theme::S3)).child(div().text_size(px(12.)).text_color(color(theme::INK_3)).child("Spawn for")).children(teams.into_iter().enumerate().map(|(i, t)| {
                                let (team, region) = (t.clone(), id.clone());
                                let c = colors_get(&colors, &t);
                                let tip = SharedString::from(format!("Make it {t}'s spawn"));
                                div()
                                    .id(("spawn-for", i))
                                    .size(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(theme::R))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(theme::RAISED)))
                                    .child(div().size(px(12.)).rounded(px(3.)).bg(rgb3(c, 1.)))
                                    .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let (team, region) = (team.clone(), region.clone());
                                        this.edit_doc(cx, |doc| regions::add_team_spawn(doc, &team, &region).into_iter().collect());
                                        this.confirm("spawn".into(), cx);
                                    }))
                            })),
                        );
                    }
                }
            }
            props = props.child(role_box);
        } else {
            let mut attrs = div().flex().flex_col();
            // The id has its own row below.
            for (name, inp) in self.attr_inputs.iter().filter(|(n, _)| n != "id") {
                attrs = attrs.child(theme::labelled_wide(theme::sentence(name), theme::PANEL_LABEL_W, inp.clone()));
            }
            if self.attr_inputs.is_empty() {
                if let Some(t) = doc.simple_text(el) {
                    attrs = attrs.child(label(t.trim().to_string()));
                }
            }
            props = props.child(attrs);
        }

        // Id, renamed everywhere; then what uses it.
        if let Some(i) = &id {
            let ns = index.definitions.iter().find(|d| d.element == el).map(|d| d.ns).unwrap_or(Namespace::Region);
            let refs: Vec<_> = index.uses_of(ns, i);
            let tip = SharedString::from(format!("Enter renames it in all {}", plural(refs.len() + 1, "place", "places")));
            props = props.child(div().id("id-row").child(theme::labelled_wide("ID", theme::PANEL_LABEL_W, self.id_input.clone())).tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into()));
            panel = panel.child(std::mem::replace(&mut props, div()));
            let mut list = div().flex().flex_col();
            for (k, r) in refs.iter().take(12).enumerate() {
                let user = r.element;
                let off = doc.node(user).range.start;
                let name = doc.name(user).unwrap_or("?");
                let key = ["team", "id", "enter", "leave", "block", "use", "kit", "owner", "name"]
                    .iter()
                    .find_map(|k| doc.attr_value(user, k).filter(|v| v != i).map(|v| format!(" {k}=\"{v}\"")))
                    .unwrap_or_default();
                list = list.child(
                    div()
                        .id(("ref", k))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .px(px(theme::S2))
                        .rounded(px(theme::R))
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .cursor_pointer()
                        .text_color(color(theme::INK_2))
                        .hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK)))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(format!("<{name}{key}>"))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.dock = DockTab::Xml;
                            this.reveal(off, w, cx);
                        })),
                );
            }
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::S1))
                    .child(div().flex().items_baseline().gap(px(theme::S2)).child(theme::h2("Used by")).child(label(refs.len().to_string())))
                    .when(refs.is_empty(), |d| d.child(label("Nothing yet")))
                    .child(list.mx(px(-8.))),
            );
        } else {
            panel = panel.child(props);
        }
        panel
    }
}

const COMPOSITES: &[&str] = &["union", "intersect", "complement", "negative"];

impl Workspace {
    /// A list of region ids in a dropdown under its trigger; picking one calls `pick`.
    fn region_menu(&self, key: &str, options: Vec<String>, pick: std::rc::Rc<dyn Fn(&mut Workspace, String, &mut Window, &mut Context<Workspace>)>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.module_popup.as_deref() == Some(key);
        let exiting = !open && self.popup_exit.as_deref() == Some(key);
        if !(open || exiting) {
            return None;
        }
        let empty = options.is_empty();
        // Listed under the outliner's folders, when there are any.
        let secs = self.region_sections(options);
        let titled = secs.iter().any(|s| s.0.is_some());
        let mut list: Vec<AnyElement> = Vec::new();
        let mut i = 0usize;
        for (name, ids) in secs {
            if titled {
                let h = name.unwrap_or_else(|| "Not in a folder".into());
                list.push(div().flex().items_center().gap(px(6.)).px(px(theme::S3)).pt(px(8.)).pb(px(2.)).text_size(px(11.)).text_color(color(theme::INK_3)).child(icon("folder-plain", 12.).text_color(color(theme::INK_3))).child(h).into_any_element());
            }
            for o in ids {
                let pick = pick.clone();
                let o2 = o.clone();
                list.push(
                    div()
                        .id(SharedString::from(format!("{key}-o-{i}")))
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .px(px(theme::S3))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(theme::RAISED_2)))
                        .child(mono(o).text_size(px(12.)))
                        .on_click(cx.listener(move |this, _, w, cx| pick(this, o2.clone(), w, cx)))
                        .into_any_element(),
                );
                i += 1;
            }
        }
        let menu = crate::panels::modules::menu()
            .id(SharedString::from(format!("{key}-menu")))
            .w(px(240.))
            .max_h(px(280.))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .when(empty, |d| d.child(div().px(px(theme::S3)).py(px(6.)).child(label("No other regions"))))
            .children(list)
            .when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
        Some(motion::dropdown(menu, format!("{key}-{}", self.seq), open, 30.))
    }

    /// What a new rule controls: picked from a menu, each a different `<apply>` attribute.
    fn rule_menu(&self, region: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = "add-rule";
        let open = self.module_popup.as_deref() == Some(key);
        let exiting = !open && self.popup_exit.as_deref() == Some(key);
        if !(open || exiting) {
            return None;
        }
        const KINDS: &[(&str, &str, &str)] = &[
            ("enter", "lock", "Who may enter"),
            ("leave", "lock", "Who may leave"),
            ("block", "block", "Who may build and break"),
            ("block-place", "block", "Who may place blocks"),
            ("block-break", "block", "Who may break blocks"),
            ("use", "select", "Who may use chests, doors and buttons"),
            ("kit", "gift", "Give a kit on entering"),
            ("lend-kit", "gift", "Lend a kit while inside"),
            ("velocity", "wind", "Push players who enter"),
        ];
        let menu = crate::panels::modules::menu().id("add-rule-menu").w(px(260.)).children(KINDS.iter().enumerate().map(|(i, &(attr, ic, text))| {
            let r = region.to_string();
            div()
                .id(("rule-kind", i))
                .flex()
                .items_center()
                .gap(px(theme::S2))
                .h(px(30.))
                .px(px(theme::S3))
                .cursor_pointer()
                .hover(|s| s.bg(color(theme::RAISED_2)))
                .child(icon(ic, 14.).text_color(color(theme::INK_2)))
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let r = r.clone();
                    // Filters start blank to be picked; a push starts upwards.
                    let value = if attr == "velocity" { "0,1,0" } else { "" };
                    this.edit_doc(cx, |doc| regions::insert_region(doc, &format!("<apply region=\"{r}\" {attr}=\"{value}\"/>")).into_iter().collect());
                    this.close_popup(cx);
                    this.confirm("add-rule".into(), cx);
                }))
        }));
        let menu = menu.when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
        Some(motion::dropdown(menu, format!("{key}-{}", self.seq), open, 32.))
    }

    /// Below the inspector: a composite's members, the rules (`<apply>`) that
    /// use the region, and ways to combine it with others.
    fn render_region_extras(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(editor) = self.editor() else { return vec![] };
        struct Member {
            label: String,
            path: String,
            target: Option<NodeId>,
        }
        let (el, id, members, rules, regions_ids, ids) = {
            let ed = editor.read(cx);
            let doc = ed.doc();
            let Some(el) = self.resolve_selection(doc) else { return vec![] };
            let kind = doc.name(el).unwrap_or("");
            let id = doc.attr_value(el, "id").map(|v| v.into_owned());
            let index = FeatureIndex::build(doc);
            // Members, rules and combining are for regions only: not kits, filters, teams or objectives.
            let is_region = COMPOSITES.contains(&kind) || index.definitions.iter().any(|d| d.element == el && d.ns == Namespace::Region);
            if !is_region {
                return vec![];
            }
            let def = |rid: &str| index.definitions.iter().find(|d| d.ns == Namespace::Region && d.id == rid).map(|d| d.element);
            let members: Vec<Member> = if COMPOSITES.contains(&kind) {
                doc.child_elements(el)
                    .map(|c| {
                        let cid = doc.attr_value(c, "id").map(|v| v.into_owned());
                        let n = doc.name(c).unwrap_or("").to_string();
                        let is_ref = n == "region";
                        Member {
                            label: match (&cid, is_ref) {
                                (Some(i), true) => i.clone(),
                                (Some(i), false) => format!("{i} · {n}"),
                                (None, _) => n,
                            },
                            path: crate::panels::modules::path_of(doc, c),
                            target: if is_ref { cid.as_deref().and_then(def) } else { Some(c) },
                        }
                    })
                    .collect()
            } else {
                vec![]
            };
            let rules: Vec<crate::panels::modules::Row> = id
                .as_deref()
                .map(|rid| doc.elements().filter(|&e| doc.name(e) == Some("apply") && doc.attr_value(e, "region").as_deref() == Some(rid)).map(|e| crate::panels::modules::build_row(doc, e, ed.line_index())).collect())
                .unwrap_or_default();
            let regions_ids: Vec<String> = index.definitions.iter().filter(|d| d.ns == Namespace::Region && Some(&d.id) != id.as_ref()).map(|d| d.id.clone()).collect();
            let mut ids: std::collections::HashMap<Namespace, Vec<String>> = std::collections::HashMap::new();
            for d in &index.definitions {
                let list = ids.entry(d.ns).or_default();
                if !list.contains(&d.id) {
                    list.push(d.id.clone());
                }
            }
            (el, id, members, rules, regions_ids, ids)
        };
        let mut out: Vec<AnyElement> = Vec::new();
        let section = |title: &'static str, count: Option<usize>| div().flex().items_baseline().gap(px(theme::S2)).child(theme::h2(title)).when_some(count, |d, n| d.child(label(n.to_string())));

        // Members of a union, complement or intersection.
        let joiner = match self.selection.as_ref().map(|s| s.kind.as_str()) {
            Some("complement") => "−",
            Some("intersect") => "∩",
            _ => "+",
        };
        if !members.is_empty() || matches!(self.selection.as_ref().map(|s| s.kind.as_str()), Some("union" | "intersect" | "complement" | "negative")) {
            let have: Vec<String> = members.iter().map(|m| m.label.clone()).collect();
            let mut list = div().flex().flex_col().mx(px(-8.));
            for (i, m) in members.into_iter().enumerate() {
                let g = SharedString::from(format!("member-{i}"));
                let (target, path) = (m.target, m.path.clone());
                list = list.child(motion::stagger(
                    div()
                        .id(("member", i))
                        .group(g.clone())
                        .flex()
                        .items_center()
                        .gap(px(theme::S2))
                        .h(px(28.))
                        .px(px(theme::S2))
                        .rounded(px(theme::R))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(theme::RAISED)))
                        .child(div().w(px(14.)).text_color(color(theme::INK_3)).child(if i == 0 { "" } else { joiner }))
                        .child(mono(m.label).flex_1().min_w(px(0.)).text_size(px(12.)))
                        .child(div().opacity(0.).group_hover(g, |s| s.opacity(1.)).child(theme::danger_icon_button(("rm-member", i), "close").tooltip(|_, cx| cx.new(|_| Tooltip("Remove from this region".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_module_element(&path, cx);
                        }))))
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Select".into())).into())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(t) = target {
                                this.jump_to(t, w, cx);
                            }
                        })),
                    ("member-row", i),
                    i,
                ));
            }
            let options: Vec<String> = regions_ids.iter().filter(|r| !have.contains(r)).cloned().collect();
            let add = std::rc::Rc::new(move |this: &mut Workspace, rid: String, _: &mut Window, cx: &mut Context<Workspace>| {
                this.edit_doc(cx, |doc| pgm_xml::edit::append_child(doc, el, &format!("<region id=\"{rid}\"/>")).into_iter().collect());
                this.close_popup(cx);
            });
            let menu = self.region_menu("add-member", options, add, cx);
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::S1))
                    .child(section("Members", None))
                    .child(list)
                    .child(div().relative().flex().child(theme::quiet_button("add-member", "plus", "Region").on_click(cx.listener(|this, _, _, cx| this.toggle_popup("add-member", cx)))).children(menu))
                    .into_any_element(),
            );
        }

        let Some(id) = id else { return out };

        // Rules that apply filters in this region, as a ledger: one row each, "+ Rule" last.
        let n = rules.len();
        let mut rule_list = theme::ledger();
        for (i, row) in rules.iter().enumerate() {
            let path = row.path.clone();
            let g = SharedString::from(format!("rule-{i}"));
            // The region is this one; only the filters matter here.
            let mut row = row.clone();
            row.attrs.retain(|(n, _)| n != "region");
            row.unset.retain(|f| f.name != "region");
            let open = (n == 1) != self.module_toggled.contains(&path);
            let (what, value) = row.attrs.iter().find(|(a, _)| a != "message").map(|(a, v)| (theme::sentence(a), v.trim().to_string())).unwrap_or_else(|| ("Rule".into(), String::new()));
            let toggle = path.clone();
            let header = div()
                .id(("rule-row", i))
                .group(g.clone())
                .flex()
                .items_center()
                .gap(px(theme::S2))
                .h(px(40.))
                .pl(px(theme::LEDGER_PAD))
                .pr(px(theme::S1))
                .cursor_pointer()
                .when(open, |d| d.bg(color(theme::SURFACE)))
                .when(!open, |d| d.hover(|s| s.bg(color(theme::SURFACE))))
                .child(div().flex_none().font_weight(gpui::FontWeight::MEDIUM).child(what))
                .child(mono(if value.is_empty() { "—".to_string() } else { value }).flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(color(theme::INK_2)))
                .child(self.row_menu(&path, row.offset, g, cx))
                .child(div().w(px(24.)).flex_none().flex().justify_center().child(motion::chevron(SharedString::from(format!("chev-rule-{path}-{open}")), open, color(theme::INK_3))))
                .on_mouse_down(gpui::MouseButton::Right, {
                    let k = format!("rowmenu-{path}");
                    cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.module_popup = Some(k.clone());
                        this.popup_exit = None;
                        cx.notify();
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_row(&toggle, open, cx)));
            let mut item = div().flex().flex_col().when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE))).child(header);
            if open {
                let saved = (self.field_label_w, self.field_indent);
                (self.field_label_w, self.field_indent) = (theme::PANEL_LABEL_W, 0.);
                let fields = self.render_fields(&row, &ids, window, cx);
                (self.field_label_w, self.field_indent) = saved;
                let closing = false;
                item = item.child(self.fold(&path, div().bg(color(theme::SURFACE)).px(px(theme::LEDGER_PAD)).pb(px(theme::S3)).child(fields), closing));
            } else if self.rows_closing.contains(&path) {
                let saved = (self.field_label_w, self.field_indent);
                (self.field_label_w, self.field_indent) = (theme::PANEL_LABEL_W, 0.);
                let fields = self.render_fields(&row, &ids, window, cx);
                (self.field_label_w, self.field_indent) = saved;
                item = item.child(self.fold(&path, div().bg(color(theme::SURFACE)).px(px(theme::LEDGER_PAD)).pb(px(theme::S3)).child(fields), true));
            }
            rule_list = rule_list.child(item);
        }
        let rid = id.clone();
        rule_list = rule_list.child(
            div()
                .relative()
                .flex()
                .items_center()
                .min_h(px(40.))
                .px(px(theme::S2))
                .bg(color(theme::BG))
                .when(n > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE)))
                .child(theme::add_button("add-rule", "Rule").flex_1().on_click(cx.listener(|this, _, _, cx| this.toggle_popup("add-rule", cx))))
                .children(self.rule_menu(&rid, cx)),
        );
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(px(theme::S2))
                .child(
                    div()
                        .id("rules-head")
                        .flex()
                        .items_center()
                        .gap(px(theme::S2))
                        .child(section("Rules", Some(n)))
                        .child(div().child(icon("info", 14.).text_color(color(theme::INK_3))))
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Filters applied in this region: who may enter or leave, build or break, and kits or messages on entry.".into())).into()),
                )
                .child(rule_list)
                .into_any_element(),
        );

        // Combine with another region into a new one.
        // Three equal cells across the panel, each action centred in its own.
        let mut combine = div().flex().gap(px(theme::S1));
        for (kind, ic, text, tip) in [("union", "union", "Union", "Both regions together"), ("complement", "subtract", "Subtract", "This region minus another"), ("intersect", "intersect", "Overlap", "Only where both overlap")] {
            let key = format!("combine-{kind}");
            let base = id.clone();
            let pick = std::rc::Rc::new(move |this: &mut Workspace, other: String, w: &mut Window, cx: &mut Context<Workspace>| this.create_composite(kind, vec![base.clone(), other], w, cx));
            let menu = self.region_menu(&key, regions_ids.clone(), pick, cx);
            let k = key.clone();
            combine = combine.child(
                div()
                    .relative()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(theme::quiet_button(SharedString::from(key.clone()), ic, text).ml(px(0.)).justify_center().tooltip(move |_, cx| cx.new(|_| Tooltip(tip.into())).into()).on_click(cx.listener(move |this, _, _, cx| this.toggle_popup(&k, cx))))
                    .children(menu),
            );
        }
        out.push(div().flex().flex_col().gap(px(theme::S2)).child(section("Combine", None)).child(combine).into_any_element());
        out
    }
}

fn colors_get(colors: &std::collections::HashMap<String, [u8; 3]>, team: &str) -> [u8; 3] {
    colors.get(team).copied().unwrap_or([138, 145, 156])
}
