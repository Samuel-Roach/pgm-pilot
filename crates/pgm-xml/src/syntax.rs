//! A lossless, error-tolerant XML syntax tree.
//!
//! Every node stores byte ranges into the original text, so the document
//! always prints back exactly as it was read, comments, whitespace and
//! mistakes included. Parsing never fails: problems become [`Diagnostic`]s
//! and the tree covers as much as it can, which is what an editor needs
//! while the user is halfway through typing.

use std::borrow::Cow;
use std::ops::Range;

/// Index of a node in [`Document::nodes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Element,
    Text,
    Comment,
    CData,
    /// `<?xml ...?>` and other processing instructions.
    ProcessingInstruction,
    /// `<!DOCTYPE ...>` and other `<!...>` declarations.
    Declaration,
    /// Text that could not be part of the tree, such as an end tag with no start tag.
    Stray,
}

#[derive(Debug, Clone)]
pub struct Attr {
    /// The attribute name.
    pub name: Range<usize>,
    /// The value without its quotes. `None` when the attribute has no `=value`.
    pub value: Option<Range<usize>>,
    /// The whole attribute, from the name to the closing quote.
    pub range: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct ElementData {
    pub name: Range<usize>,
    /// From `<` to the `>` or `/>` that ends the start tag.
    pub start_tag: Range<usize>,
    pub attrs: Vec<Attr>,
    pub self_closing: bool,
    /// From `</` to `>`, when the element has a matching end tag.
    pub end_tag: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    /// Everything the node covers, from its first to its last byte.
    pub range: Range<usize>,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub element: Option<ElementData>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub range: Range<usize>,
    pub severity: Severity,
    pub message: String,
}

/// A parsed document. Holds its own copy of the text.
#[derive(Debug, Clone)]
pub struct Document {
    pub text: String,
    pub nodes: Vec<Node>,
    pub roots: Vec<NodeId>,
    pub diagnostics: Vec<Diagnostic>,
}

fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80
}

