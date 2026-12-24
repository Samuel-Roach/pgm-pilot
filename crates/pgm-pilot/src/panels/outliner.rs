//! The Regions part of the outliner: folders, each region with its eye and
//! right-click menu, composite regions opened to show their members, and
//! drag and drop to file regions or combine them.

use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px};
use pgm_xml::pgm::{FeatureIndex, Namespace};
use pgm_xml::regions::{COMPOSITES, Turn};
use pgm_xml::{Document, NodeId};

use crate::icons::icon;
use crate::motion;
use crate::theme::{self, color, mono, rgb3};
use crate::viewport::Tooltip;
use crate::workspace::Workspace;

/// A region being dragged in the outliner.
#[derive(Clone)]
pub struct RegionDrag {
    /// The row grabbed.
    pub id: String,
    /// Every region being moved: the grabbed one, or the whole selection when it's part of one.
    pub ids: Vec<String>,
    color: [u8; 3],
}

struct DragChip(String, [u8; 3]);

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(28.))
            .px(px(theme::S2))
            .rounded(px(theme::R))
            .bg(color(theme::RAISED_2))
            .border_1()
            .border_color(color(theme::HAIRLINE_STRONG))
            .shadow_lg()
            .text_color(color(theme::INK))
            .child(theme::swatch(rgb3(self.1, 1.)))
            .child(self.0.clone())
    }
}

/// Where a region dropped on a row goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropZone {
    Before,
    Combine,
    After,
}

/// One region as the outliner lists it.
pub struct RegionItem {
    pub element: NodeId,
    pub id: String,
    pub kind: String,
    pub color: [u8; 3],
    /// For unions, subtractions and overlaps: each member's name and where it's defined.
    pub members: Vec<(String, Option<NodeId>)>,
}

