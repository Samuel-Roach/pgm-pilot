//! Meshes for the 3D view: the world's visible block faces, with simple
//! ambient occlusion, and the translucent shapes of regions.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use pgm_world::voxels::{RenderKind, Voxels};
use pgm_xml::model::Shape;

use crate::block_textures::BlockTextures;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    /// RGBA, 0–255: the flat colour, used by the schematic look and overlays.
    pub color: [u8; 4],
    /// Atlas coordinates, or negative for no texture.
    pub uv: [f32; 2],
    /// What the texture is multiplied by: lighting times biome tint.
    pub tint: [u8; 4],
}

impl Vertex {
    /// An untextured vertex, for overlays and lines.
    pub fn flat(pos: [f32; 3], color: [u8; 4]) -> Self {
        Vertex { pos, color, uv: [-1., -1.], tint: [255; 4] }
    }
}

pub struct TerrainMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Block textures from the Minecraft jar, when one was found.
    pub atlas: Option<BlockTextures>,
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

/// Builds the mesh of every visible face, textured when `atlas` is given.
pub fn build_terrain(v: &Voxels, atlas: Option<BlockTextures>) -> TerrainMesh {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let kinds = &v.kinds;
    let extents: Vec<(f32, f32)> = v.names.iter().map(|n| extent(n)).collect();
    let solid = |b: u16| kinds[b as usize] == RenderKind::Opaque;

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
                if matches!(kind, RenderKind::Invisible | RenderKind::Thin) {
                    continue;
                }
                let (lx, lz, ly) = ((i & 15) as i32, ((i >> 4) & 15) as i32, (i >> 8) as i32);
                let (x, y, z) = (cx * 16 + lx, base_y + ly, cz * 16 + lz);
                let (y0, mut y1) = extents[b as usize];
                if kind == RenderKind::Liquid && kinds[v.get(x, y + 1, z) as usize] != RenderKind::Liquid {
                    y1 = 0.875;
                }
                let base = v.colors[b as usize];
                let jitter = 0.94 + (hash(x, y, z) % 1000) as f32 / 1000. * 0.08;
                for (face, &(n, du, dv, light)) in FACES.iter().enumerate() {
                    let nb = v.get(x + n[0], y + n[1], z + n[2]);
                    let nk = kinds[nb as usize];
                    // Faces not flush with the cell edge (slab tops, water) always show.
                    let flush = match face {
                        0 => y1 >= 1.,
                        1 => y0 <= 0.,
                        _ => true,
                    };
                    let visible = !flush
                        || match kind {
                            RenderKind::Opaque => nk != RenderKind::Opaque,
                            RenderKind::SeeThrough => nk != RenderKind::Opaque && nb != b,
                            RenderKind::Liquid => !matches!(nk, RenderKind::Opaque | RenderKind::Liquid),
                            _ => false,
                        };
                    if !visible {
                        continue;
                    }
                    // Corner ambient occlusion from the layer the face looks into.
                    let (ax, ay, az) = (x + n[0], y + n[1], z + n[2]);
                    let occ = |du_s: i32, dv_s: i32| {
                        solid(v.get(ax + du[0] * du_s + dv[0] * dv_s, ay + du[1] * du_s + dv[1] * dv_s, az + du[2] * du_s + dv[2] * dv_s))
                    };
                    let corner_ao = |su: i32, sv: i32| -> u8 {
                        let s1 = occ(su, 0);
                        let s2 = occ(0, sv);
                        let c = occ(su, sv);
                        if s1 && s2 { 0 } else { 3 - (s1 as u8 + s2 as u8 + c as u8) }
                    };
                    let ao = [corner_ao(-1, -1), corner_ao(1, -1), corner_ao(1, 1), corner_ao(-1, 1)];
                    // Quad corners in (u, v) order: (0,0) (1,0) (1,1) (0,1).
                    let origin = [
                        x as f32 + if n[0] > 0 { 1. } else { 0. },
                        y as f32 + if n[1] > 0 { y1 } else if n[1] < 0 { y0 } else { 0. },
                        z as f32 + if n[2] > 0 { 1. } else { 0. },
                    ];
                    let span = |axis: [i32; 3]| -> [f32; 3] {
                        // Side faces span the block's own height.
                        if axis[1] != 0 { [0., y1 - y0, 0.] } else { [axis[0] as f32, 0., axis[2] as f32] }
                    };
                    let (su, sv) = (span(du), span(dv));
                    let lift = if n[1] == 0 { y0 } else { 0. };
                    let tex = atlas.as_ref().and_then(|t| t.faces.get(b as usize).copied().flatten().map(|f| (f[face], t.tiles as f32)));
                    let start = vertices.len() as u32;
                    for (k, (a, c)) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)].into_iter().enumerate() {
                        let shade = light * jitter * [0.52, 0.68, 0.84, 1.0][ao[k] as usize];
                        let color = [0, 1, 2].map(|j| (base[j] as f32 * shade).min(255.) as u8);
                        // Texture coordinates: sides keep the texture's top at the block's top,
                        // and slabs show the matching half.
                        let (tu, tv) = match face {
                            0 => (c, a),
                            1 => (a, c),
                            2 | 4 => (c, 1. - (y0 + a * (y1 - y0))),
                            _ => (a, 1. - (y0 + c * (y1 - y0))),
                        };
                        let (uv, tint) = match tex {
                            Some((f, tiles)) => {
                                let (tx, ty) = ((f.tile % tiles as u32) as f32, (f.tile / tiles as u32) as f32);
                                let inset = |t: f32| t.clamp(0.002, 0.998);
                                // Textures carry their own variation, so no jitter; a little brighter than flat colours.
                                let lit = light * [0.55, 0.7, 0.85, 1.0][ao[k] as usize] * 1.18;
                                let t = [0, 1, 2].map(|j| (f.tint[j] as f32 * lit).min(255.) as u8);
                                ([(tx + inset(tu)) / tiles, (ty + inset(tv)) / tiles], [t[0], t[1], t[2], 255])
                            }
                            None => ([-1., -1.], [255; 4]),
                        };
                        vertices.push(Vertex {
                            pos: [origin[0] + su[0] * a + sv[0] * c, origin[1] + lift + su[1] * a + sv[1] * c, origin[2] + su[2] * a + sv[2] * c],
                            color: [color[0], color[1], color[2], 255],
                            uv,
                            tint,
                        });
                    }
                    // Flip the diagonal so occlusion gradients don't streak.
                    if ao[0] as u32 + ao[2] as u32 >= ao[1] as u32 + ao[3] as u32 {
                        indices.extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
                    } else {
                        indices.extend_from_slice(&[start + 1, start + 2, start + 3, start + 1, start + 3, start]);
                    }
                }
            }
        }
    }
    TerrainMesh { vertices, indices, atlas }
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

fn push_line(out: &mut Vec<Vertex>, a: Vec3, b: Vec3, color: [u8; 4]) {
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
}
