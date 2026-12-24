//! Common setups a map usually needs, added in one step from the Help menu:
//! deny building in the void, turn hunger off, and so on. Each says whether
//! the map already has it, so nothing is added twice.

use crate::edit::{append_child, indent_unit};
use crate::{Document, TextEdit};

pub struct Recipe {
    pub id: &'static str,
    /// As the menu shows it.
    pub label: &'static str,
    /// Said once it's added, or when the map already has it.
    pub done: &'static str,
    /// The Modules page that shows it.
    pub section: &'static str,
}

pub const RECIPES: &[Recipe] = &[
    Recipe { id: "deny-build", label: "Deny all building", done: "Players can't place or break blocks anywhere", section: "regions" },
    Recipe { id: "deny-void", label: "Deny building over the void", done: "Players can't place blocks over the void", section: "regions" },
    Recipe { id: "no-hunger", label: "Turn off hunger", done: "Hunger is off", section: "hunger" },
    Recipe { id: "daytime", label: "Keep it daytime", done: "The time of day is locked", section: "timelock" },
    Recipe { id: "no-fall-damage", label: "Turn off fall damage", done: "Fall damage is off", section: "disabledamage" },
    Recipe { id: "build-height", label: "Limit build height", done: "Build height is limited", section: "maxbuildheight" },
];

/// Appends `element_xml` to the top-level `<tag>`, creating it if the map has none.
pub fn insert_into(doc: &Document, tag: &str, element_xml: &str) -> Option<TextEdit> {
    let root = doc.root_element()?;
    match doc.child_elements(root).find(|&c| doc.name(c) == Some(tag)) {
        Some(container) => append_child(doc, container, element_xml),
        None => {
            let unit = indent_unit(doc);
            let inner: String = element_xml.lines().map(|l| format!("{unit}{l}\n")).collect();
            append_child(doc, root, &format!("<{tag}>\n{inner}</{tag}>"))
        }
    }
}

fn top(doc: &Document, tag: &str) -> Option<crate::NodeId> {
    let root = doc.root_element()?;
    doc.child_elements(root).find(|&c| doc.name(c) == Some(tag))
}

/// One step: an edit to the document as it stands, or nothing when it's already there.
type Step = fn(&Document) -> Option<TextEdit>;

fn steps(id: &str) -> &'static [Step] {
    match id {
        "deny-void" => &[
            |doc| {
                let defined = doc.elements().any(|e| doc.attr_value(e, "id").as_deref() == Some("deny-void"));
                (!defined).then(|| insert_into(doc, "filters", "<not id=\"deny-void\">\n    <void/>\n</not>")).flatten()
            },
            |doc| {
                let applied = doc.elements().any(|e| doc.name(e) == Some("apply") && ["block-place", "block"].iter().any(|a| doc.attr_value(e, a).as_deref() == Some("deny-void")));
                (!applied).then(|| insert_into(doc, "regions", "<apply block-place=\"deny-void\" message=\"You may not build over the void!\"/>")).flatten()
            },
        ],
        // Everywhere: an <apply> with no region covers the whole map.
        "deny-build" => &[|doc| {
            let applied = doc.elements().any(|e| doc.name(e) == Some("apply") && doc.attr_value(e, "region").is_none() && doc.child_elements(e).next().is_none() && doc.attr_value(e, "block").as_deref() == Some("never"));
            (!applied).then(|| insert_into(doc, "regions", "<apply block=\"never\" message=\"You may not build on this map!\"/>")).flatten()
        }],
        "no-hunger" => &[|doc| top(doc, "hunger").is_none().then(|| doc.root_element().and_then(|r| append_child(doc, r, "<hunger>\n<depletion>off</depletion>\n</hunger>"))).flatten()],
        "daytime" => &[|doc| top(doc, "timelock").is_none().then(|| doc.root_element().and_then(|r| append_child(doc, r, "<timelock>on</timelock>"))).flatten()],
        "no-fall-damage" => &[|doc| match top(doc, "disabledamage") {
            Some(d) => {
                let has = doc.child_elements(d).any(|c| doc.simple_text(c).is_some_and(|t| t.trim() == "fall"));
                (!has).then(|| append_child(doc, d, "<damage>fall</damage>")).flatten()
            }
            None => doc.root_element().and_then(|r| append_child(doc, r, "<disabledamage>\n<damage>fall</damage>\n</disabledamage>")),
        }],
        "build-height" => &[|doc| top(doc, "maxbuildheight").is_none().then(|| doc.root_element().and_then(|r| append_child(doc, r, "<maxbuildheight>100</maxbuildheight>"))).flatten()],
        _ => &[],
    }
}

