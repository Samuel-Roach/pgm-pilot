//! Block models and textures for the 3D view, read from the player's own
//! Minecraft jar (nothing of Mojang's is bundled).
//!
//! For each block in the world its blockstate is read in full: every variant
//! (or multipart piece) becomes a list of textured quads, turned as the
//! blockstate says, so the mesh can pick the one that matches each block's
//! state. Plain full cubes keep a faster path with ambient occlusion.
//!
//! Textures go into a texture array, one layer each, so far-away mip levels
//! never mix two textures (which showed as lines between blocks). Each texture
//! is sorted as opaque, cut-out (glass, leaves, ladders: pixels are either
//! there or not) or translucent (stained glass, ice, water: blended).

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::sync::Arc;

use serde_json::Value;
use zip::ZipArchive;

pub const TILE: u32 = 16;
/// Mip levels per layer: 16, 8, 4, 2, 1 px.
pub const MIPS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    Opaque,
    /// Fully see-through pixels are cut away; the rest are solid.
    Cutout,
    /// Blended with what's behind.
    Translucent,
}

/// One face's look: a texture layer and the colour it's multiplied by
/// (grass, leaves and water are grey in the jar and tinted by biome).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceTex {
    pub layer: u32,
    pub tint: [u8; 3],
}

/// One textured quad of a block model, in block space (0 to 1), corners
/// counter-clockwise seen from the front.
#[derive(Clone, Debug)]
pub struct Quad {
    pub pos: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub tex: FaceTex,
    /// Hidden when the neighbour this way (mesh face order) is a solid cube.
    pub cull: Option<usize>,
    pub normal: [f32; 3],
}

/// Which block states a variant or multipart piece applies to: every listed
/// property must have one of its values (any of the groups, for `Any`).
#[derive(Clone, Debug)]
pub enum Cond {
    Always,
    All(Vec<(String, Vec<String>)>),
    Any(Vec<Vec<(String, Vec<String>)>>),
}

#[derive(Clone, Debug)]
pub struct Part {
    pub when: Cond,
    pub quads: Vec<Quad>,
}

pub enum Look {
    /// A full cube, one texture per face (mesh face order).
    Cube([FaceTex; 6]),
    /// The variant that best matches the block's state.
    Variants(Vec<Part>),
    /// Every piece that matches (fences, panes, walls, vines).
    Multipart(Vec<Part>),
}

pub struct BlockTextures {
    pub layers: u32,
    /// RGBA per mip level, all layers one after another.
    pub levels: Vec<Vec<u8>>,
    pub alpha: Vec<Alpha>,
    /// Per palette entry; entries of one block share its look.
    pub looks: Vec<Option<Arc<Look>>>,
}

impl BlockTextures {
    pub fn alpha_of(&self, layer: u32) -> Alpha {
        self.alpha.get(layer as usize).copied().unwrap_or(Alpha::Opaque)
    }
}

/// Mesh face order: up, down, north, south, east, west.
const DIRS: [&str; 6] = ["up", "down", "north", "south", "east", "west"];
pub const DIR_VEC: [[f32; 3]; 6] = [[0., 1., 0.], [0., -1., 0.], [0., 0., -1.], [0., 0., 1.], [1., 0., 0.], [-1., 0., 0.]];

struct Jar {
    zip: ZipArchive<File>,
    models: HashMap<String, Option<Value>>,
    layer_of: HashMap<String, u32>,
    images: Vec<image::RgbaImage>,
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

    /// The texture's layer, loading it the first time.
    fn layer(&mut self, texture: &str) -> Option<u32> {
        if let Some(&l) = self.layer_of.get(texture) {
            return Some(l);
        }
        let img = self.png(texture)?;
        self.images.push(img);
        let l = self.images.len() as u32 - 1;
        self.layer_of.insert(texture.to_string(), l);
        Some(l)
    }
}

fn strip_ns(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

/// The block whose blockstate to use: palette names carry slab halves as suffixes.
pub fn block_of(name: &str) -> &str {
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

/// "facing=north,half=top" → conditions; "" → always.
fn parse_key(key: &str) -> Cond {
    let parts: Vec<(String, Vec<String>)> =
        key.split(',').filter(|kv| !kv.is_empty()).filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.split('|').map(str::to_string).collect())).collect();
    if parts.is_empty() { Cond::Always } else { Cond::All(parts) }
}

