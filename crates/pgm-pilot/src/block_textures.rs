//! Block textures for the 3D view, read from the player's own Minecraft jar
//! (nothing of Mojang's is bundled).
//!
//! For each block in the world: its blockstate names a model, the model's
//! parents give the faces of its first element, and each face names a texture.
//! The textures are packed into one atlas of 16 px tiles, with mip levels made
//! by halving, so far-away blocks don't shimmer. Tiles are aligned to powers of
//! two, so halving never mixes two textures.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;

use serde_json::Value;
use zip::ZipArchive;

pub const TILE: u32 = 16;

/// One face's look: an atlas tile and the colour it's multiplied by
/// (grass, leaves and water are grey in the jar and tinted by biome).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceTex {
    pub tile: u32,
    pub tint: [u8; 3],
}

pub struct BlockTextures {
    /// Tiles per row and column.
    pub tiles: u32,
    /// RGBA, level 0 first, each level half the size of the one before.
    pub levels: Vec<Vec<u8>>,
    /// Per palette entry, faces in mesh order: up, down, north, south, east, west.
    pub faces: Vec<Option<[FaceTex; 6]>>,
}

impl BlockTextures {
    pub fn size(&self) -> u32 {
        self.tiles * TILE
    }
}

const DIRS: [&str; 6] = ["up", "down", "north", "south", "east", "west"];

struct Jar {
    zip: ZipArchive<File>,
    models: HashMap<String, Option<Value>>,
}

impl Jar {
    fn json(&mut self, path: &str) -> Option<Value> {
        let mut f = self.zip.by_name(path).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        serde_json::from_str(&s).ok()
    }

    fn model(&mut self, name: &str) -> Option<Value> {
        let key = strip_ns(name).to_string();
        if let Some(m) = self.models.get(&key) {
            return m.clone();
        }
        let m = self.json(&format!("assets/minecraft/models/{key}.json"));
        self.models.insert(key, m.clone());
        m
    }

    fn png(&mut self, texture: &str) -> Option<image::RgbaImage> {
        let mut f = self.zip.by_name(&format!("assets/minecraft/textures/{}.png", strip_ns(texture))).ok()?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).ok()?;
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.to_rgba8();
        // Animated textures are strips of square frames: keep the first.
        let w = img.width();
        let frame = image::imageops::crop_imm(&img, 0, 0, w, w.min(img.height())).to_image();
        Some(if w == TILE { frame } else { image::imageops::resize(&frame, TILE, TILE, image::imageops::FilterType::Nearest) })
    }
}

fn strip_ns(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

/// The block whose model to use: palette names carry slab halves as suffixes.
fn block_of(name: &str) -> &str {
    let n = strip_ns(name);
    for half in ["_bottom", "_top", "_double"] {
        if let Some(base) = n.strip_suffix(half) {
            if base.ends_with("_slab") {
                return base;
            }
        }
    }
    n
}

/// The model a blockstate shows first: the plain or upright variant, or the
/// first part of a multipart block such as a fence post.
fn state_model(state: &Value) -> Option<String> {
    let pick = |v: &Value| -> Option<String> {
        let v = if let Some(a) = v.as_array() { a.first()? } else { v };
        v.get("model")?.as_str().map(str::to_string)
    };
    if let Some(vars) = state.get("variants").and_then(Value::as_object) {
        let preferred = ["", "axis=y", "type=bottom", "snowy=false", "facing=north"];
        for p in preferred {
            if let Some(m) = vars.iter().find(|(k, _)| k.as_str() == p || k.split(',').any(|kv| kv == p && !p.is_empty())).and_then(|(_, v)| pick(v)) {
                return Some(m);
            }
        }
        return vars.values().next().and_then(pick);
    }
    state.get("multipart")?.as_array()?.first()?.get("apply").and_then(pick)
}

/// Texture variables merged down the parent chain, and the faces of the
/// first element that has any: (direction, texture reference, tinted).
fn resolve_model(jar: &mut Jar, model: &str) -> (HashMap<String, String>, Vec<(String, String, bool)>) {
    let mut textures: HashMap<String, String> = HashMap::new();
    let mut faces: Vec<(String, String, bool)> = Vec::new();
    let mut next = Some(model.to_string());
    for _ in 0..12 {
        let Some(name) = next.take() else { break };
        let Some(m) = jar.model(&name) else { break };
        if let Some(t) = m.get("textures").and_then(Value::as_object) {
            for (k, v) in t {
                if let Some(v) = v.as_str() {
                    textures.entry(k.clone()).or_insert_with(|| v.to_string());
                }
            }
        }
        if faces.is_empty() {
            if let Some(els) = m.get("elements").and_then(Value::as_array) {
                if let Some(fs) = els.iter().filter_map(|e| e.get("faces").and_then(Value::as_object)).max_by_key(|f| f.len()) {
                    for (dir, f) in fs {
                        if let Some(t) = f.get("texture").and_then(Value::as_str) {
                            faces.push((dir.clone(), t.to_string(), f.get("tintindex").is_some()));
                        }
                    }
                }
            }
        }
        next = m.get("parent").and_then(Value::as_str).map(str::to_string);
    }
    (textures, faces)
}

fn deref<'a>(textures: &'a HashMap<String, String>, mut r: &'a str) -> Option<String> {
    for _ in 0..8 {
        match r.strip_prefix('#') {
            Some(var) => r = textures.get(var)?,
            None => return Some(r.to_string()),
        }
    }
    None
}

