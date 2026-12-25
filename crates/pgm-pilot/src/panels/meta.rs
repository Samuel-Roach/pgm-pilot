//! Metadata & Modules: map info, teams and every module as forms, with
//! map.xml in a panel that opens beside them on request.

use std::time::Duration;

use gpui::{Animation, AnimationExt, AnyElement, Context, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px};
use pgm_xml::model;
use pgm_xml::pgm::{self, FeatureIndex, Namespace};
use pgm_xml::schema;

use super::modules::modules_in;
use crate::icons::icon;
use crate::motion;
use crate::theme::{self, R, S1, S2, S3, S4, S5, chip, color, h1, label, mono};
use crate::viewport::Tooltip;
use crate::workspace::{Mode, Workspace};

/// The popular gamemodes first (`POPULAR_GAMEMODES` of them), then the rest; each group alphabetical.
const GAMEMODES: &[(&str, &str)] = &[
    ("ctf", "Capture the Flag"),
    ("ctw", "Capture the Wool"),
    ("dtc", "Destroy the Core"),
    ("dtm", "Destroy the Monument"),
    ("koth", "King of the Hill"),
    ("tdm", "Team Deathmatch"),
    ("arcade", "Arcade"),
    ("bedwars", "Bed Wars"),
    ("blitz", "Blitz"),
    ("bridge", "Bridge"),
    ("cp", "Control Points"),
    ("ffa", "Free for All"),
    ("infection", "Infection"),
    ("kotf", "King of the Flag"),
    ("mixed", "Mixed"),
    ("payload", "Payload"),
    ("rage", "Rage"),
    ("scorebox", "Scorebox"),
    ("skywars", "Skywars"),
    ("sg", "Survival Games"),
];
const POPULAR_GAMEMODES: usize = 6;

/// Below this width the XML panel floats over the forms instead of beside them.
const DOCK_MIN: f32 = 1180.;
/// Below this width the section list folds into a menu.
const NAV_MIN: f32 = 760.;

fn group(title: &'static str) -> gpui::Div {
    div().flex().flex_col().gap(px(S3)).child(theme::h2(title))
}

/// Colours offered to new teams, in order.
const TEAM_COLOURS: &[(&str, &str)] = &[("red", "Red"), ("blue", "Blue"), ("green", "Green"), ("yellow", "Yellow"), ("aqua", "Aqua"), ("gold", "Gold"), ("light purple", "Pink"), ("dark aqua", "Teal"), ("white", "White"), ("gray", "Grey")];

impl Workspace {
    /// Adds a team in a colour no other team uses, creating `<teams>` if needed.
    pub fn add_team(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let (xml, wrap) = {
            let doc = editor.read(cx).doc();
            let used: Vec<String> = model::team_colors(doc).into_iter().map(|(_, c)| c.replace('_', " ").to_ascii_lowercase()).collect();
            let (col, name) = TEAM_COLOURS.iter().copied().find(|(c, _)| !used.iter().any(|u| u == c)).unwrap_or(("white", "Team"));
            let id = pgm_xml::regions::unique_id(doc, &format!("{}-team", name.to_ascii_lowercase()));
            let max = doc.elements().find(|&e| doc.name(e) == Some("team")).and_then(|e| doc.attr_value(e, "max")).map(|m| m.into_owned()).unwrap_or_else(|| "8".into());
            let team = format!("<team id=\"{id}\" color=\"{col}\" max=\"{max}\">{name}</team>");
            let has_teams = doc.root_element().is_some_and(|r| doc.child_elements(r).any(|c| doc.name(c) == Some("teams")));
            (if has_teams { team } else { format!("<teams>\n    {team}\n</teams>") }, !has_teams)
        };
        self.edit_doc(cx, |doc| {
            let Some(root) = doc.root_element() else { return Vec::new() };
            let target = if wrap { Some(root) } else { doc.child_elements(root).find(|&c| doc.name(c) == Some("teams")) };
            target.and_then(|t| pgm_xml::edit::append_child(doc, t, &xml)).into_iter().collect()
        });
        self.seq += 1;
        cx.notify();
    }

