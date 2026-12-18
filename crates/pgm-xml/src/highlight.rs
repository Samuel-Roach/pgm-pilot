//! Syntax-highlighting spans, computed from the tree so they always agree with the parser.

use std::ops::Range;

use crate::syntax::{Document, NodeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// `<`, `</`, `>`, `/>` and the tag name.
    Tag,
    AttrName,
    AttrValue,
    Text,
    Comment,
    Meta,
    Error,
}

/// Non-overlapping, ordered spans covering the styled parts of the text.
pub fn highlight(doc: &Document) -> Vec<(Range<usize>, Style)> {
    let mut spans = Vec::new();
    for node in &doc.nodes {
        match node.kind {
            NodeKind::Comment => spans.push((node.range.clone(), Style::Comment)),
            NodeKind::CData | NodeKind::Text => spans.push((node.range.clone(), Style::Text)),
            NodeKind::ProcessingInstruction | NodeKind::Declaration => spans.push((node.range.clone(), Style::Meta)),
            NodeKind::Stray => spans.push((node.range.clone(), Style::Error)),
            NodeKind::Element => {
                let e = node.element.as_ref().unwrap();
                spans.push((e.start_tag.start..e.name.end, Style::Tag));
                for a in &e.attrs {
                    spans.push((a.name.clone(), Style::AttrName));
                    if let Some(v) = &a.value {
                        // Include the quotes.
                        let start = v.start.saturating_sub(1).max(a.name.end);
                        let end = (v.end + 1).min(e.start_tag.end).max(v.end);
                        spans.push((start..end, Style::AttrValue));
                    }
                }
                let close = if e.self_closing { 2 } else { 1 };
                let tail = e.start_tag.end.saturating_sub(close);
                if doc.text.get(tail..e.start_tag.end).is_some_and(|t| t == ">" || t == "/>") {
                    spans.push((tail..e.start_tag.end, Style::Tag));
                }
                if let Some(end) = &e.end_tag {
                    spans.push((end.clone(), Style::Tag));
                }
            }
        }
    }
    spans.sort_by_key(|(r, _)| (r.start, r.end));
    // Drop overlaps (a malformed tag can produce them); earlier spans win.
    let mut out: Vec<(Range<usize>, Style)> = Vec::with_capacity(spans.len());
    for (r, s) in spans {
        if out.last().is_none_or(|(prev, _)| prev.end <= r.start) && r.start < r.end {
            out.push((r, s));
        }
    }
    out
}
