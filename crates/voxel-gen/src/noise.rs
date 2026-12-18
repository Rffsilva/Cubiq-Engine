//! Small, fast gradient noise (Perlin style) for the stress worlds.
//! Deterministic across platforms: integer hashing, f32 math.

use voxel_core::hash::hash_u32;

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn h2(x: i32, z: i32, seed: u32) -> u32 {
    hash_u32((x as u32).wrapping_mul(0x8da6_b343) ^ (z as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f))
}

#[inline]
fn h3(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    hash_u32(
        (x as u32).wrapping_mul(0x8da6_b343)
            ^ (y as u32).wrapping_mul(0xd816_3841)
            ^ (z as u32).wrapping_mul(0xcb1a_b31f)
            ^ seed.wrapping_mul(0x9e37_79b9),
    )
}

#[inline]
fn grad2(h: u32, x: f32, z: f32) -> f32 {
    match h & 7 {
        0 => x + z,
        1 => x - z,
        2 => -x + z,
        3 => -x - z,
        4 => x,
        5 => -x,
        6 => z,
        _ => -z,
    }
}

#[inline]
fn grad3(h: u32, x: f32, y: f32, z: f32) -> f32 {
    match h % 12 {
        0 => x + y,
        1 => -x + y,
        2 => x - y,
        3 => -x - y,
        4 => x + z,
        5 => -x + z,
        6 => x - z,
        7 => -x - z,
        8 => y + z,
        9 => -y + z,
        10 => y - z,
        _ => -y - z,
    }
}

/// 2D gradient noise, roughly in [-1, 1].
pub fn noise2(x: f32, z: f32, seed: u32) -> f32 {
    let xf = x.floor();
    let zf = z.floor();
    let (xi, zi) = (xf as i32, zf as i32);
    let (fx, fz) = (x - xf, z - zf);
    let (u, v) = (fade(fx), fade(fz));
    let a = grad2(h2(xi, zi, seed), fx, fz);
    let b = grad2(h2(xi + 1, zi, seed), fx - 1.0, fz);
    let c = grad2(h2(xi, zi + 1, seed), fx, fz - 1.0);
    let d = grad2(h2(xi + 1, zi + 1, seed), fx - 1.0, fz - 1.0);
    lerp(lerp(a, b, u), lerp(c, d, u), v) * 0.7
}

/// Corner hashes of the last lattice cell visited by [`noise2_cached`].
#[derive(Clone, Copy)]
pub struct Cell2 {
    xi: i32,
    zi: i32,
    h: [u32; 4],
}

impl Cell2 {
    pub fn new() -> Self {
        Self {
            xi: i32::MIN,
            zi: i32::MIN,
            h: [0; 4],
        }
    }
}

impl Default for Cell2 {
    fn default() -> Self {
        Self::new()
    }
}

/// Same value as [`noise2`] (same float operations in the same order); the
/// four corner hashes are reused while consecutive samples stay in one
/// lattice cell, which is most of them for the long-wavelength terms.
#[inline]
pub fn noise2_cached(x: f32, z: f32, seed: u32, cache: &mut Cell2) -> f32 {
    let xf = x.floor();
    let zf = z.floor();
    let (xi, zi) = (xf as i32, zf as i32);
    let (fx, fz) = (x - xf, z - zf);
    let (u, v) = (fade(fx), fade(fz));
    if cache.xi != xi || cache.zi != zi {
        *cache = Cell2 {
            xi,
            zi,
            h: [
                h2(xi, zi, seed),
                h2(xi + 1, zi, seed),
                h2(xi, zi + 1, seed),
                h2(xi + 1, zi + 1, seed),
            ],
        };
    }
    let a = grad2(cache.h[0], fx, fz);
    let b = grad2(cache.h[1], fx - 1.0, fz);
    let c = grad2(cache.h[2], fx, fz - 1.0);
    let d = grad2(cache.h[3], fx - 1.0, fz - 1.0);
    lerp(lerp(a, b, u), lerp(c, d, u), v) * 0.7
}

/// [`noise2`] along a line of constant `z`: what depends on `z` is worked
/// out once, and the four corner hashes once per lattice cell instead of
/// once per sample. Height maps sample thousands of points a row, most of
/// them in the same cell of the long-wavelength terms. The arithmetic per
/// sample is that of `noise2`, so the values are the same to the last bit.
pub struct Noise2Row {
    seed: u32,
    zi: i32,
    fz: f32,
    v: f32,
    /// The cell the hashes belong to, once there is one.
    xi: Option<i32>,
    h: [u32; 4],
}

