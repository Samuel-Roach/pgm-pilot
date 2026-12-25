//! Names a map can use: materials, enchantments and potion effects.
//!
//! PGM reads materials by their Bukkit 1.8 names (`wood sword`, `iron fence`,
//! `stone plate`), so those come first. Newer names (`oak fence`, `shield`)
//! are read from the player's Minecraft jar, if one is installed.

use std::collections::HashSet;
use std::sync::OnceLock;

/// Every block and item in Bukkit 1.8.8's `Material`, lower case with spaces.
const BUKKIT_18: &str = "stone grass dirt cobblestone wood sapling bedrock water stationary_water lava stationary_lava sand gravel gold_ore iron_ore coal_ore log leaves sponge glass lapis_ore lapis_block dispenser sandstone note_block bed_block powered_rail detector_rail piston_sticky_base web long_grass dead_bush piston_base piston_extension wool piston_moving_piece yellow_flower red_rose brown_mushroom red_mushroom gold_block iron_block double_step step brick tnt bookshelf mossy_cobblestone obsidian torch fire mob_spawner wood_stairs chest redstone_wire diamond_ore diamond_block workbench crops soil furnace burning_furnace sign_post wooden_door ladder rails cobblestone_stairs wall_sign lever stone_plate iron_door_block wood_plate redstone_ore glowing_redstone_ore redstone_torch_off redstone_torch_on stone_button snow ice snow_block cactus clay sugar_cane_block jukebox fence pumpkin netherrack soul_sand glowstone portal jack_o_lantern cake_block diode_block_off diode_block_on stained_glass trap_door monster_eggs smooth_brick huge_mushroom_1 huge_mushroom_2 iron_fence thin_glass melon_block pumpkin_stem melon_stem vine fence_gate brick_stairs smooth_stairs mycel water_lily nether_brick nether_fence nether_brick_stairs nether_warts enchantment_table brewing_stand cauldron ender_portal ender_portal_frame ender_stone dragon_egg redstone_lamp_off redstone_lamp_on wood_double_step wood_step cocoa sandstone_stairs emerald_ore ender_chest tripwire_hook tripwire emerald_block spruce_wood_stairs birch_wood_stairs jungle_wood_stairs command beacon cobble_wall flower_pot carrot potato wood_button skull anvil trapped_chest gold_plate iron_plate redstone_comparator_off redstone_comparator_on daylight_detector redstone_block quartz_ore hopper quartz_block quartz_stairs activator_rail dropper stained_clay stained_glass_pane leaves_2 log_2 acacia_stairs dark_oak_stairs slime_block barrier iron_trapdoor prismarine sea_lantern hay_block carpet hard_clay coal_block packed_ice double_plant standing_banner wall_banner daylight_detector_inverted red_sandstone red_sandstone_stairs double_stone_slab2 stone_slab2 spruce_fence_gate birch_fence_gate jungle_fence_gate dark_oak_fence_gate acacia_fence_gate spruce_fence birch_fence jungle_fence dark_oak_fence acacia_fence spruce_door birch_door jungle_door acacia_door dark_oak_door \
iron_spade iron_pickaxe iron_axe flint_and_steel apple bow arrow coal diamond iron_ingot gold_ingot iron_sword wood_sword wood_spade wood_pickaxe wood_axe stone_sword stone_spade stone_pickaxe stone_axe diamond_sword diamond_spade diamond_pickaxe diamond_axe stick bowl mushroom_soup gold_sword gold_spade gold_pickaxe gold_axe string feather sulphur wood_hoe stone_hoe iron_hoe diamond_hoe gold_hoe seeds wheat bread leather_helmet leather_chestplate leather_leggings leather_boots chainmail_helmet chainmail_chestplate chainmail_leggings chainmail_boots iron_helmet iron_chestplate iron_leggings iron_boots diamond_helmet diamond_chestplate diamond_leggings diamond_boots gold_helmet gold_chestplate gold_leggings gold_boots flint pork grilled_pork painting golden_apple sign wood_door bucket water_bucket lava_bucket minecart saddle iron_door redstone snow_ball boat leather milk_bucket clay_brick clay_ball sugar_cane paper book slime_ball storage_minecart powered_minecart egg compass fishing_rod watch glowstone_dust raw_fish cooked_fish ink_sack bone sugar cake bed diode cookie map shears melon pumpkin_seeds melon_seeds raw_beef cooked_beef raw_chicken cooked_chicken rotten_flesh ender_pearl blaze_rod ghast_tear gold_nugget nether_stalk potion glass_bottle spider_eye fermented_spider_eye blaze_powder magma_cream brewing_stand_item cauldron_item eye_of_ender speckled_melon monster_egg exp_bottle fireball book_and_quill written_book emerald item_frame flower_pot_item carrot_item potato_item baked_potato poisonous_potato empty_map golden_carrot skull_item carrot_stick nether_star pumpkin_pie firework firework_charge enchanted_book redstone_comparator nether_brick_item quartz explosive_minecart hopper_minecart prismarine_shard prismarine_crystals rabbit cooked_rabbit rabbit_stew rabbit_foot rabbit_hide armor_stand iron_barding gold_barding diamond_barding leash name_tag command_minecart mutton cooked_mutton banner spruce_door_item birch_door_item jungle_door_item acacia_door_item dark_oak_door_item gold_record green_record record_3 record_4 record_5 record_6 record_7 record_8 record_9 record_10 record_11 record_12";

