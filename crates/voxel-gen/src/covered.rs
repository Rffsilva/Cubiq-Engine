//! Edits that later edits have written over.
//!
//! A game that moves water, opens doors or redraws a board writes the same
//! places again and again. Only what was written last shows, so the edits
//! under it can be forgotten: the world stays the same and the list stays
//! as short as what is there to see.
//!
//! An edit is written over when each point of it lies in a later fill or
//! carve. The chunk builder takes a voxel for solid when its centre is
//! within a quarter voxel of the shape, at every level of detail, so what
//! covers a shape's points covers its voxels at every level too.

use glam::{DVec3, IVec3};
use voxel_core::hash::IntMap;

use crate::edits::{Edit, EditMode, Shape};

/// Grid cell edge for finding later edits, metres.
const CELL: f64 = 2.0;
/// Edits that reach more cells than this are looked through one by one.
const MAX_CELLS: i64 = 512;
/// Give up on an edit that is left in more pieces than this.
const MAX_PIECES: usize = 48;

type Bounds = (DVec3, DVec3);

fn inside(a: Bounds, b: Bounds) -> bool {
    a.0.cmpge(b.0).all() && a.1.cmple(b.1).all()
}

fn cells((lo, hi): Bounds) -> (IVec3, IVec3, i64) {
    let (a, b) = ((lo / CELL).floor().as_ivec3(), (hi / CELL).floor().as_ivec3());
    let n = (b - a + IVec3::ONE).as_i64vec3();
    (a, b, n.x * n.y * n.z)
}

/// Whether `later` leaves nothing of an edit within `b` to see by itself.
fn hides(later: &Edit, b: Bounds) -> bool {
    match later.shape {
        Shape::Box { min, max } => inside(b, (min, max)),
        // Convex: all of the box is inside when its corners are.
        Shape::Sphere { .. } | Shape::Cylinder { .. } | Shape::Capsule { .. } => (0..8).all(|c| {
            let p = DVec3::select(glam::BVec3::new(c & 1 != 0, c & 2 != 0, c & 4 != 0), b.1, b.0);
            later.shape.sdf(p) <= 0.0
        }),
        Shape::Model { .. } => false,
    }
}

/// `a` without box `b`, added to `out`.
fn cut(mut a: Bounds, b: Bounds, out: &mut Vec<Bounds>) {
    if a.0.cmpge(b.1).any() || a.1.cmple(b.0).any() {
        out.push(a);
        return;
    }
    for i in 0..3 {
        if a.0[i] < b.0[i] {
            let mut side = a;
            side.1[i] = b.0[i];
            out.push(side);
            a.0[i] = b.0[i];
        }
        if a.1[i] > b.1[i] {
            let mut side = a;
            side.0[i] = b.1[i];
            out.push(side);
            a.1[i] = b.1[i];
        }
    }
}

/// For each edit of a list, in order: whether anything of it can still
/// show. Edits that are not needed any more are false.
pub fn needed(edits: &[Edit]) -> Vec<bool> {
    let mut keep = vec![true; edits.len()];
    // Later edits that replace whatever was there, by the cells they reach.
    let mut grid: IntMap<IVec3, Vec<u32>> = IntMap::default();
    let mut large: Vec<u32> = Vec::new();
    let mut near: Vec<u32> = Vec::new();
    for (i, e) in edits.iter().enumerate().rev() {
        let b = e.shape.bounds();
        let (lo, hi, n) = cells(b);
        near.clear();
        near.extend_from_slice(&large);
        let mut alone = large.iter().any(|&l| hides(&edits[l as usize], b));
        if !alone && n <= MAX_CELLS {
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        if let Some(l) = grid.get(&IVec3::new(x, y, z)) {
                            near.extend_from_slice(l);
                        }
                    }
                }
            }
            near.sort_unstable();
            near.dedup();
            alone = near.iter().any(|&l| {
                let l = &edits[l as usize];
                hides(l, b) || (l.shape == e.shape && !matches!(l.shape, Shape::Model { .. }))
            });
        }
        if alone || together(edits, &near, b) {
            keep[i] = false;
            continue;
        }
        if !matches!(e.mode, EditMode::Fill | EditMode::Carve) || matches!(e.shape, Shape::Model { .. }) {
            continue;
        }
        if n > MAX_CELLS {
            large.push(i as u32);
            continue;
        }
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    grid.entry(IVec3::new(x, y, z)).or_default().push(i as u32);
                }
            }
        }
    }
    keep
}

