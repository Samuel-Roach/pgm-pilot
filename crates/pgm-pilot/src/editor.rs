//! A native multi-line XML editor drawn with GPUI.
//!
//! The text is the single source of truth. Every change, typed or made by a
//! form, is a byte-range edit; after each one the document is re-parsed with
//! `pgm-xml` (about 40 µs for a typical map), and highlighting, the outline
//! and the forms all read from that tree.

use std::ops::Range;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, Hsla, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollEvent, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, actions, div, fill, font, point, prelude::*, px, relative, rgb, size,
};
use pgm_xml::highlight::{Style as Hl, highlight};
use pgm_xml::syntax::LineIndex;
use pgm_xml::{Document, TextEdit, apply_edits};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    xml_editor,
    [
        Backspace, Delete, Left, Right, Up, Down, SelectLeft, SelectRight, SelectUp, SelectDown, Home, End,
        SelectAll, Newline, Indent, Copy, Cut, Paste, Undo, Redo,
    ]
);

pub const LINE_HEIGHT: f32 = 20.;
pub const FONT_SIZE: f32 = 13.;
const GUTTER: f32 = 56.;

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn style_color(s: Hl) -> Hsla {
    match s {
        Hl::Tag => color(0x8fb8d8),
        Hl::AttrName => color(0xc9c2b2),
        Hl::AttrValue => color(0x8fd1a6),
        Hl::Text => color(0xe8e6e1),
        Hl::Comment => color(0x6c7177),
        Hl::Meta => color(0x8a8f95),
        Hl::Error => color(0xef6f6c),
    }
}

#[derive(Clone)]
struct Snapshot {
    text: String,
    selected: Range<usize>,
}

struct Layout {
    bounds: Bounds<Pixels>,
    first_line: usize,
    lines: Vec<ShapedLine>,
}

pub struct XmlEditor {
    pub focus_handle: FocusHandle,
    text: String,
    doc: Document,
    line_index: LineIndex,
    spans: Vec<(Range<usize>, Hl)>,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    scroll_y: Pixels,
    /// Sideways scroll for lines wider than the view.
    scroll_x: Pixels,
    /// Set when the cursor moved, so the next paint scrolls sideways to show it.
    reveal_x: bool,
    /// The widest line painted so far, to limit sideways scrolling.
    widest: Pixels,
    is_selecting: bool,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    layout: Option<Layout>,
    pub path: Option<std::path::PathBuf>,
    pub parse_micros: u128,
    pub dirty: bool,
    /// Shown, selected and copied from, never changed: an include file.
    pub read_only: bool,
}

impl XmlEditor {
    pub fn new(text: String, path: Option<std::path::PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut ed = XmlEditor {
            focus_handle: cx.focus_handle(),
            doc: Document::parse(""),
            line_index: LineIndex::new(""),
            spans: Vec::new(),
            text: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            scroll_y: px(0.),
            scroll_x: px(0.),
            reveal_x: false,
            widest: px(0.),
            is_selecting: false,
            undo: Vec::new(),
            redo: Vec::new(),
            layout: None,
            path,
            parse_micros: 0,
            dirty: false,
            read_only: false,
        };
        ed.set_text_internal(text);
        ed
    }

    #[allow(dead_code)]
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn line_index(&self) -> &LineIndex {
        &self.line_index
    }

    pub fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn set_text_internal(&mut self, text: String) {
        let t = Instant::now();
        self.doc = Document::parse(&text);
        self.parse_micros = t.elapsed().as_micros();
        self.line_index = LineIndex::new(&text);
        self.spans = highlight(&self.doc);
        self.text = text;
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { text: self.text.clone(), selected: self.selected.clone() }
    }

    /// Replaces a range, as typing does. Records undo.
    fn replace(&mut self, range: Range<usize>, new_text: &str, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.undo.push(self.snapshot());
        self.redo.clear();
        let mut text = String::with_capacity(self.text.len() + new_text.len());
        text.push_str(&self.text[..range.start]);
        text.push_str(new_text);
        text.push_str(&self.text[range.end..]);
        self.set_text_internal(text);
        let c = range.start + new_text.len();
        self.selected = c..c;
        self.reversed = false;
        self.dirty = true;
        self.scroll_to_cursor();
        cx.notify();
    }

