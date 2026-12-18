//! What the voxels do to sound: walls between a sound and the listener
//! muffle it (occlusion), and the space around the listener sets the
//! echo (a cave rings, an open field does not). Both come from rays
//! through the voxel world, so a tunnel dug a moment ago sounds like one.

use glam::DVec3;
use schemars::JsonSchema;
use serde::Serialize;

/// The space around the listener.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Env {
    /// 0 = open sky all around, 1 = closed in on every side.
    pub enclosed: f32,
    /// Typical distance to the surrounding surfaces, metres.
    pub size_m: f32,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            enclosed: 0.0,
            size_m: 32.0,
        }
    }
}

impl Env {
    /// Echo level (0..1).
    pub fn wet(&self) -> f32 {
        0.04 + 0.5 * self.enclosed * self.enclosed
    }

    /// How long the echo lasts: bigger closed rooms ring longer.
    pub fn feedback(&self) -> f32 {
        let size = (self.size_m / 20.0).clamp(0.1, 1.0);
        0.55 + 0.4 * self.enclosed * size
    }

    /// Plain words for tests and agents.
    pub fn describe(&self) -> String {
        let place = match self.enclosed {
            e if e < 0.25 => "open air",
            e if e < 0.55 => "partly enclosed",
            e if e < 0.85 => "mostly enclosed",
            _ => "closed in",
        };
        format!("{place}, surfaces about {:.0} m away", self.size_m)
    }
}

/// Furthest a probe ray looks, metres.
pub const PROBE_RANGE: f64 = 32.0;

/// 26 directions: the cube's faces, edges and corners.
fn directions() -> impl Iterator<Item = DVec3> {
    (-1..=1)
        .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| (x, y, z))))
        .filter(|&(x, y, z)| (x, y, z) != (0, 0, 0))
        .map(|(x, y, z)| DVec3::new(x as f64, y as f64, z as f64).normalize())
}

/// Distance to the first solid point along a ray, or None within `max`.
pub fn ray(solid: &mut dyn FnMut(DVec3) -> bool, from: DVec3, dir: DVec3, max: f64, step: f64) -> Option<f64> {
    let mut t = step;
    while t <= max {
        if solid(from + dir * t) {
            return Some(t);
        }
        t += step * (1.0 + t / 16.0);
    }
    None
}

/// The space around `at`: 26 rays out to [`PROBE_RANGE`].
pub fn probe(solid: &mut dyn FnMut(DVec3) -> bool, at: DVec3) -> Env {
    let (mut hits, mut n, mut sum) = (0.0f32, 0.0f32, 0.0f64);
    for d in directions() {
        n += 1.0;
        if let Some(t) = ray(solid, at, d, PROBE_RANGE, 0.25) {
            // Down is always the ground; it counts for less.
            let w = if d.y < -0.5 { 0.3 } else { 1.0 };
            hits += w;
            sum += t.min(PROBE_RANGE) * w as f64;
        }
    }
    let down = directions().filter(|d| d.y < -0.5).count() as f32;
    let max = n - down * 0.7;
    let count = hits.max(1.0);
    Env {
        enclosed: (hits / max).clamp(0.0, 1.0),
        size_m: if hits > 0.0 {
            (sum / count as f64) as f32
        } else {
            PROBE_RANGE as f32
        },
    }
}

/// How much voxels between `from` and `to` block sound: 0 clear, near 1
/// behind thick walls. Thin walls block less than thick ones.
pub fn occlusion(solid: &mut dyn FnMut(DVec3) -> bool, from: DVec3, to: DVec3) -> f32 {
    let d = to - from;
    let len = d.length();
    if len < 0.6 {
        return 0.0;
    }
    let dir = d / len;
    let step = 0.2;
    let mut t = 0.3;
    let mut blocked = 0;
    while t < len - 0.3 {
        if solid(from + dir * t) {
            blocked += 1;
        }
        t += step;
    }
    1.0 - (-(blocked as f32) * 0.3).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caves_fields_and_walls() {
        // Ground at y < 0.
        let mut field = |p: DVec3| p.y < 0.0;
        let open = probe(&mut field, DVec3::new(0.0, 1.6, 0.0));
        assert!(open.enclosed < 0.25, "{open:?}");
        // A 6 m wide cave: solid outside a box.
        let mut cave = |p: DVec3| p.y < 0.0 || p.y > 4.0 || p.x.abs() > 3.0 || p.z.abs() > 3.0;
        let c = probe(&mut cave, DVec3::new(0.0, 1.6, 0.0));
        assert!(c.enclosed > 0.85 && c.size_m < 5.0, "{c:?}");
        assert!(c.feedback() > open.feedback() && c.wet() > open.wet());
        // A 1 m wall between two points.
        let mut wall = |p: DVec3| p.y < 0.0 || (p.x > 2.0 && p.x < 3.0);
        let a = DVec3::new(0.0, 1.0, 0.0);
        let behind = occlusion(&mut wall, a, DVec3::new(5.0, 1.0, 0.0));
        let clear = occlusion(&mut wall, a, DVec3::new(0.0, 1.0, 5.0));
        assert!(behind > 0.7 && clear == 0.0, "{behind} {clear}");
    }
}
