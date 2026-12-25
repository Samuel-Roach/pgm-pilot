//! PGM meaning on top of the syntax tree: which elements define ids, where
//! those ids are referenced, renaming an id everywhere, and quick filters.
//!
//! The reference rules come from a survey of 793 published PGM maps; see
//! `docs/requirements.md`. They are a first pass and will grow with the
//! full module model.

use std::collections::HashMap;
use std::ops::Range;

use crate::edit::{TextEdit, append_child};
use crate::syntax::{Document, NodeId, NodeKind};

/// The kind of thing an id names. Ids only clash within one namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Namespace {
    Region,
    Filter,
    Team,
    Kit,
    Objective,
    /// A monument mode (`<mode id="gold-mode">`), picked by cores and monuments.
    Mode,
    Other,
}

impl Namespace {
    pub fn label(self) -> &'static str {
        match self {
            Namespace::Region => "region",
            Namespace::Filter => "filter",
            Namespace::Team => "team",
            Namespace::Kit => "kit",
            Namespace::Objective => "objective",
            Namespace::Mode => "mode",
            Namespace::Other => "feature",
        }
    }
}

pub(crate) const REGION_ELEMENTS: &[&str] = &[
    "cuboid", "cylinder", "sphere", "rectangle", "circle", "block", "point", "half", "above", "below", "union",
    "intersect", "negative", "complement", "translate", "mirror", "everywhere", "nowhere", "region",
];

pub(crate) const FILTER_ELEMENTS: &[&str] = &[
    "all", "any", "not", "one", "allow", "deny", "material", "carrying", "holding", "wearing", "objective",
    "kill-streak", "random", "time", "cause", "class", "void", "flying", "crouching", "sprinting", "walking",
    "can-fly", "effect", "filter", "same-team", "attacker", "victim", "spawn", "structural-load", "variable",
    "score", "players", "after", "pulse", "match-phase", "match-started", "match-running", "match-finished",
    "participating", "observing", "alive", "dead", "grounded", "gliding", "riptiding", "lives", "completed",
    "captured", "touched", "flag-carried", "flag-dropped", "flag-returned", "flag-captured", "carrying-flag",
    "rank", "countdown", "offset", "blocks", "entity", "mob", "relation", "player", "always", "never",
];

/// Attributes whose value is an id (or a comma-separated list of ids).
pub(crate) fn attr_namespace(attr: &str) -> Option<(Namespace, bool)> {
    use Namespace::*;
    Some(match attr {
        // Keep in step with the forms: a test checks every reference field is here.
        "region" | "spawn-region" | "player-region" | "capture" | "progress" | "indicator" | "destination" | "captured" | "monument" => (Region, false),
        "filter" | "enter" | "leave" | "block" | "block-place" | "block-break" | "block-physics" | "use" | "trigger"
        | "renew-filter" | "player-filter" | "capture-filter" | "replace-filter" | "shuffle-filter" | "build-filter"
        | "pickup-filter" | "visual-materials" | "forward" | "reverse" | "transit" | "when" => (Filter, false),
        "team" | "owner" => (Team, false),
        "kit" | "lend-kit" => (Kit, false),
        "parents" => (Kit, true),
        "modes" => (Mode, true),
        _ => return None,
    })
}

/// The namespace of an id defined by `el`, from the module it sits in, else from its name.
fn definition_namespace(doc: &Document, el: NodeId) -> Namespace {
    for anc in doc.ancestors(el) {
        match doc.name(anc) {
            Some("regions") => return Namespace::Region,
            Some("filters") => return Namespace::Filter,
            Some("teams") => return Namespace::Team,
            Some("kits") => return Namespace::Kit,
            Some("modes") => return Namespace::Mode,
            Some(
                "wools" | "destroyables" | "cores" | "flags" | "control-points" | "hills" | "payloads" | "monuments",
            ) => return Namespace::Objective,
            _ => {}
        }
    }
    let name = doc.name(el).unwrap_or("");
    if REGION_ELEMENTS.contains(&name) {
        Namespace::Region
    } else if FILTER_ELEMENTS.contains(&name) {
        Namespace::Filter
    } else if name == "kit" {
        Namespace::Kit
    } else if matches!(name, "wool" | "destroyable" | "core" | "flag" | "control-point" | "hill" | "payload") {
        Namespace::Objective
    } else {
        Namespace::Other
    }
}

