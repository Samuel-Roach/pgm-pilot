//! Export: checks, map.png, and writing the finished map folder.

use std::path::PathBuf;

use gpui::{AnyElement, Context, div, prelude::*, px};
use pgm_world::topdown::prune_copy;
use pgm_xml::model;
use pgm_xml::pgm::FeatureIndex;

use crate::icons::icon;
use crate::motion;
use crate::theme::{self, S1, S2, S3, S4, S5, color, h1, h2, label, mono, plural, primary_button};
use crate::viewport::Tooltip;
use crate::workspace::{Mode, Workspace};

fn line(ok: Option<bool>, text: String) -> gpui::Div {
    let (name, c) = match ok {
        Some(true) => ("check", theme::ACCENT),
        Some(false) => ("close", theme::ERR),
        None => ("info", theme::INK_3),
    };
    div().flex().items_center().gap(px(S3)).h(px(32.)).child(icon(name, 14.).text_color(color(c))).child(div().flex_1().min_w(px(0.)).child(text))
}

fn warn(text: String) -> gpui::Div {
    div().flex().items_center().gap(px(S3)).h(px(32.)).child(icon("warning", 14.).text_color(color(theme::WARN))).child(div().flex_1().child(text))
}

impl Workspace {
    pub fn render_export(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(project) = self.project() else { return div().into_any_element() };
        let total = project.top.chunks.len();
        let kept = project.map.read(cx).keep.len();
        let version = project.level.as_ref().map(|l| l.version.label()).unwrap_or_else(|| "unknown version".into());
        let world_name = project.world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();

        let mut checks: Vec<gpui::Div> = Vec::new();
        let (errors, ready) = match self.editor() {
            Some(editor) => {
                let ed = editor.read(cx);
                let doc = ed.doc();
                let problems = Self::problems(doc);
                let index = FeatureIndex::build(doc);
                let meta = model::meta(doc);
                let errors = problems.iter().filter(|p| p.error).count();
                checks.push(line(Some(true), format!("Proto {} · Minecraft {version}", meta.proto.unwrap_or_else(|| "?".into()))));
                checks.push(if errors == 0 { line(Some(true), format!("{} resolve", plural(index.references.len(), "reference", "references"))) } else { line(Some(false), plural(errors, "problem to fix", "problems to fix")) });
                if meta.name.is_none() {
                    checks.push(warn("No map name".into()));
                }
                if meta.authors.is_empty() {
                    checks.push(warn("No authors".into()));
                }
                let includes = doc.elements().filter(|&e| doc.name(e) == Some("include")).count();
                if includes > 0 {
                    checks.push(line(None, format!("{} kept as links", plural(includes, "include", "includes"))));
                }
                if ed.dirty {
                    checks.push(line(None, "Unsaved edits are included".into()));
                }
                (errors, true)
            }
            None => {
                checks.push(line(Some(false), "No map.xml yet".into()));
                (1, false)
            }
        };
        checks.push(line(Some(true), format!("{kept} of {total} chunks kept")));
        let checks = div().flex().flex_col().children(checks.into_iter().enumerate().map(|(i, c)| motion::stagger(c.when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE))), ("check", i), i)));

        let main = div()
            .id("export-main")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(720.))
                    .px(px(40.))
                    .py(px(32.))
                    .flex()
                    .flex_col()
                    .gap(px(S5))
                    .child(h1(if errors == 0 { "Ready to export" } else { "Not ready yet" }))
                    .child(checks)
                    .child(
                        div().flex().items_center().gap(px(S2)).child(h2("map.png")).child(div().id("png-help").child(icon("info", 14.).text_color(color(theme::INK_3))).tooltip(|_, cx| {
                            cx.new(|_| Tooltip("TODO: a fixed isometric render from the 3D renderer, which you can replace. Until then the world's own map.png is copied.".into())).into()
                        })),
                    )
                    .child(
                        div()
                            .h(px(220.))
                            .rounded(px(theme::R))
                            .bg(color(theme::SURFACE))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(S2))
                            .child(icon("cuboid", 28.).text_color(color(theme::INK_3)))
                            .child(label("TODO: isometric render")),
                    ),
            );

        let dest = self.export_dest.read(cx).content.clone();
        let dest_name = PathBuf::from(&dest).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| world_name.clone());
        let file = |name: String, note: &'static str| div().flex().h(px(26.)).pl(px(S4)).child(mono(name).flex_1().text_size(px(12.))).child(div().text_size(px(12.)).text_color(color(theme::INK_3)).child(note));
        let side = div()
            .flex_none()
            .w(px(320.))
            .h_full()
            .bg(color(theme::SURFACE))
            .border_l_1()
            .border_color(color(theme::HAIRLINE))
            .p(px(S4))
            .flex()
            .flex_col()
            .gap(px(S5))
            .child(div().flex().flex_col().gap(px(6.)).child(theme::field_title("Export to")).child(self.export_dest.clone()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(mono(format!("{dest_name}/")).text_size(px(12.)).h(px(26.)))
                    .child(file("level.dat".into(), ""))
                    .child(file("region/".into(), "pruned"))
                    .child(file("map.xml".into(), "from the editor"))
                    .child(file("map.png".into(), "copied")),
            )
            .child(div().mt_auto().flex().flex_col().when(ready, |d| {
                d.child(
                    primary_button("do-export", "Export map")
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Writes a new folder. The original world is never changed.".into())).into())
                        .on_click(cx.listener(|this, _, _, cx| this.export_map(cx))),
                )
            }))
            .child(div().id("to-prune").flex().items_center().gap(px(S1)).text_color(color(theme::INK_2)).cursor_pointer().hover(|s| s.text_color(color(theme::INK))).child("Change kept chunks").child(icon("chevron", 14.).text_color(color(theme::INK_3))).on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Prune, w, cx))));
        div().size_full().flex().child(main).child(side).into_any_element()
    }

    fn export_map(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(editor)) = (self.project(), self.editor()) else { return };
        let world = project.world.clone();
        let keep = project.map.read(cx).keep.clone();
        let text = editor.read(cx).text().to_string();
        let dest = PathBuf::from(self.export_dest.read(cx).content.trim());
        if dest.as_os_str().is_empty() {
            self.message = Some(("Choose a folder to export to".into(), true));
            cx.notify();
            return;
        }
        self.message = Some((format!("Exporting to {}…", dest.display()), false));
        cx.notify();
        let task = cx.background_spawn(async move {
            let report = prune_copy(&world, &dest, |x, z| keep.contains(&(x, z)))?;
            std::fs::write(dest.join("map.xml"), text)?;
            anyhow::Ok((report, dest))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.message = Some(match result {
                    Ok((r, dest)) => (format!("Exported to {} with {} and the current map.xml.", dest.display(), plural(r.kept, "chunk", "chunks")), false),
                    Err(e) => (format!("Export failed: {e:#}"), true),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
