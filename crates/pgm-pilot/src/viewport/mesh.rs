//! Meshes for the 3D view: the world's visible block faces, with simple
//! ambient occlusion, and the translucent shapes of regions.

use std::sync::Arc;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use pgm_world::voxels::{RenderKind, Voxels};
use pgm_xml::model::Shape;

use crate::block_textures::{Alpha, BlockTextures, DIR_VEC, Look, Quad, block_of};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    /// RGBA, 0–255: the flat colour, used by the schematic look and overlays.
    pub color: [u8; 4],
    /// Texture coordinates within the layer, or negative for no texture.
    pub uv: [f32; 2],
    /// What the texture is multiplied by: lighting times biome tint.
    pub tint: [u8; 4],
    /// Texture array layer.
    pub layer: u32,
}

impl Vertex {
    /// An untextured vertex, for overlays and lines.
    pub fn flat(pos: [f32; 3], color: [u8; 4]) -> Self {
        Vertex { pos, color, uv: [-1., -1.], tint: [255; 4], layer: 0 }
    }
}

pub struct TerrainMesh {
    pub vertices: Vec<Vertex>,
    /// Opaque and cut-out faces.
    pub indices: Vec<u32>,
    /// Blended faces (stained glass, ice, water), drawn after the rest.
    pub translucent: Vec<u32>,
    /// Block models and textures from the Minecraft jar, when one was found.
    pub atlas: Option<Arc<BlockTextures>>,
}

/// One kind of block in the world and how much of it there is, for X-ray.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockCount {
    /// The block's name without `minecraft:` or a block state.
    pub name: String,
    pub count: u64,
    pub color: [u8; 3],
}

/// The world's blocks, most common first, with block states counted together.
pub fn block_counts(v: &Voxels) -> Vec<BlockCount> {
    let per_entry = v.block_counts();
    let mut by_name: Vec<BlockCount> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, &count) in per_entry.iter().enumerate() {
        let name = block_name(&v.names[i]);
        if count == 0 || matches!(name.as_str(), "air" | "cave_air" | "void_air") {
            continue;
        }
        match at.get(&name) {
            Some(&k) => by_name[k].count += count,
            None => {
                at.insert(name.clone(), by_name.len());
                by_name.push(BlockCount { name, count, color: v.colors.get(i).copied().unwrap_or([128, 128, 128]) });
            }
        }
    }
    by_name.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    by_name
}

/// A palette name as X-ray lists it: no `minecraft:`, no block state.
pub fn block_name(raw: &str) -> String {
    let n = raw.strip_prefix("minecraft:").unwrap_or(raw);
    let n = n.split('[').next().unwrap_or(n);
    // 1.8 slabs carry their half (`stone_brick_slab_top`): one slab either way.
    n.strip_suffix("_top").or_else(|| n.strip_suffix("_bottom")).filter(|b| b.ends_with("_slab")).unwrap_or(n).to_string()
}

/// What X-ray hides until someone chooses: the blocks the map is mostly
/// made of, whatever they are. The most common go first, each at least 2% of
/// the world, until four fifths of it is hidden. Wool stays: it's usually
/// what people are looking for.
pub fn xray_auto(counts: &[BlockCount]) -> std::collections::BTreeSet<String> {
    let total: u64 = counts.iter().map(|c| c.count).sum();
    let mut hidden = std::collections::BTreeSet::new();
    let mut so_far = 0u64;
    for c in counts {
        if total == 0 || so_far * 5 >= total * 4 || c.count * 50 < total {
            break;
        }
        if c.name.ends_with("_wool") || c.name == "wool" {
            continue;
        }
        hidden.insert(c.name.clone());
        so_far += c.count;
    }
    hidden
}

/// The six face directions: normal, and the two in-plane axes (u, v) whose
/// cross product points along the normal, so quads wind counter-clockwise.
const FACES: [([i32; 3], [i32; 3], [i32; 3], f32); 6] = [
    ([0, 1, 0], [0, 0, 1], [1, 0, 0], 1.0),   // top
    ([0, -1, 0], [1, 0, 0], [0, 0, 1], 0.55), // bottom
    ([0, 0, -1], [0, 1, 0], [1, 0, 0], 0.80), // north
    ([0, 0, 1], [1, 0, 0], [0, 1, 0], 0.80),  // south
    ([1, 0, 0], [0, 1, 0], [0, 0, 1], 0.68),  // east
    ([-1, 0, 0], [0, 0, 1], [0, 1, 0], 0.68), // west
];

