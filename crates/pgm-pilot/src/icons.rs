//! Line icons from the design canvas, served to GPUI's `svg()` element.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString, Svg, prelude::*, px, svg};

const ICONS: &[(&str, &str)] = &[
    // Module icons (the canvas's Icons board), named m-<module tag>.
    ("m-spawns", r#"<path d="M12 3a3 3 0 1 0 0 6a3 3 0 1 0 0-6M7 18v-2a5 5 0 0 1 10 0v2M3 21h18"/>"#),
    ("m-respawn", r#"<path d="M4 12a8 8 0 1 0 2.3-5.7M4 4v4h4"/>"#),
    ("m-kits", r#"<path d="M8 3 4 6l2 4 2-1v12h8V9l2 1 2-4-4-3a4 4 0 0 1-8 0"/>"#),
    ("m-classes", r#"<path d="M12 3l7 3v6c0 4-3 7-7 9-4-2-7-5-7-9V6zM9 12l2 2 4-4"/>"#),
    ("m-hunger", r#"<path d="M14 3a5 5 0 0 1 4 8l-5 5-4-4 5-5M9 12l-3 3M6 15l-2 2 3 3 2-2"/>"#),
    ("m-wools", r#"<path d="M4 7l8-4 8 4v10l-8 4-8-4zM4 7l8 4 8-4M12 11v10M8 5v10M16 5v10"/>"#),
    ("m-destroyables", r#"<path d="M10 21V7l2-4 2 4v14M7 21h10M10 11h4"/>"#),
    ("m-cores", r#"<path d="M12 3l9 9-9 9-9-9zM12 8l4 4-4 4-4-4z"/>"#),
    ("m-modes", r#"<path d="M12 3a9 9 0 1 0 9 9M12 7v5l3 2M16 3h5v5"/>"#),
    ("m-flags", r#"<path d="M5 21V4M5 4h11l-2 4 2 4H5"/>"#),
    ("m-control-points", r#"<path d="M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8M12 12h.01"/>"#),
    ("m-score", r#"<path d="M5 20V11M12 20V4M19 20v-7M3 20h18"/>"#),
    ("m-blitz", r#"<path d="M12 20s-8-4.5-8-10a4.5 4.5 0 0 1 8-3 4.5 4.5 0 0 1 8 3c0 5.5-8 10-8 10z"/>"#),
    ("m-time", r#"<path d="M12 9v4l3 2M12 21a8 8 0 1 0 0-16a8 8 0 1 0 0 16M10 2h4"/>"#),
    ("m-rage", r#"<path d="M14 3h7v7L10 21l-7-7zM6 13l5 5"/>"#),
    ("m-filters", r#"<path d="M3 4h18l-7 9v6l-4 2v-8z"/>"#),
    ("m-disabledamage", r#"<path d="M12 3l7 3v6c0 4-3 7-7 9-4-2-7-5-7-9V6zM9 9l6 6M15 9l-6 6"/>"#),
    ("m-broadcasts", r#"<path d="M3 10v4h4l8 5V5l-8 5M18 9a4 4 0 0 1 0 6"/>"#),
    ("m-item-mods", r#"<path d="M5 19 15 9M14 4l1 3 3 1-3 1-1 3-1-3-3-1 3-1zM19 13l.5 1.5L21 15l-1.5.5L19 17l-.5-1.5L17 15l1.5-.5z"/>"#),
    ("m-kill-rewards", r#"<path d="M4 10h16v10H4zM3 7h18v3H3zM12 7v13M12 7c-2-4-6-3-5 0M12 7c2-4 6-3 5 0"/>"#),
    ("m-itemkeep", r#"<path d="M5 9h14v11H5zM9 9V6a3 3 0 0 1 6 0v3M12 13v3"/>"#),
    ("m-itemremove", r#"<path d="M4 8l8-4 8 4v8l-8 4-8-4zM9 10l6 6M15 10l-6 6"/>"#),
    ("m-toolrepair", r#"<path d="M14 4l6 6-3 3-6-6zM11 7l-8 8 3 3 8-8"/>"#),
    ("m-spawners", r#"<path d="M12 3v3M12 18v3M3 12h3M18 12h3M8 8h8v8H8z"/>"#),
    ("m-regions", r#"<path d="M12 3 4 7v10l8 4 8-4V7zM4 7l8 4 8-4M12 11v10"/>"#),
    ("m-world-borders", r#"<path d="M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4M9 4h6M20 9v6M15 20H9M4 15V9"/>"#),
    ("m-renewables", r#"<path d="M20 4C10 4 4 10 4 20c10 0 16-6 16-16zM4 20l9-9"/>"#),
    ("m-timelock", r#"<path d="M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.5 1.5M17.5 17.5 19 19M5 19l1.5-1.5M17.5 6.5 19 5"/>"#),
    ("m-maxbuildheight", r#"<path d="M4 4h16M12 20V8M8 12l4-4 4 4M7 20h10"/>"#),
    ("m-tnt", r#"<path d="M6 9h12v11H6zM6 13h12M12 9V6l3-3"/>"#),
    ("m-gamerules", r#"<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M15 4v4M9 10v4M17 16v4"/>"#),
    ("m-portals", r#"<path d="M7 3h10v18H7zM12 7a2 5 0 1 0 0 10a2 5 0 1 0 0-10"/>"#),
    ("m-constants", r#"<path d="M9 4 7 20M17 4l-2 16M4 9h16M3 15h16"/>"#),
    ("m-teams", r#"<path d="M9 4a3 3 0 1 0 0 6a3 3 0 1 0 0-6M3 20v-1a6 6 0 0 1 12 0v1M16 4.5a3 3 0 0 1 0 5.5M18 14a5 5 0 0 1 3 5v1"/>"#),
    ("m-info", r#"<path d="M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 11v5M12 8v.01"/>"#),
    ("m-more", r#"<path d="M5 12h.01M12 12h.01M19 12h.01"/>"#),
    // The app's mark: a block with a plane cut through it (filled, not a line icon).
    ("logo", r#"<path fill="black" stroke="none" fill-rule="evenodd" d="M12 2 21 7v10l-9 5-9-5V7ZM12.0 6.0C12.53 6.0 12.88 6.59 12.88 7.35L12.88 10.39L17.85 13.08L17.85 14.37L12.88 12.85L12.88 15.77L14.4 16.88L14.4 17.82L12.0 17.18L9.6 17.82L9.6 16.88L11.12 15.77L11.12 12.85L6.15 14.37L6.15 13.08L11.12 10.39L11.12 7.35C11.12 6.59 11.47 6.0 12.0 6.0Z"/>"#),
    ("select", r#"<path d="M5 3l14 8-6 2-2 6z"/>"#),
    ("cuboid", r#"<path d="M12 3 4 7v10l8 4 8-4V7zM4 7l8 4 8-4M12 11v10"/>"#),
    ("cylinder", r#"<path d="M5 6a7 3 0 1 0 14 0a7 3 0 1 0-14 0M5 6v12a7 3 0 0 0 14 0V6"/>"#),
    ("sphere", r#"<path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M3 12a9 3 0 0 0 18 0"/>"#),
    ("rectangle", r#"<path d="M3 9l9-5 9 5-9 5zM3 9v2l9 5 9-5V9"/>"#),
    ("circle", r#"<path d="M3 11a9 4.5 0 1 0 18 0a9 4.5 0 1 0-18 0M3 11v2a9 4.5 0 0 0 18 0v-2"/>"#),
    ("block", r#"<path d="M12 4 6 7v7l6 3 6-3V7zM6 7l6 3 6-3M12 10v7"/>"#),
    ("eye", r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z"/>"#),
    ("eye-off", r#"<path d="M3 3l18 18M10.6 5.1A10 10 0 0 1 12 5c6.5 0 10 7 10 7a17 17 0 0 1-3 3.9M6.6 6.6C3.8 8.4 2 12 2 12s3.5 7 10 7a9.8 9.8 0 0 0 5.4-1.6M9.9 9.9a3 3 0 0 0 4.2 4.2"/>"#),
    ("tag", r#"<path d="M3 12V4a1 1 0 0 1 1-1h8l9 9-9 9zM7.5 7.5h.01"/>"#),
    ("tag-selected", r#"<path d="M2 9V3a1 1 0 0 1 1-1h6l7 7-7 7zM5.5 5.5h.01M13.5 13l7.5 3-3.2 1.3-1.3 3.2z"/>"#),
    ("tag-off", r#"<path d="M3 3l18 18M3 12V4M8 3h4l9 9-3.5 3.5M15 18l-3 3-9-9"/>"#),
    ("point", r#"<path d="M12 21s-6-6-6-11a6 6 0 0 1 12 0c0 5-6 11-6 11zM12 10h.01"/>"#),
    ("mirror", r#"<path d="M12 3v18M8 7 3 12l5 5M16 7l5 5-5 5"/>"#),
    ("yslice", r#"<path d="M3 8h18M3 16h18M7 4v16"/>"#),
    ("undo", r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h11a5 5 0 0 1 0 10h-3"/>"#),
    ("redo", r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H9a5 5 0 0 0 0 10h3"/>"#),
    ("warning", r#"<path d="M12 3 2 21h20z"/><path d="M12 10v5M12 18v.5"/>"#),
    ("folder", r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 10v6M9 13l3-3 3 3"/>"#),
    ("layers", r#"<path d="m12 3 9 5-9 5-9-5zM3 13l9 5 9-5"/>"#),
    ("download", r#"<path d="M12 4v11M7 10l5 5 5-5M5 20h14"/>"#),
    ("lock", r#"<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>"#),
    ("upload", r#"<path d="M12 16V4M7 9l5-5 5 5M4 20h16"/>"#),
    ("frame", r#"<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/>"#),
    ("chevron", r#"<path d="m9 6 6 6-6 6"/>"#),
    ("trash", r#"<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>"#),
    ("plus", r#"<path d="M12 5v14M5 12h14"/>"#),
    ("minus", r#"<path d="M5 12h14"/>"#),
    ("close", r#"<path d="M6 6l12 12M18 6 6 18"/>"#),
    ("check", r#"<path d="m5 12 5 5 9-10"/>"#),
    ("code", r#"<path d="m8 8-4 4 4 4M16 8l4 4-4 4M14 5l-4 14"/>"#),
    ("panel-right", r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M15 4v16"/>"#),
    ("menu", r#"<path d="M4 7h16M4 12h16M4 17h16"/>"#),
    ("info", r#"<path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M12 11v6M12 7.5v.5"/>"#),
    ("settings", r#"<path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><path d="M14 5v4h4V5zM8 15v4h4v-4z"/>"#),
    ("user", r#"<path d="M8 8a4 4 0 1 0 8 0a4 4 0 1 0-8 0M4 21a8 8 0 0 1 16 0"/>"#),
    ("link", r#"<path d="M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1"/>"#),
    ("search", r#"<path d="M4 11a7 7 0 1 0 14 0a7 7 0 1 0-14 0M16 16l4 4"/>"#),
    ("save", r#"<path d="M5 4h11l3 3v13H5zM8 4v5h7V4M8 20v-6h8v6"/>"#),
    // Combining regions: the outline of two overlapping circles that remains.
    ("union", r#"<path fill="black" stroke="none" d="M12 6.8A6 6 0 1 0 12 17.2A6 6 0 1 0 12 6.8Z"/>"#),
    ("subtract", r#"<path fill="black" stroke="none" d="M12 6.8A6 6 0 1 0 12 17.2A6 6 0 0 1 12 6.8Z"/><path stroke-width="1.5" d="M15 12m-6 0a6 6 0 1 0 12 0a6 6 0 1 0-12 0"/>"#),
    ("intersect", r#"<path stroke-width="1.5" d="M9 12m-6 0a6 6 0 1 0 12 0a6 6 0 1 0-12 0"/><path stroke-width="1.5" d="M15 12m-6 0a6 6 0 1 0 12 0a6 6 0 1 0-12 0"/><path fill="black" stroke="none" d="M12 6.8A6 6 0 0 1 12 17.2A6 6 0 0 1 12 6.8Z"/>"#),
    // Region kinds without a shape of their own.
    ("negative", r#"<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8z"/>"#),
    ("translate", r#"<path d="M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3M18 9l3 3-3 3"/>"#),
    ("half", r#"<rect x="4" y="4" width="16" height="16" rx="2"/><path fill="black" stroke="none" d="M6 4h6v16H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z"/>"#),
    ("flag", r#"<path d="M5 21V4M5 4h12l-3 4 3 4H5"/>"#),
    ("zoom-fit", r#"<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/><path d="M9 9h6v6H9z"/>"#),
    ("file", r#"<path d="M6 3h8l4 4v14H6zM14 3v4h4"/>"#),
    ("copy", r#"<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>"#),
    ("rotate", r#"<path d="M20 12a8 8 0 1 1-2.3-5.7M20 4v4h-4"/>"#),
    ("flip-x", r#"<path d="M12 3v18M9 7 4 17h5zM15 7l5 10h-5z"/>"#),
    ("flip-z", r#"<path d="M3 12h18M7 9 17 4v5zM7 15l10 5v-5z"/>"#),
    ("target", r#"<path d="M12 3v4M12 17v4M3 12h4M17 12h4M9 12a3 3 0 1 0 6 0a3 3 0 1 0-6 0"/>"#),
    ("grip", r#"<path d="M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01"/>"#),
    ("direction", r#"<path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M12 6l3 8-3-2-3 2z"/>"#),
    ("brush", r#"<path d="M20 4 11 13"/><path d="M11 13c-2-1-4.5 0-5 2.5S5 20 3 20c4 1.5 9 .5 9.5-3 .2-1.5-.5-3-1.5-4z"/>"#),
    ("lasso", r#"<path d="M7.5 15.5C4.8 14.5 3 12.4 3 10c0-3.9 4-7 9-7s9 3.1 9 7-4 7-9 7c-1 0-1.9-.1-2.8-.3"/><path d="M9 15a2 2 0 1 0 0 3c0 1.5-1 3-3 3"/>"#),
    ("pencil", r#"<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>"#),
    ("folder-plain", r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#),
    ("folder-plus", r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 10v6M9 13h6"/>"#),
    ("filter", r#"<path d="M4 5h16l-6 7v6l-4 2v-8z"/>"#),
    ("gift", r#"<path d="M4 10h16v10H4zM3 7h18v3H3zM12 7v13M12 7c-2-4-6-3-5 0M12 7c2-4 6-3 5 0"/>"#),
    ("wind", r#"<path d="M3 8h11a3 3 0 1 0-3-3M3 12h15a3 3 0 1 1-3 3M3 16h7"/>"#),
    ("message", r#"<path d="M4 5h16v11H9l-5 4z"/>"#),
    // Item kinds, for the kit inventory.
    ("i-sword", r#"<path d="M19 4l-1 4-9 9-3-3 9-9zM7 15l-3 3M5 13l6 6M4 20l2-2"/>"#),
    ("i-bow", r#"<path d="M6 4c8 0 14 6 14 14M6 4l14 14M4 6l2-2M18 20l2-2"/>"#),
    ("i-pick", r#"<path d="M4 8c4-4 12-4 16 0M12 6l-7 14M10 10l4 2"/>"#),
    ("i-axe", r#"<path d="M14 4 5 20M13 6c3-1 6 1 6 5l-5-1z"/>"#),
    ("i-shovel", r#"<path d="M15 9 5 19M14 4l6 6-3 3-6-6zM4 18l2 2"/>"#),
    ("i-arrow", r#"<path d="M5 19 19 5M14 5h5v5M5 19l1-4M5 19l4-1"/>"#),
    ("i-food", r#"<path d="M12 8c-4-2-8 1-7 6s4 7 7 6c3 1 6-1 7-6s-3-8-7-6zM12 8c0-2 1-4 3-4"/>"#),
    ("i-block", r#"<path d="M12 3 4 7v10l8 4 8-4V7zM4 7l8 4 8-4M12 11v10"/>"#),
    ("i-potion", r#"<path d="M10 3h4M10 3v5l-5 8a3 3 0 0 0 3 5h8a3 3 0 0 0 3-5l-5-8V3M7 14h10"/>"#),
    ("i-helmet", r#"<path d="M4 15V11a8 8 0 0 1 16 0v4h-5v-3H9v3z"/>"#),
    ("i-chest", r#"<path d="M8 3 4 6v6h3v9h10v-9h3V6l-4-3c-1 2-3 3-4 3s-3-1-4-3z"/>"#),
    ("i-legs", r#"<path d="M6 3h12v6l-1 12h-4l-1-9-1 9H7L6 9z"/>"#),
    ("i-boots", r#"<path d="M5 4h5v9l9 3v4H5zM5 16h14"/>"#),
    ("i-shield", r#"<path d="M12 3 5 6v6c0 4 3 7 7 9 4-2 7-5 7-9V6z"/>"#),
    ("i-item", r#"<path d="M6 6h12v12H6z"/>"#),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let Some(name) = path.strip_prefix("icons/").and_then(|p| p.strip_suffix(".svg")) else { return Ok(None) };
        Ok(ICONS.iter().find(|(n, _)| *n == name).map(|(_, body)| {
            let doc = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"#
            );
            Cow::Owned(doc.into_bytes())
        }))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().filter(|_| path.is_empty() || path == "icons").map(|(n, _)| SharedString::from(format!("icons/{n}.svg"))).collect())
    }
}

/// An icon in the soft text colour. GPUI's `svg()` paints only with a text
/// colour set on the svg itself (it doesn't inherit one), so call
/// `.text_color(..)` on the result to recolour it.
pub fn icon(name: &'static str, size: f32) -> Svg {
    svg().path(format!("icons/{name}.svg")).size(px(size)).flex_none().text_color(crate::theme::color(crate::theme::SOFT))
}

/// The icon for a module tag (`m-<tag>`), or a generic block for one without its own.
/// Hills share the control-point icon: they're the same element under another name.
pub fn module_icon(tag: &str) -> &'static str {
    let tag = if tag == "hills" { "control-points" } else { tag };
    ICONS.iter().find(|(n, _)| n.strip_prefix("m-") == Some(tag)).map(|(n, _)| *n).unwrap_or("block")
}