fn is_name_char(b: u8) -> bool {
    is_name_start(b) || b.is_ascii_digit() || b == b'-' || b == b'.'
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    nodes: Vec<Node>,
    roots: Vec<NodeId>,
    stack: Vec<NodeId>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Parser<'a> {
    fn error(&mut self, range: Range<usize>, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic { range, severity: Severity::Error, message: message.into() });
    }

    fn push(&mut self, kind: NodeKind, range: Range<usize>, element: Option<ElementData>) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        let parent = self.stack.last().copied();
        self.nodes.push(Node { kind, range, parent, children: Vec::new(), element });
        match parent {
            Some(p) => self.nodes[p.0 as usize].children.push(id),
            None => self.roots.push(id),
        }
        id
    }

    fn find(&self, from: usize, needle: &str) -> Option<usize> {
        self.src[from..].find(needle).map(|i| from + i)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn read_name(&mut self) -> Range<usize> {
        let start = self.pos;
        if self.pos < self.bytes.len() && is_name_start(self.bytes[self.pos]) {
            self.pos += 1;
            while self.pos < self.bytes.len() && is_name_char(self.bytes[self.pos]) {
                self.pos += 1;
            }
        }
        start..self.pos
    }

    /// Reads a construct that ends with `close`, such as a comment.
    fn delimited(&mut self, kind: NodeKind, close: &str, what: &str) {
        let start = self.pos;
        let end = match self.find(start + 2, close) {
            Some(i) => i + close.len(),
            None => {
                self.error(start..self.bytes.len(), format!("{what} is not closed"));
                self.bytes.len()
            }
        };
        self.pos = end;
        self.push(kind, start..end, None);
    }

    fn close_until(&mut self, depth: usize, at: usize) {
        while self.stack.len() > depth {
            let id = self.stack.pop().unwrap();
            let node = &mut self.nodes[id.0 as usize];
            node.range.end = at;
            let name = node.element.as_ref().unwrap().name.clone();
            let msg = format!("<{}> is not closed", &self.src[name.clone()]);
            self.error(name, msg);
        }
    }

    fn end_tag(&mut self) {
        let start = self.pos;
        self.pos += 2;
        let name = self.read_name();
        self.skip_ws();
        let end = if self.pos < self.bytes.len() && self.bytes[self.pos] == b'>' {
            self.pos += 1;
            self.pos
        } else {
            self.error(start..self.pos, "end tag is missing `>`");
            self.pos
        };
        let name_text = &self.src[name.clone()];
        let found = self
            .stack
            .iter()
            .rposition(|id| &self.src[self.nodes[id.0 as usize].element.as_ref().unwrap().name.clone()] == name_text);
        match found {
            Some(depth) => {
                self.close_until(depth + 1, start);
                let id = self.stack.pop().unwrap();
                let node = &mut self.nodes[id.0 as usize];
                node.range.end = end;
                node.element.as_mut().unwrap().end_tag = Some(start..end);
            }
            None => {
                let msg = format!("</{name_text}> has no matching start tag");
                self.error(start..end, msg);
                self.push(NodeKind::Stray, start..end, None);
            }
        }
    }

    fn start_tag(&mut self) {
        let start = self.pos;
        self.pos += 1;
        let name = self.read_name();
        let mut attrs: Vec<Attr> = Vec::new();
        let mut self_closing = false;
        let mut tag_closed = false;
        loop {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            match self.bytes[self.pos] {
                b'>' => {
                    self.pos += 1;
                    tag_closed = true;
                    break;
                }
                b'/' if self.bytes.get(self.pos + 1) == Some(&b'>') => {
                    self.pos += 2;
                    self_closing = true;
                    tag_closed = true;
                    break;
                }
                b'<' => break,
                b if is_name_start(b) => {
                    let attr_name = self.read_name();
                    let mut range = attr_name.clone();
                    let after_name = self.pos;
                    self.skip_ws();
                    let mut value = None;
                    if self.pos < self.bytes.len() && self.bytes[self.pos] == b'=' {
                        self.pos += 1;
                        self.skip_ws();
                        match self.bytes.get(self.pos) {
                            Some(&q) if q == b'"' || q == b'\'' => {
                                let vstart = self.pos + 1;
                                match self.src[vstart..].find(q as char) {
                                    Some(i) => {
                                        value = Some(vstart..vstart + i);
                                        self.pos = vstart + i + 1;
                                    }
                                    None => {
                                        let end = self.src[vstart..].find(['<', '>']).map_or(self.bytes.len(), |i| vstart + i);
                                        self.error(attr_name.start..end, "attribute value is missing its closing quote");
                                        value = Some(vstart..end);
                                        self.pos = end;
                                    }
                                }
                            }
                            _ => {
                                let vstart = self.pos;
                                while self.pos < self.bytes.len()
                                    && !self.bytes[self.pos].is_ascii_whitespace()
                                    && !matches!(self.bytes[self.pos], b'>' | b'<')
                                    && !(self.bytes[self.pos] == b'/' && self.bytes.get(self.pos + 1) == Some(&b'>'))
                                {
                                    self.pos += 1;
                                }
                                self.error(attr_name.start..self.pos, "attribute value must be in quotes");
                                value = Some(vstart..self.pos);
                            }
                        }
                    } else {
                        self.pos = after_name;
                        self.error(attr_name.clone(), "attribute has no value");
                    }
                    range.end = self.pos;
                    let new_name = &self.src[attr_name.clone()];
                    if attrs.iter().any(|a| &self.src[a.name.clone()] == new_name) {
                        let msg = format!("attribute `{new_name}` appears twice");
                        self.error(attr_name.clone(), msg);
                    }
                    attrs.push(Attr { name: attr_name, value, range });
                }
                _ => {
                    let bad = self.pos;
                    let ch_len = self.src[bad..].chars().next().map_or(1, |c| c.len_utf8());
                    self.pos += ch_len;
                    self.error(bad..self.pos, "unexpected character in tag");
                }
            }
        }
        if name.is_empty() {
            self.error(start..self.pos, "tag has no name");
        }
        if !tag_closed {
            self.error(start..self.pos, "start tag is not closed");
            // Treat it as empty so it does not swallow the rest of the file.
            self_closing = true;
        }
        let element = ElementData { name, start_tag: start..self.pos, attrs, self_closing, end_tag: None };
        let id = self.push(NodeKind::Element, start..self.pos, Some(element));
        if !self_closing {
            self.stack.push(id);
        }
    }

    fn run(mut self) -> Document {
        while self.pos < self.bytes.len() {
            let rest = &self.src[self.pos..];
            if rest.starts_with("<!--") {
                self.delimited(NodeKind::Comment, "-->", "comment");
            } else if rest.starts_with("<![CDATA[") {
                self.delimited(NodeKind::CData, "]]>", "CDATA section");
            } else if rest.starts_with("<?") {
                self.delimited(NodeKind::ProcessingInstruction, "?>", "processing instruction");
            } else if rest.starts_with("<!") {
                self.delimited(NodeKind::Declaration, ">", "declaration");
            } else if rest.starts_with("</") {
                self.end_tag();
            } else if rest.starts_with('<') && rest.len() > 1 && is_name_start(rest.as_bytes()[1]) {
                self.start_tag();
            } else {
                let start = self.pos;
                // A lone `<` that starts nothing is text, but worth flagging.
                if rest.starts_with('<') {
                    self.error(start..start + 1, "`<` must be written `&lt;` in text");
                    self.pos += 1;
                }
                self.pos = self.find(self.pos, "<").unwrap_or(self.bytes.len());
                self.push(NodeKind::Text, start..self.pos, None);
            }
        }
        let end = self.bytes.len();
        self.close_until(0, end);
        Document { text: self.src.to_string(), nodes: self.nodes, roots: self.roots, diagnostics: self.diagnostics }
    }
}