/// `<region id="x"/>`, `<filter id="x"/>` and `<kit id="x"/>` with nothing else are references, not definitions.
fn reference_element(doc: &Document, el: NodeId) -> Option<Namespace> {
    let node = doc.node(el);
    let data = node.element.as_ref()?;
    // A spawn's `<region id="x" yaw="180"/>` still points at region x: the facing belongs to the spawn.
    let facing = |a: &crate::syntax::Attr| matches!(doc.slice(a.name.clone()), "id" | "yaw" | "pitch" | "angle" | "safe");
    let only_id = doc.attr(el, "id").is_some() && (data.attrs.len() == 1 || (doc.name(el) == Some("region") && data.attrs.iter().all(facing)));
    let empty = node.children.iter().all(|&c| doc.node(c).kind == NodeKind::Text && doc.slice(doc.node(c).range.clone()).trim().is_empty());
    if !(only_id && empty) {
        return None;
    }
    match doc.name(el)? {
        "region" => Some(Namespace::Region),
        "filter" => Some(Namespace::Filter),
        // An empty `<kit id="x"/>` directly inside `<kits>` defines an empty kit.
        "kit" if node.parent.and_then(|p| doc.name(p)) != Some("kits") => Some(Namespace::Kit),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Definition {
    pub ns: Namespace,
    pub id: String,
    pub element: NodeId,
    /// The `id` attribute's value range.
    pub range: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct Reference {
    pub ns: Namespace,
    pub id: String,
    pub element: NodeId,
    /// Exactly the characters of the id, so a rename replaces only those.
    pub range: Range<usize>,
}

/// Every id defined and referenced in a document.
#[derive(Debug, Default)]
pub struct FeatureIndex {
    pub definitions: Vec<Definition>,
    pub references: Vec<Reference>,
}

impl FeatureIndex {
    pub fn build(doc: &Document) -> Self {
        let mut index = FeatureIndex::default();
        for el in doc.elements() {
            let name = doc.name(el).unwrap_or("");
            let data = doc.node(el).element.as_ref().unwrap();
            let in_teams = doc.ancestors(el).any(|a| doc.name(a) == Some("teams"));

            if let Some(attr) = doc.attr(el, "id").and_then(|a| a.value.clone()) {
                let id = doc.slice(attr.clone()).to_string();
                match reference_element(doc, el) {
                    Some(ns) => index.references.push(Reference { ns, id, element: el, range: attr }),
                    None => index.definitions.push(Definition { ns: definition_namespace(doc, el), id, element: el, range: attr }),
                }
            }

            for a in &data.attrs {
                let attr_name = doc.slice(a.name.clone());
                let Some(value) = a.value.clone() else { continue };
                // `<team>` inside `<teams>` uses `id`, and its `team` attribute does not occur; elsewhere `team=` is a reference.
                let Some((mut ns, list)) = attr_namespace(attr_name) else { continue };
                // An old map's `<filter parents="…">` lists filters, not kits.
                if attr_name == "parents" && name == "filter" {
                    ns = Namespace::Filter;
                }
                // `region=` on an element inside <regions> defining a region is still a reference, which is what we want.
                let raw = doc.slice(value.clone());
                if list {
                    let mut offset = value.start;
                    // Kits list parents with commas; modes are listed with spaces.
                    for part in raw.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
                        let trimmed = part.trim();
                        if !trimmed.is_empty() {
                            let lead = part.len() - part.trim_start().len();
                            let start = offset + lead;
                            index.references.push(Reference { ns, id: trimmed.to_string(), element: el, range: start..start + trimmed.len() });
                        }
                        offset += part.len() + 1;
                    }
                } else if ns == Namespace::Filter {
                    for (id, range) in filter_names(raw, value.start) {
                        index.references.push(Reference { ns, id, element: el, range });
                    }
                } else if !raw.trim().is_empty() && !raw.contains(['{', '$']) {
                    index.references.push(Reference { ns, id: raw.to_string(), element: el, range: value });
                }
            }

            // Text references: `<team>red</team>` in filters, `<objective>red-wool</objective>`.
            let text_ns = match name {
                "team" if !in_teams => Some(Namespace::Team),
                "objective" => Some(Namespace::Objective),
                _ => None,
            };
            if let (Some(ns), Some(content)) = (text_ns, doc.content_range(el)) {
                if doc.node(el).children.iter().all(|&c| doc.node(c).kind == NodeKind::Text) {
                    let raw = doc.slice(content.clone());
                    let lead = raw.len() - raw.trim_start().len();
                    let id = raw.trim();
                    if !id.is_empty() {
                        let start = content.start + lead;
                        index.references.push(Reference { ns, id: id.to_string(), element: el, range: start..start + id.len() });
                    }
                }
            }
        }
        index
    }

    pub fn definition(&self, ns: Namespace, id: &str) -> Option<&Definition> {
        self.definitions.iter().find(|d| d.ns == ns && d.id == id)
    }

    pub fn references_to(&self, ns: Namespace, id: &str) -> impl Iterator<Item = &Reference> {
        let id = id.to_string();
        self.references.iter().filter(move |r| r.ns == ns && r.id == id)
    }

    /// References whose id has no definition. With includes, regions, kits and
    /// filters may be defined in an included file, so only teams are checked.
    /// Objective ids are not checked yet: PGM gives some objectives default ids.
    pub fn unresolved(&self, has_includes: bool) -> Vec<&Reference> {
        self.references
            .iter()
            .filter(|r| match r.ns {
                Namespace::Region => !has_includes && !BUILT_IN_REGIONS.contains(&r.id.as_str()),
                Namespace::Team => true,
                Namespace::Filter => !has_includes && !BUILT_IN_FILTERS.contains(&r.id.as_str()),
                Namespace::Kit => !has_includes,
                _ => false,
            })
            .filter(|r| self.resolve(r.ns, &r.id).is_none())
            .collect()
    }

    /// What a reference points at. From proto 1.4.0 ids share one space and
    /// regions and teams are filters too, so `filter="red-team"` and
    /// `deny(spawn)` name a team and a region.
    pub fn resolve(&self, ns: Namespace, id: &str) -> Option<&Definition> {
        self.definition(ns, id).or_else(|| match ns {
            Namespace::Filter => self.definition(Namespace::Region, id).or_else(|| self.definition(Namespace::Team, id)),
            _ => None,
        })
    }

    /// Every reference that resolves to the definition `ns`/`id`, including
    /// filter references that reach a region or team.
    pub fn uses_of(&self, ns: Namespace, id: &str) -> Vec<&Reference> {
        let as_filter = matches!(ns, Namespace::Region | Namespace::Team) && self.definition(Namespace::Filter, id).is_none();
        self.references.iter().filter(|r| r.id == id && (r.ns == ns || (as_filter && r.ns == Namespace::Filter))).collect()
    }

    /// Ids defined more than once in the same namespace.
    pub fn duplicates(&self) -> Vec<(&Definition, &Definition)> {
        let mut seen: HashMap<(Namespace, &str), &Definition> = HashMap::new();
        let mut dups = Vec::new();
        for d in &self.definitions {
            if let Some(first) = seen.insert((d.ns, d.id.as_str()), d) {
                dups.push((first, d));
            }
        }
        dups
    }
}

/// Whether two elements sit in different `<if>`/`<unless>` branches, so a map
/// can define the same id in each (one per variant) without a clash.
pub fn in_separate_branches(doc: &Document, a: NodeId, b: NodeId) -> bool {
    let branch = |e: NodeId| doc.ancestors(e).find(|&x| matches!(doc.name(x), Some("if" | "unless")));
    let (x, y) = (branch(a), branch(b));
    (x.is_some() || y.is_some()) && x != y
}

#[derive(Debug, PartialEq, Eq)]
pub enum RenameError {
    NotFound,
    InvalidId,
    AlreadyExists,
}

/// Whether `id` can be used as a new id. Published maps use ids such as
/// `wyh:teams/red` and `blue spawn point`, so almost anything goes; we only
/// refuse what would break the XML or a comma-separated id list.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && !id.contains(['"', '\'', '<', '>', '&', ','])
}

/// Renames an id and every reference to it, as one set of edits.
pub fn rename(doc: &Document, ns: Namespace, old: &str, new: &str) -> Result<Vec<TextEdit>, RenameError> {
    if !is_valid_id(new) {
        return Err(RenameError::InvalidId);
    }
    let index = FeatureIndex::build(doc);
    let def = index.definition(ns, old).ok_or(RenameError::NotFound)?;
    if old != new && index.definition(ns, new).is_some() {
        return Err(RenameError::AlreadyExists);
    }
    let mut edits = vec![TextEdit::replace(def.range.clone(), new)];
    edits.extend(index.uses_of(ns, old).into_iter().map(|r| TextEdit::replace(r.range.clone(), new)));
    Ok(edits)
}

/// A filter PGM Pilot can add in one click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickFilter {
    pub id: String,
    pub xml: String,
    pub description: String,
}

