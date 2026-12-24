//! Writing region shapes back to the XML: new regions drawn in the 3D view,
//! reshaped ones (handles, bound fields) and deletions. Each change is a
//! range edit, so the rest of the file keeps its formatting.

use crate::edit::{TextEdit, append_child, set_attr, set_text};
use crate::model::Shape;
use crate::pgm::FeatureIndex;
use crate::syntax::{Document, NodeId, escape_attr};

/// A number as a map maker would write it: `4`, `4.5`, `oo`, `-oo`.
pub fn format_num(v: f64) -> String {
    if v == f64::INFINITY {
        return "oo".into();
    }
    if v == f64::NEG_INFINITY {
        return "-oo".into();
    }
    let r = (v * 1000.).round() / 1000.;
    if r.fract() == 0. {
        format!("{}", r as i64)
    } else {
        let s = format!("{r:.3}");
        s.trim_end_matches('0').to_string()
    }
}

fn v3(p: [f64; 3]) -> String {
    format!("{},{},{}", format_num(p[0]), format_num(p[1]), format_num(p[2]))
}

fn v2(p: [f64; 2]) -> String {
    format!("{},{}", format_num(p[0]), format_num(p[1]))
}

/// The element for a shape, without indentation.
pub fn shape_xml(id: &str, shape: &Shape) -> String {
    let id = escape_attr(id);
    match *shape {
        Shape::Cuboid { min, max } => {
            let lo = [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])];
            let hi = [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])];
            format!("<cuboid id=\"{id}\" min=\"{}\" max=\"{}\"/>", v3(lo), v3(hi))
        }
        Shape::Rectangle { min, max } => format!("<rectangle id=\"{id}\" min=\"{}\" max=\"{}\"/>", v2(min), v2(max)),
        Shape::Circle { center, radius } => format!("<circle id=\"{id}\" center=\"{}\" radius=\"{}\"/>", v2(center), format_num(radius)),
        Shape::Cylinder { base, radius, height } => {
            format!("<cylinder id=\"{id}\" base=\"{}\" radius=\"{}\" height=\"{}\"/>", v3(base), format_num(radius), format_num(height))
        }
        Shape::Sphere { origin, radius } => format!("<sphere id=\"{id}\" origin=\"{}\" radius=\"{}\"/>", v3(origin), format_num(radius)),
        Shape::Block(p) => format!("<block id=\"{id}\">{}</block>", v3(p)),
        Shape::Point(p) => format!("<point id=\"{id}\">{}</point>", v3(p)),
    }
}

/// A region made of others: `<union id="…">` with a `<region id="…"/>` per member.
/// `kind` is `union`, `complement` (the first minus the rest) or `intersect`.
pub fn composite_xml(doc: &Document, kind: &str, id: &str, members: &[String]) -> String {
    let unit = crate::edit::indent_unit(doc);
    let inner: String = members.iter().map(|m| format!("{unit}<region id=\"{}\"/>\n", escape_attr(m))).collect();
    format!("<{kind} id=\"{}\">\n{inner}</{kind}>", escape_attr(id))
}

/// `base` if no feature uses it as an id yet, else `base-2`, `base-3`…
pub fn unique_id(doc: &Document, base: &str) -> String {
    let index = FeatureIndex::build(doc);
    let taken = |id: &str| index.definitions.iter().any(|d| d.id == id);
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).expect("unbounded")
}

/// Inserts a region element (from [`shape_xml`]) at the end of `<regions>`, creating it if needed.
pub fn insert_region(doc: &Document, element_xml: &str) -> Option<TextEdit> {
    let root = doc.root_element()?;
    match doc.child_elements(root).find(|&c| doc.name(c) == Some("regions")) {
        Some(regions) => append_child(doc, regions, element_xml),
        None => {
            let unit = crate::edit::indent_unit(doc);
            append_child(doc, root, &format!("<regions>\n{unit}{element_xml}\n</regions>"))
        }
    }
}