    pub fn render_meta(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.editor() else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(div().flex().flex_col().gap(px(12.)).items_center().child(label("This world has no map.xml yet.")).child(theme::primary_button("to-templates", "Choose a gamemode").on_click(cx.listener(|this, _, w, cx| this.set_mode(Mode::Xml, w, cx)))))
                .into_any_element();
        };
        let width = f32::from(window.viewport_size().width);
        let narrow = width < NAV_MIN;
        // Narrow windows give labels less room, so values keep theirs.
        self.field_label_w = if width < 560. { 112. } else { theme::LABEL_W };
        let lw = self.field_label_w;
        let current = self.meta_section.clone();
        // Inputs for what each person did (optional for authors too), made before the document is borrowed below.
        let contributors: Vec<(String, String)> = {
            let doc = editor.read(cx).doc();
            let meta = model::meta(doc);
            meta.authors.iter().chain(&meta.contributors).map(|a| (super::modules::path_of(doc, a.element), a.contribution.clone().unwrap_or_default())).collect()
        };
        let mut contribution_ins = std::collections::HashMap::new();
        for (path, value) in contributors {
            let p = path.clone();
            let inp = self.module_input(format!("{path}@contribution"), &value, false, "What they did", window, cx, move |this, t, cx| this.set_module_attr(&p, "contribution", &t, cx));
            contribution_ins.insert(path, inp);
        }
        let (info, teams, filter_list, nav_modules, absent, team_count) = {
            let ed = editor.read(cx);
            let doc = ed.doc();
            let meta = model::meta(doc);
            let index = FeatureIndex::build(doc);
            let nav_modules = modules_in(doc);
            // Hills are control points by another name: only Control points is offered.
            let absent: Vec<&'static schema::ModuleSpec> = schema::modules().iter().filter(|m| m.tag != "hills" && !nav_modules.iter().any(|n| n.tag == m.tag || (m.tag == "control-points" && n.tag == "hills"))).collect();
            let team_count = self.team_inputs.len();

            // Map info.
            let input_of = |tag: &str| self.meta_inputs.iter().find(|(t, _)| *t == tag).map(|(_, i)| i.clone().into_any_element()).unwrap_or_else(|| div().into_any_element());
            let chosen: Vec<&str> = meta.gamemodes.iter().filter_map(|g| GAMEMODES.iter().find(|(id, _)| id == g).map(|(_, n)| *n)).collect();
            let gm_open = self.module_popup.as_deref() == Some("gamemode");
            let gm_exit = !gm_open && self.popup_exit.as_deref() == Some("gamemode");
            let mut gm = div().relative().flex().flex_col().child(
                div()
                    .id("gamemode")
                    .flex()
                    .items_center()
                    .gap(px(S2))
                    .h(px(theme::CONTROL_H))
                    .px(px(10.))
                    .rounded(px(R))
                    .bg(color(if gm_open { theme::RAISED_2 } else { theme::RAISED }))
                    .hover(|s| s.bg(color(theme::RAISED_2)))
                    .cursor_pointer()
                    .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_color(color(if chosen.is_empty() { theme::INK_3 } else { theme::INK })).child(if chosen.is_empty() { "Choose…".to_string() } else { chosen.join(", ") }))
                    .child(motion::chevron(SharedString::from(format!("gm-chev-{gm_open}")), gm_open, color(theme::INK_3)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_popup("gamemode", cx))),
            );
            if gm_open || gm_exit {
                let current_gm = meta.gamemodes.clone();
                let menu = div()
                    .w(px(440.))
                    .p(px(theme::S1))
                    .rounded(px(R))
                    .bg(color(theme::RAISED))
                    .border_1()
                    .border_color(color(theme::HAIRLINE_STRONG))
                    .shadow_lg()
                    .flex()
                    .flex_wrap()
                    .children(GAMEMODES.iter().enumerate().flat_map(|(i, &(id, name))| {
                        let on = current_gm.iter().any(|g| g == id);
                        // A hairline between the popular gamemodes and the rest.
                        let rule = (i == POPULAR_GAMEMODES).then(|| div().w_full().my(px(4.)).h(px(1.)).bg(color(theme::HAIRLINE)).into_any_element());
                        let item = div()
                            .id(id)
                            .w(px(214.))
                            .flex()
                            .items_center()
                            .gap(px(S2))
                            .h(px(28.))
                            .px(px(S2))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .child(div().w(px(14.)).child(if on { icon("check", 14.).text_color(color(theme::ACCENT)).into_any_element() } else { div().into_any_element() }))
                            .child(name)
                            .on_click(cx.listener(move |this, _, _, cx| this.edit_doc(cx, |doc| model::set_gamemode(doc, id).into_iter().collect())));
                        rule.into_iter().chain(std::iter::once(item.into_any_element()))
                    }));
                let menu = menu.when(gm_open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
                gm = gm.child(motion::dropdown(menu, format!("gm-{}", self.seq), gm_open, theme::CONTROL_H + 4.));
            }

            // People: one row each, with what's known about them.
            let mut everyone: Vec<(model::Author, bool, String)> = meta
                .authors
                .iter()
                .map(|a| (a.clone(), false))
                .chain(meta.contributors.iter().map(|a| (a.clone(), true)))
                .map(|(a, c)| {
                    let path = super::modules::path_of(doc, a.element);
                    (a, c, path)
                })
                .collect();
            // People stay where they first appeared: switching a role moves them
            // between <authors> and <contributors> in the XML, but not in this list.
            let person_key = |a: &model::Author| a.uuid.clone().or_else(|| a.name.clone()).unwrap_or_default();
            for (a, _, _) in &everyone {
                let k = person_key(a);
                if !self.people_order.contains(&k) {
                    self.people_order.push(k);
                }
            }
            everyone.sort_by_key(|(a, _, _)| self.people_order.iter().position(|k| *k == person_key(a)).unwrap_or(usize::MAX));
            if std::env::var("PGM_PILOT_DEBUG_PEOPLE").is_ok() {
                eprintln!("people {:?} keys {:?}", everyone.iter().map(|(a, c, p)| (a.name.clone(), *c, p.clone())).collect::<Vec<_>>(), contribution_ins.keys().collect::<Vec<_>>());
            }
            let contribution_inputs: Vec<Option<gpui::Entity<crate::line_input::LineInput>>> = everyone.iter().map(|(_, _, path)| contribution_ins.get(path).cloned()).collect();
            let people = everyone.into_iter().zip(contribution_inputs).enumerate().map(|(i, ((a, is_contributor, _), contribution))| {
                let name = a.name.clone().or_else(|| a.uuid.as_ref().and_then(|u| self.author_names.get(u).cloned())).unwrap_or_else(|| "Unknown player".into());
                let el = a.element;
                let has_uuid = a.uuid.is_some();
                // Their face, once it's loaded; the outline icon until then, or with no skin.
                let head: AnyElement = match a.uuid.as_ref().and_then(|u| self.author_heads.get(&u.trim().to_ascii_lowercase()).cloned().flatten()) {
                    Some(img) => div().size(px(20.)).flex_none().rounded(px(3.)).overflow_hidden().child(gpui::img(img).size(px(20.))).into_any_element(),
                    None => div().size(px(20.)).flex_none().flex().items_center().justify_center().child(icon("user", 16.).text_color(color(theme::INK_3))).into_any_element(),
                };
                // The role is a two-way switch: click to move the person to the other list.
                let person = a.clone();
                let mut role = div().id(("role", i)).flex().p(px(2.)).gap(px(2.)).rounded(px(R)).bg(color(theme::RAISED));
                for (text, c) in [("Author", false), ("Contributor", true)] {
                    let on = c == is_contributor;
                    let person = person.clone();
                    role = role.child(chip(SharedString::from(format!("role-{i}-{text}")), text, on).on_click(cx.listener(move |this, _, _, cx| {
                        if !on {
                            let person = person.clone();
                            this.edit_doc(cx, |doc| model::move_person(doc, &person, c));
                        }
                    })));
                }
                let g = SharedString::from(format!("person-{i}"));
                div()
                    .id(("person", i))
                    .group(g.clone())
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(px(S3))
                    .py(px(S1))
                    .min_h(px(40.))
                    .child(head)
                    .child(div().flex_1().min_w(px(80.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
                    // Fixed columns, so the role switch never moves; narrow windows drop
                    // the note column and let the switch wrap under the name.
                    .when(!narrow, |d| d.child(div().w(px(200.)).flex_none().children(contribution)))
                    .child(div().flex_none().child(role))
                    .child(
                        div()
                            .id(("uuid", i))
                            .w(px(14.))
                            .flex_none()
                            .child(icon(if has_uuid { "link" } else { "warning" }, 14.).text_color(color(if has_uuid { theme::INK_3 } else { theme::WARN })))
                            .tooltip(move |_, cx| cx.new(|_| Tooltip(if has_uuid { "Linked by UUID".into() } else { "No UUID: PGM can't link this name to an account".into() })).into()),
                    )
                    .child(
                        div().w(px(28.)).flex_none().opacity(0.).group_hover(g, |s| s.opacity(1.)).child(
                            theme::danger_icon_button(("remove-person", i), "trash")
                                .tooltip(|_, cx| cx.new(|_| Tooltip("Remove".into())).into())
                                .on_click(cx.listener(move |this, _, _, cx| this.edit_doc(cx, |doc| vec![model::remove_person(doc, el)]))),
                        ),
                    )
            });
            let info = div()
                .flex()
                .flex_col()
                .gap(px(S5))
                .child(h1("Map info"))
                // One label column and one value line, as on every module page: what it's
                // called and played as, then its version and date.
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(theme::GROUP_GAP))
                        .pr(px(theme::S2))
                        .child(div().flex().flex_col().child(theme::labelled("Name", lw, input_of("name"))).child(theme::labelled("Objective", lw, input_of("objective"))).child(theme::labelled("Gamemode", lw, div().flex_1().child(gm))))
                        .child(div().flex().flex_col().child(theme::labelled("Version", lw, div().w(px(theme::NUM_W)).child(input_of("version")))).child(theme::labelled("Created", lw, div().w(px(176.)).child(date_picker(self, meta.created.as_deref(), cx))))),
                )
                .child(
                    group("People")
                        .child(div().flex().flex_col().children(people.enumerate().map(|(i, p)| div().when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE))).child(p))))
                        .child({
                            let as_c = self.add_as_contributor;
                            // The same columns as a person's row: the role switch lines up with theirs.
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(S3))
                                .pt(px(S2))
                                .child(div().flex_1().min_w(px(160.)).child(self.author_input.clone()))
                                .child({
                                    let mut seg = div().flex().flex_none().p(px(2.)).gap(px(2.)).rounded(px(R)).bg(color(theme::RAISED));
                                    for (text, c) in [("Author", false), ("Contributor", true)] {
                                        seg = seg.child(chip(SharedString::from(format!("add-as-{text}")), text, c == as_c).on_click(cx.listener(move |this, _, _, cx| {
                                            this.add_as_contributor = c;
                                            cx.notify();
                                        })));
                                    }
                                    seg
                                })
                                .child(div().w(px(14.)).flex_none())
                                .child(div().w(px(28.)).flex_none())
                        }),
                );

            // Teams: copied out here, drawn below (the colour picker needs `self`).
            let team_rows: Vec<(String, String, Option<String>, [u8; 3])> = self
                .team_inputs
                .iter()
                .filter_map(|(id, _)| {
                    let el = doc.elements().find(|&e| doc.name(e) == Some("team") && doc.attr_value(e, "id").as_deref() == Some(id.as_str()))?;
                    let col = doc.attr_value(el, "color").map(|c| c.into_owned());
                    let rgb = col.as_deref().map(model::chat_color).unwrap_or([138, 145, 156]);
                    Some((id.clone(), super::modules::path_of(doc, el), col, rgb))
                })
                .collect();
            let total: i64 = index
                .definitions
                .iter()
                .filter(|d| d.ns == Namespace::Team)
                .filter_map(|d| doc.attr_value(d.element, "max").and_then(|m| m.trim().parse::<i64>().ok()))
                .sum();
            let teams = (team_rows, total);

            // Filters: a table of what's defined, and suggestions to add.
            let filters: Vec<_> = index.definitions.iter().filter(|d| d.ns == Namespace::Filter).collect();
            let mut filter_list = div().flex().flex_col().gap(px(S3)).child(theme::h2("Where they're used"));
            let mut table = div().flex().flex_col();
            for (i, d) in filters.iter().enumerate() {
                let refs: Vec<_> = index.references_to(Namespace::Filter, &d.id).collect();
                let kind = doc.name(d.element).unwrap_or("").to_string();
                // Where it's used: the region it guards and how (`blue-spawn · enter`), or the element using it.
                let uses = refs.iter().enumerate().map(|(j, r)| {
                    let (text, off) = filter_use(doc, r);
                    div()
                        .id(SharedString::from(format!("use-{}-{j}", d.id)))
                        .flex()
                        .items_center()
                        .gap(px(S2))
                        .h(px(24.))
                        .pl(px(S4))
                        .rounded(px(R))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(color(theme::INK_2))
                        .hover(|s| s.bg(color(theme::SURFACE)).text_color(color(theme::INK)))
                        .child(div().text_color(color(theme::INK_3)).child("↳"))
                        .child(text)
                        .tooltip(|_, cx| cx.new(|_| Tooltip("Show in map.xml".into())).into())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if !this.xml_open {
                                this.xml_anim += 1;
                            }
                            this.xml_open = true;
                            this.reveal(off, w, cx);
                        }))
                });
                table = table.child(
                    div()
                        .flex()
                        .flex_col()
                        .py(px(S1))
                        .when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(S3))
                                .h(px(28.))
                                .child(mono(d.id.clone()).flex_1().min_w(px(0.)).text_size(px(12.)))
                                .child(div().w(px(80.)).text_color(color(theme::INK_2)).child(kind))
                                .child(div().id(SharedString::from(format!("unused-{}", d.id))).w(px(28.)).flex().justify_center().when(refs.is_empty(), |d| d.child(icon("warning", 14.).text_color(color(theme::WARN))).tooltip(|_, cx| cx.new(|_| Tooltip("Not used anywhere".into())).into()))),
                        )
                        .children(uses),
                );
            }
            filter_list = filter_list.child(table).child(
                div().flex().child(theme::quiet_button("add-filter", if self.show_suggestions { "minus" } else { "plus" }, if self.show_suggestions { "Hide suggestions" } else { "Suggestions" }).on_click(cx.listener(|this, _, _, cx| {
                    this.show_suggestions = !this.show_suggestions;
                    cx.notify();
                }))),
            );
            if self.show_suggestions {
                let suggestions = model::filter_suggestions(doc);
                let mut sug = div().flex().flex_col();
                if suggestions.is_empty() {
                    sug = sug.child(label("You already have all the suggested filters."));
                }
                for (i, q) in suggestions.into_iter().enumerate() {
                    let f = q.clone();
                    sug = sug.child(motion::stagger(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(S3))
                            .py(px(S2))
                            .when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE)))
                            .child(div().flex_1().flex().flex_col().gap(px(2.)).child(div().child(q.description.clone())).child(mono(q.xml.clone()).text_size(px(11.)).text_color(color(theme::INK_3))))
                            .child(theme::icon_button(("add-suggestion", i), "plus").tooltip(|_, cx| cx.new(|_| Tooltip("Add to map.xml".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
                                let f2 = f.clone();
                                this.edit_doc(cx, |doc| pgm::insert_filters(doc, std::slice::from_ref(&f2)).into_iter().collect());
                                this.confirm(format!("suggestion-{}", f.id), cx);
                            }))),
                        ("sug", i),
                        i,
                    ));
                }
                filter_list = filter_list.child(theme::h2("Suggestions")).child(sug);
            }

            (info, teams, filter_list, nav_modules, absent, team_count)
        };

        let teams = {
            let (team_rows, total) = teams;
            let header = div()
                .flex()
                .gap(px(S2))
                .text_size(px(12.))
                .text_color(color(theme::INK_3))
                .child(div().w(px(110.)).child("ID"))
                .child(div().flex_1().min_w(px(80.)).child("Name"))
                .child(div().w(px(150.)).child("Colour"))
                .child(div().w(px(theme::NUM_W)).child("Max"))
                .child(div().w(px(theme::NUM_W)).child("Overfill"))
                .child(div().w(px(28.)));
            let mut rows = div().flex().flex_col().child(header);
            for (i, (id, path, col, _)) in team_rows.iter().enumerate() {
                let Some(inputs) = self.team_inputs.iter().find(|(t, _)| t == id).map(|(_, i)| i.clone()) else { continue };
                let picker = self.render_picker(&format!("{path}@color"), path, "color", schema::Kind::ChatColor, col.as_deref(), schema::CHAT_COLORS.iter().map(|c| c.to_string()).collect(), cx);
                let g = SharedString::from(format!("team-{id}"));
                let p = path.clone();
                // The id is renamed everywhere it's used (spawns, filters, objectives).
                let pid = path.clone();
                let id_field = self.module_input(format!("{path}@id"), id, true, "team id", window, cx, move |this, t, cx| this.set_module_attr(&pid, "id", &t, cx));
                super::modules::checked(&id_field, crate::validate::for_field(schema::Kind::Text, "id"), cx);
                rows = rows.child(motion::stagger(
                    div()
                        .id(SharedString::from(format!("team-row-{id}")))
                        .group(g.clone())
                        .flex()
                        .items_center()
                        .gap(px(S2))
                        .py(px(6.))
                        .when(i > 0, |d| d.border_t_1().border_color(color(theme::HAIRLINE)))
                        .child(div().id(SharedString::from(format!("team-id-{id}"))).w(px(110.)).flex_none().child(id_field).tooltip(|_, cx| cx.new(|_| Tooltip("Renames the team everywhere the map uses it".into())).into()))
                        .child(div().flex_1().min_w(px(80.)).child(inputs[0].clone()))
                        .child(div().w(px(150.)).child(picker))
                        .child(div().w(px(theme::NUM_W)).flex_none().child(inputs[2].clone()))
                        .child(div().w(px(theme::NUM_W)).flex_none().child(inputs[3].clone()))
                        .child(
                            div().opacity(0.).group_hover(g, |s| s.opacity(1.)).child(
                                theme::danger_icon_button(SharedString::from(format!("rm-team-{id}")), "trash")
                                    .tooltip(|_, cx| cx.new(|_| Tooltip("Remove team (⌘Z undoes)".into())).into())
                                    .on_click(cx.listener(move |this, _, _, cx| this.remove_module_element(&p, cx))),
                            ),
                        ),
                    SharedString::from(format!("team-in-{id}")),
                    i,
                ));
            }
            div()
                .flex()
                .flex_col()
                .gap(px(S4))
                .child(div().flex().items_baseline().gap(px(S3)).child(h1("Teams")).when(total > 0, |d| d.child(label(format!("up to {total} players")))))
                .child(rows)
                .child(div().flex().child(theme::quiet_button("add-team", "plus", "Team").on_click(cx.listener(|this, _, _, cx| this.add_team(cx)))))
        };

        // The section list.
        let nav_item = |id: String, text: String, ic: &'static str, count: Option<usize>, i: usize, cx: &mut Context<Self>| {
            let on = current == id;
            let target = id.clone();
            let item = div()
                .id(SharedString::from(format!("nav-{id}")))
                .relative()
                .flex()
                .items_center()
                .h(px(30.))
                .mx(px(S2))
                .px(px(S2))
                .rounded(px(R))
                .cursor_pointer()
                .when(on, |d| d.bg(color(theme::RAISED_2)).text_color(color(theme::INK)))
                .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK))))
                .active(|s| s.opacity(0.8))
                .gap(px(10.))
                .child(icon(ic, 16.).text_color(color(if on { theme::INK } else { theme::INK_2 })))
                .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(text))
                .when_some(count, |d, n| d.child(div().font_family(theme::MONO).text_size(px(11.)).text_color(color(theme::INK_3)).child(n.to_string())))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.meta_section = target.clone();
                    this.scroll_hold = None;
                    this.module_popup = None;
                    this.seq += 1;
                    cx.notify();
                }));
            // Modules (not Map info or Teams) have a right-click menu: open, show in map.xml, remove.
            let item = if id != "info" && id != "teams" {
                let tag = id.clone();
                item.on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.module_context = Some((tag.clone(), e.position));
                    this.seq += 1;
                    cx.notify();
                }))
                .tooltip(|_, cx| cx.new(|_| Tooltip("Right-click for more".into())).into())
            } else {
                item
            };
            motion::stagger(item, SharedString::from(format!("nav-in-{id}")), i)
        };
        let heading = |t: &'static str| div().px(px(theme::S4)).pt(px(S4)).pb(px(6.)).text_size(px(12.)).text_color(color(theme::INK_3)).child(t);
        let mut left = div()
            .id("modules")
            .flex_none()
            .w(px(if narrow { width.min(320.) } else { 232. }))
            .h_full()
            .overflow_y_scroll()
            .bg(color(theme::SURFACE))
            .border_r_1()
            .border_color(color(theme::HAIRLINE))
            .pb(px(S4))
            .flex()
            .flex_col()
            .child(heading("Map"))
            .child(nav_item("info".into(), "Map info".into(), "m-info", None, 0, cx))
            .child(nav_item("teams".into(), "Teams".into(), "m-teams", Some(team_count), 1, cx))
            ;
        // Modules under their groups (Players, Objectives…), each group in the map's order;
        // ones PGM Pilot doesn't know come last.
        let groups = [schema::Group::Players, schema::Group::Objectives, schema::Group::Rules, schema::Group::Items, schema::Group::World];
        let group_of = |tag: &str| schema::module(tag).map(|m| m.group);
        let mut i = 2;
        // Regions are what most other modules point at, so they sit up with the map itself.
        if let Some(m) = nav_modules.iter().find(|m| m.tag == "regions") {
            left = left.child(nav_item(m.tag.clone(), m.label.clone(), crate::icons::module_icon(&m.tag), (m.count > 0).then_some(m.count), i, cx));
            i += 1;
        }
        for g in groups.iter().map(|g| Some(*g)).chain([None]) {
            let in_group: Vec<&crate::panels::modules::ModuleEntry> = nav_modules.iter().filter(|m| m.tag != "regions").filter(|m| match g {
                Some(g) => group_of(&m.tag).is_some_and(|mg| mg.label() == g.label()),
                None => group_of(&m.tag).is_none(),
            }).collect();
            if in_group.is_empty() {
                continue;
            }
            left = left.child(heading(g.map(|g| g.label()).unwrap_or("Other")));
            for m in in_group {
                left = left.child(nav_item(m.tag.clone(), m.label.clone(), crate::icons::module_icon(&m.tag), (m.count > 0).then_some(m.count), i, cx));
                i += 1;
            }
        }
        if nav_modules.iter().all(|m| m.tag == "regions") {
            left = left.child(heading("Modules"));
        }
        // Adding a module: one menu instead of a long list.
        let add_open = self.module_popup.as_deref() == Some("add-module");
        let add_exit = !add_open && self.popup_exit.as_deref() == Some("add-module");
        let mut add = div().relative().mx(px(S2)).mt(px(S2)).child(
            div()
                .id("add-module")
                .flex()
                .items_center()
                .gap(px(theme::S1))
                .h(px(30.))
                .px(px(S2))
                .rounded(px(R))
                .text_color(color(theme::INK_2))
                .cursor_pointer()
                .hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK)))
                .child(icon("plus", 14.).text_color(color(theme::ACCENT)))
                .child("Add module")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_popup("add-module", cx))),
        );
        if add_open || add_exit {
            let mut menu = div()
                .id("add-module-menu")
                .w(px(280.))
                .max_h(px(420.))
                .overflow_y_scroll()
                .track_scroll(&self.menu_scroll)
                .py(px(theme::S1))
                .rounded(px(R))
                .bg(color(theme::RAISED))
                .border_1()
                .border_color(color(theme::HAIRLINE_STRONG))
                .shadow_lg()
                .flex()
                .flex_col();
            let mut last_group = None;
            for m in &absent {
                if last_group != Some(m.group) {
                    last_group = Some(m.group);
                    menu = menu.child(div().px(px(S3)).pt(px(S2)).pb(px(2.)).text_size(px(12.)).text_color(color(theme::INK_3)).child(m.group.label()));
                }
                let tag = m.tag;
                let tip = SharedString::from(m.about);
                menu = menu.child(
                    div()
                        .id(SharedString::from(format!("add-module-{tag}")))
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .px(px(S3))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(theme::RAISED_2)))
                        .gap(px(10.))
                        .child(icon(crate::icons::module_icon(tag), 16.).text_color(color(theme::INK_2)))
                        .child(m.label)
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
                        .on_click(cx.listener(move |this, _, _, cx| this.add_module(tag, cx))),
                );
            }
            let menu = menu.when(add_open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            add = add.child(motion::dropdown(menu, format!("add-{}", self.seq), add_open, 34.));
        }
        left = left.child(add);

        let body: AnyElement = match current.as_str() {
            "info" => info.into_any_element(),
            "teams" => teams.into_any_element(),
            "filters" => div().flex().flex_col().gap(px(S5)).child(self.render_module_section("filters", window, cx)).child(filter_list).into_any_element(),
            tag => self.render_module_section(tag, window, cx),
        };
        let xml_open = self.xml_open;
        // The toggle's icon crossfades between "show" and "hide".
        let (was, now) = if xml_open { ("code", "panel-right") } else { ("panel-right", "code") };
        let xml_toggle = div()
            .id("toggle-xml")
            .relative()
            .size(px(28.))
            .rounded(px(R))
            .cursor_pointer()
            .when(xml_open, |d| d.bg(color(theme::RAISED_2)))
            .hover(|s| s.bg(color(theme::RAISED)))
            .active(|s| s.opacity(0.8))
            .child(div().absolute().left(px(6.)).top(px(6.)).child(motion::icon_out(icon(was, 16.).text_color(color(theme::INK_2)), SharedString::from(format!("xml-ic-out-{xml_open}")))))
            .child(div().absolute().left(px(6.)).top(px(6.)).child(motion::icon_in(icon(now, 16.).text_color(color(theme::INK_2)), SharedString::from(format!("xml-ic-in-{xml_open}")))))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(if xml_open { "Hide map.xml".into() } else { "Show map.xml".into() })).into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.xml_open = !this.xml_open;
                this.xml_anim += 1;
                this.seq += 1;
                cx.notify();
            }));
        let nav_toggle = narrow.then(|| {
            theme::icon_button("toggle-nav", "menu").tooltip(|_, cx| cx.new(|_| Tooltip("Sections".into())).into()).on_click(cx.listener(|this, _, _, cx| {
                this.toggle_popup("nav", cx);
            }))
        });
        // The held height only ever shrinks: to the bottom of the view as it scrolls up.
        if let Some(h) = self.scroll_hold {
            let bottom = f32::from(-self.meta_scroll.offset().y) + f32::from(self.meta_scroll.bounds().size.height);
            self.scroll_hold = (bottom > 0.).then(|| h.min(bottom));
        }
        let hold = self.scroll_hold;
        let main = div()
            .id("meta-main")
            .track_scroll(&self.meta_scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                if this.scroll_hold.is_some() {
                    cx.notify();
                }
            }))
            .relative()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .child(
                // The page fills the space beside the sidebar, so wide content
                // (an inventory with its slot details) has room.
                div()
                    .relative()
                    .w_full()
                    .when_some(hold, |d, h| d.min_h(px(h)))
                    .px(px(if narrow { S4 } else { 40. }))
                    .py(px(if narrow { S4 } else { 32. }))
                    .flex()
                    .flex_col()
                    .gap(px(S5))
                    .children(nav_toggle.map(|t| div().flex().child(t)))
                    .child(motion::enter(div().child(body), SharedString::from(format!("section-{current}")), 8.))
                    // On the page's right edge, level with its title, beside any page actions.
                    .child(div().absolute().top(px(if narrow { S4 } else { 32. })).right(px(if narrow { S4 } else { 40. + S2 })).child(xml_toggle)),
            );

        // map.xml: docked when there's room, floating over the forms when not.
        let xml_panel = xml_open.then(|| {
            let docked = width >= DOCK_MIN;
            let w = if docked { self.xml_w } else { (width - if narrow { 0. } else { 48. }).min(self.xml_w) };
            let resizing = self.xml_drag.is_some();
            // A thin grip on the left edge resizes the panel.
            let grip = div()
                .id("xml-grip")
                .absolute()
                .left(px(-3.))
                .top_0()
                .bottom_0()
                .w(px(6.))
                .cursor_col_resize()
                .child(div().absolute().left(px(2.)).top_0().bottom_0().w(px(2.)).when(resizing, |d| d.bg(color(theme::ACCENT))).hover(|s| s.bg(color(theme::HAIRLINE_STRONG))))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.xml_drag = Some((f32::from(e.position.x), w));
                    cx.notify();
                }));
            let panel = div()
                .relative()
                .w(px(w))
                .h_full()
                .flex()
                .flex_col()
                .bg(color(theme::SURFACE))
                .border_l_1()
                .border_color(color(theme::HAIRLINE))
                .when(!docked, |d| d.absolute().top_0().right_0().shadow_lg())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(S2))
                        .h(px(40.))
                        .pl(px(S4))
                        .pr(px(S2))
                        .child(mono("map.xml").text_size(px(12.)))
                        .child(div().flex_1())
                        .child(theme::icon_button("close-xml", "close").tooltip(|_, cx| cx.new(|_| Tooltip("Hide map.xml".into())).into()).on_click(cx.listener(|this, _, _, cx| {
                            this.xml_open = false;
                            cx.notify();
                        }))),
                )
                .child(theme::hairline())
                .child(div().flex_1().min_h(px(0.)).bg(color(theme::BG)).child(editor.clone()))
                .child(grip);
            // It slides in from the right edge, where it lives. A floating panel keeps its
            // absolute place and moves by its right offset instead.
            panel.with_animation(SharedString::from(format!("xml-in-{}", self.xml_anim)), Animation::new(Duration::from_millis(220)).with_easing(motion::ease_out), move |d, t| {
                let off = px(24. * (1. - t));
                if docked { d.left(off).opacity(t) } else { d.right(-off).opacity(t) }
            })
        });

        let mut root = div().size_full().relative().flex();
        let nav_open = narrow && self.module_popup.as_deref() == Some("nav");
        let mut left = Some(left);
        if !narrow {
            root = root.child(left.take().unwrap());
        }
        root = root.child(main).children(xml_panel);
        if let Some(left) = left.filter(|_| nav_open) {
            root = root.child(motion::enter(div().absolute().top_0().left_0().h_full().shadow_lg().child(left).on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))), "nav-sheet", 0.));
        }
        root.children(self.render_module_context(cx)).into_any_element()
    }
}

