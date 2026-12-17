//! Reference for `calibrate.wgsl` and `volume_init.wgsl`.
//!
//! Same integer volume content and the same DDA. The GPU may round the
//! float reciprocal differently, so a ray can take a different branch on an
//! exact tie; the self test therefore requires a high match rate, not 100%.

use glam::{IVec3, Vec3};
use voxel_core::hash::{hash_u32, hash2, hash3};

/// Content of the calibration volume at an integer voxel.
pub fn solid(x: i32, y: i32, z: i32, n: i32) -> bool {
    let h = n / 4 + (hash2(x >> 6, z >> 6, 1) & 31) as i32 + (hash2(x >> 3, z >> 3, 2) & 7) as i32;
    if y < h {
        return true;
    }
    if hash3(x >> 4, y >> 4, z >> 4, 3) & 63 == 0 {
        let l = [x & 15, y & 15, z & 15];
        return l.iter().all(|&v| (6..10).contains(&v));
    }
    false
}

pub fn word_index(c: IVec3, n: i32) -> usize {
    let w = n >> 5;
    ((c.z * n + c.y) * w + (c.x >> 5)) as usize
}

/// Build the full volume (N^3 bits as u32 words along x).
pub fn build_volume(n: i32) -> Vec<u32> {
    assert!(n >= 32 && (n as u32).is_power_of_two());
    let words = (n as usize).pow(3) / 32;
    let mut v = vec![0u32; words];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                if solid(x, y, z, n) {
                    v[word_index(IVec3::new(x, y, z), n)] |= 1 << (x & 31);
                }
            }
        }
    }
    v
}

#[derive(Clone, Copy, Debug)]
pub struct CalibParams {
    pub origin: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    /// 0 coherent (camera rays), 1 incoherent (hashed rays).
    pub mode: u32,
    pub n: i32,
}

fn unit_from_bits(h: u32) -> f32 {
    (h & 0xffff) as f32 / 32768.0 - 1.0
}

/// Ray for pixel (x, y), exactly as the shader builds it.
pub fn pixel_ray(p: &CalibParams, x: u32, y: u32) -> (Vec3, Vec3) {
    let (o, d) = if p.mode == 0 {
        let u = (x as f32 + 0.5) / p.width as f32 * 2.0 - 1.0;
        let v = 1.0 - (y as f32 + 0.5) / p.height as f32 * 2.0;
        (p.origin, p.forward + u * p.right + v * p.up)
    } else {
        let h = hash_u32(x.wrapping_mul(0x9e37_79b9) ^ (y + 1).wrapping_mul(0x85eb_ca6b));
        let h1 = hash_u32(h ^ 1);
        let h2 = hash_u32(h ^ 2);
        let h3 = hash_u32(h ^ 3);
        let o = Vec3::new((h1 >> 16) as f32, (h2 >> 16) as f32, (h3 >> 16) as f32) / 65536.0 * p.n as f32;
        (o, Vec3::new(unit_from_bits(h1), unit_from_bits(h2), unit_from_bits(h3)))
    };
    let d = Vec3::select(d.abs().cmplt(Vec3::splat(1e-6)), Vec3::splat(1e-6), d);
    (o, d)
}

/// Checksum of one pixel's fixed-length walk.
pub fn checksum(volume: &[u32], p: &CalibParams, x: u32, y: u32) -> u32 {
    let (o, d) = pixel_ray(p, x, y);
    let mut cell = o.floor().as_ivec3();
    let step = d.signum().as_ivec3();
    let inv = Vec3::ONE / d;
    let t_delta = inv.abs();
    let mut t_max = (cell.as_vec3() + Vec3::select(d.cmpgt(Vec3::ZERO), Vec3::ONE, Vec3::ZERO) - o) * inv;
    let mask = p.n - 1;
    let mut acc: u32 = 2_166_136_261;
    for _ in 0..p.steps {
        let c = cell & IVec3::splat(mask);
        let word = volume[word_index(c, p.n)];
        let bit = (word >> (c.x & 31) as u32) & 1;
        acc = (acc ^ word.wrapping_add(bit)).wrapping_mul(16_777_619);
        if t_max.x < t_max.y && t_max.x < t_max.z {
            cell.x += step.x;
            t_max.x += t_delta.x;
        } else if t_max.y < t_max.z {
            cell.y += step.y;
            t_max.y += t_delta.y;
        } else {
            cell.z += step.z;
            t_max.z += t_delta.z;
        }
    }
    acc
}

/// All pixel checksums, row-major.
pub fn checksums(volume: &[u32], p: &CalibParams) -> Vec<u32> {
    let mut out = Vec::with_capacity((p.width * p.height) as usize);
    for y in 0..p.height {
        for x in 0..p.width {
            out.push(checksum(volume, p, x, y));
        }
    }
    out
}

/// Standard coherent calibration camera: inside the volume above the
/// terrain, looking along +x and slightly down, 90 degree horizontal FOV.
pub fn default_camera(n: i32, width: u32, height: u32, steps: u32, mode: u32) -> CalibParams {
    let aspect = width as f32 / height as f32;
    let forward = Vec3::new(1.0, -0.18, 0.31).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    CalibParams {
        origin: Vec3::new(0.37 * n as f32, (n / 4 + 48).min(n - 4) as f32 + 0.41, 0.53 * n as f32),
        forward,
        right: right * aspect,
        up: up * 1.0,
        width,
        height,
        steps,
        mode,
        n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_has_terrain_and_air() {
        let n = 64;
        let v = build_volume(n);
        let filled: u32 = v.iter().map(|w| w.count_ones()).sum();
        let total = (n as u32).pow(3);
        let frac = filled as f64 / total as f64;
        assert!(frac > 0.2 && frac < 0.8, "fill fraction {frac}");
    }

    #[test]
    fn checksums_are_deterministic_and_vary() {
        let n = 64;
        let v = build_volume(n);
        let p = default_camera(n, 16, 8, 128, 0);
        let a = checksums(&v, &p);
        let b = checksums(&v, &p);
        assert_eq!(a, b);
        let distinct: std::collections::HashSet<_> = a.iter().collect();
        assert!(distinct.len() > 8);
        let q = CalibParams { mode: 1, ..p };
        assert_ne!(checksums(&v, &q), a);
    }
}
