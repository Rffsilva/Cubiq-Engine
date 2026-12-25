//! Broken stone: a block with chance in every side, split and chipped, that
//! fills the size it was given.

use glam::Vec3;

use crate::noise::hash3;
use crate::shape::{Shape, hull_shape};

/// What a `stone` line may say.
pub struct Rock {
    pub size: Vec3,
    pub seed: u32,
    /// 1: nearly a box, 0: broken any way.
    pub blocky: f32,
    /// How many corners and edges are knocked off.
    pub chips: usize,
    /// Lower blocks that still hang on it.
    pub steps: usize,
    pub round: f32,
}

/// Chance from 0 to 1, a new one each time.
struct Chance(u32, i32);

impl Chance {
    fn next(&mut self) -> f32 {
        self.1 += 1;
        hash3(self.1, 17, 5, self.0)
    }

    fn from(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

/// The corners of what is left between planes.
fn corners(planes: &[(Vec3, f32)]) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    for i in 0..planes.len() {
        for j in 0..i {
            for k in 0..j {
                let ((a, d), (b, e), (c, f)) = (planes[i], planes[j], planes[k]);
                let det = a.dot(b.cross(c));
                if det.abs() < 1e-3 {
                    continue;
                }
                let p = (b.cross(c) * d + c.cross(a) * e + a.cross(b) * f) / det;
                if planes.iter().all(|(n, d)| n.dot(p) <= d + 1e-4) && out.iter().all(|q| (*q - p).length() > 1e-3) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn fit(points: &mut [Vec3], lo: Vec3, hi: Vec3) {
    let (a, b) = points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    for p in points {
        *p = lo + (*p - a) / (b - a).max(Vec3::splat(1e-6)) * (hi - lo);
    }
}

/// One block in a box from -1 to 1.
fn block(c: &mut Chance, blocky: f32, chips: usize) -> Vec<Vec3> {
    let lean = 0.08 + 0.5 * (1.0 - blocky);
    let mut planes: Vec<(Vec3, f32)> = Vec::new();
    for axis in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
        // It lies on a side that is nearly level.
        let k = if axis.y < 0.0 { lean * 0.15 } else { lean };
        let off = Vec3::new(c.from(-k, k), c.from(-k, k), c.from(-k, k));
        planes.push(((axis + off).normalize(), 1.0));
    }
    for _ in 0..chips {
        let mut n = Vec3::new(c.from(-1.0, 1.0), c.from(-0.5, 1.0), c.from(-1.0, 1.0));
        // Off an edge or a corner, not off a side.
        n = (n + n.signum() * 0.35).normalize();
        let full = n.abs().element_sum();
        planes.push((n, full * c.from(0.62 + 0.14 * blocky, 0.92)));
    }
    corners(&planes)
}

pub fn rock(r: &Rock) -> Option<Shape> {
    let mut c = Chance(r.seed.wrapping_mul(0x9E37_79B1) ^ 0x51ED, 0);
    let mut main = block(&mut c, r.blocky, r.chips);
    fit(&mut main, -Vec3::ONE, Vec3::ONE);
    let mut all = vec![main];
    let turn = c.from(0.0, std::f32::consts::TAU);
    for k in 0..r.steps {
        // Around the tall one, each lower than its neighbour or higher.
        let way = turn + (k as f32 + c.from(-0.25, 0.25)) * std::f32::consts::TAU / r.steps.max(1) as f32;
        let half = Vec3::new(c.from(0.45, 0.8), c.from(0.28, 0.85), c.from(0.45, 0.8));
        let at = Vec3::new(way.cos(), 0.0, way.sin()) * c.from(0.75, 1.15);
        let mut b = block(&mut c, r.blocky, r.chips);
        fit(
            &mut b,
            at - half * Vec3::new(1.0, 0.0, 1.0) - Vec3::Y,
            at + half * Vec3::new(1.0, 2.0, 1.0) - Vec3::Y,
        );
        all.push(b);
    }
    let mut flat = all.concat();
    fit(&mut flat, r.size * -0.5, r.size * 0.5);
    let mut from = 0;
    let mut shapes = Vec::new();
    for b in &all {
        shapes.push(hull_shape(flat[from..from + b.len()].to_vec(), r.round)?);
        from += b.len();
    }
    if shapes.len() == 1 {
        shapes.pop()
    } else {
        Some(Shape::Many(shapes))
    }
}
