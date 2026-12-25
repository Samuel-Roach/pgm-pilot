//! Every block of a world, for the 3D view: 16×16×16 sections of palette
//! indices per chunk, with empty sections left out.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result, bail};
use fastanvil::{Block, Chunk as _, JavaChunk, Region};

use crate::colors::block_color;
use crate::{Dimension, find_region_dir, legacy, parse_region_name};

/// How a block is drawn in 3D.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderKind {
    /// Air, barriers, structure voids: nothing to draw.
    Invisible,
    /// Plants, torches, rails, signs and similar: small, skipped for now.
    Thin,
    /// A full cube that hides the faces of its neighbours.
    Opaque,
    /// Drawn as a cube, but its neighbours still draw their faces (glass,
    /// leaves, slabs, stairs, fences).
    SeeThrough,
    /// Water and lava: faces only against other kinds.
    Liquid,
}

/// How a block (modern name, no `minecraft:`) is drawn.
pub fn render_kind(name: &str) -> RenderKind {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    if matches!(n, "air" | "cave_air" | "void_air" | "barrier" | "structure_void" | "light" | "moving_piston" | "piston_extension") {
        return RenderKind::Invisible;
    }
    if (n.contains("water") || n.contains("lava") || n == "bubble_column") && !n.contains("lily") {
        return RenderKind::Liquid;
    }
    const THIN: &[&str] = &[
        "torch", "sapling", "tallgrass", "short_grass", "tall_grass", "fern", "dead_bush", "deadbush", "rail", "redstone_wire",
        "button", "lever", "sign", "pressure_plate", "tripwire", "carpet", "ladder", "vine", "lily", "wheat", "carrots",
        "potatoes", "beetroot", "nether_wart", "reeds", "sugar_cane", "web", "fire", "banner", "skull", "head", "flower",
        "poppy", "dandelion", "tulip", "orchid", "allium", "bluet", "oxeye", "cornflower", "seagrass", "kelp", "repeater",
        "comparator", "stem", "end_rod", "string", "bush", "sprouts", "roots", "frogspawn", "candle", "glow_lichen",
        "scaffolding", "chain", "lantern", "pointed_dripstone", "amethyst_bud", "cluster", "spore", "pickle", "petals",
        "moss_carpet", "hanging", "cobweb", "portal", "daylight", "snow_layer",
    ];
    // Mushroom blocks and coral blocks are full cubes; the small ones are thin.
    let is_block = n.ends_with("_block") || n.ends_with("_stem") && n.contains("mushroom");
    if n == "snow" || n.contains("mushroom") && !is_block || n.contains("coral") && !is_block || n == "grass" {
        return RenderKind::Thin;
    }
    let full = ["sea_lantern", "jack_o_lantern", "crimson_stem", "warped_stem", "portal_frame", "redstone_block"];
    // Panes and bars form walls, so a see-through cube reads better than nothing.
    if n.contains("pane") || n.contains("iron_bars") {
        return RenderKind::SeeThrough;
    }
    if THIN.iter().any(|k| n.contains(k)) && !is_block && !full.iter().any(|f| n.contains(f)) {
        return RenderKind::Thin;
    }
    const SEE_THROUGH: &[&str] = &[
        "glass", "leaves", "ice", "slab", "stairs", "step", "fence", "wall", "door", "gate", "cactus", "chest", "enchant",
        "bed", "beacon", "hopper", "anvil", "cauldron", "brewing", "piston_head", "slime", "honey", "cake", "farmland",
        "path", "stonecutter", "grindstone", "bell", "lectern", "campfire", "conduit", "spawner",
    ];
    if SEE_THROUGH.iter().any(|k| n.contains(k)) && n != "packed_ice" && n != "blue_ice" && !n.ends_with("_block") {
        return RenderKind::SeeThrough;
    }
    RenderKind::Opaque
}

