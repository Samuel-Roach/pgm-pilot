//! XML mode: outline, the editor, then proto, rename and problems.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use pgm_xml::model;
use pgm_xml::pgm::{self, FeatureIndex};

use crate::icons::icon;
use crate::templates::{POPULAR, TEMPLATES};
use crate::motion;
use crate::theme::{self, S2, S3, S4, S5, color, h1, h2, label, mono, plural};
use crate::viewport::Tooltip;
use crate::workspace::{Mode, Workspace};

pub const LATEST_PROTO: &str = "1.5.1";

impl Workspace {
    fn render_template_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = TEMPLATES.iter().enumerate().map(|(i, t)| {
            motion::stagger(
                div()
                    .id(("template", i))
                    .w(px(260.))
                    .flex()
                    .items_center()
                    .gap(px(S3))
                    .h(px(40.))
                    .px(px(S2))
                    .rounded(px(theme::R))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(theme::RAISED)))
                    .active(|s| s.opacity(0.8))
                    .child(div().flex_1().child(t.name))
                    .child(mono(t.id).text_size(px(11.)).text_color(color(theme::INK_3)))
                    .on_click(cx.listener(move |this, _, w, cx| this.create_from_template(i, w, cx))),
                ("template-in", i),
                i,
            )
        });
        let popular: Vec<_> = rows.by_ref().take(POPULAR).collect();
        div()
            .id("templates")
            .size_full()
            .overflow_y_scroll()
            .px(px(40.))
            .py(px(32.))
            .flex()
            .flex_col()
            .gap(px(S2))
            .child(h1("Start from a gamemode"))
            .child(label("Each template has the modules its gamemode usually uses, with no areas filled in. Draw spawns and objectives in 3D."))
            .child(div().pt(px(S4)).flex().flex_wrap().gap_x(px(S5)).children(popular))
            .child(div().pt(px(S5)).child(h2("Other gamemodes")))
            .child(div().pt(px(S2)).flex().flex_wrap().gap_x(px(S5)).children(rows))
            .into_any_element()
    }

    pub fn render_xml(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.editor() else { return self.render_template_picker(cx) };
        let ed = editor.read(cx);
        let doc = ed.doc();
        let meta = model::meta(doc);
        let index = FeatureIndex::build(doc);
        let problems = Self::problems(doc);
        let cursor_el = doc.element_at(ed.cursor());
        let active: Vec<_> = cursor_el.into_iter().chain(cursor_el.into_iter().flat_map(|e| doc.ancestors(e))).collect();
        let includes: Vec<String> = doc.elements().filter(|&e| doc.name(e) == Some("include")).filter_map(|e| doc.attr_value(e, "id").or_else(|| doc.attr_value(e, "src")).map(|v| v.into_owned())).collect();

        let outline = pgm::outline(doc).into_iter().enumerate().map(|(i, item)| {
            let on = active.contains(&item.element);
            let off = doc.node(item.element).range.start;
            div()
                .id(("outline", i))
                .flex()
                .items_center()
                .h(px(26.))
                .mx(px(S2))
                .pl(px(S2 + 12. * item.depth as f32))
                .pr(px(S2))
                .rounded(px(theme::R))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |d| d.bg(color(theme::RAISED_2)).text_color(color(theme::INK)))
                .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK))))
                .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(item.label))
                .on_click(cx.listener(move |this, _, w, cx| this.reveal(off, w, cx)))
        });
        let heading = |t: &'static str| div().px(px(S4)).pt(px(S4)).pb(px(6.)).text_size(px(12.)).text_color(color(theme::INK_3)).child(t);
        let left = div()
            .id("xml-left")
            .flex_none()
            .w(px(232.))
            .h_full()
            .overflow_y_scroll()
            .bg(color(theme::SURFACE))
            .border_r_1()
            .border_color(color(theme::HAIRLINE))
            .pb(px(S4))
            .flex()
            .flex_col()
            .when(!includes.is_empty(), |d| {
                d.child(heading("Includes")).children(includes.into_iter().map(|name| {
                    div()
                        .id(SharedString::from(format!("inc-{name}")))
                        .flex()
                        .items_center()
                        .gap(px(S2))
                        .h(px(26.))
                        .px(px(S4))
                        .text_color(color(theme::INK_2))
                        .child(icon("lock", 12.).text_color(color(theme::INK_3)))
                        .child(mono(name).text_size(px(12.)))
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Read-only: includes are shared files".into())).into())
                }))
            })
            .child(heading("Outline"))
            .children(outline);

        let micros = ed.parse_micros;
        let center = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(S2))
                    .h(px(40.))
                    .px(px(S4))
                    .bg(color(theme::SURFACE))
                    .border_b_1()
                    .border_color(color(theme::HAIRLINE))
                    .child(mono("map.xml").text_size(px(12.)))
                    .child(div().id("sync").size(px(16.)).flex().items_center().justify_center().child(div().size(px(6.)).rounded_full().bg(color(theme::ACCENT))).tooltip(move |_, cx| cx.new(|_| Tooltip(format!("In sync with the forms and 3D view · parsed in {micros} µs").into())).into())),
            )
            .child(div().flex_1().min_h(px(0.)).child(editor.clone()));

        // Proto, rename (when the cursor is on an id), problems.
        let proto = meta.proto.clone().unwrap_or_else(|| "?".into());
        let latest = proto == LATEST_PROTO;
        let proto_row = div()
            .flex()
            .items_center()
            .gap(px(S2))
            .child(div().flex_1().text_color(color(theme::INK_2)).child("Proto"))
            .child(mono(proto.clone()))
            .when(!latest, |d| {
                d.child(div().id("proto-old").child(icon("info", 14.).text_color(color(theme::INK_3))).tooltip(|_, cx| cx.new(|_| Tooltip(format!("The latest is {LATEST_PROTO}. An upgrade assistant is still TODO.").into())).into()))
            });
        let rename = self.rename_target.as_ref().map(|(ns, id)| {
            let refs = index.references_to(*ns, id).count();
            motion::enter(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().flex().items_baseline().gap(px(S2)).child(h2("Rename")).child(label(format!("{} · {}", ns.label(), plural(refs, "use", "uses")))))
                    .child(self.rename.clone()),
                SharedString::from(format!("rename-{id}")),
                6.,
            )
        });
        let n = problems.len();
        let list = self.problem_list(&problems, ed.line_index(), cx);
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
            .child(proto_row)
            .children(rename)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(S2))
                    .child(div().flex().items_baseline().gap(px(S2)).child(h2("Problems")).child(label(n.to_string())))
                    .when(n == 0, |d| d.child(div().flex().items_center().gap(px(S2)).child(icon("check", 14.).text_color(color(theme::ACCENT))).child(label("None"))))
                    .when(n > 0, |d| d.child(div().flex_1().min_h(px(0.)).mx(px(-12.)).child(list))),
            );

        let _ = Mode::Xml;
        div().size_full().flex().child(left).child(center).child(right).into_any_element()
    }
}