/// Brightness of a face by the way it points, like Minecraft's fixed lighting.
fn light_of(n: [f32; 3]) -> f32 {
    let up = if n[1] > 0. { 1.0 } else { 0.55 };
    n[0] * n[0] * 0.68 + n[2] * n[2] * 0.80 + n[1] * n[1] * up
}

/// Vertical extent of a block inside its cell: slabs are half height.
fn extent(name: &str) -> (f32, f32) {
    if name.ends_with("_bottom") {
        (0., 0.5)
    } else if name.ends_with("_top") {
        (0.5, 1.)
    } else {
        (0., 1.)
    }
}

fn hash(x: i32, y: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663) ^ (z as u32).wrapping_mul(83_492_791);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^ (h >> 15)
}

/// Faces collected for the mesh.
struct Out {
    vertices: Vec<Vertex>,
    opaque: Vec<u32>,
    translucent: Vec<u32>,
}

impl Out {
    /// One quad, corners counter-clockwise; `ao` is 0 (darkest) to 3 per corner.
    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, pos: [[f32; 3]; 4], uv: Option<[[f32; 2]; 4]>, layer: u32, tint: [u8; 3], base: [u8; 3], light: f32, ao: [u8; 4], blend: bool) {
        let start = self.vertices.len() as u32;
        for k in 0..4 {
            let flat = light * [0.52, 0.68, 0.84, 1.0][ao[k] as usize];
            let color = [0, 1, 2].map(|j| (base[j] as f32 * flat).min(255.) as u8);
            // Textures carry their own variation; a little brighter than flat colours.
            let lit = light * [0.55, 0.7, 0.85, 1.0][ao[k] as usize] * 1.18;
            let t = [0, 1, 2].map(|j| (tint[j] as f32 * lit).min(255.) as u8);
            self.vertices.push(Vertex { pos: pos[k], color: [color[0], color[1], color[2], 255], uv: uv.map(|u| u[k]).unwrap_or([-1., -1.]), tint: [t[0], t[1], t[2], 255], layer });
        }
        let list = if blend { &mut self.translucent } else { &mut self.opaque };
        // Flip the diagonal so occlusion gradients don't streak.
        if ao[0] as u32 + ao[2] as u32 >= ao[1] as u32 + ao[3] as u32 {
            list.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
        } else {
            list.extend_from_slice(&[start + 1, start + 2, start + 3, start + 1, start + 3, start]);
        }
    }
}

/// Corner ambient occlusion for a face of the cell at `x,y,z` pointing along `face`:
/// `corner` gives each corner's side (-1 or 1) along the face's u and v axes.
fn corner_ao(v: &Voxels, solid: &dyn Fn(u16) -> bool, x: i32, y: i32, z: i32, face: usize, su: i32, sv: i32) -> u8 {
    let (n, du, dv, _) = FACES[face];
    let (ax, ay, az) = (x + n[0], y + n[1], z + n[2]);
    let occ = |a: i32, b: i32| solid(v.get(ax + du[0] * a + dv[0] * b, ay + du[1] * a + dv[1] * b, az + du[2] * a + dv[2] * b));
    let (s1, s2, c) = (occ(su, 0), occ(0, sv), occ(su, sv));
    if s1 && s2 { 0 } else { 3 - (s1 as u8 + s2 as u8 + c as u8) }
}

/// Builds the mesh of every visible face: block models and textures when
/// `atlas` is given, else flat-coloured cubes.
pub fn build_terrain(v: &Voxels, atlas: Option<Arc<BlockTextures>>) -> TerrainMesh {
    build_terrain_hiding(v, atlas, None, None)
}

