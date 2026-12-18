//! Module sections in Metadata & Modules: a form for any PGM module, built
//! from the XML and the field catalogue in `pgm_xml::schema`. Every change is
//! a range edit on map.xml, so the XML, the 3D view and undo stay in step.

use std::collections::HashMap;

use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px};
use pgm_xml::edit::{append_child, remove_attr, set_attr, set_text};
use pgm_xml::model;
use pgm_xml::pgm::{FeatureIndex, Namespace};
use pgm_xml::schema::{self, Field, Kind};
use pgm_xml::{Document, NodeId, regions};

use crate::icons::icon;
use crate::line_input::LineInput;
use crate::motion;
use crate::theme::{self, chip, color, label, plural, rgb3};
use crate::viewport::Tooltip;
use crate::workspace::{Mode, Workspace, input};

/// One element in a module section, copied out of the document so the form
/// can be built while the document isn't borrowed.
#[derive(Clone)]
pub struct Row {
    /// Child-element indices from `<map>`, e.g. `7.2`.
    pub path: String,
    pub name: String,
    pub parent: Option<String>,
    pub label: String,
    pub summary: String,
    pub offset: usize,
    pub swatch: Option<[u8; 3]>,
    pub attrs: Vec<(String, String)>,
    pub unset: Vec<&'static Field>,
    pub text: Option<(String, Kind)>,
    pub children: Vec<Row>,
    pub addable: &'static [&'static str],
}

/// A module as shown in the navigation list: its tag and the elements that hold it.
pub struct ModuleEntry {
    pub tag: String,
    pub label: String,
    pub count: usize,
}

pub fn path_of(doc: &Document, el: NodeId) -> String {
    let mut parts = Vec::new();
    let mut cur = el;
    while let Some(parent) = doc.node(cur).parent {
        if doc.node(parent).element.is_none() {
            break;
        }
        let i = doc.child_elements(parent).position(|c| c == cur).unwrap_or(0);
        parts.push(i.to_string());
        cur = parent;
    }
    parts.reverse();
    parts.join(".")
}

/// The wools of `el`'s colour in the same `<wools>`, each with the team that
/// captures it (its own `team`, or the one set on `<wools>`). A wool that
/// several teams must capture is one `<wool>` per team.
pub fn wool_teams(doc: &Document, el: NodeId) -> Vec<(NodeId, String)> {
    let colour = doc.attr_value(el, "color").map(|c| c.trim().to_string()).unwrap_or_default();
    let Some(parent) = doc.node(el).parent else { return vec![] };
    let inherited = doc.attr_value(parent, "team").map(|t| t.trim().to_string());
    doc.child_elements(parent)
        .filter(|&w| doc.name(w) == Some("wool") && doc.attr_value(w, "color").map(|c| c.trim().to_string()).unwrap_or_default() == colour)
        .filter_map(|w| Some((w, doc.attr_value(w, "team").map(|t| t.trim().to_string()).or_else(|| inherited.clone())?)))
        .collect()
}

/// Edits that make `el`'s wool captured by exactly `teams`: a copy for each
/// new team (after `el`, monument to be set) and the copies of dropped teams
/// removed. The last one is always kept.
pub fn set_wool_teams(doc: &Document, el: NodeId, teams: &[String]) -> Vec<pgm_xml::TextEdit> {
    let have = wool_teams(doc, el);
    let mut edits = Vec::new();
    let keep = have.iter().filter(|(_, t)| teams.contains(t)).count();
    let mut removable = have.len().saturating_sub(keep.max(1));
    for (w, t) in &have {
        if !teams.contains(t) && removable > 0 {
            edits.push(regions::remove_element(doc, *w));
            removable -= 1;
        }
    }
    let range = doc.node(el).range.clone();
    let source = &doc.text[range.clone()];
    let indent = pgm_xml::edit::indent_at(&doc.text, range.start).to_string();
    let mut copies = String::new();
    for t in teams.iter().filter(|t| !have.iter().any(|(_, h)| h == *t)) {
        let tmp = Document::parse(source);
        let Some(root) = tmp.root_element() else { continue };
        let Some(e) = set_attr(&tmp, root, "team", t) else { continue };
        copies.push_str(&format!("\n{indent}{}", pgm_xml::edit::apply_edits(source, &[e])));
    }
    if !copies.is_empty() {
        edits.push(pgm_xml::TextEdit::insert(range.end, copies));
    }
    edits
}

pub fn resolve(doc: &Document, path: &str) -> Option<NodeId> {
    let mut el = doc.root_element()?;
    if path.is_empty() {
        return Some(el);
    }
    for part in path.split('.') {
        let i: usize = part.parse().ok()?;
        el = doc.child_elements(el).nth(i)?;
    }
    Some(el)
}

