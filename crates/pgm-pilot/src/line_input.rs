//! A one-line text field, adapted from GPUI's input example.

use std::ops::Range;

use gpui::{
    App, Bounds, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, GlobalElementId, LayoutId, MouseButton, MouseDownEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::editor::color;

actions!(line_input, [InputBackspace, InputLeft, InputRight, InputSelectAll, InputSubmit]);

pub struct LineInput {
    pub focus_handle: FocusHandle,
    pub content: String,
    pub placeholder: SharedString,
    selected: Range<usize>,
    marked: Option<Range<usize>>,
    last_line: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    /// How far long text is scrolled left so the cursor stays in view.
    scroll_x: Pixels,
    /// Called after Enter, outside this input's update, with the text, and
    /// when focus leaves with the text changed (unless `commit_on_blur` is off).
    pub on_submit: Option<std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>>,
    /// Fields that edit a value save when you click or tab away; inputs that
    /// run an action (add a player, search) wait for Enter.
    pub commit_on_blur: bool,
    /// The text as last saved or shown from the map, to tell if it changed.
    committed: String,
    had_focus: bool,
    blur_sub: Option<gpui::Subscription>,
    /// Monospaced text, for ids and coordinates.
    pub mono: bool,
}

impl LineInput {
    pub fn new(placeholder: &str, cx: &mut Context<Self>) -> Self {
        LineInput {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.to_string().into(),
            selected: 0..0,
            marked: None,
            last_line: None,
            last_bounds: None,
            scroll_x: px(0.),
            on_submit: None,
            commit_on_blur: true,
            committed: String::new(),
            had_focus: false,
            blur_sub: None,
            mono: false,
        }
    }

    pub fn set_content(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.to_string();
        self.committed = self.content.clone();
        self.selected = 0..self.content.len();
        self.marked = None;
        cx.notify();
    }

    /// A byte range clamped to the text and to character boundaries. Ranges
    /// kept from before the text was replaced (the selection, or text being
    /// composed by an input method) can otherwise point past its end.
    fn clamp(&self, r: Range<usize>) -> Range<usize> {
        clamp_range(&self.content, r)
    }

    fn backspace(&mut self, _: &InputBackspace, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        if self.selected.is_empty() {
            let prev = self.content[..self.selected.start].grapheme_indices(true).next_back().map_or(0, |(i, _)| i);
            self.selected = prev..self.selected.end;
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn left(&mut self, _: &InputLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        let at = if self.selected.is_empty() {
            self.content[..self.selected.start].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
        } else {
            self.selected.start
        };
        self.selected = at..at;
        cx.notify();
    }
    fn right(&mut self, _: &InputRight, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        let at = if self.selected.is_empty() {
            let e = self.selected.end;
            self.content[e..].grapheme_indices(true).nth(1).map_or(self.content.len(), |(i, _)| e + i)
        } else {
            self.selected.end
        };
        self.selected = at..at;
        cx.notify();
    }
    fn select_all(&mut self, _: &InputSelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        cx.notify();
    }
    fn submit(&mut self, _: &InputSubmit, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(window, cx);
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.committed = self.content.clone();
        if let Some(f) = self.on_submit.clone() {
            let text = self.content.clone();
            window.defer(cx, move |window, cx| f(text, window, cx));
        }
    }

    /// Updates the text unless the user is typing in it.
    pub fn sync(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        if self.focus_handle.is_focused(window) {
            return;
        }
        // Typed but not yet saved (focus is moving away): keep it for the save.
        if self.content != self.committed && self.commit_on_blur && self.had_focus {
            return;
        }
        self.committed = text.to_string();
        if self.content != text {
            self.content = text.to_string();
            self.selected = self.content.len()..self.content.len();
            self.marked = None;
            cx.notify();
        }
    }
    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        if let (Some(b), Some(l)) = (&self.last_bounds, &self.last_line) {
            let i = if self.content.is_empty() { 0 } else { l.closest_index_for_x(e.position.x - b.left() + self.scroll_x) };
            self.selected = i..i;
            cx.notify();
        }
    }

    fn to16(&self, o: usize) -> usize {
        self.content[..o.min(self.content.len())].encode_utf16().count()
    }
    fn from16(&self, o: usize) -> usize {
        let mut n = 0;
        for (i, c) in self.content.char_indices() {
            if n >= o {
                return i;
            }
            n += c.len_utf16();
        }
        self.content.len()
    }
}

/// `r` limited to `text` and moved back onto character boundaries.
fn clamp_range(text: &str, r: Range<usize>) -> Range<usize> {
    let fix = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (a, b) = (fix(r.start), fix(r.end));
    a.min(b)..a.max(b)
}

impl EntityInputHandler for LineInput {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.clamp(self.from16(r.start)..self.from16(r.end));
        actual.replace(self.to16(range.start)..self.to16(range.end));
        Some(self.content[range].to_string())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.to16(self.selected.start)..self.to16(self.selected.end), reversed: false })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.from16(r.start)..self.from16(r.end));
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to16(self.content.len()))
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.to16(r.start)..self.to16(r.end))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = self.clamp(r.map(|r| self.from16(r.start)..self.from16(r.end)).or(self.marked.clone()).unwrap_or(self.selected.clone()));
        let text = text.replace('\n', "");
        self.content.replace_range(range.clone(), &text);
        let c = range.start + text.len();
        self.selected = c..c;
        self.marked = None;
        cx.notify();
    }
    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, w: &mut Window, cx: &mut Context<Self>) {
        let start = r.as_ref().map(|r| self.from16(r.start)).or(self.marked.as_ref().map(|m| m.start)).unwrap_or(self.selected.start).min(self.content.len());
        self.replace_text_in_range(r, text, w, cx);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
    }
    fn bounds_for_range(&mut self, r: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let l = self.last_line.as_ref()?;
        let x = l.x_for_index(self.from16(r.start)) - self.scroll_x;
        Some(Bounds::new(point(bounds.left() + x, bounds.top()), size(px(2.), bounds.size.height)))
    }
    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let b = self.last_bounds?;
        let l = self.last_line.as_ref()?;
        Some(self.to16(l.closest_index_for_x(p.x - b.left() + self.scroll_x)))
    }
}