/// A multipart `when`: `{"north": "true"}`, `{"OR": [...]}` or `{"AND": [...]}`.
fn parse_when(when: Option<&Value>) -> Cond {
    let Some(obj) = when.and_then(Value::as_object) else { return Cond::Always };
    let group = |o: &serde_json::Map<String, Value>| -> Vec<(String, Vec<String>)> {
        o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str().map(|s| s.split('|').map(str::to_string).collect()).or_else(|| v.as_bool().map(|b| vec![b.to_string()]))?))).collect()
    };
    if let Some(list) = obj.get("OR").and_then(Value::as_array) {
        return Cond::Any(list.iter().filter_map(Value::as_object).map(group).collect());
    }
    if let Some(list) = obj.get("AND").and_then(Value::as_array) {
        return Cond::All(list.iter().filter_map(Value::as_object).flat_map(group).collect());
    }
    Cond::All(group(obj))
}

/// Values that mean the same across versions: walls went from true/false to
/// low/tall/none.
fn value_matches(have: &str, want: &str) -> bool {
    let truthy = |s: &str| matches!(s, "true" | "low" | "tall");
    let falsy = |s: &str| matches!(s, "false" | "none");
    have == want || truthy(have) && truthy(want) || falsy(have) && falsy(want)
}

/// The state a block is drawn in when nothing says otherwise.
const DEFAULTS: &[(&str, &str)] = &[
    ("axis", "y"),
    ("type", "bottom"),
    ("half", "bottom"),
    ("snowy", "false"),
    ("facing", "north"),
    ("shape", "straight"),
    ("open", "false"),
    ("hinge", "left"),
    ("age", "0"),
    ("rotation", "0"),
    ("face", "floor"),
    ("attachment", "floor"),
];

type Props<'a> = [(&'a str, &'a str)];

impl Cond {
    /// How well a state fits: (conditions met, unknown properties at their
    /// defaults); `None` if one is contradicted.
    fn fit(&self, props: &Props) -> Option<(usize, usize)> {
        let group = |g: &[(String, Vec<String>)]| -> Option<(usize, usize)> {
            let (mut met, mut default) = (0, 0);
            for (k, vals) in g {
                match props.iter().find(|(pk, _)| pk == k) {
                    Some((_, have)) if vals.iter().any(|v| value_matches(have, v)) => met += 1,
                    Some(_) => return None,
                    None if DEFAULTS.iter().any(|(dk, dv)| dk == k && vals.iter().any(|v| v == dv)) => default += 1,
                    None => {}
                }
            }
            Some((met, default))
        };
        match self {
            Cond::Always => Some((0, 0)),
            Cond::All(g) => group(g),
            Cond::Any(groups) => groups.iter().filter_map(|g| group(g)).max(),
        }
    }

    /// For multipart pieces: shown only if every condition holds (unknown
    /// properties take their defaults, or count as false).
    fn holds(&self, props: &Props) -> bool {
        let group = |g: &[(String, Vec<String>)]| {
            g.iter().all(|(k, vals)| match props.iter().find(|(pk, _)| pk == k) {
                Some((_, have)) => vals.iter().any(|v| value_matches(have, v)),
                None => DEFAULTS.iter().any(|(dk, dv)| dk == k && vals.iter().any(|v| v == dv)),
            })
        };
        match self {
            Cond::Always => true,
            Cond::All(g) => group(g),
            Cond::Any(groups) => groups.iter().any(|g| group(g)),
        }
    }
}

impl Look {
    /// The quads for a block in the given state.
    pub fn quads<'a>(&'a self, props: &Props, out: &mut Vec<&'a Quad>) {
        match self {
            Look::Cube(_) => {}
            Look::Variants(parts) => {
                // Best fit, first on ties.
                let mut best: Option<(&Part, (usize, usize))> = None;
                for p in parts {
                    if let Some(f) = p.when.fit(props) {
                        if best.is_none_or(|(_, b)| f > b) {
                            best = Some((p, f));
                        }
                    }
                }
                if let Some(p) = best.map(|(p, _)| p).or(parts.first()) {
                    out.extend(p.quads.iter());
                }
            }
            Look::Multipart(parts) => {
                for p in parts.iter().filter(|p| p.when.holds(props)) {
                    out.extend(p.quads.iter());
                }
            }
        }
    }
}

