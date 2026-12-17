//! World edits: shapes carved out, filled in, or painted.
//!
//! Edits live in a list that the chunk builder applies after the scene's
//! field, so a chunk regenerated at any level shows the same edit, at that
//! level's resolution with the same quarter-voxel rule. There is no CPU
//! copy of voxel data; changing the world means regenerating the chunks an
//! edit touches.
//!
//! The list is indexed by a uniform grid of 16 m cells, so building a brick
//! only looks at the edits near it. That keeps generation cost flat as a
//! world collects thousands of edits. Edits are always applied in list
//! order: a later edit wins over an earlier one where they overlap.

use glam::{DVec2, DVec3, IVec3};
use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};
use voxel_core::LevelIndex;
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;

use crate::VoxelBox;

/// A solid shape in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Sphere {
        center: DVec3,
        radius: f64,
    },
    /// Axis-aligned box between two corners (min <= max on every axis).
    Box {
        min: DVec3,
        max: DVec3,
    },
    /// Upright cylinder: centre of its base disc, height up +y, radius.
    Cylinder {
        base: DVec3,
        height: f64,
        radius: f64,
    },
    /// Segment from `a` to `b` swept by a sphere.
    Capsule {
        a: DVec3,
        b: DVec3,
        radius: f64,
    },
}

impl Shape {
    /// Signed distance in metres: negative inside, positive outside.
    pub fn sdf(&self, p: DVec3) -> f64 {
        match *self {
            Shape::Sphere { center, radius } => (p - center).length() - radius,
            Shape::Box { min, max } => {
                let c = (min + max) * 0.5;
                let h = (max - min) * 0.5;
                let q = (p - c).abs() - h;
                q.max(DVec3::ZERO).length() + q.max_element().min(0.0)
            }
            Shape::Cylinder { base, height, radius } => {
                let half = height * 0.5;
                let rel = p - base - DVec3::new(0.0, half, 0.0);
                let d = DVec2::new(DVec2::new(rel.x, rel.z).length() - radius, rel.y.abs() - half);
                d.max_element().min(0.0) + d.max(DVec2::ZERO).length()
            }
            Shape::Capsule { a, b, radius } => {
                let ab = b - a;
                let len2 = ab.length_squared();
                let t = if len2 > 0.0 {
                    ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (p - (a + ab * t)).length() - radius
            }
        }
    }

    /// World box (metres) that contains the shape.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        match *self {
            Shape::Sphere { center, radius } => (center - DVec3::splat(radius), center + DVec3::splat(radius)),
            Shape::Box { min, max } => (min, max),
            Shape::Cylinder { base, height, radius } => (base - DVec3::new(radius, 0.0, radius), base + DVec3::new(radius, height, radius)),
            Shape::Capsule { a, b, radius } => (a.min(b) - DVec3::splat(radius), a.max(b) + DVec3::splat(radius)),
        }
    }
}

/// What an edit does to the voxels inside its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    /// Make them air.
    Carve,
    /// Make them solid with the edit's material.
    Fill,
    /// Recolour solid voxels; air stays air.
    Paint,
    /// Recolour only voxels of this material.
    Replace { from: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub shape: Shape,
    pub mode: EditMode,
    /// Material for fill, paint and replace. Ignored by carve.
    pub material: u16,
}

impl Edit {
    /// The prototype's sphere edit: material 0 carves, anything else fills.
    pub fn sphere(center: DVec3, radius: f64, material: u16) -> Self {
        Self {
            shape: Shape::Sphere { center, radius },
            mode: if material == 0 { EditMode::Carve } else { EditMode::Fill },
            material,
        }
    }

    /// Can this edit add solid voxels where there were none? Carves, paints
    /// and replaces never turn air into solid, so an empty box stays empty.
    pub fn adds_solid(&self) -> bool {
        matches!(self.mode, EditMode::Fill)
    }