/// Edits that give an existing element a new shape of the same kind. Cuboids
/// written with `size` keep `size`; wools and payloads keep `location`.
pub fn set_shape(doc: &Document, el: NodeId, shape: &Shape) -> Vec<TextEdit> {
    let name = doc.name(el).unwrap_or("");
    let mut out = Vec::new();
    let mut set = |attr: &str, value: String| {
        if let Some(e) = set_attr(doc, el, attr, &value) {
            out.push(e);
        }
    };
    match (*shape, name) {
        (Shape::Cuboid { min, max }, _) => {
            let lo = [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])];
            let hi = [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])];
            set("min", v3(lo));
            if doc.attr(el, "size").is_some() && doc.attr(el, "max").is_none() {
                set("size", v3([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]));
            } else {
                set("max", v3(hi));
            }
        }
        (Shape::Rectangle { min, max }, _) => {
            // A min typed past the max just swaps them.
            set("min", v2([min[0].min(max[0]), min[1].min(max[1])]));
            set("max", v2([min[0].max(max[0]), min[1].max(max[1])]));
        }
        (Shape::Circle { center, radius }, _) => {
            set("center", v2(center));
            set("radius", format_num(radius));
        }
        (Shape::Cylinder { base, radius, height }, _) => {
            set("base", v3(base));
            set("radius", format_num(radius));
            set("height", format_num(height));
        }
        (Shape::Sphere { origin, radius }, _) => {
            set("origin", v3(origin));
            set("radius", format_num(radius));
        }
        (Shape::Point(p) | Shape::Block(p), "wool" | "payload") => set("location", v3(p)),
        (Shape::Point(p) | Shape::Block(p), _) => {
            drop(set);
            out.extend(set_text(doc, el, &v3(p)));
        }
    }
    out
}

