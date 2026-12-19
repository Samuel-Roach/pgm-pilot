//! Our own decoder for pre-1.13 chunks (numeric block ids), used for 1.8 maps.
//!
//! `fastanvil` 0.32 can read these chunks, but its id-to-name table panics on
//! common 1.8 blocks (sideways logs, top-half slabs), and its `Block` type
//! cannot be built outside the crate to work around that. So we decode the
//! raw section arrays ourselves and keep `fastanvil` for the region container
//! and for 1.13+ chunks.

use fastnbt::ByteArray;
use serde::Deserialize;

/// A block as stored before 1.13: an id (0–4095) and a 4-bit data value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LegacyBlock {
    pub id: u16,
    pub data: u8,
}

impl LegacyBlock {
    pub fn is_air(self) -> bool {
        self.id == 0
    }

    /// The pre-1.13 block name, for example `wool` or `log2`.
    pub fn name(self) -> &'static str {
        LEGACY_NAMES.get(self.id as usize).copied().unwrap_or("unknown")
    }

    /// The block's name since 1.13, with its variant: `spruce_planks`, `red_wool`,
    /// `stone_brick_slab_top`. Used to find its textures in a modern jar.
    pub fn modern_name(self) -> String {
        const WOOD: [&str; 6] = ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak"];
        let d = self.data as usize;
        let dye = DYE[d & 15];
        let pick = |list: &[&str], i: usize| list.get(i).or(list.first()).copied().unwrap_or("stone").to_string();
        let half = if d & 8 != 0 { "top" } else { "bottom" };
        match self.id {
            1 => pick(&["stone", "granite", "polished_granite", "diorite", "polished_diorite", "andesite", "polished_andesite"], d),
            2 => "grass_block".into(),
            3 => pick(&["dirt", "coarse_dirt", "podzol"], d),
            5 => format!("{}_planks", WOOD[(d & 7).min(5)]),
            6 => format!("{}_sapling", WOOD[(d & 7).min(5)]),
            8 | 9 => "water".into(),
            10 | 11 => "lava".into(),
            12 => pick(&["sand", "red_sand"], d),
            17 => format!("{}_log", WOOD[d & 3]),
            162 => format!("{}_log", WOOD[4 + (d & 1)]),
            18 => format!("{}_leaves", WOOD[d & 3]),
            161 => format!("{}_leaves", WOOD[4 + (d & 1)]),
            24 => pick(&["sandstone", "chiseled_sandstone", "cut_sandstone"], d),
            179 => pick(&["red_sandstone", "chiseled_red_sandstone", "cut_red_sandstone"], d),
            31 => pick(&["dead_bush", "short_grass", "fern"], d),
            35 => format!("{dye}_wool"),
            95 => format!("{dye}_stained_glass"),
            159 => format!("{dye}_terracotta"),
            160 => format!("{dye}_stained_glass_pane"),
            171 => format!("{dye}_carpet"),
            43 => pick(&["smooth_stone", "sandstone", "oak_planks", "cobblestone", "bricks", "stone_bricks", "nether_bricks", "quartz_block"], d & 7),
            44 => format!("{}_{half}", pick(&["smooth_stone_slab", "sandstone_slab", "petrified_oak_slab", "cobblestone_slab", "brick_slab", "stone_brick_slab", "nether_brick_slab", "quartz_slab"], d & 7)),
            125 => format!("{}_planks", WOOD[(d & 7).min(5)]),
            126 => format!("{}_slab_{half}", WOOD[(d & 7).min(5)]),
            181 => "red_sandstone".into(),
            182 => format!("red_sandstone_slab_{half}"),
            45 => "bricks".into(),
            53 => "oak_stairs".into(),
            67 => "cobblestone_stairs".into(),
            78 => "snow".into(),
            80 => "snow_block".into(),
            85 => "oak_fence".into(),
            91 => "jack_o_lantern".into(),
            97 => pick(&["stone", "cobblestone", "stone_bricks", "mossy_stone_bricks", "cracked_stone_bricks", "chiseled_stone_bricks"], d),
            98 => pick(&["stone_bricks", "mossy_stone_bricks", "cracked_stone_bricks", "chiseled_stone_bricks"], d),
            103 => "melon".into(),
            112 => "nether_bricks".into(),
            155 => pick(&["quartz_block", "chiseled_quartz_block", "quartz_pillar"], d.min(2)),
            165 => "slime_block".into(),
            168 => pick(&["prismarine", "prismarine_bricks", "dark_prismarine"], d),
            172 => "terracotta".into(),
            134 => "spruce_stairs".into(),
            135 => "birch_stairs".into(),
            136 => "jungle_stairs".into(),
            163 => "acacia_stairs".into(),
            164 => "dark_oak_stairs".into(),
            188 => "spruce_fence".into(),
            189 => "birch_fence".into(),
            190 => "jungle_fence".into(),
            191 => "dark_oak_fence".into(),
            192 => "acacia_fence".into(),
            // Torches on a wall are their own block in modern versions.
            50 if (1..=4).contains(&d) => "wall_torch".into(),
            76 if (1..=4).contains(&d) => "redstone_wall_torch".into(),
            // Which kind of head is kept with the block entity; skeleton is the default.
            144 if d == 1 => "skeleton_skull".into(),
            144 => "skeleton_wall_skull".into(),
            37 => "dandelion".into(),
            38 => pick(&["poppy", "blue_orchid", "allium", "azure_bluet", "red_tulip", "orange_tulip", "white_tulip", "pink_tulip", "oxeye_daisy"], d),
            175 => pick(&["sunflower", "lilac", "tall_grass", "large_fern", "rose_bush", "peony"], d & 7),
            _ => match self.name() {
                "brick_block" => "bricks".into(),
                "lit_pumpkin" => "jack_o_lantern".into(),
                "melon_block" => "melon".into(),
                "quartz_ore" => "nether_quartz_ore".into(),
                "mob_spawner" => "spawner".into(),
                "web" => "cobweb".into(),
                "reeds" => "sugar_cane".into(),
                "noteblock" => "note_block".into(),
                "stonebrick" => "stone_bricks".into(),
                "lit_furnace" => "furnace".into(),
                "lit_redstone_ore" => "redstone_ore".into(),
                "waterlily" => "lily_pad".into(),
                "deadbush" => "dead_bush".into(),
                "trapdoor" => "oak_trapdoor".into(),
                "wooden_button" => "oak_button".into(),
                "wooden_door" => "oak_door".into(),
                "fence_gate" => "oak_fence_gate".into(),
                "wooden_pressure_plate" => "oak_pressure_plate".into(),
                "stone_stairs" => "cobblestone_stairs".into(),
                "unlit_redstone_torch" => "redstone_torch".into(),
                "snow_layer" => "snow".into(),
                "golden_rail" => "powered_rail".into(),
                "standing_sign" => "oak_sign".into(),
                "wall_sign" => "oak_wall_sign".into(),
                "standing_banner" => "white_banner".into(),
                "wall_banner" => "white_wall_banner".into(),
                "nether_brick" => "nether_bricks".into(),
                "nether_brick_fence" => "nether_brick_fence".into(),
                "monster_egg" => "infested_stone".into(),
                "brown_mushroom_block" => "brown_mushroom_block".into(),
                "hardened_clay" => "terracotta".into(),
                "stained_hardened_clay" => "terracotta".into(),
                "slime" => "slime_block".into(),
                "carpet" => "white_carpet".into(),
                n => n.to_string(),
            },
        }
    }

    /// The modern block state that the data value holds, as sorted
    /// `key=value` pairs: facing, rotation, stair halves and log axes.
    pub fn modern_props(self) -> String {
        let d = self.data;
        // Ladders, wall signs, chests, furnaces and wall heads: 2 north, 3 south, 4 west, 5 east.
        let facing5 = |d: u8| match d & 7 {
            3 => "south",
            4 => "west",
            5 => "east",
            _ => "north",
        };
        match self.id {
            63 | 176 => format!("rotation={}", d & 15),
            65 | 68 | 177 | 54 | 146 | 130 | 61 | 62 | 23 | 158 => format!("facing={}", facing5(d)),
            144 if d != 1 => format!("facing={}", facing5(d)),
            50 | 76 if (1..=4).contains(&d) => format!("facing={}", ["east", "west", "south", "north"][d as usize - 1]),
            53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 | 163 | 164 | 180 => {
                format!("facing={},half={}", ["east", "west", "south", "north"][(d & 3) as usize], if d & 4 != 0 { "top" } else { "bottom" })
            }
            17 | 162 => format!("axis={}", ["y", "x", "z", "y"][(d >> 2 & 3) as usize]),
            _ => String::new(),
        }
    }

    /// A readable key that keeps the colour for dyed blocks, for example `wool:red`.
    pub fn display_key(self) -> String {
        match self.id {
            35 | 95 | 159 | 160 | 171 => format!("{}:{}", self.name(), DYE[(self.data & 15) as usize]),
            _ => self.name().to_string(),
        }
    }
}

