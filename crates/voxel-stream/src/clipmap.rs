//! Level boxes and their wrap-around clip tables.
//!
//! Every level keeps a cube of `box_chunks` chunks on its own chunk grid,
//! placed at `floor(camera / chunk size) - box / 2`. A finer box always lies
//! inside the next coarser one. Chunk `c` lives in clip table slot
//! `c mod table` on each axis; `table >= box + 2` leaves a one-chunk margin
//! on each side so an evicted chunk's slot is never needed by a new chunk
//! in the same frame.

use glam::IVec3;
use serde::Serialize;
use voxel_core::{ChunkCoord, LevelIndex, WorldPos};

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ClipLayout {
    pub levels: u32,
    pub box_chunks: i32,
    pub table: i32,
}

impl ClipLayout {
    pub fn new(levels: u32, box_chunks: u32, table: u32) -> Self {
        assert!(
            table.is_power_of_two() && table >= box_chunks + 2,
            "clip table {table} too small for box {box_chunks}"
        );
        Self {
            levels,
            box_chunks: box_chunks as i32,
            table: table as i32,
        }
    }

    pub fn slots_per_level(&self) -> u32 {
        (self.table * self.table * self.table) as u32
    }

    pub fn slot(&self, c: ChunkCoord) -> u32 {
        let t = self.table;
        let w = c.wrap_slot(t);
        (w[0] + t * (w[1] + t * w[2])) as u32
    }

    /// Box of a level for a camera position.
    pub fn level_box(&self, level: LevelIndex, cam: WorldPos) -> LevelBox {
        let c = cam.chunk_at_level(level).as_ivec3();
        LevelBox {
            level,
            min: c - IVec3::splat(self.box_chunks / 2),
            size: self.box_chunks,
        }
    }

    /// How far outside the box (in chunks) a chunk may drift before
    /// eviction.
    pub fn margin(&self) -> i32 {
        (self.table - self.box_chunks) / 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LevelBox {
    pub level: LevelIndex,
    /// Min chunk on the level's grid.
    pub min: IVec3,
    pub size: i32,
}

impl LevelBox {
    pub fn contains(&self, c: IVec3) -> bool {
        c.cmpge(self.min).all() && c.cmplt(self.min + IVec3::splat(self.size)).all()
    }

    /// Inside the box grown by `margin` chunks on every side.
    pub fn contains_with_margin(&self, c: IVec3, margin: i32) -> bool {
        c.cmpge(self.min - IVec3::splat(margin)).all() && c.cmplt(self.min + IVec3::splat(self.size + margin)).all()
    }

    pub fn chunks(&self) -> impl Iterator<Item = IVec3> + '_ {
        let s = self.size;
        (0..s * s * s).map(move |i| self.min + IVec3::new(i % s, i / s % s, i / (s * s)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn boxes_nest() {
        let l = ClipLayout::new(7, 6, 8);
        for p in [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(15.9, -3.0, 1234.5),
            DVec3::new(-20_000.0, 300.0, 7.0),
        ] {
            let cam = WorldPos::from_metres(p);
            for level in 0..6i8 {
                let fine = l.level_box(level, cam);
                let coarse = l.level_box(level + 1, cam);
                // Fine box in coarse chunk units.
                let lo = fine.min.as_dvec3() / 2.0;
                let hi = (fine.min + IVec3::splat(fine.size)).as_dvec3() / 2.0;
                assert!(lo.cmpge(coarse.min.as_dvec3()).all(), "level {level} at {p}");
                assert!(
                    hi.cmple((coarse.min + IVec3::splat(coarse.size)).as_dvec3()).all(),
                    "level {level} at {p}"
                );
            }
        }
    }

    #[test]
    fn slots_unique_inside_box_plus_margin() {
        let l = ClipLayout::new(7, 6, 8);
        let b = l.level_box(0, WorldPos::from_metres(DVec3::new(-77.0, 5.0, 300.0)));
        let m = l.margin();
        let mut seen = std::collections::HashSet::new();
        for z in -m..b.size + m {
            for y in -m..b.size + m {
                for x in -m..b.size + m {
                    assert!(seen.insert(l.slot(ChunkCoord((b.min + IVec3::new(x, y, z)).to_array()))));
                }
            }
        }
    }
}