pub fn region_items(doc: &Document, rows: Vec<crate::panels::regions::Row>) -> Vec<RegionItem> {
    let index = FeatureIndex::build(doc);
    let def = |rid: &str| index.definitions.iter().find(|d| d.ns == Namespace::Region && d.id == rid).map(|d| d.element);
    rows.into_iter()
        .map(|r| {
            let kind = doc.name(r.element).unwrap_or("").to_string();
            let members = if COMPOSITES.contains(&kind.as_str()) {
                doc.child_elements(r.element)
                    .map(|c| {
                        let cid = doc.attr_value(c, "id").map(|v| v.into_owned());
                        let n = doc.name(c).unwrap_or("");
                        match (n, cid) {
                            ("region", Some(i)) => (i.clone(), def(&i)),
                            (n, Some(i)) => (format!("{i} · {n}"), Some(c)),
                            (n, None) => (n.to_string(), Some(c)),
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            RegionItem { element: r.element, id: r.label.clone(), kind, color: r.color, members }
        })
        .collect()
}

impl Workspace {
    /// Region ids in the order the outliner shows them, under their folder names
    /// (`None` for regions in no folder), for pickers to follow.
    pub fn region_sections(&self, ids: Vec<String>) -> Vec<(Option<String>, Vec<String>)> {
        if self.prefs.folders.is_empty() {
            return vec![(None, ids)];
        }
        let mut out: Vec<(Option<String>, Vec<String>)> = Vec::new();
        for f in &self.prefs.folders {
            let list: Vec<String> = f.regions.iter().filter(|r| ids.contains(r)).cloned().collect();
            if !list.is_empty() {
                out.push((Some(f.name.clone()), list));
            }
        }
        let rest: Vec<String> = ids.into_iter().filter(|r| self.prefs.folder_of(r).is_none()).collect();
        if !rest.is_empty() {
            out.insert(0, (None, rest));
        }
        out
    }

    /// The rows of the Regions group: folders first, then regions in none.
    pub fn region_tree(&self, items: Vec<RegionItem>, dim: bool, filtering: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let mut n = 0usize;
        // The rows in the order shown, for Shift-click ranges.
        let mut shown: Vec<String> = Vec::new();
        if !filtering {
            for folder in &self.prefs.folders {
                if !self.outline_collapsed.contains(&format!("folder:{}", folder.name)) {
                    shown.extend(folder.regions.iter().filter(|r| items.iter().any(|i| &i.id == *r)).cloned());
                }
            }
        }
        shown.extend(items.iter().filter(|i| filtering || self.prefs.folder_of(&i.id).is_none()).map(|i| i.id.clone()));
        let order = std::rc::Rc::new(shown);
        if !filtering {
            for (fi, folder) in self.prefs.folders.iter().enumerate() {
                let mut once = std::collections::HashSet::new();
                let inside: Vec<&RegionItem> = folder.regions.iter().filter(|r| once.insert(r.as_str())).filter_map(|r| items.iter().find(|i| &i.id == r)).collect();
                let key = format!("folder:{}", folder.name);
                let open = !self.outline_collapsed.contains(&key);
                out.push(self.folder_row(fi, &folder.name, inside.len(), open, cx));
                if open {
                    for it in inside {
                        self.region_row(it, 1, dim, &order, &mut n, &mut out, cx);
                    }
                }
            }
        }
        for it in items.iter().filter(|i| filtering || self.prefs.folder_of(&i.id).is_none()) {
            self.region_row(it, 0, dim, &order, &mut n, &mut out, cx);
        }
        out.push(
            div()
                .mx(px(theme::S2))
                .flex()
                .child(
                    div()
                        .id("new-folder")
                        .flex()
                        .items_center()
                        .gap(px(theme::S1))
                        .h(px(24.))
                        .px(px(theme::S2))
                        .rounded(px(theme::R))
                        .text_size(px(12.))
                        .text_color(color(theme::INK_3))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK_2)))
                        .child(icon("folder-plus", 13.).text_color(color(theme::INK_3)))
                        .child("Folder")
                        .tooltip(|_, cx| cx.new(|_| Tooltip("A folder to sort regions into · drag regions onto it".into())).into())
                        .on_click(cx.listener(|this, _, w, cx| this.new_folder(Vec::new(), w, cx))),
                )
                .into_any_element(),
        );
        out
    }

    fn folder_row(&self, fi: usize, name: &str, count: usize, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("folder:{name}");
        let g = SharedString::from(format!("folder-g-{fi}"));
        let renaming = self.folder_rename == Some(fi);
        let k2 = key.clone();
        div()
            .id(("folder", fi))
            .group(g.clone())
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .mx(px(theme::S2))
            .px(px(theme::S1))
            .rounded(px(theme::R))
            .cursor_pointer()
            .text_color(color(theme::INK_2))
            .hover(|s| s.bg(color(theme::RAISED)))
            .drag_over::<RegionDrag>(|s, _, _, _| s.bg(color(theme::ACCENT_FILL)))
            .on_drop(cx.listener(move |this, d: &RegionDrag, _, cx| {
                for r in &d.ids {
                    this.prefs.file_region(r, Some(fi), None);
                }
                this.save_prefs();
                cx.notify();
            }))
            .child(motion::chevron(SharedString::from(format!("fold-chev-{fi}-{open}")), open, color(theme::INK_3)))
            .child(icon("folder-plain", 14.).text_color(color(theme::INK_3)))
            .child(if renaming {
                div().flex_1().child(self.folder_input.clone()).into_any_element()
            } else {
                div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.to_string()).into_any_element()
            })
            // One slot: the count, which the eye takes over on hover (and keeps while the folder is hidden).
            .child({
                let hidden = self.prefs.folders.get(fi).is_some_and(|f| f.hidden);
                eye_slot(
                    &g,
                    hidden,
                    count_mark(count),
                    div()
                        .id(("folder-eye", fi))
                        .child(motion::icon_in(icon(if hidden { "eye-off" } else { "eye" }, 13.).text_color(color(theme::INK_2)), SharedString::from(format!("folder-eye-{fi}-{hidden}"))))
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(if hidden { "Show this folder's regions".into() } else { "Hide this folder's regions from the view".into() })).into())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.toggle_folder_hidden(fi, w, cx);
                        })),
                )
            })
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.region_context = None;
                this.folder_context = Some((fi, e.position));
                this.seq += 1;
                cx.notify();
            }))
            .tooltip(|_, cx| cx.new(|_| Tooltip("Double-click to rename · right-click for more".into())).into())
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, w, cx| {
                if e.click_count() >= 2 {
                    this.start_folder_rename(fi, w, cx);
                    return;
                }
                if !this.outline_collapsed.remove(&k2) {
                    this.outline_collapsed.insert(k2.clone());
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn region_row(&self, it: &RegionItem, depth: usize, dim: bool, order: &std::rc::Rc<Vec<String>>, n: &mut usize, out: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let selected = self.selection.as_ref().and_then(|s| s.id.as_deref()) == Some(it.id.as_str()) || self.region_multi.contains(&it.id);
        let hidden = self.prefs.hidden.contains(&it.id);
        let folder_hidden = !hidden && self.prefs.is_hidden(&it.id);
        let composite = !it.members.is_empty() || COMPOSITES.contains(&it.kind.as_str());
        let open_key = it.id.clone();
        let open = composite && self.outline_open.contains(&open_key);
        let el = it.element;
        let id = it.id.clone();
        let i = *n;
        *n += 1;
        let g = SharedString::from(format!("rrow-g-{i}"));
        let drag = RegionDrag { id: id.clone(), ids: self.selected_regions(&id), color: it.color };
        let asking = self.combine_drop.as_ref().filter(|(_, t)| t == &id).map(|(d, _)| d.clone());
        // Where a dragged region would land on this row: above it, combined with it, or below it.
        let zone = if cx.has_active_drag() { self.region_drop_hint.as_ref().filter(|(t, _)| t == &id).map(|(_, z)| *z) } else { None };
        let row = div()
            .id(("rrow", i))
            .group(g.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(28.))
            .mx(px(theme::S2))
            .pl(px(theme::S2 + depth as f32 * 16.))
            .pr(px(theme::S1))
            .rounded(px(theme::R))
            .cursor_pointer()
            .when(selected, |d| d.bg(color(theme::RAISED_2)).text_color(color(theme::INK)))
            .when(!selected, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK))))
            .when(dim || hidden || folder_hidden, |d| d.opacity(0.5))
            .when(zone == Some(DropZone::Combine), |d| d.bg(color(theme::ACCENT_FILL)))
            .on_drag(drag, |d, _, _, cx| {
                let t = if d.ids.len() > 1 { format!("{} regions", d.ids.len()) } else { d.id.clone() };
                let c = d.color;
                cx.new(|_| DragChip(t, c))
            })
            .on_drag_move(cx.listener({
                let id = id.clone();
                move |this, e: &gpui::DragMoveEvent<RegionDrag>, _, cx| {
                    let b = e.bounds;
                    if !b.contains(&e.event.position) {
                        return;
                    }
                    let dragged = e.drag(cx).ids.clone();
                    // The top and bottom thirds reorder; the middle combines.
                    let f = f32::from(e.event.position.y - b.origin.y) / f32::from(b.size.height).max(1.);
                    let z = if dragged.contains(&id) { None } else if f < 0.3 { Some(DropZone::Before) } else if f > 0.7 { Some(DropZone::After) } else { Some(DropZone::Combine) };
                    let hint = z.map(|z| (id.clone(), z));
                    if this.region_drop_hint != hint {
                        this.region_drop_hint = hint;
                        cx.notify();
                    }
                }
            }))
            .on_drop(cx.listener({
                let id = id.clone();
                move |this, d: &RegionDrag, w, cx| {
                    let zone = this.region_drop_hint.take().filter(|(t, _)| t == &id).map(|(_, z)| z);
                    if d.ids.contains(&id) {
                        return;
                    }
                    match zone {
                        Some(DropZone::Before) => this.reorder_regions(&d.ids, &id, false, w, cx),
                        Some(DropZone::After) => this.reorder_regions(&d.ids, &id, true, w, cx),
                        _ => {
                            this.combine_drop = Some((d.ids.clone(), id.clone()));
                            cx.notify();
                        }
                    }
                }
            }))
            // A line where the region would go.
            .when(matches!(zone, Some(DropZone::Before | DropZone::After)), |d| {
                let line = div().absolute().left(px(4.)).right(px(4.)).h(px(2.)).rounded(px(1.)).bg(color(theme::ACCENT));
                d.child(if zone == Some(DropZone::Before) { line.top(px(-1.)) } else { line.bottom(px(-1.)) })
            })
            .child(if composite {
                let k = open_key.clone();
                div()
                    .id(("rrow-open", i))
                    .w(px(14.))
                    .child(motion::chevron(SharedString::from(format!("rrow-chev-{i}-{open}")), open, color(theme::INK_3)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if !this.outline_open.remove(&k) {
                            this.outline_open.insert(k.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                div().w(px(14.)).flex_none().flex().justify_center().child(theme::swatch(rgb3(it.color, 1.))).into_any_element()
            })
            .child(div().flex_shrink(1.).min_w(px(40.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(it.id.clone()))
            .child(div().flex_1())
            // One slot: the region's kind as an icon, which the eye takes over on hover.
            .child({
                let id = id.clone();
                let kind_tip = SharedString::from(it.kind.clone());
                eye_slot(
                    &g,
                    hidden,
                    kind_mark(&it.kind),
                    div()
                        .id(("rrow-eye", i))
                        .child(motion::icon_in(icon(if hidden { "eye-off" } else { "eye" }, 13.).text_color(color(theme::INK_2)), SharedString::from(format!("rrow-eye-{i}-{hidden}"))))
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(if hidden { "Show in the view".into() } else { format!("{kind_tip} · hide from the view").into() })).into())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.toggle_region_hidden(&id, w, cx);
                        })),
                )
            })
            .on_mouse_down(MouseButton::Right, cx.listener({
                let id = id.clone();
                move |this, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    // macOS turns Ctrl-click into a right-click; with Ctrl still held, it's a selection click.
                    if w.modifiers().control {
                        this.toggle_region_in_selection(&id, w, cx);
                        return;
                    }
                    this.folder_context = None;
                    this.region_context = Some((id.clone(), e.position));
                    this.seq += 1;
                    cx.notify();
                }
            }))
            .on_click(cx.listener({
                let (id, order) = (id.clone(), order.clone());
                move |this, e: &gpui::ClickEvent, w, cx| {
                    let m = e.modifiers();
                    if m.shift {
                        this.select_region_range(&id, &order, w, cx);
                    } else if m.platform || m.control {
                        this.toggle_region_in_selection(&id, w, cx);
                    } else {
                        this.region_multi.clear();
                        this.region_anchor = Some(id.clone());
                        this.jump_to(el, w, cx);
                    }
                }
            }))
            .children(asking.map(|dropped| self.combine_menu(&dropped, &id, cx)));
        out.push(motion::stagger(row, SharedString::from(format!("rrow-in-{}", it.id)), i.min(12)).into_any_element());
        if open {
            for (mi, (label, target)) in it.members.iter().enumerate() {
                let target = *target;
                let missing = target.is_none();
                out.push(
                    div()
                        .id(SharedString::from(format!("rmem-{i}-{mi}")))
                        .flex()
                        .items_center()
                        .gap(px(theme::S2))
                        .h(px(26.))
                        .mx(px(theme::S2))
                        .pl(px(theme::S2 + (depth + 1) as f32 * 16.))
                        .rounded(px(theme::R))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(color(if missing { theme::INK_3 } else { theme::INK_2 }))
                        .hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK)))
                        .child(icon("link", 12.).text_color(color(theme::INK_3)))
                        .child(mono(label.clone()).text_size(px(12.)))
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(if missing { "Not defined in this map".into() } else { "Go to this region".into() })).into())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Some(t) = target {
                                this.jump_to(t, w, cx);
                            }
                        }))
                        .into_any_element(),
                );
            }
        }
    }

    /// Asked when regions are dropped on another: combine them, or file them beside it.
    fn combine_menu(&self, dropped: &[String], target: &str, cx: &mut Context<Self>) -> AnyElement {
        let what = if dropped.len() == 1 { dropped[0].clone() } else { format!("{} regions", dropped.len()) };
        let options: [(&'static str, &'static str, String); 3] = [
            ("union", "union", format!("{target} + {what}")),
            ("complement", "subtract", format!("{target} − {what}")),
            ("intersect", "intersect", format!("Overlap of {target} and {what}")),
        ];
        let mut menu = crate::panels::modules::menu().w(px(260.));
        for (i, (kind, ic, text)) in options.into_iter().enumerate() {
            let members: Vec<String> = std::iter::once(target.to_string()).chain(dropped.iter().cloned()).collect();
            menu = menu.child(menu_item(("combine-pick", i), ic, text, false, cx.listener(move |this, _, w, cx| {
                this.combine_drop = None;
                this.create_composite(kind, members.clone(), w, cx);
            })));
        }
        let (d, t) = (dropped.to_vec(), target.to_string());
        menu = menu.child(menu_divider()).child(menu_item("combine-file", "folder-plain", format!("Move {what} above {target}"), false, cx.listener(move |this, _, w, cx| {
            this.combine_drop = None;
            this.reorder_regions(&d, &t, false, w, cx);
        })));
        let menu = menu.on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.combine_drop = None;
            cx.notify();
        }));
        motion::dropdown(menu, format!("combine-{}", self.seq), true, 30.)
    }

    /// The regions an action on `clicked` covers: the whole selection when it's part of one.
    pub fn selected_regions(&self, clicked: &str) -> Vec<String> {
        if self.region_multi.len() > 1 && self.region_multi.iter().any(|r| r == clicked) {
            self.region_multi.clone()
        } else {
            vec![clicked.to_string()]
        }
    }

    fn select_region_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let doc = editor.read(cx).doc().clone();
        let el = FeatureIndex::build(&doc).definitions.iter().find(|d| d.ns == Namespace::Region && d.id == id).map(|d| d.element);
        self.set_selection(el, &doc);
        self.doc_changed(window, cx);
    }

    /// Ctrl- or Cmd-click: adds a region to the selection, or takes it out.
    pub fn toggle_region_in_selection(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.region_multi.is_empty() {
            if let Some(cur) = self.selection.as_ref().and_then(|s| s.id.clone()) {
                self.region_multi.push(cur);
            }
        }
        if let Some(i) = self.region_multi.iter().position(|r| r == id) {
            self.region_multi.remove(i);
            // The inspector shows the last one still selected.
            match self.region_multi.last().cloned() {
                Some(last) => self.select_region_id(&last, window, cx),
                None => {
                    self.selection = None;
                    self.doc_changed(window, cx);
                }
            }
        } else {
            self.region_multi.push(id.to_string());
            self.select_region_id(id, window, cx);
        }
        self.region_anchor = Some(id.to_string());
    }

    /// Shift-click: selects every region shown from the last one clicked to this one.
    pub fn select_region_range(&mut self, id: &str, order: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let anchor = self.region_anchor.clone().or_else(|| self.selection.as_ref().and_then(|s| s.id.clone()));
        let (Some(a), Some(b)) = (anchor.and_then(|a| order.iter().position(|r| *r == a)), order.iter().position(|r| r == id)) else {
            self.region_multi = vec![id.to_string()];
            self.region_anchor = Some(id.to_string());
            self.select_region_id(id, window, cx);
            return;
        };
        let (lo, hi) = (a.min(b), a.max(b));
        self.region_multi = order[lo..=hi].to_vec();
        self.select_region_id(id, window, cx);
    }

    /// Moves regions, in order, to just before (or after) `target`.
    pub fn reorder_regions(&mut self, ids: &[String], target: &str, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<&String> = ids.iter().filter(|r| r.as_str() != target).collect();
        if after {
            // Each lands straight after the target, so go backwards to keep their order.
            for r in ids.iter().rev() {
                self.reorder_region(r, target, true, window, cx);
            }
        } else {
            for r in ids {
                self.reorder_region(r, target, false, window, cx);
            }
        }
    }

    /// Moves region `id` to just before (or after) `target`: into the target's
    /// folder at that place, and beside it in map.xml when both sit in the same element.
    pub fn reorder_region(&mut self, id: &str, target: &str, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.prefs.folder_of(target);
        let before = match (folder, after) {
            (Some(f), true) => self.prefs.folders[f].regions.iter().filter(|r| r.as_str() != id).skip_while(|r| r.as_str() != target).nth(1).cloned(),
            (Some(_), false) => Some(target.to_string()),
            (None, _) => None,
        };
        self.prefs.file_region(id, folder, before.as_deref());
        self.save_prefs();
        let (a, b) = (id.to_string(), target.to_string());
        self.edit_doc(cx, |doc| {
            let index = FeatureIndex::build(doc);
            let def = |rid: &str| index.definitions.iter().find(|d| d.ns == Namespace::Region && d.id == rid).map(|d| d.element);
            match (def(&a), def(&b)) {
                (Some(x), Some(y)) if doc.node(x).parent == doc.node(y).parent => pgm_xml::regions::move_element(doc, x, y, after),
                _ => Vec::new(),
            }
        });
        self.doc_changed(window, cx);
    }

    /// Deletes regions by id, one at a time so each finds its element afresh.
    pub fn delete_regions(&mut self, ids: &[String], cx: &mut Context<Self>) {
        if ids.len() == 1 {
            let el = self.editor().and_then(|e| FeatureIndex::build(e.read(cx).doc()).definitions.iter().find(|d| d.ns == Namespace::Region && d.id == ids[0]).map(|d| d.element));
            if let Some(el) = el {
                self.delete_element(el, cx);
            }
            return;
        }
        for (i, id) in ids.iter().enumerate() {
            let id = id.clone();
            let Some(editor) = self.editor() else { return };
            editor.update(cx, |ed, cx| {
                let doc = ed.doc();
                let el = FeatureIndex::build(doc).definitions.iter().find(|d| d.ns == Namespace::Region && d.id == id).map(|d| d.element);
                if let Some(el) = el {
                    let edits = vec![pgm_xml::regions::remove_element(doc, el)];
                    ed.apply_edits_grouped(&edits, i == 0, cx);
                }
            });
        }
        self.selection = None;
        self.region_multi.clear();
        self.message = Some((format!("Deleted {} regions. ⌘Z brings them back.", ids.len()), false));
        cx.notify();
    }

    pub fn toggle_folder_hidden(&mut self, fi: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.prefs.folders.get_mut(fi) {
            f.hidden = !f.hidden;
        }
        self.save_prefs();
        self.doc_changed(window, cx);
    }

    /// The right-click menu of a folder in the outliner.
    pub fn render_folder_context(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (fi, at) = self.folder_context?;
        let folder = self.prefs.folders.get(fi)?;
        let hidden = folder.hidden;
        let close = |this: &mut Workspace| this.folder_context = None;
        let menu = crate::panels::modules::menu()
            .id("folder-context")
            .w(px(240.))
            .child(menu_item("fc-rename", "settings", "Rename", false, cx.listener(move |this, _, w, cx| {
                close(this);
                this.start_folder_rename(fi, w, cx);
            })))
            .child(menu_item("fc-hide", if hidden { "eye" } else { "eye-off" }, if hidden { "Show in view" } else { "Hide in view" }, false, cx.listener(move |this, _, w, cx| {
                close(this);
                this.toggle_folder_hidden(fi, w, cx);
            })))
            .child(menu_divider())
            .child(menu_item("fc-delete", "trash", "Delete folder", true, cx.listener(move |this, _, _, cx| {
                close(this);
                this.remove_folder(fi, cx);
            })))
            .child(div().px(px(theme::S3)).pb(px(6.)).text_size(px(11.)).text_color(color(theme::INK_3)).child("Its regions stay, out of any folder"))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.folder_context = None;
                cx.notify();
            }));
        Some(
            gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(px(8.)).child(gpui::InteractiveElement::occlude(div()).child(motion::popover(menu, SharedString::from(format!("fc-in-{}", self.seq))))))
                .with_priority(2)
                .into_any_element(),
        )
    }

    /// The right-click menu of a region in the outliner. With several regions
    /// selected, it acts on all of them.
    pub fn render_region_context(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, at) = self.region_context.clone()?;
        let editor = self.editor()?;
        let el = {
            let doc = editor.read(cx).doc();
            FeatureIndex::build(doc).definitions.iter().find(|d| d.ns == Namespace::Region && d.id == id).map(|d| d.element)?
        };
        let targets = std::rc::Rc::new(self.selected_regions(&id));
        let many = targets.len() > 1;
        let hidden = targets.iter().all(|t| self.prefs.hidden.contains(t));
        let (center, set) = self.map_center(cx);
        let close = |this: &mut Workspace| this.region_context = None;
        let mut menu = crate::panels::modules::menu().id("region-context").w(px(268.));
        if many {
            menu = menu.child(div().px(px(theme::S3)).pt(px(4.)).pb(px(2.)).text_size(px(11.)).text_color(color(theme::INK_3)).child(format!("{} regions selected", targets.len())));
        } else {
            menu = menu
                .child(menu_item("rc-frame", "frame", "Frame in view", false, cx.listener(move |this, _, w, cx| {
                    close(this);
                    this.jump_to(el, w, cx);
                })))
                .child(menu_item("rc-xml", "code", "Show in XML", false, cx.listener(move |this, _, w, cx| {
                    close(this);
                    let doc = this.editor().map(|e| e.read(cx).doc().clone());
                    if let Some(doc) = doc {
                        let start = doc.node(el).range.start;
                        this.set_selection(Some(el), &doc);
                        this.dock_collapsed = false;
                        this.reveal(start, w, cx);
                    }
                })));
        }
        menu = menu.child({
            let t = targets.clone();
            menu_item("rc-hide", if hidden { "eye" } else { "eye-off" }, if hidden { "Show in view" } else { "Hide in view" }, false, cx.listener(move |this, _, w, cx| {
                close(this);
                for r in t.iter() {
                    if hidden {
                        this.prefs.hidden.remove(r);
                    } else {
                        this.prefs.hidden.insert(r.clone());
                    }
                }
                this.save_prefs();
                this.doc_changed(w, cx);
            }))
        });
        if many {
            let t = targets.clone();
            menu = menu.child(menu_item("rc-union", "union", "Union of these", false, cx.listener(move |this, _, w, cx| {
                close(this);
                this.region_multi.clear();
                this.create_composite("union", t.to_vec(), w, cx);
            })));
        }
        menu = menu.child(menu_divider());
        let turns: [(&'static str, &'static str, &'static str, Turn); 6] = [
            ("rc-dup", "copy", "Duplicate", Turn::InPlace),
            ("rc-cw", "rotate", "Duplicate turned 90°", Turn::Cw90),
            ("rc-half", "rotate", "Duplicate turned 180°", Turn::Half),
            ("rc-ccw", "rotate", "Duplicate turned 270°", Turn::Ccw90),
            ("rc-mx", "flip-x", "Duplicate mirrored east–west", Turn::MirrorX),
            ("rc-mz", "flip-z", "Duplicate mirrored north–south", Turn::MirrorZ),
        ];
        for (key, ic, text, turn) in turns {
            let t = targets.clone();
            menu = menu.child(menu_item(key, ic, text, false, cx.listener(move |this, _, w, cx| {
                close(this);
                this.region_multi.clear();
                for r in t.iter() {
                    this.duplicate_region(r, turn, w, cx);
                }
            })));
        }
        let caption = format!("Turns about {}, {}{}", pgm_xml::regions::format_num(center[0]), pgm_xml::regions::format_num(center[1]), if set { "" } else { " (world middle)" });
        menu = menu.child(div().px(px(theme::S3)).pb(px(4.)).text_size(px(11.)).text_color(color(theme::INK_3)).child(caption));
        if !many {
            let id = id.clone();
            menu = menu.child(menu_item("rc-center", "target", "Use as map centre", false, cx.listener(move |this, _, _, cx| {
                close(this);
                this.center_on_region(&id, cx);
            })));
        }
        menu = menu.child(menu_divider());
        let current = self.prefs.folder_of(&id).filter(|_| targets.iter().all(|t| self.prefs.folder_of(t) == self.prefs.folder_of(&id)));
        for (fi, f) in self.prefs.folders.iter().enumerate() {
            if current == Some(fi) {
                continue;
            }
            let t = targets.clone();
            menu = menu.child(menu_item(("rc-folder", fi), "folder-plain", format!("Move to {}", f.name), false, cx.listener(move |this, _, _, cx| {
                close(this);
                for r in t.iter() {
                    this.prefs.file_region(r, Some(fi), None);
                }
                this.save_prefs();
                cx.notify();
            })));
        }
        if targets.iter().any(|t| self.prefs.folder_of(t).is_some()) {
            let t = targets.clone();
            menu = menu.child(menu_item("rc-unfile", "folder-plain", "Take out of folder", false, cx.listener(move |this, _, _, cx| {
                close(this);
                for r in t.iter() {
                    this.prefs.file_region(r, None, None);
                }
                this.save_prefs();
                cx.notify();
            })));
        }
        {
            let t = targets.clone();
            menu = menu.child(menu_item("rc-newfolder", "folder-plus", if many { "New folder with these" } else { "New folder with this region" }, false, cx.listener(move |this, _, w, cx| {
                close(this);
                this.new_folder(t.to_vec(), w, cx);
            })));
        }
        {
            let t = targets.clone();
            menu = menu.child(menu_divider()).child(menu_item("rc-delete", "trash", if many { format!("Delete {} regions", t.len()) } else { "Delete".to_string() }, true, cx.listener(move |this, _, _, cx| {
                close(this);
                this.delete_regions(&t, cx);
            })));
        }
        let menu = menu.on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.region_context = None;
            cx.notify();
        }));
        Some(
            gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(px(8.)).child(gpui::InteractiveElement::occlude(div()).child(motion::popover(menu, SharedString::from(format!("rc-in-{}", self.seq))))))
                .with_priority(2)
                .into_any_element(),
        )
    }
}