impl Noise2Row {
    pub fn new(z: f32, seed: u32) -> Self {
        let zf = z.floor();
        let fz = z - zf;
        Self {
            seed,
            zi: zf as i32,
            fz,
            v: fade(fz),
            xi: None,
            h: [0; 4],
        }
    }

    /// `noise2(x, z, seed)` for this row's `z` and `seed`.
    #[inline]
    pub fn at(&mut self, x: f32) -> f32 {
        let xf = x.floor();
        let xi = xf as i32;
        if self.xi != Some(xi) {
            let (zi, seed) = (self.zi, self.seed);
            self.h = [
                h2(xi, zi, seed),
                h2(xi + 1, zi, seed),
                h2(xi, zi + 1, seed),
                h2(xi + 1, zi + 1, seed),
            ];
            self.xi = Some(xi);
        }
        let (fx, fz) = (x - xf, self.fz);
        let u = fade(fx);
        let a = grad2(self.h[0], fx, fz);
        let b = grad2(self.h[1], fx - 1.0, fz);
        let c = grad2(self.h[2], fx, fz - 1.0);
        let d = grad2(self.h[3], fx - 1.0, fz - 1.0);
        lerp(lerp(a, b, u), lerp(c, d, u), self.v) * 0.7
    }
}

/// 3D gradient noise, roughly in [-1, 1].
pub fn noise3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (xf, yf, zf) = (x.floor(), y.floor(), z.floor());
    let (xi, yi, zi) = (xf as i32, yf as i32, zf as i32);
    let (fx, fy, fz) = (x - xf, y - yf, z - zf);
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let g = |dx: i32, dy: i32, dz: i32| grad3(h3(xi + dx, yi + dy, zi + dz, seed), fx - dx as f32, fy - dy as f32, fz - dz as f32);
    let x00 = lerp(g(0, 0, 0), g(1, 0, 0), u);
    let x10 = lerp(g(0, 1, 0), g(1, 1, 0), u);
    let x01 = lerp(g(0, 0, 1), g(1, 0, 1), u);
    let x11 = lerp(g(0, 1, 1), g(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w) * 0.9
}

/// Upper bound on |gradient| of `noise2`/`noise3` per unit of input, used
/// for conservative height bounds.
pub const GRAD_BOUND: f32 = 2.5;

/// Hash to [0, 1).
#[inline]
pub fn rand01(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

pub fn cell_hash2(x: i32, z: i32, seed: u32) -> u32 {
    h2(x, z, seed)
}

pub fn cell_hash3(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    h3(x, y, z, seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_and_gradient_bound() {
        let mut max = 0f32;
        let mut max_grad = 0f32;
        for i in 0..20_000 {
            let x = i as f32 * 0.0137 - 50.0;
            let z = (i as f32 * 0.731).sin() * 40.0;
            let n = noise2(x, z, 3);
            max = max.max(n.abs());
            let e = 1e-3;
            let g = ((noise2(x + e, z, 3) - n) / e).abs().max(((noise2(x, z + e, 3) - n) / e).abs());
            max_grad = max_grad.max(g);
            let n3 = noise3(x, z * 0.3, x * 0.5, 9);
            max = max.max(n3.abs());
        }
        assert!(max <= 1.0, "noise out of range: {max}");
        assert!(max_grad < GRAD_BOUND, "gradient {max_grad}");
    }

    #[test]
    fn cached_matches_plain() {
        let mut c = Cell2::new();
        for i in 0..50_000 {
            let x = (i % 250) as f32 * 0.043 - 5.0;
            let z = (i / 250) as f32 * 0.071 - 7.0;
            assert_eq!(noise2_cached(x, z, 5, &mut c).to_bits(), noise2(x, z, 5).to_bits());
        }
    }

    #[test]
    fn rows_match_point_samples_bit_for_bit() {
        for (z, seed) in [(0.37f32, 1u32), (-12.9, 77), (5.0, 3), (-0.0, 9), (1e6, 4)] {
            let mut row = Noise2Row::new(z, seed);
            for i in -4000..4000 {
                // Steps far below a cell, across cells, and backwards.
                for x in [i as f32 * 0.013, i as f32 * 1.7, -(i as f32) * 0.31, i as f32] {
                    assert_eq!(row.at(x).to_bits(), noise2(x, z, seed).to_bits(), "x {x} z {z}");
                }
            }
        }
    }

    #[test]
    fn zero_at_lattice_points() {
        assert_eq!(noise2(3.0, -4.0, 1), 0.0);
    }
}