/// Modules in the map, in document order, one entry per tag.
pub fn modules_in(doc: &Document) -> Vec<ModuleEntry> {
    let mut out: Vec<ModuleEntry> = Vec::new();
    let Some(root) = doc.root_element() else { return out };
    for c in doc.child_elements(root) {
        let tag = doc.name(c).unwrap_or("?").to_string();
        if schema::HEADER_TAGS.contains(&tag.as_str()) || tag == "teams" || tag == "include" {
            continue;
        }
        let n = doc.child_elements(c).count().max(1);
        match out.iter_mut().find(|m| m.tag == tag) {
            Some(m) => m.count += n,
            None => out.push(ModuleEntry { label: schema::module(&tag).map(|m| m.label.to_string()).unwrap_or_else(|| tag.clone()), tag, count: n }),
        }
    }
    out
}

fn team_color(doc: &Document, team: &str) -> Option<[u8; 3]> {
    doc.elements()
        .find(|&e| doc.name(e) == Some("team") && doc.attr_value(e, "id").as_deref() == Some(team))
        .and_then(|e| doc.attr_value(e, "color"))
        .map(|c| model::chat_color(&c))
}

/// An element that only holds a value, shown as a field rather than an openable row.
fn is_inline(row: &Row) -> bool {
    row.attrs.is_empty()
        && row.children.is_empty()
        && row.addable.is_empty()
        && row.unset.is_empty()
        && row.text.as_ref().is_some_and(|(_, k)| !matches!(k, Kind::Choice(_) | Kind::Bool))
}

fn summary(doc: &Document, el: NodeId, kind: &str) -> String {
    let mut bits: Vec<String> = Vec::new();
    // A named element shows its name as the title; what kind it is comes after.
    if doc.attr_value(el, "id").or_else(|| doc.attr_value(el, "name")).is_some_and(|v| !v.trim().is_empty()) {
        bits.push(kind.to_lowercase());
    }
    for key in ["team", "owner", "color", "slot", "material", "region", "capture", "monument", "spawn-region"] {
        // A wool's colour is already its title.
        if key == "color" && doc.name(el) == Some("wool") {
            continue;
        }
        if let Some(v) = doc.attr_value(el, key) {
            let v = v.trim();
            if !v.is_empty() && bits.len() < 3 {
                bits.push(if matches!(key, "id" | "name" | "material" | "color" | "team" | "owner") { v.to_string() } else { format!("{key} {v}") });
            }
        }
    }
    if let Some(t) = doc.simple_text(el) {
        let t = t.trim();
        if !t.is_empty() && bits.len() < 3 {
            bits.push(t.chars().take(40).collect());
        }
    }
    bits.join(" · ")
}

pub fn build_row(doc: &Document, el: NodeId, lines: &pgm_xml::syntax::LineIndex) -> Row {
    let name = doc.name(el).unwrap_or("?").to_string();
    let parent = doc.node(el).parent.and_then(|p| doc.name(p)).map(str::to_string);
    let spec = schema::element(parent.as_deref(), &name);
    let data = doc.node(el).element.as_ref();
    let attrs: Vec<(String, String)> = data
        .map(|d| d.attrs.iter().map(|a| (doc.slice(a.name.clone()).to_string(), a.value.clone().map(|v| pgm_xml::syntax::unescape(doc.slice(v)).into_owned()).unwrap_or_default())).collect())
        .unwrap_or_default();
    let fields: &'static [Field] = spec.map(|s| s.fields).or_else(|| schema::module(&name).map(|m| m.fields)).unwrap_or(&[]);
    let unset = fields.iter().filter(|f| !attrs.iter().any(|(n, _)| n == f.name)).collect();
    let has_child_elements = doc.child_elements(el).next().is_some();
    let text_kind = spec.and_then(|s| s.text).or_else(|| schema::module(&name).and_then(|m| m.text));
    let text = match (doc.content_range(el), has_child_elements) {
        (Some(_), false) => {
            let t = doc.simple_text(el).map(|t| t.trim().to_string()).unwrap_or_default();
            (text_kind.is_some() || !t.is_empty()).then(|| (t, text_kind.unwrap_or(Kind::Text)))
        }
        _ => None,
    };
    let wool = (name == "wool").then(|| doc.attr_value(el, "color")).flatten().map(|c| pgm_world::colors::block_color(&format!("{}_wool", c.replace(' ', "_"))));
    let swatch = wool.or_else(|| doc
        .attr_value(el, "team")
        .or_else(|| doc.attr_value(el, "owner"))
        .and_then(|t| team_color(doc, &t)));
    let offset = doc.node(el).range.start;
    let kind_label = spec.map(|s| s.label).or_else(|| schema::module(&name).map(|m| m.label)).map(str::to_string).unwrap_or_else(|| name.clone());
    Row {
        path: path_of(doc, el),
        label: if name == "wool" && doc.attr_value(el, "color").is_some() {
            let c = doc.attr_value(el, "color").unwrap_or_default().replace('_', " ");
            let mut chars = c.trim().chars();
            chars.next().map(|f| f.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default() + " wool"
        } else {
            doc
            .attr_value(el, "id")
            .or_else(|| doc.attr_value(el, "name"))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| kind_label.clone())
        },
        summary: summary(doc, el, &kind_label),
        offset,
        swatch,
        attrs,
        unset,
        text,
        children: doc.child_elements(el).map(|c| build_row(doc, c, lines)).collect(),
        addable: spec.map(|s| s.children).or_else(|| schema::module(&name).map(|m| m.children)).unwrap_or(&[]),
        name,
        parent,
    }
}