/// As `build_terrain`, treating the palette entries marked in `hidden` as air.
/// Hidden blocks that show again inside some boxes: X-ray's hill displays,
/// whose wool shows while the same wool elsewhere stays hidden.
pub struct Reveal {
    /// Per palette entry: may show inside a box.
    pub blocks: Vec<bool>,
    /// Inclusive block bounds, min and max.
    pub boxes: Vec<([i32; 3], [i32; 3])>,
}

impl Reveal {
    fn shows(&self, b: usize, x: i32, y: i32, z: i32) -> bool {
        self.blocks.get(b).copied().unwrap_or(false) && self.boxes.iter().any(|(lo, hi)| (lo[0]..=hi[0]).contains(&x) && (lo[1]..=hi[1]).contains(&y) && (lo[2]..=hi[2]).contains(&z))
    }
}

pub fn build_terrain_hiding(v: &Voxels, atlas: Option<Arc<BlockTextures>>, hidden: Option<&[bool]>, reveal: Option<&Reveal>) -> TerrainMesh {
    let hides = |b: usize| hidden.is_some_and(|h| h.get(b).copied().unwrap_or(false));
    let mut out = Out { vertices: Vec::new(), opaque: Vec::new(), translucent: Vec::new() };
    let kinds = &v.kinds;
    let extents: Vec<(f32, f32)> = v.names.iter().map(|n| extent(n)).collect();
    // A full cube of opaque pixels hides the faces of its neighbours.
    let occludes: Vec<bool> = (0..v.names.len())
        .map(|b| if hides(b) { false } else { match atlas.as_ref().and_then(|a| a.looks.get(b).cloned().flatten()) {
            Some(look) => match &*look {
                Look::Cube(f) => kinds[b] != RenderKind::Liquid && f.iter().all(|f| atlas.as_ref().is_some_and(|a| a.alpha_of(f.layer) == Alpha::Opaque)),
                _ => false,
            },
            None => kinds[b] == RenderKind::Opaque,
        } })
        .collect();
    let solid = |b: u16| occludes[b as usize];
    // Block states as stored by modern worlds, per palette entry.
    let stored: Vec<Vec<(String, String)>> = v
        .names
        .iter()
        .enumerate()
        .map(|(i, _)| v.props.get(i).map(|p| p.split(',').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()).unwrap_or_default())
        .collect();
    let mut quads: Vec<&Quad> = Vec::new();

    for (&(cx, cz), chunk) in &v.chunks {
        for (si, section) in chunk.sections.iter().enumerate() {
            let Some(section) = section else { continue };
            let base_y = v.min_y + si as i32 * 16;
            for i in 0..4096usize {
                let b = section[i];
                if b == 0 {
                    continue;
                }
                let kind = kinds[b as usize];
                if kind == RenderKind::Invisible {
                    continue;
                }
                let (lx, lz, ly) = ((i & 15) as i32, ((i >> 4) & 15) as i32, (i >> 8) as i32);
                let (x, y, z) = (cx * 16 + lx, base_y + ly, cz * 16 + lz);
                if hides(b as usize) && !reveal.is_some_and(|r| r.shows(b as usize, x, y, z)) {
                    continue;
                }
                let base = v.colors[b as usize];
                let look: Option<&Look> = atlas.as_ref().and_then(|a| a.looks.get(b as usize).and_then(|l| l.as_deref()));
                let cube = match look {
                    Some(Look::Cube(f)) => Some(Some(*f)),
                    // No texture: a flat-coloured cube for solid kinds, nothing for small things.
                    None if matches!(kind, RenderKind::Opaque | RenderKind::SeeThrough | RenderKind::Liquid) => Some(None),
                    None => continue,
                    Some(_) => None,
                };
                if let Some(faces) = cube {
                    let (y0, mut y1) = if faces.is_some() && kind != RenderKind::Liquid { (0., 1.) } else { extents[b as usize] };
                    if kind == RenderKind::Liquid && kinds[v.get(x, y + 1, z) as usize] != RenderKind::Liquid {
                        y1 = 0.875;
                    }
                    let jitter = if faces.is_some() { 1. } else { 0.94 + (hash(x, y, z) % 1000) as f32 / 1000. * 0.08 };
                    for (face, &(n, du, dv, light)) in FACES.iter().enumerate() {
                        let nb = v.get(x + n[0], y + n[1], z + n[2]);
                        // Faces not flush with the cell edge (slab tops, water) always show.
                        let flush = match face {
                            0 => y1 >= 1.,
                            1 => y0 <= 0.,
                            _ => true,
                        };
                        let visible = !flush
                            || match kind {
                                RenderKind::Liquid => !solid(nb) && kinds[nb as usize] != RenderKind::Liquid,
                                // See-through cubes (glass, leaves) hide the faces they share with their own kind,
                                // unless that neighbour isn't drawn (a revealed block beside the same block hidden).
                                _ => !solid(nb) && (solid(b) || nb != b || (hides(b as usize) && !reveal.is_some_and(|r| r.shows(nb as usize, x + n[0], y + n[1], z + n[2])))),
                            };
                        if !visible {
                            continue;
                        }
                        let ao = [(-1, -1), (1, -1), (1, 1), (-1, 1)].map(|(su, sv)| corner_ao(v, &solid, x, y, z, face, su, sv));
                        let origin = [
                            x as f32 + if n[0] > 0 { 1. } else { 0. },
                            y as f32 + if n[1] > 0 { y1 } else if n[1] < 0 { y0 } else { 0. },
                            z as f32 + if n[2] > 0 { 1. } else { 0. },
                        ];
                        // Side faces span the block's own height.
                        let span = |axis: [i32; 3]| -> [f32; 3] { if axis[1] != 0 { [0., y1 - y0, 0.] } else { [axis[0] as f32, 0., axis[2] as f32] } };
                        let (su, sv) = (span(du), span(dv));
                        let lift = if n[1] == 0 { y0 } else { 0. };
                        let corners = [(0., 0.), (1., 0.), (1., 1.), (0., 1.)];
                        let pos = corners.map(|(a, c)| [origin[0] + su[0] * a + sv[0] * c, origin[1] + lift + su[1] * a + sv[1] * c, origin[2] + su[2] * a + sv[2] * c]);
                        // Sides keep the texture's top at the block's top.
                        let uv = corners.map(|(a, c)| match face {
                            0 => [c, a],
                            1 => [a, c],
                            2 | 4 => [c, 1. - (y0 + a * (y1 - y0))],
                            _ => [a, 1. - (y0 + c * (y1 - y0))],
                        });
                        match faces {
                            Some(f) => {
                                let blend = atlas.as_ref().is_some_and(|a| a.alpha_of(f[face].layer) == Alpha::Translucent);
                                out.quad(pos, Some(uv), f[face].layer, f[face].tint, base, light, ao, blend);
                            }
                            None => out.quad(pos, None, 0, [255; 3], base, light * jitter, ao, false),
                        }
                    }
                    continue;
                }
                // Any other shape: the model's quads for this block's state.
                let Some(look) = look else { continue };
                let atlas = atlas.as_ref().expect("a look implies textures");
                // The stored state, filled out with what neighbours tell (1.8 worlds store little).
                let mut props: Vec<(&str, &str)> = stored[b as usize].iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                let inferred = infer_state(v, &solid, b, x, y, z, &props);
                for (k, val) in &inferred {
                    if !props.iter().any(|(pk, _)| pk == k) {
                        props.push((k, val.as_str()));
                    }
                }
                quads.clear();
                look.quads(&props, &mut quads);
                for q in &quads {
                    if let Some(c) = q.cull {
                        let n = FACES[c].0;
                        if solid(v.get(x + n[0], y + n[1], z + n[2])) {
                            continue;
                        }
                    }
                    let pos = q.pos.map(|p| [x as f32 + p[0], y as f32 + p[1], z as f32 + p[2]]);
                    // Faces on the cell's edge get corner shading like cubes.
                    let ao = match dir_of(q) {
                        Some(face) => {
                            let (_, du, dv, _) = FACES[face];
                            let side = |p: &[f32; 3], axis: [i32; 3]| {
                                let i = axis.iter().position(|&a| a != 0).unwrap_or(0);
                                if p[i] < 0.5 { -1 } else { 1 }
                            };
                            q.pos.map(|p| corner_ao(v, &solid, x, y, z, face, side(&p, du), side(&p, dv)))
                        }
                        None => [3; 4],
                    };
                    let blend = atlas.alpha_of(q.tex.layer) == Alpha::Translucent;
                    out.quad(pos, Some(q.uv), q.tex.layer, q.tex.tint, base, light_of(q.normal), ao, blend);
                }
            }
        }
    }
    TerrainMesh { vertices: out.vertices, indices: out.opaque, translucent: out.translucent, atlas }
}

