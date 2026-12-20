//! Camera math shared by gizmos, mouse picking and the live view: world
//! points to screen pixels and back, matching the ray tracer's
//! `camera_dir` exactly so a gizmo sits on the voxel it marks.

use glam::{DVec3, Vec3};
use voxel_render::renderer::camera_basis;

#[derive(Clone, Copy, Debug)]
pub struct ViewCam {
    pub pos: DVec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    /// tan(hfov / 2)
    pub half: f32,
    /// Window size in physical pixels.
    pub size: (f32, f32),
}

impl ViewCam {
    /// The same camera tilted round its view direction (radians).
    pub fn rolled(mut self, roll: f32) -> Self {
        (self.forward, self.right, self.up) = voxel_render::renderer::rolled_basis_of(self.forward, self.right, self.up, roll);
        self
    }

    pub fn new(pos: DVec3, yaw: f32, pitch: f32, hfov: f32, size: (u32, u32)) -> Self {
        let (forward, right, up) = camera_basis(yaw, pitch);
        Self {
            pos,
            forward,
            right,
            up,
            half: (hfov * 0.5).tan(),
            size: (size.0.max(1) as f32, size.1.max(1) as f32),
        }
    }

    fn aspect(&self) -> f32 {
        self.size.0 / self.size.1
    }

    /// Physical pixel of a world point, or None when behind the camera.
    pub fn project(&self, p: DVec3) -> Option<(f32, f32)> {
        let d = (p - self.pos).as_vec3();
        let z = d.dot(self.forward);
        if z < 0.05 {
            return None;
        }
        let nx = d.dot(self.right) / (z * self.half);
        let ny = d.dot(self.up) * self.aspect() / (z * self.half);
        Some(((nx + 1.0) * 0.5 * self.size.0, (1.0 - ny) * 0.5 * self.size.1))
    }

    /// Ray direction through a physical pixel.
    pub fn ray(&self, px: (f32, f32)) -> DVec3 {
        let nx = px.0 / self.size.0 * 2.0 - 1.0;
        let ny = 1.0 - px.1 / self.size.1 * 2.0;
        let d = self.forward + self.right * self.half * nx + self.up * (self.half / self.aspect()) * ny;
        d.normalize().as_dvec3()
    }

    /// Clip a segment against the near plane, then project both ends.
    pub fn project_segment(&self, a: DVec3, b: DVec3) -> Option<((f32, f32), (f32, f32))> {
        let near = 0.06;
        let za = (a - self.pos).as_vec3().dot(self.forward);
        let zb = (b - self.pos).as_vec3().dot(self.forward);
        if za < near && zb < near {
            return None;
        }
        let (mut a, mut b) = (a, b);
        if za < near {
            let t = ((near - za) / (zb - za)) as f64;
            a = a + (b - a) * t;
        } else if zb < near {
            let t = ((near - zb) / (za - zb)) as f64;
            b = b + (a - b) * t;
        }
        Some((self.project(a)?, self.project(b)?))
    }
}

/// The 12 edges of an axis-aligned box.
pub fn box_edges(lo: DVec3, hi: DVec3) -> [(DVec3, DVec3); 12] {
    let c = |x: bool, y: bool, z: bool| {
        DVec3::new(
            if x { hi.x } else { lo.x },
            if y { hi.y } else { lo.y },
            if z { hi.z } else { lo.z },
        )
    };
    [
        (c(false, false, false), c(true, false, false)),
        (c(false, true, false), c(true, true, false)),
        (c(false, false, true), c(true, false, true)),
        (c(false, true, true), c(true, true, true)),
        (c(false, false, false), c(false, true, false)),
        (c(true, false, false), c(true, true, false)),
        (c(false, false, true), c(false, true, true)),
        (c(true, false, true), c(true, true, true)),
        (c(false, false, false), c(false, false, true)),
        (c(true, false, false), c(true, false, true)),
        (c(false, true, false), c(false, true, true)),
        (c(true, true, false), c(true, true, true)),
    ]
}

/// Three great circles of a sphere, as line segments.
pub fn sphere_rings(c: DVec3, r: f64, n: usize) -> Vec<(DVec3, DVec3)> {
    let mut out = Vec::with_capacity(n * 3);
    for axis in 0..3 {
        let p = |i: usize| {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            let (s, co) = a.sin_cos();
            c + match axis {
                0 => DVec3::new(co, s, 0.0),
                1 => DVec3::new(co, 0.0, s),
                _ => DVec3::new(0.0, co, s),
            } * r
        };
        for i in 0..n {
            out.push((p(i), p(i + 1)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_and_ray_agree() {
        let cam = ViewCam::new(DVec3::new(1.0, 2.0, 3.0), 0.7, -0.3, 1.4, (1440, 900));
        for px in [(10.0, 20.0), (720.0, 450.0), (1400.0, 880.0)] {
            let d = cam.ray(px);
            let p = cam.pos + d * 37.0;
            let back = cam.project(p).unwrap();
            assert!((back.0 - px.0).abs() < 0.05 && (back.1 - px.1).abs() < 0.05, "{px:?} -> {back:?}");
        }
        assert!(cam.project(cam.pos - cam.forward.as_dvec3()).is_none());
    }

    #[test]
    fn ray_matches_renderer_pixel_dir() {
        use voxel_render::renderer::{pixel_dir, scaled_basis};
        let size = (1280u32, 800u32);
        let cam = ViewCam::new(DVec3::ZERO, 1.1, 0.2, 1.5, size);
        let b = scaled_basis(1.1, 0.2, 1.5, size);
        for px in [(0.5, 0.5), (640.0, 400.0), (1000.5, 100.5)] {
            let a = cam.ray(px).as_vec3();
            let r = pixel_dir(b, px, size);
            assert!((a - r).length() < 1e-5);
        }
    }
}