const DYE: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple",
    "blue", "brown", "green", "red", "black",
];

/// Block names in 1.8, indexed by numeric id (0–197).
pub const LEGACY_NAMES: [&str; 198] = [
    "air", "stone", "grass", "dirt", "cobblestone", "planks", "sapling", "bedrock", "flowing_water", "water",
    "flowing_lava", "lava", "sand", "gravel", "gold_ore", "iron_ore", "coal_ore", "log", "leaves", "sponge",
    "glass", "lapis_ore", "lapis_block", "dispenser", "sandstone", "noteblock", "bed", "golden_rail",
    "detector_rail", "sticky_piston", "web", "tallgrass", "deadbush", "piston", "piston_head", "wool",
    "piston_extension", "yellow_flower", "red_flower", "brown_mushroom", "red_mushroom", "gold_block",
    "iron_block", "double_stone_slab", "stone_slab", "brick_block", "tnt", "bookshelf", "mossy_cobblestone",
    "obsidian", "torch", "fire", "mob_spawner", "oak_stairs", "chest", "redstone_wire", "diamond_ore",
    "diamond_block", "crafting_table", "wheat", "farmland", "furnace", "lit_furnace", "standing_sign",
    "wooden_door", "ladder", "rail", "stone_stairs", "wall_sign", "lever", "stone_pressure_plate", "iron_door",
    "wooden_pressure_plate", "redstone_ore", "lit_redstone_ore", "unlit_redstone_torch", "redstone_torch",
    "stone_button", "snow_layer", "ice", "snow", "cactus", "clay", "reeds", "jukebox", "fence", "pumpkin",
    "netherrack", "soul_sand", "glowstone", "portal", "lit_pumpkin", "cake", "unpowered_repeater",
    "powered_repeater", "stained_glass", "trapdoor", "monster_egg", "stonebrick", "brown_mushroom_block",
    "red_mushroom_block", "iron_bars", "glass_pane", "melon_block", "pumpkin_stem", "melon_stem", "vine",
    "fence_gate", "brick_stairs", "stone_brick_stairs", "mycelium", "waterlily", "nether_brick",
    "nether_brick_fence", "nether_brick_stairs", "nether_wart", "enchanting_table", "brewing_stand", "cauldron",
    "end_portal", "end_portal_frame", "end_stone", "dragon_egg", "redstone_lamp", "lit_redstone_lamp",
    "double_wooden_slab", "wooden_slab", "cocoa", "sandstone_stairs", "emerald_ore", "ender_chest",
    "tripwire_hook", "tripwire", "emerald_block", "spruce_stairs", "birch_stairs", "jungle_stairs",
    "command_block", "beacon", "cobblestone_wall", "flower_pot", "carrots", "potatoes", "wooden_button", "skull",
    "anvil", "trapped_chest", "light_weighted_pressure_plate", "heavy_weighted_pressure_plate",
    "unpowered_comparator", "powered_comparator", "daylight_detector", "redstone_block", "quartz_ore", "hopper",
    "quartz_block", "quartz_stairs", "activator_rail", "dropper", "stained_hardened_clay", "stained_glass_pane",
    "leaves2", "log2", "acacia_stairs", "dark_oak_stairs", "slime", "barrier", "iron_trapdoor", "prismarine",
    "sea_lantern", "hay_block", "carpet", "hardened_clay", "coal_block", "packed_ice", "double_plant",
    "standing_banner", "wall_banner", "daylight_detector_inverted", "red_sandstone", "red_sandstone_stairs",
    "double_stone_slab2", "stone_slab2", "spruce_fence_gate", "birch_fence_gate", "jungle_fence_gate",
    "dark_oak_fence_gate", "acacia_fence_gate", "spruce_fence", "birch_fence", "jungle_fence", "dark_oak_fence",
    "acacia_fence", "spruce_door", "birch_door", "jungle_door", "acacia_door", "dark_oak_door",
];

