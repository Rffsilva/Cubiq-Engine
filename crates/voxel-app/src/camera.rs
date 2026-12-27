//! Fly camera. Position is a [`WorldPos`]: integer chunk plus float offset.

use glam::{DVec3, Vec3};
use voxel_core::WorldPos;

pub struct FlyCamera {
    pub pos: WorldPos,
    pub yaw: f32,
    pub pitch: f32,
    /// Base speed in m/s (walk 6, mount 20, flight 60).
    pub speed: f32,
    /// Horizontal field of view, radians.
    pub hfov: f32,
    /// Tilt round the view direction, radians (games set it).
    pub roll: f32,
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
            pitch: -0.12,
            speed: 6.0,
            hfov: 90f32.to_radians(),
            roll: 0.0,
        }
    }

    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * 0.0025;
        self.pitch = (self.pitch - dy * 0.0025).clamp(-1.55, 1.55);
    }

    /// Turn right and up, degrees.
    pub fn turn(&mut self, [right, up]: [f64; 2]) {
        if right != 0.0 || up != 0.0 {
            self.yaw += right.to_radians() as f32;
            self.pitch = (self.pitch + up.to_radians() as f32).clamp(-1.55, 1.55);
        }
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
}