/// The choices offered for a field, if it has a fixed set.
pub(crate) fn options(kind: Kind, ids: &HashMap<Namespace, Vec<String>>) -> Option<Vec<String>> {
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    Some(match kind {
        Kind::Ref(ns) | Kind::Refs(ns) => ids.get(&ns).cloned().unwrap_or_default(),
        Kind::ChatColor => v(schema::CHAT_COLORS),
        Kind::DyeColor => v(schema::DYE_COLORS),
        Kind::Choice(c) => v(c),
        _ => return None,
    })
}

pub(crate) fn kind_hint(kind: Kind) -> &'static str {
    match kind {
        Kind::Number => "number",
        Kind::Duration => "e.g. 30s, 5m, oo",
        Kind::Vector => "x,y,z",
        Kind::Ref(ns) | Kind::Refs(ns) => ns.label(),
        Kind::Material => "e.g. iron sword",
        _ => "",
    }
}

/// The colour a colour name stands for, if it is one.
fn swatch_of(kind: Kind, name: &str) -> Option<[u8; 3]> {
    match kind {
        Kind::ChatColor => Some(model::chat_color(name)),
        Kind::DyeColor => Some(pgm_world::colors::block_color(&format!("{}_wool", name.trim().replace(' ', "_")))),
        _ => None,
    }
}

pub(crate) fn menu() -> gpui::Div {
    div().py(px(theme::S1)).rounded(px(theme::R)).bg(color(theme::RAISED)).border_1().border_color(color(theme::HAIRLINE_STRONG)).shadow_lg().flex().flex_col()
}

impl Workspace {
    pub(crate) fn module_input(&mut self, key: String, value: &str, mono_font: bool, placeholder: &str, window: &mut Window, cx: &mut Context<Self>, on_submit: impl Fn(&mut Workspace, String, &mut Context<Workspace>) + 'static) -> Entity<LineInput> {
        let inp = match self.module_inputs.get(&key) {
            Some(i) => i.clone(),
            None => {
                let i = input(placeholder, mono_font, cx, move |this, text, _, cx| on_submit(this, text, cx));
                // Re-render while typing, for suggestions.
                cx.observe(&i, |_, _, cx| cx.notify()).detach();
                self.module_inputs.insert(key, i.clone());
                i
            }
        };
        inp.update(cx, |i, cx| i.sync(value, window, cx));
        inp
    }

    pub fn set_module_attr(&mut self, path: &str, attr: &str, value: &str, cx: &mut Context<Self>) {
        let (path, attr, value) = (path.to_string(), attr.to_string(), value.trim().to_string());
        // A changed id is renamed everywhere it's used, so references don't break.
        if attr == "id" && !value.is_empty() {
            if let Some(editor) = self.editor() {
                let doc = editor.read(cx).doc();
                let def = resolve(doc, &path).and_then(|el| FeatureIndex::build(doc).definitions.into_iter().find(|d| d.element == el));
                if let Some(def) = def.filter(|d| d.id != value) {
                    match pgm_xml::pgm::rename(doc, def.ns, &def.id, &value) {
                        Ok(edits) => {
                            let n = edits.len() - 1;
                            self.edit_doc(cx, |_| edits);
                            self.message = Some((format!("Renamed to `{value}`{}", if n > 0 { format!(", {} updated", plural(n, "reference", "references")) } else { String::new() }), false));
                        }
                        Err(e) => self.message = Some((format!("Couldn't rename `{}`: {e:?}", def.id), true)),
                    }
                    self.close_popup(cx);
                    return;
                }
            }
        }
        self.edit_doc(cx, |doc| {
            let Some(el) = resolve(doc, &path) else { return Vec::new() };
            if value.is_empty() { remove_attr(doc, el, &attr).into_iter().collect() } else { set_attr(doc, el, &attr, &value).into_iter().collect() }
        });
        self.module_pending.remove(&format!("{path}@{attr}"));
        self.close_popup(cx);
        self.confirm(format!("{path}@{attr}"), cx);
    }

    pub(crate) fn set_module_text(&mut self, path: &str, value: &str, cx: &mut Context<Self>) {
        let (path, value) = (path.to_string(), value.trim().to_string());
        self.edit_doc(cx, |doc| resolve(doc, &path).and_then(|el| set_text(doc, el, &value)).into_iter().collect());
        self.close_popup(cx);
        self.confirm(format!("{path}#text"), cx);
    }

