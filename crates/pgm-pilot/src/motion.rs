//! Motion: short, functional transitions for state changes only.
//!
//! - Entrances ease out; on-screen movement eases in and out; nothing bounces.
//! - Dropdowns and popovers take 150–250 ms, start slightly offset towards
//!   their trigger and fade in. Exits are 20% shorter than entrances.
//! - List rows stagger by 30 ms.
//!
//! GPUI 0.3 can transform SVGs (scale, rotate, translate) but not other
//! elements, so boxes fade and slide while icons can also scale and turn.

use std::f32::consts::PI;
use std::time::Duration;
use gpui::ParentElement as _;

use gpui::{Animation, AnimationExt, ElementId, IntoElement, Radians, Styled, Svg, Transformation, px, size};

pub const ENTER_MS: u64 = 200;
/// Exits are 20% shorter than entrances.
pub const EXIT_MS: u64 = ENTER_MS * 4 / 5;
pub const STAGGER_MS: u64 = 30;
pub const MOVE_MS: u64 = 240;
/// The error shake of a field that refused its text.
pub const SHAKE_MS: u64 = 360;

/// The sideways offset of an error shake `t` of the way through: three
/// swings that shrink to nothing.
pub fn shake(t: f32) -> f32 {
    (t * PI * 6.).sin() * 6. * (1. - t)
}

pub fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

pub fn ease_in(t: f32) -> f32 {
    t * t * t
}

pub fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 { 4. * t * t * t } else { 1. - (-2. * t + 2.).powi(3) / 2. }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// An easing that waits `delay` ms of a `delay + dur` animation, then runs `ease`.
fn delayed(delay: u64, dur: u64, ease: fn(f32) -> f32) -> impl Fn(f32) -> f32 {
    let total = (delay + dur) as f32;
    move |t| ease(((t * total - delay as f32) / dur as f32).clamp(0., 1.))
}

/// Fades an element in and slides it `from_y` px into place (negative: from above).
pub fn enter<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, from_y: f32) -> impl IntoElement {
    el.with_animation(id, Animation::new(Duration::from_millis(ENTER_MS)).with_easing(ease_out), move |el, t| el.relative().top(px(from_y * (1. - t))).opacity(t))
}

/// Like [`enter`], for the `index`th row of a list: each row starts 30 ms after the one above.
pub fn stagger<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, index: usize) -> impl IntoElement {
    let delay = STAGGER_MS * index.min(12) as u64;
    el.with_animation(id, Animation::new(Duration::from_millis(delay + ENTER_MS)).with_easing(delayed(delay, ENTER_MS, ease_out)), |el, t| el.relative().top(px(6. * (1. - t))).opacity(t))
}

/// A fade-only stagger, for elements placed absolutely (sliding would move them out of place).
pub fn stagger_fade<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, index: usize) -> impl IntoElement {
    let delay = STAGGER_MS * index.min(12) as u64;
    el.with_animation(id, Animation::new(Duration::from_millis(delay + ENTER_MS)).with_easing(delayed(delay, ENTER_MS, ease_out)), |el, t| el.opacity(t))
}

/// A popover or dropdown: offset 6 px towards its trigger (above it), then settles.
pub fn popover<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>) -> impl IntoElement {
    el.with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(ease_out), |el, t| el.relative().top(px(-6. * (1. - t))).opacity(t))
}

/// The exit of a popover: back towards its trigger, 20% faster than it came.
pub fn popover_exit<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>) -> impl IntoElement {
    el.with_animation(id, Animation::new(Duration::from_millis(144)).with_easing(ease_in), |el, t| el.relative().top(px(-6. * t)).opacity(1. - t))
}

/// A dropdown menu drawn over everything else, `below` px under the top of
/// its trigger's wrapper. It never takes space in the layout, isn't clipped
/// by scrolling panels and is kept inside the window. While `open` it enters
/// from its trigger; otherwise it plays its exit (give each exit a fresh `id`).
pub fn dropdown<E: IntoElement + Styled + 'static>(menu: E, id: impl Into<gpui::SharedString>, open: bool, below: f32) -> gpui::AnyElement {
    let id: gpui::SharedString = id.into();
    let body = if open { popover(menu, gpui::SharedString::from(format!("{id}-in"))).into_any_element() } else { popover_exit(menu, gpui::SharedString::from(format!("{id}-out"))).into_any_element() };
    // The menu takes the pointer: a click on an item never reaches what lies beneath it.
    gpui::deferred(gpui::anchored().snap_to_window_with_margin(px(8.)).child(gpui::div().pt(px(below)).child(gpui::InteractiveElement::occlude(gpui::div()).child(body)))).with_priority(1).into_any_element()
}

