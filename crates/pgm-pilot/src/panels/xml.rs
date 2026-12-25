//! XML mode: outline, the editor, then proto, rename and problems.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use pgm_xml::model;
use pgm_xml::pgm::{self, FeatureIndex};

use crate::icons::icon;
use crate::templates::{POPULAR, TEMPLATES};
use crate::motion;
use crate::theme::{self, S1, S2, S3, S4, S5, color, h1, h2, label, mono, plural, primary_button};
use crate::viewport::Tooltip;
use crate::workspace::{Mode, Workspace};

/// A tab in the XML view's header, underlined when it's showing.
fn xml_tab(id: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .relative()
        .h_full()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(S3))
        .cursor_pointer()
        .when(on, |d| d.text_color(color(theme::INK)).child(div().absolute().bottom_0().left(px(S3)).right(px(S3)).h(px(2.)).rounded_full().bg(color(theme::ACCENT))))
        .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.text_color(color(theme::INK))))
}

/// The newest proto, as text.
pub fn latest_proto() -> String {
    pgm_xml::protos::format(pgm_xml::protos::LATEST)
}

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
        let includes_list = self.includes_list(cx);
        let changes = self.xml_changes.clone();
        let showing_changes = self.xml_show_changes;
        let changes_body = (showing_changes && self.include_view.is_none()).then(|| self.changes_view(&changes, cx));
        let ed = editor.read(cx);
        let doc = ed.doc();
        let meta = model::meta(doc);
        let index = FeatureIndex::build(doc);
        let problems = Self::problems(doc, &self.includes);
        let cursor_el = doc.element_at(ed.cursor());
        let active: Vec<_> = cursor_el.into_iter().chain(cursor_el.into_iter().flat_map(|e| doc.ancestors(e))).collect();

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
            .children(includes_list.map(|list| div().flex().flex_col().child(heading("Includes")).child(list)))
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
                    .map(|d| match &self.include_view {
                        // An include: its name, that it can't be changed, and the way back.
                        Some((id, _)) => d
                            .child(icon("lock", 12.).text_color(color(theme::INK_3)))
                            .child(mono(format!("{id}.xml")).text_size(px(12.)))
                            .child(label("Read-only: a shared include"))
                            .child(div().flex_1())
                            .child(theme::quiet_button("back-to-map", "close", "Back to map.xml").on_click(cx.listener(|this, _, _, cx| {
                                this.include_view = None;
                                cx.notify();
                            }))),
                        // map.xml, or what changed in it since it was opened.
                        None => d
                            .px(px(S1))
                            .child(
                                xml_tab("xml-tab-editor", !showing_changes)
                                    .child(mono("map.xml").text_size(px(12.)))
                                    .child(div().id("sync").size(px(16.)).flex().items_center().justify_center().child(div().size(px(6.)).rounded_full().bg(color(theme::ACCENT))).tooltip(move |_, cx| cx.new(|_| Tooltip(format!("In sync with the forms and 3D view · parsed in {micros} µs").into())).into()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.xml_show_changes = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                xml_tab("xml-tab-changes", showing_changes)
                                    .child("Changes")
                                    .when(changes.added > 0, |d| d.child(mono(format!("+{}", changes.added)).text_size(px(11.)).text_color(color(theme::ACCENT))))
                                    .when(changes.removed > 0, |d| d.child(mono(format!("−{}", changes.removed)).text_size(px(11.)).text_color(color(theme::ERR))))
                                    .tooltip(|_, cx| cx.new(|_| Tooltip("What changed in map.xml since you opened it".into())).into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.xml_show_changes = true;
                                        cx.notify();
                                    })),
                            )
                            .child(div().flex_1())
                            .when(showing_changes && !changes.is_empty(), |d| {
                                d.child(
                                    theme::quiet_button("copy-diff", "copy", "Copy diff")
                                        .tooltip(|_, cx| cx.new(|_| Tooltip("Copies the changes as a unified diff, to paste into a pull request or a message".into())).into())
                                        .on_click(cx.listener(|this, _, _, cx| this.copy_diff(cx))),
                                )
                            }),
                    }),
            )
            .child(div().flex_1().min_h(px(0.)).child(match (&self.include_view, changes_body) {
                (Some((_, inc)), _) => inc.clone().into_any_element(),
                (None, Some(body)) => body,
                (None, None) => editor.clone().into_any_element(),
            }));

        // Proto, rename (when the cursor is on an id), problems.
        let proto = meta.proto.clone().unwrap_or_else(|| "none (1.0.0)".into());
        let latest = pgm_xml::protos::of(ed.doc()) >= pgm_xml::protos::LATEST;
        let open = self.upgrade_open;
        let proto_row = div()
            .flex()
            .items_center()
            .gap(px(S2))
            .child(div().flex_1().text_color(color(theme::INK_2)).child("Proto"))
            .child(mono(proto.clone()))
            .when(!latest, |d| {
                d.child(
                    div()
                        .id("proto-upgrade")
                        .flex()
                        .items_center()
                        .gap(px(S1))
                        .px(px(S2))
                        .h(px(26.))
                        .rounded(px(theme::R))
                        .border_1()
                        .border_color(color(theme::HAIRLINE_STRONG))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(theme::RAISED)))
                        .child(if open { "Hide" } else { "Upgrade…" })
                        .tooltip(|_, cx| cx.new(|_| Tooltip(format!("See what changes between this proto and {}, then upgrade in one step.", latest_proto()).into())).into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.upgrade_open = !this.upgrade_open;
                            cx.notify();
                        })),
                )
            });
        let upgrade_panel = (!latest && open).then(|| self.upgrade_plan(ed.text(), cx));
        let upgrade_report = self.upgrade_report.as_ref().filter(|_| latest).map(|up| Self::upgrade_report_view(up, cx));
        let rename = self.rename_target.as_ref().map(|(ns, id)| {
            let refs = index.uses_of(*ns, id).len();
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
            .children(upgrade_panel)
            .children(upgrade_report)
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

    /// The lines that changed since map.xml was opened, three lines of context
    /// around each run; clicking one goes to it in the editor.
    fn changes_view(&self, changes: &crate::diff::Changes, cx: &mut Context<Self>) -> AnyElement {
        use crate::diff::Kind;
        if changes.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(S2))
                .bg(color(theme::BG))
                .child(icon("check", 18.).text_color(color(theme::INK_3)))
                .child(label("No changes since you opened map.xml"))
                .into_any_element();
        }
        let num = |n: Option<usize>| mono(n.map(|n| n.to_string()).unwrap_or_default()).w(px(40.)).flex_none().pr(px(S2)).text_right().text_size(px(11.)).text_color(color(theme::INK_3));
        let mut row_id = 0usize;
        let hunks = changes.hunks.iter().enumerate().map(|(h, hunk)| {
            let first = hunk.iter().find_map(|l| l.new.or(l.old)).unwrap_or(1);
            let last = hunk.iter().rev().find_map(|l| l.new.or(l.old)).unwrap_or(first);
            let head = div()
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(S4))
                .text_size(px(12.))
                .text_color(color(theme::INK_3))
                .when(h > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE)))
                .child(if first == last { format!("Line {first}") } else { format!("Lines {first}–{last}") });
            let rows = hunk.iter().map(|l| {
                row_id += 1;
                let (sign, bg, ink) = match l.kind {
                    Kind::Same => (" ", None, theme::INK_2),
                    Kind::Added => ("+", Some(theme::alpha(theme::ACCENT, 0.12)), theme::INK),
                    Kind::Removed => ("−", Some(theme::alpha(theme::ERR, 0.12)), theme::INK),
                };
                let sign_ink = match l.kind {
                    Kind::Added => theme::ACCENT,
                    Kind::Removed => theme::ERR,
                    Kind::Same => theme::INK_3,
                };
                let off = l.offset;
                div()
                    .id(("diff-line", row_id))
                    .flex()
                    .items_center()
                    .h(px(20.))
                    .cursor_pointer()
                    .when_some(bg, |d, bg| d.bg(bg))
                    .hover(|s| s.bg(color(theme::RAISED)))
                    .child(num(l.old))
                    .child(num(l.new))
                    .child(mono(sign).w(px(16.)).flex_none().text_size(px(12.)).text_color(color(sign_ink)))
                    .child(mono(l.text.replace('\t', "    ")).flex_1().min_w(px(0.)).whitespace_nowrap().overflow_hidden().text_size(px(12.)).text_color(color(ink)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.xml_show_changes = false;
                        this.reveal(off, w, cx);
                    }))
            });
            div().flex().flex_col().child(head).children(rows).pb(px(S2))
        });
        div().id("xml-changes").size_full().overflow_y_scroll().bg(color(theme::BG)).children(hunks).into_any_element()
    }

    /// Copies what changed as a unified diff.
    fn copy_diff(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(editor)) = (self.project(), self.editor()) else { return };
        let text = crate::diff::unified(&p.original, editor.read(cx).text());
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.message = Some(("Copied the changes as a diff".into(), false));
        cx.notify();
    }

    /// The upgrade's plan: each change on the way to the latest proto that
    /// touches this map, then the button.
    fn upgrade_plan(&self, text: &str, cx: &Context<Self>) -> AnyElement {
        let up = pgm_xml::protos::upgrade(text);
        let latest = latest_proto();
        let body = if up.steps.is_empty() {
            vec![label(format!("Nothing in this map changes meaning between {} and {latest}; only the proto number moves.", pgm_xml::protos::format(up.from))).into_any_element()]
        } else {
            Self::steps_view(&up.steps, false)
        };
        motion::enter(
            div()
                .id("upgrade-plan")
                .flex()
                .flex_col()
                .gap(px(S3))
                .child(div().flex().items_baseline().gap(px(S2)).child(h2(format!("To {latest}"))).child(label(format!("from {}", pgm_xml::protos::format(up.from)))))
                .children(body)
                .child(primary_button("do-upgrade", format!("Upgrade to {latest}")).on_click(cx.listener(|this, _, _, cx| this.upgrade_proto(cx)))),
            "upgrade-plan",
            6.,
        )
        .into_any_element()
    }

    /// After upgrading: what was fixed and what's left to check.
    fn upgrade_report_view(up: &pgm_xml::protos::Upgrade, cx: &Context<Self>) -> AnyElement {
        let checks: usize = up.steps.iter().map(|s| s.check.len()).sum();
        div()
            .flex()
            .flex_col()
            .gap(px(S3))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(S2))
                    .child(h2("Upgraded").flex_1())
                    .child(theme::icon_button("upgrade-report-close", "close").tooltip(|_, cx| cx.new(|_| Tooltip("Dismiss".into())).into()).on_click(cx.listener(|this, _, _, cx| {
                        this.upgrade_report = None;
                        cx.notify();
                    }))),
            )
            .child(label(if checks == 0 { format!("From proto {}. Nothing needs checking.", pgm_xml::protos::format(up.from)) } else { format!("From proto {}. Check {} below.", pgm_xml::protos::format(up.from), if checks == 1 { "the item" } else { "the items" }) }))
            .children(Self::steps_view(&up.steps, true))
            .into_any_element()
    }

    /// Each change: its version and title, what was (or will be) fixed, and
    /// what needs a look.
    fn steps_view(steps: &[pgm_xml::protos::Step], done: bool) -> Vec<AnyElement> {
        let item = |ok: bool, text: String| {
            div()
                .flex()
                .items_start()
                .gap(px(S2))
                .child(div().pt(px(2.)).child(icon(if ok { "check" } else { "warning" }, 13.).text_color(color(if ok { theme::ACCENT } else { theme::WARN }))))
                .child(div().flex_1().min_w(px(0.)).text_size(px(12.)).line_height(px(18.)).text_color(color(theme::INK_2)).child(theme::code_text(&text)))
        };
        steps
            .iter()
            .map(|s| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().flex().items_start().gap(px(S2)).child(mono(pgm_xml::protos::format(s.version)).flex_none().line_height(px(18.)).text_size(px(12.)).text_color(color(theme::INK_3))).child(div().flex_1().min_w(px(0.)).text_size(px(12.)).line_height(px(18.)).font_weight(gpui::FontWeight::MEDIUM).child(s.title)))
                    .children(s.fixed.iter().map(|f| item(true, if done { f.clone() } else { {
                        // The plan says what will happen; the report, what did.
                        let (first, rest) = f.split_once(' ').unwrap_or((f.as_str(), ""));
                        let now = match first {
                            "Moved" => "Moves",
                            "Marked" => "Marks",
                            "Changed" => "Changes",
                            "Renamed" => "Renames",
                            "Kept" => "Keeps",
                            "Gave" => "Gives",
                            other => other,
                        };
                        format!("{now} {rest}")
                    } })))
                    .children(s.check.iter().map(|c| item(false, c.clone())))
                    .into_any_element()
            })
            .collect()
    }

    /// The map's includes, found or not, and where they're looked for.
    fn includes_list(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let inc = &self.includes;
        let found = &inc.resolved.includes;
        if inc.requests.is_empty() && found.is_empty() {
            return None;
        }
        let row = |key: String, name: String, ic: &'static str, tint: u32, note: Option<&'static str>, tip: String, open: bool, cx: &mut Context<Self>| {
            let id = name.clone();
            let showing = self.include_view.as_ref().is_some_and(|(v, _)| *v == name);
            div()
                .id(SharedString::from(key))
                .flex()
                .items_center()
                .gap(px(S2))
                .h(px(26.))
                .mx(px(S2))
                .px(px(S2))
                .rounded(px(theme::R))
                .text_size(px(12.))
                .when(showing, |d| d.bg(color(theme::RAISED_2)).text_color(color(theme::INK)))
                .when(!showing, |d| d.text_color(color(theme::INK_2)))
                .when(open, |d| d.cursor_pointer().hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK))))
                .child(icon(ic, 12.).text_color(color(tint)))
                .child(mono(name).flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_size(px(12.)))
                .children(note.map(|n| div().flex_none().text_size(px(11.)).text_color(color(theme::INK_3)).child(n)))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone().into())).into())
                .when(open, |d| d.on_click(cx.listener(move |this, _, _, cx| this.open_include(&id, cx))))
        };
        let mut list = div().flex().flex_col();
        // The map's own, in its order; then what they and global bring in.
        for (i, r) in inc.requests.iter().enumerate() {
            let key = format!("inc-{i}");
            list = list.child(if r.legacy {
                row(key, r.name.clone(), "warning", theme::WARN, None, "PGM no longer reads includes by file; use <include id=\"…\"/>".into(), false, cx)
            } else if let Some(f) = found.iter().find(|f| f.id == r.name) {
                row(key, r.name.clone(), "lock", theme::INK_3, None, format!("{} · click to read it", f.path.display()), true, cx)
            } else {
                row(key, r.name.clone(), "warning", theme::WARN, None, "Not in your includes folder: names it defines aren't checked".into(), false, cx)
            });
        }
        for (i, f) in found.iter().filter(|f| f.nested).enumerate() {
            let (note, tip) = if f.id == "global" { (Some("every map"), "PGM adds global.xml to every map") } else { (Some("nested"), "Pulled in by another include") };
            list = list.child(row(format!("inc-n-{i}"), f.id.clone(), "lock", theme::INK_3, note, format!("{tip} · {} · click to read it", f.path.display()), true, cx));
        }
        // Where they come from, and how to get them when there's nowhere yet.
        let home = std::env::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
        let source = match inc.folders.first() {
            Some(d) => format!("From {}", d.display().to_string().replacen(&home, "~", 1)),
            None => "No includes folder yet".into(),
        };
        let downloading = self.includes_downloading;
        let has_download = crate::includes::downloaded().is_some_and(|d| inc.folders.contains(&d));
        list = list.child(
            div()
                .flex()
                .flex_col()
                .gap(px(S1))
                .px(px(S4))
                .pt(px(S2))
                .child(div().text_size(px(11.)).text_color(color(theme::INK_3)).child(source))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(S1))
                        .ml(px(-6.))
                        .child(theme::quiet_button("inc-choose", "folder-plain", "Choose…").tooltip(|_, cx| cx.new(|_| Tooltip("Pick a folder of include files, such as a maps repository's includes folder".into())).into()).on_click(cx.listener(|this, _, w, cx| this.choose_includes_folder(w, cx))))
                        .child(
                            theme::quiet_button("inc-download", "download", if downloading { "Downloading…" } else if has_download { "Update" } else { "Download" })
                                .tooltip(|_, cx| cx.new(|_| Tooltip(format!("Download the public includes from github.com/{} to ~/.pgm-pilot/includes", crate::includes::PUBLIC_REPO).into())).into())
                                .when(!downloading, |d| d.on_click(cx.listener(|this, _, _, cx| this.download_includes(cx)))),
                        ),
                ),
        );
        Some(list)
    }

    /// Shows an include in place of map.xml, read-only.
    pub fn open_include(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(inc) = self.includes.resolved.includes.iter().find(|i| i.id == id) else { return };
        let (text, path) = (inc.text.clone(), inc.path.clone());
        let ed = cx.new(|cx| {
            let mut e = crate::editor::XmlEditor::new(text, Some(path), cx);
            e.read_only = true;
            e
        });
        self.include_view = Some((id.to_string(), ed));
        self.xml_show_changes = false;
        cx.notify();
    }

    fn choose_includes_folder(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Use as includes folder".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                if let Some(dir) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        let mut prefs = crate::ui_prefs::load();
                        prefs.includes_dir = Some(dir.clone());
                        crate::ui_prefs::save(&prefs);
                        this.refresh_includes(true, cx);
                        let n = std::fs::read_dir(&dir).map(|it| it.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "xml")).count()).unwrap_or(0);
                        this.message = Some(if n == 0 { (format!("{} has no .xml include files", dir.display()), true) } else { (format!("Includes from {} ({})", dir.display(), plural(n, "file", "files")), false) });
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn download_includes(&mut self, cx: &mut Context<Self>) {
        self.includes_downloading = true;
        cx.notify();
        let task = cx.background_spawn(async move { crate::includes::download() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.includes_downloading = false;
                this.refresh_includes(true, cx);
                this.message = Some(match result {
                    Ok(n) => (format!("Downloaded {} from {}", plural(n, "include", "includes"), crate::includes::PUBLIC_REPO), false),
                    Err(e) => (format!("Couldn't download the includes: {e:#}"), true),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
