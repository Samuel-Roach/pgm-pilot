//! Finding what the mouse points at: blocks (a voxel walk along the ray) and
//! region shapes (ray against their bounds).

use glam::{IVec3, Vec3};
use pgm_world::voxels::{RenderKind, Voxels};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub block: IVec3,
    /// The face that was hit, pointing out of the block.
    pub normal: IVec3,
    pub t: f32,
}

impl Hit {
    /// The empty cell in front of the face that was hit.
    pub fn adjacent(&self) -> IVec3 {
        self.block + self.normal
    }
}

/// Where a ray enters and leaves a box, if it does.
pub fn ray_box(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<(f32, f32)> {
    let inv = dir.recip();
    let t0 = (min - origin) * inv;
    let t1 = (max - origin) * inv;
    let near = t0.min(t1).max_element();
    let far = t0.max(t1).min_element();
    (far >= near.max(0.)).then_some((near.max(0.), far))
}

/// Walks the ray through the block grid and returns the first block that is
/// drawn (thin blocks and air are skipped). Blocks above `slice_max` are cut away.
pub fn pick_block(v: &Voxels, origin: Vec3, dir: Vec3, slice_max: i32, max_t: f32) -> Option<Hit> {
    let (x0, z0, x1, z1) = v.bounds()?;
    let lo = Vec3::new(x0 as f32, v.min_y as f32, z0 as f32);
    let hi = Vec3::new(x1 as f32, (v.max_y().min(slice_max + 1)) as f32, z1 as f32);
    let (enter, exit) = ray_box(origin, dir, lo, hi)?;
    let start = origin + dir * (enter + 1e-4);
    let mut cell = start.floor().as_ivec3();
    let step = IVec3::new(dir.x.signum() as i32, dir.y.signum() as i32, dir.z.signum() as i32);
    let next = |c: i32, s: i32| if s > 0 { c as f32 + 1. } else { c as f32 };
    let mut t_max = Vec3::new(
        if dir.x != 0. { (next(cell.x, step.x) - start.x) / dir.x } else { f32::INFINITY },
        if dir.y != 0. { (next(cell.y, step.y) - start.y) / dir.y } else { f32::INFINITY },
        if dir.z != 0. { (next(cell.z, step.z) - start.z) / dir.z } else { f32::INFINITY },
    );
    let t_delta = Vec3::new(1. / dir.x.abs(), 1. / dir.y.abs(), 1. / dir.z.abs());
    // The face we entered through; at the start, the face of the box.
    let mut normal = IVec3::ZERO;
    let entry = origin + dir * enter;
    for (axis, (l, h)) in [(lo.x, hi.x), (lo.y, hi.y), (lo.z, hi.z)].into_iter().enumerate() {
        if (entry[axis] - l).abs() < 1e-3 {
            normal[axis] = -1;
        } else if (entry[axis] - h).abs() < 1e-3 {
            normal[axis] = 1;
        }
    }
    let mut t = enter;
    let limit = exit.min(max_t);
    while t <= limit {
        if cell.y <= slice_max {
            let b = v.get(cell.x, cell.y, cell.z);
            if b != 0 && !matches!(v.kind(b), RenderKind::Invisible | RenderKind::Thin) {
                return Some(Hit { block: cell, normal, t });
            }
        }
        let axis = if t_max.x < t_max.y && t_max.x < t_max.z { 0 } else if t_max.y < t_max.z { 1 } else { 2 };
        t = enter + t_max[axis];
        cell[axis] += step[axis];
        t_max[axis] += t_delta[axis];
        normal = IVec3::ZERO;
        normal[axis] = -step[axis];
    }
    None
}

/// Where the ray crosses the horizontal plane at height `y`.
pub fn ray_plane_y(origin: Vec3, dir: Vec3, y: f32) -> Option<Vec3> {
    if dir.y.abs() < 1e-6 {
        return None;
    }
    let t = (y - origin.y) / dir.y;
    (t > 0.).then(|| origin + dir * t)
}

/// Where the ray crosses the vertical plane through `p` that faces the camera.
pub fn ray_plane_facing(origin: Vec3, dir: Vec3, p: Vec3) -> Option<Vec3> {
    let n = Vec3::new(dir.x, 0., dir.z).normalize_or_zero();
    if n == Vec3::ZERO {
        return None;
    }
    let denom = dir.dot(n);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = (p - origin).dot(n) / denom;
    (t > 0.).then(|| origin + dir * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pgm_world::voxels::VoxelChunk;

    fn floor() -> Voxels {
        // One chunk with a stone floor at y = 4.
        let mut s = Box::new([0u16; 4096]);
        for z in 0..16 {
            for x in 0..16 {
                s[4 << 8 | z << 4 | x] = 1;
            }
        }
        let mut v = Voxels { min_y: 0, section_count: 1, names: vec!["air".into(), "stone".into()], kinds: vec![RenderKind::Invisible, RenderKind::Opaque], colors: vec![[0; 3]; 2], ..Default::default() };
        v.chunks.insert((0, 0), VoxelChunk { sections: vec![Some(s)] });
        v
    }

    #[test]
    fn hits_the_floor_from_above() {
        let v = floor();
        let hit = pick_block(&v, Vec3::new(3.5, 40., 7.5), Vec3::new(0., -1., 0.), 100, 1000.).unwrap();
        assert_eq!(hit.block, IVec3::new(3, 4, 7));
        assert_eq!(hit.normal, IVec3::new(0, 1, 0));
        assert_eq!(hit.adjacent(), IVec3::new(3, 5, 7));
        // At an angle, from outside the chunk.
        let o = Vec3::new(-10., 20., 8.5);
        let d = (Vec3::new(6.5, 5., 8.5) - o).normalize();
        let hit = pick_block(&v, o, d, 100, 1000.).unwrap();
        assert_eq!(hit.block.y, 4);
        assert_eq!(hit.normal, IVec3::new(0, 1, 0));
        // Cutting the view below the floor sees nothing.
        assert!(pick_block(&v, Vec3::new(3.5, 40., 7.5), Vec3::new(0., -1., 0.), 3, 1000.).is_none());
    }

    #[test]
    fn side_hit_normal() {
        let v = floor();
        let hit = pick_block(&v, Vec3::new(-5., 4.5, 3.5), Vec3::new(1., 0., 0.), 100, 1000.).unwrap();
        assert_eq!(hit.block, IVec3::new(0, 4, 3));
        assert_eq!(hit.normal, IVec3::new(-1, 0, 0));
    }
}