    /// Adds a child from its catalogue template under the element at `path`.
    pub fn add_module_child(&mut self, path: &str, name: &str, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let doc = editor.read(cx).doc();
        let Some(parent) = resolve(doc, path) else { return };
        let parent_name = doc.name(parent).map(str::to_string);
        let Some(spec) = schema::element(parent_name.as_deref(), name) else { return };
        let team = model::team_colors(doc).into_iter().next().map(|(t, _)| t).unwrap_or_default();
        let id = regions::unique_id(doc, &format!("new-{name}"));
        let xml = spec.template.replace("{id}", &id).replace("{team}", &team);
        let new_path = if path.is_empty() { doc.child_elements(parent).count().to_string() } else { format!("{path}.{}", doc.child_elements(parent).count()) };
        let p = path.to_string();
        self.edit_doc(cx, |doc| resolve(doc, &p).and_then(|el| append_child(doc, el, &xml)).into_iter().collect());
        self.module_toggled.insert(new_path);
        self.close_popup(cx);
        cx.notify();
    }

    pub fn add_module(&mut self, tag: &str, cx: &mut Context<Self>) {
        let Some(spec) = schema::module(tag) else { return };
        let template = spec.template.to_string();
        self.edit_doc(cx, |doc| doc.root_element().and_then(|root| append_child(doc, root, &template)).into_iter().collect());
        self.meta_section = tag.to_string();
        self.close_popup(cx);
        cx.notify();
    }

    pub(crate) fn remove_module_element(&mut self, path: &str, cx: &mut Context<Self>) {
        let p = path.to_string();
        self.edit_doc(cx, |doc| resolve(doc, &p).map(|el| regions::remove_element(doc, el)).into_iter().collect());
        self.message = Some(("Removed. ⌘Z brings it back.".into(), false));
        cx.notify();
    }