/// A model's texture variables (merged down the parent chain) and elements
/// (from the nearest model that has any).
fn resolve_model(jar: &mut Jar, model: &str) -> (HashMap<String, String>, Vec<Value>) {
    let mut textures: HashMap<String, String> = HashMap::new();
    let mut elements: Option<Vec<Value>> = None;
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
        if elements.is_none() {
            elements = m.get("elements").and_then(Value::as_array).cloned();
        }
        next = m.get("parent").and_then(Value::as_str).map(str::to_string);
    }
    (textures, elements.unwrap_or_default())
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
        b if b.contains("redstone_wire") => [200, 30, 20],
        b if b.contains("stem") => [140, 170, 60],
        _ => [145, 189, 89],
    }
}

fn vec3(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()? as f32 / 16., a.get(1)?.as_f64()? as f32 / 16., a.get(2)?.as_f64()? as f32 / 16.])
}

/// Rotates `p` about `c` by `deg` in the plane from axis `a` towards axis `b`.
fn rotate(p: [f32; 3], c: [f32; 3], a: usize, b: usize, deg: f32) -> [f32; 3] {
    let (s, co) = deg.to_radians().sin_cos();
    let (pa, pb) = (p[a] - c[a], p[b] - c[b]);
    let mut out = p;
    out[a] = c[a] + pa * co - pb * s;
    out[b] = c[b] + pa * s + pb * co;
    out
}

/// A blockstate's whole-model turn: x first, then y, about the block's centre.
/// y = 90 takes north to east, as in Minecraft.
fn turn(p: [f32; 3], x: f32, y: f32, c: [f32; 3]) -> [f32; 3] {
    rotate(rotate(p, c, 1, 2, x), c, 0, 2, y)
}

fn dir_index(d: [f32; 3]) -> Option<usize> {
    DIR_VEC.iter().position(|v| (0..3).all(|i| (v[i] - d[i]).abs() < 0.01))
}

