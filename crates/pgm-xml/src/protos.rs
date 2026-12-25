//! PGM proto versions: what each one changed, what a map uses that its proto
//! doesn't support yet, and a guided upgrade to the latest proto.
//!
//! The versions and their meaning follow PGM's `MapProtos.java` and the code
//! that checks them (wool locations, objective modes, team references, …).

use std::ops::Range;

use crate::edit::{remove_attr, set_attr};
use crate::pgm::{FeatureIndex, Namespace};
use crate::{Document, NodeId, TextEdit, apply_edits};

/// A proto version, such as (1, 4, 2).
pub type Proto = (u32, u32, u32);

/// The newest proto PGM reads; new maps start here.
pub const LATEST: Proto = (1, 5, 1);
/// What a map without a `proto` attribute is read as.
pub const LEGACY: Proto = (1, 0, 0);

/// "1.4" or "1.4.2" as a version.
pub fn parse(s: &str) -> Option<Proto> {
    let mut parts = s.trim().split('.').map(|p| p.trim().parse::<u32>());
    let major = parts.next()?.ok()?;
    let minor = parts.next().unwrap_or(Ok(0)).ok()?;
    let patch = parts.next().unwrap_or(Ok(0)).ok()?;
    parts.next().is_none().then_some((major, minor, patch))
}

pub fn format((a, b, c): Proto) -> String {
    format!("{a}.{b}.{c}")
}

/// A map's proto, from `<map proto="…">`.
pub fn of(doc: &Document) -> Proto {
    doc.root_element().and_then(|r| doc.attr_value(r, "proto")).and_then(|p| parse(&p)).unwrap_or(LEGACY)
}

/// A proto that changed how maps are read.
pub struct Change {
    pub version: Proto,
    pub title: &'static str,
}

/// Every proto that changed the syntax, oldest first.
pub const CHANGES: &[Change] = &[
    Change { version: (1, 3, 1), title: "Region edges fixed (they were one block off)" },
    Change { version: (1, 3, 2), title: "Objective modes" },
    Change { version: (1, 3, 3), title: "Overlapping regions: the inner one wins" },
    Change { version: (1, 3, 4), title: "Wools need a location" },
    Change { version: (1, 3, 5), title: "Filters know who owns TNT" },
    Change { version: (1, 3, 6), title: "Regions given by attribute; scores start at zero" },
    Change { version: (1, 4, 0), title: "Ids everywhere; time limit and title move to the root; objectives required" },
    Change { version: (1, 4, 2), title: "Dynamic filters" },
    Change { version: (1, 5, 0), title: "Built-in ids; actions revamp" },
    Change { version: (1, 5, 1), title: "More built-in ids; flag posts inside composite posts" },
];

/// Ids PGM defines itself, and the proto they arrived in.
pub fn built_in_since(ns: Namespace, id: &str) -> Option<Proto> {
    match ns {
        Namespace::Region | Namespace::Filter => match id {
            "always" | "never" | "everywhere" | "nowhere" => Some((1, 4, 0)),
            "observing" | "participating" | "alive" | "dead" | "match-idle" | "match-starting" | "match-running" | "match-finished" | "match-started" | "void"
            | "crouching" | "walking" | "sprinting" | "grounded" | "flying" | "can-fly" => Some((1, 5, 0)),
            "gliding" | "riptiding" => Some((1, 5, 1)),
            _ => None,
        },
        _ => None,
    }
}

/// Built-in variables (referenced by `var`), and the proto they arrived in.
pub fn built_in_variable_since(id: &str) -> Option<Proto> {
    match id {
        "lives" | "score" | "timelimit" | "maxbuildheight" => Some((1, 5, 0)),
        _ if id.starts_with("player.") => Some((1, 5, 0)),
        "worldtime" => Some((1, 5, 1)),
        _ => None,
    }
}