    /// Applies edits made outside the editor (forms, rename, quick filters).
    /// The cursor moves with the text around it, and it is one undo step.
    pub fn apply_edits(&mut self, edits: &[TextEdit], cx: &mut Context<Self>) {
        self.apply_edits_grouped(edits, true, cx);
    }

    /// Like [`apply_edits`](Self::apply_edits), but only starts a new undo
    /// step when `new_step` is true, so a drag in the 3D view undoes in one go.
    pub fn apply_edits_grouped(&mut self, edits: &[TextEdit], new_step: bool, cx: &mut Context<Self>) {
        if edits.is_empty() || self.read_only {
            return;
        }
        if new_step || self.undo.is_empty() {
            self.undo.push(self.snapshot());
        }
        self.redo.clear();
        let map = |pos: usize| {
            let mut out = pos as isize;
            for e in edits {
                let delta = e.new_text.len() as isize - (e.range.end - e.range.start) as isize;
                if e.range.end <= pos {
                    out += delta;
                } else if e.range.start < pos {
                    out = (e.range.start + e.new_text.len()) as isize + (out - pos as isize);
                }
            }
            out.max(0) as usize
        };
        let (s, e) = (map(self.selected.start), map(self.selected.end));
        let new_text = apply_edits(&self.text, edits);
        self.set_text_internal(new_text);
        let clamp = |p: usize| {
            let mut p = p.min(self.text.len());
            while !self.text.is_char_boundary(p) {
                p -= 1;
            }
            p
        };
        self.selected = clamp(s)..clamp(e.max(s));
        self.dirty = true;
        cx.notify();
    }

