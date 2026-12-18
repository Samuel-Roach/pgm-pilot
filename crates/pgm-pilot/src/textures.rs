//! Minecraft item icons, read from the player's own Minecraft install.
//!
//! Nothing is bundled: the textures are Mojang's. At first use the newest
//! release jar under the launcher's `versions` folder is opened, and each
//! icon is decoded, tinted if it's dyed leather, scaled up with nearest-
//! neighbour sampling so the pixels stay crisp, and cached. Without an
//! install, callers fall back to outline icons.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use gpui::{Image, ImageFormat};
use image::{ImageBuffer, Rgba, RgbaImage, imageops};
use zip::ZipArchive;

/// The scale icons are stored at: 16 px textures become 64 px.
const SCALE: u32 = 4;

struct Source {
    jar: Option<ZipArchive<File>>,
    /// The jar uses the 1.8 layout (`textures/items/`).
    legacy: bool,
    cache: HashMap<String, Option<Arc<Image>>>,
}

fn source() -> &'static Mutex<Source> {
    static SOURCE: OnceLock<Mutex<Source>> = OnceLock::new();
    SOURCE.get_or_init(|| {
        let found = newest_jar();
        if found.is_none() {
            log::info!("no Minecraft install found; item icons fall back to outlines");
        }
        let (jar, legacy) = match found {
            Some((path, legacy)) => (File::open(&path).ok().and_then(|f| ZipArchive::new(f).ok()), legacy),
            None => (None, false),
        };
        Mutex::new(Source { jar, legacy, cache: HashMap::new() })
    })
}

fn minecraft_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut dirs = vec![home.join("Library/Application Support/minecraft"), home.join(".minecraft")];
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join(".minecraft"));
    }
    if let Some(dir) = std::env::var_os("PGM_PILOT_MINECRAFT") {
        dirs.insert(0, PathBuf::from(dir));
    }
    dirs
}

/// Version folders named like `1.21.5`, as numbers for sorting.
fn release(name: &str) -> Option<Vec<u32>> {
    name.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u32>>>().filter(|v| v.len() >= 2 && v[0] == 1)
}

/// The newest release jar, and whether it's from before 1.13's texture renames.
pub fn newest_jar() -> Option<(PathBuf, bool)> {
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for dir in minecraft_dirs() {
        let Ok(entries) = std::fs::read_dir(dir.join("versions")) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(v) = release(&name) else { continue };
            let jar = e.path().join(format!("{name}.jar"));
            if jar.is_file() && best.as_ref().is_none_or(|(b, _)| v > *b) {
                best = Some((v, jar));
            }
        }
    }
    best.map(|(v, p)| (p, v < vec![1, 13]))
}

/// PGM material names (Bukkit's, often from 1.8) as texture names, most likely first.
pub fn texture_names(material: &str, legacy: bool) -> Vec<String> {
    let m = material.trim().trim_start_matches("minecraft:").to_ascii_lowercase().replace([' ', '-'], "_");
    if legacy {
        let m = match m.as_str() {
            "wood" => "planks_oak".to_string(),
            "log" => "log_oak".to_string(),
            "bow" => "bow_standby".to_string(),
            "stained_glass" => "glass_white".to_string(),
            "stained_clay" => "hardened_clay_stained_white".to_string(),
            "wool" => "wool_colored_white".to_string(),
            "snow_ball" => "snowball".to_string(),
            "exp_bottle" => "experience_bottle".to_string(),
            "potion" => "potion_bottle_drinkable".to_string(),
            "golden_apple" => "apple_golden".to_string(),
            _ => m,
        };
        return vec![format!("textures/items/{m}.png"), format!("textures/blocks/{m}.png")];
    }
    let mut n = match m.as_str() {
        "wood" => "oak_planks".to_string(),
        "log" => "oak_log".to_string(),
        "stained_glass" => "white_stained_glass".to_string(),
        "stained_clay" | "hard_clay" => "white_terracotta".to_string(),
        "wool" => "white_wool".to_string(),
        "snow_ball" => "snowball".to_string(),
        "exp_bottle" => "experience_bottle".to_string(),
        "web" => "cobweb".to_string(),
        "mushroom_soup" => "mushroom_stew".to_string(),
        "grilled_pork" => "cooked_porkchop".to_string(),
        "ink_sack" => "ink_sac".to_string(),
        "workbench" => "crafting_table_front".to_string(),
        "smooth_brick" => "stone_bricks".to_string(),
        "thin_glass" => "glass_pane_top".to_string(),
        _ => m.clone(),
    };
    // Tools and armour: wood_ and gold_ became wooden_ and golden_, spades shovels.
    for (old, new) in [("wood_", "wooden_"), ("gold_", "golden_")] {
        if n.starts_with(old) && !n.starts_with(new) && !matches!(n.as_str(), "gold_block" | "gold_ore" | "gold_ingot" | "gold_nugget") {
            n = format!("{new}{}", &n[old.len()..]);
        }
    }
    n = n.replace("_spade", "_shovel");
    let mut out = vec![format!("assets/minecraft/textures/item/{n}.png"), format!("assets/minecraft/textures/block/{n}.png")];
    for side in ["_top", "_side", "_front"] {
        out.push(format!("assets/minecraft/textures/block/{n}{side}.png"));
    }
    out
}

