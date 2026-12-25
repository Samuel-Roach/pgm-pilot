//! The window's root: a strip of map tabs over the active map.
//!
//! Each tab is a whole [`Workspace`], so maps stay independent: their own
//! world, map.xml, selection and 3D view.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    App, Context, Entity, EntityId, ExternalPaths, Focusable, MouseButton, PathPromptOptions, PromptLevel, SharedString, Subscription, Window, actions, div, prelude::*, px,
};

use crate::icons::icon;
use crate::theme::{self, color};
use crate::viewport::Tooltip;
use crate::workspace::{CloseWorld, OpenWorld, SaveMap, Workspace};

actions!(tabs, [NewTab, NextTab, PrevTab]);

struct Tab {
    id: usize,
    ws: Entity<Workspace>,
    _sub: Subscription,
}

pub struct Shell {
    tabs: Vec<Tab>,
    active: usize,
    next_id: usize,
    /// A quit is underway and asking about unsaved maps; a second request waits on it.
    quitting: bool,
}

impl Shell {
    /// One tab per world given (each opened straight away), or one empty tab.
    pub fn new(worlds: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Shell { tabs: Vec::new(), active: 0, next_id: 0, quitting: false };
        // The window's close button quits the app, asking about unsaved maps first.
        let shell = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.quit(window, cx));
            false
        });
        if worlds.is_empty() {
            this.push(None, window, cx);
        }
        for world in worlds {
            this.push(Some(world), window, cx);
        }
        // After the window is up: last time's crash, then the daily update check.
        let shell = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.offer_crash_report(window, cx);
                if crate::updates::due() {
                    shell.check_for_updates(false, window, cx);
                }
            });
        });
        this
    }

    /// Shows a message in the active tab.
    fn tell(&self, text: String, error: bool, cx: &mut Context<Self>) {
        self.tabs[self.active].ws.update(cx, |w, cx| {
            w.message = Some((text, error));
            cx.notify();
        });
    }

    /// Asks GitHub for a newer release. `asked`: from the menu, so "up to date"
    /// and failures are reported too; the daily check only speaks up for news.
    fn check_for_updates(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move { crate::updates::check() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if result.is_ok() {
                    crate::updates::mark_checked();
                }
                match result {
                    Ok(Some(r)) => {
                        this.tell(format!("PGM Pilot {} is available. Get it from PGM Pilot › Download PGM Pilot {}.", r.version, r.version), false, cx);
                        cx.set_global(crate::updates::Available(Some(r)));
                        crate::menus::install(cx);
                    }
                    Ok(None) if asked => this.tell(format!("PGM Pilot {} is the newest version.", crate::updates::current()), false, cx),
                    Err(e) if asked => this.tell(format!("Couldn't check for updates: {e}"), true, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// If the app crashed last time, offers to report it.
    fn offer_crash_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(report) = crate::crash::pending() else { return };
        let answer = window.prompt(
            PromptLevel::Warning,
            "PGM Pilot ran into a problem last time",
            Some("A crash report was saved. Reporting it opens a GitHub issue you can read before sending; it holds the error and the app version, not your maps. Unsaved changes are offered back when you open the world."),
            &["Report on GitHub…", "Show Report", "Not Now"],
            cx,
        );
        cx.spawn_in(window, async move |_, cx| {
            let answer = answer.await.unwrap_or(2);
            let _ = cx.update(|_, cx| {
                if answer == 0 {
                    cx.open_url(&crate::crash::crash_issue_url(&report));
                }
                let seen = crate::crash::mark_seen(&report);
                if answer == 1 {
                    cx.reveal_path(&seen);
                }
            });
        })
        .detach();
    }

    /// Where keys go: the active map.
    pub fn active_focus(&self, cx: &App) -> gpui::FocusHandle {
        self.tabs[self.active].ws.read(cx).focus_handle(cx)
    }

    /// Adds a tab (on the welcome screen unless `start` names a world) and returns its index.
    fn push(&mut self, start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let ws = cx.new(|cx| Workspace::new(start, window, cx));
        let me = ws.entity_id();
        let shell = cx.entity().downgrade();
        // Opening a world that's already open in another tab goes to that tab.
        ws.update(cx, |w, _| {
            w.already_open = Some(Rc::new(move |path: &Path, window: &mut Window, cx: &mut App| {
                shell.update(cx, |shell, cx| shell.go_to_open(me, path, window, cx)).unwrap_or(false)
            }))
        });
        let _sub = cx.observe(&ws, |_, _, cx| cx.notify());
        self.tabs.push(Tab { id: self.next_id, ws, _sub });
        self.next_id += 1;
        self.tabs.len() - 1
    }

    fn activate(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = i.min(self.tabs.len() - 1);
        let ws = self.tabs[self.active].ws.read(cx);
        let title = if ws.world().is_some() { format!("{} — PGM Pilot", ws.tab_title(cx)) } else { "PGM Pilot".into() };
        window.set_window_title(&title);
        let focus = self.active_focus(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn tab_of(&self, path: &Path, cx: &App, skip: Option<EntityId>) -> Option<usize> {
        self.tabs.iter().position(|t| Some(t.ws.entity_id()) != skip && t.ws.read(cx).world() == Some(path))
    }

    /// Called as `caller` starts to open `path`: if another tab has it, show
    /// that one instead and drop the caller (a welcome tab), and say so.
    fn go_to_open(&mut self, caller: EntityId, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(j) = self.tab_of(path, cx, Some(caller)) else { return false };
        let id = self.tabs[j].id;
        // The caller is mid-update, so it's removed once that ends.
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(c) = this.tabs.iter().position(|t| t.ws.entity_id() == caller) {
                    this.tabs.remove(c);
                }
                let j = this.tabs.iter().position(|t| t.id == id).unwrap_or(0);
                this.activate(j, window, cx);
            });
        })
        .detach();
        true
    }

    /// A world chosen or dropped: its own tab if open, else checked in the
    /// current tab when that's empty, or in a new one.
    fn open_in_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let dir = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        if let Some(j) = self.tab_of(&dir, cx, None) {
            return self.activate(j, window, cx);
        }
        let i = if self.tabs[self.active].ws.read(cx).world().is_none() { self.active } else { self.push(None, window, cx) };
        self.tabs[i].ws.update(cx, |w, cx| w.check(dir, cx));
        self.activate(i, window, cx);
    }

    /// File › Open Recent: a world opened before opens straight away (its own tab
    /// if it's open, else the empty tab or a new one), without the check first.
    fn open_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(j) = self.tab_of(&path, cx, None) {
            return self.activate(j, window, cx);
        }
        let i = if self.tabs[self.active].ws.read(cx).world().is_none() { self.active } else { self.push(None, window, cx) };
        self.activate(i, window, cx);
        // Opening asks this shell whether the world is open elsewhere, so it runs
        // once this update is over.
        let ws = self.tabs[i].ws.clone();
        window.defer(cx, move |window, cx| ws.update(cx, |w, cx| w.open_world(path, false, window, cx)));
    }

    fn open(&mut self, _: &OpenWorld, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose world".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update_in(cx, |this, window, cx| this.open_in_tab(path, window, cx));
                }
            }
        })
        .detach();
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An empty tab is already there: go to it.
        let i = match self.tabs.iter().position(|t| t.ws.read(cx).world().is_none()) {
            Some(i) => i,
            None => self.push(None, window, cx),
        };
        self.activate(i, window, cx);
    }

    /// Closes a tab, asking first if its map.xml has unsaved changes.
    fn close_tab(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        let ws = self.tabs[i].ws.clone();
        if !ws.read(cx).is_dirty(cx) {
            return self.remove_tab(i, window, cx);
        }
        let name = ws.read(cx).tab_title(cx);
        let answer = window.prompt(PromptLevel::Warning, &format!("Save changes to {name}?"), Some("If you don't save, your changes to map.xml are lost."), &["Save", "Don't Save", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            if answer == 2 {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if answer == 0 {
                    ws.update(cx, |w, cx| w.save(&SaveMap, window, cx));
                    // Saving failed: keep the tab so nothing is lost.
                    if ws.read(cx).is_dirty(cx) {
                        return;
                    }
                } else {
                    ws.update(cx, |w, _| w.discard_recovery());
                }
                if let Some(i) = this.tabs.iter().position(|t| t.id == id) {
                    this.remove_tab(i, window, cx);
                }
            });
        })
        .detach();
    }

    /// Quits the app. Each map with unsaved changes is shown in turn with
    /// Save, Don't Save or Cancel; Cancel, or a save that fails, keeps the app open.
    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quitting {
            return;
        }
        let dirty: Vec<usize> = self.tabs.iter().filter(|t| t.ws.read(cx).is_dirty(cx)).map(|t| t.id).collect();
        if dirty.is_empty() {
            return cx.quit();
        }
        self.quitting = true;
        cx.spawn_in(window, async move |this, cx| {
            for id in dirty {
                let asked = this.update_in(cx, |this, window, cx| {
                    let i = this.tabs.iter().position(|t| t.id == id)?;
                    let ws = this.tabs[i].ws.clone();
                    if !ws.read(cx).is_dirty(cx) {
                        return None;
                    }
                    this.activate(i, window, cx);
                    let name = ws.read(cx).tab_title(cx);
                    let answer = window.prompt(PromptLevel::Warning, &format!("Save changes to {name}?"), Some("If you don't save, your changes to map.xml are lost."), &["Save", "Don't Save", "Cancel"], cx);
                    Some((ws, answer))
                });
                let Ok(Some((ws, answer))) = asked else { continue };
                let keep_open = match answer.await.unwrap_or(2) {
                    0 => this
                        .update_in(cx, |_, window, cx| {
                            ws.update(cx, |w, cx| w.save(&SaveMap, window, cx));
                            ws.read(cx).is_dirty(cx)
                        })
                        .unwrap_or(true),
                    1 => {
                        let _ = this.update(cx, |_, cx| ws.update(cx, |w, _| w.discard_recovery()));
                        false
                    }
                    _ => true,
                };
                if keep_open {
                    let _ = this.update(cx, |this, _| this.quitting = false);
                    return;
                }
            }
            let _ = this.update(cx, |_, cx| cx.quit());
        })
        .detach();
    }

    fn remove_tab(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.push(None, window, cx);
        }
        if self.active > i {
            self.active -= 1;
        }
        self.activate(self.active, window, cx);
    }

    fn render_tab(&self, i: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tab = &self.tabs[i];
        let id = tab.id;
        let ws = tab.ws.read(cx);
        let title = ws.tab_title(cx);
        // Two maps with one name: the folder tells them apart.
        let twin = self.tabs.iter().filter(|t| t.ws.read(cx).tab_title(cx) == title).count() > 1;
        let folder = ws.world().filter(|_| twin).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        let dirty = ws.is_dirty(cx);
        let tip: SharedString = ws.world().map(|p| p.display().to_string()).unwrap_or_else(|| "Choose a world to open".into()).into();
        let on = i == self.active;
        // A lone empty tab has nothing to close.
        let closable = self.tabs.len() > 1 || ws.world().is_some();
        let group = SharedString::from(format!("tab-{id}"));
        // The close button sits where the unsaved dot is; hovering swaps them.
        let slot = div()
            .relative()
            .size(px(20.))
            .flex_none()
            .when(dirty, |d| {
                d.child(div().absolute().inset_0().flex().items_center().justify_center().group_hover(group.clone(), |s| s.opacity(0.)).child(div().size(px(7.)).rounded_full().bg(color(theme::WARN))))
            })
            .when(closable, |d| d.child(
                div()
                    .id(("tab-close", id))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .when(dirty || !on, |d| d.opacity(0.))
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .hover(|s| s.bg(color(theme::RAISED_2)))
                    .child(icon("close", 12.).text_color(color(theme::INK_2)))
                    .tooltip(|_, cx| cx.new(|_| Tooltip("Close (⌘W)".into())).into())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.close_tab(id, w, cx);
                    })),
            ));
        let el = div()
            .id(("tab", id))
            .group(group)
            .h(px(32.))
            .w(px(200.))
            .min_w(px(56.))
            .flex_shrink(1.)
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(12.))
            .pr(px(6.))
            .rounded_t(px(theme::R))
            .cursor_pointer()
            .when(on, |d| d.bg(color(theme::SURFACE)).text_color(color(theme::INK)))
            .when(!on, |d| d.text_color(color(theme::INK_2)).hover(|s| s.bg(color(theme::RAISED)).text_color(color(theme::INK))))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title)
                    .children(folder.map(|f| div().ml(px(6.)).text_color(color(theme::INK_3)).child(f)))
                    .flex()
                    .items_baseline(),
            )
            .child(slot)
            .tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into())
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some(i) = this.tabs.iter().position(|t| t.id == id) {
                    this.activate(i, w, cx);
                }
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, w, cx| this.close_tab(id, w, cx)));
        crate::motion::stagger_fade(el, SharedString::from(format!("tab-in-{id}")), 0).into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: Vec<_> = (0..self.tabs.len()).map(|i| self.render_tab(i, cx)).collect();
        let new_tab = div()
            .id("new-tab")
            .size(px(28.))
            .mb(px(2.))
            .ml(px(2.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme::R))
            .cursor_pointer()
            .hover(|s| s.bg(color(theme::RAISED)))
            .active(|s| s.opacity(0.8))
            .child(icon("plus", 14.).text_color(color(theme::INK_2)))
            .tooltip(|_, cx| cx.new(|_| Tooltip("Open another world (⌘T)".into())).into())
            .on_click(cx.listener(|this, _, w, cx| this.new_tab(w, cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(theme::BG))
            .text_color(color(theme::TEXT))
            .text_size(px(13.))
            .font_family(theme::SANS)
            .key_context("Shell")
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(|this, _: &crate::menus::CheckForUpdates, w, cx| this.check_for_updates(true, w, cx)))
            .on_action(cx.listener(|this, a: &crate::menus::OpenRecent, w, cx| this.open_recent(a.path.clone(), w, cx)))
            .on_action(cx.listener(|this, _: &CloseWorld, w, cx| this.close_tab(this.tabs[this.active].id, w, cx)))
            .on_action(cx.listener(|this, _: &NewTab, w, cx| this.new_tab(w, cx)))
            .on_action(cx.listener(|this, _: &crate::Quit, w, cx| this.quit(w, cx)))
            .on_action(cx.listener(|this, _: &NextTab, w, cx| this.activate((this.active + 1) % this.tabs.len(), w, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, w, cx| this.activate((this.active + this.tabs.len() - 1) % this.tabs.len(), w, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                if let Some(p) = paths.paths().first() {
                    this.open_in_tab(p.clone(), w, cx);
                }
            }))
            .child(div().h(px(38.)).flex_none().flex().items_end().px(px(8.)).gap(px(2.)).overflow_hidden().children(tabs).child(new_tab))
            .child(div().flex_1().min_h(px(0.)).flex().flex_col().child(self.tabs[self.active].ws.clone()))
    }
}