/// Corners of an element's face (top-left, top-right, bottom-right,
/// bottom-left as the texture is drawn) and its default uv, in 0–16.
fn face_corners(dir: usize, f: [f32; 3], t: [f32; 3]) -> ([[f32; 3]; 4], [f32; 4]) {
    let ([x0, y0, z0], [x1, y1, z1]) = (f, t);
    let s = |v: f32| v * 16.;
    match dir {
        0 => ([[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]], [s(x0), s(z0), s(x1), s(z1)]),
        1 => ([[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]], [s(x0), 16. - s(z1), s(x1), 16. - s(z0)]),
        2 => ([[x1, y1, z0], [x0, y1, z0], [x0, y0, z0], [x1, y0, z0]], [16. - s(x1), 16. - s(y1), 16. - s(x0), 16. - s(y0)]),
        3 => ([[x0, y1, z1], [x1, y1, z1], [x1, y0, z1], [x0, y0, z1]], [s(x0), 16. - s(y1), s(x1), 16. - s(y0)]),
        4 => ([[x1, y1, z1], [x1, y1, z0], [x1, y0, z0], [x1, y0, z1]], [16. - s(z1), 16. - s(y1), 16. - s(z0), 16. - s(y0)]),
        _ => ([[x0, y1, z0], [x0, y1, z1], [x0, y0, z1], [x0, y0, z0]], [s(z0), 16. - s(y1), s(z1), 16. - s(y0)]),
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Keeps a quad's winding counter-clockwise seen from where `normal` points.
fn wind(pos: &mut [[f32; 3]; 4], uv: &mut [[f32; 2]; 4], normal: [f32; 3]) {
    if dot(cross(sub(pos[1], pos[0]), sub(pos[2], pos[1])), normal) < 0. {
        *pos = [pos[0], pos[3], pos[2], pos[1]];
        *uv = [uv[0], uv[3], uv[2], uv[1]];
    }
}

/// A model's quads, turned by the blockstate's x and y rotation.
fn model_quads(jar: &mut Jar, model: &str, rx: f32, ry: f32, block: &str) -> Vec<Quad> {
    let (textures, elements) = resolve_model(jar, model);
    let mut out = Vec::new();
    for el in &elements {
        let (Some(from), Some(to)) = (el.get("from").and_then(vec3), el.get("to").and_then(vec3)) else { continue };
        let Some(faces) = el.get("faces").and_then(Value::as_object) else { continue };
        // An element's own tilt (crossed plants, torches on walls), about its origin.
        let tilt = el.get("rotation").and_then(|r| {
            let origin = r.get("origin").and_then(vec3)?;
            let angle = r.get("angle")?.as_f64()? as f32;
            let (a, b) = match r.get("axis")?.as_str()? {
                "x" => (1, 2),
                "y" => (2, 0),
                _ => (0, 1),
            };
            let rescale = r.get("rescale").and_then(Value::as_bool).unwrap_or(false);
            Some((origin, a, b, angle, rescale))
        });
        for (name, f) in faces {
            let Some(dir) = DIRS.iter().position(|d| d == name) else { continue };
            let Some(tex) = f.get("texture").and_then(Value::as_str).and_then(|t| deref(&textures, t)) else { continue };
            let Some(layer) = jar.layer(&tex) else { continue };
            let (mut pos, default_uv) = face_corners(dir, from, to);
            let uv4 = f
                .get("uv")
                .and_then(Value::as_array)
                .and_then(|a| Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32, a.get(3)?.as_f64()? as f32]))
                .unwrap_or(default_uv);
            let [u0, v0, u1, v1] = uv4.map(|v| v / 16.);
            let base = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
            let k = (f.get("rotation").and_then(Value::as_i64).unwrap_or(0).rem_euclid(360) / 90) as usize;
            let mut uv: [[f32; 2]; 4] = std::array::from_fn(|i| base[(i + 4 - k) % 4]);
            let mut normal = DIR_VEC[dir];
            if let Some((origin, a, b, angle, rescale)) = tilt {
                // Rescaling stretches the tilted axes back out to the block's width.
                let scale = if rescale { 1. / angle.to_radians().cos().abs().max(0.1) } else { 1. };
                pos = pos.map(|p| {
                    let mut q = rotate(p, origin, a, b, angle);
                    for i in [a, b] {
                        q[i] = origin[i] + (q[i] - origin[i]) * scale;
                    }
                    q
                });
                normal = rotate(normal, [0.; 3], a, b, angle);
            }
            pos = pos.map(|p| turn(p, rx, ry, [0.5; 3]));
            normal = turn(normal, rx, ry, [0.; 3]);
            wind(&mut pos, &mut uv, normal);
            let cull = f
                .get("cullface")
                .and_then(Value::as_str)
                .and_then(|c| DIRS.iter().position(|d| *d == c))
                .and_then(|d| dir_index(turn(DIR_VEC[d], rx, ry, [0.; 3])));
            let tint = if f.get("tintindex").is_some() { tint_for(block) } else { [255; 3] };
            out.push(Quad { pos, uv, tex: FaceTex { layer, tint }, cull, normal });
        }
    }
    out
}

/// A variant entry: `{"model": "...", "x": 90, "y": 180}`, or a list of
/// them (random in game; the first here).
fn variant_quads(jar: &mut Jar, v: &Value, block: &str) -> Vec<Quad> {
    let v = if let Some(a) = v.as_array() { a.first() } else { Some(v) };
    let Some(v) = v else { return Vec::new() };
    let Some(model) = v.get("model").and_then(Value::as_str) else { return Vec::new() };
    let rx = v.get("x").and_then(Value::as_f64).unwrap_or(0.) as f32;
    let ry = v.get("y").and_then(Value::as_f64).unwrap_or(0.) as f32;
    model_quads(jar, model, rx, ry, block)
}

/// A whole unturned cube with one full face per side: the fast path.
fn as_cube(quads: &[Quad]) -> Option<[FaceTex; 6]> {
    if quads.len() != 6 {
        return None;
    }
    let edge = |v: f32| v.abs() < 1e-4 || (v - 1.).abs() < 1e-4;
    let mut out = [None; 6];
    for q in quads {
        let d = dir_index(q.normal)?;
        if q.cull != Some(d) || !q.pos.iter().all(|p| p.iter().all(|&v| edge(v))) || !q.uv.iter().all(|t| edge(t[0]) && edge(t[1])) || out[d].is_some() {
            return None;
        }
        out[d] = Some(q.tex);
    }
    let faces: Vec<FaceTex> = out.into_iter().collect::<Option<_>>()?;
    faces.try_into().ok()
}

