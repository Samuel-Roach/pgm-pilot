//! An orbit camera: it circles a target point, which pans with the view.
//! Minecraft axes: +x east, +y up, +z south.

use glam::{Mat4, Vec2, Vec3, Vec4Swizzles as _};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    /// Radians; 0 looks north (the camera sits south of the target).
    pub yaw: f32,
    /// Radians above the horizon; π/2 looks straight down.
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
}

/// Fixed views from the Layers panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Free,
    Top,
    North,
    South,
    East,
    West,
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::Free, Preset::Top, Preset::North, Preset::South, Preset::East, Preset::West];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Free => "Free 3D",
            Preset::Top => "Top",
            Preset::North => "North",
            Preset::South => "South",
            Preset::East => "East",
            Preset::West => "West",
        }
    }
}

impl Camera {
    pub fn new() -> Self {
        Camera { target: Vec3::ZERO, yaw: 0.6, pitch: 0.75, distance: 120., fov_y: 50f32.to_radians() }
    }

    pub fn offset(&self) -> Vec3 {
        Vec3::new(self.pitch.cos() * self.yaw.sin(), self.pitch.sin(), self.pitch.cos() * self.yaw.cos()) * self.distance
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.offset()
    }

    fn near_far(&self) -> (f32, f32) {
        ((self.distance * 0.01).clamp(0.05, 5.), self.distance * 4. + 1500.)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let (near, far) = self.near_far();
        let proj = Mat4::perspective_rh(self.fov_y, aspect.max(0.01), near, far);
        proj * Mat4::look_at_rh(self.eye(), self.target, Vec3::Y)
    }

    /// The ray through a point of the view (`p` in pixels, `size` the view size).
    pub fn ray(&self, p: Vec2, size: Vec2) -> (Vec3, Vec3) {
        let ndc = Vec2::new(p.x / size.x * 2. - 1., 1. - p.y / size.y * 2.);
        let inv = self.view_proj(size.x / size.y).inverse();
        let near = inv * ndc.extend(0.).extend(1.);
        let far = inv * ndc.extend(1.).extend(1.);
        let (near, far) = (near.xyz() / near.w, far.xyz() / far.w);
        (near, (far - near).normalize())
    }

    /// Where a world point lands in the view, or `None` when it is behind the camera.
    pub fn project(&self, p: Vec3, size: Vec2) -> Option<Vec2> {
        let clip = self.view_proj(size.x / size.y) * p.extend(1.);
        if clip.w <= 0.001 {
            return None;
        }
        let ndc = clip.xyz() / clip.w;
        Some(Vec2::new((ndc.x + 1.) / 2. * size.x, (1. - ndc.y) / 2. * size.y))
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-1.4, 1.5707);
    }

    /// Moves the target in the view plane by a number of pixels.
    pub fn pan(&mut self, dx: f32, dy: f32, view_height: f32) {
        let per_px = 2. * self.distance * (self.fov_y / 2.).tan() / view_height.max(1.);
        let forward = -self.offset().normalize();
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward);
        self.target += (-right * dx + up * dy) * per_px;
    }

    /// Moves over the map like walking: `forward` along the view's heading,
    /// `right` across it and `up` straight up, each −1 to 1, for `dt` seconds.
    /// Further out, it moves faster.
    pub fn walk(&mut self, forward: f32, right: f32, up: f32, dt: f32) {
        let ahead = Vec3::new(-self.yaw.sin(), 0., -self.yaw.cos());
        let side = ahead.cross(Vec3::Y);
        let speed = (self.distance * 0.9).clamp(8., 400.);
        let dir = ahead * forward + side * right + Vec3::Y * up;
        if dir.length_squared() > 0. {
            self.target += dir.normalize() * speed * dt;
        }
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance / factor).clamp(3., 3000.);
    }

    pub fn apply(&mut self, preset: Preset) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let (yaw, pitch) = match preset {
            Preset::Free => (0.6, 0.75),
            Preset::Top => (0., 1.5707),
            Preset::North => (0., 0.45),
            Preset::South => (PI, 0.45),
            Preset::East => (-FRAC_PI_2, 0.45),
            Preset::West => (FRAC_PI_2, 0.45),
        };
        self.yaw = yaw;
        self.pitch = pitch;
    }

    /// Frames a box so it fills most of the view.
    pub fn frame(&mut self, min: Vec3, max: Vec3) {
        self.target = (min + max) / 2.;
        let radius = ((max - min).length() / 2.).max(4.);
        self.distance = (radius / (self.fov_y / 2.).tan() * 0.8).clamp(3., 3000.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_hits_what_project_shows() {
        let cam = Camera::new();
        let size = Vec2::new(800., 600.);
        let p = Vec3::new(10., 5., -20.);
        let s = cam.project(p, size).unwrap();
        let (o, d) = cam.ray(s, size);
        // The point lies on the ray.
        let t = (p - o).dot(d);
        assert!((o + d * t - p).length() < 0.05, "{:?}", o + d * t);
        // The target is in the middle of the view.
        let c = cam.project(cam.target, size).unwrap();
        assert!((c - size / 2.).length() < 0.01);
    }
}
