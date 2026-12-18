//! A small voxel sketching kit: boxes, cylinders, balls, cones and thick
//! lines filled with library colours. Every shape tests voxel centres, so
//! the same numbers always give the same voxels.

use glam::{IVec3, Vec3};

/// A box of voxels holding library colour numbers (0 is air; 1.. index
/// [`crate::PALETTE`] from 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub size: IVec3,
    pub voxels: Vec<u8>,
}

/// Deterministic hash noise: a number in 0..1 for a voxel and a seed.
pub fn noise(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 16_777_216.0
}

/// Smooth value noise in 0..1 with features about `scale` voxels wide.
pub fn smooth(p: Vec3, scale: f32, seed: u32) -> f32 {
    let q = p / scale;
    let b = q.floor();
    let f = q - b;
    let f = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (bx, by, bz) = (b.x as i32, b.y as i32, b.z as i32);
    let n = |dx: i32, dy: i32, dz: i32| noise(bx + dx, by + dy, bz + dz, seed);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(n(0, 0, 0), n(1, 0, 0), f.x);
    let x10 = lerp(n(0, 1, 0), n(1, 1, 0), f.x);
    let x01 = lerp(n(0, 0, 1), n(1, 0, 1), f.x);
    let x11 = lerp(n(0, 1, 1), n(1, 1, 1), f.x);
    lerp(lerp(x00, x10, f.y), lerp(x01, x11, f.y), f.z)
}

impl Grid {
    pub fn new(x: i32, y: i32, z: i32) -> Self {
        assert!(x > 0 && y > 0 && z > 0);
        Self {
            size: IVec3::new(x, y, z),
            voxels: vec![0; (x * y * z) as usize],
        }
    }

