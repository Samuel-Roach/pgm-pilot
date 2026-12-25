//! The welcome screen: open a world, see what was found, then open it.

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use crate::icons::icon;
use crate::motion;
use crate::theme::{self, S1, S2, S3, S4, S5, button, color, h1, h2, label, mono, primary_button};
use crate::viewport::Tooltip;
use crate::workspace::{OpenWorld, Screen, Workspace};

fn size_label(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.;
    if mb >= 10. { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

impl Workspace {
    pub fn render_welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let home = std::env::var("HOME").unwrap_or_default();
        let header = div()
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(S2))
            .px(px(S4))
            .bg(color(theme::SURFACE))
            .border_b_1()
            .border_color(color(theme::HAIRLINE))
            .child(icon("logo", 18.).text_color(color(theme::ACCENT)))
            .child(div().font_family(theme::HEAD).font_weight(FontWeight::SEMIBOLD).child("PGM Pilot"));

        let recent = self.recent.iter().enumerate().map(|(i, p)| {
            let path = p.clone();
            let forget = p.clone();
            let row: SharedString = format!("recent-row-{i}").into();
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let unsaved = crate::recovery::has(&p.join("map.xml"));
            let shown = p.parent().map(|d| d.display().to_string().replacen(&home, "~", 1)).unwrap_or_default();
            motion::stagger(
                div()
                    .id(("recent", i))
                    .group(row.clone())
                    .flex()
                    .items_center()
                    .gap(px(S3))
                    .h(px(48.))
                    .px(px(S2))
                    .rounded(px(theme::R))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(theme::RAISED)))
                    .active(|s| s.opacity(0.8))
                    .child(icon("folder", 18.).text_color(color(theme::INK_3)))
                    .child(div().flex_1().flex().flex_col().min_w(px(0.)).child(div().flex().items_baseline().gap(px(S2)).child(div().font_weight(FontWeight::MEDIUM).child(name.replace('_', " "))).when(unsaved, |d| d.child(div().text_size(px(11.)).text_color(color(theme::ACCENT)).child("Unsaved changes")))).child(mono(shown).text_size(px(11.)).text_color(color(theme::INK_3)).overflow_hidden().whitespace_nowrap()))
                    .child(div().opacity(0.).group_hover(row, |s| s.opacity(1.)).child(theme::danger_icon_button(("forget-recent", i), "close").tooltip(|_, cx| cx.new(|_| Tooltip("Remove from Recent (the world isn't deleted)".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.forget_recent(&forget, cx);
                    }))))
                    // One click shows the world's details; a double click opens it.
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, w, cx| if e.click_count() >= 2 { this.check_and_open(path.clone(), w, cx) } else { this.check(path.clone(), cx) })),
                SharedString::from(format!("recent-in-{i}")),
                i,
            )
        });

        let left = div()
            .flex_1()
            .min_w(px(280.))
            .max_w(px(520.))
            .flex()
            .flex_col()
            .gap(px(S5))
            .child(div().flex().flex_col().gap(px(S2)).child(h1("Open a world")).child(label("Minecraft 1.8 or newer. Your files are never changed: pruning and export write copies.")))
            .child(
                div()
                    .id("drop")
                    .h(px(160.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(S2))
                    .bg(color(theme::SURFACE))
                    .border_1()
                    .border_dashed()
                    .border_color(color(theme::HAIRLINE_STRONG))
                    .rounded(px(theme::R))
                    .cursor_pointer()
                    .hover(|s| s.border_color(color(theme::ACCENT)).bg(color(theme::RAISED)))
                    .active(|s| s.opacity(0.85))
                    .child(icon("upload", 24.).text_color(color(theme::INK_2)))
                    .child(div().child("Drop a world folder, or click to browse"))
                    .child(div().text_size(px(12.)).text_color(color(theme::INK_3)).child("⌘O"))
                    .on_click(cx.listener(|this, _, w, cx| this.prompt_open(&OpenWorld, w, cx))),
            )
            .when(!self.recent.is_empty(), |d| d.child(div().flex().flex_col().gap(px(S1)).child(h2("Recent").pb(px(S1))).children(recent)));

        let right: Option<gpui::Div> = match &self.screen {
            Screen::Loading(p) => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(S2))
                    .child(h2(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
                    .child(label("Reading chunks, building the 3D view and parsing map.xml…")),
            ),
            Screen::Welcome(Some(check)) => {
                let mut rows: Vec<(bool, &str, String)> = Vec::new();
                match &check.level {
                    Some(l) => rows.push((true, "Minecraft", format!("{}{}", l.version.label(), l.level_name.as_ref().map(|n| format!(" · “{n}”")).unwrap_or_default()))),
                    None => rows.push((false, "level.dat", "Missing or unreadable".into())),
                }
                rows.push((
                    check.region_files > 0,
                    "Regions",
                    match check.dimension {
                        Some(_) => format!("{} files", check.region_files),
                        None => "No region folder".into(),
                    },
                ));
                rows.push((true, "Size", size_label(check.bytes)));
                match &check.xml {
                    Some((name, proto)) => rows.push((true, "map.xml", format!("{} · proto {}", name.clone().unwrap_or_else(|| "no name".into()), proto.clone().unwrap_or_else(|| "?".into())))),
                    None => rows.push((true, "map.xml", "None yet: pick a gamemode template".into())),
                }
                let can_open = check.region_files > 0;
                let old_proto = check.xml.as_ref().and_then(|(_, p)| p.clone()).filter(|p| pgm_xml::protos::parse(p).is_none_or(|v| v < pgm_xml::protos::LATEST));
                let path = check.path.clone();
                let path2 = check.path.clone();
                let has_xml = check.xml.is_some();
                let title = check.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(S5))
                        .child(div().flex().flex_col().gap(px(2.)).child(h1(title.replace('_', " "))).child(mono(check.path.display().to_string().replacen(&home, "~", 1)).text_size(px(11.)).text_color(color(theme::INK_3))))
                        .child(div().flex().flex_col().children(rows.into_iter().enumerate().map(|(i, (ok, k, v))| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(S3))
                                .h(px(36.))
                                .when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE)))
                                .child(icon(if ok { "check" } else { "close" }, 14.).text_color(color(if ok { theme::ACCENT } else { theme::ERR })))
                                .child(div().w(px(90.)).flex_none().text_color(color(theme::INK_2)).child(k))
                                .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().child(v))
                        })))
                        .children(old_proto.map(|p| div().flex().items_center().gap(px(S2)).child(icon("warning", 14.).text_color(color(theme::WARN))).child(label(format!("Written for proto {p}. It opens as that version.")))))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(S2))
                                .when(can_open, |d| d.child(primary_button("open-project", "Open").px(px(S5)).on_click(cx.listener(move |this, _, w, cx| this.open_world(path.clone(), false, w, cx)))))
                                .when(can_open && has_xml, |d| {
                                    d.child(
                                        button("fresh", "Start a new map.xml")
                                            .tooltip(|_, cx| cx.new(|_| Tooltip("The existing map.xml is replaced only when you save".into())).into())
                                            .on_click(cx.listener(move |this, _, w, cx| this.open_world(path2.clone(), true, w, cx))),
                                    )
                                }),
                        ),
                )
            }
            _ => None,
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div().id("welcome-scroll").flex_1().overflow_y_scroll().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(1120.))
                        .flex()
                        .flex_wrap()
                        .gap(px(56.))
                        .px(px(S5))
                        .py(px(48.))
                        .child(left)
                        .children(right.map(|r| motion::enter(div().flex_1().min_w(px(280.)).max_w(px(480.)).child(r), "check-in", 8.))),
                ),
            )
            .into_any_element()
    }
}
