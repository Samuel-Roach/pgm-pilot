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

/// Bukkit's 1.8 names that aren't today's item ids (`fence` is `oak_fence`).
const RENAMED: &[(&str, &str)] = &[
    ("grass", "grass_block"),
    ("wood", "oak_planks"),
    ("sapling", "oak_sapling"),
    ("stationary_water", "water_bucket"),
    ("water", "water_bucket"),
    ("stationary_lava", "lava_bucket"),
    ("lava", "lava_bucket"),
    ("log", "oak_log"),
    ("leaves", "oak_leaves"),
    ("bed_block", "red_bed"),
    ("bed", "red_bed"),
    ("piston_sticky_base", "sticky_piston"),
    ("web", "cobweb"),
    ("long_grass", "short_grass"),
    ("piston_base", "piston"),
    ("piston_extension", "piston"),
    ("wool", "white_wool"),
    ("piston_moving_piece", "piston"),
    ("yellow_flower", "dandelion"),
    ("red_rose", "poppy"),
    ("double_step", "smooth_stone"),
    ("step", "smooth_stone_slab"),
    ("brick", "bricks"),
    ("mob_spawner", "spawner"),
    ("wood_stairs", "oak_stairs"),
    ("redstone_wire", "redstone"),
    ("workbench", "crafting_table"),
    ("crops", "wheat"),
    ("soil", "farmland"),
    ("burning_furnace", "furnace"),
    ("sign_post", "oak_sign"),
    ("sign", "oak_sign"),
    ("wall_sign", "oak_sign"),
    ("wooden_door", "oak_door"),
    ("wood_door", "oak_door"),
    ("rails", "rail"),
    ("stone_plate", "stone_pressure_plate"),
    ("iron_door_block", "iron_door"),
    ("wood_plate", "oak_pressure_plate"),
    ("glowing_redstone_ore", "redstone_ore"),
    ("redstone_torch_off", "redstone_torch"),
    ("redstone_torch_on", "redstone_torch"),
    ("sugar_cane_block", "sugar_cane"),
    ("fence", "oak_fence"),
    ("portal", "obsidian"),
    ("cake_block", "cake"),
    ("diode_block_off", "repeater"),
    ("diode_block_on", "repeater"),
    ("diode", "repeater"),
    ("stained_glass", "white_stained_glass"),
    ("trap_door", "oak_trapdoor"),
    ("monster_eggs", "infested_stone"),
    ("smooth_brick", "stone_bricks"),
    ("huge_mushroom_1", "brown_mushroom_block"),
    ("huge_mushroom_2", "red_mushroom_block"),
    ("iron_fence", "iron_bars"),
    ("thin_glass", "glass_pane"),
    ("melon_block", "melon"),
    ("fence_gate", "oak_fence_gate"),
    ("smooth_stairs", "stone_brick_stairs"),
    ("mycel", "mycelium"),
    ("water_lily", "lily_pad"),
    ("nether_brick", "nether_bricks"),
    ("nether_fence", "nether_brick_fence"),
    ("nether_warts", "nether_wart"),
    ("nether_stalk", "nether_wart"),
    ("enchantment_table", "enchanting_table"),
    ("ender_portal", "end_portal_frame"),
    ("ender_portal_frame", "end_portal_frame"),
    ("ender_stone", "end_stone"),
    ("redstone_lamp_off", "redstone_lamp"),
    ("redstone_lamp_on", "redstone_lamp"),
    ("wood_double_step", "oak_slab"),
    ("wood_step", "oak_slab"),
    ("cocoa", "cocoa_beans"),
    ("spruce_wood_stairs", "spruce_stairs"),
    ("birch_wood_stairs", "birch_stairs"),
    ("jungle_wood_stairs", "jungle_stairs"),
    ("command", "command_block"),
    ("cobble_wall", "cobblestone_wall"),
    ("carrot", "carrot"),
    ("potato", "potato"),
    ("wood_button", "oak_button"),
    ("skull", "skeleton_skull"),
    ("skull_item", "skeleton_skull"),
    ("gold_plate", "light_weighted_pressure_plate"),
    ("iron_plate", "heavy_weighted_pressure_plate"),
    ("redstone_comparator_off", "comparator"),
    ("redstone_comparator_on", "comparator"),
    ("redstone_comparator", "comparator"),
    ("quartz_ore", "nether_quartz_ore"),
    ("stained_clay", "white_terracotta"),
    ("stained_glass_pane", "white_stained_glass_pane"),
    ("leaves_2", "acacia_leaves"),
    ("log_2", "acacia_log"),
    ("carpet", "white_carpet"),
    ("hard_clay", "terracotta"),
    ("double_plant", "sunflower"),
    ("standing_banner", "white_banner"),
    ("wall_banner", "white_banner"),
    ("banner", "white_banner"),
    ("daylight_detector_inverted", "daylight_detector"),
    ("double_stone_slab2", "red_sandstone"),
    ("stone_slab2", "red_sandstone_slab"),
    ("spruce_door_item", "spruce_door"),
    ("birch_door_item", "birch_door"),
    ("jungle_door_item", "jungle_door"),
    ("acacia_door_item", "acacia_door"),
    ("dark_oak_door_item", "dark_oak_door"),
    ("sulphur", "gunpowder"),
    ("seeds", "wheat_seeds"),
    ("pork", "porkchop"),
    ("grilled_pork", "cooked_porkchop"),
    ("snow_ball", "snowball"),
    ("boat", "oak_boat"),
    ("clay_brick", "brick"),
    ("storage_minecart", "chest_minecart"),
    ("powered_minecart", "furnace_minecart"),
    ("explosive_minecart", "tnt_minecart"),
    ("command_minecart", "command_block_minecart"),
    ("watch", "clock"),
    ("raw_fish", "cod"),
    ("cooked_fish", "cooked_cod"),
    ("ink_sack", "ink_sac"),
    ("melon", "melon_slice"),
    ("raw_beef", "beef"),
    ("raw_chicken", "chicken"),
    ("brewing_stand_item", "brewing_stand"),
    ("cauldron_item", "cauldron"),
    ("eye_of_ender", "ender_eye"),
    ("speckled_melon", "glistering_melon_slice"),
    ("monster_egg", "pig_spawn_egg"),
    ("exp_bottle", "experience_bottle"),
    ("fireball", "fire_charge"),
    ("book_and_quill", "writable_book"),
    ("flower_pot_item", "flower_pot"),
    ("carrot_item", "carrot"),
    ("potato_item", "potato"),
    ("empty_map", "map"),
    ("carrot_stick", "carrot_on_a_stick"),
    ("firework", "firework_rocket"),
    ("firework_charge", "firework_star"),
    ("nether_brick_item", "nether_brick"),
    ("iron_barding", "iron_horse_armor"),
    ("gold_barding", "golden_horse_armor"),
    ("diamond_barding", "diamond_horse_armor"),
    ("leash", "lead"),
    ("mushroom_soup", "mushroom_stew"),
    ("gold_record", "music_disc_13"),
    ("green_record", "music_disc_cat"),
    ("record_3", "music_disc_blocks"),
    ("record_4", "music_disc_chirp"),
    ("record_5", "music_disc_far"),
    ("record_6", "music_disc_mall"),
    ("record_7", "music_disc_mellohi"),
    ("record_8", "music_disc_stal"),
    ("record_9", "music_disc_strad"),
    ("record_10", "music_disc_ward"),
    ("record_11", "music_disc_11"),
    ("record_12", "music_disc_wait"),
    ("mob_spawner", "spawner"),
    ("slime_block", "slime_block"),
    ("hay_block", "hay_block"),
    ("tripwire", "string"),
    ("cauldron", "cauldron"),
    ("flower_pot", "flower_pot"),
    ("daylight_detector", "daylight_detector"),
    ("map", "filled_map"),
    ("beetroot_block", "beetroot"),
    ("ender_chest", "ender_chest"),
    ("chest", "chest"),
    ("trapped_chest", "trapped_chest"),
    ("snow", "snow"),
    ("piston_head", "piston"),
    ("end_rods", "end_rod"),
    ("chorus_plant", "chorus_plant"),
    ("purpur_double_slab", "purpur_slab"),
    ("grass_path", "dirt_path"),
    ("structure_block", "structure_block"),
    ("mycelium", "mycelium"),
];