/// Where a filter is used, in words, and where to jump to in map.xml.
fn filter_use(doc: &pgm_xml::Document, r: &pgm_xml::pgm::Reference) -> (String, usize) {
    // `<filter id="x"/>` inside another filter: name the one it's inside.
    if doc.name(r.element) == Some("filter") {
        if let Some(p) = doc.node(r.element).parent {
            let what = doc.attr_value(p, "id").map(|v| v.into_owned()).unwrap_or_else(|| doc.name(p).unwrap_or("").to_string());
            return (format!("inside {what}"), doc.node(r.element).range.start);
        }
    }
    let el = r.element;
    let name = doc.name(el).unwrap_or("");
    let attr = doc
        .node(el)
        .element
        .as_ref()
        .and_then(|e| e.attrs.iter().find(|a| a.value.as_ref().is_some_and(|v| v.start <= r.range.start && r.range.end <= v.end)))
        .map(|a| doc.text[a.name.clone()].to_string());
    let on = doc.attr_value(el, "region").or_else(|| doc.attr_value(el, "id")).map(|v| v.into_owned());
    let text = match (name, on, attr) {
        ("apply", Some(region), Some(a)) => format!("{region} · {}", a.replace('-', " ")),
        (n, Some(on), Some(a)) => format!("{n} {on} · {}", a.replace('-', " ")),
        (n, Some(on), None) => format!("inside {n} {on}"),
        (n, None, Some(a)) => format!("{n} · {}", a.replace('-', " ")),
        (n, None, None) => format!("inside {n}"),
    };
    (text, doc.node(el).range.start)
}

