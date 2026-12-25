//! Prune mode (Prune board): choose the chunks to keep, check nothing
//! important is cut, and write a pruned copy.

use std::collections::BTreeSet;
use std::path::Path;

use gpui::{AnyElement, Context, Window, div, prelude::*, px};
use pgm_world::topdown::prune_copy;
use pgm_xml::model::{self, Role, Shape};

use crate::icons::icon;
use crate::theme::{self, S1, S2, S3, S4, S5, color, h1, h2, mono, plural, primary_button};
use crate::viewport::Tooltip;
use crate::workspace::Workspace;

fn legend(fill: gpui::Hsla, text: &'static str) -> gpui::Div {
    div().flex().items_center().gap(px(S2)).child(div().size(px(10.)).rounded(px(2.)).bg(fill)).child(text)
}

fn stat(k: &'static str, v: String, c: u32) -> gpui::Div {
    div().flex().items_center().h(px(28.)).child(div().flex_1().text_color(color(theme::INK_2)).child(k)).child(mono(v).text_size(px(12.)).text_color(color(c)))
}

fn check(ok: Option<bool>, text: String) -> gpui::Div {
    let (name, c) = match ok {
        Some(true) => ("check", theme::ACCENT),
        Some(false) => ("close", theme::ERR),
        None => ("warning", theme::WARN),
    };
    div().flex().items_start().gap(px(S2)).line_height(px(19.)).child(div().pt(px(2.)).child(icon(name, 14.).text_color(color(c)))).child(div().flex_1().child(text))
}