/// The standard "only this team" filter for every team that does not have one yet:
/// `<team id="only-red">red</team>`, the form used by 867 filters across published maps.
pub fn team_only_filters(doc: &Document) -> Vec<QuickFilter> {
    let index = FeatureIndex::build(doc);
    let has_team_filter = |team: &str| {
        index.references_to(Namespace::Team, team).any(|r| {
            doc.name(r.element) == Some("team") && doc.attr(r.element, "id").is_some() && doc.node(r.element).element.as_ref().unwrap().attrs.len() == 1
        })
    };
    index
        .definitions
        .iter()
        .filter(|d| d.ns == Namespace::Team && !has_team_filter(&d.id))
        .map(|d| {
            let mut id = format!("only-{}", d.id.trim_end_matches("-team"));
            if index.definition(Namespace::Filter, &id).is_some() {
                id = format!("only-{}", d.id);
            }
            QuickFilter {
                xml: format!("<team id=\"{id}\">{}</team>", d.id),
                description: format!("Players on team {}", d.id),
                id,
            }
        })
        .collect()
}

/// Edits that insert quick filters into `<filters>`, creating it if needed.
pub fn insert_filters(doc: &Document, filters: &[QuickFilter]) -> Option<TextEdit> {
    if filters.is_empty() {
        return None;
    }
    let root = doc.root_element()?;
    let snippet: String = filters.iter().map(|f| format!("{}\n", f.xml)).collect();
    match doc.child_elements(root).find(|&c| doc.name(c) == Some("filters")) {
        Some(existing) => append_child(doc, existing, snippet.trim_end()),
        None => {
            let wrapped = format!("<filters>\n{}</filters>", snippet.lines().map(|l| format!("    {l}\n")).collect::<String>());
            append_child(doc, root, &wrapped)
        }
    }
}