impl Document {
    pub fn parse(text: &str) -> Document {
        Parser {
            src: text,
            bytes: text.as_bytes(),
            pos: 0,
            nodes: Vec::new(),
            roots: Vec::new(),
            stack: Vec::new(),
            diagnostics: Vec::new(),
        }
        .run()
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    pub fn slice(&self, range: Range<usize>) -> &str {
        &self.text[range]
    }

    /// The element's tag name, or `None` for non-elements.
    pub fn name(&self, id: NodeId) -> Option<&str> {
        self.node(id).element.as_ref().map(|e| &self.text[e.name.clone()])
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<&Attr> {
        self.node(id).element.as_ref()?.attrs.iter().find(|a| &self.text[a.name.clone()] == name)
    }

    /// The attribute's value with entities decoded.
    pub fn attr_value(&self, id: NodeId, name: &str) -> Option<Cow<'_, str>> {
        let r = self.attr(id, name)?.value.clone()?;
        Some(unescape(&self.text[r]))
    }

    /// All element nodes, in document order.
    pub fn elements(&self) -> impl Iterator<Item = NodeId> + '_ {
        (0..self.nodes.len() as u32).map(NodeId).filter(|&id| self.node(id).kind == NodeKind::Element)
    }

    pub fn child_elements(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.node(id).children.iter().copied().filter(|&c| self.node(c).kind == NodeKind::Element)
    }

    /// The first top-level element, normally `<map>`.
    pub fn root_element(&self) -> Option<NodeId> {
        self.roots.iter().copied().find(|&id| self.node(id).kind == NodeKind::Element)
    }

    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.node(id).parent, |&p| self.node(p).parent)
    }

    /// The range between the start and end tags, when the element has both.
    pub fn content_range(&self, id: NodeId) -> Option<Range<usize>> {
        let e = self.node(id).element.as_ref()?;
        Some(e.start_tag.end..e.end_tag.as_ref()?.start)
    }

    /// The element's text, when its only content is text (for example `<name>Harbour</name>`).
    pub fn simple_text(&self, id: NodeId) -> Option<Cow<'_, str>> {
        let children = &self.node(id).children;
        if children.iter().any(|&c| self.node(c).kind != NodeKind::Text) {
            return None;
        }
        Some(unescape(&self.text[self.content_range(id)?]))
    }

    /// The innermost element whose range contains `offset`.
    pub fn element_at(&self, offset: usize) -> Option<NodeId> {
        let mut found = None;
        let mut level: Vec<NodeId> = self.roots.clone();
        loop {
            let hit = level.iter().copied().find(|&id| {
                let n = self.node(id);
                n.kind == NodeKind::Element && n.range.start <= offset && offset < n.range.end.max(n.range.start + 1)
            });
            match hit {
                Some(id) => {
                    found = Some(id);
                    level = self.node(id).children.clone();
                }
                None => return found,
            }
        }
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.severity == Severity::Error)
    }
}

/// Decodes `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and numeric character references.
pub fn unescape(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(semi) = rest.find(';').filter(|&j| j <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Escapes text for use inside a double-quoted attribute value.
pub fn escape_attr(s: &str) -> Cow<'_, str> {
    if !s.contains(['&', '<', '"']) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;"))
}

/// Escapes text for use as element content.
pub fn escape_text(s: &str) -> Cow<'_, str> {
    if !s.contains(['&', '<']) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.replace('&', "&amp;").replace('<', "&lt;"))
}

/// Converts byte offsets to zero-based line and column numbers.
pub struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        LineIndex { starts }
    }

    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|&s| s <= offset) - 1;
        (line, offset - self.starts[line])
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.starts[line.min(self.starts.len() - 1)]
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }
}
