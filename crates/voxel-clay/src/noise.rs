//! Repeatable noise.

use glam::Vec3;

fn mix(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

pub fn hash3(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let h = (x as u32)
        .wrapping_mul(0x9e37_79b1)
        .wrapping_add((y as u32).wrapping_mul(0x85eb_ca77))
        .wrapping_add((z as u32).wrapping_mul(0xc2b2_ae3d))
        .wrapping_add(seed.wrapping_mul(0x27d4_eb2f));
    mix(h) as f32 / u32::MAX as f32
}

pub fn hash1(v: f32) -> f32 {
    hash3((v * 1000.0).round() as i32, 17, 5, 1)
}

/// Smooth noise, -1 to 1, about one bump per unit.
pub fn smooth(p: Vec3, seed: u32) -> f32 {
    let f = p.floor();
    let t = p - f;
    let t = t * t * (Vec3::splat(3.0) - 2.0 * t);
    let (x, y, z) = (f.x as i32, f.y as i32, f.z as i32);
    let c = |a, b, c| hash3(x + a, y + b, z + c, seed);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let lo = l(l(c(0, 0, 0), c(1, 0, 0), t.x), l(c(0, 1, 0), c(1, 1, 0), t.x), t.y);
    let hi = l(l(c(0, 0, 1), c(1, 0, 1), t.x), l(c(0, 1, 1), c(1, 1, 1), t.x), t.y);
    l(lo, hi, t.z) * 2.0 - 1.0
}

/// Rough noise from three sizes of bumps, about -1 to 1.
pub fn rough(p: Vec3, seed: u32) -> f32 {
    (smooth(p, seed) + 0.5 * smooth(p * 2.03, seed + 1) + 0.25 * smooth(p * 4.1, seed + 2)) / 1.4
}

/// Noise of `sizes` sizes of bumps, each half the last, about -1 to 1.
pub fn many(p: Vec3, sizes: u32, seed: u32) -> f32 {
    let (mut sum, mut all, mut k, mut q) = (0.0, 0.0, 1.0, p);
    for i in 0..sizes {
        sum += smooth(q, seed + i) * k;
        all += k * k;
        k *= 0.62;
        // Turned a little, so that no lines of the grid add up.
        q = Vec3::new(q.x * 0.8 - q.z * 0.6, q.y, q.x * 0.6 + q.z * 0.8) * 2.07 + Vec3::splat(3.7);
    }
    sum / f32::sqrt(all)
}

/// Cells like cracked mud: distance to the nearest and the second nearest
/// of points strewn about, and the nearest one's number.
pub fn cells(p: Vec3, seed: u32) -> (f32, f32, f32) {
    let (a, b, id, _) = cells_at(p, seed);
    (a, b, id)
}

/// [`cells`], and the way from the nearest point to `p`.
pub fn cells_at(p: Vec3, seed: u32) -> (f32, f32, f32, Vec3) {
    let f = p.floor();
    let (mut a, mut b, mut id, mut way) = (9.0f32, 9.0f32, 0.0, Vec3::ZERO);
    for i in -1..=1 {
        for j in -1..=1 {
            for k in -1..=1 {
                let (x, y, z) = (f.x as i32 + i, f.y as i32 + j, f.z as i32 + k);
                let q = Vec3::new(x as f32, y as f32, z as f32)
                    + Vec3::new(hash3(x, y, z, seed), hash3(x, y, z, seed + 1), hash3(x, y, z, seed + 2));
                let d = (q - p).length();
                if d < a {
                    b = a;
                    a = d;
                    way = p - q;
                    id = hash3(x, y, z, seed + 3);
                } else if d < b {
                    b = d;
                }
            }
        }
    }
    (a, b, id, way)
}
