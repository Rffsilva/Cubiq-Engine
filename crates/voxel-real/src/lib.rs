//! Real things from words: about two thousand free models (all CC0, see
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
    /// Its main colours, the largest first, and how much of it has each.
    pub tones: Vec<(Vec3, f32)>,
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
    /// Which of its main colours a colour belongs to.
    pub fn tone(&self, rgb: Vec3) -> usize {
        let far = |t: &(Vec3, f32)| (tint(t.0) - tint(rgb)).length_squared();
        (0..self.tones.len())
            .min_by(|a, b| far(&self.tones[*a]).total_cmp(&far(&self.tones[*b])))
            .unwrap_or(0)
    }

    /// The colour around a place on a face, over about a sixteenth of the
    /// picture: what is dark and light there is dirt, seams and carving.
    pub fn around(&self, face: usize, w: Vec3) -> Vec3 {
        let [a, b, c] = self.uv[face];
        let p = &self.pictures[self.picture[face] as usize];
        p.at(a * w.x + b * w.y + c * w.z, p.dot * p.size().0.max(p.size().1) as f32 / 16.0)
            .rgb
    }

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

/// Colours as places: how light they are counts for less than their hue.
fn tint(rgb: Vec3) -> Vec3 {
    let l = light(rgb);
    let c = (rgb - l) / (l + 0.12);
    Vec3::new(l.max(0.0).sqrt() * 1.1, c.x, c.z)
}

/// The three main colours of what the faces show, each with its share.
pub(crate) fn tones(r: &Real) -> Vec<(Vec3, f32)> {
    let mut dots: Vec<(Vec3, f32)> = Vec::new();
    // A thousand or two of the faces tell enough.
    for (f, t) in r.faces.iter().enumerate().step_by((r.faces.len() / 1000).max(1)) {
        let [a, b, c] = t.map(|i| r.points[i as usize]);
        let area = (b - a).cross(c - a).length();
        for w in [
            Vec3::splat(1.0 / 3.0),
            Vec3::new(0.6, 0.2, 0.2),
            Vec3::new(0.2, 0.6, 0.2),
            Vec3::new(0.2, 0.2, 0.6),
        ] {
            dots.push((r.look(f, w, 0.01).rgb, area));
        }
    }
    let whole: f32 = dots.iter().map(|d| d.1).sum::<f32>().max(1e-12);
    // The first is the mean, each next one what is farthest from those before.
    let mean = |on: &dyn Fn(usize) -> bool| {
        let (s, w) = dots
            .iter()
            .enumerate()
            .filter(|(i, _)| on(*i))
            .fold((Vec3::ZERO, 0.0), |(s, w), (_, d)| (s + d.0 * d.1, w + d.1));
        (w > 0.0).then(|| (s / w, w / whole))
    };
    let mut out: Vec<(Vec3, f32)> = mean(&|_| true).into_iter().collect();
    let near = |out: &[(Vec3, f32)], rgb: Vec3| {
        let far = |t: &(Vec3, f32)| (tint(t.0) - tint(rgb)).length_squared();
        (0..out.len())
            .map(|k| (far(&out[k]), k))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((0.0, 0))
    };
    for _ in 0..2 {
        // Weighed by how much of it there is.
        let Some(far) = dots
            .iter()
            .max_by(|a, b| (near(&out, a.0).0 * a.1).total_cmp(&(near(&out, b.0).0 * b.1)))
        else {
            break;
        };
        out.push((far.0, 0.0));
        for _ in 0..8 {
            let mine: Vec<usize> = dots.iter().map(|d| near(&out, d.0).1).collect();
            out = (0..out.len()).filter_map(|k| mean(&|i| mine[i] == k)).collect();
        }
    }
    // Two that look alike are one, and a trace is none.
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut kept: Vec<(Vec3, f32)> = Vec::new();
    for t in out {
        let first = kept.is_empty();
        match kept.iter_mut().find(|k| (tint(k.0) - tint(t.0)).length() < 0.16) {
            Some(k) => *k = ((k.0 * k.1 + t.0 * t.1) / (k.1 + t.1), k.1 + t.1),
            None if t.1 > 0.03 || first => kept.push(t),
            None => {}
        }
    }
    kept
}