/// A material that can be offered, and whether it's only in newer versions.
#[derive(Clone, Debug)]
pub struct Material {
    /// What goes in the XML: `iron sword`, or `wool:14` for a variant.
    pub name: String,
    pub newer: bool,
    /// A variant's plain name, `red wool`, also used to find its icon.
    pub label: Option<String>,
}

const COLOURS: [&str; 16] = ["white", "orange", "magenta", "light blue", "yellow", "lime", "pink", "gray", "light gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
const WOODS: [&str; 6] = ["oak", "spruce", "birch", "jungle", "acacia", "dark oak"];

/// 1.8 materials whose data value picks a variant (`wool:14` is red wool):
/// the material, then each data value with the variant's modern name.
fn variants() -> Vec<(&'static str, Vec<(u8, String)>)> {
    let colours = |modern: &str| COLOURS.iter().enumerate().map(|(i, c)| (i as u8, format!("{c} {modern}"))).collect::<Vec<_>>();
    let woods = |modern: &str, n: usize| WOODS.iter().take(n).enumerate().map(|(i, w)| (i as u8, format!("{w} {modern}"))).collect::<Vec<_>>();
    let list = |names: &[&str]| names.iter().enumerate().map(|(i, n)| (i as u8, n.to_string())).collect::<Vec<_>>();
    vec![
        ("wool", colours("wool")),
        ("stained clay", colours("terracotta")),
        ("stained glass", colours("stained glass")),
        ("stained glass pane", colours("stained glass pane")),
        ("carpet", colours("carpet")),
        ("banner", (0..16u8).map(|i| (i, format!("{} banner", COLOURS[15 - i as usize]))).collect()),
        // Dyes count the other way: 0 is the ink sac (black), 15 bone meal (white).
        ("ink sack", vec![(0, "ink sac".into()), (1, "red dye".into()), (2, "green dye".into()), (3, "cocoa beans".into()), (4, "lapis lazuli".into()), (5, "purple dye".into()), (6, "cyan dye".into()), (7, "light gray dye".into()), (8, "gray dye".into()), (9, "pink dye".into()), (10, "lime dye".into()), (11, "yellow dye".into()), (12, "light blue dye".into()), (13, "magenta dye".into()), (14, "orange dye".into()), (15, "bone meal".into())]),
        ("wood", woods("planks", 6)),
        ("log", woods("log", 4)),
        ("log 2", vec![(0, "acacia log".into()), (1, "dark oak log".into())]),
        ("leaves", woods("leaves", 4)),
        ("leaves 2", vec![(0, "acacia leaves".into()), (1, "dark oak leaves".into())]),
        ("sapling", woods("sapling", 6)),
        ("wood step", woods("slab", 6)),
        ("step", vec![(0, "smooth stone slab".into()), (1, "sandstone slab".into()), (3, "cobblestone slab".into()), (4, "brick slab".into()), (5, "stone brick slab".into()), (6, "nether brick slab".into()), (7, "quartz slab".into())]),
        ("stone", list(&["stone", "granite", "polished granite", "diorite", "polished diorite", "andesite", "polished andesite"])),
        ("dirt", list(&["dirt", "coarse dirt", "podzol"])),
        ("sand", list(&["sand", "red sand"])),
        ("sandstone", list(&["sandstone", "chiseled sandstone", "smooth sandstone"])),
        ("smooth brick", list(&["stone bricks", "mossy stone bricks", "cracked stone bricks", "chiseled stone bricks"])),
        ("quartz block", list(&["quartz block", "chiseled quartz block", "quartz pillar"])),
        ("prismarine", list(&["prismarine", "prismarine bricks", "dark prismarine"])),
        ("sponge", list(&["sponge", "wet sponge"])),
        ("red rose", list(&["poppy", "blue orchid", "allium", "azure bluet", "red tulip", "orange tulip", "white tulip", "pink tulip", "oxeye daisy"])),
        ("double plant", list(&["sunflower", "lilac", "tall grass", "large fern", "rose bush", "peony"])),
        ("long grass", list(&["dead bush", "short grass", "fern"])),
        ("skull item", list(&["skeleton skull", "wither skeleton skull", "zombie head", "player head", "creeper head"])),
        ("coal", list(&["coal", "charcoal"])),
        ("golden apple", list(&["golden apple", "enchanted golden apple"])),
        ("cobble wall", list(&["cobblestone wall", "mossy cobblestone wall"])),
        ("monster eggs", list(&["infested stone", "infested cobblestone", "infested stone bricks", "infested mossy stone bricks", "infested cracked stone bricks", "infested chiseled stone bricks"])),
        ("anvil", vec![(0, "anvil".into()), (1, "chipped anvil".into()), (2, "damaged anvil".into())]),
    ]
}

/// A variant's plain name for `material:data` (`wool:14` → `red wool`).
pub fn variant_label(material: &str) -> Option<String> {
    let (base, data) = material.trim().rsplit_once(':')?;
    let data: u8 = data.trim().parse().ok()?;
    let base = base.trim().to_ascii_lowercase().replace('_', " ");
    static MAP: OnceLock<Vec<(&'static str, Vec<(u8, String)>)>> = OnceLock::new();
    MAP.get_or_init(variants).iter().find(|(b, _)| *b == base).and_then(|(_, v)| v.iter().find(|(d, _)| *d == data)).map(|(_, l)| l.clone())
}

/// Every material, 1.8 names first, then newer ones from the jar.
pub fn materials() -> &'static [Material] {
    static ALL: OnceLock<Vec<Material>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut seen = HashSet::new();
        let mut out: Vec<Material> = Vec::new();
        let vars = variants();
        for n in BUKKIT_18.split_whitespace() {
            let name = n.replace('_', " ");
            if seen.insert(name.clone()) {
                out.push(Material { name: name.clone(), newer: false, label: None });
                // Its variants follow it, written as PGM reads them: `wool:14`.
                if let Some((_, list)) = vars.iter().find(|(b, _)| *b == name) {
                    let base = name.replace(' ', "_");
                    for (d, label) in list {
                        out.push(Material { name: format!("{base}:{d}"), newer: false, label: Some(label.clone()) });
                    }
                }
            }
        }
        for n in jar_items() {
            let name = n.replace('_', " ");
            // A newer name that's just a variant of an older one (`red wool`) is already listed as one.
            if seen.insert(name.clone()) && !out.iter().any(|m| m.label.as_deref() == Some(name.as_str())) {
                out.push(Material { name, newer: true, label: None });
            }
        }
        out
    })
}