/// The face a quad lies on, if it's flat against one side of its cell.
fn dir_of(q: &Quad) -> Option<usize> {
    let face = DIR_VEC.iter().position(|d| (0..3).all(|i| (d[i] - q.normal[i]).abs() < 1e-3))?;
    let axis = (0..3).find(|&i| DIR_VEC[face][i] != 0.)?;
    let edge = if DIR_VEC[face][axis] > 0. { 1. } else { 0. };
    q.pos.iter().all(|p| (p[axis] - edge).abs() < 1e-4).then_some(face)
}

/// A block's state worked out from its neighbours, for 1.8 worlds (which
/// don't store one): fence and pane connections, which wall a ladder or torch
/// hangs on, slab halves, and the top half of doors and tall plants.
fn infer_state(v: &Voxels, solid: &dyn Fn(u16) -> bool, b: u16, x: i32, y: i32, z: i32, known: &[(&str, &str)]) -> Vec<(&'static str, String)> {
    let name = v.names[b as usize].as_str();
    let n = block_of(name);
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for (suffix, half) in [("_top", "top"), ("_bottom", "bottom"), ("_double", "double")] {
        if name.ends_with(suffix) && n != name {
            out.push(("type", half.into()));
        }
    }
    let family = |s: &str| -> u8 {
        if s.contains("fence") && !s.contains("gate") {
            1
        } else if s.contains("pane") || s.contains("iron_bars") {
            2
        } else if s.ends_with("_wall") {
            3
        } else {
            0
        }
    };
    let name_at = |dx: i32, dy: i32, dz: i32| block_of(&v.names[v.get(x + dx, y + dy, z + dz) as usize]).to_string();
    let solid_at = |dx: i32, dy: i32, dz: i32| solid(v.get(x + dx, y + dy, z + dz));
    let sides = [("north", 0, -1), ("south", 0, 1), ("east", 1, 0), ("west", -1, 0)];
    let fam = family(n);
    if fam != 0 {
        for (side, dx, dz) in sides {
            let other = name_at(dx, 0, dz);
            let joins = solid_at(dx, 0, dz) || family(&other) == fam || fam == 1 && other.contains("fence_gate") || fam == 3 && family(&other) == 1;
            out.push((side, if joins { "true" } else { "false" }.into()));
        }
        if fam == 3 {
            out.push(("up", "true".into()));
        }
    }
    // Things hung on a wall face away from it.
    let hung = n.contains("ladder") || n.contains("wall_torch") || n.contains("wall_sign") || n.contains("wall_banner") || n.ends_with("wall_head") || n.ends_with("wall_skull");
    if hung {
        for (facing, dx, dz) in [("north", 0, 1), ("south", 0, -1), ("west", 1, 0), ("east", -1, 0)] {
            if solid_at(dx, 0, dz) {
                out.push(("facing", facing.into()));
                break;
            }
        }
    }
    // Two chests side by side make a double chest; "left" has its other half clockwise of its facing.
    if n.ends_with("chest") && n != "ender_chest" {
        let facing = known.iter().find(|(k, _)| *k == "facing").map(|(_, f)| *f).unwrap_or("north");
        let (dx, dz) = match facing {
            "east" => (0, 1),
            "south" => (-1, 0),
            "west" => (0, -1),
            _ => (1, 0),
        };
        let kind = if name_at(dx, 0, dz) == n {
            "left"
        } else if name_at(-dx, 0, -dz) == n {
            "right"
        } else {
            "single"
        };
        out.push(("type", kind.into()));
    }
        if n == "vine" {
        for (side, dx, dz) in sides {
            out.push((side, solid_at(dx, 0, dz).to_string()));
        }
        out.push(("up", solid_at(0, 1, 0).to_string()));
    }
    let two_high = n.contains("door") && !n.contains("trapdoor") || matches!(n, "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony" | "tall_seagrass");
    if two_high {
        out.push(("half", if name_at(0, -1, 0) == n { "upper" } else { "lower" }.into()));
    }
    out
}

