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
            set("min", v2(min));
            set("max", v2(max));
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

/// Adds `<spawn team="…" region="…"/>` to `<spawns>` (creating it if needed),
/// copying the `kit` of the first existing team spawn.
pub fn add_team_spawn(doc: &Document, team: &str, region: &str) -> Option<TextEdit> {
    let root = doc.root_element()?;
    let spawns = doc.child_elements(root).find(|&c| doc.name(c) == Some("spawns"));
    let kit = spawns
        .into_iter()
        .flat_map(|s| doc.child_elements(s))
        .find(|&c| doc.name(c) == Some("spawn"))
        .and_then(|s| doc.attr_value(s, "kit").map(|k| k.into_owned()));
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
    fn composites_list_their_members() {
        let doc = Document::parse("<map>\n    <regions>\n        <cuboid id=\"a\" min=\"0,0,0\" max=\"1,1,1\"/>\n    </regions>\n</map>");
        let xml = composite_xml(&doc, "union", "a-and-b", &["a".into(), "b".into()]);
        assert_eq!(xml, "<union id=\"a-and-b\">\n    <region id=\"a\"/>\n    <region id=\"b\"/>\n</union>");
        let edit = insert_region(&doc, &xml).unwrap();
        let out = crate::edit::apply_edits(&doc.text, &[edit]);
        assert!(out.contains("        <union id=\"a-and-b\">\n            <region id=\"a\"/>"), "{out}");
    }
}
