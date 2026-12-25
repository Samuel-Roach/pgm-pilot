//! Typed views of a map.xml for the UI: metadata, the shapes of regions,
//! and suggested filters. Everything here is recomputed from the tree after
//! each edit, and every change goes back as a [`TextEdit`].

use std::borrow::Cow;

use crate::edit::{TextEdit, append_child, indent_at, set_text};
use crate::pgm::{FeatureIndex, Namespace, QuickFilter, team_only_filters};
use crate::syntax::{Document, NodeId, escape_attr, escape_text};

// ---------------------------------------------------------------------------
// Metadata

#[derive(Debug, Clone, PartialEq)]
pub struct Author {
    pub element: NodeId,
    pub uuid: Option<String>,
    /// `<author>Name</author>` (old style) or the comment after the tag.
    pub name: Option<String>,
    pub contribution: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MapMeta {
    pub proto: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub objective: Option<String>,
    /// `<created>`, a date like `2023-01-31`.
    pub created: Option<String>,
    pub gamemodes: Vec<String>,
    pub authors: Vec<Author>,
    pub contributors: Vec<Author>,
}

fn child(doc: &Document, parent: NodeId, name: &str) -> Option<NodeId> {
    doc.child_elements(parent).find(|&c| doc.name(c) == Some(name))
}

fn text_of(doc: &Document, el: NodeId) -> Option<String> {
    doc.simple_text(el).map(|t| t.trim().to_string())
}

/// The comment right after an element on the same line: `<author uuid="…"/> <!-- Name -->`.
fn trailing_comment(doc: &Document, el: NodeId) -> Option<String> {
    let end = doc.node(el).range.end;
    let rest = &doc.text[end..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let line = line.trim_start();
    let body = line.strip_prefix("<!--")?;
    Some(body[..body.find("-->")?].trim().to_string()).filter(|s| !s.is_empty())
}

fn people(doc: &Document, list: Option<NodeId>) -> Vec<Author> {
    let Some(list) = list else { return Vec::new() };
    doc.child_elements(list)
        .filter(|&c| matches!(doc.name(c), Some("author" | "contributor")))
        .map(|c| Author {
            element: c,
            uuid: doc.attr_value(c, "uuid").map(Cow::into_owned),
            name: text_of(doc, c).filter(|t| !t.is_empty()).or_else(|| trailing_comment(doc, c)),
            contribution: doc.attr_value(c, "contribution").map(Cow::into_owned),
        })
        .collect()
}

pub fn meta(doc: &Document) -> MapMeta {
    let Some(root) = doc.root_element() else { return MapMeta::default() };
    let text = |n| child(doc, root, n).and_then(|e| text_of(doc, e));
    MapMeta {
        proto: doc.attr_value(root, "proto").map(Cow::into_owned),
        name: text("name"),
        version: text("version"),
        objective: text("objective"),
        created: text("created"),
        gamemodes: doc.child_elements(root).filter(|&c| doc.name(c) == Some("gamemode")).filter_map(|c| text_of(doc, c)).collect(),
        authors: people(doc, child(doc, root, "authors")),
        contributors: people(doc, child(doc, root, "contributors")),
    }
}

const HEADER_ORDER: &[&str] = &["name", "version", "objective", "gamemode", "created", "authors", "contributors"];

/// Inserts `snippet` as a new child of `<map>`, after the header elements that come before `tag`.
fn insert_in_header(doc: &Document, tag: &str, snippet: &str) -> Option<TextEdit> {
    let root = doc.root_element()?;
    let pos = HEADER_ORDER.iter().position(|t| *t == tag).unwrap_or(HEADER_ORDER.len());
    let before = &HEADER_ORDER[..pos];
    let anchor = doc.child_elements(root).filter(|&c| doc.name(c).is_some_and(|n| before.contains(&n))).last();
    match anchor {
        Some(a) => {
            let indent = indent_at(&doc.text, doc.node(a).range.start).to_string();
            let body: String = snippet.lines().enumerate().map(|(i, l)| if i == 0 { l.to_string() } else { format!("\n{indent}{l}") }).collect();
            Some(TextEdit::insert(doc.node(a).range.end, format!("\n{indent}{body}")))
        }
        None => {
            // First child of <map>.
            let start_tag_end = doc.node(root).element.as_ref()?.start_tag.end;
            let unit = crate::edit::indent_unit(doc);
            let first_child_indent = doc.child_elements(root).next().map(|c| indent_at(&doc.text, doc.node(c).range.start).to_string()).unwrap_or(unit);
            let body: String = snippet.lines().map(|l| format!("\n{first_child_indent}{l}")).collect();
            Some(TextEdit::insert(start_tag_end, body))
        }
    }
}

/// Sets `<name>`, `<version>` or `<objective>`, creating the element if needed.
pub fn set_header_text(doc: &Document, tag: &str, value: &str) -> Option<TextEdit> {
    let root = doc.root_element()?;
    match child(doc, root, tag) {
        Some(el) => set_text(doc, el, value),
        None => insert_in_header(doc, tag, &format!("<{tag}>{}</{tag}>", escape_text(value))),
    }
}

/// Sets the first `<gamemode>` (PGM allows several).
pub fn set_gamemode(doc: &Document, gamemode: &str) -> Option<TextEdit> {
    set_header_text(doc, "gamemode", gamemode)
}

/// Adds `<author uuid="…"/> <!-- name -->`, creating `<authors>` if needed.
pub fn add_author(doc: &Document, uuid: &str, name: &str) -> Option<TextEdit> {
    add_person(doc, false, Some(uuid), name, None)
}

/// Adds an author, or a contributor (with what they did), by UUID or else by
/// name, creating `<authors>` or `<contributors>` if needed.
pub fn add_person(doc: &Document, contributor: bool, uuid: Option<&str>, name: &str, contribution: Option<&str>) -> Option<TextEdit> {
    let root = doc.root_element()?;
    let (list, item) = if contributor { ("contributors", "contributor") } else { ("authors", "author") };
    let what = contribution.filter(|c| !c.trim().is_empty()).map(|c| format!(" contribution=\"{}\"", escape_attr(c))).unwrap_or_default();
    let line = match uuid {
        Some(u) => format!("<{item} uuid=\"{}\"{what}/> <!-- {} -->", escape_attr(u), name.replace("--", "-")),
        None => format!("<{item}{what}>{}</{item}>", escape_text(name)),
    };
    match child(doc, root, list) {
        Some(l) => append_child(doc, l, &line),
        None => {
            let unit = crate::edit::indent_unit(doc);
            insert_in_header(doc, list, &format!("<{list}>\n{unit}{line}\n</{list}>"))
        }
    }
}

/// Moves a person between `<authors>` and `<contributors>`.
pub fn move_person(doc: &Document, person: &Author, to_contributors: bool) -> Vec<TextEdit> {
    let name = person.name.clone().unwrap_or_default();
    let mut edits = vec![remove_person(doc, person.element)];
    edits.extend(add_person(doc, to_contributors, person.uuid.as_deref(), &name, person.contribution.as_deref()));
    edits
}

/// Removes an author or contributor element, its trailing comment and its line.
pub fn remove_person(doc: &Document, el: NodeId) -> TextEdit {
    let range = doc.node(el).range.clone();
    let line_start = doc.text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = doc.text[range.end..].find('\n').map_or(doc.text.len(), |i| range.end + i + 1);
    let before = &doc.text[line_start..range.start];
    let after = doc.text[range.end..line_end].trim();
    let after_is_comment_only = after.is_empty() || (after.starts_with("<!--") && after.ends_with("-->"));
    if before.trim().is_empty() && after_is_comment_only {
        TextEdit::replace(line_start..line_end, "")
    } else {
        TextEdit::replace(range, "")
    }
}

// ---------------------------------------------------------------------------
// Region shapes

/// A 3D point; unbounded coordinates (`oo`, `-oo`) are infinite.
pub type Vec3 = [f64; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Cuboid { min: Vec3, max: Vec3 },
    Rectangle { min: [f64; 2], max: [f64; 2] },
    Circle { center: [f64; 2], radius: f64 },
    Cylinder { base: Vec3, radius: f64, height: f64 },
    Sphere { origin: Vec3, radius: f64 },
    /// A single block (`<block>`), covering x..x+1.
    Block(Vec3),
    /// An exact position: `<point>`, a wool `location`, a flag `<post>`.
    Point(Vec3),
}

impl Shape {
    /// The shape's footprint seen from above: (min_x, min_z, max_x, max_z).
    pub fn footprint(&self) -> (f64, f64, f64, f64) {
        match *self {
            Shape::Cuboid { min, max } => (min[0].min(max[0]), min[2].min(max[2]), min[0].max(max[0]), min[2].max(max[2])),
            Shape::Rectangle { min, max } => (min[0].min(max[0]), min[1].min(max[1]), min[0].max(max[0]), min[1].max(max[1])),
            Shape::Circle { center: c, radius: r } => (c[0] - r, c[1] - r, c[0] + r, c[1] + r),
            Shape::Cylinder { base: b, radius: r, .. } => (b[0] - r, b[2] - r, b[0] + r, b[2] + r),
            Shape::Sphere { origin: o, radius: r } => (o[0] - r, o[2] - r, o[0] + r, o[2] + r),
            Shape::Block(p) => (p[0], p[2], p[0] + 1., p[2] + 1.),
            Shape::Point(p) => (p[0], p[2], p[0], p[2]),
        }
    }

    pub fn is_round(&self) -> bool {
        matches!(self, Shape::Circle { .. } | Shape::Cylinder { .. } | Shape::Sphere { .. })
    }

    pub fn contains_xz(&self, x: f64, z: f64) -> bool {
        match *self {
            Shape::Circle { center: c, radius: r } => (x - c[0]).powi(2) + (z - c[1]).powi(2) <= r * r,
            Shape::Cylinder { base: c, radius: r, .. } | Shape::Sphere { origin: c, radius: r } => (x - c[0]).powi(2) + (z - c[2]).powi(2) <= r * r,
            Shape::Point(p) => (x - p[0]).abs() < 1. && (z - p[2]).abs() < 1.,
            _ => {
                let (a, b, c, d) = self.footprint();
                x >= a && x <= c && z >= b && z <= d
            }
        }
    }
}

/// What a shape is for, which decides how the map draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Spawn,
    ObserverSpawn,
    Objective,
    Protection,
    /// Gives a kit (an `<apply kit>` or `lend-kit`) to players inside.
    KitArea,
    Other,
}

#[derive(Debug, Clone)]
pub struct MapShape {
    pub element: NodeId,
    pub id: Option<String>,
    /// The element's name: `cuboid`, `wool`, `post`…
    pub kind: String,
    pub shape: Shape,
    pub role: Role,
    /// The team it belongs to, when it can be told.
    pub team: Option<String>,
}

fn num(s: &str) -> Option<f64> {
    match s.trim() {
        "oo" | "+oo" => Some(f64::INFINITY),
        "-oo" => Some(f64::NEG_INFINITY),
        t => t.parse().ok(),
    }
}

/// Parses `x,y,z` (or `x,z` when `n == 2`).
fn coords<const N: usize>(s: &str) -> Option<[f64; N]> {
    let parts: Vec<f64> = s.split(',').map(num).collect::<Option<_>>()?;
    parts.try_into().ok()
}

pub fn shape_of(doc: &Document, el: NodeId) -> Option<Shape> {
    let a = |n: &str| doc.attr_value(el, n);
    let v3 = |n: &str| a(n).and_then(|v| coords::<3>(&v));
    let v2 = |n: &str| a(n).and_then(|v| coords::<2>(&v));
    let f = |n: &str| a(n).and_then(|v| num(&v));
    let text3 = || doc.simple_text(el).and_then(|t| coords::<3>(&t));
    Some(match doc.name(el)? {
        "cuboid" => {
            let min = v3("min")?;
            let max = match v3("max") {
                Some(m) => m,
                None => {
                    let s = v3("size")?;
                    [min[0] + s[0], min[1] + s[1], min[2] + s[2]]
                }
            };
            Shape::Cuboid { min, max }
        }
        "rectangle" => Shape::Rectangle { min: v2("min")?, max: v2("max")? },
        "circle" => Shape::Circle { center: v2("center")?, radius: f("radius")? },
        "cylinder" => Shape::Cylinder { base: v3("base")?, radius: f("radius")?, height: f("height").unwrap_or(0.) },
        "sphere" => Shape::Sphere { origin: v3("origin")?, radius: f("radius")? },
        "block" => Shape::Block(text3()?),
        "point" | "post" => Shape::Point(text3()?),
        "wool" => Shape::Point(v3("location")?),
        "payload" => Shape::Point(v3("location")?),
        _ => return None,
    })
}

const OBJECTIVE_CONTAINERS: &[&str] = &[
    "wool", "monument", "destroyable", "core", "flag", "post", "net", "control-point", "hill", "payload", "captured", "box",
];

/// Every shape in the document that can be drawn on a map, with its role and team.
/// `<apply>` attributes that keep players or blocks in or out.
const PROTECTING: &[&str] = &["enter", "leave", "block", "block-place", "block-break", "block-place-against", "block-physics", "use"];

/// Whether a region id names a team: `red-spawn`, `spawn-red` or `big-red-door`
/// for `red-team`. A shade isn't the team: `light-blue-room` and `dark-red-door`
/// don't name `blue-team` or `red-team`.
fn id_names_team(id: &str, team: &str) -> bool {
    if id == team {
        return true;
    }
    let words: Vec<&str> = id.split('-').collect();
    let short: Vec<&str> = team.trim_end_matches("-team").split('-').collect();
    (0..words.len()).any(|i| words[i..].starts_with(&short) && !(i > 0 && matches!(words[i - 1], "light" | "dark")))
}

impl MapShape {
    /// The team whose colour the shape is drawn in. Only spawns take their
    /// team's colour; everything else shows its role.
    pub fn colour_team(&self) -> Option<&str> {
        if self.role == Role::Spawn { self.team.as_deref() } else { None }
    }
}

pub fn shapes(doc: &Document) -> Vec<MapShape> {
    let index = FeatureIndex::build(doc);
    let teams: Vec<String> = index.definitions.iter().filter(|d| d.ns == Namespace::Team).map(|d| d.id.clone()).collect();
    let team_from_id = |id: &str| teams.iter().find(|t| id_names_team(id, t));
    let mut out = Vec::new();
    for el in doc.elements() {
        let Some(shape) = shape_of(doc, el) else { continue };
        let kind = doc.name(el).unwrap_or("").to_string();
        // A `<post>` that only wraps other posts has no coordinates of its own; shape_of returned None for it.
        let id = doc.attr_value(el, "id").map(Cow::into_owned);
        let mut role = Role::Other;
        let mut team: Option<String> = None;
        for anc in std::iter::once(el).chain(doc.ancestors(el)) {
            match doc.name(anc) {
                Some("spawn") => {
                    role = Role::Spawn;
                    team = team.or(doc.attr_value(anc, "team").map(Cow::into_owned));
                }
                Some("default") if role == Role::Other => role = Role::ObserverSpawn,
                Some(n) if OBJECTIVE_CONTAINERS.contains(&n) && role == Role::Other => {
                    role = Role::Objective;
                    team = team.or(doc.attr_value(anc, "team").or_else(|| doc.attr_value(anc, "owner")).map(Cow::into_owned));
                }
                _ => {}
            }
        }
        // Regions defined once and referenced by id get their role from how they are used.
        if let Some(id) = &id {
            for r in index.references_to(Namespace::Region, id) {
                let user = doc.name(r.element).unwrap_or("");
                let attr_role = match user {
                    // An apply that only hands out kits (or launches players) doesn't protect anything.
                    "apply" if !PROTECTING.iter().any(|a| doc.attr(r.element, a).is_some()) && ["kit", "lend-kit"].iter().any(|a| doc.attr(r.element, a).is_some()) => Role::KitArea,
                    "apply" if !PROTECTING.iter().any(|a| doc.attr(r.element, a).is_some()) => Role::Other,
                    "apply" => Role::Protection,
                    "spawn" | "default" => Role::Spawn,
                    n if OBJECTIVE_CONTAINERS.contains(&n) => Role::Objective,
                    _ => Role::Other,
                };
                // Spawns and objectives win over rules: a protected spawn is still a spawn.
                let rank = |r: Role| match r {
                    Role::Spawn | Role::ObserverSpawn | Role::Objective => 3,
                    Role::Protection => 2,
                    Role::KitArea => 1,
                    Role::Other => 0,
                };
                if rank(attr_role) > rank(role) {
                    role = attr_role;
                }
            }
            // The role comes only from how the map uses the region, never its
            // name; the name still hints at its team, for colour.
            team = team.or_else(|| team_from_id(id).cloned());
        }
        out.push(MapShape { element: el, id, kind, shape, role, team });
    }
    out
}

/// Which way players face at each spawn: (region shape, spawn element, yaw, pitch).
/// Yaw and pitch come from the spawn or the `<spawns>` around it (0 when unset);
/// the shapes are the spawn's own, or those of the region it names.
pub fn spawn_facings(doc: &Document) -> Vec<(NodeId, NodeId, f64, f64)> {
    let index = FeatureIndex::build(doc);
    let shapes_under = |el: NodeId| -> Vec<NodeId> {
        // Elements come in document order, so an element's descendants follow it within its range.
        let r = doc.node(el).range.clone();
        doc.elements().filter(|&e| e == el || (doc.node(e).range.start >= r.start && doc.node(e).range.end <= r.end)).filter(|&e| shape_of(doc, e).is_some()).collect()
    };
    let mut out = Vec::new();
    for sp in doc.elements() {
        let name = doc.name(sp).unwrap_or("");
        let in_spawns = doc.ancestors(sp).any(|a| doc.name(a) == Some("spawns"));
        if !(name == "spawn" || (name == "default" && in_spawns)) {
            continue;
        }
        let angle = |attr: &str| {
            std::iter::once(sp).chain(doc.ancestors(sp)).find_map(|e| doc.attr_value(e, attr)).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.)
        };
        let (yaw, pitch) = (angle("yaw"), angle("pitch"));
        let region_def = |id: &str| index.definitions.iter().find(|d| d.ns == Namespace::Region && d.id == id).map(|d| d.element);
        for c in doc.child_elements(sp) {
            out.extend(shapes_under(c).into_iter().map(|s| (s, sp, yaw, pitch)));
        }
        // `<region id="x" yaw="180"/>` anywhere in the spawn names a region defined elsewhere, facing its own way.
        let r = doc.node(sp).range.clone();
        let refs = doc.elements().filter(|&e| e != sp && doc.node(e).range.start >= r.start && doc.node(e).range.end <= r.end).filter(|&e| doc.name(e) == Some("region") && shape_of(doc, e).is_none() && doc.child_elements(e).next().is_none());
        for c in refs.collect::<Vec<_>>() {
            let Some(def) = doc.attr_value(c, "id").and_then(|id| region_def(id.trim())) else { continue };
            let own = |attr: &str, fallback: f64| doc.attr_value(c, attr).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(fallback);
            let (y, p) = (own("yaw", yaw), own("pitch", pitch));
            out.extend(shapes_under(def).into_iter().map(|s| (s, sp, y, p)));
        }
        if let Some(rid) = doc.attr_value(sp, "region") {
            for id in rid.split(',').map(str::trim) {
                if let Some(def) = region_def(id) {
                    out.extend(shapes_under(def).into_iter().map(|s| (s, sp, yaw, pitch)));
                }
            }
        }
    }
    out
}