    /// Moves the cursor without taking focus, e.g. when the map selects a region.
    pub fn reveal_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let end = range.end.min(self.text.len());
        let start = range.start.min(end);
        self.selected = start..start;
        self.reversed = false;
        let _ = end;
        self.scroll_to_cursor_centered();
        cx.notify();
    }

    /// Moves the cursor (used by the outline and problem list) and scrolls to it.
    pub fn select_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = range;
        self.reversed = false;
        self.scroll_to_cursor_centered();
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn scroll_to_cursor(&mut self) {
        self.reveal_x = true;
        let Some(layout) = &self.layout else { return };
        let (line, _) = self.line_index.line_col(self.cursor());
        let lh = px(LINE_HEIGHT);
        let top = lh * line as f32;
        let height = layout.bounds.size.height;
        if top < self.scroll_y {
            self.scroll_y = top;
        } else if top + lh > self.scroll_y + height {
            self.scroll_y = top + lh - height;
        }
    }

    fn scroll_to_cursor_centered(&mut self) {
        self.reveal_x = true;
        let (line, _) = self.line_index.line_col(self.cursor());
        let height = self.layout.as_ref().map_or(px(600.), |l| l.bounds.size.height);
        let target = px(LINE_HEIGHT) * line as f32 - height * 0.35;
        self.scroll_y = target.max(px(0.));
    }

    fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.line_index.line_start(line);
        let end = if line + 1 < self.line_index.line_count() { self.line_index.line_start(line + 1) - 1 } else { self.text.len() };
        let end = if end > start && self.text.as_bytes()[end - 1] == b'\r' { end - 1 } else { end };
        start..end.max(start)
    }

    fn prev_boundary(&self, offset: usize) -> usize {
        self.text[..offset].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text[offset..].grapheme_indices(true).nth(1).map_or(self.text.len(), |(i, _)| offset + i)
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.scroll_to_cursor();
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        self.scroll_to_cursor();
        cx.notify();
    }

    fn vertical(&self, delta: isize) -> usize {
        let cursor = self.cursor();
        let (line, _) = self.line_index.line_col(cursor);
        let target = (line as isize + delta).clamp(0, self.line_index.line_count() as isize - 1) as usize;
        if target == line {
            return if delta < 0 { 0 } else { self.text.len() };
        }
        let from = self.line_range(line);
        let to = self.line_range(target);
        let col_chars = self.text[from.start..cursor].chars().count();
        let mut off = to.start;
        for (n, (i, _)) in self.text[to.clone()].char_indices().enumerate() {
            if n == col_chars {
                return to.start + i;
            }
            off = to.end;
        }
        off.min(to.end)
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let prev = self.prev_boundary(self.cursor());
            self.selected = prev..self.cursor();
        }
        self.replace(self.selected.clone(), "", cx);
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let next = self.next_boundary(self.cursor());
            self.selected = self.cursor()..next;
        }
        self.replace(self.selected.clone(), "", cx);
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.prev_boundary(self.cursor()) } else { self.selected.start };
        self.move_to(to, cx);
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.next_boundary(self.cursor()) } else { self.selected.end };
        self.move_to(to, cx);
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-1);
        self.move_to(to, cx);
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(1);
        self.move_to(to, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.prev_boundary(self.cursor()), cx);
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor()), cx);
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical(-1), cx);
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertical(1), cx);
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.line_index.line_col(self.cursor());
        let r = self.line_range(line);
        let first_non_ws = r.start + (self.text[r.clone()].len() - self.text[r.clone()].trim_start().len());
        let to = if self.cursor() == first_non_ws { r.start } else { first_non_ws };
        self.move_to(to, cx);
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.line_index.line_col(self.cursor());
        self.move_to(self.line_range(line).end, cx);
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        // Keep the current line's indentation.
        let (line, _) = self.line_index.line_col(self.cursor());
        let r = self.line_range(line);
        let indent: String = self.text[r].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        self.replace(self.selected.clone(), &format!("\n{indent}"), cx);
    }
    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        self.replace(self.selected.clone(), "    ", cx);
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_string()));
        }
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_string()));
            self.replace(self.selected.clone(), "", cx);
        }
    }
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(self.selected.clone(), &text, cx);
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.undo.pop().filter(|_| !self.read_only) {
            self.redo.push(self.snapshot());
            self.set_text_internal(s.text);
            self.selected = s.selected;
            self.dirty = true;
            cx.notify();
        }
    }
    pub fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.redo.pop().filter(|_| !self.read_only) {
            self.undo.push(self.snapshot());
            self.set_text_internal(s.text);
            self.selected = s.selected;
            self.dirty = true;
            cx.notify();
        }
    }
    /// Writes the text to `path`. The world itself is never written.
    pub fn save_to_disk(&mut self, cx: &mut Context<Self>) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Err(std::io::Error::other("no file")) };
        std::fs::write(path, &self.text)?;
        self.dirty = false;
        cx.notify();
        Ok(())
    }

    fn index_for_position(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = &self.layout else { return 0 };
        let rel_y = position.y - layout.bounds.top() + self.scroll_y;
        if rel_y < px(0.) {
            return 0;
        }
        let line = (f32::from(rel_y) / LINE_HEIGHT).floor() as usize;
        if line >= self.line_index.line_count() {
            return self.text.len();
        }
        let r = self.line_range(line);
        let x = position.x - layout.bounds.left() - px(GUTTER) + self.scroll_x;
        match line.checked_sub(layout.first_line).and_then(|i| layout.lines.get(i)) {
            Some(shaped) => r.start + shaped.closest_index_for_x(x.max(px(0.))).min(r.end - r.start),
            None => r.start,
        }
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        self.is_selecting = true;
        let at = self.index_for_position(event.position);
        if event.modifiers.shift {
            self.select_to(at, cx);
        } else if event.click_count >= 2 {
            // Double-click selects a word (an id, a tag name, a number).
            let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':');
            let start = self.text[..at].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(at, |(i, _)| i);
            let end = self.text[at..].char_indices().find(|(_, c)| !is_word(*c)).map_or(self.text.len(), |(i, _)| at + i);
            self.selected = start..end;
            self.reversed = false;
            cx.notify();
        } else {
            self.move_to(at, cx);
        }
    }
    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }
    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            let at = self.index_for_position(event.position);
            self.select_to(at, cx);
        }
    }
    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
        // Shift turns a mouse wheel sideways; trackpads scroll both ways.
        let (dx, dy) = if event.modifiers.shift && delta.x == px(0.) { (delta.y, px(0.)) } else { (delta.x, delta.y) };
        let max = (px(LINE_HEIGHT) * self.line_index.line_count() as f32 - px(LINE_HEIGHT) * 4.).max(px(0.));
        self.scroll_y = (self.scroll_y - dy).clamp(px(0.), max);
        let view = self.layout.as_ref().map_or(px(400.), |l| l.bounds.size.width - px(GUTTER));
        self.scroll_x = (self.scroll_x - dx).clamp(px(0.), (self.widest - view + px(24.)).max(px(0.)));
        cx.notify();
    }

    // UTF-16 conversions for the platform input handler.
    fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())].encode_utf16().count()
    }
    fn from_utf16(&self, offset: usize) -> usize {
        let mut count = 0;
        for (i, c) in self.text.char_indices() {
            if count >= offset {
                return i;
            }
            count += c.len_utf16();
        }
        self.text.len()
    }
    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.from_utf16(r.start)..self.from_utf16(r.end)
    }
    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }
}