/// Finite bounds for drawing a shape: infinite sides are clipped to `limit`.
pub fn shape_box(shape: &Shape, limit: (Vec3, Vec3)) -> (Vec3, Vec3) {
    let clamp = |v: f64, lo: f32, hi: f32| if v.is_finite() { v as f32 } else if v > 0. { hi } else { lo };
    let (lo, hi) = limit;
    match *shape {
        Shape::Cuboid { min, max } => {
            let a = Vec3::new(clamp(min[0], lo.x, hi.x), clamp(min[1], lo.y, hi.y), clamp(min[2], lo.z, hi.z));
            let b = Vec3::new(clamp(max[0], lo.x, hi.x), clamp(max[1], lo.y, hi.y), clamp(max[2], lo.z, hi.z));
            (a.min(b), a.max(b))
        }
        Shape::Rectangle { min, max } => {
            let a = Vec3::new(clamp(min[0], lo.x, hi.x), lo.y, clamp(min[1], lo.z, hi.z));
            let b = Vec3::new(clamp(max[0], lo.x, hi.x), hi.y, clamp(max[1], lo.z, hi.z));
            (a.min(b), a.max(b))
        }
        Shape::Circle { center, radius } => {
            let r = clamp(radius, 0., (hi - lo).max_element());
            (Vec3::new(center[0] as f32 - r, lo.y, center[1] as f32 - r), Vec3::new(center[0] as f32 + r, hi.y, center[1] as f32 + r))
        }
        Shape::Cylinder { base, radius, height } => {
            let r = clamp(radius, 0., (hi - lo).max_element());
            let b = Vec3::new(base[0] as f32, clamp(base[1], lo.y, hi.y), base[2] as f32);
            let top = if height.is_finite() { b.y + height as f32 } else { hi.y };
            (Vec3::new(b.x - r, b.y.min(top), b.z - r), Vec3::new(b.x + r, b.y.max(top), b.z + r))
        }
        Shape::Sphere { origin, radius } => {
            let r = clamp(radius, 0., (hi - lo).max_element());
            let o = Vec3::new(origin[0] as f32, origin[1] as f32, origin[2] as f32);
            (o - Vec3::splat(r), o + Vec3::splat(r))
        }
        Shape::Block(p) => {
            let a = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
            (a, a + Vec3::ONE)
        }
        Shape::Point(p) => {
            let a = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
            (a - Vec3::new(0.3, 0., 0.3), a + Vec3::new(0.3, 1.8, 0.3))
        }
    }
}