pub(crate) fn menu_item(id: impl Into<gpui::ElementId>, ic: &'static str, text: impl Into<SharedString>, danger: bool, on: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> gpui::Stateful<gpui::Div> {
    let ink = if danger { theme::ERR } else { theme::INK };
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(theme::S2))
        .h(px(28.))
        .px(px(theme::S3))
        .cursor_pointer()
        .text_color(color(ink))
        .hover(|s| s.bg(color(theme::RAISED_2)))
        .active(|s| s.opacity(0.8))
        .child(icon(ic, 14.).text_color(color(if danger { theme::ERR } else { theme::INK_2 })))
        .child(text.into())
        .on_click(on)
}

pub(crate) fn menu_divider() -> gpui::Div {
    div().my(px(4.)).h(px(1.)).bg(color(theme::HAIRLINE))
}

/// A slot at the end of an outliner row: `resting` (a count or a kind icon)
/// shows until the row is hovered, when the eye takes its place. While hidden,
/// the eye stays.
pub(crate) fn eye_slot(g: &SharedString, hidden: bool, resting: gpui::Div, eye: gpui::Stateful<gpui::Div>) -> gpui::Div {
    div()
        .relative()
        .w(px(24.))
        .h(px(22.))
        .flex_none()
        .child(resting.absolute().inset_0().flex().items_center().justify_end().when(hidden, |d| d.opacity(0.)).when(!hidden, |d| d.group_hover(g.clone(), |s| s.opacity(0.))))
        .child(
            eye.absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme::R))
                .cursor_pointer()
                .opacity(if hidden { 1. } else { 0. })
                .group_hover(g.clone(), |s| s.opacity(1.))
                .hover(|s| s.bg(color(theme::RAISED_2))),
        )
}

/// A count, set flush right with the slot's edge.
pub(crate) fn count_mark(n: usize) -> gpui::Div {
    div().child(mono(n.to_string()).pr(px(2.)).text_size(px(11.)).text_color(color(theme::INK_3)))
}

/// An outliner row's kind as an icon. The icon's box has a little air on its
/// right, so it sits flush with the slot's edge to line up with the counts.
pub(crate) fn kind_mark(kind: &str) -> gpui::Div {
    div().child(icon(crate::panels::regions::kind_icon(kind), 14.).text_color(color(theme::INK_3)))
}