impl Focusable for LineInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LineInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        // Save when focus leaves, as Enter would; the listener fires even if
        // this field isn't drawn any more (a tab switch).
        if self.blur_sub.is_none() {
            self.blur_sub = Some(cx.on_blur(&self.focus_handle, window, |this, window, cx| {
                if this.commit_on_blur && this.content != this.committed {
                    this.commit(window, cx);
                }
            }));
        }
        self.had_focus = focused;
        div()
            .key_context("LineInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .h(px(crate::theme::CONTROL_H))
            .px(px(10.))
            .py(px(6.))
            .w_full()
            .rounded(px(crate::theme::R))
            .bg(color(crate::theme::RAISED))
            .border_1()
            .border_color(if focused { color(crate::theme::ACCENT) } else { crate::theme::alpha(crate::theme::RAISED, 0.) })
            .when(!focused, |d| d.hover(|s| s.bg(color(crate::theme::RAISED_2))))
            .child(LineElement { input: cx.entity() })
    }
}

struct LineElement {
    input: Entity<LineInput>,
}

impl Element for LineElement {
    type RequestLayoutState = ();
    type PrepaintState = (Option<ShapedLine>, Option<PaintQuad>);
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = px(18.).into();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let style = window.text_style();
        let (text, col): (SharedString, _) = if input.content.is_empty() {
            (input.placeholder.clone(), color(crate::theme::INK_3))
        } else {
            (input.content.clone().into(), color(crate::theme::INK))
        };
        let (font, font_size) = if input.mono { (gpui::font(crate::theme::MONO), px(12.)) } else { (gpui::font(crate::theme::SANS), px(13.)) };
        let empty = input.content.is_empty();
        let shape = |text: SharedString, window: &mut Window| {
            let run = TextRun { len: text.len(), font: font.clone(), color: col, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(text, font_size, &[run], None)
        };
        let mut line = shape(text.clone(), window);
        // A hint that doesn't fit is cut short with an ellipsis, never drawn outside.
        if empty && line.width > bounds.size.width {
            let mut chars: Vec<char> = text.chars().collect();
            while !chars.is_empty() && line.width > bounds.size.width {
                chars.pop();
                let t: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
                line = shape(t.into(), window);
            }
        }
        // Long text scrolls so the cursor stays inside the box.
        let cursor = if empty { px(0.) } else { line.x_for_index(input.selected.end.min(input.content.len())) };
        let mut scroll = input.scroll_x;
        let room = (bounds.size.width - px(2.)).max(px(0.));
        if cursor - scroll > room {
            scroll = cursor - room;
        }
        if cursor < scroll {
            scroll = cursor;
        }
        scroll = scroll.min((line.width - room).max(px(0.))).max(px(0.));
        if empty {
            scroll = px(0.);
        }
        let left = bounds.left() - scroll;
        let quad = if input.selected.is_empty() {
            fill(Bounds::new(point(left + cursor, bounds.top()), size(px(1.5), px(16.))), color(crate::theme::ACCENT))
        } else {
            fill(
                Bounds::from_corners(
                    point(left + line.x_for_index(input.selected.start), bounds.top()),
                    point(left + line.x_for_index(input.selected.end), bounds.top() + px(16.)),
                ),
                color(crate::theme::ACCENT_FILL),
            )
        };
        let _ = style;
        self.input.update(cx, |i, _| i.scroll_x = scroll);
        (Some(line), Some(quad))
    }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), pre: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        let focus = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let focused = focus.is_focused(window);
        let selecting = !self.input.read(cx).selected.is_empty();
        let scroll = self.input.read(cx).scroll_x;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(q) = pre.1.take() {
                if focused || selecting {
                    window.paint_quad(q);
                }
            }
            if let Some(line) = &pre.0 {
                let _ = line.paint(point(bounds.left() - scroll, bounds.top()), px(16.), gpui::TextAlign::Left, None, window, cx);
            }
        });
        if let Some(line) = pre.0.take() {
            self.input.update(cx, |i, _| {
                i.last_line = Some(line);
                i.last_bounds = Some(bounds);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clamp_range;

    #[test]
    fn stale_ranges_are_clamped() {
        // The crash: a cursor at 3 left over after the text was emptied.
        assert_eq!(clamp_range("", 3..3), 0..0);
        assert_eq!(clamp_range("ab", 1..9), 1..2);
        assert_eq!(clamp_range("é", 1..1), 0..0);
        assert_eq!(clamp_range("abc", 2..1), 1..2);
        let mut s = String::new();
        let r = clamp_range(&s, 0..3);
        s.replace_range(r, "iron");
        assert_eq!(s, "iron");
    }
}