#[derive(Deserialize)]
struct Root {
    #[serde(rename = "DataVersion")]
    data_version: Option<i32>,
    #[serde(rename = "Level")]
    level: Level,
}

#[derive(Deserialize)]
struct Level {
    #[serde(rename = "xPos")]
    x_pos: i32,
    #[serde(rename = "zPos")]
    z_pos: i32,
    #[serde(rename = "Sections", default)]
    sections: Vec<RawSection>,
    #[serde(rename = "TileEntities", default)]
    tile_entities: Vec<LegacyTile>,
}

/// The parts of a 1.8 block entity that change how its block looks.
#[derive(Deserialize, Clone, Debug)]
pub struct LegacyTile {
    #[serde(default)]
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// A banner's colour, as a dye number (0 black … 15 white).
    #[serde(rename = "Base")]
    pub base: Option<i32>,
    /// 0 skeleton, 1 wither skeleton, 2 zombie, 3 player, 4 creeper, 5 dragon.
    #[serde(rename = "SkullType")]
    pub skull_type: Option<i8>,
    /// A head's turn on the floor, 0–15.
    #[serde(rename = "Rot")]
    pub rot: Option<i8>,
}

impl LegacyTile {
    /// The modern block this entity's block becomes: its name, and the
    /// state to add, given the block's current modern name.
    pub fn refine(&self, name: &str) -> Option<(String, Option<String>)> {
        if name.ends_with("_banner") {
            let base = self.base?.clamp(0, 15) as usize;
            let wall = if name.contains("_wall_") { "_wall" } else { "" };
            return Some((format!("{}{wall}_banner", DYE[15 - base]), None));
        }
        if name.ends_with("_skull") || name.ends_with("_head") {
            let kind = ["skeleton_skull", "wither_skeleton_skull", "zombie_head", "player_head", "creeper_head", "dragon_head"].get(self.skull_type.unwrap_or(0).max(0) as usize)?;
            if name.contains("_wall_") {
                return Some((kind.replace("_skull", "_wall_skull").replace("_head", "_wall_head"), None));
            }
            return Some((kind.to_string(), self.rot.map(|r| format!("rotation={}", r & 15))));
        }
        None
    }
}

