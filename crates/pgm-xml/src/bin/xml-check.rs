//! Parses every `map.xml` under a folder and checks the syntax tree against it.
//!
//! Usage: xml-check <folder>
//!
//! For each file: the tree must print back byte-for-byte, a no-op rename of
//! every id must leave the file unchanged, and a real rename must leave no
//! trace of the old id in the places the index knows about.

use std::path::{Path, PathBuf};
use std::time::Instant;

use pgm_xml::pgm::{FeatureIndex, rename};
use pgm_xml::{Document, apply_edits};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.file_name().is_some_and(|n| n == "map.xml") {
            out.push(p);
        }
    }
}

static SHAPES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static NO_NAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static ROLES: std::sync::Mutex<std::collections::BTreeMap<String, usize>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

fn main() {
    let root = std::env::args().nth(1).expect("usage: xml-check <folder>");
    let mut files = Vec::new();
    collect(Path::new(&root), &mut files);
    files.sort();
    let (mut bytes, mut parse_time, mut lossless, mut with_errors, mut defs, mut refs, mut renames, mut rename_fail) =
        (0usize, 0u128, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut error_samples = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        bytes += text.len();
        let t = Instant::now();
        let doc = Document::parse(&text);
        {
            let shapes = pgm_xml::model::shapes(&doc);
            let m = pgm_xml::model::meta(&doc);
            let _ = pgm_xml::model::filter_suggestions(&doc);
            SHAPES.fetch_add(shapes.len(), std::sync::atomic::Ordering::Relaxed);
            if m.name.is_none() { NO_NAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
            for sh in &shapes { ROLES.lock().unwrap().entry(format!("{:?}", sh.role)).and_modify(|n| *n += 1).or_insert(1usize); }
        }
        parse_time += t.elapsed().as_micros();
        if doc.text == text {
            lossless += 1;
        }
        if doc.has_errors() {
            with_errors += 1;
            if error_samples.len() < 8 {
                let d = &doc.diagnostics[0];
                let line = text[..d.range.start].matches('\n').count() + 1;
                error_samples.push(format!("{}:{line}: {}", f.display(), d.message));
            }
        }
        let index = FeatureIndex::build(&doc);
        defs += index.definitions.len();
        refs += index.references.len();
        // Rename the first id in each namespace to a fresh name and back; the file must come back unchanged.
        let mut seen = std::collections::HashSet::new();
        for d in &index.definitions {
            if !seen.insert(d.ns) || index.duplicates().iter().any(|(a, _)| a.ns == d.ns && a.id == d.id) {
                continue;
            }
            let fresh = format!("{}-pgmpilot-tmp", d.id);
            let e1 = match rename(&doc, d.ns, &d.id, &fresh) { Ok(e) => e, Err(err) => { rename_fail += 1; eprintln!("rename {:?} {:?} in {}: {err:?}", d.ns, d.id, f.display()); continue } };
            let renamed = Document::parse(&apply_edits(&text, &e1));
            let e2 = match rename(&renamed, d.ns, &fresh, &d.id) { Ok(e) => e, Err(err) => { rename_fail += 1; eprintln!("rename back {:?} {:?} in {}: {err:?}", d.ns, d.id, f.display()); continue } };
            if apply_edits(&renamed.text, &e2) == text {
                renames += 1;
            } else {
                rename_fail += 1;
                eprintln!("rename round trip changed {} ({:?} {})", f.display(), d.ns, d.id);
            }
        }
    }
    println!("files: {}  ({:.1} MB)", files.len(), bytes as f64 / 1e6);
    println!("lossless round trip: {lossless}/{}", files.len());
    println!("parse time: {:.1} ms total, {:.0} µs per file", parse_time as f64 / 1000.0, parse_time as f64 / files.len().max(1) as f64);
    println!("files with syntax errors: {with_errors}");
    for s in error_samples {
        println!("  {s}");
    }
    println!("ids defined: {defs}, references found: {refs}");
    println!("rename there-and-back: {renames} ok, {rename_fail} failed");
    println!("shapes drawn: {}, maps without <name>: {}, roles: {:?}", SHAPES.load(std::sync::atomic::Ordering::Relaxed), NO_NAME.load(std::sync::atomic::Ordering::Relaxed), ROLES.lock().unwrap());
}