    /// Can this edit change a box that the field reports as uniformly solid?
    pub fn changes_solid(&self, material: u16) -> bool {
        match self.mode {
            EditMode::Carve => true,
            EditMode::Fill | EditMode::Paint => material != self.material,
            EditMode::Replace { from } => from == material && from != self.material,
        }
    }

    fn apply_voxel(&self, m: &mut u16) {
        match self.mode {
            EditMode::Carve => *m = 0,
            EditMode::Fill => *m = self.material,
            EditMode::Paint => {
                if *m != 0 {
                    *m = self.material
                }
            }
            EditMode::Replace { from } => {
                if *m == from {
                    *m = self.material
                }
            }
        }
    }
}

/// Grid cell edge for the edit index, metres (one level-0 chunk).
const CELL: f64 = 16.0;
/// Edits that would occupy more cells than this go on an always-checked list.
const MAX_CELLS_PER_EDIT: i64 = 4096;
/// Queries spanning more cells than this scan the bounds list instead.
const MAX_QUERY_CELLS: i64 = 512;

#[derive(Default)]
struct Inner {
    edits: Vec<Edit>,
    bounds: Vec<(DVec3, DVec3)>,
    grid: HashMap<IVec3, Vec<u32>>,
    large: Vec<u32>,
}

fn cell_range(lo: DVec3, hi: DVec3) -> (IVec3, IVec3, i64) {
    let a = (lo / CELL).floor().as_ivec3();
    let b = (hi / CELL).floor().as_ivec3();
    let n = (b - a + IVec3::ONE).as_i64vec3();
    (a, b, n.x.max(0) * n.y.max(0) * n.z.max(0))
}

fn overlaps(a: (DVec3, DVec3), lo: DVec3, hi: DVec3, pad: f64) -> bool {
    a.0.x - pad <= hi.x && a.1.x + pad >= lo.x && a.0.y - pad <= hi.y && a.1.y + pad >= lo.y && a.0.z - pad <= hi.z && a.1.z + pad >= lo.z
}

impl Inner {
    fn insert(&mut self, e: Edit) {
        let i = self.edits.len() as u32;
        let b = e.shape.bounds();
        self.edits.push(e);
        self.bounds.push(b);
        // Pad by the coarsest voxel the quarter-voxel rule could reach at the
        // finest levels; coarse levels query with their own padding.
        let (a, c, n) = cell_range(b.0 - DVec3::splat(1.0), b.1 + DVec3::splat(1.0));
        if n > MAX_CELLS_PER_EDIT {
            self.large.push(i);
            return;
        }
        for z in a.z..=c.z {
            for y in a.y..=c.y {
                for x in a.x..=c.x {
                    self.grid.entry(IVec3::new(x, y, z)).or_default().push(i);
                }
            }
        }
    }

    /// Indices of edits whose bounds (plus `pad`) overlap the box, in order.
    fn query(&self, lo: DVec3, hi: DVec3, pad: f64) -> Vec<u32> {
        if self.edits.is_empty() {
            return Vec::new();
        }
        let (a, c, n) = cell_range(lo - DVec3::splat(pad), hi + DVec3::splat(pad));
        let mut out: Vec<u32> = if n > MAX_QUERY_CELLS || pad > 1.0 {
            (0..self.edits.len() as u32).collect()
        } else {
            let mut v = self.large.clone();
            for z in a.z..=c.z {
                for y in a.y..=c.y {
                    for x in a.x..=c.x {
                        if let Some(list) = self.grid.get(&IVec3::new(x, y, z)) {
                            v.extend_from_slice(list);
                        }
                    }
                }
            }
            v.sort_unstable();
            v.dedup();
            v
        };
        out.retain(|&i| overlaps(self.bounds[i as usize], lo, hi, pad));
        out
    }
}

#[derive(Default)]
pub struct EditList {
    inner: RwLock<Inner>,
    version: AtomicU64,
}