#[derive(Deserialize)]
struct RawSection {
    #[serde(rename = "Y")]
    y: i8,
    #[serde(rename = "Blocks")]
    blocks: ByteArray,
    #[serde(rename = "Add")]
    add: Option<ByteArray>,
    #[serde(rename = "Data")]
    data: ByteArray,
}

/// A decoded 16×16×16 section.
pub struct LegacySection {
    pub y: i8,
    ids: Vec<u16>,
    data: Vec<u8>,
}

impl LegacySection {
    /// `x`, `y`, `z` are 0–15 inside the section.
    pub fn block(&self, x: usize, y: usize, z: usize) -> LegacyBlock {
        let i = (y << 8) | (z << 4) | x;
        LegacyBlock { id: self.ids[i], data: self.data[i] }
    }
}

/// A decoded pre-1.13 chunk.
pub struct LegacyChunk {
    pub cx: i32,
    pub cz: i32,
    pub data_version: Option<i32>,
    pub sections: Vec<LegacySection>,
    pub tiles: Vec<LegacyTile>,
}

fn nibble(arr: &[i8], i: usize) -> u8 {
    let byte = arr[i >> 1] as u8;
    if i & 1 == 0 { byte & 0x0f } else { byte >> 4 }
}

impl LegacyChunk {
    /// Decodes an uncompressed chunk NBT blob. Returns `None` when it is not a
    /// pre-1.13 chunk (no `Blocks` arrays), so the caller can try the newer formats.
    pub fn from_bytes(bytes: &[u8]) -> Option<Result<Self, String>> {
        let root: Root = fastnbt::from_bytes(bytes).ok()?;
        if root.data_version.is_some_and(|dv| dv >= 1519) {
            return None;
        }
        let mut sections = Vec::with_capacity(root.level.sections.len());
        for s in root.level.sections {
            if s.blocks.len() != 4096 || s.data.len() != 2048 {
                return Some(Err(format!(
                    "section {} has {} block bytes and {} data bytes, expected 4096 and 2048",
                    s.y,
                    s.blocks.len(),
                    s.data.len()
                )));
            }
            let mut ids = Vec::with_capacity(4096);
            let mut data = Vec::with_capacity(4096);
            for i in 0..4096 {
                let high = s.add.as_ref().map_or(0, |a| nibble(a, i) as u16);
                ids.push((high << 8) | s.blocks[i] as u8 as u16);
                data.push(nibble(&s.data, i));
            }
            sections.push(LegacySection { y: s.y, ids, data });
        }
        Some(Ok(LegacyChunk { cx: root.level.x_pos, cz: root.level.z_pos, data_version: root.data_version, sections, tiles: root.level.tile_entities }))
    }

