//! Design tokens and the small controls built from them.
//!
//! Tokens first: one background, one surface, one raised fill, hairlines, three
//! inks and a single accent; a 4px spacing scale and one corner radius. Type is
//! IBM Plex: Serif SemiBold for headings, Sans for everything else, Mono for
//! XML, ids and coordinates. Layout is separated by whitespace and hairlines,
//! not boxes; there are no uppercase eyebrow labels.

use gpui::{Div, FontWeight, Hsla, SharedString, Stateful, div, prelude::*, px};

use crate::icons::icon;
pub use crate::editor::color;

// --- Type ------------------------------------------------------------------

pub const HEAD: &str = "IBM Plex Serif";
pub const SANS: &str = "IBM Plex Sans";
pub const MONO: &str = "IBM Plex Mono";

/// The bundled fonts, registered at start-up.
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSerif-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
];

// --- Colour tokens -----------------------------------------------------------

/// The window.
pub const BG: u32 = 0x0e1012;
/// Side panels and bars.
pub const SURFACE: u32 = 0x14171a;
/// Inputs, menus and hover fills.
pub const RAISED: u32 = 0x1c2024;
/// Pressed and open controls.
pub const RAISED_2: u32 = 0x23282d;
pub const HAIRLINE: u32 = 0x23272b;
pub const HAIRLINE_STRONG: u32 = 0x30353a;
/// Dashed outlines: values that aren't set here, and things you can add.
pub const DASH: u32 = 0x3a4046;
/// Primary text.
pub const INK: u32 = 0xe8e6e1;
/// Secondary text: labels, summaries.
pub const INK_2: u32 = 0xa4a8ad;
/// Tertiary text: placeholders, disabled.
pub const INK_3: u32 = 0x6c7177;
/// The one accent: selection, focus, primary action, success.
pub const ACCENT: u32 = 0x5fcf8f;
pub const ON_ACCENT: u32 = 0x07140c;
/// The accent mixed 14% into the surface, for selected rows.
pub const ACCENT_FILL: u32 = 0x1e312a;
/// Semantic: something is wrong.
pub const ERR: u32 = 0xef6f6c;
/// Semantic: worth a look.
pub const WARN: u32 = 0xe2c46b;

// Older names, mapped onto the tokens.
pub const BORDER: u32 = HAIRLINE;
pub const TEXT: u32 = INK;
pub const SOFT: u32 = INK;
pub const MUTED: u32 = INK_2;

// --- Spacing and shape ---------------------------------------------------------

pub const S1: f32 = 4.;
pub const S2: f32 = 8.;
pub const S3: f32 = 12.;
pub const S4: f32 = 16.;
pub const S5: f32 = 24.;
pub const S6: f32 = 32.;
/// The one corner radius.
pub const R: f32 = 6.;
/// Height of inputs, buttons and selects.
pub const CONTROL_H: f32 = 30.;
/// Width of a box for a number or a duration, wherever one is typed.
pub const NUM_W: f32 = 88.;
/// The label column of a form on a page; nested forms narrow their labels by
/// their indent, so every value starts on the same line.
pub const LABEL_W: f32 = 176.;
/// The label column of a form in a side panel (the region inspector).
pub const PANEL_LABEL_W: f32 = 72.;
/// Space between groups of related rows; rows inside a group sit S1 apart.
pub const GROUP_GAP: f32 = S4;

pub fn rgb3(c: [u8; 3], alpha: f32) -> Hsla {
    let mut h: Hsla = gpui::rgb(((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32).into();
    h.a = alpha;
    h
}

pub fn alpha(hex: u32, a: f32) -> Hsla {
    let mut h = color(hex);
    h.a = a;
    h
}

// --- Type helpers ----------------------------------------------------------------

/// A page title.
pub fn h1(text: impl Into<SharedString>) -> Div {
    div().font_family(HEAD).font_weight(FontWeight::SEMIBOLD).text_size(px(22.)).line_height(px(28.)).child(text.into())
}

/// A group title inside a page.
pub fn h2(text: impl Into<SharedString>) -> Div {
    div().font_family(HEAD).font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).line_height(px(20.)).child(text.into())
}

/// Secondary text.
pub fn label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).line_height(px(18.)).text_color(color(INK_2)).child(text.into())
}

/// A field's name.
pub fn field_title(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(color(INK_2)).child(text.into())
}

pub fn mono(text: impl Into<SharedString>) -> Div {
    div().font_family(MONO).child(text.into())
}

pub fn hairline() -> Div {
    div().h(px(1.)).w_full().flex_none().bg(color(HAIRLINE))
}