/// Removes an element; when it sits on a line of its own (perhaps with a
/// trailing comment), the whole line goes.
pub fn remove_element(doc: &Document, el: NodeId) -> TextEdit {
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

/// Moves an element to just before (or after) a sibling. An element on lines
/// of its own moves with its whole lines, so the indentation stays tidy.
pub fn move_element(doc: &Document, el: NodeId, target: NodeId, after: bool) -> Vec<TextEdit> {
    if el == target {
        return Vec::new();
    }
    let lines = |n: NodeId| {
        let range = doc.node(n).range.clone();
        let start = doc.text[..range.start].rfind('\n').map_or(0, |i| i + 1);
        let end = doc.text[range.end..].find('\n').map_or(doc.text.len(), |i| range.end + i + 1);
        let own = doc.text[start..range.start].trim().is_empty() && doc.text[range.end..end].trim().is_empty();
        (range, start, end, own)
    };
    let (r, s, e, own) = lines(el);
    let (tr, ts, te, town) = lines(target);
    let (from, text, at) = if own && town {
        (s..e, doc.text[s..e].to_string(), if after { te } else { ts })
    } else {
        (r.clone(), doc.text[r.clone()].to_string(), if after { tr.end } else { tr.start })
    };
    if at > from.start && at < from.end {
        return Vec::new();
    }
    vec![TextEdit::replace(from, ""), TextEdit::insert(at, text)]
}

/// A copy of an element (a filter, kit, spawn…) placed right after it, with
/// every id inside it renamed (`-copy`, `-copy-2`…) so none clash. Returns the
/// edit and the copy's own id, if it has one.
pub fn duplicate_after(doc: &Document, el: NodeId) -> Option<(TextEdit, Option<String>)> {
    let range = doc.node(el).range.clone();
    // Ids inside the element, in order, renamed in the copy's text.
    let mut taken: Vec<String> = Vec::new();
    let mut renames: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut own_id = None;
    for n in doc.elements().filter(|&n| {
        let r = &doc.node(n).range;
        r.start >= range.start && r.end <= range.end
    }) {
        let Some(v) = doc.attr(n, "id").and_then(|a| a.value.clone()) else { continue };
        let new = copy_id(doc, &doc.text[v.clone()], false, &taken);
        taken.push(new.clone());
        if n == el {
            own_id = Some(new.clone());
        }
        renames.push((v, escape_attr(&new).into_owned()));
    }
    let mut copy = String::new();
    let mut at = range.start;
    for (r, new) in &renames {
        copy.push_str(&doc.text[at..r.start]);
        copy.push_str(new);
        at = r.end;
    }
    copy.push_str(&doc.text[at..range.end]);
    // On a line of its own, the copy gets its own line with the same indent.
    let line_start = doc.text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let indent = &doc.text[line_start..range.start];
    let edit = if indent.trim().is_empty() {
        TextEdit::insert(range.end, format!("\n{indent}{copy}"))
    } else {
        TextEdit::insert(range.end, copy)
    };
    Some((edit, own_id))
}

/// Adds `<spawn team="…" region="…"/>` to `<spawns>` (creating it if needed),
/// copying the `kit` of the first existing team spawn, or, for the first spawn,
/// using the map's kit when it has only one.
pub fn add_team_spawn(doc: &Document, team: &str, region: &str) -> Option<TextEdit> {
    let root = doc.root_element()?;
    let spawns = doc.child_elements(root).find(|&c| doc.name(c) == Some("spawns"));
    let kit = spawns
        .into_iter()
        .flat_map(|s| doc.child_elements(s))
        .find(|&c| doc.name(c) == Some("spawn"))
        .and_then(|s| doc.attr_value(s, "kit").map(|k| k.into_owned()))
        .or_else(|| {
            let kits: Vec<String> = doc
                .child_elements(root)
                .filter(|&c| doc.name(c) == Some("kits"))
                .flat_map(|k| doc.child_elements(k))
                .filter(|&c| doc.name(c) == Some("kit"))
                .filter_map(|c| doc.attr_value(c, "id").map(|k| k.into_owned()))
                .collect();
            (kits.len() == 1).then(|| kits[0].clone())
        });
    let kit = kit.map(|k| format!(" kit=\"{}\"", escape_attr(&k))).unwrap_or_default();
    let line = format!("<spawn team=\"{}\"{kit} region=\"{}\"/>", escape_attr(team), escape_attr(region));
    match spawns {
        Some(s) => append_child(doc, s, &line),
        None => {
            let unit = crate::edit::indent_unit(doc);
            append_child(doc, root, &format!("<spawns>\n{unit}{line}\n</spawns>"))
        }
    }
}

#[cfg(test)]
mod composite_tests {
    use super::*;

    #[test]
    fn a_first_spawn_takes_the_only_kit() {
        let doc = Document::parse("<map>\n    <kits>\n        <kit id=\"spawn-kit\"/>\n    </kits>\n    <spawns>\n    </spawns>\n</map>");
        let out = crate::edit::apply_edits(&doc.text, &[add_team_spawn(&doc, "red-team", "red-spawn").unwrap()]);
        assert!(out.contains("<spawn team=\"red-team\" kit=\"spawn-kit\" region=\"red-spawn\"/>"), "{out}");
    }

    #[test]
    fn composites_list_their_members() {
        let doc = Document::parse("<map>\n    <regions>\n        <cuboid id=\"a\" min=\"0,0,0\" max=\"1,1,1\"/>\n    </regions>\n</map>");
        let xml = composite_xml(&doc, "union", "a-and-b", &["a".into(), "b".into()]);
        assert_eq!(xml, "<union id=\"a-and-b\">\n    <region id=\"a\"/>\n    <region id=\"b\"/>\n</union>");
        let edit = insert_region(&doc, &xml).unwrap();
        let out = crate::edit::apply_edits(&doc.text, &[edit]);
        assert!(out.contains("        <union id=\"a-and-b\">\n            <region id=\"a\"/>"), "{out}");
    }
}

// ---------------------------------------------------------------------------
// Duplicating regions, turned or mirrored about the map's centre

/// How a copy is placed relative to the original, about a centre point seen from above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// An exact copy.
    InPlace,
    /// A quarter turn clockwise seen from above: east goes to south.
    Cw90,
    Half,
    /// A quarter turn anticlockwise: east goes to north.
    Ccw90,
    /// East and west swap (x mirrors about the centre).
    MirrorX,
    /// North and south swap (z mirrors about the centre).
    MirrorZ,
}