    /// A select-style trigger that opens a menu of `opts` below it.
    pub(crate) fn render_picker(&mut self, key: &str, path: &str, attr: &str, kind: Kind, value: Option<&str>, opts: Vec<String>, cx: &mut Context<Self>) -> AnyElement {
        let multi = matches!(kind, Kind::Refs(_));
        let current: Vec<String> = value.unwrap_or("").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let open = self.module_popup.as_deref() == Some(key);
        let exiting = !open && self.popup_exit.as_deref() == Some(key);
        let shown: SharedString = if current.is_empty() { kind_hint(kind).to_string().into() } else { current.join(", ").into() };
        let k = key.to_string();
        let trigger = div()
            .id(SharedString::from(format!("pick-{key}")))
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(theme::CONTROL_H))
            .px(px(10.))
            .rounded(px(theme::R))
            .bg(color(theme::RAISED))
            .when(open, |d| d.bg(color(theme::RAISED_2)))
            .hover(|s| s.bg(color(theme::RAISED_2)))
            .cursor_pointer()
            .when_some(value.and_then(|v| swatch_of(kind, v)), |d, c| d.child(theme::swatch(rgb3(c, 1.))))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when(matches!(kind, Kind::Ref(_) | Kind::Refs(_)), |d| d.font_family(theme::MONO).text_size(px(12.)))
                    .text_color(color(if current.is_empty() { theme::INK_3 } else { theme::INK }))
                    .child(shown),
            )
            .child(motion::chevron(SharedString::from(format!("chev-{key}-{open}")), open, color(theme::INK_3)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_popup(&k, cx)));
        let mut wrap = div().relative().flex().flex_col().child(trigger);
        if open || exiting {
            let colours = matches!(kind, Kind::ChatColor | Kind::DyeColor);
            let body: gpui::Div = if colours {
                // Colours as a grid of swatches, named on hover.
                menu().p(px(theme::S2)).flex_row().flex_wrap().gap(px(6.)).w(px(232.)).children(opts.into_iter().enumerate().map(|(i, o)| {
                    let on = current.contains(&o);
                    let c = swatch_of(kind, &o).unwrap_or([128, 128, 128]);
                    let (p, a, o2) = (path.to_string(), attr.to_string(), o.clone());
                    let tip = SharedString::from(o.replace('_', " "));
                    div()
                        .id(SharedString::from(format!("{key}-c-{i}")))
                        .size(px(22.))
                        .rounded(px(4.))
                        .bg(rgb3(c, 1.))
                        .cursor_pointer()
                        .border_2()
                        .border_color(if on { color(theme::INK) } else { theme::alpha(theme::BG, 0.) })
                        .hover(|s| s.border_color(color(theme::INK_2)))
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
                        .on_click(cx.listener(move |this, _, _, cx| this.set_value(&p, &a, &o2, cx)))
                }))
            } else {
                let empty = opts.is_empty();
                menu()
                    .min_w(px(220.))
                    .max_h(px(280.))
                    .when(empty, |d| d.child(div().px(px(theme::S3)).py(px(6.)).text_color(color(theme::INK_3)).child(format!("No {} in this map yet", kind_hint(kind)))))
                    .child(
                        div().id(SharedString::from(format!("{key}-list"))).flex().flex_col().overflow_y_scroll().children(opts.into_iter().enumerate().map(|(i, o)| {
                            let on = current.contains(&o);
                            let (p, a, cur, o2) = (path.to_string(), attr.to_string(), current.clone(), o.clone());
                            div()
                                .id(SharedString::from(format!("{key}-o-{i}")))
                                .flex()
                                .items_center()
                                .gap(px(theme::S2))
                                .h(px(28.))
                                .px(px(theme::S2))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(theme::RAISED_2)))
                                .child(div().w(px(14.)).child(if on { icon("check", 14.).text_color(color(theme::ACCENT)).into_any_element() } else { div().into_any_element() }))
                                .child(div().when(matches!(kind, Kind::Ref(_) | Kind::Refs(_)), |d| d.font_family(theme::MONO).text_size(px(12.))).child(o))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let v = if multi {
                                        let mut c = cur.clone();
                                        if on { c.retain(|x| x != &o2) } else { c.push(o2.clone()) }
                                        c.join(",")
                                    } else {
                                        o2.clone()
                                    };
                                    this.set_value(&p, &a, &v, cx);
                                }))
                        })),
                    )
            };
            let body = body.when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            wrap = wrap.child(motion::dropdown(body, format!("{key}-{}", self.seq), open, theme::CONTROL_H + 4.));
        }
        wrap.into_any_element()
    }

    /// Sets an attribute, or the element's text when `attr` is `#text`.
    fn set_value(&mut self, path: &str, attr: &str, value: &str, cx: &mut Context<Self>) {
        if attr == "#wool-teams" {
            let (p, teams): (String, Vec<String>) = (path.to_string(), value.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect());
            self.edit_doc(cx, |doc| resolve(doc, &p).map(|el| set_wool_teams(doc, el, &teams)).unwrap_or_default());
            self.confirm(format!("{path}@team"), cx);
            cx.notify();
            return;
        }
        if attr == "#text" { self.set_module_text(path, value, cx) } else { self.set_module_attr(path, attr, value, cx) }
    }

    pub(crate) fn render_field(&mut self, path: &str, field_name: &str, value: Option<&str>, spec: Option<&'static Field>, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let kind = spec.map(|f| f.kind).unwrap_or(Kind::Text);
        let key = format!("{path}@{field_name}");
        let about = spec.map(|f| f.about).unwrap_or("");
        let (p, a) = (path.to_string(), field_name.to_string());
        let group = SharedString::from(format!("f-{key}"));
        let name_el = div()
            .id(SharedString::from(format!("label-{key}")))
            .w(px(self.field_label_w))
            .flex_none()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(color(theme::INK_2))
            .child(field_name.replace('-', " "))
            .when(!about.is_empty(), |d| {
                let tip = SharedString::from(about);
                d.tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
            });
        // A wool's team picks every team that must capture this colour.
        let wool_teams_now = (field_name == "team")
            .then(|| self.editor())
            .flatten()
            .and_then(|ed| {
                let doc = ed.read(cx).doc();
                let el = resolve(doc, path)?;
                (doc.name(el) == Some("wool")).then(|| wool_teams(doc, el).into_iter().map(|(_, t)| t).collect::<Vec<_>>().join(","))
            });
        let widget: AnyElement = match (kind, options(kind, ids)) {
            (_, Some(opts)) if wool_teams_now.is_some() => self.render_picker(&key, &p, "#wool-teams", Kind::Refs(Namespace::Team), wool_teams_now.as_deref(), opts, cx),
            (Kind::Bool, _) => self.attr_switch(&p, &a, value.is_some_and(|v| v.trim() == "true"), cx).into_any_element(),
            (Kind::Choice(c), _) if c.len() <= 5 => div()
                .flex()
                .p(px(2.))
                .gap(px(2.))
                .rounded(px(theme::R))
                .bg(color(theme::RAISED))
                .children(c.iter().map(|&o| {
                    let (p, a) = (p.clone(), a.clone());
                    chip(SharedString::from(format!("{key}={o}")), o, value.map(str::trim) == Some(o)).on_click(cx.listener(move |this, _, _, cx| this.set_module_attr(&p, &a, o, cx)))
                }))
                .into_any_element(),
            (_, Some(opts)) => self.render_picker(&key, &p, &a, kind, value, opts, cx),
            _ => {
                let placeholder = if about.is_empty() { kind_hint(kind).to_string() } else { about.to_string() };
                let (p2, a2) = (p.clone(), a.clone());
                self.module_input(key.clone(), value.unwrap_or(""), !matches!(kind, Kind::Text | Kind::Material), &placeholder, window, cx, move |this, text, cx| this.set_module_attr(&p2, &a2, &text, cx)).into_any_element()
            }
        };
        let removable = value.is_some();
        let k2 = key.clone();
        let remove = theme::danger_icon_button(SharedString::from(format!("rm-{key}")), if removable { "trash" } else { "close" })
            .tooltip(move |_, cx| cx.new(|_| Tooltip(if removable { "Remove this setting".into() } else { "Cancel".into() })).into())
            .on_click(cx.listener(move |this, _, _, cx| {
                if removable {
                    let (p, a) = k2.split_once('@').map(|(p, a)| (p.to_string(), a.to_string())).unwrap_or_default();
                    this.set_module_attr(&p, &a, "", cx);
                } else {
                    this.module_pending.remove(&k2);
                    cx.notify();
                }
            }));
        let pulse = self.pulse.as_deref() == Some(key.as_str());
        div()
            .id(SharedString::from(format!("field-{key}")))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(theme::S3))
            .min_h(px(theme::CONTROL_H + 4.))
            .child(name_el)
            .child(div().flex_1().min_w(px(0.)).child(widget))
            // Actions stay out of sight until the row is hovered.
            .child(div().opacity(if removable { 0. } else { 1. }).group_hover(group, |s| s.opacity(1.)).child(remove))
            .when(pulse, |d| d.child(div().absolute().left(px(-12.)).top(px(15.)).size(px(6.)).child(motion::pulse_ring(SharedString::from(format!("pulse-{key}-{}", self.seq)), color(theme::ACCENT), 6.))))
            .into_any_element()
    }

    /// The fields of an element: those set, those being added, its text and a menu for the rest.
    pub(crate) fn render_fields(&mut self, row: &Row, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut body = div().flex().flex_col();
        let parent = row.parent.as_deref();
        for (name, value) in &row.attrs {
            let spec = schema::field(parent, &row.name, name);
            body = body.child(self.render_field(&row.path, name, Some(value), spec, ids, window, cx));
        }
        let pending: Vec<&'static Field> = row.unset.iter().copied().filter(|f| self.module_pending.contains(&format!("{}@{}", row.path, f.name))).collect();
        for f in pending {
            body = body.child(self.render_field(&row.path, f.name, None, Some(f), ids, window, cx));
        }
        if let Some((text, kind)) = &row.text {
            let key = format!("{}#text", row.path);
            let p = row.path.clone();
            let widget: AnyElement = match options(*kind, ids) {
                Some(opts) => self.render_picker(&key, &row.path, "#text", *kind, Some(text), opts, cx),
                None => self.module_input(key.clone(), text, *kind != Kind::Text, kind_hint(*kind), window, cx, move |this, t, cx| this.set_module_text(&p, &t, cx)).into_any_element(),
            };
            body = body.child(div().flex().items_center().gap(px(theme::S3)).min_h(px(theme::CONTROL_H + 4.)).child(div().w(px(120.)).flex_none().text_color(color(theme::INK_2)).child("value")).child(div().flex_1().min_w(px(0.)).child(widget)).child(div().w(px(28.))));
        }
        let unset = row.unset.clone();
        body.child(div().pt(px(theme::S1)).child(self.add_property_menu(&row.path, &unset, cx)))
    }

    pub(crate) fn render_row(&mut self, row: &Row, depth: usize, default_open: bool, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // An element that only holds a value (`<material>iron sword</material>`) is
        // edited in place: no chevron, nothing to open.
        if let Some((text, kind)) = row.text.as_ref().filter(|_| is_inline(row)) {
            {
                let key = format!("{}#text", row.path);
                let (p, p2) = (row.path.clone(), row.path.clone());
                let options = options(*kind, ids);
                let widget: AnyElement = match options {
                    Some(opts) => self.render_picker(&key, &p, "#text", *kind, Some(text.as_str()), opts, cx),
                    None => self.module_input(key.clone(), text, !matches!(kind, Kind::Text | Kind::Material), kind_hint(*kind), window, cx, move |this, t, cx| this.set_module_text(&p, &t, cx)).into_any_element(),
                };
                let group = SharedString::from(format!("inline-{key}"));
                return div()
                    .id(SharedString::from(format!("inline-row-{}", row.path)))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(theme::S2))
                    .py(px(2.))
                    .child(div().flex_1().min_w(px(0.)).max_w(px(360.)).child(widget))
                    .child(
                        div().opacity(0.).group_hover(group, |s| s.opacity(1.)).child(
                            theme::danger_icon_button(SharedString::from(format!("rm-inline-{}", row.path)), "trash")
                                .tooltip(|_, cx| cx.new(|_| Tooltip("Remove".into())).into())
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_module_element(&p2, cx))),
                        ),
                    )
                    .into_any_element();
            }
        }
        let open = default_open != self.module_toggled.contains(&row.path);
        let path = row.path.clone();
        let offset = row.offset;
        let group = SharedString::from(format!("row-g-{}", row.path));
        let header = div()
            .id(SharedString::from(format!("row-{}", row.path)))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(36.))
            .px(px(theme::S2))
            .rounded(px(theme::R))
            .cursor_pointer()
            .hover(|s| s.bg(color(theme::SURFACE)))
            .child(motion::chevron(SharedString::from(format!("chev-{}-{open}", row.path)), open, color(theme::INK_3)))
            .when_some(row.swatch, |d, c| d.child(theme::swatch(rgb3(c, 1.))))
            // The title keeps its room; the summary gives way first.
            .child(div().flex_shrink(1.).min_w(px(40.)).overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(row.label.clone()))
            .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(color(theme::INK_3)).child(row.summary.clone()))
            .child(
                div()
                    .flex()
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .child(theme::icon_button(SharedString::from(format!("line-{}", row.path)), "code").tooltip(|_, cx| cx.new(|_| Tooltip("Show in map.xml".into())).into()).on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        if !this.xml_open {
                            this.xml_anim += 1;
                        }
                        this.xml_open = true;
                        this.reveal(offset, w, cx);
                    })))
                    .child({
                        let p = path.clone();
                        theme::danger_icon_button(SharedString::from(format!("del-{}", row.path)), "trash").tooltip(|_, cx| cx.new(|_| Tooltip("Remove (⌘Z undoes)".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_module_element(&p, cx);
                        }))
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.module_toggled.remove(&path) {
                    this.module_toggled.insert(path.clone());
                }
                this.seq += 1;
                cx.notify();
            }));
        let mut out = div().flex().flex_col().child(header);
        if open {
            let mut body = div().flex().flex_col().gap(px(theme::S2)).pl(px(30.)).pr(px(theme::S2)).pb(px(theme::S4));
            if row.name == "kit" {
                body = body.child(self.render_fields(row, ids, window, cx)).child(self.render_kit(row, ids, window, cx));
            } else {
                if !(row.attrs.is_empty() && row.text.is_none() && row.unset.is_empty()) {
                    body = body.child(self.render_fields(row, ids, window, cx));
                }
                if !row.children.is_empty() {
                    let child_default = row.children.len() <= 3;
                    let mut list = div().flex().flex_col();
                    for (i, c) in row.children.iter().enumerate() {
                        list = list.when(i > 0 && !is_inline(c), |d| d.child(theme::hairline())).child(self.render_row(c, depth + 1, child_default, ids, window, cx));
                    }
                    body = body.child(list);
                }
                if !row.addable.is_empty() {
                    body = body.child(self.add_buttons(&row.path, &row.name, row.addable, cx));
                }
            }
            // The body is revealed under a mask: it slides out from beneath the header.
            out = out.child(div().overflow_hidden().child(motion::enter(body, SharedString::from(format!("body-{}-{}", row.path, open)), -8.)));
        }
        out.into_any_element()
    }

    fn add_buttons(&self, path: &str, parent_name: &str, names: &'static [&'static str], cx: &mut Context<Self>) -> gpui::Div {
        div().flex().flex_wrap().gap(px(theme::S1)).children(names.iter().map(|&n| {
            let label = schema::element(Some(parent_name), n).map(|s| s.label).unwrap_or(n);
            let p = path.to_string();
            div()
                .id(SharedString::from(format!("add-{path}-{n}")))
                .flex()
                .items_center()
                .gap(px(theme::S1))
                .h(px(28.))
                .px(px(theme::S2))
                .rounded(px(theme::R))
                .text_color(color(theme::INK_2))
                .cursor_pointer()
                .hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK)))
                .active(|s| s.opacity(0.8))
                .child(icon("plus", 14.).text_color(color(theme::ACCENT)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.add_module_child(&p, n, cx)))
        }))
    }

    /// The section for one module tag: its settings, its elements and what can be added.
    pub fn render_module_section(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.editor() else { return div().into_any_element() };
        let (containers, ids) = {
            let ed = editor.read(cx);
            let doc = ed.doc();
            let index = FeatureIndex::build(doc);
            let mut ids: HashMap<Namespace, Vec<String>> = HashMap::new();
            for d in &index.definitions {
                let list = ids.entry(d.ns).or_default();
                if !list.contains(&d.id) {
                    list.push(d.id.clone());
                }
            }
            let root = doc.root_element();
            let containers: Vec<Row> = root.into_iter().flat_map(|r| doc.child_elements(r)).filter(|&c| doc.name(c) == Some(tag)).map(|c| build_row(doc, c, ed.line_index())).collect();
            (containers, ids)
        };
        let spec = schema::module(tag);
        let title = spec.map(|s| s.label.to_string()).unwrap_or_else(|| format!("<{tag}>"));
        let about = SharedString::from(spec.map(|s| s.about).unwrap_or("No description of this module yet; its elements are still editable."));
        let mut head = div()
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .child(theme::h1(title))
            .child(div().id("about").child(icon("info", 16.).text_color(color(theme::INK_3))).tooltip(move |_, cx| cx.new(|_| Tooltip(about.clone())).into()))
            .child(div().flex_1())
            // Room for the map.xml toggle in the corner.
            .child(div().w(px(36.)));
        if tag == "regions" {
            head = head.child(theme::button("to-regions", "Draw in 3D").on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Regions, w, cx))));
        }
        let mut col = div().flex().flex_col().gap(px(theme::S5)).child(head);
        if containers.is_empty() {
            return col.child(label("This module isn't in the map any more.")).into_any_element();
        }
        for c in &containers {
            if !c.attrs.is_empty() || c.text.is_some() || !c.unset.is_empty() {
                col = col.child(self.render_fields(c, &ids, window, cx));
            }
            let default_open = c.children.len() <= 3;
            let mut list = div().flex().flex_col();
            for (i, r) in c.children.iter().enumerate() {
                let row = self.render_row(r, 0, default_open, &ids, window, cx);
                list = list.when(i > 0 && !is_inline(r), |d| d.child(theme::hairline())).child(motion::stagger(div().child(row), SharedString::from(format!("li-{tag}-{}", r.path)), i));
            }
            col = col.child(list);
            if !c.addable.is_empty() {
                col = col.child(self.add_buttons(&c.path, tag, c.addable, cx));
            }
        }
        col.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<map proto=\"1.5.0\">\n    <name>T</name>\n    <teams>\n        <team id=\"red\" color=\"red\" max=\"8\">Red</team>\n    </teams>\n    <wools craftable=\"false\">\n        <wool team=\"red\" color=\"lime\" monument=\"m\" location=\"1,2,3\"/>\n    </wools>\n    <time>10m</time>\n</map>\n";

    #[test]
    fn paths_round_trip() {
        let doc = Document::parse(XML);
        for el in doc.elements() {
            assert_eq!(resolve(&doc, &path_of(&doc, el)), Some(el), "{:?}", doc.name(el));
        }
        let wool = doc.elements().find(|&e| doc.name(e) == Some("wool")).unwrap();
        assert_eq!(path_of(&doc, wool), "2.0");
    }

    #[test]
    fn rows_know_fields_and_text() {
        let doc = Document::parse(XML);
        let lines = pgm_xml::syntax::LineIndex::new(XML);
        let wools = resolve(&doc, "2").unwrap();
        let row = build_row(&doc, wools, &lines);
        assert_eq!(row.label, "Wools");
        assert_eq!(row.attrs, vec![("craftable".to_string(), "false".to_string())]);
        let wool = &row.children[0];
        assert_eq!(wool.label, "Lime wool");
        assert!(wool.unset.iter().any(|f| f.name == "required"));
        assert!(!wool.unset.iter().any(|f| f.name == "monument"));
        let time = build_row(&doc, resolve(&doc, "3").unwrap(), &lines);
        assert_eq!(time.text, Some(("10m".to_string(), Kind::Duration)));
        let names: Vec<String> = modules_in(&doc).into_iter().map(|m| m.tag).collect();
        assert_eq!(names, vec!["wools", "time"]);
    }
}

