//! Text edits: the only way the tree changes. An edit replaces a byte range,
//! so everything outside it (comments, indentation, attribute order) stays
//! exactly as the user wrote it.

use std::ops::Range;

use crate::syntax::{Document, NodeId, escape_attr, escape_text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub new_text: String,
}

impl TextEdit {
    pub fn replace(range: Range<usize>, new_text: impl Into<String>) -> Self {
        TextEdit { range, new_text: new_text.into() }
    }

    pub fn insert(at: usize, new_text: impl Into<String>) -> Self {
        TextEdit { range: at..at, new_text: new_text.into() }
    }
}

/// Applies non-overlapping edits. Edits may be given in any order.
pub fn apply_edits(text: &str, edits: &[TextEdit]) -> String {
    let mut sorted: Vec<&TextEdit> = edits.iter().collect();
    sorted.sort_by_key(|e| (e.range.start, e.range.end));
    for pair in sorted.windows(2) {
        assert!(pair[0].range.end <= pair[1].range.start, "edits overlap: {:?} and {:?}", pair[0].range, pair[1].range);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for e in sorted {
        out.push_str(&text[last..e.range.start]);
        out.push_str(&e.new_text);
        last = e.range.end;
    }
    out.push_str(&text[last..]);
    out
}

/// Sets an attribute's value, adding the attribute at the end of the start tag if it is missing.
pub fn set_attr(doc: &Document, element: NodeId, name: &str, value: &str) -> Option<TextEdit> {
    let data = doc.node(element).element.as_ref()?;
    let escaped = escape_attr(value);
    if let Some(attr) = doc.attr(element, name) {
        return Some(match &attr.value {
            Some(v) => TextEdit::replace(v.clone(), escaped),
            None => TextEdit::replace(attr.range.clone(), format!("{name}=\"{escaped}\"")),
        });
    }
    let tag = &data.start_tag;
    let close_len = if data.self_closing { 2 } else { 1 };
    // Insert before `>` or `/>`, keeping any space the user had there.
    let mut at = tag.end.saturating_sub(close_len);
    let trailing_ws = doc.text[..at].len() - doc.text[..at].trim_end().len();
    at -= trailing_ws;
    Some(TextEdit::insert(at, format!(" {name}=\"{escaped}\"")))
}

/// Removes an attribute and the whitespace before it.
pub fn remove_attr(doc: &Document, element: NodeId, name: &str) -> Option<TextEdit> {
    let attr = doc.attr(element, name)?;
    let before = &doc.text[..attr.range.start];
    let ws = before.len() - before.trim_end().len();
    Some(TextEdit::replace(attr.range.start - ws..attr.range.end, ""))
}

/// Replaces the text content of an element such as `<name>…</name>`.
pub fn set_text(doc: &Document, element: NodeId, text: &str) -> Option<TextEdit> {
    let range = doc.content_range(element)?;
    Some(TextEdit::replace(range, escape_text(text)))
}

/// The indentation (leading spaces or tabs) of the line `offset` is on.
pub fn indent_at(text: &str, offset: usize) -> &str {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[line_start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The indent unit used by the document (two spaces, four spaces or a tab), guessed from `<map>`'s children.
pub fn indent_unit(doc: &Document) -> String {
    if let Some(root) = doc.root_element() {
        if let Some(child) = doc.child_elements(root).next() {
            let ind = indent_at(&doc.text, doc.node(child).range.start);
            if !ind.is_empty() {
                return ind.to_string();
            }
        }
    }
    "    ".to_string()
}

/// Inserts `snippet` (one or more lines, not indented) as the last child of `parent`,
/// indented one level deeper than `parent`.
pub fn append_child(doc: &Document, parent: NodeId, snippet: &str) -> Option<TextEdit> {
    let data = doc.node(parent).element.as_ref()?;
    let unit = indent_unit(doc);
    let parent_indent = indent_at(&doc.text, data.start_tag.start).to_string();
    let child_indent = format!("{parent_indent}{unit}");
    let body: String = snippet.lines().map(|l| format!("{child_indent}{l}\n")).collect();
    match &data.end_tag {
        Some(end) => {
            // Insert at the start of the end tag's line when it sits on its own line.
            let line_start = doc.text[..end.start].rfind('\n').map_or(0, |i| i + 1);
            if doc.text[line_start..end.start].trim().is_empty() {
                Some(TextEdit::insert(line_start, body))
            } else {
                Some(TextEdit::insert(end.start, format!("\n{body}{parent_indent}")))
            }
        }
        None => {
            // `<parent/>` becomes `<parent>…</parent>`.
            let name = doc.name(parent)?;
            let open = doc.text[data.start_tag.clone()].trim_end_matches("/>").trim_end().to_string();
            Some(TextEdit::replace(data.start_tag.clone(), format!("{open}>\n{body}{parent_indent}</{name}>")))
        }
    }
}