/// Item ids in the newest Minecraft jar installed (from its item models).
fn jar_items() -> Vec<String> {
    let Some((path, _)) = crate::textures::newest_jar() else { return Vec::new() };
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let Ok(mut zip) = zip::ZipArchive::new(file) else { return Vec::new() };
    let has_items = zip.file_names().any(|n| n.starts_with("assets/minecraft/items/"));
    let mut out: Vec<String> = (0..zip.len())
        .filter_map(|i| {
            let f = zip.by_index(i).ok()?;
            // `items/` (1.21.4+) lists only real items; older jars only have
            // item models, which include helpers such as `generated`.
            let n = f.name().strip_prefix(if has_items { "assets/minecraft/items/" } else { "assets/minecraft/models/item/" })?.strip_suffix(".json")?.to_string();
            (!n.contains('/') && !n.starts_with("template") && !matches!(n.as_str(), "generated" | "handheld" | "handheld_rod" | "handheld_mace" | "air")).then_some(n)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Materials matching what's typed: names that start with it first.
pub fn search_materials(typed: &str, limit: usize) -> Vec<&'static Material> {
    let t = typed.trim().to_ascii_lowercase().replace('_', " ");
    let all = materials();
    if t.is_empty() {
        return all.iter().take(limit).collect();
    }
    // A variant is found by its plain name too: "red wool" finds `wool:14`.
    let text = |m: &Material| match &m.label {
        Some(l) => format!("{} {}", m.name.replace('_', " "), l),
        None => m.name.clone(),
    };
    let starts = |m: &Material| m.name.starts_with(&t) || m.label.as_deref().is_some_and(|l| l.starts_with(&t));
    let words = |m: &Material| text(m).split([' ', ':']).any(|w| w.starts_with(&t));
    let a = all.iter().filter(|m| starts(m));
    let b = all.iter().filter(|m| !starts(m) && words(m));
    let c = all.iter().filter(|m| !starts(m) && !words(m) && text(m).contains(&t));
    a.chain(b).chain(c).take(limit).collect()
}

/// Enchantments by their Minecraft names, with their highest level.
pub const ENCHANTMENTS: &[(&str, i64)] = &[
    ("protection", 4),
    ("fire_protection", 4),
    ("feather_falling", 4),
    ("blast_protection", 4),
    ("projectile_protection", 4),
    ("respiration", 3),
    ("aqua_affinity", 1),
    ("thorns", 3),
    ("depth_strider", 3),
    ("frost_walker", 2),
    ("soul_speed", 3),
    ("swift_sneak", 3),
    ("sharpness", 5),
    ("smite", 5),
    ("bane_of_arthropods", 5),
    ("knockback", 2),
    ("fire_aspect", 2),
    ("looting", 3),
    ("sweeping_edge", 3),
    ("efficiency", 5),
    ("silk_touch", 1),
    ("unbreaking", 3),
    ("fortune", 3),
    ("power", 5),
    ("punch", 2),
    ("flame", 1),
    ("infinity", 1),
    ("luck_of_the_sea", 3),
    ("lure", 3),
    ("loyalty", 3),
    ("impaling", 5),
    ("riptide", 3),
    ("channeling", 1),
    ("multishot", 1),
    ("quick_charge", 3),
    ("piercing", 4),
    ("density", 5),
    ("breach", 4),
    ("wind_burst", 3),
    ("mending", 1),
    ("binding_curse", 1),
    ("vanishing_curse", 1),
];


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn materials_cover_the_odd_ones() {
        let names: Vec<&str> = BUKKIT_18.split_whitespace().collect();
        for m in ["fence", "wood_button", "stone_plate", "redstone_wire", "iron_fence", "wood_sword", "redstone_comparator"] {
            assert!(names.contains(&m), "{m}");
        }
        let found: Vec<String> = search_materials("plate", 20).into_iter().map(|m| m.name.clone()).collect();
        assert!(found.contains(&"stone plate".to_string()) && found.contains(&"gold plate".to_string()), "{found:?}");
        assert_eq!(search_materials("iron sw", 3).first().map(|m| m.name.as_str()), Some("iron sword"));
        // Variants come by their plain names and are written with their data value.
        assert_eq!(search_materials("red wool", 3).first().map(|m| m.name.as_str()), Some("wool:14"));
        assert_eq!(variant_label("wool:14").as_deref(), Some("red wool"));
        assert_eq!(variant_label("ink_sack:15").as_deref(), Some("bone meal"));
        assert_eq!(search_materials("spruce pl", 3).first().map(|m| m.name.as_str()), Some("wood:1"));
    }
}

/// The block names (as X-ray lists them, `red_wool`) a PGM material stands
/// for: `wool:14` is red wool; `stained glass` with no data is every colour.
pub fn material_blocks(material: &str) -> Vec<String> {
    let snake = |s: &str| s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    if let Some(label) = variant_label(material) {
        return vec![snake(&label)];
    }
    let base = material.split(':').next().unwrap_or(material).trim().to_ascii_lowercase().replace('_', " ");
    static MAP: OnceLock<Vec<(&'static str, Vec<(u8, String)>)>> = OnceLock::new();
    if let Some((_, all)) = MAP.get_or_init(variants).iter().find(|(b, _)| *b == base) {
        return all.iter().map(|(_, l)| snake(l)).collect();
    }
    let id = crate::textures::modern_id(&base);
    // Beds come in every colour now; a 1.8 bed is any of them.
    if id.ends_with("_bed") {
        return COLOURS.iter().map(|c| format!("{}_bed", snake(c))).collect();
    }
    vec![id]
}

/// A dye colour as PGM writes it (`light blue`, `silver`) in block-name form.
fn dye(color: &str) -> String {
    match color.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "silver" => "light_gray".into(),
        c => c.to_string(),
    }
}

/// The blocks a map's objectives are made of: its wools, what its monuments
/// and cores are built from, and its flags' banners. X-ray's "Objectives
/// only" shows just these.
pub fn objective_blocks(doc: &pgm_xml::Document) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    // An attribute set on the element or on its module (`<destroyables materials=…>`).
    let inherited = |el: pgm_xml::NodeId, attr: &str| std::iter::once(el).chain(doc.ancestors(el)).find_map(|e| doc.attr_value(e, attr).map(|v| v.into_owned()));
    for el in doc.elements() {
        match doc.name(el) {
            Some("wool") => {
                if let Some(c) = doc.attr_value(el, "color") {
                    out.insert(format!("{}_wool", dye(&c)));
                }
            }
            Some("destroyable") => {
                for m in inherited(el, "materials").unwrap_or_default().split([';', ',']).filter(|m| !m.trim().is_empty()) {
                    out.extend(material_blocks(m));
                }
            }
            // Cores are obsidian unless they say otherwise.
            Some("core") => out.extend(material_blocks(&inherited(el, "material").unwrap_or_else(|| "obsidian".into()))),
            Some("flag") => {
                if let Some(c) = inherited(el, "color") {
                    out.insert(format!("{}_banner", dye(&c)));
                    out.insert(format!("{}_wall_banner", dye(&c)));
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod objective_tests {
    use super::*;

    #[test]
    fn objectives_name_their_blocks() {
        assert_eq!(material_blocks("wool:14"), ["red_wool"]);
        assert_eq!(material_blocks("ender stone"), ["end_stone"]);
        assert_eq!(material_blocks("gold block"), ["gold_block"]);
        assert_eq!(material_blocks("stained glass").len(), 16);
        assert!(material_blocks("bed_block").contains(&"red_bed".to_string()));
        let doc = pgm_xml::Document::parse("<map><wools><wool color=\"light blue\"/><wool color=\"silver\"/></wools><destroyables materials=\"emerald block\"><destroyable/></destroyables><cores><core/></cores><flags><flag color=\"red\"/></flags></map>");
        let got: Vec<_> = objective_blocks(&doc).into_iter().collect();
        assert_eq!(got, ["emerald_block", "light_blue_wool", "light_gray_wool", "obsidian", "red_banner", "red_wall_banner"]);
    }

    #[test]
    fn hills_show_their_displays() {
        let doc = pgm_xml::Document::parse("<map><regions><cuboid id=\"a-progress\" min=\"0,0,0\" max=\"4,1,4\"/><union id=\"a-captured\"><cuboid min=\"10,0,0\" max=\"12,1,2\"/><cylinder base=\"20,0,0\" radius=\"2\" height=\"1\"/></union></regions><control-points><control-point id=\"a\" capture=\"x\" progress=\"a-progress\" captured=\"a-captured\"/></control-points></map>");
        assert_eq!(hill_display_shapes(&doc).len(), 3);
        assert!(colour_affected("red_wool") && colour_affected("lime_stained_glass_pane") && !colour_affected("terracotta") && !colour_affected("red_glazed_terracotta"));
    }
}

/// Blocks PGM recolours to show who holds a hill (its default `visual-materials`):
/// wool, carpet, terracotta, stained glass and panes, concrete, banners.
pub fn colour_affected(block: &str) -> bool {
    ["_wool", "_carpet", "_terracotta", "_stained_glass", "_stained_glass_pane", "_concrete", "_concrete_powder", "_banner", "_wall_banner"].iter().any(|s| block.ends_with(s)) && !block.contains("glazed")
}

/// The regions where hills and control points show their progress and owner
/// (`progress=`, `captured=`, or `<progress>`/`<captured>` inside them).
pub fn hill_display_shapes(doc: &pgm_xml::Document) -> Vec<pgm_xml::model::Shape> {
    use pgm_xml::pgm::{FeatureIndex, Namespace};
    let index = FeatureIndex::build(doc);
    let shapes = pgm_xml::model::shapes(doc);
    let within = |el: pgm_xml::NodeId| {
        let r = doc.node(el).range.clone();
        shapes.iter().filter(move |s| {
            let q = &doc.node(s.element).range;
            q.start >= r.start && q.end <= r.end
        })
    };
    let mut out = Vec::new();
    for el in doc.elements().filter(|&e| matches!(doc.name(e), Some("control-point" | "hill"))) {
        for attr in ["progress", "captured"] {
            if let Some(id) = doc.attr_value(el, attr) {
                if let Some(d) = index.definitions.iter().find(|d| d.ns == Namespace::Region && d.id == id.trim()) {
                    out.extend(within(d.element).map(|s| s.shape));
                }
            }
        }
        for c in doc.child_elements(el).filter(|&c| matches!(doc.name(c), Some("progress" | "captured"))) {
            out.extend(within(c).map(|s| s.shape));
        }
    }
    out
}