/// The `color` attribute of every team, by id.
pub fn team_colors(doc: &Document) -> Vec<(String, String)> {
    let index = FeatureIndex::build(doc);
    index
        .definitions
        .iter()
        .filter(|d| d.ns == Namespace::Team)
        .map(|d| (d.id.clone(), doc.attr_value(d.element, "color").map(Cow::into_owned).unwrap_or_default()))
        .collect()
}

/// RGB for a Minecraft chat colour name (`dark red`, `blue`, `gold`…).
pub fn chat_color(name: &str) -> [u8; 3] {
    match name.trim().to_ascii_lowercase().replace(['_', '-'], " ").as_str() {
        "black" => [0x20, 0x20, 0x20],
        "dark blue" => [0x00, 0x00, 0xaa],
        "dark green" => [0x00, 0xaa, 0x00],
        "dark aqua" => [0x00, 0xaa, 0xaa],
        "dark red" => [0xaa, 0x00, 0x00],
        "dark purple" => [0xaa, 0x00, 0xaa],
        "gold" => [0xff, 0xaa, 0x00],
        "gray" | "grey" => [0xaa, 0xaa, 0xaa],
        "dark gray" | "dark grey" => [0x55, 0x55, 0x55],
        "blue" => [0x55, 0x55, 0xff],
        "green" => [0x55, 0xff, 0x55],
        "aqua" => [0x55, 0xff, 0xff],
        "red" => [0xff, 0x55, 0x55],
        "light purple" => [0xff, 0x55, 0xff],
        "yellow" => [0xff, 0xff, 0x55],
        _ => [0xff, 0xff, 0xff],
    }
}