impl EntityInputHandler for XmlEditor {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&r);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_string())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range_from_utf16(&r);
        self.reversed = false;
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.text.len()))
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, new_text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = r.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.marked = None;
        self.replace(range, new_text, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        new_text: &str,
        _new_selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = r.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.replace(range.clone(), new_text, cx);
        self.marked = (!new_text.is_empty() && !self.read_only).then(|| range.start..range.start + new_text.len());
    }
    fn bounds_for_range(&mut self, r: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let start = self.from_utf16(r.start);
        let (line, _) = self.line_index.line_col(start);
        let shaped = layout.lines.get(line.checked_sub(layout.first_line)?)?;
        let x = shaped.x_for_index(start - self.line_range(line).start);
        let y = bounds.top() + px(LINE_HEIGHT) * line as f32 - self.scroll_y;
        Some(Bounds::new(point(bounds.left() + px(GUTTER) + x - self.scroll_x, y), size(px(2.), px(LINE_HEIGHT))))
    }
    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.index_for_position(p)))
    }
}

impl Focusable for XmlEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for XmlEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .key_context("XmlEditor")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll))
            .bg(color(crate::theme::BG))
            .child(EditorElement { editor: cx.entity() })
    }
}

struct EditorElement {
    editor: Entity<XmlEditor>,
}