/// One 16-block-tall slice of a chunk: palette indices, `y << 8 | z << 4 | x`; 0 is air.
pub type Section = Box<[u16; 4096]>;

/// The blocks of one chunk, by section (index 0 is the world's lowest section).
#[derive(Default)]
pub struct VoxelChunk {
    pub sections: Vec<Option<Section>>,
}

/// Every block of the world.
#[derive(Default)]
pub struct Voxels {
    pub dimension: Dimension,
    /// Y of the bottom of section 0 (a multiple of 16).
    pub min_y: i32,
    /// Sections per chunk.
    pub section_count: usize,
    pub chunks: BTreeMap<(i32, i32), VoxelChunk>,
    /// Palette: index 0 is air.
    pub names: Vec<String>,
    /// Each palette entry's block state, "facing=north,half=top" (sorted),
    /// from modern worlds; empty for 1.8 worlds, where it's worked out from neighbours.
    pub props: Vec<String>,
    pub colors: Vec<[u8; 3]>,
    pub kinds: Vec<RenderKind>,
    pub failures: Vec<(i32, i32, String)>,
}

impl Voxels {
    pub fn max_y(&self) -> i32 {
        self.min_y + self.section_count as i32 * 16
    }

    /// The palette index at a block position; 0 (air) outside stored chunks.
    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < self.min_y || y >= self.max_y() {
            return 0;
        }
        let Some(chunk) = self.chunks.get(&(x >> 4, z >> 4)) else { return 0 };
        self.get_in(chunk, x & 15, y, z & 15)
    }

    /// Like [`get`](Self::get) inside a known chunk; `lx`, `lz` are 0–15.
    #[inline]
    pub fn get_in(&self, chunk: &VoxelChunk, lx: i32, y: i32, lz: i32) -> u16 {
        let sy = (y - self.min_y) >> 4;
        if sy < 0 {
            return 0;
        }
        match chunk.sections.get(sy as usize) {
            Some(Some(s)) => s[(((y - self.min_y) & 15) as usize) << 8 | (lz as usize) << 4 | lx as usize],
            _ => 0,
        }
    }

    /// How many of each palette entry the world holds (index 0, air, is left at 0).
    pub fn block_counts(&self) -> Vec<u64> {
        let mut counts = vec![0u64; self.names.len()];
        for chunk in self.chunks.values() {
            for section in chunk.sections.iter().flatten() {
                for &b in section.iter() {
                    if let Some(c) = counts.get_mut(b as usize) {
                        *c += 1;
                    }
                }
            }
        }
        if let Some(air) = counts.first_mut() {
            *air = 0;
        }
        counts
    }

    pub fn kind(&self, block: u16) -> RenderKind {
        self.kinds[block as usize]
    }

    /// Block bounds (min x, min z, max x, max z), exclusive max.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let mut keys = self.chunks.keys();
        let &(x0, z0) = keys.next()?;
        let (a, b, c, d) = self.chunks.keys().fold((x0, z0, x0, z0), |(a, b, c, d), &(x, z)| (a.min(x), b.min(z), c.max(x), d.max(z)));
        Some((a * 16, b * 16, c * 16 + 16, d * 16 + 16))
    }

    /// Lowest and highest Y with a visible block.
    pub fn used_y_range(&self) -> Option<(i32, i32)> {
        let mut lo = i32::MAX;
        let mut hi = i32::MIN;
        for chunk in self.chunks.values() {
            for (i, s) in chunk.sections.iter().enumerate() {
                let Some(s) = s else { continue };
                for (j, &b) in s.iter().enumerate() {
                    if b != 0 && self.kinds[b as usize] != RenderKind::Invisible {
                        let y = self.min_y + i as i32 * 16 + (j >> 8) as i32;
                        lo = lo.min(y);
                        hi = hi.max(y);
                    }
                }
            }
        }
        (lo <= hi).then_some((lo, hi))
    }
}

struct Palette {
    names: Vec<String>,
    props: Vec<String>,
    lookup: HashMap<(String, String), u16>,
}

