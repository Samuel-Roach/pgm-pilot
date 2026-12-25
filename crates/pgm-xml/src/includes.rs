//! PGM's shared include files: `<include id="gapple-kill-reward"/>` pulls in
//! `gapple-kill-reward.xml` from the server's includes folder, and every map
//! gets `global.xml` if there is one. Includes may include others.
//!
//! This module works out which files a map pulls in and what they define, so
//! references into them can be checked. Reading the files is left to the
//! caller (a `load` function from an id to its path and text).

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;

use crate::Document;
use crate::pgm::{FeatureIndex, Namespace};

/// An `<include>` in the map.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The `id`, or for the old form the `src` file name.
    pub name: String,
    /// The value's range, for problems.
    pub range: Range<usize>,
    /// `<include src="…">`: PGM no longer reads these.
    pub legacy: bool,
}

/// A loaded include file.
#[derive(Debug, Clone)]
pub struct Include {
    pub id: String,
    pub path: PathBuf,
    pub text: String,
    /// Pulled in by another include (or global), not by the map itself.
    pub nested: bool,
}

/// Everything a map's includes bring in.
#[derive(Debug, Clone, Default)]
pub struct Resolved {
    /// Found files, in the order PGM would read them (global first).
    pub includes: Vec<Include>,
    /// Ids no includes folder has.
    pub missing: Vec<String>,
    /// Ids defined in the included files.
    pub definitions: HashSet<(Namespace, String)>,
}

impl Resolved {
    /// Whether every include was found, so references can be checked against them.
    pub fn complete(&self) -> bool {
        self.missing.is_empty()
    }

    pub fn defines(&self, ns: Namespace, id: &str) -> bool {
        self.definitions.contains(&(ns, id.to_string()))
    }
}

/// The map's own `<include>` elements.
pub fn requests(doc: &Document) -> Vec<Request> {
    let mut out = Vec::new();
    for el in doc.elements().filter(|&e| doc.name(e) == Some("include")) {
        for (attr, legacy) in [("id", false), ("src", true)] {
            if let Some(range) = doc.attr(el, attr).and_then(|a| a.value.clone()) {
                out.push(Request { name: doc.slice(range.clone()).trim().to_string(), range, legacy });
                break;
            }
        }
    }
    out
}

/// Loads `global` and the map's includes (and theirs), with `load` finding a file by id.
pub fn resolve(doc: &Document, load: &dyn Fn(&str) -> Option<(PathBuf, String)>) -> Resolved {
    let mut out = Resolved::default();
    let mut seen: HashSet<String> = HashSet::new();
    // Global goes in every map, when the server has one; missing is fine.
    let mut queue: Vec<(String, bool, bool)> = vec![("global".into(), true, true)];
    queue.extend(requests(doc).into_iter().filter(|r| !r.legacy && !r.name.is_empty()).map(|r| (r.name, false, false)));
    let mut i = 0;
    while i < queue.len() {
        let (id, nested, optional) = queue[i].clone();
        i += 1;
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some((path, text)) = load(&id) else {
            if !optional {
                out.missing.push(id);
            }
            continue;
        };
        let inc_doc = Document::parse(&text);
        let index = FeatureIndex::build(&inc_doc);
        out.definitions.extend(index.definitions.iter().map(|d| (d.ns, d.id.clone())));
        // Their own includes come next, read as part of them.
        for r in requests(&inc_doc).into_iter().filter(|r| !r.legacy && !r.name.is_empty()) {
            queue.push((r.name, true, false));
        }
        out.includes.push(Include { id, path, text, nested });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(id: &str) -> Option<(PathBuf, String)> {
        let text = match id {
            "global" => "<map><include id=\"sound-keys\"/><variables><maxbuildheight id=\"maxbuildheight\"/></variables></map>",
            "sound-keys" => "<map><filters><always id=\"sound-on\"/></filters></map>",
            "gapple" => "<map><filters><holding id=\"holding-gap\"><item>golden apple</item></holding></filters><kits><kit id=\"gap-kit\"/></kits></map>",
            _ => return None,
        };
        Some((PathBuf::from(format!("{id}.xml")), text.to_string()))
    }

    #[test]
    fn includes_bring_their_definitions_and_their_own_includes() {
        let doc = Document::parse("<map><include id=\"gapple\"/><include id=\"nope\"/><include src=\"old.xml\"/></map>");
        let reqs = requests(&doc);
        assert_eq!(reqs.iter().map(|r| (r.name.as_str(), r.legacy)).collect::<Vec<_>>(), [("gapple", false), ("nope", false), ("old.xml", true)]);
        let r = resolve(&doc, &library);
        assert_eq!(r.includes.iter().map(|i| (i.id.as_str(), i.nested)).collect::<Vec<_>>(), [("global", true), ("gapple", false), ("sound-keys", true)]);
        assert_eq!(r.missing, ["nope"]);
        assert!(!r.complete());
        assert!(r.defines(Namespace::Filter, "holding-gap") && r.defines(Namespace::Kit, "gap-kit") && r.defines(Namespace::Filter, "sound-on"));
    }

    #[test]
    fn no_global_is_fine() {
        let doc = Document::parse("<map/>");
        let r = resolve(&doc, &|_| None);
        assert!(r.complete() && r.includes.is_empty());
    }
}
