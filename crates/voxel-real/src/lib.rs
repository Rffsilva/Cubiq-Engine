//! Real things from words: several hundred free models (all CC0, see
//! data/README.md) with few faces and a small picture each, to start from
//! where a shape is hard to write. Found by name or by words.
//!
//! x is forward, y up, z to the right. A thing stands on 0, its middle over
//! 0, and its longest side is 1; `metres` says how long that side is.

mod picture;
mod read;

pub use picture::Picture;
pub use read::{Thing, find, thing, things};

use glam::{Vec2, Vec3};

/// A thing with its faces, worked out when it is first asked for.
#[derive(Debug)]
pub struct Real {
    pub points: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    /// Places in the picture, 0 to 1 from the top left; beyond, it repeats.
    pub uv: Vec<[Vec2; 3]>,
    /// The picture of each face.
    pub picture: Vec<u16>,
    pub pictures: Vec<Picture>,
    /// Which loose piece each face belongs to, the largest first.
    pub piece: Vec<u16>,
    pub pieces: usize,
}

/// What a picture shows at a place.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// sRGB, 0 to 1.
    pub rgb: Vec3,
    pub rough: f32,
    pub metal: f32,
}

impl Real {
    /// The colour on a face, `w` being the weights of its corners, seen no
    /// finer than `dot` (as long a part of the thing's longest side).
    pub fn look(&self, face: usize, w: Vec3, dot: f32) -> Look {
        let [a, b, c] = self.uv[face];
        self.pictures[self.picture[face] as usize].at(a * w.x + b * w.y + c * w.z, dot)
    }

    /// How light it is all over, 0 to 1.
    pub fn light(&self) -> f32 {
        let (mut sum, mut all) = (0.0, 0.0);
        for (f, t) in self.faces.iter().enumerate() {
            let [a, b, c] = t.map(|i| self.points[i as usize]);
            let area = (b - a).cross(c - a).length();
            sum += light(self.look(f, Vec3::splat(1.0 / 3.0), 0.05).rgb) * area;
            all += area;
        }
        if all > 0.0 { sum / all } else { 0.5 }
    }
}

/// How light a colour looks.
pub fn light(rgb: Vec3) -> f32 {
    rgb.dot(Vec3::new(0.3, 0.59, 0.11))
}
