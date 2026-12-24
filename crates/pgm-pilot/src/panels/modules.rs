//! Module sections in Metadata & Modules: a form for any PGM module, built
//! from the XML and the field catalogue in `pgm_xml::schema`. Every change is
//! a range edit on map.xml, so the XML, the 3D view and undo stay in step.

use std::collections::HashMap;

use gpui::{AnyElement, App, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px};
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
        let n = doc.child_elements(c).count();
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

/// What an unnamed element holds, in a few words: "golden apple × 1, arrow × 8".
fn contents(doc: &Document, el: NodeId) -> Option<String> {
    let parts: Vec<String> = doc
        .child_elements(el)
        .filter_map(|c| {
            let thing = doc.attr_value(c, "material").map(|v| v.into_owned()).or_else(|| doc.simple_text(c).map(|t| t.trim().to_string())).or_else(|| doc.attr_value(c, "id").map(|v| v.into_owned()))?;
            let thing = thing.replace('_', " ");
            if thing.trim().is_empty() {
                return None;
            }
            Some(match doc.attr_value(c, "amount") {
                Some(n) if !n.trim().is_empty() => format!("{} × {}", thing.trim(), n.trim()),
                _ => thing.trim().to_string(),
            })
        })
        .collect();
    match parts.len() {
        0 => None,
        1 | 2 => Some(parts.join(", ")),
        n => Some(format!("{}, {} +{}", parts[0], parts[1], n - 2)),
    }
}

/// A team's display name (its `<team>` text), or its id.
fn team_name(doc: &Document, team: &str) -> String {
    doc.elements()
        .find(|&e| doc.name(e) == Some("team") && doc.attr_value(e, "id").as_deref() == Some(team))
        .and_then(|e| doc.simple_text(e))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| team.to_string())
}

/// The two values of a choice that is really on or off (`on`/`off`, `true`/`false`,
/// `yes`/`no`), as (on, off): shown as a switch rather than a menu.
pub(crate) fn toggle_values(kind: Kind) -> Option<(&'static str, &'static str)> {
    let Kind::Choice(c) = kind else { return None };
    if c.len() != 2 {
        return None;
    }
    [("on", "off"), ("true", "false"), ("yes", "no")].into_iter().find(|(a, b)| c.contains(a) && c.contains(b))
}

/// An element that only holds a value, shown as a field rather than an openable row.
fn is_inline(row: &Row) -> bool {
    row.attrs.is_empty()
        && row.children.is_empty()
        && row.addable.is_empty()
        && row.unset.is_empty()
        && row.text.as_ref().is_some_and(|(_, k)| toggle_values(*k).is_some() || !matches!(k, Kind::Choice(_) | Kind::Bool))
}

/// A column in a ledger: an attribute its entries set (or take from the shared settings).
pub(crate) struct Col {
    pub attr: String,
    pub label: SharedString,
}

