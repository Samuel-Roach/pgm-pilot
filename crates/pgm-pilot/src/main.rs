//! PGM Pilot: a desktop tool for building PGM maps.
//!
//! `cargo run -p pgm-pilot [path/to/world]`

mod editor;
mod diff;
mod includes;
mod icons;
mod line_input;
mod map_view;
mod motion;
mod menus;
mod mojang;
mod ui_prefs;
mod panels;
mod recent;
mod recovery;
mod crash;
mod updates;
mod catalog;
mod map_prefs;
mod dates;
mod shell;
mod templates;
mod block_textures;
mod textures;
mod theme;
mod viewport;
mod validate;
mod workspace;

use std::path::PathBuf;

use gpui::{App, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, actions, prelude::*, px, size};
use gpui_platform::application;

use workspace::{CloseWorld, OpenWorld, SaveMap, ShowExport, ShowMeta, ShowPrune, ShowRegions, ShowXml};

actions!(app, [Quit]);

fn main() {
    // GPUI reports setup problems (such as missing text rendering) through `log`.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    crash::install_hook();
    // Each world named on the command line opens in its own tab.
    let start: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();

    application().with_assets(icons::Assets).run(move |cx: &mut App| {
        set_dock_icon();
        if let Err(e) = cx.text_system().add_fonts(theme::FONTS.iter().map(|b| std::borrow::Cow::Borrowed(*b)).collect()) {
            log::warn!("couldn't load the bundled fonts: {e}");
        }
        use editor::*;
        use line_input::*;
        let ed = Some("XmlEditor");
        let li = Some("LineInput");
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, ed),
            KeyBinding::new("delete", Delete, ed),
            KeyBinding::new("left", Left, ed),
            KeyBinding::new("right", Right, ed),
            KeyBinding::new("up", Up, ed),
            KeyBinding::new("down", Down, ed),
            KeyBinding::new("shift-left", SelectLeft, ed),
            KeyBinding::new("shift-right", SelectRight, ed),
            KeyBinding::new("shift-up", SelectUp, ed),
            KeyBinding::new("shift-down", SelectDown, ed),
            KeyBinding::new("home", Home, ed),
            KeyBinding::new("end", End, ed),
            KeyBinding::new("cmd-left", Home, ed),
            KeyBinding::new("cmd-right", End, ed),
            KeyBinding::new("cmd-a", SelectAll, ed),
            KeyBinding::new("enter", Newline, ed),
            KeyBinding::new("tab", Indent, ed),
            KeyBinding::new("cmd-c", Copy, ed),
            KeyBinding::new("cmd-x", Cut, ed),
            KeyBinding::new("cmd-v", Paste, ed),
            KeyBinding::new("cmd-z", Undo, ed),
            KeyBinding::new("cmd-shift-z", Redo, ed),
            KeyBinding::new("backspace", InputBackspace, li),
            KeyBinding::new("left", InputLeft, li),
            KeyBinding::new("right", InputRight, li),
            KeyBinding::new("cmd-a", InputSelectAll, li),
            KeyBinding::new("enter", InputSubmit, li),
            KeyBinding::new("delete", InputDelete, li),
            KeyBinding::new("shift-left", InputSelectLeft, li),
            KeyBinding::new("shift-right", InputSelectRight, li),
            KeyBinding::new("home", InputHome, li),
            KeyBinding::new("end", InputEnd, li),
            KeyBinding::new("cmd-left", InputHome, li),
            KeyBinding::new("cmd-right", InputEnd, li),
            KeyBinding::new("cmd-c", InputCopy, li),
            KeyBinding::new("cmd-x", InputCut, li),
            KeyBinding::new("cmd-v", InputPaste, li),
            KeyBinding::new("alt-left", InputWordLeft, li),
            KeyBinding::new("alt-right", InputWordRight, li),
            KeyBinding::new("alt-shift-left", InputSelectWordLeft, li),
            KeyBinding::new("alt-shift-right", InputSelectWordRight, li),
            KeyBinding::new("cmd-shift-left", InputSelectHome, li),
            KeyBinding::new("cmd-shift-right", InputSelectEnd, li),
            KeyBinding::new("shift-home", InputSelectHome, li),
            KeyBinding::new("shift-end", InputSelectEnd, li),
            KeyBinding::new("alt-backspace", InputDeleteWordLeft, li),
            KeyBinding::new("cmd-backspace", InputDeleteToStart, li),
            KeyBinding::new("cmd-o", OpenWorld, None),
            KeyBinding::new("cmd-s", SaveMap, None),
            KeyBinding::new("cmd-shift-s", workspace::SaveMapAs, None),
            KeyBinding::new("cmd-w", CloseWorld, None),
            KeyBinding::new("cmd-t", shell::NewTab, None),
            KeyBinding::new("ctrl-tab", shell::NextTab, None),
            KeyBinding::new("ctrl-shift-tab", shell::PrevTab, None),
            KeyBinding::new("cmd-shift-]", shell::NextTab, None),
            KeyBinding::new("cmd-shift-[", shell::PrevTab, None),
            KeyBinding::new("cmd-1", ShowPrune, None),
            KeyBinding::new("cmd-2", ShowRegions, None),
            KeyBinding::new("cmd-3", ShowMeta, None),
            KeyBinding::new("cmd-4", ShowXml, None),
            KeyBinding::new("cmd-5", ShowExport, None),
            KeyBinding::new("cmd-z", Undo, None),
            KeyBinding::new("cmd-shift-z", Redo, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);
        // The window handles ⌘Q itself, to ask about unsaved maps; this catches it when no window has focus.
        cx.on_action(|_: &Quit, cx| cx.quit());
        menus::register(cx);
        menus::install(cx);
        // PGM_PILOT_SIZE=375x800 opens the window at another size, for checking layouts.
        let (w, h) = std::env::var("PGM_PILOT_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((1500., 940.));
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let start = start.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(360.), px(480.))),
                titlebar: Some(TitlebarOptions { title: Some("PGM Pilot".into()), ..Default::default() }),
                ..Default::default()
            },
            move |window, cx| {
                let shell = cx.new(|cx| shell::Shell::new(start.clone(), window, cx));
                let focus = shell.read(cx).active_focus(cx);
                window.focus(&focus, cx);
                shell
            },
        )
        .detach();
        cx.activate(true);
    });
}

/// The app icon, also used for the Dock when not running from an .app bundle.
/// Rebuilt from assets/icon/icon.svg by tools/make-icons.sh.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::AllocAnyThread as _;
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let data = objc2_foundation::NSData::with_bytes(include_bytes!("../assets/icon/icon-512.png"));
    let Some(image) = objc2_app_kit::NSImage::initWithData(objc2_app_kit::NSImage::alloc(), &data) else { return };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

#[cfg(not(target_os = "macos"))]
fn set_dock_icon() {}

/// macOS puts a search field in whichever menu it takes for Help (any menu titled
/// "Help"). A stand-in Help menu that's never shown takes it instead.
#[cfg(target_os = "macos")]
pub fn hide_help_search() {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let stand_in = objc2_app_kit::NSMenu::new(mtm);
    app.setHelpMenu(Some(&stand_in));
}

#[cfg(not(target_os = "macos"))]
pub fn hide_help_search() {}