fn look_for(jar: &mut Jar, block: &str) -> Option<Look> {
    // Liquids have no model: their still textures, tinted.
    match block {
        "water" | "bubble_column" => return jar.layer("block/water_still").map(|l| Look::Cube([FaceTex { layer: l, tint: tint_for("water") }; 6])),
        "lava" => return jar.layer("block/lava_still").map(|l| Look::Cube([FaceTex { layer: l, tint: [255; 3] }; 6])),
        _ => {}
    }
    let state = jar.json(&format!("assets/minecraft/blockstates/{block}.json"))?;
    if let Some(vars) = state.get("variants").and_then(Value::as_object) {
        let parts: Vec<Part> = vars.iter().map(|(k, v)| Part { when: parse_key(k), quads: variant_quads(jar, v, block) }).collect();
        // One state, one plain cube: stone, planks, wool and most blocks.
        if parts.len() == 1 {
            if let Some(cube) = as_cube(&parts[0].quads) {
                return Some(Look::Cube(cube));
            }
        }
        return parts.iter().any(|p| !p.quads.is_empty()).then_some(Look::Variants(parts));
    }
    let pieces = state.get("multipart")?.as_array()?;
    let parts: Vec<Part> = pieces.iter().filter_map(|p| Some(Part { when: parse_when(p.get("when")), quads: variant_quads(jar, p.get("apply")?, block) })).collect();
    (!parts.is_empty()).then_some(Look::Multipart(parts))
}

/// How a texture is drawn, from its pixels' alpha.
fn classify(img: &image::RgbaImage) -> Alpha {
    let n = img.pixels().len().max(1);
    let partial = img.pixels().filter(|p| (12..244).contains(&p[3])).count();
    let clear = img.pixels().filter(|p| p[3] < 12).count();
    if partial * 20 > n {
        Alpha::Translucent
    } else if clear > 0 {
        Alpha::Cutout
    } else {
        Alpha::Opaque
    }
}

/// Models and textures for each palette entry, or `None` without a modern (1.13+) Minecraft install.
pub fn load(names: &[String]) -> Option<BlockTextures> {
    let (path, legacy) = crate::textures::newest_jar()?;
    if legacy {
        return None;
    }
    let mut jar = Jar { zip: ZipArchive::new(File::open(path).ok()?).ok()?, models: HashMap::new(), layer_of: HashMap::new(), images: Vec::new() };
    // Palette entries share blocks (one per state), so each blockstate is read once.
    let mut by_block: HashMap<String, Option<Arc<Look>>> = HashMap::new();
    let looks: Vec<Option<Arc<Look>>> = names
        .iter()
        .map(|name| {
            let block = block_of(name);
            if let Some(l) = by_block.get(block) {
                return l.clone();
            }
            let l = look_for(&mut jar, block).map(Arc::new);
            by_block.insert(block.to_string(), l.clone());
            l
        })
        .collect();
    if jar.images.is_empty() {
        return None;
    }
    let alpha: Vec<Alpha> = jar.images.iter().map(classify).collect();
    let mut levels: Vec<Vec<u8>> = vec![Vec::new(); MIPS as usize];
    for img in &jar.images {
        let mut cur = img.clone();
        for level in levels.iter_mut() {
            level.extend_from_slice(cur.as_raw());
            if cur.width() > 1 {
                cur = half(&cur);
            }
        }
    }
    log::info!("block textures: {} layers from the Minecraft jar", jar.images.len());
    Some(BlockTextures { layers: jar.images.len() as u32, levels, alpha, looks })
}