/// Whether the boxes among later edits cover `b` between them.
fn together(edits: &[Edit], later: &[u32], b: Bounds) -> bool {
    let mut left = vec![b];
    let mut next = Vec::new();
    for &l in later {
        let Shape::Box { min, max } = edits[l as usize].shape else {
            continue;
        };
        next.clear();
        for p in left.drain(..) {
            cut(p, (min, max), &mut next);
        }
        std::mem::swap(&mut left, &mut next);
        if left.is_empty() {
            return true;
        }
        if left.len() > MAX_PIECES {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::EditList;
    use voxel_core::hash::hash_u32;

    fn boxed(min: [f64; 3], max: [f64; 3], material: u16) -> Edit {
        Edit {
            shape: Shape::Box {
                min: DVec3::from_array(min),
                max: DVec3::from_array(max),
            },
            mode: if material == 0 { EditMode::Carve } else { EditMode::Fill },
            material,
        }
    }

    #[test]
    fn covered_by_one_or_by_several() {
        let one = [boxed([0.0; 3], [1.0; 3], 1), boxed([-1.0; 3], [2.0; 3], 0)];
        assert_eq!(needed(&one), [false, true]);
        // Two halves; then one of them a little short.
        let a = boxed([0.0; 3], [1.0; 3], 1);
        let left = boxed([0.0; 3], [0.5, 1.0, 1.0], 2);
        let right = boxed([0.5, 0.0, 0.0], [1.0; 3], 3);
        let short = boxed([0.51, 0.0, 0.0], [1.0; 3], 3);
        assert_eq!(needed(&[a.clone(), left.clone(), right]), [false, true, true]);
        assert_eq!(needed(&[a.clone(), left, short]), [true; 3]);
        // Paint keeps what is under it; the same ball again does not.
        let paint = Edit {
            mode: EditMode::Paint,
            ..a.clone()
        };
        assert_eq!(needed(&[a, paint]), [true, true]);
        let ball = Edit::sphere(DVec3::ONE, 0.7, 4);
        assert_eq!(needed(&[ball.clone(), ball]), [false, true]);
    }

    #[test]
    fn the_world_is_the_same_without_them_at_every_level() {
        // A few hundred random edits in 6 m, many of them over others.
        let r = |i: u32, k: u32, n: u32| (hash_u32(i * 31 + k) % n) as f64;
        let edits: Vec<Edit> = (0..600u32)
            .map(|i| {
                let lo = DVec3::new(r(i, 1, 24), r(i, 2, 24), r(i, 3, 24)) * 0.25;
                let size = DVec3::new(r(i, 4, 12) + 1.0, r(i, 5, 12) + 1.0, r(i, 6, 12) + 1.0) * 0.25;
                let material = r(i, 7, 5) as u16;
                match r(i, 8, 8) as u32 {
                    0 => Edit::sphere(lo, 0.2 + r(i, 9, 10) * 0.15, material),
                    1 => Edit {
                        shape: Shape::Box { min: lo, max: lo + size },
                        mode: EditMode::Paint,
                        material: material + 1,
                    },
                    2 => Edit {
                        shape: Shape::Cylinder {
                            base: lo,
                            height: size.y,
                            radius: size.x,
                        },
                        mode: EditMode::Fill,
                        material: material + 1,
                    },
                    _ => boxed(lo.to_array(), (lo + size).to_array(), material),
                }
            })
            .collect();
        let keep = needed(&edits);
        let kept = keep.iter().filter(|k| **k).count();
        assert!(kept < 500, "{kept} of 600 kept");
        let (all, few) = (EditList::default(), EditList::default());
        all.extend(edits.iter().cloned());
        few.extend(edits.into_iter().zip(&keep).filter(|(_, k)| **k).map(|(e, _)| e));
        for level in 0..5i8 {
            let n = (12 >> level) + 2;
            for bz in -2..n {
                for by in -2..n {
                    for bx in -2..n {
                        let min = IVec3::new(bx, by, bz) * 8;
                        let (mut a, mut b) = ([9u16; 512], [9u16; 512]);
                        all.apply(level, min, &mut a);
                        few.apply(level, min, &mut b);
                        assert_eq!(a, b, "level {level} brick {min}");
                    }
                }
            }
        }
    }
}