// --- Controls --------------------------------------------------------------------

/// Press feedback: GPUI can't scale an element, so the control's box shrinks
/// by 1.5% on each side (about 0.97) while held.
/// Press feedback. GPUI can't scale a box, so instead of shrinking to 0.97 it
/// dims slightly; nothing moves, so neighbours never shift.
fn pressable(d: Stateful<Div>, _h: f32) -> Stateful<Div> {
    d.active(|s| s.opacity(0.85))
}

fn button_base(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let d = div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(S2))
        .h(px(CONTROL_H))
        .px(px(S3))
        .rounded(px(R))
        .cursor_pointer()
        .font_weight(FontWeight::MEDIUM)
        .child(text.into());
    pressable(d, CONTROL_H)
}

/// A low-key action, an accent icon and a label: "+ Rule", "+ Suggestions".
/// Its padding hangs to the left, so the icon sits on the text line above it;
/// give it `.ml(px(0.))` where it doesn't start a line.
pub fn quiet_button(id: impl Into<gpui::ElementId>, icon_name: &'static str, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(S2))
        // Hang the padding, and the 2px of air inside the icon's own box.
        .ml(px(-S2 - 2.))
        .rounded(px(R))
        .text_color(color(INK_2))
        .cursor_pointer()
        .hover(|s| s.bg(color(RAISED)).text_color(color(INK)))
        .active(|s| s.opacity(0.8))
        .child(crate::icons::icon(icon_name, 14.).text_color(color(ACCENT)))
        .child(text.into())
}

/// A setting you can add, as a dashed pill under the group it joins: "+ Pitch".
/// Dashed means "not set here"; a solid fill means it is.
pub fn add_pill(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(26.))
        .px(px(10.))
        .rounded(px(13.))
        .border_1()
        .border_dashed()
        .border_color(color(DASH))
        .text_size(px(12.))
        .text_color(color(INK_2))
        .cursor_pointer()
        .hover(|s| s.border_color(color(INK_3)).text_color(color(INK)))
        .active(|s| s.opacity(0.8))
        .child(text.into())
}

/// The list of a module's entries: one bordered box, a row each, hairlines between.
pub const LEDGER_PAD: f32 = S3;
/// A row in a ledger.
pub const LEDGER_ROW_H: f32 = 44.;
/// The lead column of a ledger row: a team swatch, an icon or the add row's "+".
pub const LEDGER_LEAD: f32 = 28.;

pub fn ledger() -> Div {
    div().flex().flex_col().rounded(px(8.)).border_1().border_color(color(HAIRLINE)).overflow_hidden()
}

/// The "+" in a ledger's add row: a dashed tile in the lead column.
/// The dashed "+", brightening with the button it belongs to.
fn add_tile_in(group: Option<SharedString>) -> Div {
    let tile = div().size(px(20.)).rounded(px(5.)).border_1().border_dashed().border_color(color(0x4a5056)).flex().items_center().justify_center().child(crate::icons::icon("plus", 12.).text_color(color(ACCENT)));
    let tile = match group {
        Some(g) => tile.group_hover(g, |s| s.border_color(color(INK_3)).bg(color(ACCENT_FILL))),
        None => tile,
    };
    div().size(px(LEDGER_LEAD)).flex_none().flex().items_center().justify_center().child(tile)
}

/// One thing a ledger's add row adds: the dashed "+" and its name, one button.
pub fn add_button(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let id: gpui::ElementId = id.into();
    let group: SharedString = format!("add-{id}").into();
    div()
        .id(id)
        .group(group.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(S3))
        .h(px(LEDGER_ROW_H - 8.))
        .pr(px(S3))
        .rounded(px(R))
        .text_color(color(INK_2))
        .cursor_pointer()
        .hover(|s| s.text_color(color(INK)))
        .active(|s| s.opacity(0.8))
        .child(add_tile_in(Some(group)))
        .child(text.into())
}

pub fn button(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    button_base(id, text).border_1().border_color(color(HAIRLINE_STRONG)).hover(|s| s.bg(color(RAISED)))
}

/// The one primary action on a screen.
pub fn primary_button(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    button_base(id, text).bg(color(ACCENT)).text_color(color(ON_ACCENT)).font_weight(FontWeight::SEMIBOLD).hover(|s| s.bg(color(0x77dba1)))
}