fn read(jar: &mut ZipArchive<File>, name: &str) -> Option<RgbaImage> {
    let mut f = jar.by_name(name).ok()?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).ok()?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.to_rgba8();
    // Animated textures are frames stacked vertically: keep the first.
    let w = img.width();
    Some(if img.height() > w { imageops::crop_imm(&img, 0, 0, w, w).to_image() } else { img })
}

fn tint(img: &mut RgbaImage, c: [u8; 3]) {
    for p in img.pixels_mut() {
        for i in 0..3 {
            p.0[i] = (p.0[i] as u16 * c[i] as u16 / 255) as u8;
        }
    }
}

/// The icon for `material`, with leather dyed `dye` (or leather brown).
pub fn icon(material: &str, dye: Option<[u8; 3]>) -> Option<Arc<Image>> {
    let key = format!("{material}|{dye:?}");
    let mut src = source().lock().ok()?;
    if let Some(hit) = src.cache.get(&key) {
        return hit.clone();
    }
    let legacy = src.legacy;
    let made = src.jar.as_mut().and_then(|jar| {
        let names = texture_names(material, legacy);
        let (name, mut img) = names.iter().find_map(|n| read(jar, n).map(|i| (n.clone(), i)))?;
        if name.contains("leather_") && !name.contains("horse") {
            tint(&mut img, dye.unwrap_or([160, 101, 64]));
            // Leather has an undyed overlay (buckles, trim) drawn on top.
            if let Some(overlay) = read(jar, &name.replace(".png", "_overlay.png")) {
                imageops::overlay(&mut img, &overlay, 0, 0);
            }
        }
        let (w, h) = (img.width() * SCALE, img.height() * SCALE);
        let big: ImageBuffer<Rgba<u8>, Vec<u8>> = imageops::resize(&img, w, h, imageops::FilterType::Nearest);
        let mut png = Vec::new();
        big.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
    });
    src.cache.insert(key, made.clone());
    made
}

/// Whether any Minecraft install was found (for a hint in the UI).
#[allow(dead_code)]
pub fn available() -> bool {
    source().lock().map(|s| s.jar.is_some()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_renames() {
        let n = texture_names("wood sword", false);
        assert_eq!(n[0], "assets/minecraft/textures/item/wooden_sword.png");
        assert_eq!(texture_names("iron spade", false)[0], "assets/minecraft/textures/item/iron_shovel.png");
        assert_eq!(texture_names("gold helmet", false)[0], "assets/minecraft/textures/item/golden_helmet.png");
        assert_eq!(texture_names("gold block", false)[1], "assets/minecraft/textures/block/gold_block.png");
        assert_eq!(texture_names("wood", false)[1], "assets/minecraft/textures/block/oak_planks.png");
        assert_eq!(texture_names("bow", true)[0], "textures/items/bow_standby.png");
        assert_eq!(release("1.21.5"), Some(vec![1, 21, 5]));
        assert_eq!(release("1.20.1-OptiFine_HD_U_I5"), None);
        assert_eq!(release("24w07a"), None);
    }
}