fn push_quad(out: &mut Vec<Vertex>, c: [Vec3; 4], color: [u8; 4]) {
    for i in [0, 1, 2, 0, 2, 3] {
        out.push(Vertex::flat(c[i].into(), color));
    }
}

pub fn push_line(out: &mut Vec<Vertex>, a: Vec3, b: Vec3, color: [u8; 4]) {
    out.push(Vertex::flat(a.into(), color));
    out.push(Vertex::flat(b.into(), color));
}

/// Adds a translucent shape (triangles) and its outline (line pairs).
pub fn push_shape(tris: &mut Vec<Vertex>, lines: &mut Vec<Vertex>, shape: &Shape, limit: (Vec3, Vec3), rgb: [u8; 3], fill_alpha: u8, line_alpha: u8) {
    let fill = [rgb[0], rgb[1], rgb[2], fill_alpha];
    let edge = [rgb[0], rgb[1], rgb[2], line_alpha];
    let round = |center: Vec3, r: f32, y0: f32, y1: f32, tris: &mut Vec<Vertex>, lines: &mut Vec<Vertex>| {
        let n = 40;
        let at = |i: usize, y: f32| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            Vec3::new(center.x + r * a.cos(), y, center.z + r * a.sin())
        };
        for i in 0..n {
            let (p0, p1, p2, p3) = (at(i, y0), at(i + 1, y0), at(i + 1, y1), at(i, y1));
            push_quad(tris, [p0, p1, p2, p3], fill);
            for (a, b) in [(at(i, y0), at(i + 1, y0)), (at(i, y1), at(i + 1, y1))] {
                push_line(lines, a, b, edge);
            }
            // Caps as fans.
            for (y, flip) in [(y0, false), (y1, true)] {
                let c = Vec3::new(center.x, y, center.z);
                let (a, b) = (at(i, y), at(i + 1, y));
                let tri = if flip { [c, b, a] } else { [c, a, b] };
                for p in tri {
                    tris.push(Vertex::flat(p.into(), fill));
                }
            }
        }
        for i in (0..n).step_by(n / 4) {
            push_line(lines, at(i, y0), at(i, y1), edge);
        }
    };
    match *shape {
        Shape::Circle { .. } | Shape::Cylinder { .. } => {
            let (lo, hi) = shape_box(shape, limit);
            let center = (lo + hi) / 2.;
            round(center, (hi.x - lo.x) / 2., lo.y, hi.y, tris, lines);
        }
        Shape::Sphere { .. } => {
            let (lo, hi) = shape_box(shape, limit);
            let c = (lo + hi) / 2.;
            let r = (hi.x - lo.x) / 2.;
            let (rings, segs) = (14, 28);
            let at = |i: usize, j: usize| {
                let th = i as f32 / rings as f32 * std::f32::consts::PI;
                let ph = j as f32 / segs as f32 * std::f32::consts::TAU;
                c + Vec3::new(th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin()) * r
            };
            for i in 0..rings {
                for j in 0..segs {
                    push_quad(tris, [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)], fill);
                }
            }
            for j in 0..segs {
                let ph = j as f32 / segs as f32 * std::f32::consts::TAU;
                let ph2 = (j + 1) as f32 / segs as f32 * std::f32::consts::TAU;
                push_line(lines, c + Vec3::new(ph.cos(), 0., ph.sin()) * r, c + Vec3::new(ph2.cos(), 0., ph2.sin()) * r, edge);
                push_line(lines, c + Vec3::new(ph.cos(), ph.sin(), 0.) * r, c + Vec3::new(ph2.cos(), ph2.sin(), 0.) * r, edge);
                push_line(lines, c + Vec3::new(0., ph.sin(), ph.cos()) * r, c + Vec3::new(0., ph2.sin(), ph2.cos()) * r, edge);
            }
        }
        _ => {
            let (a, b) = shape_box(shape, limit);
            let p = |x: bool, y: bool, z: bool| Vec3::new(if x { b.x } else { a.x }, if y { b.y } else { a.y }, if z { b.z } else { a.z });
            let faces = [
                [p(false, true, false), p(false, true, true), p(true, true, true), p(true, true, false)],
                [p(false, false, false), p(true, false, false), p(true, false, true), p(false, false, true)],
                [p(false, false, false), p(false, true, false), p(true, true, false), p(true, false, false)],
                [p(false, false, true), p(true, false, true), p(true, true, true), p(false, true, true)],
                [p(true, false, false), p(true, true, false), p(true, true, true), p(true, false, true)],
                [p(false, false, false), p(false, false, true), p(false, true, true), p(false, true, false)],
            ];
            for f in faces {
                push_quad(tris, f, fill);
            }
            let corners = |y: bool| [p(false, y, false), p(true, y, false), p(true, y, true), p(false, y, true)];
            for y in [false, true] {
                let c = corners(y);
                for i in 0..4 {
                    push_line(lines, c[i], c[(i + 1) % 4], edge);
                }
            }
            for c in corners(false) {
                push_line(lines, c, Vec3::new(c.x, b.y, c.z), edge);
            }
        }
    }
}