/// A square icon-only button; give it a tooltip.
pub fn icon_button(id: impl Into<gpui::ElementId>, name: &'static str) -> Stateful<Div> {
    let id: gpui::ElementId = id.into();
    let group: SharedString = format!("ib-{id}").into();
    let d = div()
        .id(id)
        .group(group.clone())
        .size(px(28.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(R))
        .cursor_pointer()
        .hover(|s| s.bg(color(RAISED)))
        .child(icon(name, 16.).text_color(color(INK_2)).group_hover(group, |s| s.text_color(color(INK))));
    pressable(d, 28.)
}

/// A destructive icon button: the icon turns red on hover.
pub fn danger_icon_button(id: impl Into<gpui::ElementId>, name: &'static str) -> Stateful<Div> {
    let id: gpui::ElementId = id.into();
    let group: SharedString = format!("db-{id}").into();
    let d = div()
        .id(id)
        .group(group.clone())
        .size(px(28.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(R))
        .cursor_pointer()
        .hover(|s| s.bg(alpha(ERR, 0.10)))
        .child(icon(name, 16.).text_color(color(INK_3)).group_hover(group, |s| s.text_color(color(ERR))));
    pressable(d, 28.)
}

/// Text with `code` spans marked by backticks: the backticks are dropped and
/// the names are drawn in the brightest ink, so ids stand out from the prose.
pub fn code_text(text: &str) -> gpui::StyledText {
    let mut plain = String::with_capacity(text.len());
    let mut spans = Vec::new();
    for (i, part) in text.split('`').enumerate() {
        let start = plain.len();
        plain.push_str(part);
        if i % 2 == 1 && !part.is_empty() {
            spans.push((start..plain.len(), gpui::HighlightStyle { color: Some(color(INK)), ..Default::default() }));
        }
    }
    gpui::StyledText::new(plain).with_highlights(spans)
}

/// One option in a segmented control or a toggle chip.
pub fn chip(id: impl Into<gpui::ElementId>, text: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let d = div().id(id.into()).flex().items_center().px(px(S3)).h(px(26.)).rounded(px(R)).cursor_pointer().child(text.into());
    let d = if on { d.bg(color(RAISED_2)).text_color(color(INK)) } else { d.text_color(color(INK_2)).hover(|s| s.bg(color(RAISED)).text_color(color(INK))) };
    pressable(d, 26.)
}

pub fn message(text: impl Into<SharedString>, is_error: bool) -> Div {
    div()
        .flex()
        .gap(px(S2))
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(color(if is_error { ERR } else { INK_2 }))
        .child(text.into())
}

/// A small colour swatch.
pub fn swatch(c: Hsla) -> Div {
    div().size(px(10.)).rounded(px(2.)).flex_none().bg(c)
}

/// A row of a definition list: name on the left, control on the right.
pub fn field_row(name: impl Into<SharedString>, control: impl IntoElement) -> Div {
    labelled(name, 120., control)
}

/// A form row with a label column `w` wide: every form row is built from this.
/// Like [`labelled`], but the control runs to the panel's edge: for panels
/// whose fields have no remove button, such as the 3D view's inspector.
pub fn labelled_wide(name: impl Into<SharedString>, w: f32, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(S3))
        .min_h(px(CONTROL_H + 4.))
        .child(field_label(name, w))
        .child(div().flex_1().min_w(px(0.)).min_h(px(CONTROL_H + 4.)).flex().items_center().child(div().flex_1().min_w(px(0.)).child(control)))
}

pub fn labelled(name: impl Into<SharedString>, w: f32, control: impl IntoElement) -> Div {
    // The label sits on the control's first line, even when the control wraps.
    div()
        .flex()
        .items_start()
        .gap(px(S3))
        .min_h(px(CONTROL_H + 4.))
        .child(field_label(name, w))
        // The control gets the column's width (short ones keep their own size inside
        // it); then the action slot every full-width field keeps, so all inputs end on one line.
        .child(div().flex_1().min_w(px(0.)).min_h(px(CONTROL_H + 4.)).flex().items_center().gap(px(S2)).child(div().flex_1().min_w(px(0.)).child(control)).child(div().w(px(28.)).flex_none()))
}

/// The label of a form row.
pub fn field_label(name: impl Into<SharedString>, w: f32) -> Div {
    div().w(px(w)).h(px(CONTROL_H + 4.)).flex_none().flex().items_center().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(color(INK_2)).child(name.into())
}

/// `capture-time` → `Capture time`: attribute names read as labels.
pub fn sentence(name: &str) -> String {
    let t = name.replace(['-', '_'], " ");
    let mut c = t.chars();
    let t = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    // "id" is an abbreviation: ID, as in "Lend ID".
    t.split(' ').map(|w| if w.eq_ignore_ascii_case("id") { "ID" } else { w }).collect::<Vec<_>>().join(" ")
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