/// Today's item id for a PGM material name (`iron fence` → `iron_bars`).
pub fn modern_id(material: &str) -> String {
    let m = material.trim().trim_start_matches("minecraft:").to_ascii_lowercase().replace([' ', '-'], "_");
    if let Some((_, to)) = RENAMED.iter().find(|(from, _)| *from == m) {
        return to.to_string();
    }
    let mut n = m;
    // Tools and armour: wood_ and gold_ became wooden_ and golden_, spades shovels.
    for (old, new) in [("wood_", "wooden_"), ("gold_", "golden_")] {
        if n.starts_with(old) && !n.starts_with(new) && !matches!(n.as_str(), "gold_block" | "gold_ore" | "gold_ingot" | "gold_nugget") {
            n = format!("{new}{}", &n[old.len()..]);
        }
    }
    n.replace("_spade", "_shovel")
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
    // `wool:14` draws as red wool.
    let variant = crate::catalog::variant_label(material);
    let material = variant.as_deref().unwrap_or(material);
    let key = format!("{material}|{dye:?}");
    let mut src = source().lock().ok()?;
    if let Some(hit) = src.cache.get(&key) {
        return hit.clone();
    }
    let legacy = src.legacy;
    // The item's own inventory model: blocks drawn as the game draws them
    // (fences, stairs, plates in their shapes), flat items as their sprite.
    let look = if legacy { None } else { crate::block_textures::item_look(&modern_id(material), 16 * SCALE) };
    if let Some(crate::block_textures::ItemLook::Drawn(img)) = &look {
        let made = encode(img);
        src.cache.insert(key, made.clone());
        return made;
    }
    let flat_layers = match look {
        Some(crate::block_textures::ItemLook::Flat(l)) => l,
        _ => Vec::new(),
    };
    let made = src.jar.as_mut().and_then(|jar| {
        let mut names = texture_names(material, legacy);
        // The sprite the item model names, if the name alone doesn't find one.
        names.extend(flat_layers.first().map(|t| format!("assets/minecraft/textures/{}.png", t.trim_start_matches("minecraft:"))));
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

fn encode(img: &RgbaImage) -> Option<Arc<Image>> {
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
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

#[cfg(test)]
mod coverage {
    /// Needs a Minecraft install: lists materials still drawn as outlines.
    #[test]
    #[ignore]
    fn every_material_has_an_icon() {
        let missing: Vec<String> = crate::catalog::materials().iter().filter(|m| super::icon(&m.name, None).is_none()).map(|m| m.name.clone()).collect();
        println!("{} of {} missing: {}", missing.len(), crate::catalog::materials().len(), missing.join(", "));
        // A sheet of some drawn ones, to look at.
        let show = ["cobble wall", "fence", "skull item", "banner:1", "chest", "ender chest", "skull_item:4", "wood stairs", "fence", "iron fence", "stone plate", "wood stairs", "redstone", "redstone torch on", "diode", "redstone comparator", "lever", "wood button", "stone", "grass", "tnt", "furnace", "workbench", "glass", "wool:14", "cobble wall", "fence gate", "trap door", "step", "chest", "hopper", "anvil", "ladder", "rails", "carpet:3", "torch", "piston base", "daylight detector", "skull item", "banner"];
        let size = 64u32;
        let cols = 8u32;
        let mut sheet = image::RgbaImage::from_pixel(cols * size, (show.len() as u32).div_ceil(cols) * size, image::Rgba([40, 44, 52, 255]));
        for (i, m) in show.iter().enumerate() {
            let id = super::modern_id(&crate::catalog::variant_label(m).unwrap_or(m.to_string()));
            if let Some(crate::block_textures::ItemLook::Drawn(img)) = crate::block_textures::item_look(&id, size) {
                image::imageops::overlay(&mut sheet, &img, ((i as u32 % cols) * size) as i64, ((i as u32 / cols) * size) as i64);
            }
        }
        sheet.save(std::env::temp_dir().join("pgm-icons.png")).unwrap();
    }
}