/// Lines along chunk borders, on a horizontal plane.
pub fn chunk_grid(v: &Voxels, y: f32, color: [u8; 4]) -> Vec<Vertex> {
    let mut out = Vec::new();
    for &(cx, cz) in v.chunks.keys() {
        let (x0, z0) = ((cx * 16) as f32, (cz * 16) as f32);
        // Each chunk draws its north and west edges, plus south/east where no neighbour does.
        push_line(&mut out, Vec3::new(x0, y, z0), Vec3::new(x0 + 16., y, z0), color);
        push_line(&mut out, Vec3::new(x0, y, z0), Vec3::new(x0, y, z0 + 16.), color);
        if !v.chunks.contains_key(&(cx, cz + 1)) {
            push_line(&mut out, Vec3::new(x0, y, z0 + 16.), Vec3::new(x0 + 16., y, z0 + 16.), color);
        }
        if !v.chunks.contains_key(&(cx + 1, cz)) {
            push_line(&mut out, Vec3::new(x0 + 16., y, z0), Vec3::new(x0 + 16., y, z0 + 16.), color);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_point_outward() {
        for (n, du, dv, _) in FACES {
            let cross = [du[1] * dv[2] - du[2] * dv[1], du[2] * dv[0] - du[0] * dv[2], du[0] * dv[1] - du[1] * dv[0]];
            assert_eq!(cross, n, "u × v must equal the normal for counter-clockwise winding");
        }
    }

    /// A 16×16×16 cube of stone with one block of wool buried in the middle.
    fn buried_wool() -> Voxels {
        use pgm_world::voxels::{RenderKind, VoxelChunk};
        let mut section = Box::new([1u16; 4096]);
        section[8 << 8 | 8 << 4 | 8] = 2;
        let mut v = Voxels { min_y: 0, section_count: 1, names: vec!["air".into(), "minecraft:stone".into(), "minecraft:red_wool".into()], props: vec![String::new(); 3], colors: vec![[0; 3], [128; 3], [200, 0, 0]], kinds: vec![RenderKind::Invisible, RenderKind::Opaque, RenderKind::Opaque], ..Default::default() };
        v.chunks.insert((0, 0), VoxelChunk { sections: vec![Some(section)] });
        v
    }

    #[test]
    fn xray_shows_what_stone_hides() {
        let v = buried_wool();
        let faces = |m: &TerrainMesh| m.indices.len() / 6;
        // Normally only the cube's outside shows: 6 sides of 16×16.
        assert_eq!(faces(&build_terrain(&v, None)), 6 * 256);
        // X-ray takes the stone away: just the wool's six faces.
        let counts = block_counts(&v);
        assert_eq!(counts[0].name, "stone");
        assert_eq!(block_name("spruce_slab_bottom"), "spruce_slab");
        assert_eq!(block_name("minecraft:stone_brick_slab[type=top]"), "stone_brick_slab");
        let auto = xray_auto(&counts);
        assert!(auto.contains("stone") && !auto.iter().any(|n| n.contains("wool")), "{auto:?}");
        let hidden: Vec<bool> = v.names.iter().map(|n| auto.contains(&block_name(n))).collect();
        assert_eq!(faces(&build_terrain_hiding(&v, None, Some(&hidden), None)), 6);
        // Hidden stone shows again inside a box: here one block beside the wool.
        let reveal = Reveal { blocks: vec![false, true, false], boxes: vec![([0, 0, 0], [0, 0, 0])] };
        assert_eq!(faces(&build_terrain_hiding(&v, None, Some(&hidden), Some(&reveal))), 12);
    }

    #[test]
    fn xray_hides_what_a_map_is_mostly_made_of() {
        let c = |name: &str, count: u64| BlockCount { name: name.into(), count, color: [0; 3] };
        // A built map: quartz and stone bricks make most of it; the details stay.
        let built = [c("quartz_block", 500), c("stone_bricks", 300), c("red_wool", 120), c("glass", 50), c("oak_planks", 20), c("gold_block", 10)];
        let auto = xray_auto(&built);
        assert_eq!(auto.into_iter().collect::<Vec<_>>(), ["quartz_block", "stone_bricks"]);
        // Small amounts are never hidden, however many there are.
        assert!(xray_auto(&[c("a", 10), c("b", 10)]).len() == 2);
        assert!(xray_auto(&[c("a", 1000), c("b", 10)]).len() == 1);
    }
}