impl Turn {
    /// Where a point (x, z) goes.
    pub fn apply(self, x: f64, z: f64, center: [f64; 2]) -> (f64, f64) {
        let (dx, dz) = (x - center[0], z - center[1]);
        let (dx, dz) = match self {
            Turn::InPlace => (dx, dz),
            Turn::Cw90 => (-dz, dx),
            Turn::Half => (-dx, -dz),
            Turn::Ccw90 => (dz, -dx),
            Turn::MirrorX => (-dx, dz),
            Turn::MirrorZ => (dx, -dz),
        };
        // -0 would print as "-0".
        (center[0] + dx + 0.0, center[1] + dz + 0.0)
    }

    /// The yaw a player faces after the turn, in Minecraft degrees (0 south, 90 west).
    pub fn yaw(self, yaw: f64) -> f64 {
        let y = match self {
            Turn::InPlace => yaw,
            Turn::Cw90 => yaw + 90.,
            Turn::Half => yaw + 180.,
            Turn::Ccw90 => yaw - 90.,
            Turn::MirrorX => -yaw,
            Turn::MirrorZ => 180. - yaw,
        };
        let y = y.rem_euclid(360.);
        if y > 180. { y - 360. } else { y }
    }
}

/// A shape turned or mirrored about `center` (x, z). Blocks stay whole blocks.
pub fn turn_shape(shape: &Shape, t: Turn, center: [f64; 2]) -> Shape {
    let pt = |x: f64, z: f64| t.apply(x, z, center);
    let corners = |a: (f64, f64), b: (f64, f64)| {
        let (p, q) = (pt(a.0, a.1), pt(b.0, b.1));
        ((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1)))
    };
    match *shape {
        Shape::Cuboid { min, max } => {
            let (lo, hi) = corners((min[0], min[2]), (max[0], max[2]));
            Shape::Cuboid { min: [lo.0, min[1].min(max[1]), lo.1], max: [hi.0, min[1].max(max[1]), hi.1] }
        }
        Shape::Rectangle { min, max } => {
            let (lo, hi) = corners((min[0], min[1]), (max[0], max[1]));
            Shape::Rectangle { min: [lo.0, lo.1], max: [hi.0, hi.1] }
        }
        Shape::Circle { center: c, radius } => {
            let (x, z) = pt(c[0], c[1]);
            Shape::Circle { center: [x, z], radius }
        }
        Shape::Cylinder { base, radius, height } => {
            let (x, z) = pt(base[0], base[2]);
            Shape::Cylinder { base: [x, base[1], z], radius, height }
        }
        Shape::Sphere { origin, radius } => {
            let (x, z) = pt(origin[0], origin[2]);
            Shape::Sphere { origin: [x, origin[1], z], radius }
        }
        Shape::Block(p) => {
            // A block covers x..x+1: turn its middle, then step back to its corner.
            let (x, z) = pt(p[0] + 0.5, p[2] + 0.5);
            Shape::Block([(x - 0.5).floor(), p[1], (z - 0.5).floor()])
        }
        Shape::Point(p) => {
            let (x, z) = pt(p[0], p[2]);
            Shape::Point([x, p[1], z])
        }
    }
}

/// Region elements made of other regions.
pub const COMPOSITES: &[&str] = &["union", "intersect", "complement", "negative"];