impl Workspace {
    pub fn render_prune(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(project) = self.project() else { return div().into_any_element() };
        let map = project.map.clone();
        let top = project.top.clone();
        let world_bytes = project.world_bytes;
        let keep = map.read(cx).keep.clone();
        let lasso = map.read(cx).lasso;
        let total = top.chunks.len();
        let kept = keep.len();
        let empty = top.chunks.values().filter(|c| c.non_air == 0).count();
        let regions_before: BTreeSet<(i32, i32)> = top.chunks.keys().map(|&(x, z)| (x >> 5, z >> 5)).collect();
        let regions_after: BTreeSet<(i32, i32)> = keep.iter().map(|&(x, z)| (x >> 5, z >> 5)).collect();
        let est_after = if total > 0 { world_bytes as f64 * kept as f64 / total as f64 } else { 0. };
        let mb = |b: f64| format!("{:.1}", b / 1_048_576.);

        // Safety: every bounded region and spawn sits in kept chunks.
        let (mut cut, mut checked, mut unbounded, mut spawns_ok) = (Vec::new(), 0, 0, true);
        if let Some(editor) = self.editor() {
            for s in model::shapes(editor.read(cx).doc()) {
                let (a, b, c, d) = s.shape.footprint();
                if ![a, b, c, d].iter().all(|v| v.is_finite()) {
                    unbounded += 1;
                    continue;
                }
                checked += 1;
                let max_x = if matches!(s.shape, Shape::Point(_)) { c } else { (c - 0.001).max(a) };
                let max_z = if matches!(s.shape, Shape::Point(_)) { d } else { (d - 0.001).max(b) };
                let inside = ((a.floor() as i32) >> 4..=(max_x.floor() as i32) >> 4).all(|x| ((b.floor() as i32) >> 4..=(max_z.floor() as i32) >> 4).all(|z| keep.contains(&(x, z))));
                if !inside {
                    if matches!(s.role, Role::Spawn | Role::ObserverSpawn) {
                        spawns_ok = false;
                    }
                    cut.push(s.id.clone().unwrap_or(s.kind.clone()));
                }
            }
        }

        let map_action = |id: &'static str, icon_name: &'static str, text: String, tip: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(S2))
                .h(px(30.))
                .px(px(S2))
                .rounded(px(theme::R))
                .cursor_pointer()
                .hover(|s| s.bg(color(theme::RAISED)))
                .active(|s| s.opacity(0.8))
                .child(icon(icon_name, 16.).text_color(color(theme::INK_2)))
                .child(text)
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.into())).into())
        };
        let left = div()
            .flex_none()
            .w(px(248.))
            .h_full()
            .bg(color(theme::SURFACE))
            .border_r_1()
            .border_color(color(theme::HAIRLINE))
            .p(px(S3))
            .flex()
            .flex_col()
            .gap(px(S5))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(h2("Select").px(px(S2)).pb(px(S1)))
                    .child(map_action("near", "frame", "Keep near regions".into(), "Keep every chunk within 2 of a bounded region").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = this.map() {
                            if !m.update(cx, |m, cx| m.keep_near_regions(2, cx)) {
                                this.message = Some(("The map.xml has no bounded regions to keep around yet".into(), true));
                                cx.notify();
                            }
                        }
                    })))
                    .child(map_action("empty", "trash", format!("Remove empty ({empty})"), "Delete chunks that contain no blocks").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = this.map() {
                            m.update(cx, |m, cx| m.remove_empty(cx));
                        }
                    })))
                    .child(map_action("invert", "mirror", "Invert".into(), "Swap kept and deleted chunks").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = this.map() {
                            m.update(cx, |m, cx| m.invert(cx));
                        }
                    })))
                    .child(map_action("all", "check", "Keep all".into(), "Keep every chunk").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(m) = this.map() {
                            m.update(cx, |m, cx| m.keep_all(cx));
                        }
                    }))),
            )
            .child(
                div()
                    .mt_auto()
                    .px(px(S2))
                    .flex()
                    .flex_col()
                    .children(
                        [
                            stat("Chunks", total.to_string(), theme::INK),
                            stat("Deleting", (total - kept).to_string(), if kept < total { theme::ERR } else { theme::INK_2 }),
                            stat("Size", format!("{} → {} MB", mb(world_bytes as f64), mb(est_after)), theme::INK),
                            stat("Region files", format!("{} → {}", regions_before.len(), regions_after.len()), theme::INK),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, d)| crate::motion::stagger(d, ("prune-stat", i), i + 4)),
                    ),
            );

        let center = div()
            .flex_1()
            .min_w(px(0.))
            .relative()
            .child(map.clone())
            .child(self.prune_tools(&map, cx))
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left(px(64.))
                    .flex()
                    .items_center()
                    .gap(px(S4))
                    .px(px(S3))
                    .h(px(30.))
                    .rounded(px(theme::R))
                    .bg(theme::alpha(theme::SURFACE, 0.9))
                    .text_size(px(12.))
                    .child(legend(color(theme::INK_3), "Keep"))
                    .child(legend(theme::alpha(theme::ERR, 0.7), "Delete"))
                    .child(div().id("prune-help").child(icon("info", 14.).text_color(color(theme::INK_3))).tooltip(move |_, cx| {
                        let tip = if lasso {
                            "Draw a loop to keep only the chunks inside it. Hold ⇧ to keep more, ⌥ to delete the chunks inside. Right-drag or scroll to pan."
                        } else {
                            "Click or drag to flip chunks. Right-drag or scroll to pan."
                        };
                        cx.new(|_| Tooltip(tip.into())).into()
                    })),
            );

        let right = div()
            .flex_none()
            .w(px(300.))
            .h_full()
            .bg(color(theme::SURFACE))
            .border_l_1()
            .border_color(color(theme::HAIRLINE))
            .p(px(S4))
            .flex()
            .flex_col()
            .gap(px(S5))
            .child(h1(format!("{kept} of {}", plural(total, "chunk", "chunks"))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(S2))
                    .child(crate::motion::stagger(check(Some(cut.is_empty()), if cut.is_empty() { format!("{} inside kept chunks", plural(checked, "region", "regions")) } else { format!("Cut: {}", cut.join(", ")) }), "prune-check-0", 0))
                    .child(crate::motion::stagger(check(Some(spawns_ok), if spawns_ok { "Spawns kept".into() } else { "A spawn would be deleted".into() }), "prune-check-1", 1))
                    .when(unbounded > 0, |d| d.child(crate::motion::stagger(check(None, format!("{} unbounded, not checked", plural(unbounded, "region", "regions"))), "prune-check-2", 2))),
            )
            .child(
                primary_button("export-pruned", "Export pruned copy")
                    .tooltip(|_, cx| cx.new(|_| Tooltip("Writes a new world folder with only the kept chunks. The original is unchanged.".into())).into())
                    .on_click(cx.listener(|this, _, w, cx| this.export_pruned(w, cx))),
            );

        div().size_full().flex().child(left).child(center).child(right).into_any_element()
    }

    /// Brush (click or drag to flip chunks) or Lasso (draw a loop): a palette on
    /// the map, like the 3D view's tools.
    fn prune_tools(&self, map: &gpui::Entity<crate::map_view::MapView>, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let lasso = map.read(cx).lasso;
        let tool = |id: &'static str, name: &'static str, tip: &'static str, on: bool, value: bool| {
            let map = map.clone();
            div()
                .id(id)
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme::R))
                .cursor_pointer()
                .when(on, |d| d.bg(color(theme::ACCENT_FILL)))
                .when(!on, |d| d.hover(|s| s.bg(color(theme::RAISED_2))))
                .active(|s| s.opacity(0.8))
                .child(icon(name, 18.).text_color(color(if on { theme::ACCENT } else { theme::INK_2 })))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.into())).into())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| map.update(cx, |m, cx| m.set_lasso(value, cx)))
        };
        div()
            .id("prune-tools")
            .absolute()
            .top(px(12.))
            .left(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .rounded(px(8.))
            .p(px(4.))
            .bg(theme::alpha(theme::SURFACE, 0.92))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(tool("prune-brush", "brush", "Brush (B) · click or drag to flip chunks", !lasso, false))
            .child(tool("prune-lasso", "lasso", "Lasso (L) · draw a loop to keep what's inside; ⇧ keeps more, ⌥ deletes", lasso, true))
    }

    pub fn export_pruned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project() else { return };
        let world = project.world.clone();
        let keep = project.map.read(cx).keep.clone();
        let parent = world.parent().map(Path::to_path_buf).unwrap_or_else(|| world.clone());
        let suggested = format!("{}-pruned", world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let dest = cx.prompt_for_new_path(&parent, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = dest.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.message = Some((format!("Writing {}…", dest.display()), false));
                cx.notify();
            });
            let target = dest.clone();
            let result = cx.background_spawn(async move { prune_copy(&world, &target, |x, z| keep.contains(&(x, z))) }).await;
            let _ = this.update(cx, |this, cx| {
                this.message = Some(match result {
                    Ok(r) => (format!("Wrote a pruned copy to {}: kept {}, removed {}. The original world is unchanged.", dest.display(), plural(r.kept, "chunk", "chunks"), r.removed), false),
                    Err(e) => (format!("Couldn't write the pruned copy: {e:#}"), true),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
