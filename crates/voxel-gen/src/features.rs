//! Analytic shapes placed on top of terrain (trees, bushes, rocks) and
//! evaluated with the quarter-voxel rule.

use glam::{IVec3, Vec3};
use voxel_core::LevelIndex;
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;
use voxel_core::hash::hash3;

use crate::VoxelBox;

#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// Vertical capped cylinder from `base` up `height` metres.
    Cylinder {
        base: Vec3,
        radius: f32,
        height: f32,
    },
    Sphere {
        center: Vec3,
        radius: f32,
    },
    Ellipsoid {
        center: Vec3,
        radii: Vec3,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Feature {
    pub shape: Shape,
    pub material: u16,
    /// Fraction of voxels kept at full detail (leaves, undergrowth); 1 = solid.
    pub density: f32,
    pub lo: Vec3,
    pub hi: Vec3,
}

impl Feature {
    pub fn new(shape: Shape, material: u16, density: f32) -> Self {
        let (lo, hi) = match shape {
            Shape::Cylinder { base, radius, height } => (base - Vec3::new(radius, 0.0, radius), base + Vec3::new(radius, height, radius)),
            Shape::Sphere { center, radius } => (center - Vec3::splat(radius), center + Vec3::splat(radius)),
            Shape::Ellipsoid { center, radii } => (center - radii, center + radii),
        };
        Self {
            shape,
            material,
            density,
            lo,
            hi,
        }
    }

    /// Approximate signed distance in metres.
    #[inline]
    pub fn sdf(&self, p: Vec3) -> f32 {
        match self.shape {
            Shape::Cylinder { base, radius, height } => {
                let d = Vec3::new(p.x - base.x, 0.0, p.z - base.z).length() - radius;
                let dy = (base.y - p.y).max(p.y - base.y - height);
                d.max(dy)
            }
            Shape::Sphere { center, radius } => (p - center).length() - radius,
            Shape::Ellipsoid { center, radii } => {
                let q = (p - center) / radii;
                (q.length() - 1.0) * radii.min_element()
            }
        }
    }

    /// Box outside of which `sdf` is certainly above `dil`.
    fn reach(&self, dil: f32) -> (Vec3, Vec3) {
        match self.shape {
            Shape::Cylinder { .. } | Shape::Sphere { .. } => (self.lo - Vec3::splat(dil), self.hi + Vec3::splat(dil)),
            Shape::Ellipsoid { center, radii } => {
                let e = radii * (1.0 + dil / radii.min_element());
                (center - e, center + e)
            }
        }
    }

    pub fn overlaps(&self, lo: Vec3, hi: Vec3, pad: f32) -> bool {
        self.lo.x - pad <= hi.x
            && self.hi.x + pad >= lo.x
            && self.lo.y - pad <= hi.y
            && self.hi.y + pad >= lo.y
            && self.lo.z - pad <= hi.z
            && self.hi.z + pad >= lo.z
    }
}

pub fn box_metres(level: LevelIndex, b: VoxelBox) -> (Vec3, Vec3) {
    let vs = voxel_size(level) as f32;
    (b.min.as_vec3() * vs, (b.min + IVec3::splat(b.size)).as_vec3() * vs)
}

/// Stamp features into a brick. Later features win.
pub fn stamp<'a>(features: impl Iterator<Item = &'a Feature>, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
    let vs = voxel_size(level) as f32;
    let (lo, hi) = box_metres(level, VoxelBox { min, size: 8 });
    let dil = 0.25 * vs;
    for f in features.filter(|f| f.overlaps(lo, hi, vs)) {
        // Porosity fades out once voxels are as large as the gaps.
        let density = if vs >= 0.25 { 1.0 } else { f.density };
        let cut = (density * 255.0) as u32;
        // Voxels whose centre is outside the shape's reach cannot pass the
        // test; one voxel of slack absorbs rounding.
        let (rlo, rhi) = f.reach(dil);
        let range = |lo: f32, hi: f32, m: i32| {
            let a = ((lo / vs - 0.5).floor() as i64 - m as i64 - 1).clamp(0, 8) as i32;
            let b = ((hi / vs - 0.5).ceil() as i64 - m as i64 + 2).clamp(0, 8) as i32;
            (a, b)
        };
        let (x0, x1) = range(rlo.x, rhi.x, min.x);
        let (y0, y1) = range(rlo.y, rhi.y, min.y);
        let (z0, z1) = range(rlo.z, rhi.z, min.z);
        for z in z0..z1 {
            for y in y0..y1 {
                for x in x0..x1 {
                    let g = min + IVec3::new(x, y, z);
                    let p = g.as_vec3() * vs + Vec3::splat(0.5 * vs);
                    if f.sdf(p) <= dil && (cut >= 255 || hash3(g.x, g.y, g.z, f.material as u32) & 255 < cut) {
                        out[cell512(x as u32, y as u32, z as u32) as usize] = f.material;
                    }
                }
            }
        }
    }
}
