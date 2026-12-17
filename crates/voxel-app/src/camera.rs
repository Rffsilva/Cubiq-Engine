//! Fly camera. Position is a [`WorldPos`]: integer chunk plus float offset.

use glam::{DVec3, Vec3};
use voxel_core::WorldPos;
use voxel_core::coords::VOXEL_SIZE_L0;

pub struct FlyCamera {
    pub pos: WorldPos,
    pub yaw: f32,
    pub pitch: f32,
    /// Base speed in m/s (walk 6, mount 20, flight 60).
    pub speed: f32,
    /// Horizontal field of view, radians.
    pub hfov: f32,
}

#[derive(Default, Clone, Copy)]
pub struct MoveInput {
    pub forward: f32,
    pub right: f32,
    pub up: f32,
    pub boost: bool,
}

impl FlyCamera {
    pub fn new(start_m: DVec3) -> Self {
        Self {
            pos: WorldPos::from_metres(start_m),
            yaw: 0.35,
            pitch: -0.15,
            speed: 6.0,
            hfov: 90f32.to_radians(),
        }
    }

    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * 0.0025;
        self.pitch = (self.pitch - dy * 0.0025).clamp(-1.55, 1.55);
    }

    pub fn update(&mut self, input: MoveInput, dt: f32) {
        let (forward, right, _) = voxel_render::renderer::camera_basis(self.yaw, self.pitch);
        let mut v = forward * input.forward + right * input.right + Vec3::Y * input.up;
        if v.length_squared() > 1.0 {
            v = v.normalize();
        }
        let speed = self.speed * if input.boost { 4.0 } else { 1.0 };
        self.pos = self.pos.translate(v * speed * dt);
    }

    /// Camera position in calibration-volume voxels, wrapped into [0, n).
    pub fn volume_voxels(&self, n: i32) -> Vec3 {
        let v = self.pos.to_metres() / VOXEL_SIZE_L0;
        let n = n as f64;
        DVec3::new(v.x.rem_euclid(n), v.y.rem_euclid(n), v.z.rem_euclid(n)).as_vec3()
    }
}