/// Before 1.4.0, filters, regions and kits were named with `name` (not `id`),
/// teams were found by their display name, and two filters were built in.
const LEGACY_FILTERS: &[&str] = &[
    "allow-all", "deny-all", "allow-players", "deny-players", "allow-blocks", "deny-blocks", "allow-world", "deny-world", "allow-spawns",
    "deny-spawns", "allow-entities", "deny-entities", "allow-mobs", "deny-mobs",
];

/// A filter, region or kit element, whose `name` was its id before 1.4.0.
fn names_a_feature(doc: &Document, e: NodeId) -> bool {
    doc.name(e).is_some_and(|n| n == "kit" || crate::pgm::REGION_ELEMENTS.contains(&n) || crate::pgm::FILTER_ELEMENTS.contains(&n))
}

/// The teams of a map: id (or, for old maps without one, an id made from the
/// name) and display name.
fn teams(doc: &Document) -> Vec<(NodeId, Option<String>, String)> {
    doc.elements()
        .filter(|&e| doc.name(e) == Some("team") && doc.ancestors(e).any(|a| doc.name(a) == Some("teams")))
        .map(|e| (e, doc.attr_value(e, "id").map(|v| v.into_owned()), doc.simple_text(e).map(|t| t.trim().to_string()).unwrap_or_default()))
        .collect()
}

/// An id made from a team's name: "Dark Red" → "dark-red".
fn slug(name: &str) -> String {
    name.trim().to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")
}

/// Whether an old (pre-1.4.0) map defines `id` its own way: by `name`, by a
/// team's display name, or as a built-in legacy filter.
pub fn defined_the_old_way(doc: &Document, ns: Namespace, id: &str) -> bool {
    if of(doc) >= (1, 4, 0) {
        return false;
    }
    match ns {
        Namespace::Team => teams(doc).iter().any(|(_, _, name)| name.eq_ignore_ascii_case(id)),
        Namespace::Filter | Namespace::Region | Namespace::Kit => {
            (ns == Namespace::Filter && LEGACY_FILTERS.contains(&id)) || doc.elements().any(|e| names_a_feature(doc, e) && doc.attr_value(e, "name").as_deref() == Some(id))
        }
        _ => false,
    }
}

/// Whether a reference names something PGM defines itself in this proto.
pub fn is_built_in(ns: Namespace, id: &str, proto: Proto) -> bool {
    built_in_since(ns, id).is_some_and(|since| proto >= since)
}

/// Something the map uses that its proto doesn't support yet.
#[derive(Debug, Clone, PartialEq)]
pub struct TooNew {
    pub range: Range<usize>,
    pub message: String,
    pub needs: Proto,
}

const GOALS: &[&str] = &["wool", "destroyable", "core", "control-point", "hill", "flag"];

fn name_range(doc: &Document, e: NodeId) -> Range<usize> {
    let start = doc.node(e).range.start;
    start..start + 1 + doc.name(e).map_or(0, str::len)
}

/// What the map uses that needs a newer proto than it declares.
pub fn too_new(doc: &Document, index: &FeatureIndex) -> Vec<TooNew> {
    let proto = of(doc);
    let mut out = Vec::new();
    let mut need = |range: Range<usize>, needs: Proto, message: String| {
        if proto < needs {
            out.push(TooNew { range, message, needs });
        }
    };
    for r in &index.references {
        if index.resolve(r.ns, &r.id).is_some() {
            continue;
        }
        if let Some(since) = built_in_since(r.ns, &r.id) {
            need(r.range.clone(), since, format!("`{}` is built in from proto {}", r.id, format(since)));
        }
    }
    for e in doc.elements() {
        match doc.name(e) {
            Some("modes") => need(name_range(doc, e), (1, 3, 2), "objective modes are read from proto 1.3.2".into()),
            Some("dynamic") if doc.attr(e, "trigger").is_some() => {
                need(name_range(doc, e), (1, 4, 2), "`trigger` is read from proto 1.4.2; older maps use `filter` as the trigger".into())
            }
            Some("core") if doc.attr(e, "region").is_some() => need(name_range(doc, e), (1, 3, 6), "a core's `region` attribute is read from proto 1.3.6".into()),
            Some("box") if doc.attr(e, "region").is_some() && doc.ancestors(e).any(|a| doc.name(a) == Some("score")) => {
                need(name_range(doc, e), (1, 3, 6), "a score box's `region` attribute is read from proto 1.3.6".into())
            }
            _ => {}
        }
        // Formulas such as `deny(void)` go through the filter parser maps get from 1.4.0.
        if let Some(data) = doc.node(e).element.as_ref() {
            for a in &data.attrs {
                let named = matches!(crate::pgm::attr_namespace(doc.slice(a.name.clone())), Some((Namespace::Filter, _)));
                if let (true, Some(v)) = (named, a.value.clone()) {
                    if doc.slice(v.clone()).contains('(') {
                        need(v, (1, 4, 0), "filter formulas such as `not(…)` are read from proto 1.4.0".into());
                    }
                }
            }
        }
        if let Some(var) = doc.attr_value(e, "var") {
            if index.definitions.iter().all(|d| d.id != *var) {
                if let Some(since) = built_in_variable_since(&var) {
                    need(name_range(doc, e), since, format!("the `{var}` variable is built in from proto {}", format(since)));
                }
            }
        }
    }
    out
}