fn box_metres(level: LevelIndex, b: VoxelBox) -> (DVec3, DVec3) {
    let vs = voxel_size(level);
    (b.min.as_dvec3() * vs, (b.min + IVec3::splat(b.size)).as_dvec3() * vs)
}

impl EditList {
    pub fn push(&self, e: Edit) {
        self.inner.write().unwrap().insert(e);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Replace the whole list (undo, redo, loading a world).
    pub fn set_all(&self, edits: impl IntoIterator<Item = Edit>) {
        let mut inner = Inner::default();
        for e in edits {
            inner.insert(e);
        }
        *self.inner.write().unwrap() = inner;
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn clear(&self) {
        self.set_all([]);
    }

    pub fn len(&self) -> usize {
        self.inner.read().unwrap().edits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn snapshot(&self) -> Vec<Edit> {
        self.inner.read().unwrap().edits.clone()
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Could any edit change this box (with the quarter-voxel dilation)?
    /// `field` is the field's own cheap answer for the box, so edits that
    /// cannot change it (a carve in empty air, a paint of matching
    /// material) don't force the box to be built voxel by voxel.
    pub fn touches_region(&self, level: LevelIndex, b: VoxelBox, field: crate::Region) -> bool {
        let inner = self.inner.read().unwrap();
        if inner.edits.is_empty() {
            return false;
        }
        let (lo, hi) = box_metres(level, b);
        let pad = voxel_size(level);
        inner.query(lo, hi, pad).iter().any(|&i| {
            let e = &inner.edits[i as usize];
            match field {
                crate::Region::Empty => e.adds_solid(),
                crate::Region::Solid(m) => e.changes_solid(m),
                crate::Region::Mixed => true,
            }
        })
    }

    /// Does any edit reach into this box (with the quarter-voxel dilation)?
    pub fn touches(&self, level: LevelIndex, b: VoxelBox) -> bool {
        self.touches_region(level, b, crate::Region::Mixed)
    }

    /// Apply all edits, in order, to one brick's materials.
    pub fn apply(&self, level: LevelIndex, min: IVec3, mats: &mut [u16; 512]) {
        let inner = self.inner.read().unwrap();
        if inner.edits.is_empty() {
            return;
        }
        let vs = voxel_size(level);
        let (lo, hi) = box_metres(level, VoxelBox { min, size: 8 });
        for i in inner.query(lo, hi, vs) {
            let e = &inner.edits[i as usize];
            // Solid when the shape's signed distance at the voxel centre is
            // within a quarter voxel (the same rule the fields use).
            let limit = 0.25 * vs;
            for z in 0..8 {
                for y in 0..8 {
                    for x in 0..8 {
                        let p = (min + IVec3::new(x, y, z)).as_dvec3() * vs + DVec3::splat(0.5 * vs);
                        if e.shape.sdf(p) <= limit {
                            e.apply_voxel(&mut mats[cell512(x as u32, y as u32, z as u32) as usize]);
                        }
                    }
                }
            }
        }
    }

    /// World-space box (metres) of the most recent `n` edits combined.
    pub fn bounds_of_last(&self, n: usize) -> Option<(DVec3, DVec3)> {
        let inner = self.inner.read().unwrap();
        let tail = &inner.bounds[inner.bounds.len().saturating_sub(n)..];
        union_bounds(tail.iter().copied())
    }
}

/// Smallest box containing all the given boxes.
pub fn union_bounds(it: impl IntoIterator<Item = (DVec3, DVec3)>) -> Option<(DVec3, DVec3)> {
    it.into_iter().fold(None, |acc, (lo, hi)| {
        Some(match acc {
            None => (lo, hi),
            Some((a, b)) => (a.min(lo), b.max(hi)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carve_then_fill_order() {
        let l = EditList::default();
        l.push(Edit::sphere(DVec3::splat(0.25), 0.2, 0));
        l.push(Edit::sphere(DVec3::splat(0.25), 0.1, 18));
        let mut m = [5u16; 512];
        l.apply(0, IVec3::ZERO, &mut m);
        let c = cell512(3, 3, 3) as usize; // centre voxel at 0.21875 m
        assert_eq!(m[c], 18);
        assert_eq!(m[cell512(1, 3, 3) as usize], 0);
        assert_eq!(m[cell512(7, 7, 7) as usize], 5);
        assert!(l.touches(0, VoxelBox { min: IVec3::ZERO, size: 8 }));
        assert!(!l.touches(
            0,
            VoxelBox {
                min: IVec3::splat(64),
                size: 8
            }
        ));
    }

    #[test]
    fn shape_distances() {
        let b = Shape::Box {
            min: DVec3::ZERO,
            max: DVec3::ONE,
        };
        assert!(b.sdf(DVec3::splat(0.5)) < 0.0);
        assert!((b.sdf(DVec3::new(2.0, 0.5, 0.5)) - 1.0).abs() < 1e-9);
        let c = Shape::Cylinder {
            base: DVec3::ZERO,
            height: 2.0,
            radius: 1.0,
        };
        assert!(c.sdf(DVec3::new(0.0, 1.0, 0.0)) < 0.0);
        assert!(c.sdf(DVec3::new(0.0, -0.5, 0.0)) > 0.0);
        assert!((c.sdf(DVec3::new(3.0, 1.0, 0.0)) - 2.0).abs() < 1e-9);
        let k = Shape::Capsule {
            a: DVec3::ZERO,
            b: DVec3::new(0.0, 0.0, 4.0),
            radius: 0.5,
        };
        assert!(k.sdf(DVec3::new(0.0, 0.0, 2.0)) < 0.0);
        assert!((k.sdf(DVec3::new(0.0, 2.0, 2.0)) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn paint_and_replace_leave_air() {
        let l = EditList::default();
        let all = Shape::Box {
            min: DVec3::splat(-1.0),
            max: DVec3::splat(2.0),
        };
        l.push(Edit {
            shape: all,
            mode: EditMode::Paint,
            material: 7,
        });
        l.push(Edit {
            shape: all,
            mode: EditMode::Replace { from: 7 },
            material: 9,
        });
        let mut m = [0u16; 512];
        m[0] = 3;
        m[1] = 4;
        l.apply(0, IVec3::ZERO, &mut m);
        assert_eq!(m[0], 9);
        assert_eq!(m[1], 9);
        assert_eq!(m[2], 0);
        // A paint cannot make empty space solid.
        let b = VoxelBox { min: IVec3::ZERO, size: 8 };
        assert!(!l.touches_region(0, b, crate::Region::Empty));
        assert!(l.touches_region(0, b, crate::Region::Solid(3)));
    }

    #[test]
    fn index_matches_linear_scan() {
        // Many small edits spread over 1 km plus a few huge ones: the grid
        // must give exactly the edits a full scan would, in order.
        let l = EditList::default();
        let mut s = 12345u64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % 100_000) as f64 / 100.0 - 500.0
        };
        for i in 0..2000 {
            let c = DVec3::new(rnd(), rnd() * 0.1, rnd());
            let r = if i % 500 == 0 { 300.0 } else { 0.5 + (i % 7) as f64 };
            l.push(Edit::sphere(c, r, (i % 3) as u16));
        }
        let inner = l.inner.read().unwrap();
        for q in 0..200 {
            let lo = DVec3::new(rnd(), rnd() * 0.1, rnd());
            let hi = lo + DVec3::splat(0.5 + (q % 40) as f64);
            let got = inner.query(lo, hi, 0.0625);
            let want: Vec<u32> = (0..inner.edits.len() as u32)
                .filter(|&i| overlaps(inner.bounds[i as usize], lo, hi, 0.0625))
                .collect();
            assert_eq!(got, want);
        }
    }
}