    fn index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let s = self.size;
        (x >= 0 && y >= 0 && z >= 0 && x < s.x && y < s.y && z < s.z).then(|| (x + s.x * (y + s.y * z)) as usize)
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        self.index(x, y, z).map_or(0, |i| self.voxels[i])
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, c: u8) {
        if let Some(i) = self.index(x, y, z) {
            self.voxels[i] = c;
        }
    }

    /// Visit every voxel: `f(x, y, z, current)` returns the new value.
    pub fn each(&mut self, mut f: impl FnMut(i32, i32, i32, u8) -> u8) {
        let s = self.size;
        for z in 0..s.z {
            for y in 0..s.y {
                for x in 0..s.x {
                    let i = (x + s.x * (y + s.y * z)) as usize;
                    self.voxels[i] = f(x, y, z, self.voxels[i]);
                }
            }
        }
    }

    /// Repaint solid voxels: `f(x, y, z, current)` returns the new colour.
    pub fn paint(&mut self, mut f: impl FnMut(i32, i32, i32, u8) -> u8) {
        self.each(|x, y, z, c| if c == 0 { 0 } else { f(x, y, z, c) });
    }

    /// Fill `lo..hi` (hi exclusive).
    pub fn fill(&mut self, lo: [i32; 3], hi: [i32; 3], c: u8) {
        for z in lo[2].max(0)..hi[2].min(self.size.z) {
            for y in lo[1].max(0)..hi[1].min(self.size.y) {
                for x in lo[0].max(0)..hi[0].min(self.size.x) {
                    self.set(x, y, z, c);
                }
            }
        }
    }

    /// Set every voxel whose centre passes `inside`, within `lo..hi`.
    pub fn shape(&mut self, lo: [i32; 3], hi: [i32; 3], c: u8, inside: impl Fn(Vec3) -> bool) {
        for z in lo[2].max(0)..hi[2].min(self.size.z) {
            for y in lo[1].max(0)..hi[1].min(self.size.y) {
                for x in lo[0].max(0)..hi[0].min(self.size.x) {
                    if inside(Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5)) {
                        self.set(x, y, z, c);
                    }
                }
            }
        }
    }

    fn all(&self) -> ([i32; 3], [i32; 3]) {
        ([0; 3], self.size.to_array())
    }

    /// Upright cylinder: axis at (cx, cz), radius r, from y0 to y1.
    pub fn cyl_y(&mut self, cx: f32, cz: f32, r: f32, y0: i32, y1: i32, c: u8) {
        let (mut lo, mut hi) = self.all();
        lo[1] = y0;
        hi[1] = y1;
        self.shape(lo, hi, c, |p| (p.x - cx).powi(2) + (p.z - cz).powi(2) <= r * r);
    }

    /// Cylinder along x: axis at (cy, cz).
    pub fn cyl_x(&mut self, cy: f32, cz: f32, r: f32, x0: i32, x1: i32, c: u8) {
        let (mut lo, mut hi) = self.all();
        lo[0] = x0;
        hi[0] = x1;
        self.shape(lo, hi, c, |p| (p.y - cy).powi(2) + (p.z - cz).powi(2) <= r * r);
    }

    /// Cylinder along z: axis at (cx, cy).
    pub fn cyl_z(&mut self, cx: f32, cy: f32, r: f32, z0: i32, z1: i32, c: u8) {
        let (mut lo, mut hi) = self.all();
        lo[2] = z0;
        hi[2] = z1;
        self.shape(lo, hi, c, |p| (p.x - cx).powi(2) + (p.y - cy).powi(2) <= r * r);
    }

    /// Ellipsoid with centre `c` and radii `r`.
    pub fn ball(&mut self, c: [f32; 3], r: [f32; 3], col: u8) {
        let (lo, hi) = self.all();
        let (c, r) = (Vec3::from_array(c), Vec3::from_array(r));
        self.shape(lo, hi, col, |p| ((p - c) / r).length_squared() <= 1.0);
    }

    /// Ellipsoid whose surface is pushed in and out by smooth noise
    /// (`rough` 0..1 of the radius): rocks, bushes, tree crowns.
    pub fn lumpy(&mut self, c: [f32; 3], r: [f32; 3], rough: f32, seed: u32, col: u8) {
        let (lo, hi) = self.all();
        let (c, r) = (Vec3::from_array(c), Vec3::from_array(r));
        let scale = r.min_element().max(2.0) * 0.6;
        self.shape(lo, hi, col, |p| {
            let d = ((p - c) / r).length();
            d <= 1.0 + rough * (smooth(p, scale, seed) - 0.5) * 2.0
        });
    }

    /// Upright cone (or truncated cone): radius r0 at y0 to r1 at y1.
    #[allow(clippy::too_many_arguments)]
    pub fn cone_y(&mut self, cx: f32, cz: f32, r0: f32, r1: f32, y0: i32, y1: i32, c: u8) {
        let (mut lo, mut hi) = self.all();
        lo[1] = y0;
        hi[1] = y1;
        let h = (y1 - y0).max(1) as f32;
        self.shape(lo, hi, c, |p| {
            let t = (p.y - y0 as f32) / h;
            let r = r0 + (r1 - r0) * t;
            (p.x - cx).powi(2) + (p.z - cz).powi(2) <= r * r
        });
    }

    /// A thick line (capsule) from a to b.
    pub fn line(&mut self, a: [f32; 3], b: [f32; 3], r: f32, c: u8) {
        self.line2(a, b, r, r, c);
    }

    /// A tapering line: radius ra at a, rb at b (branches, horns).
    pub fn line2(&mut self, a: [f32; 3], b: [f32; 3], ra: f32, rb: f32, c: u8) {
        let (a, b) = (Vec3::from_array(a), Vec3::from_array(b));
        let rm = ra.max(rb);
        let lo = (a.min(b) - Vec3::splat(rm + 1.0)).floor().as_ivec3().to_array();
        let hi = (a.max(b) + Vec3::splat(rm + 1.0)).ceil().as_ivec3().to_array();
        let ab = b - a;
        let len2 = ab.length_squared().max(1e-6);
        self.shape(lo, hi, c, |p| {
            let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
            let r = ra + (rb - ra) * t;
            (a + ab * t).distance_squared(p) <= r * r
        });
    }

    /// Hollow out: voxels with solid neighbours on all six sides become
    /// air, leaving a `t`-voxel thick skin. Cheap insides for big shapes.
    pub fn hollow(&mut self, t: i32) {
        let old = self.clone();
        let solid = |x: i32, y: i32, z: i32| old.get(x, y, z) != 0;
        self.each(|x, y, z, c| {
            if c == 0 {
                return 0;
            }
            for d in 1..=t {
                if !(solid(x + d, y, z)
                    && solid(x - d, y, z)
                    && solid(x, y + d, z)
                    && solid(x, y - d, z)
                    && solid(x, y, z + d)
                    && solid(x, y, z - d))
                {
                    return c;
                }
            }
            0
        });
    }

    /// Is this solid voxel on the outside (next to air or the box edge)?
    pub fn exposed(&self, x: i32, y: i32, z: i32) -> bool {
        [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]
            .iter()
            .any(|d| self.get(x + d[0], y + d[1], z + d[2]) == 0)
    }

    /// Solid voxels.
    pub fn count(&self) -> usize {
        self.voxels.iter().filter(|&&v| v != 0).count()
    }

    /// Mirror the z < size/2 half onto the other half (symmetric shapes).
    pub fn mirror_z(&mut self) {
        let s = self.size;
        for z in 0..s.z / 2 {
            for y in 0..s.y {
                for x in 0..s.x {
                    let v = self.get(x, y, z);
                    self.set(x, y, s.z - 1 - z, v);
                }
            }
        }
    }

    /// Cut to the smallest box holding every solid voxel.
    pub fn trimmed(&self) -> Grid {
        let s = self.size;
        let (mut lo, mut hi) = (s, IVec3::splat(-1));
        for z in 0..s.z {
            for y in 0..s.y {
                for x in 0..s.x {
                    if self.get(x, y, z) != 0 {
                        let p = IVec3::new(x, y, z);
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
            }
        }
        if hi.x < 0 {
            return self.clone();
        }
        let n = hi - lo + IVec3::ONE;
        let mut g = Grid::new(n.x, n.y, n.z);
        g.each(|x, y, z, _| self.get(x + lo.x, y + lo.y, z + lo.z));
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_fill_what_they_say() {
        let mut g = Grid::new(10, 10, 10);
        g.fill([0, 0, 0], [2, 3, 4], 1);
        assert_eq!(g.count(), 24);
        let mut g = Grid::new(11, 11, 11);
        g.ball([5.5, 5.5, 5.5], [5.0, 5.0, 5.0], 2);
        let n = g.count() as f32;
        let v = 4.0 / 3.0 * std::f32::consts::PI * 125.0;
        assert!((n - v).abs() / v < 0.1, "{n} vs {v}");
        g.hollow(1);
        assert!(g.count() < n as usize / 2);
        assert_eq!(noise(1, 2, 3, 4), noise(1, 2, 3, 4));
        assert_ne!(noise(1, 2, 3, 4), noise(1, 2, 3, 5));
        let t = g.trimmed();
        assert!(t.size.x <= 11 && t.size.x >= 9);
    }
}