// --- Upgrading -----------------------------------------------------------

/// One change on the way to the latest proto, as it applies to this map.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub version: Proto,
    pub title: &'static str,
    /// What the upgrade changed by itself.
    pub fixed: Vec<String>,
    /// What still needs a look by hand.
    pub check: Vec<String>,
}

/// The upgrade from the map's proto to the latest: each change on the way,
/// what was fixed, what to check, and the new text (with `proto` set).
#[derive(Debug, Clone, PartialEq)]
pub struct Upgrade {
    pub from: Proto,
    pub steps: Vec<Step>,
    pub text: String,
}

/// Removes an element, with its line when it stands on one of its own.
fn remove_element(doc: &Document, e: NodeId) -> TextEdit {
    let end = doc.root_element().map_or(0, |r| doc.node(r).range.end).max(doc.node(e).range.end);
    let text = doc.slice(0..end);
    let r = doc.node(e).range.clone();
    let line_start = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
    let alone_before = text[line_start..r.start].trim().is_empty();
    let rest = &text[r.end..];
    let line_end = rest.find('\n').map(|i| r.end + i + 1);
    match (alone_before, line_end) {
        (true, Some(end)) if text[r.end..end].trim().is_empty() => TextEdit::replace(line_start..end, ""),
        _ => TextEdit::replace(r, ""),
    }
}

fn goal_label(doc: &Document, e: NodeId) -> String {
    let kind = doc.name(e).unwrap_or("objective");
    match doc.attr_value(e, "id").or_else(|| doc.attr_value(e, "name")).or_else(|| doc.attr_value(e, "color")) {
        Some(n) => format!("{kind} `{n}`"),
        None => kind.to_string(),
    }
}

/// One step's work on the document as it stands: edits, and notes.
type Work = (Vec<TextEdit>, Vec<String>, Vec<String>);