/// A copy of a region element, turned about `center`, with fresh ids from
/// `name` (given the old id). Members a composite refers to by id are copied
/// too when the copy moves, so the new region doesn't lean on the old
/// pieces; those copies are returned in `extra`, to sit beside it.
/// `None` when the element is a kind that can't be turned.
pub fn duplicate_xml(doc: &Document, el: NodeId, t: Turn, center: [f64; 2], name: &mut dyn FnMut(&str) -> String, extra: &mut Vec<String>) -> Option<String> {
    let kind = doc.name(el)?;
    let id = doc.attr_value(el, "id").map(|v| v.into_owned());
    let new_id = id.as_deref().map(|i| name(i));
    if t == Turn::InPlace && !COMPOSITES.contains(&kind) {
        // Keep it exactly, attributes and all, with only the id changed.
        let text = &doc.text[doc.node(el).range.clone()];
        return Some(match (&id, &new_id) {
            (Some(_), Some(n)) => match doc.attr(el, "id") {
                Some(a) if a.value.is_some() => {
                    let r = doc.node(el).range.start;
                    let v = a.value.clone().expect("checked");
                    format!("{}{}{}", &doc.text[r..v.start], escape_attr(n), &doc.text[v.end..doc.node(el).range.end])
                }
                _ => text.to_string(),
            },
            _ => text.to_string(),
        });
    }
    if COMPOSITES.contains(&kind) {
        let unit = crate::edit::indent_unit(doc);
        let mut inner = String::new();
        for c in doc.child_elements(el) {
            let piece = if doc.name(c) == Some("region") && t != Turn::InPlace {
                // A reference: copy what it points at, then refer to the copy.
                let rid = doc.attr_value(c, "id")?.into_owned();
                let index = FeatureIndex::build(doc);
                let def = index.definitions.iter().find(|d| d.ns == crate::pgm::Namespace::Region && d.id == rid)?.element;
                let copy = duplicate_xml(doc, def, t, center, name, extra)?;
                let copy_id = Document::parse(&copy).root_element().and_then(|r| Document::parse(&copy).attr_value(r, "id").map(|v| v.into_owned()))?;
                extra.push(copy);
                format!("<region id=\"{}\"/>", escape_attr(&copy_id))
            } else if doc.name(c) == Some("region") {
                doc.text[doc.node(c).range.clone()].to_string()
            } else {
                duplicate_xml(doc, c, t, center, name, extra)?
            };
            for line in piece.lines() {
                inner.push_str(&format!("{unit}{line}\n"));
            }
        }
        let id_attr = new_id.map(|n| format!(" id=\"{}\"", escape_attr(&n))).unwrap_or_default();
        return Some(format!("<{kind}{id_attr}>\n{inner}</{kind}>"));
    }
    let shape = crate::model::shape_of(doc, el)?;
    let xml = shape_xml(new_id.as_deref().unwrap_or(""), &turn_shape(&shape, t, center));
    Some(if new_id.is_none() { xml.replacen(" id=\"\"", "", 1) } else { xml })
}

/// An id for a copy: with two teams, a turned copy of `red-spawn` becomes
/// `blue-spawn` (or `blue-spawn-2` if that's taken); otherwise `…-copy`.
pub fn copy_id(doc: &Document, old: &str, turned: bool, taken: &[String]) -> String {
    let index = FeatureIndex::build(doc);
    let teams: Vec<String> = index
        .definitions
        .iter()
        .filter(|d| d.ns == crate::pgm::Namespace::Team && doc.node(d.element).parent.and_then(|p| doc.name(p)) == Some("teams"))
        .map(|d| d.id.trim_end_matches("-team").to_string())
        .collect();
    let mut base = format!("{old}-copy");
    if turned && teams.len() == 2 {
        let words: Vec<&str> = old.split('-').collect();
        for (a, b) in [(&teams[0], &teams[1]), (&teams[1], &teams[0])] {
            if words.contains(&a.as_str()) {
                base = words.iter().map(|w| if *w == a.as_str() { b.as_str() } else { w }).collect::<Vec<_>>().join("-");
                break;
            }
        }
    }
    let free = |id: &str| !index.definitions.iter().any(|d| d.id == id) && !taken.iter().any(|t| t == id);
    if free(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| free(id)).expect("unbounded")
}