/// The `<created>` field: the date as words, opening a month calendar.
fn date_picker(ws: &Workspace, value: Option<&str>, cx: &Context<Workspace>) -> AnyElement {
    use crate::dates;
    let picked = value.and_then(dates::parse);
    let shown = match (picked, value.filter(|v| !v.trim().is_empty())) {
        (Some(d), _) => dates::label(d),
        (None, Some(raw)) => raw.to_string(),
        (None, None) => "Choose a date".into(),
    };
    let open = ws.module_popup.as_deref() == Some("created");
    let exit = !open && ws.popup_exit.as_deref() == Some("created");
    let mut wrap = div().relative().flex().flex_col().child(
        div()
            .id("created")
            .flex()
            .items_center()
            .gap(px(S2))
            .h(px(theme::CONTROL_H))
            .px(px(10.))
            .rounded(px(R))
            .bg(color(if open { theme::RAISED_2 } else { theme::RAISED }))
            .hover(|s| s.bg(color(theme::RAISED_2)))
            .cursor_pointer()
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_color(color(if picked.is_some() { theme::INK } else { theme::INK_3 })).child(shown))
            .child(motion::chevron(SharedString::from(format!("created-chev-{open}")), open, color(theme::INK_3)))
            .on_click(cx.listener(move |this, _, _, cx| {
                // Open on the chosen date's month, or this month.
                let (y, m, _) = picked.unwrap_or_else(dates::today);
                this.date_month = (y, m);
                this.toggle_popup("created", cx);
            })),
    );
    if open || exit {
        let (y, m) = ws.date_month;
        let today = dates::today();
        let first = dates::weekday(y, m, 1);
        let days = dates::days_in_month(y, m);
        const CELL: f32 = 34.;
        let set = |date: (i32, u32, u32)| {
            let text = dates::format(date);
            move |this: &mut Workspace, cx: &mut Context<Workspace>| {
                let text = text.clone();
                this.edit_doc(cx, |doc| model::set_header_text(doc, "created", &text).into_iter().collect());
                this.close_popup(cx);
            }
        };
        let step = |by: i32| {
            move |this: &mut Workspace, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| {
                let (y, m) = this.date_month;
                let i = y * 12 + m as i32 - 1 + by;
                this.date_month = (i.div_euclid(12), i.rem_euclid(12) as u32 + 1);
                cx.notify();
            }
        };
        let nav = |id: &'static str, flip: bool, tip: &'static str| {
            let mut chev = icon("chevron", 14.).text_color(color(theme::INK_2));
            if flip {
                chev = chev.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)));
            }
            div()
                .id(id)
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(color(theme::RAISED_2)))
                .child(chev)
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.into())).into())
        };
        let header = div()
            .flex()
            .items_center()
            .pb(px(S1))
            .child(div().flex_1().pl(px(S2)).font_weight(gpui::FontWeight::MEDIUM).child(format!("{} {y}", dates::MONTHS[(m - 1) as usize])))
            .child(nav("month-prev", true, "Previous month").on_click(cx.listener(step(-1))))
            .child(nav("month-next", false, "Next month").on_click(cx.listener(step(1))));
        let weekdays = div().flex().children(["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].map(|d| div().w(px(CELL)).h(px(24.)).flex().items_center().justify_center().text_size(px(11.)).text_color(color(theme::INK_3)).child(d)));
        let mut grid = div().flex().flex_wrap().w(px(CELL * 7.));
        for _ in 0..first {
            grid = grid.child(div().size(px(CELL)));
        }
        for d in 1..=days {
            let date = (y, m, d);
            let on = picked == Some(date);
            let is_today = today == date;
            let pick = set(date);
            grid = grid.child(
                div()
                    .id(("day", d as usize))
                    .size(px(CELL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(on, |c| c.bg(color(theme::ACCENT_FILL)).text_color(color(theme::ACCENT)))
                    .when(!on, |c| c.text_color(color(theme::INK)).hover(|s| s.bg(color(theme::RAISED_2))))
                    .when(is_today && !on, |c| c.border_1().border_color(color(theme::HAIRLINE_STRONG)))
                    .child(d.to_string())
                    .on_click(cx.listener(move |this, _, _, cx| pick(this, cx))),
            );
        }
        let go_today = set(today);
        let footer = div()
            .flex()
            .pt(px(S1))
            .child(theme::quiet_button("date-today", "check", "Today").on_click(cx.listener(move |this, _, _, cx| go_today(this, cx))));
        let menu = div()
            .p(px(S2))
            .rounded(px(R))
            .bg(color(theme::RAISED))
            .border_1()
            .border_color(color(theme::HAIRLINE_STRONG))
            .shadow_lg()
            .flex()
            .flex_col()
            .child(header)
            .child(weekdays)
            .child(grid)
            .child(footer)
            .when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
        wrap = wrap.child(motion::dropdown(menu, format!("created-{}", ws.seq), open, theme::CONTROL_H + 4.));
    }
    wrap.into_any_element()
}