fn step_work(version: Proto, doc: &Document) -> Work {
    let (mut edits, mut fixed, mut check) = (Vec::new(), Vec::new(), Vec::new());
    let has = |tag: &str| doc.elements().any(|e| doc.name(e) == Some(tag));
    match version {
        (1, 3, 1) => {
            if has("cuboid") || has("rectangle") {
                check.push("Region edges moved by one block; check that cuboids still line up with the build.".into());
            }
        }
        (1, 3, 3) => {
            if doc.elements().filter(|&e| doc.name(e) == Some("apply")).count() > 1 {
                check.push("Where apply rules overlap, the inner region's rule now wins; check that the right one applies.".into());
            }
        }
        (1, 3, 4) => {
            for e in doc.elements().filter(|&e| doc.name(e) == Some("wool") && doc.attr(e, "location").is_none()) {
                check.push(format!("{} needs a `location`, where the wool is found.", goal_label(doc, e)));
            }
        }
        (1, 3, 6) => {
            for e in doc.elements().filter(|&e| doc.name(e) == Some("core") && doc.attr(e, "region").is_none()) {
                check.push(format!("{}: give its region by id in a `region` attribute instead of inside it.", goal_label(doc, e)));
            }
            let boxes = doc.elements().filter(|&e| doc.name(e) == Some("box") && doc.attr(e, "region").is_none() && doc.ancestors(e).any(|a| doc.name(a) == Some("score"))).count();
            if boxes > 0 {
                check.push(format!("{}: give each region by id in a `region` attribute instead of inside it.", count(boxes, "A score box", "Score boxes").replacen("1 ", "", 1)));
            }
            if has("playable") {
                check.push("`<playable>` is no longer read; use an apply rule instead.".into());
            }
            // Kills and deaths scored a point each (unless it's king of the hill); from
            // 1.3.6 they score nothing unless the map says so. Say so, to keep the scoring.
            let root = doc.root_element();
            if let Some(score) = root.and_then(|r| doc.child_elements(r).find(|&c| doc.name(c) == Some("score"))) {
                let child = |tag: &str| doc.child_elements(score).any(|c| doc.name(c) == Some(tag));
                if !child("king") {
                    let missing: Vec<&str> = ["kills", "deaths"].into_iter().filter(|t| !child(t)).collect();
                    for t in &missing {
                        if let Some(edit) = crate::edit::append_child(doc, score, &format!("<{t}>1</{t}>")) {
                            edits.push(edit);
                        }
                    }
                    if !missing.is_empty() {
                        fixed.push(format!("Kept {} worth a point, as they were before 1.3.6.", missing.join(" and ")));
                    }
                }
            }
        }
        (1, 4, 0) => {
            let root = doc.root_element();
            let top = |tag: &str| root.and_then(|r| doc.child_elements(r).find(|&c| doc.name(c) == Some(tag)));
            // <time> inside <score> or <blitz> moves to the root.
            let mut moved_time = false;
            for holder in ["score", "blitz"] {
                let Some(h) = top(holder) else { continue };
                for t in doc.child_elements(h).filter(|&c| doc.name(c) == Some("time")) {
                    let value = doc.simple_text(t).map(|s| s.trim().to_string()).unwrap_or_default();
                    edits.push(remove_element(doc, t));
                    if top("time").is_none() && !moved_time && !value.is_empty() {
                        edits.push(insert_root(doc, &format!("<time>{value}</time>")));
                        moved_time = true;
                    }
                    fixed.push(format!("Moved the time limit out of `<{holder}>` to a root `<time>`."));
                }
            }
            // <title> inside <blitz> becomes <game>.
            if let Some(b) = top("blitz") {
                for t in doc.child_elements(b).filter(|&c| doc.name(c) == Some("title")) {
                    let value = doc.simple_text(t).map(|s| s.trim().to_string()).unwrap_or_default();
                    edits.push(remove_element(doc, t));
                    if top("game").is_none() && !value.is_empty() {
                        edits.push(insert_root(doc, &format!("<game>{value}</game>")));
                    }
                    fixed.push("Moved the blitz `<title>` to a root `<game>`.".into());
                }
            }
            // Objectives become required. With a score module they weren't, so keep that.
            if has("score") {
                let goals: Vec<NodeId> = doc.elements().filter(|&e| is_goal(doc, e) && doc.attr(e, "required").is_none()).collect();
                for &g in &goals {
                    if let Some(edit) = set_attr(doc, g, "required", "false") {
                        edits.push(edit);
                    }
                }
                if !goals.is_empty() {
                    fixed.push(format!("Marked {} as not required, as they were with a score module.", count(goals.len(), "objective", "objectives")));
                }
            }
            // Teams are referenced by id, no longer by name. Old teams without an id get one.
            let index = FeatureIndex::build(doc);
            let mut given = 0;
            let teams: Vec<(String, String)> = teams(doc)
                .into_iter()
                .map(|(e, id, name)| {
                    let id = id.unwrap_or_else(|| {
                        let made = slug(&name);
                        if let Some(edit) = set_attr(doc, e, "id", &made) {
                            edits.push(edit);
                            given += 1;
                        }
                        made
                    });
                    (id, name)
                })
                .collect();
            if given > 0 {
                fixed.push(if given == 1 { "Gave 1 team an id made from its name.".to_string() } else { format!("Gave {given} teams ids made from their names.") });
            }
            let mut renamed = 0;
            for r in index.references.iter().filter(|r| r.ns == Namespace::Team && !teams.iter().any(|(id, _)| *id == r.id)) {
                if let Some((id, _)) = teams.iter().find(|(_, name)| name.eq_ignore_ascii_case(&r.id)) {
                    edits.push(TextEdit::replace(r.range.clone(), id));
                    renamed += 1;
                }
            }
            if renamed > 0 {
                fixed.push(format!("Changed {} from team names to team ids.", count(renamed, "team reference", "team references")));
            }
            // Filters, regions and kits named with `name` are now named with `id`.
            // A reference to an old built-in filter (`<filter name="deny-all"/>`) is
            // renamed when there's a new one, and listed when there isn't.
            let named: Vec<NodeId> = doc.elements().filter(|&e| names_a_feature(doc, e) && doc.attr(e, "id").is_none() && doc.attr(e, "name").is_some()).collect();
            let mut no_new = std::collections::BTreeSet::new();
            let (mut builtins, mut renamed_names) = (0, 0);
            for &e in &named {
                let Some(attr) = doc.attr(e, "name") else { continue };
                let value = doc.attr_value(e, "name").unwrap_or_default();
                let reference = doc.name(e) == Some("filter") && doc.child_elements(e).next().is_none() && doc.attr(e, "parents").is_none();
                if reference && LEGACY_FILTERS.contains(&value.as_ref()) {
                    match value.as_ref() {
                        "allow-all" | "deny-all" => {
                            edits.push(TextEdit::replace(attr.name.clone(), "id"));
                            if let Some(v) = attr.value.clone() {
                                edits.push(TextEdit::replace(v, if value == "allow-all" { "always" } else { "never" }));
                            }
                            builtins += 1;
                        }
                        other => {
                            no_new.insert(other.to_string());
                        }
                    }
                    continue;
                }
                edits.push(TextEdit::replace(attr.name.clone(), "id"));
                renamed_names += 1;
            }
            if renamed_names > 0 {
                fixed.push(format!("Changed `name` to `id` on {}.", count(renamed_names, "filter, region or kit", "filters, regions and kits")));
            }
            // References in attributes (`block="deny-players"`) to old built-ins with no new name.
            for r in index.references.iter().filter(|r| r.ns == Namespace::Filter && index.definition(r.ns, &r.id).is_none()) {
                if LEGACY_FILTERS.contains(&r.id.as_str()) && !matches!(r.id.as_str(), "allow-all" | "deny-all") {
                    no_new.insert(r.id.clone());
                }
            }
            for old in &no_new {
                check.push(format!("`{old}` was built in before 1.4.0 and has no new name; write it out as a filter."));
            }
            // The old built-in filters have new names.
            for r in index.references.iter().filter(|r| r.ns == Namespace::Filter && index.definition(r.ns, &r.id).is_none()) {
                let new = match r.id.as_str() {
                    "allow-all" => "always",
                    "deny-all" => "never",
                    _ => continue,
                };
                edits.push(TextEdit::replace(r.range.clone(), new));
                builtins += 1;
            }
            if builtins > 0 {
                fixed.push(format!("Renamed `allow-all` and `deny-all` to `always` and `never` ({}).", count(builtins, "use", "uses")));
            }
            for e in doc.elements().filter(|&e| doc.name(e) == Some("filter") && doc.attr(e, "parents").is_some()) {
                let name = doc.attr_value(e, "name").or_else(|| doc.attr_value(e, "id")).map(|n| format!(" `{n}`")).unwrap_or_default();
                check.push(format!("The filter{name} uses `parents`, an old form; write it with `<all>`, `<any>` or `<not>`."));
            }
            // Regions and filters now share ids.
            let regions: Vec<&str> = index.definitions.iter().filter(|d| d.ns == Namespace::Region).map(|d| d.id.as_str()).collect();
            for d in index.definitions.iter().filter(|d| d.ns == Namespace::Filter && regions.contains(&d.id.as_str())) {
                check.push(format!("`{}` names both a region and a filter; rename one.", d.id));
            }
        }
        (1, 4, 2) => {
            for e in doc.elements().filter(|&e| doc.name(e) == Some("dynamic") && doc.attr(e, "trigger").is_none() && doc.attr(e, "filter").is_some()) {
                let value = doc.attr_value(e, "filter").map(|v| v.into_owned()).unwrap_or_default();
                // `filter` was the trigger; from 1.4.2 it's an extra condition.
                if let (Some(add), Some(remove)) = (set_attr(doc, e, "trigger", &value), remove_attr(doc, e, "filter")) {
                    edits.push(add);
                    edits.push(remove);
                    fixed.push(format!("Renamed `filter` to `trigger` on a dynamic structure (`{value}`)."));
                }
            }
        }
        (1, 5, 0) | (1, 5, 1) => {
            let index = FeatureIndex::build(doc);
            for d in &index.definitions {
                if built_in_since(d.ns, &d.id) == Some(version) {
                    check.push(format!("`{}` is now a built-in id; rename yours.", d.id));
                }
            }
            if version == (1, 5, 0) && has("actions") {
                check.push("Actions and scopes changed; check that the map's actions still do what they should.".into());
            }
        }
        _ => {}
    }
    (edits, fixed, check)
}