/// The map's text with the recipe added, or `None` when it already has it.
pub fn apply(text: &str, id: &str) -> Option<String> {
    let mut out = text.to_string();
    let mut changed = false;
    for step in steps(id) {
        let doc = Document::parse(&out);
        if let Some(e) = step(&doc) {
            out = crate::apply_edits(&out, &[e]);
            changed = true;
        }
    }
    changed.then_some(out)
}

/// One edit that turns `old` into `new`: the stretch between what they share at each end.
pub fn diff_edit(old: &str, new: &str) -> TextEdit {
    let prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let prefix = (0..=prefix).rev().find(|&i| old.is_char_boundary(i) && new.is_char_boundary(i)).unwrap_or(0);
    let max_suffix = (old.len() - prefix).min(new.len() - prefix);
    let suffix = old.bytes().rev().zip(new.bytes().rev()).take(max_suffix).take_while(|(a, b)| a == b).count();
    let suffix = (0..=suffix).rev().find(|&s| old.is_char_boundary(old.len() - s) && new.is_char_boundary(new.len() - s)).unwrap_or(0);
    TextEdit::replace(prefix..old.len() - suffix, &new[prefix..new.len() - suffix])
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = "<map proto=\"1.5.0\">\n    <name>T</name>\n</map>\n";

    #[test]
    fn deny_void_adds_the_filter_and_the_rule_once() {
        let once = apply(MAP, "deny-void").unwrap();
        let doc = Document::parse(&once);
        assert!(doc.elements().any(|e| doc.name(e) == Some("not") && doc.attr_value(e, "id").as_deref() == Some("deny-void")));
        assert!(doc.elements().any(|e| doc.name(e) == Some("apply") && doc.attr_value(e, "block-place").as_deref() == Some("deny-void")));
        assert!(once.contains("<filters>") && once.contains("<regions>"));
        // Already there: nothing more to add.
        assert_eq!(apply(&once, "deny-void"), None);
    }

    #[test]
    fn every_recipe_adds_then_is_done() {
        for r in RECIPES {
            let after = apply(MAP, r.id).unwrap_or_else(|| panic!("{} added nothing", r.id));
            assert!(after.contains(&format!("<{}", if r.section == "regions" { "regions" } else { r.section })), "{}: {after}", r.id);
            assert_eq!(apply(&after, r.id), None, "{} twice", r.id);
        }
    }

    #[test]
    fn deny_all_building_covers_the_whole_map() {
        let after = apply(MAP, "deny-build").unwrap();
        let doc = Document::parse(&after);
        let rule = doc.elements().find(|&e| doc.name(e) == Some("apply")).unwrap();
        assert_eq!(doc.attr_value(rule, "block").as_deref(), Some("never"));
        assert!(doc.attr_value(rule, "region").is_none());
        // A rule for one region doesn't count as everywhere.
        let one_region = "<map>\n<regions>\n    <apply block=\"never\" region=\"spawn\"/>\n</regions>\n</map>";
        assert!(apply(one_region, "deny-build").is_some());
    }

    #[test]
    fn fall_damage_joins_an_existing_list() {
        let map = "<map>\n<disabledamage>\n    <damage>lava</damage>\n</disabledamage>\n</map>";
        let after = apply(map, "no-fall-damage").unwrap();
        assert_eq!(after.matches("<disabledamage>").count(), 1);
        assert!(after.contains("<damage>fall</damage>"));
    }

    #[test]
    fn one_edit_covers_the_difference() {
        for (a, b) in [("abcdef", "abXYef"), ("abc", "abc!"), ("é<x/>é", "é<y/>é"), ("", "new"), ("same", "same")] {
            let e = diff_edit(a, b);
            assert_eq!(crate::apply_edits(a, &[e]), b);
        }
    }
}