struct Prepainted {
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    numbers: Vec<(Point<Pixels>, ShapedLine)>,
    quads: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    layout_lines: Vec<ShapedLine>,
    first_line: usize,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepainted {
        let ed = self.editor.read(cx);
        let lh = px(LINE_HEIGHT);
        let mono = font(crate::theme::MONO);
        let font_size = px(FONT_SIZE);
        let first_line = (f32::from(ed.scroll_y) / LINE_HEIGHT).floor() as usize;
        let visible = (f32::from(bounds.size.height) / LINE_HEIGHT).ceil() as usize + 1;
        let last_line = (first_line + visible).min(ed.line_index.line_count());
        let cursor = ed.cursor();
        let (cursor_line, _) = ed.line_index.line_col(cursor);
        // Keep the cursor in view sideways after it moves.
        let mut scroll_x = ed.scroll_x;
        if ed.reveal_x && cursor_line >= first_line && cursor_line < last_line {
            let r = ed.line_range(cursor_line);
            let run = TextRun { len: r.end - r.start, font: mono.clone(), color: color(crate::theme::INK), background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(ed.text[r.clone()].to_string().into(), font_size, &[run], None);
            let x = shaped.x_for_index(cursor - r.start);
            let view = bounds.size.width - px(GUTTER) - px(16.);
            if x - scroll_x > view {
                scroll_x = x - view;
            } else if x < scroll_x {
                scroll_x = (x - px(24.)).max(px(0.));
            }
        }
        let text_left = bounds.left() + px(GUTTER) - scroll_x;
        let mut widest = ed.widest;

        let mut out = Prepainted { lines: Vec::new(), numbers: Vec::new(), quads: Vec::new(), cursor: None, layout_lines: Vec::new(), first_line };
        let errors: Vec<Range<usize>> = ed.doc.diagnostics.iter().map(|d| d.range.clone()).collect();

        for line in first_line..last_line {
            let r = ed.line_range(line);
            let y = bounds.top() + lh * line as f32 - ed.scroll_y;

            // Runs: split the line wherever a highlight span or an error range starts or ends.
            let mut cuts = vec![r.start, r.end];
            let first_span = ed.spans.partition_point(|(s, _)| s.end <= r.start);
            for (s, _) in ed.spans[first_span..].iter().take_while(|(s, _)| s.start < r.end) {
                cuts.push(s.start.clamp(r.start, r.end));
                cuts.push(s.end.clamp(r.start, r.end));
            }
            for e in &errors {
                if e.start < r.end && e.end > r.start {
                    cuts.push(e.start.clamp(r.start, r.end));
                    cuts.push(e.end.clamp(r.start, r.end));
                }
            }
            cuts.sort_unstable();
            cuts.dedup();
            let mut runs = Vec::new();
            for w in cuts.windows(2) {
                let (a, b) = (w[0], w[1]);
                if a == b {
                    continue;
                }
                let idx = ed.spans.partition_point(|(s, _)| s.end <= a);
                let style = ed.spans.get(idx).filter(|(s, _)| s.start <= a).map_or(Hl::Text, |(_, st)| *st);
                let has_error = errors.iter().any(|e| e.start <= a && a < e.end.max(e.start + 1));
                runs.push(TextRun {
                    len: b - a,
                    font: mono.clone(),
                    color: style_color(style),
                    background_color: None,
                    underline: has_error.then(|| UnderlineStyle { color: Some(color(crate::theme::ERR)), thickness: px(1.), wavy: true }),
                    strikethrough: None,
                });
            }
            let content: SharedString = ed.text[r.clone()].to_string().into();
            let shaped = window.text_system().shape_line(content, font_size, &runs, None);

            if line == cursor_line {
                out.quads.push(fill(Bounds::new(point(bounds.left(), y), size(bounds.size.width, lh)), color(0x15181b)));
            }
            // Selection on this line.
            let sel = &ed.selected;
            if !sel.is_empty() && sel.start <= r.end && sel.end >= r.start {
                let a = sel.start.max(r.start) - r.start;
                let b = sel.end.min(r.end) - r.start;
                let x0 = shaped.x_for_index(a);
                let mut x1 = shaped.x_for_index(b);
                if sel.end > r.end {
                    x1 += px(6.);
                }
                out.quads.push(fill(Bounds::from_corners(point(text_left + x0, y), point(text_left + x1, y + lh)), color(crate::theme::ACCENT_FILL)));
            }
            if line == cursor_line && sel.is_empty() {
                let x = shaped.x_for_index(cursor - r.start);
                out.cursor = Some(fill(Bounds::new(point(text_left + x, y + px(2.)), size(px(2.), lh - px(4.))), color(crate::theme::ACCENT)));
            }

            let num: SharedString = format!("{}", line + 1).into();
            let num_run = TextRun {
                len: num.len(),
                font: mono.clone(),
                color: if line == cursor_line { color(crate::theme::INK_2) } else { color(crate::theme::INK_3) },
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let num_shaped = window.text_system().shape_line(num, font_size, &[num_run], None);
            let nx = bounds.left() + px(GUTTER - 16.) - num_shaped.width;
            out.numbers.push((point(nx, y), num_shaped));
            widest = widest.max(shaped.width);
            out.lines.push((point(text_left, y), shaped.clone()));
            out.layout_lines.push(shaped);
        }
        self.editor.update(cx, |ed, _| {
            ed.scroll_x = scroll_x;
            ed.reveal_x = false;
            ed.widest = widest;
        });
        out
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        pre: &mut Prepainted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.editor.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.editor.clone()), cx);
        let lh = px(LINE_HEIGHT);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for q in pre.quads.drain(..) {
                window.paint_quad(q);
            }
            for (origin, line) in &pre.numbers {
                let _ = line.paint(*origin, lh, gpui::TextAlign::Left, None, window, cx);
            }
            // Code scrolled sideways stays clear of the line numbers.
            let code = Bounds::from_corners(point(bounds.left() + px(GUTTER - 8.), bounds.top()), bounds.bottom_right());
            window.with_content_mask(Some(ContentMask { bounds: code }), |window| {
                for (origin, line) in &pre.lines {
                    let _ = line.paint(*origin, lh, gpui::TextAlign::Left, None, window, cx);
                }
                if focus.is_focused(window) {
                    if let Some(c) = pre.cursor.take() {
                        window.paint_quad(c);
                    }
                }
            });
        });
        let layout = Layout { bounds, first_line: pre.first_line, lines: std::mem::take(&mut pre.layout_lines) };
        self.editor.update(cx, |ed, _| ed.layout = Some(layout));
    }
}
