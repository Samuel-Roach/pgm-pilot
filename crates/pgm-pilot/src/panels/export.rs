//! Export: checks, map.png, and writing the finished map folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use pgm_world::topdown::{pgm_copy, prune_copy};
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
    /// The map.png render for the kept chunks, drawn again when they change.
    fn ensure_map_render(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.project() else { return };
        let keep = project.map.read(cx).keep.clone();
        if self.map_render.as_ref().is_some_and(|(n, _, _)| *n == keep.len()) {
            return;
        }
        let area = (!keep.is_empty()).then(|| {
            let (x0, z0) = keep.iter().fold((i32::MAX, i32::MAX), |(a, b), &(x, z)| (a.min(x), b.min(z)));
            let (x1, z1) = keep.iter().fold((i32::MIN, i32::MIN), |(a, b), &(x, z)| (a.max(x), b.max(z)));
            (x0 * 16, z0 * 16, x1 * 16 + 16, z1 * 16 + 16)
        });
        let Some(vp) = self.viewport() else { return };
        let img = vp.update(cx, |v, _| v.render_map_image(area, MAP_PNG_W, MAP_PNG_H));
        if let Some(img) = img {
            // GPUI shows BGRA.
            let mut shown = img.clone();
            for p in shown.pixels_mut() {
                p.0.swap(0, 2);
            }
            let frame = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(shown)]));
            self.map_render = Some((keep.len(), img, frame));
        }
    }

    fn map_png_panel(&mut self, has_world_png: bool, cx: &mut Context<Self>) -> gpui::Div {
        self.ensure_map_render(cx);
        if self.map_png == MapPng::World && !has_world_png {
            self.map_png = MapPng::Render;
        }
        let choice = self.map_png.clone();
        let preview: AnyElement = match &choice {
            MapPng::Render => match &self.map_render {
                Some((_, _, frame)) => gpui::img(frame.clone()).size_full().into_any_element(),
                None => label("The 3D renderer couldn't start, so there's no render").into_any_element(),
            },
            MapPng::World => self.project().map(|p| gpui::img(p.world.join("map.png")).size_full().into_any_element()).unwrap_or_else(|| div().into_any_element()),
            MapPng::File(path) => gpui::img(path.clone()).size_full().into_any_element(),
        };
        let chip = |id: &'static str, text: &'static str, on: bool| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(S3))
                .flex()
                .items_center()
                .rounded(px(theme::R))
                .cursor_pointer()
                .text_size(px(13.))
                .when(on, |d| d.bg(color(theme::RAISED_2)).text_color(color(theme::INK)))
                .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED))))
                .active(|s| s.opacity(0.85))
                .child(text)
        };
        let picked_name = match &choice {
            MapPng::File(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(S2))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(S1))
                    .child(chip("png-render", "Rendered", choice == MapPng::Render).on_click(cx.listener(|this, _, _, cx| {
                        this.map_png = MapPng::Render;
                        cx.notify();
                    })))
                    .when(has_world_png, |d| {
                        d.child(chip("png-world", "The world's map.png", choice == MapPng::World).on_click(cx.listener(|this, _, _, cx| {
                            this.map_png = MapPng::World;
                            cx.notify();
                        })))
                    })
                    .child(chip("png-file", "Choose an image…", matches!(choice, MapPng::File(_))).on_click(cx.listener(|this, _, window, cx| this.choose_map_png(window, cx))))
                    .when_some(picked_name, |d, n| d.child(mono(n).text_size(px(12.)).text_color(color(theme::INK_3)))),
            )
            .child(
                // Shown at twice PGM's 290×246, pixel for pixel.
                div().w(px(MAP_PNG_W as f32 * 2.)).h(px(MAP_PNG_H as f32 * 2.)).rounded(px(theme::R)).overflow_hidden().bg(color(theme::SURFACE)).flex().items_center().justify_center().child(preview),
            )
            .child(label(match choice {
                MapPng::Render => "A fixed view of the kept chunks from the south-east, 290×246 as PGM expects",
                MapPng::World => "The map.png already in the world folder",
                MapPng::File(_) => "Your image, written as map.png",
            }))
    }

    /// The export folder, shown as a path; clicking opens the system's save
    /// dialog to browse to a place and name the folder.
    fn export_dest_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let home = std::env::var("HOME").unwrap_or_default();
        let full = self.export_dest.display().to_string();
        let shown = if full.is_empty() { "Choose a folder…".to_string() } else { full.replacen(&home, "~", 1) };
        let tip: SharedString = full.into();
        div()
            .id("export-dest")
            .h(px(theme::CONTROL_H))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(S2))
            .rounded(px(theme::R))
            .bg(color(theme::RAISED))
            .cursor_pointer()
            .hover(|s| s.bg(color(theme::RAISED_2)))
            .active(|s| s.opacity(0.85))
            .child(icon("folder-plain", 14.).text_color(color(theme::INK_2)))
            .child(mono(shown).flex_1().min_w(px(0.)).text_size(px(12.)).overflow_hidden().whitespace_nowrap().text_ellipsis())
            .child(
                div()
                    .id("export-dest-change")
                    .size(px(22.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .hover(|s| s.bg(color(theme::HAIRLINE_STRONG)))
                    .child(icon("pencil", 14.).text_color(color(theme::INK_2)))
                    .tooltip(|_, cx| cx.new(|_| Tooltip("Change folder".into())).into()),
            )
            .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
            .on_click(cx.listener(|this, _, w, cx| this.choose_export_dest(w, cx)))
    }

    fn choose_export_dest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.export_dest.clone();
        let dir = current.parent().filter(|d| d.is_dir()).map(Path::to_path_buf).or_else(|| self.project().and_then(|p| p.world.parent().map(Path::to_path_buf))).unwrap_or_default();
        let name = current.file_name().map(|n| n.to_string_lossy().into_owned());
        let path = cx.prompt_for_new_path(&dir, name.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = path.await {
                let _ = this.update(cx, |this, cx| {
                    this.export_dest = path;
                    this.message = None;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn choose_map_png(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose map image".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        this.map_png = MapPng::File(path);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub fn render_export(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(project) = self.project() else { return div().into_any_element() };
        let project_world_png = project.world.join("map.png").is_file();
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
                // PGM reads a Nether map's region from DIM-1/ and an End map's from DIM1/.
                let env = doc.elements().find(|&e| doc.name(e) == Some("terrain")).and_then(|t| doc.attr_value(t, "environment").map(|v| v.trim().to_ascii_lowercase()));
                let want = match env.as_deref() {
                    Some("nether") => pgm_world::Dimension::Nether,
                    Some("the end") | Some("the_end") | Some("end") => pgm_world::Dimension::End,
                    _ => pgm_world::Dimension::Overworld,
                };
                let have = pgm_world::find_region_dir(&project.world).map(|(d, _)| d).unwrap_or_default();
                if want != have {
                    let folder = |d: pgm_world::Dimension| match d {
                        pgm_world::Dimension::Overworld => "region/",
                        pgm_world::Dimension::Nether => "DIM-1/region/",
                        pgm_world::Dimension::End => "DIM1/region/",
                    };
                    checks.push(warn(format!("The terrain environment needs {}, but this world's blocks are in {}", folder(want), folder(have))));
                }
                (errors, true)
            }
            None => {
                checks.push(line(Some(false), "No map.xml yet".into()));
                (1, false)
            }
        };
        checks.push(line(Some(true), format!("{kept} of {total} chunks kept")));
        let has_world_png = project_world_png;
        let png_panel = self.map_png_panel(has_world_png, cx);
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
                    .child(h2("map.png"))
                    .child(png_panel),
            );

        let dest = self.export_dest.display().to_string();
        let (has_png, has_entities) = self.project().map(|p| {
            let dim = pgm_world::find_region_dir(&p.world).and_then(|(_, r)| r.parent().map(Path::to_path_buf)).unwrap_or_else(|| p.world.clone());
            (p.world.join("map.png").is_file(), dim.join("entities").is_dir())
        }).unwrap_or((false, false));
        let dest_name = PathBuf::from(&dest).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| world_name.clone());
        // A file or folder of the export, with an icon for which it is.
        let file = |name: String, note: &'static str| {
            let folder = name.ends_with('/');
            div()
                .flex()
                .items_center()
                .gap(px(S2))
                .h(px(26.))
                .pl(px(S5))
                .child(icon(if folder { "folder-plain" } else { "file" }, 14.).text_color(color(theme::INK_3)))
                .child(mono(name.trim_end_matches('/').to_string()).flex_1().text_size(px(12.)))
                .child(div().text_size(px(12.)).text_color(color(theme::INK_3)).child(note))
        };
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
            .child(div().flex().flex_col().gap(px(6.)).child(theme::field_title("Export to")).child(self.export_dest_picker(cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().flex().items_center().gap(px(S2)).h(px(26.)).child(icon("folder-plain", 14.).text_color(color(theme::INK_2))).child(mono(dest_name.clone()).text_size(px(12.))))
                    .child(file("level.dat".into(), ""))
                    .child(file("region/".into(), "pruned"))
                    .when(has_entities, |d| d.child(file("entities/".into(), "pruned")))
                    .child(file("map.xml".into(), "from the editor"))
                    .child(file("map.png".into(), match self.map_png {
                        MapPng::Render => "rendered",
                        MapPng::World if has_png => "copied",
                        MapPng::World => "none",
                        MapPng::File(_) => "your image",
                    }))
                    .when(self.export_everything, |d| d.child(file("…".into(), "the rest of the world"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(S2))
                    .min_h(px(theme::CONTROL_H + 4.))
                    // Label first, switch after, as in every form.
                    .child(div().text_color(color(theme::INK_2)).child("Include everything else"))
                    .child(div().id("everything-help").child(icon("info", 14.).text_color(color(theme::INK_3))).tooltip(|_, cx| {
                        cx.new(|_| Tooltip("Off: only what PGM loads. On: also player data, stats, other dimensions and anything else in the world folder.".into())).into()
                    }))
                    .child(div().flex_1())
                    .child(self.export_everything_switch(cx)),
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

    fn export_everything_switch(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let on = self.export_everything;
        crate::panels::kit::switch("export-everything", on, None).on_click(cx.listener(move |this, _, _, cx| {
            this.export_everything = !on;
            cx.notify();
        }))
    }

    fn export_map(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(editor)) = (self.project(), self.editor()) else { return };
        let world = project.world.clone();
        let keep = project.map.read(cx).keep.clone();
        let text = editor.read(cx).text().to_string();
        let dest = self.export_dest.clone();
        let everything = self.export_everything;
        // The picture to write as map.png (the world's own is copied with the rest).
        let png: Option<Result<Vec<u8>, String>> = match &self.map_png {
            MapPng::World => None,
            MapPng::Render => Some(self.map_render.as_ref().ok_or_else(|| "the map.png render isn't ready".to_string()).and_then(|(_, img, _)| {
                let mut out = Vec::new();
                img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
                Ok(out)
            })),
            MapPng::File(path) => Some(image::open(path).map_err(|e| format!("couldn't read {}: {e}", path.display())).and_then(|img| {
                let mut out = Vec::new();
                img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
                Ok(out)
            })),
        };
        if dest.as_os_str().is_empty() {
            self.message = Some(("Choose a folder to export to".into(), true));
            cx.notify();
            return;
        }
        self.message = Some((format!("Exporting to {}…", dest.display()), false));
        cx.notify();
        let task = cx.background_spawn(async move {
            let report = if everything { prune_copy(&world, &dest, |x, z| keep.contains(&(x, z)))? } else { pgm_copy(&world, &dest, |x, z| keep.contains(&(x, z)))? };
            std::fs::write(dest.join("map.xml"), text)?;
            if let Some(png) = png {
                std::fs::write(dest.join("map.png"), png.map_err(anyhow::Error::msg)?)?;
            }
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

/// PGM's standard map.png size.
pub const MAP_PNG_W: u32 = 290;
pub const MAP_PNG_H: u32 = 246;

/// Which picture becomes map.png.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum MapPng {
    /// The fixed view drawn from the 3D renderer.
    #[default]
    Render,
    /// The map.png already in the world folder.
    World,
    /// An image the user picked.
    File(PathBuf),
}