#[cfg(test)]
mod wool_tests {
    use super::*;

    #[test]
    fn wools_gain_and_lose_teams() {
        let xml = "<map>\n<wools>\n    <wool team=\"red\" color=\"lime\" monument=\"m\"/>\n    <wool team=\"red\" color=\"blue\"/>\n</wools>\n</map>";
        let doc = Document::parse(xml);
        let lime = resolve(&doc, "0.0").unwrap();
        let out = pgm_xml::edit::apply_edits(xml, &set_wool_teams(&doc, lime, &["red".into(), "blue".into(), "green".into()]));
        assert!(out.contains("<wool team=\"blue\" color=\"lime\" monument=\"m\"/>"), "{out}");
        assert!(out.contains("<wool team=\"green\" color=\"lime\""), "{out}");
        let doc = Document::parse(&out);
        let lime = resolve(&doc, "0.0").unwrap();
        assert_eq!(wool_teams(&doc, lime).len(), 3);
        let out2 = pgm_xml::edit::apply_edits(&out, &set_wool_teams(&doc, lime, &["green".into()]));
        let doc = Document::parse(&out2);
        let left: Vec<String> = wool_teams(&doc, resolve(&doc, "0.0").unwrap()).into_iter().map(|(_, t)| t).collect();
        assert_eq!(left, vec!["green".to_string()]);
        // The last wool of a colour is never removed.
        let el = resolve(&doc, "0.0").unwrap();
        assert!(set_wool_teams(&doc, el, &[]).is_empty());
    }
}