/// An objective in its module (`<wools><wool>`, `<cores><core>`, …), not a
/// filter of the same name elsewhere.
fn is_goal(doc: &Document, e: NodeId) -> bool {
    let holders: &[&str] = match doc.name(e) {
        Some(n) if !GOALS.contains(&n) => return false,
        Some("wool") => &["wools"],
        Some("destroyable") => &["destroyables"],
        Some("core") => &["cores"],
        Some("control-point") | Some("hill") => &["control-points", "king"],
        Some("flag") => &["flags"],
        _ => return false,
    };
    doc.ancestors(e).any(|a| doc.name(a).is_some_and(|n| holders.contains(&n)))
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Adds an element at the end of the root.
fn insert_root(doc: &Document, xml: &str) -> TextEdit {
    let root = doc.root_element().expect("a map has a root");
    crate::edit::append_child(doc, root, xml).unwrap_or_else(|| TextEdit::replace(doc.node(root).range.end..doc.node(root).range.end, ""))
}

/// Works out the upgrade from the map's proto to the latest, applying every
/// fix it can. Steps that don't touch this map are left out.
pub fn upgrade(text: &str) -> Upgrade {
    let mut text = text.to_string();
    let from = of(&Document::parse(&text));
    let mut steps = Vec::new();
    for change in CHANGES.iter().filter(|c| c.version > from) {
        let doc = Document::parse(&text);
        let (edits, fixed, check) = step_work(change.version, &doc);
        if !edits.is_empty() {
            text = apply_edits(&text, &edits);
        }
        if !fixed.is_empty() || !check.is_empty() {
            steps.push(Step { version: change.version, title: change.title, fixed, check });
        }
    }
    if from < LATEST {
        let doc = Document::parse(&text);
        if let Some(edit) = doc.root_element().and_then(|r| set_attr(&doc, r, "proto", &format(LATEST))) {
            text = apply_edits(&text, &[edit]);
        }
    }
    Upgrade { from, steps, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse() {
        assert_eq!(parse("1.4"), Some((1, 4, 0)));
        assert_eq!(parse("1.5.1"), Some((1, 5, 1)));
        assert_eq!(parse("1.x"), None);
        assert_eq!(of(&Document::parse("<map><name>A</name></map>")), LEGACY);
    }

    #[test]
    fn built_ins_need_their_proto() {
        let src = "<map proto=\"1.4.2\">\n<regions>\n    <apply enter=\"alive\" region=\"everywhere\"/>\n</regions>\n</map>\n";
        let doc = Document::parse(src);
        let found = too_new(&doc, &FeatureIndex::build(&doc));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].needs, (1, 5, 0));
        assert_eq!(&src[found[0].range.clone()], "alive");
        // On 1.5.1 nothing is too new.
        let doc = Document::parse(&src.replace("1.4.2", "1.5.1"));
        assert!(too_new(&doc, &FeatureIndex::build(&doc)).is_empty());
        assert!(is_built_in(Namespace::Filter, "alive", (1, 5, 0)) && !is_built_in(Namespace::Filter, "alive", (1, 4, 2)));
    }

    #[test]
    fn modes_and_triggers_are_too_new_for_old_maps() {
        let src = "<map proto=\"1.3.0\">\n<modes>\n    <mode after=\"10m\" material=\"gold block\"/>\n</modes>\n<structures>\n    <dynamic structure=\"s\" trigger=\"t\"/>\n</structures>\n</map>\n";
        let doc = Document::parse(src);
        let found = too_new(&doc, &FeatureIndex::build(&doc));
        let needs: Vec<Proto> = found.iter().map(|f| f.needs).collect();
        assert_eq!(needs, [(1, 3, 2), (1, 4, 2)]);

        let formula = |proto: &str| {
            let src = format!("<map proto=\"{proto}\">\n<regions>\n    <apply enter=\"not(spawn)\" region=\"r\"/>\n</regions>\n</map>\n");
            let doc = Document::parse(&src);
            too_new(&doc, &FeatureIndex::build(&doc)).iter().map(|f| f.needs).collect::<Vec<_>>()
        };
        assert_eq!(formula("1.3.6"), [(1, 4, 0)]);
        assert!(formula("1.4.0").is_empty());
    }

    const OLD: &str = "<map proto=\"1.3.0\">\n    <name>Old</name>\n    <teams>\n        <team id=\"red-team\" color=\"red\">Red</team>\n    </teams>\n    <score>\n        <limit>50</limit>\n        <time>10m</time>\n    </score>\n    <blitz>\n        <title>Old Blitz</title>\n    </blitz>\n    <wools>\n        <wool team=\"Red\" color=\"blue\" monument=\"m\"/>\n    </wools>\n    <structures>\n        <dynamic structure=\"bridge\" filter=\"open\"/>\n    </structures>\n</map>\n";

    #[test]
    fn upgrading_fixes_what_it_can_and_lists_the_rest() {
        let up = upgrade(OLD);
        assert_eq!(up.from, (1, 3, 0));
        let doc = Document::parse(&up.text);
        assert!(!doc.has_errors(), "{}", up.text);
        assert_eq!(of(&doc), LATEST);
        let root = doc.root_element().unwrap();
        let top = |tag: &str| doc.child_elements(root).find(|&c| doc.name(c) == Some(tag));
        // The time limit moved to the root, the title became <game>.
        assert_eq!(doc.simple_text(top("time").unwrap()).as_deref(), Some("10m"));
        assert_eq!(doc.simple_text(top("game").unwrap()).as_deref(), Some("Old Blitz"));
        assert!(doc.child_elements(top("score").unwrap()).all(|c| doc.name(c) != Some("time")));
        // The wool keeps not being required, and names its team by id.
        let wool = doc.elements().find(|&e| doc.name(e) == Some("wool")).unwrap();
        assert_eq!(doc.attr_value(wool, "required").as_deref(), Some("false"));
        assert_eq!(doc.attr_value(wool, "team").as_deref(), Some("red-team"));
        // Kills and deaths still score a point each.
        let score = top("score").unwrap();
        let points = |tag: &str| doc.child_elements(score).find(|&c| doc.name(c) == Some(tag)).and_then(|c| doc.simple_text(c)).map(|t| t.into_owned());
        assert_eq!((points("kills").as_deref(), points("deaths").as_deref()), (Some("1"), Some("1")), "{}", up.text);
        // The dynamic structure's filter became its trigger.
        let dynamic = doc.elements().find(|&e| doc.name(e) == Some("dynamic")).unwrap();
        assert_eq!(doc.attr_value(dynamic, "trigger").as_deref(), Some("open"));
        assert!(doc.attr(dynamic, "filter").is_none());
        // What can't be fixed is listed: the wool's missing location.
        let checks: Vec<&String> = up.steps.iter().flat_map(|s| &s.check).collect();
        assert!(checks.iter().any(|c| c.contains("needs a `location`")), "{checks:?}");
        // Upgrading again does nothing more.
        let again = upgrade(&up.text);
        assert_eq!(again.text, up.text);
        assert!(again.steps.is_empty());
    }

    const LEGACY_MAP: &str = "<map proto=\"1.3.0\">\n<teams>\n    <team color=\"gold\">Orange</team>\n    <team color=\"dark red\">Dark Red</team>\n</teams>\n<filters>\n    <filter name=\"no-tnt\">\n        <deny><block>TNT</block></deny>\n    </filter>\n</filters>\n<regions>\n    <rectangle name=\"main-area\" min=\"-50,-32\" max=\"51,33\"/>\n    <apply block=\"deny-all\">\n        <region name=\"main-area\"/>\n    </apply>\n    <apply block=\"no-tnt\" region=\"main-area\"/>\n</regions>\n<kits>\n    <kit name=\"spawn\"><item slot=\"0\">stone sword</item></kit>\n</kits>\n<spawns>\n    <spawn team=\"orange\" kit=\"spawn\"><point>0,64,0</point></spawn>\n    <spawn team=\"Dark Red\" kit=\"spawn\"><point>0,64,9</point></spawn>\n</spawns>\n</map>\n";

    #[test]
    fn old_maps_name_things_their_own_way() {
        let doc = Document::parse(LEGACY_MAP);
        for (ns, id) in [(Namespace::Filter, "no-tnt"), (Namespace::Filter, "deny-all"), (Namespace::Region, "main-area"), (Namespace::Kit, "spawn"), (Namespace::Team, "orange")] {
            assert!(defined_the_old_way(&doc, ns, id), "{id}");
        }
        assert!(!defined_the_old_way(&doc, Namespace::Kit, "missing"));
        // Upgrading gives everything an id and points every reference at it.
        let up = upgrade(LEGACY_MAP);
        let doc = Document::parse(&up.text);
        let index = FeatureIndex::build(&doc);
        let unresolved: Vec<&str> = index.unresolved(false).iter().map(|r| r.id.as_str()).collect();
        assert!(unresolved.is_empty(), "{unresolved:?}\n{}", up.text);
        assert!(up.text.contains("<team color=\"gold\" id=\"orange\">Orange</team>"), "{}", up.text);
        assert!(up.text.contains("team=\"dark-red\""), "{}", up.text);
        assert!(up.text.contains("<filter id=\"no-tnt\">") && up.text.contains("<kit id=\"spawn\">") && up.text.contains("block=\"never\""), "{}", up.text);
        assert!(!defined_the_old_way(&doc, Namespace::Kit, "spawn"));
        // An old built-in with no new name is listed, not guessed at.
        let up = upgrade(&LEGACY_MAP.replace("block=\"no-tnt\"", "block=\"deny-players\""));
        assert!(up.steps.iter().flat_map(|s| &s.check).any(|c| c.contains("`deny-players`")), "{:?}", up.steps);
    }

    #[test]
    fn removing_an_element_takes_its_line() {
        let src = "<a>\n    <b/>\n    <c/>\n</a>\n";
        let doc = Document::parse(src);
        let b = doc.elements().find(|&e| doc.name(e) == Some("b")).unwrap();
        assert_eq!(apply_edits(src, &[remove_element(&doc, b)]), "<a>\n    <c/>\n</a>\n");
    }
}
