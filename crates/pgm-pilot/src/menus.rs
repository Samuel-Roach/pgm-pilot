//! The menu bar: PGM Pilot, File, Edit and Help. Open Recent lists the worlds
//! from `~/.pgm-pilot/recent`, so the menus are set again whenever that changes.

use std::path::PathBuf;

use gpui::{Action, App, Menu, MenuItem, OsAction, actions};

use crate::editor::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use crate::workspace::{CloseWorld, OpenWorld, SaveMap, SaveMapAs, ShowExport};

actions!(help, [OpenWebsite, OpenDocs, ClearRecent, ReportProblem, CheckForUpdates, ToggleAutoUpdates, DownloadUpdate]);

/// Opens a world from File › Open Recent.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = pilot, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}

/// Adds one of the Help menu's common setups to the open map.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = pilot, no_json)]
pub struct AddRecipe {
    pub id: &'static str,
}

pub const WEBSITE: &str = "https://pgm-pilot.samuel-roach.com";

/// Sets (or resets) the app's menus.
pub fn install(cx: &mut App) {
    let recent = crate::recent::load();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut recent_items: Vec<MenuItem> = recent
        .iter()
        .map(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let parent = p.parent().map(|d| d.display().to_string().replacen(&home, "~", 1)).unwrap_or_default();
            MenuItem::action(format!("{name} — {parent}"), OpenRecent { path: p.clone() })
        })
        .collect();
    if recent_items.is_empty() {
        recent_items.push(MenuItem::Action { name: "No recent worlds".into(), action: Box::new(ClearRecent), os_action: None, checked: false, disabled: true });
    } else {
        recent_items.push(MenuItem::separator());
        recent_items.push(MenuItem::action("Clear Menu", ClearRecent));
    }
    let recipes: Vec<MenuItem> = pgm_xml::recipes::RECIPES.iter().map(|r| MenuItem::action(r.label, AddRecipe { id: r.id })).collect();
    cx.set_menus(vec![
        Menu { name: "PGM Pilot".into(), items: app_items(cx), disabled: false },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Tab", crate::shell::NewTab),
                MenuItem::action("Open…", OpenWorld),
                MenuItem::submenu(Menu { name: "Open Recent".into(), items: recent_items, disabled: false }),
                MenuItem::separator(),
                MenuItem::action("Save", SaveMap),
                MenuItem::action("Save As…", SaveMapAs),
                MenuItem::separator(),
                MenuItem::action("Export…", ShowExport),
                MenuItem::separator(),
                MenuItem::action("Close Tab", CloseWorld),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            ],
            disabled: false,
        },
        Menu {
            name: "Help".into(),
            items: vec![
                MenuItem::action("PGM Pilot Website", OpenWebsite),
                MenuItem::action("Documentation", OpenDocs),
                MenuItem::action("Report a Problem…", ReportProblem),
                MenuItem::separator(),
                MenuItem::submenu(Menu { name: "Add to This Map".into(), items: recipes, disabled: false }),
            ],
            disabled: false,
        },
    ]);
    crate::hide_help_search();
}

/// PGM Pilot menu: updates, then Quit.
fn app_items(cx: &App) -> Vec<MenuItem> {
    let auto = crate::ui_prefs::load().check_updates;
    let mut items = Vec::new();
    if let Some(r) = cx.try_global::<crate::updates::Available>().and_then(|a| a.0.clone()) {
        items.push(MenuItem::action(format!("Download PGM Pilot {}…", r.version), DownloadUpdate));
    }
    items.push(MenuItem::action("Check for Updates…", CheckForUpdates));
    items.push(MenuItem::Action { name: "Check for Updates Automatically".into(), action: Box::new(ToggleAutoUpdates), os_action: None, checked: auto, disabled: false });
    items.push(MenuItem::separator());
    items.push(MenuItem::action("Quit PGM Pilot", crate::Quit));
    items
}

/// The app-wide handlers: links, and clearing the recent list.
pub fn register(cx: &mut App) {
    cx.on_action(|_: &ReportProblem, cx| cx.open_url(&crate::crash::problem_url()));
    cx.on_action(|_: &DownloadUpdate, cx| {
        let url = cx.try_global::<crate::updates::Available>().and_then(|a| a.0.as_ref().map(|r| r.url.clone())).unwrap_or_else(|| crate::updates::RELEASES.into());
        cx.open_url(&url);
    });
    cx.on_action(|_: &ToggleAutoUpdates, cx| {
        let mut prefs = crate::ui_prefs::load();
        prefs.check_updates = !prefs.check_updates;
        crate::ui_prefs::save(&prefs);
        install(cx);
    });
    cx.on_action(|_: &OpenWebsite, cx| cx.open_url(WEBSITE));
    cx.on_action(|_: &OpenDocs, cx| cx.open_url(&format!("{WEBSITE}/docs.html")));
    cx.on_action(|_: &ClearRecent, cx| {
        crate::recent::clear();
        install(cx);
    });
}