    /// Every block that is not air, with its block-space Y.
    pub fn for_each_block(&self, mut f: impl FnMut(usize, i32, usize, LegacyBlock)) {
        for s in &self.sections {
            for y in 0..16 {
                for z in 0..16 {
                    for x in 0..16 {
                        let b = s.block(x, y, z);
                        if !b.is_air() {
                            f(x, s.y as i32 * 16 + y as i32, z, b);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nibbles_low_then_high() {
        let arr = [0x21u8 as i8];
        assert_eq!(nibble(&arr, 0), 1);
        assert_eq!(nibble(&arr, 1), 2);
    }

    #[test]
    fn names_and_colours() {
        assert_eq!(LegacyBlock { id: 17, data: 4 }.name(), "log");
        assert_eq!(LegacyBlock { id: 35, data: 14 }.display_key(), "wool:red");
        assert_eq!(LegacyBlock { id: 35, data: 3 }.modern_name(), "light_blue_wool");
        assert_eq!(LegacyBlock { id: 5, data: 1 }.modern_name(), "spruce_planks");
        assert_eq!(LegacyBlock { id: 17, data: 6 }.modern_name(), "birch_log");
        assert_eq!(LegacyBlock { id: 44, data: 13 }.modern_name(), "stone_brick_slab_top");
        assert_eq!(LegacyBlock { id: 2, data: 0 }.modern_name(), "grass_block");
        assert_eq!(LegacyBlock { id: 197, data: 0 }.name(), "dark_oak_door");
        assert_eq!(LegacyBlock { id: 300, data: 0 }.name(), "unknown");
    }
}