// ---------------------------------------------------------------------------
// Filter suggestions

/// Filters worth offering when someone adds a filter: one-click starting
/// points, not requirements. Shapes come from the most used filters in
/// published maps. Ids that already exist are left out.
pub fn filter_suggestions(doc: &Document) -> Vec<QuickFilter> {
    let index = FeatureIndex::build(doc);
    let free = |id: &str| index.definition(Namespace::Filter, id).is_none();
    let mut out = team_only_filters(doc);
    for d in index.definitions.iter().filter(|d| d.ns == Namespace::Team) {
        let id = format!("not-{}", d.id.trim_end_matches("-team"));
        if free(&id) {
            out.push(QuickFilter {
                xml: format!("<not id=\"{id}\"><team>{}</team></not>", d.id),
                description: format!("Everyone except team {}", d.id),
                id,
            });
        }
    }
    let general = [
        ("not-void", "<not id=\"not-void\"><void/></not>", "Only above solid ground, not over the void"),
        ("deny-players", "<deny id=\"deny-players\"><participating/></deny>", "Stops players but not the world (fire, TNT, water)"),
        ("participating", "<participating id=\"participating\"/>", "Players in the match, not observers"),
        ("alive", "<alive id=\"alive\"/>", "Players who are alive"),
    ];
    for (id, xml, description) in general {
        if free(id) {
            out.push(QuickFilter { id: id.into(), xml: xml.into(), description: description.into() });
        }
    }
    out
}
