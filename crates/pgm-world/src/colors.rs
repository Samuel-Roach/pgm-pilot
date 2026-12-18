//! Approximate top-down colours for blocks, by name.
//!
//! Names are modern ids without `minecraft:` (`red_wool`, `oak_log`) or
//! 1.8 display keys (`wool:red`, `log`). A first draft: good enough to read
//! a PGM map from above, not a texture-accurate palette.

const DYES: [(&str, [u8; 3]); 17] = [
    ("light_blue", [58, 175, 217]),
    ("light_gray", [142, 142, 134]),
    ("silver", [142, 142, 134]),
    ("white", [233, 236, 236]),
    ("orange", [240, 118, 19]),
    ("magenta", [189, 68, 179]),
    ("yellow", [248, 197, 39]),
    ("lime", [112, 185, 25]),
    ("pink", [237, 141, 172]),
    ("gray", [62, 68, 71]),
    ("cyan", [21, 137, 145]),
    ("purple", [121, 42, 172]),
    ("blue", [53, 57, 157]),
    ("brown", [114, 71, 40]),
    ("green", [84, 109, 27]),
    ("red", [161, 39, 34]),
    ("black", [20, 21, 25]),
];

/// Ordered: the first keyword found in the name wins, so specific names come first.
const KEYWORDS: &[(&str, [u8; 3])] = &[
    ("grass_path", [148, 122, 65]),
    ("dirt_path", [148, 122, 65]),
    ("grass_block", [95, 159, 53]),
    ("tallgrass", [95, 159, 53]),
    ("tall_grass", [95, 159, 53]),
    ("grass", [95, 159, 53]),
    ("mycelium", [111, 99, 105]),
    ("podzol", [91, 63, 24]),
    ("farmland", [120, 80, 45]),
    ("dirt", [134, 96, 67]),
    ("snow", [240, 251, 251]),
    ("ice", [145, 183, 253]),
    ("water", [52, 92, 196]),
    ("lava", [207, 92, 20]),
    ("red_sand", [190, 102, 33]),
    ("sandstone", [216, 203, 155]),
    ("sand", [219, 207, 163]),
    ("gravel", [131, 127, 126]),
    ("clay", [160, 166, 179]),
    ("leaves", [60, 110, 40]),
    ("vine", [60, 110, 40]),
    ("lily", [32, 128, 48]),
    ("cactus", [85, 127, 43]),
    ("pumpkin", [198, 118, 24]),
    ("melon", [111, 145, 30]),
    ("hay", [166, 136, 38]),
    ("bookshelf", [110, 85, 50]),
    ("crafting", [120, 90, 55]),
    ("dark_oak", [66, 43, 20]),
    ("spruce", [114, 84, 48]),
    ("birch", [196, 179, 123]),
    ("jungle", [160, 115, 80]),
    ("acacia", [168, 90, 50]),
    ("mangrove", [117, 54, 48]),
    ("cherry", [226, 178, 172]),
    ("bamboo", [193, 173, 80]),
    ("crimson", [101, 48, 70]),
    ("warped", [43, 104, 99]),
    ("log", [109, 85, 50]),
    ("wood", [162, 130, 78]),
    ("planks", [162, 130, 78]),
    ("fence", [162, 130, 78]),
    ("door", [150, 120, 75]),
    ("chest", [150, 110, 50]),
    ("netherrack", [111, 54, 52]),
    ("nether_brick", [44, 21, 26]),
    ("soul", [81, 62, 50]),
    ("glowstone", [171, 131, 84]),
    ("quartz", [235, 229, 222]),
    ("end_stone", [219, 222, 158]),
    ("purpur", [169, 125, 169]),
    ("obsidian", [20, 18, 30]),
    ("bedrock", [85, 85, 85]),
    ("prismarine", [99, 156, 151]),
    ("sea_lantern", [172, 199, 190]),
    ("emerald", [42, 203, 87]),
    ("diamond", [98, 219, 214]),
    ("gold", [246, 208, 61]),
    ("iron", [220, 220, 220]),
    ("lapis", [30, 67, 140]),
    ("redstone", [170, 20, 10]),
    ("coal", [40, 40, 40]),
    ("brick", [150, 97, 83]),
    ("terracotta", [152, 94, 67]),
    ("hardened_clay", [152, 94, 67]),
    ("mossy", [100, 120, 90]),
    ("cobble", [122, 122, 122]),
    ("andesite", [136, 136, 136]),
    ("diorite", [188, 188, 188]),
    ("granite", [149, 103, 85]),
    ("deepslate", [80, 80, 82]),
    ("tuff", [108, 109, 102]),
    ("blackstone", [42, 36, 41]),
    ("basalt", [80, 81, 86]),
    ("stone", [125, 125, 125]),
    ("glass", [175, 213, 219]),
    ("slab", [160, 160, 160]),
    ("stairs", [150, 150, 150]),
    ("rail", [140, 120, 100]),
    ("torch", [255, 200, 90]),
    ("flower", [200, 60, 60]),
    ("rose", [200, 30, 30]),
    ("dandelion", [240, 220, 30]),
    ("mushroom", [150, 110, 90]),
    ("sapling", [70, 120, 40]),
    ("fern", [70, 120, 40]),
    ("bush", [110, 90, 40]),
];

fn darker(c: [u8; 3], f: f32) -> [u8; 3] {
    [(c[0] as f32 * f) as u8, (c[1] as f32 * f) as u8, (c[2] as f32 * f) as u8]
}

/// The colour of a block seen from above.
pub fn block_color(name: &str) -> [u8; 3] {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    // Dyed blocks: wool, glass, clay/terracotta, concrete, carpet.
    let dyeable = ["wool", "glass", "clay", "terracotta", "concrete", "carpet", "banner", "bed", "shulker"];
    if dyeable.iter().any(|d| name.contains(d)) {
        if let Some((_, c)) = DYES.iter().find(|(d, _)| name.contains(d)) {
            let is_clay = name.contains("terracotta") || name.contains("hardened_clay");
            return if is_clay { darker(*c, 0.72) } else { *c };
        }
    }
    KEYWORDS.iter().find(|(k, _)| name.contains(k)).map_or([150, 150, 150], |(_, c)| *c)
}

/// Blocks the top-down view looks through.
pub fn is_see_through(name: &str) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(name, "air" | "cave_air" | "void_air" | "barrier" | "light" | "structure_void")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dyes_and_keywords() {
        assert_eq!(block_color("minecraft:red_wool"), [161, 39, 34]);
        assert_eq!(block_color("wool:red"), [161, 39, 34]);
        assert_eq!(block_color("wool:light_blue"), [58, 175, 217]);
        assert_eq!(block_color("minecraft:grass_block"), [95, 159, 53]);
        assert_eq!(block_color("stone"), [125, 125, 125]);
        assert_eq!(block_color("minecraft:sandstone_stairs"), [216, 203, 155]);
    }
}