/// The columns for a ledger: the attributes its entries set most, at most three,
/// in the schema's order. What a row's title or colour already says is left out.
pub(crate) fn columns(parent: &Row, children: &[&Row]) -> Vec<Col> {
    let rows: Vec<&&Row> = children.iter().filter(|c| !is_inline(c)).collect();
    if rows.is_empty() {
        return vec![];
    }
    let mut counts: Vec<(String, usize, usize)> = Vec::new();
    let mut note = |name: &str, order: usize| match counts.iter_mut().find(|(n, ..)| n == name) {
        Some(c) => c.1 += 1,
        None => counts.push((name.to_string(), 1, order)),
    };
    for r in &rows {
        let fields: &[Field] = schema::element(Some(&parent.name), &r.name).map(|e| e.fields).unwrap_or(&[]);
        for (n, _) in &r.attrs {
            if matches!(n.as_str(), "id" | "name") || title_attr(r) == Some(n.as_str()) || (r.swatch.is_some() && matches!(n.as_str(), "team" | "owner") && title_attr(r) != Some("color")) {
                continue;
            }
            note(n, fields.iter().position(|f| f.name == n).unwrap_or(99));
        }
        // A shared setting each entry takes shows as a column too.
        for (n, _) in &parent.attrs {
            if fields.iter().any(|f| f.name == n) && !r.attrs.iter().any(|(a, _)| a == n) {
                note(n, fields.iter().position(|f| f.name == n).unwrap_or(99));
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    counts.truncate(3);
    counts.sort_by_key(|c| c.2);
    counts.into_iter().map(|(attr, ..)| Col { label: theme::sentence(&attr).into(), attr }).collect()
}

/// The attribute a row's title comes from, if any.
fn title_attr(r: &Row) -> Option<&'static str> {
    let has = |k: &str| r.attrs.iter().any(|(n, v)| n == k && !v.trim().is_empty());
    if r.name == "wool" && has("color") {
        Some("color")
    } else if has("id") {
        Some("id")
    } else if has("name") {
        Some("name")
    } else if has("team") {
        Some("team")
    } else if has("owner") {
        Some("owner")
    } else {
        None
    }
}

/// A value as a ledger cell shows it.
fn cell_text(v: &str) -> String {
    match v {
        "true" => "yes".into(),
        "false" => "no".into(),
        _ => v.replace('_', " "),
    }
}

/// "spawn" for `<spawns>`: what each entry of a module is called, for "Every spawn".
pub(crate) fn every_noun(tag: &str) -> String {
    let label = schema::module(tag).map(|m| m.label.to_string()).unwrap_or_else(|| tag.replace('-', " "));
    let l = label.to_lowercase();
    let one = if let Some(s) = l.strip_suffix("sses") { format!("{s}ss") } else if let Some(s) = l.strip_suffix("ies") { format!("{s}y") } else if let Some(s) = l.strip_suffix('s') { s.to_string() } else { l.clone() };
    one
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
    let fields: &'static [Field] = spec.map(|s| s.fields).or_else(|| schema::module(&name).map(|_| schema::module_fields(&name))).unwrap_or(&[]);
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
            // An unnamed entry for one team (a spawn) goes by the team's name.
            .or_else(|| doc.attr_value(el, "team").or_else(|| doc.attr_value(el, "owner")).map(|t| team_name(doc, t.trim())))
            // Else by what it holds ("golden apple × 1"), so a list of them doesn't
            // read "Kill reward, Kill reward…"; else numbered.
            .or_else(|| contents(doc, el))
            .unwrap_or_else(|| {
                let same = doc.node(el).parent.map(|p| doc.child_elements(p).filter(|&c| doc.name(c) == Some(name.as_str())).collect::<Vec<_>>()).unwrap_or_default();
                match same.iter().position(|&c| c == el) {
                    Some(i) if same.len() > 1 => format!("{kind_label} {}", i + 1),
                    _ => kind_label.clone(),
                }
            })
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
        Kind::Ref(ns) | Kind::Refs(ns) => {
            // PGM's own regions and filters, then the map's.
            let built_in: &[&str] = match ns {
                Namespace::Region => pgm_xml::pgm::BUILT_IN_REGIONS,
                Namespace::Filter => pgm_xml::pgm::BUILT_IN_FILTERS,
                _ => &[],
            };
            built_in.iter().map(|s| s.to_string()).chain(ids.get(&ns).cloned().unwrap_or_default()).collect()
        }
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
        Kind::Materials => "e.g. obsidian",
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

/// What PGM does when an on/off setting isn't written.
pub(crate) fn bool_default(attr: &str) -> bool {
    matches!(attr, "show" | "required" | "craftable" | "discard-potion-bottles" | "repairable" | "sound" | "protect")
}

/// Ids, references, numbers and coordinates are typed in the mono face.
pub(crate) fn mono_field(kind: Kind, name: &str) -> bool {
    name == "id" || !matches!(kind, Kind::Text | Kind::Material | Kind::Materials)
}

/// Gives an input its check, the first time it's drawn.
pub(crate) fn checked(inp: &Entity<LineInput>, check: Option<crate::validate::Check>, cx: &mut App) {
    if let Some(check) = check {
        inp.update(cx, |i, _| {
            if i.validate.is_none() {
                i.validate = Some(check);
            }
        });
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

    /// Removes every `<tag>` element under `<map>`, and goes back to Map info.
    pub fn remove_module(&mut self, tag: &str, cx: &mut Context<Self>) {
        let t = tag.to_string();
        self.edit_doc(cx, |doc| {
            let Some(root) = doc.root_element() else { return Vec::new() };
            doc.child_elements(root).filter(|&c| doc.name(c) == Some(t.as_str())).map(|c| regions::remove_element(doc, c)).collect()
        });
        let label = schema::module(tag).map(|m| m.label.to_string()).unwrap_or_else(|| format!("<{tag}>"));
        self.meta_section = "info".into();
        self.message = Some((format!("Removed {label}. ⌘Z brings it back."), false));
        cx.notify();
    }

    /// A `;`-separated material list: a chip per material, and a picker to add one.
    fn materials_field(&mut self, key: &str, path: &str, attr: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let have: Vec<String> = value.split(';').map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect();
        let add_key = format!("{key}+add");
        let (p, a, h) = (path.to_string(), attr.to_string(), have.clone());
        let picker = self.material_field(add_key.clone(), "", window, cx, move |this, m, cx| {
            let m = m.trim().to_string();
            if !m.is_empty() && !h.iter().any(|x| x.eq_ignore_ascii_case(&m)) {
                let mut l = h.clone();
                l.push(m);
                this.set_module_attr(&p, &a, &l.join(";"), cx);
            }
            if let Some(i) = this.module_inputs.get(&format!("{}@{}+add", p, a)).cloned() {
                i.update(cx, |i, cx| i.set_content("", cx));
            }
        });
        // Adding waits for Enter or a pick: a half-typed name isn't added on blur.
        if let Some(i) = self.module_inputs.get(&add_key) {
            i.update(cx, |i, _| {
                i.commit_on_blur = false;
                i.placeholder = "Add a material".into();
            });
        }
        let chips = have.iter().enumerate().map(|(i, m)| {
            let (p, a, h) = (path.to_string(), attr.to_string(), have.clone());
            let label = crate::catalog::variant_label(m).unwrap_or_else(|| m.replace('_', " "));
            div()
                .id(SharedString::from(format!("{key}-chip-{i}")))
                .group(SharedString::from(format!("{key}-chip-{i}")))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .pl(px(4.))
                .pr(px(2.))
                .rounded(px(theme::R))
                .bg(color(theme::RAISED))
                .child(crate::panels::kit::glyph(m, 28., None))
                .child(div().text_size(px(13.)).child(label))
                .child(
                    theme::danger_icon_button(SharedString::from(format!("{key}-rm-{i}")), "close")
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Remove".into())).into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let l: Vec<String> = h.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| x.clone()).collect();
                            this.set_module_attr(&p, &a, &l.join(";"), cx);
                        })),
                )
        });
        div().flex().flex_col().gap(px(6.)).when(!have.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(chips))).child(picker).into_any_element()
    }

    /// Puts a copy of an element (a filter, kit, spawn…) right after it, ids renamed.
    pub(crate) fn duplicate_module_element(&mut self, path: &str, cx: &mut Context<Self>) {
        let p = path.to_string();
        let mut made = None;
        self.edit_doc(cx, |doc| {
            resolve(doc, &p)
                .and_then(|el| regions::duplicate_after(doc, el))
                .map(|(e, id)| {
                    made = Some(id);
                    e
                })
                .into_iter()
                .collect()
        });
        self.message = Some((match made {
            Some(Some(id)) => format!("Duplicated as `{id}`. ⌘Z undoes."),
            _ => "Duplicated. ⌘Z undoes.".into(),
        }, false));
        cx.notify();
    }

    /// Shows a module's element in map.xml, opening the panel if it's shut.
    pub fn reveal_module(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let offset = {
            let doc = editor.read(cx).doc();
            let Some(root) = doc.root_element() else { return };
            let Some(el) = doc.child_elements(root).find(|&c| doc.name(c) == Some(tag)) else { return };
            doc.node(el).range.start
        };
        if !self.xml_open {
            self.xml_anim += 1;
        }
        self.xml_open = true;
        self.reveal(offset, window, cx);
    }

    /// The module sidebar's right-click menu.
    pub fn render_module_context(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (tag, at) = self.module_context.clone()?;
        let close = |this: &mut Workspace| this.module_context = None;
        let t = tag.clone();
        let menu = menu()
            .id("module-context")
            .w(px(220.))
            .child(crate::panels::outliner::menu_item("mc-open", "panel-right", "Open", false, cx.listener(move |this, _, _, cx| {
                close(this);
                this.meta_section = t.clone();
                this.scroll_hold = None;
                this.seq += 1;
                cx.notify();
            })))
            .child({
                let t = tag.clone();
                crate::panels::outliner::menu_item("mc-xml", "code", "Show in map.xml", false, cx.listener(move |this, _, w, cx| {
                    close(this);
                    this.meta_section = t.clone();
                this.scroll_hold = None;
                    this.reveal_module(&t, w, cx);
                }))
            })
            .child(crate::panels::outliner::menu_divider())
            .child({
                let t = tag.clone();
                crate::panels::outliner::menu_item("mc-remove", "trash", "Remove module", true, cx.listener(move |this, _, _, cx| {
                    close(this);
                    this.remove_module(&t, cx);
                }))
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.module_context = None;
                cx.notify();
            }));
        Some(
            gpui::deferred(gpui::anchored().position(at).snap_to_window_with_margin(px(8.)).child(gpui::InteractiveElement::occlude(div()).child(motion::popover(menu, SharedString::from(format!("mc-in-{}", self.seq))))))
                .with_priority(2)
                .into_any_element(),
        )
    }

    /// The ⋯ menu on a module page: show it in map.xml, or remove the module.
    fn module_more_menu(&self, tag: &str, cx: &mut Context<Self>) -> gpui::Div {
        let key = "module-more".to_string();
        let open = self.module_popup.as_deref() == Some(key.as_str());
        let exiting = !open && self.popup_exit.as_deref() == Some(key.as_str());
        let k = key.clone();
        let trigger = theme::icon_button("module-more", "m-more").tooltip(|_, cx| cx.new(|_| Tooltip("More".into())).into()).on_click(cx.listener(move |this, _, _, cx| this.toggle_popup(&k, cx)));
        let mut wrap = div().relative().flex().flex_none().child(trigger);
        if open || exiting {
            let (t1, t2) = (tag.to_string(), tag.to_string());
            let list = menu()
                .w(px(220.))
                .child(crate::panels::outliner::menu_item("mm-xml", "code", "Show in map.xml", false, cx.listener(move |this, _, w, cx| {
                    this.close_popup(cx);
                    this.reveal_module(&t1, w, cx);
                })))
                .child(crate::panels::outliner::menu_divider())
                .child(crate::panels::outliner::menu_item("mm-remove", "trash", "Remove module", true, cx.listener(move |this, _, _, cx| {
                    this.close_popup(cx);
                    this.remove_module(&t2, cx);
                })))
                .when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            wrap = wrap.child(motion::dropdown(list, format!("{key}-{}", self.seq), open, 32.));
        }
        wrap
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
        // Modes are listed with spaces (`gold-mode glass-mode`); other lists with commas.
        let sep = if kind == Kind::Refs(Namespace::Mode) { " " } else { "," };
        let current: Vec<String> = value.unwrap_or("").split(|c: char| c == ',' || c.is_ascii_whitespace()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let open = self.module_popup.as_deref() == Some(key);
        let exiting = !open && self.popup_exit.as_deref() == Some(key);
        let inherited = if current.is_empty() && !attr.starts_with('#') { self.inherited_from(path, attr, cx) } else { None };
        // Dashed and muted when nothing is set here: inherited, or empty.
        let unset_here = current.is_empty();
        let shown: SharedString = match (&inherited, current.is_empty()) {
            (Some((v, from)), true) => format!("{v} · {from}").into(),
            (None, true) => kind_hint(kind).to_string().into(),
            _ => current.join(", ").into(),
        };
        let k = key.to_string();
        let trigger = div()
            .id(SharedString::from(format!("pick-{key}")))
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(theme::CONTROL_H))
            .px(px(10.))
            .rounded(px(theme::R))
            .when(!unset_here, |d| d.bg(color(theme::RAISED)).border_1().border_color(color(theme::HAIRLINE_STRONG)).when(open, |d| d.bg(color(theme::RAISED_2))).hover(|s| s.bg(color(theme::RAISED_2)).border_color(color(theme::INK_3))))
            .when(unset_here, |d| d.border_1().border_dashed().border_color(color(if open { theme::INK_3 } else { theme::DASH })).hover(|s| s.border_color(color(theme::INK_3))))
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
                // Regions are listed under the outliner's folders.
                let (opts, heads): (Vec<String>, Vec<Option<String>>) = match kind {
                    Kind::Ref(Namespace::Region) | Kind::Refs(Namespace::Region) => {
                        let secs = self.region_sections(opts);
                        let titled = secs.iter().any(|s| s.0.is_some());
                        let mut o = Vec::new();
                        let mut h = Vec::new();
                        for (name, list) in secs {
                            for (j, id) in list.into_iter().enumerate() {
                                h.push((j == 0 && titled).then(|| name.clone().unwrap_or_else(|| "Not in a folder".into())));
                                o.push(id);
                            }
                        }
                        (o, h)
                    }
                    _ => {
                        let h = vec![None; opts.len()];
                        (opts, h)
                    }
                };
                let empty = opts.is_empty();
                menu()
                    .min_w(px(220.))
                    .max_h(px(280.))
                    .when(empty, |d| d.child(div().px(px(theme::S3)).py(px(6.)).text_color(color(theme::INK_3)).child(format!("No {} in this map yet", kind_hint(kind)))))
                    .child(
                        div().id(SharedString::from(format!("{key}-list"))).flex().flex_col().overflow_y_scroll().track_scroll(&self.menu_scroll).children(opts.into_iter().enumerate().map(|(i, o)| {
                            let on = current.contains(&o);
                            let head = heads[i].clone();
                            let (p, a, cur, o2) = (path.to_string(), attr.to_string(), current.clone(), o.clone());
                            let row = div()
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
                                        c.join(sep)
                                    } else {
                                        o2.clone()
                                    };
                                    this.set_value(&p, &a, &v, cx);
                                }));
                            div()
                                .flex()
                                .flex_col()
                                .children(head.map(|h| div().flex().items_center().gap(px(6.)).px(px(theme::S2)).pt(px(if i == 0 { 4. } else { 10. })).pb(px(2.)).text_size(px(11.)).text_color(color(theme::INK_3)).child(icon("folder-plain", 12.).text_color(color(theme::INK_3))).child(h)))
                                .child(row)
                        })),
                    )
            };
            let body = body.when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            wrap = wrap.child(motion::dropdown(body, format!("{key}-{}", self.seq), open, theme::CONTROL_H + 4.));
        }
        wrap.into_any_element()
    }

    /// The tag of the element at `path`.
    fn element_name(&self, path: &str, cx: &Context<Self>) -> Option<String> {
        let editor = self.editor()?;
        let doc = editor.read(cx).doc();
        resolve(doc, path).and_then(|el| doc.name(el)).map(str::to_string)
    }

    /// The value an element would take for `attr` from the elements around it.
    pub(crate) fn inherited_attr(&self, path: &str, attr: &str, cx: &Context<Self>) -> Option<String> {
        self.inherited_from(path, attr, cx).map(|(v, _)| v)
    }

    /// The inherited value and where it comes from: "from every spawn".
    pub(crate) fn inherited_from(&self, path: &str, attr: &str, cx: &Context<Self>) -> Option<(String, String)> {
        let editor = self.editor()?;
        let doc = editor.read(cx).doc();
        let el = resolve(doc, path)?;
        doc.ancestors(el).find_map(|a| {
            let v = doc.attr_value(a, attr)?.into_owned();
            Some((v, format!("from every {}", every_noun(doc.name(a).unwrap_or("")))))
        })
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
        // Numbers and durations take a short box, the same everywhere.
        let compact = crate::validate::is_compact(kind, field_name) && options(kind, ids).is_none();
        let key = format!("{path}@{field_name}");
        let about = spec.map(|f| f.about).unwrap_or("");
        let (p, a) = (path.to_string(), field_name.to_string());
        let group = SharedString::from(format!("f-{key}"));
        // Nested forms narrow their labels by their indent: values all start on one line.
        let label_w = (self.field_label_w - self.field_indent).max(72.);
        let name_el = theme::field_label(theme::sentence(field_name), label_w)
            .id(SharedString::from(format!("label-{key}")))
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
            // Unset switches show what the element gets: a parent's setting (PGM passes those down), else PGM's default.
            (Kind::Bool, _) => {
                let inherited = if value.is_none() { self.inherited_from(&p, &a, cx) } else { None };
                let on = value.or(inherited.as_ref().map(|(v, _)| v.as_str())).map_or(bool_default(field_name), |v| v.trim() == "true");
                let switch = self.attr_switch(&p, &a, on, cx);
                match inherited {
                    Some((_, from)) => div()
                        .id(SharedString::from(format!("inh-{key}")))
                        .opacity(0.6)
                        .child(switch)
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(format!("Set {from} · flip it to set it here").into())).into())
                        .into_any_element(),
                    None => switch.into_any_element(),
                }
            }
            (Kind::Material, _) => {
                let (p2, a2) = (p.clone(), a.clone());
                self.material_field(key.clone(), value.unwrap_or(""), window, cx, move |this, m, cx| this.set_module_attr(&p2, &a2, &m, cx))
            }
            (Kind::Materials, _) => self.materials_field(&key, &p, &a, value.unwrap_or(""), window, cx),
            (Kind::Choice(c), _) if c.len() <= 5 => div()
                .flex()
                .p(px(2.))
                .gap(px(2.))
                .rounded(px(theme::R))
                .bg(color(theme::RAISED))
                .border_1()
                .border_color(color(theme::HAIRLINE_STRONG))
                .children(c.iter().map(|&o| {
                    let (p, a) = (p.clone(), a.clone());
                    chip(SharedString::from(format!("{key}={o}")), o, value.map(str::trim) == Some(o)).on_click(cx.listener(move |this, _, _, cx| this.set_module_attr(&p, &a, o, cx)))
                }))
                .into_any_element(),
            (_, Some(opts)) => self.render_picker(&key, &p, &a, kind, value, opts, cx),
            _ => {
                let placeholder = if compact { kind_hint(kind).to_string() } else if about.is_empty() { kind_hint(kind).to_string() } else { about.to_string() };
                let (p2, a2) = (p.clone(), a.clone());
                let inp = self.module_input(key.clone(), value.unwrap_or(""), mono_field(kind, field_name), &placeholder, window, cx, move |this, text, cx| this.set_module_attr(&p2, &a2, &text, cx));
                checked(&inp, crate::validate::for_field(kind, field_name), cx);
                inp.into_any_element()
            }
        };
        let removable = value.is_some();
        // An unset switch has nothing to remove or cancel: it's just at its default.
        let bare_switch = value.is_none() && kind == Kind::Bool && !self.module_pending.contains(&key);
        let always_shown = value.is_none() && !self.module_pending.contains(&key) && self.element_name(path, cx).is_some_and(|n| schema::shown_unset(&n, field_name));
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
        // Every control keeps its action right beside it: remove when set (or
        // cancel while being added); an unset switch says what it falls back to.
        let action: AnyElement = if always_shown {
            // Nothing to remove yet; the slot keeps the control as wide as its neighbours.
            div().size(px(28.)).flex_none().into_any_element()
        } else if bare_switch {
            let note = self.inherited_from(&p, &a, cx).map(|(_, from)| from).unwrap_or_else(|| "default".into());
            div().opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).text_size(px(12.)).text_color(color(theme::INK_3)).child(note).into_any_element()
        } else {
            div().opacity(if removable { 0. } else { 1. }).group_hover(group.clone(), |s| s.opacity(1.)).child(remove).into_any_element()
        };
        // Full-width controls fill the column; short ones (switches, numbers) keep their size.
        let fill = kind != Kind::Bool && !compact;
        let control = if fill { div().flex_1().min_w(px(0.)).child(widget) } else if compact { div().w(px(theme::NUM_W)).flex_none().child(widget) } else { div().flex_none().child(widget) };
        div()
            .id(SharedString::from(format!("field-{key}")))
            .group(group)
            .relative()
            .flex()
            .items_start()
            .gap(px(theme::S3))
            .min_h(px(theme::CONTROL_H + 4.))
            .child(name_el)
            .child(div().flex_1().min_w(px(0.)).min_h(px(theme::CONTROL_H + 4.)).flex().items_center().gap(px(theme::S2)).child(control).child(action))
            .when(pulse, |d| d.child(div().absolute().left(px(-12.)).top(px(15.)).size(px(6.)).child(motion::pulse_ring(SharedString::from(format!("pulse-{key}-{}", self.seq)), color(theme::ACCENT), 6.))))
            .into_any_element()
    }

    /// The fields of an element: those set, those being added, its text and a menu for the rest.
    pub(crate) fn render_fields(&mut self, row: &Row, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let parent = row.parent.as_deref();
        // One fixed order, the schema's, set or not: flipping a switch or
        // removing a setting never moves a row. Every on/off setting shows (at
        // its default when unset), as do fields being added. Rows are grouped by
        // what they are: what names it, what it holds, then its switches.
        let fields: &'static [Field] = schema::element(parent, &row.name).map(|e| e.fields).or_else(|| schema::module(&row.name).map(|_| schema::module_fields(&row.name))).unwrap_or(&[]);
        let mut groups: [Vec<AnyElement>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let group_of = |name: &str, kind: Kind| if matches!(name, "id" | "name") { 0 } else if kind == Kind::Bool { 2 } else { 1 };
        for f in fields {
            let g = group_of(f.name, f.kind);
            match row.attrs.iter().find(|(n, _)| n == f.name) {
                Some((name, value)) => groups[g].push(self.render_field(&row.path, name, Some(value), Some(f), ids, window, cx)),
                None if f.kind == Kind::Bool || schema::shown_unset(&row.name, f.name) || self.module_pending.contains(&format!("{}@{}", row.path, f.name)) => {
                    groups[g].push(self.render_field(&row.path, f.name, None, Some(f), ids, window, cx));
                }
                None => {}
            }
        }
        // Attributes the schema doesn't know, as they're written.
        for (name, value) in row.attrs.iter().filter(|(n, _)| !fields.iter().any(|f| f.name == n)) {
            let spec = schema::field(parent, &row.name, name);
            let g = group_of(name, spec.map(|f| f.kind).unwrap_or(Kind::Text));
            groups[g].push(self.render_field(&row.path, name, Some(value), spec, ids, window, cx));
        }
        if let Some((text, kind)) = &row.text {
            let key = format!("{}#text", row.path);
            let p = row.path.clone();
            let compact = crate::validate::is_compact(*kind, "");
            let widget: AnyElement = match options(*kind, ids) {
                _ if toggle_values(*kind).is_some() => {
                    let vals = toggle_values(*kind).unwrap_or(("on", "off"));
                    div().flex().child(self.text_switch(&row.path, text.trim() == vals.0, vals, cx)).into_any_element()
                }
                Some(opts) => self.render_picker(&key, &row.path, "#text", *kind, Some(text), opts, cx),
                None if *kind == Kind::Material => {
                    let p = p.clone();
                    self.material_field(key.clone(), text, window, cx, move |this, m, cx| this.set_module_text(&p, &m, cx))
                }
                None => {
                    let inp = self.module_input(key.clone(), text, mono_field(*kind, ""), kind_hint(*kind), window, cx, move |this, t, cx| this.set_module_text(&p, &t, cx));
                    checked(&inp, crate::validate::for_field(*kind, ""), cx);
                    inp.into_any_element()
                }
            };
            let control = if compact { div().w(px(theme::NUM_W)).child(widget) } else { div().flex_1().min_w(px(0.)).child(widget) };
            groups[1].push(theme::labelled("Value", (self.field_label_w - self.field_indent).max(72.), control).into_any_element());
        }
        let mut body = div().flex().flex_col().gap(px(theme::GROUP_GAP));
        for g in groups.into_iter().filter(|g| !g.is_empty()) {
            body = body.child(div().flex().flex_col().children(g));
        }
        let unset: Vec<&'static Field> = row.unset.iter().copied().filter(|f| f.kind != Kind::Bool && !schema::shown_unset(&row.name, f.name)).collect();
        // The pills sit in the value column, under the group they join.
        let label_w = (self.field_label_w - self.field_indent).max(72.);
        body.child(div().pl(px(label_w + theme::S3)).child(self.add_property_menu(&row.path, &unset, cx)))
    }

    /// A ledger of entries: column headings, a row each, and the row that adds more last.
    /// `children` are the entries shown (a kit shows only its non-items here);
    /// `names` are the elements its add row offers.
    pub(crate) fn render_ledger(&mut self, parent: &Row, children: &[&Row], names: &[&'static str], depth: usize, default_open: bool, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if children.is_empty() && names.is_empty() {
            return div().into_any_element();
        }
        let cols = columns(parent, children);
        let mut list = theme::ledger();
        let tabular = children.iter().any(|c| !is_inline(c));
        if tabular && !children.is_empty() {
            let what = names.first().and_then(|n| schema::element(Some(&parent.name), n)).map(|s| s.label).unwrap_or("Entry");
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme::S3))
                    .h(px(34.))
                    .px(px(theme::LEDGER_PAD))
                    .bg(color(theme::SURFACE))
                    .text_size(px(12.))
                    .text_color(color(theme::INK_3))
                    .child(div().w(px(theme::LEDGER_LEAD)).flex_none())
                    .child(div().w(gpui::relative(0.28)).flex_none().child(what))
                    .children(cols.iter().map(|c| div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().child(c.label.clone())))
                    .child(div().w(px(64.)).flex_none()),
            );
        }
        for (i, c) in children.iter().enumerate() {
            let row = self.render_row(c, &cols, &parent.attrs, depth, default_open, ids, window, cx);
            let row = if depth == 0 { motion::stagger(div().child(row), SharedString::from(format!("li-{}", c.path)), i).into_any_element() } else { row };
            list = list.child(div().when(tabular || i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE))).child(row));
        }
        if !names.is_empty() {
            list = list.child(self.add_row(&parent.path, &parent.name, names, !children.is_empty(), cx));
        }
        list.into_any_element()
    }

    /// The last row of a ledger: a dashed "+" and what can be added, side by side.
    fn add_row(&self, path: &str, parent_name: &str, names: &[&'static str], ruled: bool, cx: &mut Context<Self>) -> gpui::Div {
        let label_of = |n: &'static str| schema::element(Some(parent_name), n).map(|s| s.label).unwrap_or(n);
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(theme::S5))
            .min_h(px(theme::LEDGER_ROW_H))
            .px(px(theme::LEDGER_PAD))
            .bg(color(theme::BG))
            .when(ruled, |d| d.border_t_1().border_color(color(theme::HAIRLINE)));
        // A long list (every filter) is one button and a grouped menu, not a wall of names.
        if names.len() > 6 {
            return row.child(self.add_menu(path, parent_name, names, cx));
        }
        // Each "+" and its name are one button; with only one, the whole row is.
        if let [n] = names {
            let (n, p) = (*n, path.to_string());
            return row.child(theme::add_button(SharedString::from(format!("add-{path}-{n}")), label_of(n)).flex_1().on_click(cx.listener(move |this, _, _, cx| this.add_module_child(&p, n, cx))));
        }
        row.children(names.iter().map(|&n| {
            let p = path.to_string();
            theme::add_button(SharedString::from(format!("add-{path}-{n}")), label_of(n)).on_click(cx.listener(move |this, _, _, cx| this.add_module_child(&p, n, cx)))
        }))
    }

    /// Opens or closes a row. A closing row stays for its fold-away animation.
    pub(crate) fn toggle_row(&mut self, path: &str, was_open: bool, cx: &mut Context<Self>) {
        if !self.module_toggled.remove(path) {
            self.module_toggled.insert(path.to_string());
        }
        self.seq += 1;
        if was_open {
            // Hold the page at least down to the bottom of the view, so a row folding
            // away near the end doesn't pull everything up under the pointer.
            if self.mode == Mode::Meta {
                let bottom = f32::from(-self.meta_scroll.offset().y) + f32::from(self.meta_scroll.bounds().size.height);
                self.scroll_hold = Some(self.scroll_hold.unwrap_or(0.).max(bottom));
            }
            self.rows_closing.insert(path.to_string());
            let p = path.to_string();
            cx.spawn(async move |this, cx| {
                // A frame past the animation, so the body goes once it's fully folded.
                cx.background_executor().timer(std::time::Duration::from_millis(motion::EXIT_MS + 40)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.rows_closing.remove(&p) {
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.rows_closing.remove(path);
        }
        cx.notify();
    }

    /// A row's body, unfolding as it opens and folding away as it closes: its
    /// height eases between nothing and what it measured last time.
    pub(crate) fn fold(&self, path: &str, body: gpui::Div, closing: bool) -> AnyElement {
        use gpui::AnimationExt;
        let known = self.row_heights.borrow().get(path).copied();
        let heights = self.row_heights.clone();
        let key = path.to_string();
        // A hidden sizer: after layout it notes the body's real height.
        let sizer = gpui::canvas(move |b, _, _| {
            heights.borrow_mut().insert(key.clone(), f32::from(b.size.height));
        }, |_, _, _, _| {})
        .absolute()
        .inset_0();
        // The body keeps its own height and is clipped as the fold shrinks; it never
        // squeezes (which made its rows jump while closing).
        let inner = div().relative().flex_none().w_full().child(body).child(sizer);
        // Keyed only by the row and its direction, so the animation plays when the row
        // opens or closes and not again when something else on the page changes
        // (selecting a slot would otherwise refold the kit and lose the scroll).
        let id = SharedString::from(format!("fold-{path}-{closing}"));
        if closing {
            let h = known.unwrap_or(0.);
            div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(inner)
                .with_animation(id, gpui::Animation::new(std::time::Duration::from_millis(motion::EXIT_MS)).with_easing(motion::ease_in_out), move |d, t| d.h(px(h * (1. - t))).opacity(1. - t))
                .into_any_element()
        } else {
            // The first time, before it's been measured, a generous cap stands in.
            let h = known.unwrap_or(900.).max(1.);
            div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(inner)
                .with_animation(id, gpui::Animation::new(std::time::Duration::from_millis(motion::ENTER_MS)).with_easing(motion::ease_out), move |d, t| if t >= 1. { d } else { d.max_h(px(h * t)).opacity(motion::lerp(0.4, 1., t)) })
                .into_any_element()
        }
    }

    /// The ⋯ on a row, and the same menu on right-click: show in map.xml, duplicate, remove.
    pub(crate) fn row_menu(&self, path: &str, offset: usize, group: SharedString, cx: &mut Context<Self>) -> gpui::Div {
        self.row_menu_inner(path, offset, group, true, cx)
    }

    /// The row menu; without its ⋯ (`trigger` false) it opens only on right-click.
    fn row_menu_inner(&self, path: &str, offset: usize, group: SharedString, trigger_shown: bool, cx: &mut Context<Self>) -> gpui::Div {
        let key = format!("rowmenu-{path}");
        let open = self.module_popup.as_deref() == Some(key.as_str());
        let exiting = !open && self.popup_exit.as_deref() == Some(key.as_str());
        let k = key.clone();
        let trigger = theme::icon_button(SharedString::from(format!("more-{path}")), "m-more").tooltip(|_, cx| cx.new(|_| Tooltip("More".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_popup(&k, cx);
        }));
        let mut wrap = if trigger_shown {
            div().relative().flex().flex_none().when(!open, |d| d.opacity(0.).group_hover(group, |s| s.opacity(1.))).child(trigger)
        } else {
            let _ = (trigger, group);
            div().relative().flex().flex_none()
        };
        if open || exiting {
            let (p1, p2, p3) = (path.to_string(), path.to_string(), path.to_string());
            let list = menu()
                .w(px(220.))
                .child(crate::panels::outliner::menu_item(SharedString::from(format!("rm-xml-{path}")), "code", "Show in map.xml", false, cx.listener(move |this, _, w, cx| {
                    this.close_popup(cx);
                    if !this.xml_open {
                        this.xml_anim += 1;
                    }
                    this.xml_open = true;
                    this.reveal(offset, w, cx);
                    let _ = &p1;
                })))
                .child(crate::panels::outliner::menu_item(SharedString::from(format!("rm-dup-{path}")), "copy", "Duplicate", false, cx.listener(move |this, _, _, cx| {
                    this.close_popup(cx);
                    this.duplicate_module_element(&p2, cx);
                })))
                .child(crate::panels::outliner::menu_divider())
                .child(crate::panels::outliner::menu_item(SharedString::from(format!("rm-del-{path}")), "trash", "Remove", true, cx.listener(move |this, _, _, cx| {
                    this.close_popup(cx);
                    this.remove_module_element(&p3, cx);
                })))
                .when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            wrap = wrap.child(motion::dropdown(list, format!("{key}-{}", self.seq), open, 32.));
        }
        wrap
    }

    /// One entry in a ledger: its lead (team colour or wool), title and columns;
    /// a click opens its form in place.
    pub(crate) fn render_row(&mut self, row: &Row, cols: &[Col], shared: &[(String, String)], depth: usize, default_open: bool, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let group = SharedString::from(format!("row-g-{}", row.path));
        let menu_key = format!("rowmenu-{}", row.path);
        let right_click = {
            let k = menu_key.clone();
            cx.listener(move |this: &mut Workspace, _: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.module_popup = Some(k.clone());
                this.popup_exit = None;
                cx.notify();
            })
        };
        // An element that only holds a value (`<material>iron sword</material>`) is
        // edited in place: nothing to open.
        if let Some((text, kind)) = row.text.as_ref().filter(|_| is_inline(row)) {
            let key = format!("{}#text", row.path);
            let p = row.path.clone();
            let widget: AnyElement = match (toggle_values(*kind), options(*kind, ids)) {
                // An on/off value reads as its name and a switch: "Food goes down".
                (Some(vals), _) => div()
                    .flex()
                    .items_center()
                    .gap(px(theme::S3))
                    .child(div().w(gpui::relative(0.5)).flex_none().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(schema::element(row.parent.as_deref(), &row.name).map(|e| e.label).unwrap_or(row.label.as_str()).to_string()))
                    .child(self.text_switch(&p, text.trim() == vals.0, vals, cx))
                    .into_any_element(),
                (None, Some(opts)) => self.render_picker(&key, &p, "#text", *kind, Some(text.as_str()), opts, cx),
                (None, None) if *kind == Kind::Material => {
                    let p = p.clone();
                    self.material_field(key.clone(), text, window, cx, move |this, m, cx| this.set_module_text(&p, &m, cx))
                }
                (None, None) => self.module_input(key.clone(), text, !matches!(kind, Kind::Text | Kind::Material), kind_hint(*kind), window, cx, move |this, t, cx| this.set_module_text(&p, &t, cx)).into_any_element(),
            };
            return div()
                .id(SharedString::from(format!("inline-row-{}", row.path)))
                .group(group.clone())
                .flex()
                .items_center()
                .gap(px(theme::S3))
                .min_h(px(theme::LEDGER_ROW_H))
                .px(px(theme::LEDGER_PAD))
                .on_mouse_down(gpui::MouseButton::Right, right_click)
                .child(div().w(px(theme::LEDGER_LEAD)).flex_none())
                .child(div().flex_1().min_w(px(0.)).max_w(px(360.)).child(widget))
                .child(div().flex_1())
                // A list of single values (items not dropped, materials) keeps its
                // bin in view: removing one is the common edit, not a menu away.
                .when(toggle_values(*kind).is_none(), |d| d.child({
                    let p = row.path.clone();
                    theme::danger_icon_button(SharedString::from(format!("rm-inline-{}", row.path)), "trash")
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Remove (⌘Z undoes)".into())).into())
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_module_element(&p, cx)))
                }))
                .child(self.row_menu_inner(&row.path, row.offset, group, false, cx))
                .into_any_element();
        }
        let open = default_open != self.module_toggled.contains(&row.path);
        let path = row.path.clone();
        let lead: AnyElement = match row.swatch {
            Some(c) => div().size(px(12.)).rounded(px(3.)).bg(rgb3(c, 1.)).into_any_element(),
            None => div().into_any_element(),
        };
        let value_cell = |c: &Col| -> AnyElement {
            let own = row.attrs.iter().find(|(n, _)| *n == c.attr).map(|(_, v)| v.trim().to_string());
            let from_shared = own.is_none().then(|| shared.iter().find(|(n, _)| *n == c.attr).map(|(_, v)| v.trim().to_string())).flatten();
            let cell = div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis();
            match (own, from_shared) {
                (Some(v), _) => cell.font_family(theme::MONO).text_size(px(12.)).child(cell_text(&v)).into_any_element(),
                (None, Some(v)) => cell
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(color(theme::INK_3))
                    .child(icon("link", 13.).text_color(color(theme::INK_3)))
                    .child(div().font_family(theme::MONO).text_size(px(12.)).overflow_hidden().text_ellipsis().child(cell_text(&v)))
                    .into_any_element(),
                (None, None) => cell.text_color(color(theme::INK_3)).child("—").into_any_element(),
            }
        };
        let cells: Vec<AnyElement> = cols.iter().map(value_cell).collect();
        let header = div()
            .id(SharedString::from(format!("row-{}", row.path)))
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(theme::S3))
            .h(px(theme::LEDGER_ROW_H))
            .px(px(theme::LEDGER_PAD))
            .cursor_pointer()
            .when(open, |d| d.bg(color(theme::SURFACE)))
            .when(!open, |d| d.hover(|s| s.bg(color(theme::SURFACE))))
            .on_mouse_down(gpui::MouseButton::Right, right_click)
            // Drag a row onto a sibling to reorder them (spawns, kits, teams…).
            .on_drag(RowDrag { path: row.path.clone(), label: row.label.clone() }, |d, _, _, cx| {
                let t = d.label.clone();
                cx.new(|_| RowChip(t))
            })
            .drag_over::<RowDrag>({
                let parent = parent_path(&row.path).to_string();
                move |s, d, _, _| if parent_path(&d.path) == parent { s.bg(color(theme::ACCENT_FILL)) } else { s }
            })
            .on_drop(cx.listener({
                let to = row.path.clone();
                move |this, d: &RowDrag, _, cx| this.move_module_row(&d.path, &to, cx)
            }))
            .child(div().absolute().left(px(1.)).top(px(16.)).opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).child(icon("grip", 12.).text_color(color(theme::INK_3))))
            .child(div().w(px(theme::LEDGER_LEAD)).flex_none().flex().justify_center().child(lead))
            .child(
                div()
                    .when(!cols.is_empty(), |d| d.w(gpui::relative(0.28)).flex_none())
                    .when(cols.is_empty(), |d| d.flex_none().max_w(px(360.)))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight::MEDIUM)
                    .child(row.label.clone()),
            )
            .children(cells)
            // With no columns, the summary says what it is.
            .when(cols.is_empty(), |d| d.child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(color(theme::INK_3)).child(row.summary.clone())))
            .child(self.row_menu(&row.path, row.offset, group, cx))
            .child(div().w(px(28.)).flex_none().flex().justify_center().child(motion::chevron(SharedString::from(format!("chev-{}-{open}", row.path)), open, color(theme::INK_3))))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_row(&path, open, cx)));
        let mut out = div().flex().flex_col().child(header);
        let closing = !open && self.rows_closing.contains(&row.path);
        if open || closing {
            // The form lines its labels up with the row's title, and its values
            // with the page's one value line (see render_field).
            // A kit's inventory needs the room, so its body starts at the row's edge.
            let inset = if row.name == "kit" { theme::LEDGER_PAD + 1. } else { theme::LEDGER_PAD + theme::LEDGER_LEAD + theme::S3 + 1. };
            let mut body = div().flex().flex_col().gap(px(theme::GROUP_GAP)).bg(color(theme::SURFACE)).pl(px(inset)).pr(px(theme::LEDGER_PAD)).pt(px(theme::S1)).pb(px(theme::S4));
            self.field_indent += inset;
            if row.name == "kit" {
                body = body.child(self.render_fields(row, ids, window, cx)).child(self.render_kit(row, ids, window, cx));
            } else {
                if !(row.attrs.is_empty() && row.text.is_none() && row.unset.is_empty()) {
                    body = body.child(self.render_fields(row, ids, window, cx));
                }
                if !row.children.is_empty() || !row.addable.is_empty() {
                    let kids: Vec<&Row> = row.children.iter().collect();
                    let child_default = kids.len() == 1;
                    body = body.child(self.render_ledger(row, &kids, row.addable, depth + 1, child_default, ids, window, cx));
                }
            }
            self.field_indent -= inset;
            out = out.child(self.fold(&row.path, body, closing));
        }
        out.into_any_element()
    }

    /// "+ Add" with a menu of what can go here, in groups when they're filters.
    fn add_menu(&self, path: &str, parent_name: &str, names: &[&'static str], cx: &mut Context<Self>) -> gpui::Div {
        let key = format!("add-menu-{path}");
        let open = self.module_popup.as_deref() == Some(key.as_str());
        let exiting = !open && self.popup_exit.as_deref() == Some(key.as_str());
        let groups: Vec<(&str, Vec<&'static str>)> = if names.iter().all(|n| schema::FILTERS.contains(n)) {
            schema::FILTER_GROUPS.iter().map(|(g, list)| (*g, list.iter().copied().filter(|n| names.contains(n)).collect::<Vec<_>>())).filter(|(_, l)| !l.is_empty()).collect()
        } else {
            vec![("", names.to_vec())]
        };
        let what = if names.iter().all(|n| schema::FILTERS.contains(n)) { "Filter" } else { "Add…" };
        let k = key.clone();
        let trigger = theme::add_button(SharedString::from(key.clone()), what).when(open, |d| d.text_color(color(theme::INK))).on_click(cx.listener(move |this, _, _, cx| this.toggle_popup(&k, cx)));
        let mut wrap = div().relative().flex().child(trigger);
        if open || exiting {
            let mut list = div().id(SharedString::from(format!("{key}-list"))).flex().flex_col().max_h(px(380.)).overflow_y_scroll().track_scroll(&self.menu_scroll).py(px(4.));
            let mut n = 0usize;
            for (g, items) in groups {
                if !g.is_empty() {
                    list = list.child(div().px(px(theme::S3)).pt(px(if n == 0 { 4. } else { 10. })).pb(px(2.)).text_size(px(11.)).text_color(color(theme::INK_3)).child(g));
                }
                for name in items {
                    let label = schema::element(Some(parent_name), name).map(|s| s.label).unwrap_or(name);
                    let p = path.to_string();
                    list = list.child(
                        div()
                            .id((SharedString::from(format!("{key}-item")), n))
                            .flex()
                            .items_center()
                            .gap(px(theme::S2))
                            .h(px(28.))
                            .px(px(theme::S3))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .child(div().flex_1().child(label))
                            .child(theme::mono(name).text_size(px(11.)).text_color(color(theme::INK_3)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_popup(cx);
                                this.add_module_child(&p, name, cx);
                            })),
                    );
                    n += 1;
                }
            }
            let menu = menu().w(px(280.)).child(list).when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            wrap = wrap.child(motion::dropdown(menu, format!("{key}-{}", self.seq), open, 32.));
        }
        div().flex().child(wrap)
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
        let title = SharedString::from(title);
        let about = SharedString::from(spec.map(|s| s.about).unwrap_or("No description of this module yet; its elements are still editable."));
        // The module's icon in a tinted tile, its title and what it does.
        let tile = div().size(px(40.)).flex_none().rounded(px(8.)).bg(color(theme::ACCENT_FILL)).flex().items_center().justify_center().child(icon(crate::icons::module_icon(tag), 22.).text_color(color(theme::ACCENT)));
        let mut head = div()
            .flex()
            .items_start()
            .gap(px(14.))
            .child(tile)
            .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(4.)).child(theme::h1(title.clone())).child(div().max_w(px(600.)).text_color(color(theme::INK_2)).child(about)));
        if tag == "regions" {
            head = head.child(theme::button("to-regions", "Draw in 3D").on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Regions, w, cx))));
        }
        let head = head
            .child(self.module_more_menu(tag, cx))
            // Room for the map.xml toggle in the corner.
            .child(div().w(px(36.)).flex_none());
        let mut col = div().flex().flex_col().gap(px(theme::S6)).child(head);
        if containers.is_empty() {
            return col.child(label("This module isn't in the map any more.")).into_any_element();
        }
        for c in &containers {
            let has_settings = !c.attrs.is_empty() || c.text.is_some() || !c.unset.is_empty();
            let entries = !c.addable.is_empty();
            if has_settings {
                // Settings here apply to every entry below that doesn't set its own.
                let shared = entries && schema::module(tag).is_some_and(|m| m.fields.len() < schema::module_fields(tag).len());
                let mut group = div().flex().flex_col().gap(px(theme::S3));
                if shared {
                    let noun = every_noun(tag);
                    group = group.child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(10.))
                            .child(theme::h2(format!("Every {noun}")))
                            .child(div().text_color(color(theme::INK_3)).child(format!("Each {noun} below takes these unless it sets its own."))),
                    );
                }
                group = group.child(div().py(px(theme::S3)).border_t_1().border_b_1().border_color(color(theme::HAIRLINE)).child(self.render_fields(c, &ids, window, cx)));
                col = col.child(group);
            }
            if entries {
                let kids: Vec<&Row> = c.children.iter().collect();
                let n = kids.len();
                let ledger = self.render_ledger(c, &kids, c.addable, 0, n == 1, &ids, window, cx);
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(theme::S3))
                        .child(div().flex().items_baseline().gap(px(10.)).child(theme::h2(title.clone())).when(n > 0, |d| d.child(div().font_family(theme::MONO).text_size(px(12.)).text_color(color(theme::INK_3)).child(n.to_string()))))
                        .child(ledger),
                );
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
    #[test]
    fn ledger_columns_skip_what_the_title_says() {
        let xml = "<map>\n<teams><team id=\"red\" color=\"red\">Red Team</team><team id=\"blue\" color=\"blue\">Blue Team</team></teams>\n<spawns kit=\"spawn-kit\">\n    <spawn team=\"red\" yaw=\"90\"><regions><point>0,0,0</point></regions></spawn>\n    <spawn team=\"blue\" yaw=\"-90\" kit=\"other\"/>\n</spawns>\n</map>";
        let doc = Document::parse(xml);
        let lines = pgm_xml::syntax::LineIndex::new(xml);
        let spawns = build_row(&doc, resolve(&doc, "1").unwrap(), &lines);
        // An unnamed spawn goes by its team's name.
        assert_eq!(spawns.children[0].label, "Red Team");
        let kids: Vec<&Row> = spawns.children.iter().collect();
        let cols: Vec<String> = columns(&spawns, &kids).into_iter().map(|c| c.attr).collect();
        // The team is the title; the shared kit shows as a column for every spawn.
        assert!(!cols.contains(&"team".to_string()), "{cols:?}");
        assert!(cols.contains(&"kit".to_string()) && cols.contains(&"yaw".to_string()), "{cols:?}");
        assert!(cols.len() <= 3);
    }

    #[test]
    fn unnamed_entries_go_by_what_they_hold() {
        let xml = "<map>\n<kill-rewards>\n    <kill-reward><item amount=\"1\" material=\"golden apple\"/><item amount=\"8\" material=\"arrow\"/></kill-reward>\n    <kill-reward kit=\"a\"/>\n    <kill-reward kit=\"b\"/>\n</kill-rewards>\n</map>";
        let doc = Document::parse(xml);
        let lines = pgm_xml::syntax::LineIndex::new(xml);
        let rewards = build_row(&doc, resolve(&doc, "0").unwrap(), &lines);
        let labels: Vec<&str> = rewards.children.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, vec!["golden apple × 1, arrow × 8", "Kill reward 2", "Kill reward 3"]);
    }

    #[test]
    fn every_entry_has_a_name() {
        assert_eq!(every_noun("spawns"), "spawn");
        assert_eq!(every_noun("kill-rewards"), "kill reward");
        assert_eq!(every_noun("control-points"), "control point");
        assert_eq!(every_noun("classes"), "class");
        assert_eq!(every_noun("hills"), "control point");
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

/// A module row being dragged to a new place among its siblings.
#[derive(Clone)]
pub struct RowDrag {
    pub path: String,
    label: String,
}

struct RowChip(String);

impl Render for RowChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(theme::S2))
            .h(px(32.))
            .px(px(theme::S3))
            .rounded(px(theme::R))
            .bg(color(theme::RAISED_2))
            .border_1()
            .border_color(color(theme::HAIRLINE_STRONG))
            .shadow_lg()
            .text_color(color(theme::INK))
            .font_weight(FontWeight::MEDIUM)
            .child(icon("grip", 12.).text_color(color(theme::INK_3)))
            .child(self.0.clone())
    }
}

/// `7.2` → `7`; `7` → ``.
pub(crate) fn parent_path(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(p, _)| p)
}

impl Workspace {
    /// Moves the row at `from` to where `to` is, among the same parent's children.
    pub fn move_module_row(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        if from == to || parent_path(from) != parent_path(to) {
            return;
        }
        let index = |p: &str| p.rsplit('.').next().and_then(|i| i.parse::<usize>().ok()).unwrap_or(0);
        let after = index(from) < index(to);
        let (f, t) = (from.to_string(), to.to_string());
        self.edit_doc(cx, |doc| match (resolve(doc, &f), resolve(doc, &t)) {
            (Some(a), Some(b)) => regions::move_element(doc, a, b, after),
            _ => Vec::new(),
        });
        // Open rows follow their element to its new path.
        self.module_toggled.clear();
        self.seq += 1;
        cx.notify();
    }
}

