//! A one-line text field, adapted from GPUI's input example.

use std::ops::Range;

use gpui::{
    App, Bounds, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, GlobalElementId, LayoutId, MouseButton, MouseDownEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, Window, actions, div, fill, point, prelude::*, px, relative, size, AnimationExt as _,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::editor::color;

actions!(
    line_input,
    [
        InputBackspace, InputDelete, InputLeft, InputRight, InputSelectLeft, InputSelectRight, InputHome, InputEnd, InputSelectAll, InputSubmit, InputCopy, InputCut, InputPaste,
        InputWordLeft, InputWordRight, InputSelectWordLeft, InputSelectWordRight, InputSelectHome, InputSelectEnd, InputDeleteWordLeft, InputDeleteToStart
    ]
);

/// One line of text: line breaks (from a pasted paragraph, or a message
/// written over several lines in the XML) become spaces.
pub fn one_line(text: &str) -> String {
    if text.contains(['\n', '\r']) { text.replace("\r\n", " ").replace(['\n', '\r'], " ") } else { text.to_string() }
}

/// The start of the word before byte `at` in `s` (⌥←). Words are runs of
/// letters and digits; spaces, hyphens and dots between them are skipped.
fn prev_word(s: &str, at: usize) -> usize {
    s.split_word_bound_indices().filter(|(i, w)| *i < at && w.chars().any(char::is_alphanumeric)).last().map_or(0, |(i, _)| i)
}

/// The end of the word after byte `at` in `s` (⌥→).
fn next_word(s: &str, at: usize) -> usize {
    s.split_word_bound_indices().map(|(i, w)| (i + w.len(), w)).find(|(e, w)| *e > at && w.chars().any(char::is_alphanumeric)).map_or(s.len(), |(e, _)| e)
}

pub struct LineInput {
    pub focus_handle: FocusHandle,
    pub content: String,
    pub placeholder: SharedString,
    selected: Range<usize>,
    /// The cursor is at the start of the selection (it was made leftwards),
    /// so Shift-arrows move the start and the end stays put.
    reversed: bool,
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
    /// Where a mouse selection started, while the button is held.
    drag_from: Option<usize>,
    /// Monospaced text, for ids and coordinates.
    pub mono: bool,
    /// Text centred in the box while it fits (coordinates in equal cells).
    pub centered: bool,
    /// Says whether the text can be saved. Text it refuses isn't submitted:
    /// the field shakes and shows red (and on blur goes back to what was saved).
    pub validate: Option<std::rc::Rc<dyn Fn(&str) -> bool>>,
    /// Showing the error state, until the text is next edited.
    invalid: bool,
    /// Counts rejections, so each one replays the shake.
    shakes: u64,
}

impl LineInput {
    pub fn new(placeholder: &str, cx: &mut Context<Self>) -> Self {
        LineInput {
            focus_handle: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.to_string().into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            last_line: None,
            last_bounds: None,
            scroll_x: px(0.),
            on_submit: None,
            commit_on_blur: true,
            committed: String::new(),
            had_focus: false,
            blur_sub: None,
            drag_from: None,
            mono: false,
            centered: false,
            validate: None,
            invalid: false,
            shakes: 0,
        }
    }

    pub fn set_content(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = one_line(text);
        self.committed = self.content.clone();
        self.selected = 0..self.content.len();
        self.reversed = false;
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
        self.move_to(at, cx);
    }
    fn right(&mut self, _: &InputRight, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        let at = if self.selected.is_empty() {
            let e = self.selected.end;
            self.content[e..].grapheme_indices(true).nth(1).map_or(self.content.len(), |(i, _)| e + i)
        } else {
            self.selected.end
        };
        self.move_to(at, cx);
    }
    fn delete(&mut self, _: &InputDelete, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        if self.selected.is_empty() {
            let e = self.selected.end;
            let next = self.content[e..].grapheme_indices(true).nth(1).map_or(self.content.len(), |(i, _)| e + i);
            self.selected = self.selected.start..next;
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    /// Where the cursor is: the end of the selection it was made towards.
    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }
    /// Moves the cursor end of the selection, keeping the other end put.
    fn select_to(&mut self, at: usize, cx: &mut Context<Self>) {
        let r = self.clamp(self.selected.clone());
        let anchor = if self.reversed { r.end } else { r.start };
        self.reversed = at < anchor;
        self.selected = anchor.min(at)..anchor.max(at);
        cx.notify();
    }
    fn move_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.selected = at..at;
        self.reversed = false;
        cx.notify();
    }
    fn prev_char(&self, at: usize) -> usize {
        self.content[..at].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
    }
    fn next_char(&self, at: usize) -> usize {
        self.content[at..].grapheme_indices(true).nth(1).map_or(self.content.len(), |(i, _)| at + i)
    }
    /// The start of the word before `at`, as ⌥← goes. Hyphens and dots
    /// split words, so `light-blue-room` is three.
    fn prev_word(&self, at: usize) -> usize {
        prev_word(&self.content, at)
    }
    /// The end of the word after `at`, as ⌥→ goes.
    fn next_word(&self, at: usize) -> usize {
        next_word(&self.content, at)
    }
    fn select_left(&mut self, _: &InputSelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.prev_char(self.clamp_at(self.cursor()));
        self.select_to(at, cx);
    }
    fn select_right(&mut self, _: &InputSelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.next_char(self.clamp_at(self.cursor()));
        self.select_to(at, cx);
    }
    fn word_left(&mut self, _: &InputWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.clamp(self.selected.clone());
        let at = self.prev_word(r.start);
        self.move_to(at, cx);
    }
    fn word_right(&mut self, _: &InputWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.clamp(self.selected.clone());
        let at = self.next_word(r.end);
        self.move_to(at, cx);
    }
    fn select_word_left(&mut self, _: &InputSelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.prev_word(self.clamp_at(self.cursor()));
        self.select_to(at, cx);
    }
    fn select_word_right(&mut self, _: &InputSelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.next_word(self.clamp_at(self.cursor()));
        self.select_to(at, cx);
    }
    fn select_home(&mut self, _: &InputSelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }
    fn select_end(&mut self, _: &InputSelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }
    fn delete_word_left(&mut self, _: &InputDeleteWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        if self.selected.is_empty() {
            self.selected = self.prev_word(self.selected.start)..self.selected.end;
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn delete_to_start(&mut self, _: &InputDeleteToStart, w: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.clamp(self.selected.clone());
        if self.selected.is_empty() {
            self.selected = 0..self.selected.end;
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn clamp_at(&self, at: usize) -> usize {
        self.clamp(at..at).start
    }
    fn home(&mut self, _: &InputHome, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }
    fn end(&mut self, _: &InputEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }
    fn copy(&mut self, _: &InputCopy, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.clamp(self.selected.clone());
        if !r.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(self.content[r].to_string()));
        }
    }
    fn cut(&mut self, _: &InputCut, w: &mut Window, cx: &mut Context<Self>) {
        let r = self.clamp(self.selected.clone());
        if !r.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(self.content[r].to_string()));
            self.replace_text_in_range(None, "", w, cx);
        }
    }
    fn paste(&mut self, _: &InputPaste, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.replace_text_in_range(None, &one_line(&text), w, cx);
        }
    }
    fn select_all(&mut self, _: &InputSelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        self.reversed = false;
        cx.notify();
    }
    fn submit(&mut self, _: &InputSubmit, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.commit(window, cx);
    }

    /// Saves the text, unless `validate` refuses it; then the field shakes.
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let empty = self.content.trim().is_empty();
        if !empty && self.validate.as_ref().is_some_and(|v| !v(self.content.trim())) {
            self.reject(cx);
            return false;
        }
        self.invalid = false;
        self.committed = self.content.clone();
        if let Some(f) = self.on_submit.clone() {
            let text = self.content.clone();
            window.defer(cx, move |window, cx| f(text, window, cx));
        }
        true
    }

    /// Shows the error state: a short shake and a red edge that fades after a moment.
    pub fn reject(&mut self, cx: &mut Context<Self>) {
        self.invalid = true;
        self.shakes += 1;
        let n = self.shakes;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1600)).await;
            let _ = this.update(cx, |this, cx| {
                if this.shakes == n && this.invalid {
                    this.invalid = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Selects all the text, to type over it.
    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        cx.notify();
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
        let text = one_line(text);
        self.committed = text.clone();
        if self.content != text {
            self.content = text;
            self.selected = self.content.len()..self.content.len();
            self.reversed = false;
            self.marked = None;
            cx.notify();
        }
    }
    /// The text position under the pointer.
    fn index_at(&self, x: Pixels) -> Option<usize> {
        let (b, l) = (self.last_bounds.as_ref()?, self.last_line.as_ref()?);
        Some(if self.content.is_empty() { 0 } else { l.closest_index_for_x(x - b.left() + self.scroll_x).min(self.content.len()) })
    }

    /// Click places the cursor, drag or shift-click selects, double-click
    /// selects a word and triple-click the whole line.
    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keep the click from reaching whatever is behind the field.
        cx.stop_propagation();
        window.focus(&self.focus_handle, cx);
        let Some(i) = self.index_at(e.position.x) else { return };
        match e.click_count {
            2 => {
                let words = self.content.split_word_bound_indices();
                let (mut a, mut b) = (i, i);
                for (start, w) in words {
                    if (start..=start + w.len()).contains(&i) && w.chars().any(|c| c.is_alphanumeric()) {
                        (a, b) = (start, start + w.len());
                        break;
                    }
                }
                self.selected = a..b;
                self.reversed = false;
                self.drag_from = None;
            }
            n if n >= 3 => {
                self.selected = 0..self.content.len();
                self.reversed = false;
                self.drag_from = None;
            }
            _ if e.modifiers.shift => {
                let anchor = if self.reversed { self.selected.end } else { self.selected.start };
                self.reversed = i < anchor;
                self.selected = anchor.min(i)..anchor.max(i);
                self.drag_from = Some(anchor);
            }
            _ => {
                self.selected = i..i;
                self.reversed = false;
                self.drag_from = Some(i);
            }
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, e: &gpui::MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.drag_from else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            self.drag_from = None;
            return;
        }
        if let Some(i) = self.index_at(e.position.x) {
            self.selected = from.min(i)..from.max(i);
            self.reversed = i < from;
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
        self.reversed = false;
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
        let text = one_line(text);
        self.invalid = false;
        self.content.replace_range(range.clone(), &text);
        let c = range.start + text.len();
        self.selected = c..c;
        self.reversed = false;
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
                if this.commit_on_blur && this.content != this.committed && !this.commit(window, cx) {
                    // Refused: show what's saved again.
                    this.content = this.committed.clone();
                    this.selected = this.content.len()..this.content.len();
                    this.reversed = false;
                    cx.notify();
                }
            }));
        }
        self.had_focus = focused;
        let edge = if self.invalid { color(crate::theme::ERR) } else if focused { color(crate::theme::ACCENT) } else { color(crate::theme::HAIRLINE_STRONG) };
        let field = div()
            .key_context("LineInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_to_start))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            // The Edit menu sends the editor's actions; a focused text box answers them too.
            .on_action(cx.listener(|this, _: &crate::editor::Copy, w, cx| this.copy(&InputCopy, w, cx)))
            .on_action(cx.listener(|this, _: &crate::editor::Cut, w, cx| this.cut(&InputCut, w, cx)))
            .on_action(cx.listener(|this, _: &crate::editor::Paste, w, cx| this.paste(&InputPaste, w, cx)))
            .on_action(cx.listener(|this, _: &crate::editor::SelectAll, w, cx| this.select_all(&InputSelectAll, w, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &gpui::MouseUpEvent, _, _| this.drag_from = None))
            .h(px(crate::theme::CONTROL_H))
            .px(px(10.))
            .py(px(6.))
            .w_full()
            .rounded(px(crate::theme::R))
            .bg(color(crate::theme::RAISED))
            .border_1()
            .border_color(edge)
            .when(self.invalid, |d| d.bg(crate::theme::alpha(crate::theme::ERR, 0.08)))
            .when(!focused && !self.invalid, |d| d.hover(|s| s.bg(color(crate::theme::RAISED_2))))
            .child(LineElement { input: cx.entity() });
        if self.shakes == 0 {
            return field.into_any_element();
        }
        // A rejection: a quick side-to-side shake that dies away.
        field
            .with_animation(("input-shake", self.shakes as usize), gpui::Animation::new(std::time::Duration::from_millis(crate::motion::SHAKE_MS)), |d, t| d.relative().left(px(crate::motion::shake(t))))
            .into_any_element()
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
        // Shown from its start while not being typed in.
        if empty || !input.focus_handle.is_focused(window) {
            scroll = px(0.);
        }
        // Centred text is a negative scroll: hit-testing, the cursor and painting all follow.
        if input.centered && line.width <= room {
            scroll = -((room - line.width) / 2.);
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

    #[test]
    fn line_breaks_become_spaces() {
        // A message written over two lines in the XML crashed the field.
        assert_eq!(super::one_line("Capture\nthe flag"), "Capture the flag");
        assert_eq!(super::one_line("a\r\nb"), "a b");
        assert_eq!(super::one_line("\"quoted\""), "\"quoted\"");
    }
}

#[cfg(test)]
mod word_tests {
    use super::{next_word, prev_word};

    #[test]
    fn words_split_on_hyphens_and_spaces() {
        let s = "light-blue-wool room";
        // From the end, ⌥← stops at each word's start.
        assert_eq!(prev_word(s, s.len()), 16);
        assert_eq!(prev_word(s, 16), 11);
        assert_eq!(prev_word(s, 11), 6);
        assert_eq!(prev_word(s, 6), 0);
        assert_eq!(prev_word(s, 0), 0);
        // From the start, ⌥→ stops at each word's end.
        assert_eq!(next_word(s, 0), 5);
        assert_eq!(next_word(s, 5), 10);
        assert_eq!(next_word(s, 10), 15);
        assert_eq!(next_word(s, 15), s.len());
        assert_eq!(next_word(s, s.len()), s.len());
        // From inside a word, to that word's ends.
        assert_eq!((prev_word(s, 8), next_word(s, 8)), (6, 10));
    }
}