/// One line of the outline panel.
#[derive(Debug, Clone)]
pub struct OutlineItem {
    pub element: NodeId,
    pub depth: usize,
    pub label: String,
}

const OUTLINE_CONTAINERS: &[&str] = &[
    "teams", "regions", "filters", "kits", "spawns", "wools", "destroyables", "cores", "flags", "control-points",
    "hills", "apply", "score", "time", "broadcasts", "renewables", "portals", "actions", "variables", "structures",
];

/// A two-level outline: `<map>`'s children, and the ids defined inside module containers.
pub fn outline(doc: &Document) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    let Some(root) = doc.root_element() else { return items };
    for child in doc.child_elements(root) {
        let name = doc.name(child).unwrap_or("?");
        let kids: Vec<NodeId> = doc.child_elements(child).collect();
        let label = if OUTLINE_CONTAINERS.contains(&name) && !kids.is_empty() {
            format!("{name} · {}", kids.len())
        } else if let Some(text) = doc.simple_text(child).filter(|t| !t.trim().is_empty() && t.len() < 40) {
            format!("{name}: {}", text.trim())
        } else {
            name.to_string()
        };
        items.push(OutlineItem { element: child, depth: 0, label });
        if OUTLINE_CONTAINERS.contains(&name) {
            for k in kids {
                let kname = doc.name(k).unwrap_or("?");
                let label = match doc.attr_value(k, "id").or_else(|| doc.attr_value(k, "team")) {
                    Some(id) => format!("{kname} {id}"),
                    None => kname.to_string(),
                };
                items.push(OutlineItem { element: k, depth: 1, label });
            }
        }
    }
    items
}

/// The filter ids a filter attribute names, with their ranges, given the
/// value and where it starts. PGM reads a plain id, a formula such as
/// `all(a, not(b))` (functions all, any, one, not, allow, deny; names may be
/// quoted), or a variable test such as `score=5..`, which names no filter.
pub fn filter_names(raw: &str, start: usize) -> Vec<(String, Range<usize>)> {
    if raw.trim().is_empty() || raw.contains(['{', '$']) {
        return Vec::new();
    }
    if !raw.contains('(') {
        return if raw.contains('=') { Vec::new() } else { vec![(raw.to_string(), start..start + raw.len())] };
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b')' | b',' => i += 1,
            c if c.is_ascii_whitespace() => i += 1,
            q @ (b'"' | b'\'') => {
                // A quoted name runs to the matching quote; a backslash escapes the next character.
                let open = i + 1;
                let mut j = open;
                while j < bytes.len() && bytes[j] != q {
                    j += if bytes[j] == b'\\' { 2 } else { 1 };
                }
                let end = j.min(bytes.len());
                let after = (end + 1).min(bytes.len());
                if !followed_by_paren(bytes, after) {
                    let name = raw[open..end].replace("\\\"", "\"").replace("\\'", "'").replace("\\\\", "\\");
                    if !name.is_empty() && !name.contains('=') {
                        out.push((name, start + open..start + end));
                    }
                }
                i = after;
            }
            _ => {
                let begin = i;
                while i < bytes.len() && !matches!(bytes[i], b'(' | b')' | b',') && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let word = &raw[begin..i];
                // A word before `(` is a function name; a word with `=` tests a variable.
                if !followed_by_paren(bytes, i) && !word.contains('=') {
                    out.push((word.to_string(), start + begin..start + i));
                }
            }
        }
    }
    out
}

fn followed_by_paren(bytes: &[u8], mut i: usize) -> bool {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    bytes.get(i) == Some(&b'(')
}

/// Regions every map has without defining them.
pub const BUILT_IN_REGIONS: &[&str] = &["everywhere", "nowhere"];
/// Filters every map has without defining them.
pub const BUILT_IN_FILTERS: &[&str] = &["always", "never"];