/// The biome-ish colour of a tinted face.
fn tint_for(block: &str) -> [u8; 3] {
    match block {
        b if b.contains("water") => [63, 118, 228],
        "birch_leaves" => [128, 167, 85],
        "spruce_leaves" => [97, 153, 97],
        "lily_pad" => [32, 128, 48],
        b if b.contains("leaves") || b.contains("vine") => [119, 171, 47],
        _ => [145, 189, 89],
    }
}

/// Textures for each palette entry, or `None` without a modern (1.13+) Minecraft install.
pub fn load(names: &[String]) -> Option<BlockTextures> {
    let (path, legacy) = crate::textures::newest_jar()?;
    if legacy {
        return None;
    }
    let mut jar = Jar { zip: ZipArchive::new(File::open(path).ok()?).ok()?, models: HashMap::new() };
    let mut tile_of: HashMap<String, u32> = HashMap::new();
    let mut images: Vec<image::RgbaImage> = Vec::new();
    let mut faces = Vec::with_capacity(names.len());
    for name in names {
        let block = block_of(name);
        // Liquids have no cube model: their still textures, tinted.
        let refs: Option<[(String, bool); 6]> = match block {
            "water" => Some(std::array::from_fn(|_| ("block/water_still".to_string(), true))),
            "lava" => Some(std::array::from_fn(|_| ("block/lava_still".to_string(), false))),
            _ => (|| {
                let state = jar.json(&format!("assets/minecraft/blockstates/{block}.json"))?;
                let model = state_model(&state)?;
                let (textures, fs) = resolve_model(&mut jar, &model);
                let get = |dir: &str| fs.iter().find(|(d, _, _)| d == dir).and_then(|(_, t, tint)| Some((deref(&textures, t)?, *tint)));
                let any = fs.first().and_then(|(_, t, tint)| Some((deref(&textures, t)?, *tint)))
                    .or_else(|| textures.get("all").or(textures.get("particle")).map(|t| (t.clone(), false)))?;
                Some(DIRS.map(|d| get(d).unwrap_or_else(|| any.clone())))
            })(),
        };
        let entry = refs.and_then(|refs| {
            let mut out = [FaceTex { tile: 0, tint: [255; 3] }; 6];
            for (i, (tex, tinted)) in refs.iter().enumerate() {
                let tile = match tile_of.get(tex) {
                    Some(&t) => t,
                    None => {
                        let img = jar.png(tex)?;
                        images.push(img);
                        let t = images.len() as u32 - 1;
                        tile_of.insert(tex.clone(), t);
                        t
                    }
                };
                out[i] = FaceTex { tile, tint: if *tinted { tint_for(block) } else { [255; 3] } };
            }
            Some(out)
        });
        faces.push(entry);
    }
    if images.is_empty() {
        return None;
    }
    let tiles = (images.len() as f64).sqrt().ceil().max(1.) as u32;
    let tiles = tiles.next_power_of_two();
    let size = tiles * TILE;
    let mut atlas = image::RgbaImage::new(size, size);
    for (i, img) in images.iter().enumerate() {
        let (tx, ty) = (i as u32 % tiles, i as u32 / tiles);
        image::imageops::replace(&mut atlas, img, (tx * TILE) as i64, (ty * TILE) as i64);
    }
    let mut levels = vec![atlas.clone().into_raw()];
    let mut cur = atlas;
    while cur.width() > tiles {
        cur = half(&cur);
        levels.push(cur.clone().into_raw());
    }
    log::info!("block textures: {} tiles from the Minecraft jar", images.len());
    Some(BlockTextures { tiles, levels, faces })
}

/// Halves an image by averaging 2×2 blocks, weighting colour by alpha so cut-out
/// edges don't darken.
fn half(img: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = (img.width() / 2, img.height() / 2);
    image::RgbaImage::from_fn(w, h, |x, y| {
        let px = [img.get_pixel(2 * x, 2 * y), img.get_pixel(2 * x + 1, 2 * y), img.get_pixel(2 * x, 2 * y + 1), img.get_pixel(2 * x + 1, 2 * y + 1)];
        let a: u32 = px.iter().map(|p| p[3] as u32).sum();
        let ch = |c: usize| if a == 0 { 0 } else { (px.iter().map(|p| p[c] as u32 * p[3] as u32).sum::<u32>() / a) as u8 };
        // Keep cut-outs (leaves, glass edges) from fading away in the distance.
        let alpha = px.iter().map(|p| p[3]).max().unwrap_or(0).min(((a / 4) as u8).saturating_mul(2));
        image::Rgba([ch(0), ch(1), ch(2), alpha])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slab_halves_use_the_slab_model() {
        assert_eq!(block_of("stone_brick_slab_top"), "stone_brick_slab");
        assert_eq!(block_of("minecraft:oak_slab_bottom"), "oak_slab");
        assert_eq!(block_of("grass_block"), "grass_block");
    }

    #[test]
    fn variants_prefer_upright() {
        let v: Value = serde_json::from_str(r#"{"variants":{"axis=x":{"model":"a"},"axis=y":{"model":"b"},"axis=z":{"model":"c"}}}"#).unwrap();
        assert_eq!(state_model(&v).as_deref(), Some("b"));
        let v: Value = serde_json::from_str(r#"{"variants":{"":[{"model":"x"},{"model":"y"}]}}"#).unwrap();
        assert_eq!(state_model(&v).as_deref(), Some("x"));
        let m: HashMap<String, String> = [("side".into(), "#all".into()), ("all".into(), "block/stone".into())].into();
        assert_eq!(deref(&m, "#side").as_deref(), Some("block/stone"));
    }
}