/// Halves an image by averaging 2×2 blocks, weighting colour by alpha so cut-out
/// edges don't darken.
fn half(img: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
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

    fn best(conds: &[Cond], props: &Props) -> Option<usize> {
        let mut best: Option<(usize, (usize, usize))> = None;
        for (i, c) in conds.iter().enumerate() {
            if let Some(f) = c.fit(props) {
                if best.is_none_or(|(_, b)| f > b) {
                    best = Some((i, f));
                }
            }
        }
        best.map(|(i, _)| i)
    }

    #[test]
    fn slab_halves_use_the_slab_model() {
        assert_eq!(block_of("stone_brick_slab_top"), "stone_brick_slab");
        assert_eq!(block_of("minecraft:oak_slab_bottom"), "oak_slab");
        assert_eq!(block_of("grass_block"), "grass_block");
    }

    #[test]
    fn variants_pick_the_state_or_the_default() {
        let parts = |keys: &[&str]| keys.iter().map(|k| parse_key(k)).collect::<Vec<_>>();
        let axes = parts(&["axis=x", "axis=y", "axis=z"]);
        assert_eq!(best(&axes, &[("axis", "z")]), Some(2));
        assert_eq!(best(&axes, &[]), Some(1), "upright when the state isn't known");
        let ladder = parts(&["facing=east", "facing=north", "facing=south", "facing=west"]);
        assert_eq!(best(&ladder, &[("facing", "west")]), Some(3));
    }

    #[test]
    fn multipart_pieces_follow_connections() {
        let post = parse_when(None);
        let north: Value = serde_json::from_str(r#"{"north": "true"}"#).unwrap();
        let north = parse_when(Some(&north));
        let wall: Value = serde_json::from_str(r#"{"east": "low|tall"}"#).unwrap();
        let wall = parse_when(Some(&wall));
        assert!(post.holds(&[]));
        assert!(north.holds(&[("north", "true")]));
        assert!(!north.holds(&[("north", "false")]));
        assert!(!north.holds(&[]));
        assert!(wall.holds(&[("east", "true")]), "old true/false walls match low/tall");
    }

    #[test]
    fn faces_wind_outward() {
        for dir in 0..6 {
            let (mut pos, _) = face_corners(dir, [0.; 3], [1.; 3]);
            wind(&mut pos, &mut [[0.; 2]; 4], DIR_VEC[dir]);
            let n = cross(sub(pos[1], pos[0]), sub(pos[2], pos[1]));
            assert!(dot(n, DIR_VEC[dir]) > 0., "face {} winds inward", DIRS[dir]);
        }
    }

    #[test]
    fn turning_moves_faces() {
        // A quarter turn about y takes north to east.
        assert_eq!(dir_index(turn(DIR_VEC[2], 0., 90., [0.; 3])), Some(4));
        let m: HashMap<String, String> = [("side".into(), "#all".into()), ("all".into(), "block/stone".into())].into();
        assert_eq!(deref(&m, "#side").as_deref(), Some("block/stone"));
    }
}

#[cfg(test)]
mod probe {
    /// PROBE_WORLD=<world> cargo test -p pgm-pilot missing_looks -- --ignored --nocapture
    #[test]
    #[ignore]
    fn missing_looks() {
        let Ok(world) = std::env::var("PROBE_WORLD") else { return };
        let v = pgm_world::voxels::load_voxels(std::path::Path::new(&world)).unwrap();
        let t = super::load(&v.names).expect("textures");
        for (i, n) in v.names.iter().enumerate() {
            if t.looks[i].is_none() && v.kinds[i] != pgm_world::voxels::RenderKind::Invisible {
                println!("no look: {n} ({:?})", v.kinds[i]);
            }
        }
        // The top block of each column around PROBE_AT=x,z.
        if let Some(at) = std::env::var("PROBE_AT").ok().map(|s| s.split(',').filter_map(|n| n.parse::<i32>().ok()).collect::<Vec<_>>()) {
            let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
            for x in at[0] - 6..at[0] + 6 {
                for z in at[1] - 6..at[1] + 6 {
                    if let Some(y) = (0..64).rev().find(|&y| v.get(x, y, z) != 0) {
                        let b = v.get(x, y, z) as usize;
                        *counts.entry(format!("{} [{}] {:?}", v.names[b], v.props[b], t.looks[b].as_deref().map(|l| match l { super::Look::Cube(f) => format!("cube {:?}", f.iter().map(|f| t.alpha_of(f.layer)).collect::<Vec<_>>()), super::Look::Variants(p) => format!("{} variants", p.len()), super::Look::Multipart(p) => format!("{} pieces", p.len()) }))).or_default() += 1;
                    }
                }
            }
            for (k, n) in counts {
                println!("{n:4} {k}");
            }
        }
    }
}
