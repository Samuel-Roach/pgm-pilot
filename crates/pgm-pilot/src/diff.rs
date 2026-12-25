//! What changed in map.xml since it was opened (FR-31): changed lines with a
//! little context, and the same as a unified diff to paste into a pull request.

use similar::{ChangeTag, TextDiff};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: Kind,
    /// 1-based line numbers in the opened and current text.
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
    /// Where the line starts in the current text (for a removed line, where it was).
    pub offset: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Runs of changed lines with up to three unchanged lines either side.
    pub hunks: Vec<Vec<Line>>,
    pub added: usize,
    pub removed: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added == 0 && self.removed == 0
    }
}

const CONTEXT: usize = 3;

pub fn changes(old: &str, new: &str) -> Changes {
    let diff = TextDiff::from_lines(old, new);
    // Byte offset of each line start in the current text.
    let mut starts = vec![0];
    starts.extend(new.match_indices('\n').map(|(i, _)| i + 1));
    let at = |line: usize| starts.get(line).copied().unwrap_or(new.len());
    let mut out = Changes::default();
    for group in diff.grouped_ops(CONTEXT) {
        let mut hunk = Vec::new();
        for op in &group {
            for c in diff.iter_changes(op) {
                let kind = match c.tag() {
                    ChangeTag::Equal => Kind::Same,
                    ChangeTag::Insert => {
                        out.added += 1;
                        Kind::Added
                    }
                    ChangeTag::Delete => {
                        out.removed += 1;
                        Kind::Removed
                    }
                };
                let offset = match (c.new_index(), kind) {
                    (Some(n), _) => at(n),
                    // A removed line sits where the next current line starts.
                    (None, _) => at(op.new_range().start),
                };
                let text = c.value().trim_end_matches(['\n', '\r']).to_string();
                hunk.push(Line { kind, old: c.old_index().map(|i| i + 1), new: c.new_index().map(|i| i + 1), text, offset });
            }
        }
        out.hunks.push(hunk);
    }
    out
}

/// A unified diff, `git diff` style, of map.xml.
pub fn unified(old: &str, new: &str) -> String {
    TextDiff::from_lines(old, new).unified_diff().context_radius(CONTEXT).header("a/map.xml", "b/map.xml").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_lines_with_context() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n";
        let new = "a\nb\nc\nd\nE\nf\ng\nh\ni\nj\nk\n";
        let c = changes(old, new);
        assert_eq!((c.added, c.removed), (2, 1));
        assert_eq!(c.hunks.len(), 1, "changes 5 lines apart share a hunk");
        let first = &c.hunks[0];
        let removed = first.iter().find(|l| l.kind == Kind::Removed).unwrap();
        let added = first.iter().find(|l| l.kind == Kind::Added).unwrap();
        assert_eq!((removed.text.as_str(), removed.old, added.text.as_str(), added.new), ("e", Some(5), "E", Some(5)));
        assert_eq!(&new[added.offset..added.offset + 1], "E");
        assert!(changes(old, old).is_empty());
        let u = unified(old, new);
        assert!(u.starts_with("--- a/map.xml\n+++ b/map.xml\n@@") && u.contains("-e\n+E\n"), "{u}");
    }
}