impl Palette {
    fn intern(&mut self, name: String, props: String) -> u16 {
        let key = (name, props);
        if let Some(&i) = self.lookup.get(&key) {
            return i;
        }
        let i = self.names.len() as u16;
        self.names.push(key.0.clone());
        self.props.push(key.1.clone());
        self.lookup.insert(key, i);
        i
    }
}

/// Reads every block of the world's region folder.
pub fn load_voxels(world: &Path) -> Result<Voxels> {
    let Some((dimension, dir)) = find_region_dir(world) else {
        bail!("{} has no region, DIM-1/region or DIM1/region folder", world.display());
    };
    let mut palette = Palette { names: vec!["air".into()], props: vec![String::new()], lookup: HashMap::from([(("air".to_string(), String::new()), 0)]) };
    // Sections keyed by absolute section index (y / 16), sorted out at the end.
    let mut raw: HashMap<(i32, i32), Vec<(i32, Section)>> = HashMap::new();
    let mut failures = Vec::new();
    let mut legacy_ids: HashMap<(u16, u8), u16> = HashMap::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| parse_region_name(p).is_some()).collect();
    files.sort();

    for path in &files {
        let (rx, rz) = parse_region_name(path).expect("filtered above");
        let mut region = Region::from_stream(File::open(path)?).with_context(|| format!("reading {}", path.display()))?;
        for chunk in region.iter() {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    failures.push((rx * 32, rz * 32, e.to_string()));
                    continue;
                }
            };
            let (cx, cz) = (rx * 32 + chunk.x as i32, rz * 32 + chunk.z as i32);
            let mut sections = Vec::new();
            if let Some(lc) = legacy::LegacyChunk::from_bytes(&chunk.data) {
                let lc = match lc {
                    Ok(lc) => lc,
                    Err(e) => {
                        failures.push((cx, cz, e));
                        continue;
                    }
                };
                for s in &lc.sections {
                    let mut out: Section = Box::new([0; 4096]);
                    let mut any = false;
                    for y in 0..16 {
                        for z in 0..16 {
                            for x in 0..16 {
                                let b = s.block(x, y, z);
                                if b.is_air() {
                                    continue;
                                }
                                let idx = *legacy_ids.entry((b.id, b.data)).or_insert_with(|| {
                                    // Modern names, so colours and textures are found the same way for every version.
                                    palette.intern(b.modern_name(), b.modern_props())
                                });
                                out[y << 8 | z << 4 | x] = idx;
                                any = true;
                            }
                        }
                    }
                    if any {
                        sections.push((s.y as i32, out));
                    }
                }
                // Banner colours and head kinds live in block entities in 1.8.
                for t in &lc.tiles {
                    let Some((_, sec)) = sections.iter_mut().find(|(y, _)| *y == t.y.div_euclid(16)) else { continue };
                    let i = (t.y.rem_euclid(16) as usize) << 8 | (t.z.rem_euclid(16) as usize) << 4 | t.x.rem_euclid(16) as usize;
                    let cur = sec[i] as usize;
                    if cur == 0 {
                        continue;
                    }
                    if let Some((name, props)) = t.refine(&palette.names[cur]) {
                        let props = props.unwrap_or_else(|| palette.props[cur].clone());
                        sec[i] = palette.intern(name, props);
                    }
                }
            } else {
                let parsed = match JavaChunk::from_bytes(&chunk.data) {
                    Ok(p) => p,
                    Err(e) => {
                        failures.push((cx, cz, e.to_string()));
                        continue;
                    }
                };
                // Blocks come from per-section palettes, so cache by address.
                let mut seen: HashMap<*const Block, u16> = HashMap::new();
                let range = parsed.y_range();
                let (lo, hi) = (range.start.div_euclid(16) as i32, (range.end - 1).div_euclid(16) as i32);
                for sy in lo..=hi {
                    let mut out: Section = Box::new([0; 4096]);
                    let mut any = false;
                    for y in 0..16 {
                        let wy = (sy * 16 + y) as isize;
                        if !range.contains(&wy) {
                            continue;
                        }
                        for z in 0..16 {
                            for x in 0..16 {
                                let Some(block) = parsed.block(x, wy, z) else { continue };
                                let idx = *seen.entry(block as *const Block).or_insert_with(|| {
                                    let name = block.name();
                                    let name = name.strip_prefix("minecraft:").unwrap_or(name);
                                    if matches!(name, "air" | "cave_air" | "void_air") {
                                        return 0;
                                    }
                                    let mut key = name.to_string();
                                    if key.ends_with("_slab") {
                                        let desc = block.encoded_description();
                                        let half = if desc.contains("type=double") { "double" } else if desc.contains("type=top") { "top" } else { "bottom" };
                                        key = format!("{key}_{half}");
                                    }
                                    let props = block.encoded_description().split_once('|').map(|(_, p)| p.to_string()).unwrap_or_default();
                                    palette.intern(key, props)
                                });
                                if idx != 0 {
                                    out[(y as usize) << 8 | z << 4 | x] = idx;
                                    any = true;
                                }
                            }
                        }
                    }
                    if any {
                        sections.push((sy, out));
                    }
                }
            }
            raw.insert((cx, cz), sections);
        }
    }

    let mut v = Voxels { dimension, failures, ..Default::default() };
    let lo = raw.values().flatten().map(|(y, _)| *y).min();
    let hi = raw.values().flatten().map(|(y, _)| *y).max();
    if let (Some(lo), Some(hi)) = (lo, hi) {
        v.min_y = lo * 16;
        v.section_count = (hi - lo + 1) as usize;
    }
    for ((cx, cz), sections) in raw {
        let mut chunk = VoxelChunk { sections: (0..v.section_count).map(|_| None).collect() };
        for (sy, s) in sections {
            chunk.sections[(sy - v.min_y / 16) as usize] = Some(s);
        }
        v.chunks.insert((cx, cz), chunk);
    }
    v.colors = palette.names.iter().map(|n| block_color(n)).collect();
    v.kinds = palette.names.iter().map(|n| render_kind(n)).collect();
    v.names = palette.names;
    v.props = palette.props;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(render_kind("air"), RenderKind::Invisible);
        assert_eq!(render_kind("barrier"), RenderKind::Invisible);
        assert_eq!(render_kind("stone"), RenderKind::Opaque);
        assert_eq!(render_kind("grass_block"), RenderKind::Opaque);
        assert_eq!(render_kind("grass"), RenderKind::Thin);
        assert_eq!(render_kind("short_grass"), RenderKind::Thin);
        assert_eq!(render_kind("torch"), RenderKind::Thin);
        assert_eq!(render_kind("wool:red"), RenderKind::Opaque);
        assert_eq!(render_kind("stained_glass:red"), RenderKind::SeeThrough);
        assert_eq!(render_kind("glass_pane"), RenderKind::SeeThrough);
        assert_eq!(render_kind("oak_leaves"), RenderKind::SeeThrough);
        assert_eq!(render_kind("water"), RenderKind::Liquid);
        assert_eq!(render_kind("flowing_lava"), RenderKind::Liquid);
        assert_eq!(render_kind("red_mushroom_block"), RenderKind::Opaque);
        assert_eq!(render_kind("brown_mushroom"), RenderKind::Thin);
        assert_eq!(render_kind("packed_ice"), RenderKind::Opaque);
        assert_eq!(render_kind("snow_block"), RenderKind::Opaque);
        assert_eq!(render_kind("snow"), RenderKind::Thin);
        assert_eq!(render_kind("stone_slab_bottom"), RenderKind::SeeThrough);
        assert_eq!(render_kind("quartz_block"), RenderKind::Opaque);
        assert_eq!(render_kind("flower_pot"), RenderKind::Thin);
    }
}