/// A disclosure chevron that turns as its section opens or closes.
pub fn chevron(id: impl Into<ElementId>, open: bool, color: gpui::Hsla) -> impl IntoElement {
    let icon = crate::icons::icon("chevron", 14.).text_color(color);
    let (from, to) = if open { (0., PI / 2.) } else { (PI / 2., 0.) };
    icon.with_animation(id, Animation::new(Duration::from_millis(MOVE_MS)).with_easing(ease_in_out), move |svg: Svg, t| svg.with_transformation(Transformation::rotate(Radians(lerp(from, to, t)))))
}

/// An icon arriving in place of another: it scales up from 60% as it fades in.
/// Render the outgoing icon with [`icon_out`] under the same box so the two overlap.
pub fn icon_in(svg: Svg, id: impl Into<ElementId>) -> impl IntoElement {
    svg.with_animation(id, Animation::new(Duration::from_millis(ENTER_MS)).with_easing(ease_out), |svg: Svg, t| {
        let s = lerp(0.6, 1., t);
        svg.with_transformation(Transformation::scale(size(s, s)).with_alpha(t))
    })
}

pub fn icon_out(svg: Svg, id: impl Into<ElementId>) -> impl IntoElement {
    svg.with_animation(id, Animation::new(Duration::from_millis(EXIT_MS)).with_easing(ease_in), |svg: Svg, t| {
        let s = lerp(1., 0.6, t);
        svg.with_transformation(Transformation::scale(size(s, s)).with_alpha(1. - t))
    })
}

/// A one-off pulse to confirm success: a ring that grows and fades around a dot.
pub fn pulse_ring(id: impl Into<ElementId>, color: gpui::Hsla, base: f32) -> impl IntoElement {
    gpui::div().absolute().rounded_full().border_1().border_color(color).with_animation(id, Animation::new(Duration::from_millis(600)).with_easing(ease_out), move |d, t| {
        let s = base + base * 1.6 * t;
        let off = (base - s) / 2.;
        let mut c = color;
        c.a = 1. - t;
        d.size(px(s)).left(px(off)).top(px(off)).border_color(c)
    })
}

/// How far past a bound a dragged value shows, with resistance: the further
/// past, the less it moves (rubber banding).
#[allow(dead_code)]
pub fn rubber_band(over: f32, dimension: f32) -> f32 {
    let c = 0.55;
    let sign = over.signum();
    let x = over.abs();
    sign * (1. - 1. / (x * c / dimension + 1.)) * dimension
}

/// A knob moving `t` of the way along its track stretches by up to 12% at the
/// middle of its travel.
pub fn knob_stretch(t: f32) -> f32 {
    1. + 0.12 * (PI * t).sin()
}

/// A point on a quadratic arc from `a` to `b` that bows `lift` px upwards.
pub fn arc(a: (f32, f32), b: (f32, f32), lift: f32, t: f32) -> (f32, f32) {
    let ctrl = ((a.0 + b.0) / 2., a.1.min(b.1) - lift);
    let u = 1. - t;
    (u * u * a.0 + 2. * u * t * ctrl.0 + t * t * b.0, u * u * a.1 + 2. * u * t * ctrl.1 + t * t * b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_hit_their_ends() {
        for f in [ease_out, ease_in, ease_in_out] {
            assert!(f(0.).abs() < 1e-6 && (f(1.) - 1.).abs() < 1e-6);
        }
        assert_eq!(EXIT_MS, 160);
        let d = delayed(60, 200, ease_out);
        assert_eq!(d(0.1), 0.);
        assert!((d(1.) - 1.).abs() < 1e-6);
    }

    #[test]
    fn rubber_band_resists() {
        let a = rubber_band(20., 40.);
        let b = rubber_band(200., 40.);
        assert!(a > 0. && a < 20. && b < 40. && b > a);
        assert!(rubber_band(-20., 40.) < 0.);
        assert!((knob_stretch(0.5) - 1.12).abs() < 1e-6);
        assert_eq!(arc((0., 0.), (10., 0.), 5., 1.), (10., 0.));
    }
}
