//! World edits: spheres carved out or filled in.
//!
//! Edits live in a list that the chunk builder applies after the scene's
//! field, so a chunk regenerated at any level shows the same edit, at that
//! level's resolution with the same quarter-volume rule. There is no CPU
//! copy of voxel data; changing the world means regenerating the chunks an
//! edit touches.

use glam::{DVec3, IVec3};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};
use voxel_core::LevelIndex;
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;

use crate::VoxelBox;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    /// Centre in world metres.
    pub center: DVec3,
    pub radius: f64,
    /// 0 carves; anything else fills with that material.
    pub material: u16,
}

#[derive(Default)]
pub struct EditList {
    edits: RwLock<Vec<Edit>>,
    version: AtomicU64,
}

fn box_metres(level: LevelIndex, b: VoxelBox) -> (DVec3, DVec3) {
    let vs = voxel_size(level);
    (b.min.as_dvec3() * vs, (b.min + IVec3::splat(b.size)).as_dvec3() * vs)
}

fn sphere_box_overlap(e: &Edit, lo: DVec3, hi: DVec3, pad: f64) -> bool {
    let c = e.center.clamp(lo, hi);
    (c - e.center).length_squared() <= (e.radius + pad).powi(2)
}

impl EditList {
    pub fn push(&self, e: Edit) {
        self.edits.write().unwrap().push(e);
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn clear(&self) {
        self.edits.write().unwrap().clear();
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn len(&self) -> usize {
        self.edits.read().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Does any edit reach into this box (with the quarter-voxel dilation)?
    pub fn touches(&self, level: LevelIndex, b: VoxelBox) -> bool {
        let edits = self.edits.read().unwrap();
        if edits.is_empty() {
            return false;
        }
        let (lo, hi) = box_metres(level, b);
        let pad = voxel_size(level);
        edits.iter().any(|e| sphere_box_overlap(e, lo, hi, pad))
    }

    /// Apply all edits, in order, to one brick's materials.
    pub fn apply(&self, level: LevelIndex, min: IVec3, mats: &mut [u16; 512]) {
        let edits = self.edits.read().unwrap();
        if edits.is_empty() {
            return;
        }
        let vs = voxel_size(level);
        let (lo, hi) = box_metres(level, VoxelBox { min, size: 8 });
        for e in edits.iter().filter(|e| sphere_box_overlap(e, lo, hi, vs)) {
            // Solid when the sphere's signed distance at the voxel centre is
            // within a quarter voxel (the same rule the fields use).
            let r = e.radius + 0.25 * vs;
            let r2 = r * r;
            for z in 0..8 {
                for y in 0..8 {
                    for x in 0..8 {
                        let p = (min + IVec3::new(x, y, z)).as_dvec3() * vs + DVec3::splat(0.5 * vs);
                        if (p - e.center).length_squared() <= r2 {
                            mats[cell512(x as u32, y as u32, z as u32) as usize] = e.material;
                        }
                    }
                }
            }
        }
    }

    /// World-space box (metres) of the most recent `n` edits combined.
    pub fn bounds_of_last(&self, n: usize) -> Option<(DVec3, DVec3)> {
        let edits = self.edits.read().unwrap();
        let tail = &edits[edits.len().saturating_sub(n)..];
        tail.iter().fold(None, |acc, e| {
            let lo = e.center - DVec3::splat(e.radius);
            let hi = e.center + DVec3::splat(e.radius);
            Some(match acc {
                None => (lo, hi),
                Some((a, b)) => (a.min(lo), b.max(hi)),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carve_then_fill_order() {
        let l = EditList::default();
        l.push(Edit {
            center: DVec3::splat(0.25),
            radius: 0.2,
            material: 0,
        });
        l.push(Edit {
            center: DVec3::splat(0.25),
            radius: 0.1,
            material: 18,
        });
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
}
