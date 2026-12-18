//! World coordinates and level math.
//!
//! A world position is an integer level-0 chunk coordinate plus a float
//! offset inside that chunk. The GPU only ever sees positions relative to a
//! clipmap origin, so precision is the same 20 km from spawn as at spawn.

use glam::{DVec3, IVec3, Vec3};
use serde::Serialize;

/// Edge length of one level-0 voxel in metres (16x Minecraft detail).
pub const VOXEL_SIZE_L0: f64 = 0.0625;
/// Voxels per brick edge.
pub const BRICK_VOXELS: i32 = 8;
/// Bricks per sector edge.
pub const SECTOR_BRICKS: i32 = 8;
/// Sectors per chunk edge.
pub const CHUNK_SECTORS: i32 = 4;
/// Voxels per sector edge (64).
pub const SECTOR_VOXELS: i32 = BRICK_VOXELS * SECTOR_BRICKS;
/// Voxels per chunk edge (256).
pub const CHUNK_VOXELS: i32 = SECTOR_VOXELS * CHUNK_SECTORS;
/// Edge length of a level-0 chunk in metres (16 m).
pub const CHUNK_SIZE_L0: f64 = VOXEL_SIZE_L0 * CHUNK_VOXELS as f64;

/// Clipmap level. Level `L` uses voxels of `6.25 cm * 2^L`. Levels are
/// numbered relative to the world grid so finer levels can later take
/// negative numbers (32-64x props).
pub type LevelIndex = i8;

/// Voxel edge length in metres at a level.
pub fn voxel_size(level: LevelIndex) -> f64 {
    VOXEL_SIZE_L0 * 2f64.powi(level as i32)
}

/// Chunk edge length in metres at a level.
pub fn chunk_size(level: LevelIndex) -> f64 {
    CHUNK_SIZE_L0 * 2f64.powi(level as i32)
}

/// Integer chunk coordinate on some level's chunk grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct ChunkCoord(pub [i32; 3]);

impl ChunkCoord {
    pub fn as_ivec3(self) -> IVec3 {
        IVec3::from_array(self.0)
    }

    /// Slot in a wrap-around table of `table` entries per axis.
    pub fn wrap_slot(self, table: i32) -> [i32; 3] {
        self.0.map(|c| c.rem_euclid(table))
    }
}

/// A position in the world: level-0 chunk plus offset in metres inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldPos {
    pub chunk: IVec3,
    pub offset: Vec3,
}

impl WorldPos {
    pub fn from_metres(p: DVec3) -> Self {
        let c = (p / CHUNK_SIZE_L0).floor();
        let offset = p - c * CHUNK_SIZE_L0;
        Self {
            chunk: c.as_ivec3(),
            offset: offset.as_vec3(),
        }
    }

    /// Absolute position in metres. Exact enough for CPU-side math; never
    /// send this to the GPU directly.
    pub fn to_metres(self) -> DVec3 {
        self.chunk.as_dvec3() * CHUNK_SIZE_L0 + self.offset.as_dvec3()
    }

    /// Move by a delta in metres, keeping the offset inside its chunk.
    pub fn translate(self, delta: Vec3) -> Self {
        let mut p = self;
        p.offset += delta;
        p.normalize()
    }

    fn normalize(mut self) -> Self {
        let size = CHUNK_SIZE_L0 as f32;
        let shift = (self.offset / size).floor();
        self.chunk += shift.as_ivec3();
        self.offset -= shift * size;
        // Guard against offset == size after rounding.
        for i in 0..3 {
            if self.offset[i] >= size {
                self.offset[i] -= size;
                self.chunk[i] += 1;
            }
        }
        self
    }

    /// Chunk containing this position on a level's chunk grid.
    pub fn chunk_at_level(self, level: LevelIndex) -> ChunkCoord {
        let s = 1i32 << level.max(0);
        let off = (self.offset.as_dvec3() / CHUNK_SIZE_L0).floor().as_ivec3();
        let c = self.chunk + off;
        ChunkCoord(c.to_array().map(|v| v.div_euclid(s)))
    }

    /// Position relative to an origin, in metres, as f32. Safe to send to
    /// the GPU when the origin is near the camera.
    pub fn relative_to(self, origin: WorldPos) -> Vec3 {
        let dc = (self.chunk - origin.chunk).as_vec3() * CHUNK_SIZE_L0 as f32;
        dc + (self.offset - origin.offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(CHUNK_VOXELS, 256);
        assert_eq!(CHUNK_SIZE_L0, 16.0);
        assert_eq!(voxel_size(0), 0.0625);
        assert_eq!(voxel_size(6), 4.0);
        assert_eq!(chunk_size(6), 1024.0);
    }

    #[test]
    fn world_pos_roundtrip_far_from_spawn() {
        let p = DVec3::new(20_000.3, -153.25, -47_123.9);
        let w = WorldPos::from_metres(p);
        assert!((w.to_metres() - p).length() < 1e-3);
        assert!(w.offset.min_element() >= 0.0 && w.offset.max_element() < 16.0);
    }

    #[test]
    fn translate_crosses_chunks() {
        let w = WorldPos::default().translate(Vec3::new(-0.5, 33.0, 16.0));
        assert_eq!(w.chunk, IVec3::new(-1, 2, 1));
        assert!((w.offset - Vec3::new(15.5, 1.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn relative_precision_is_constant() {
        let a = WorldPos::from_metres(DVec3::new(1.0e6, 0.0, 1.0e6));
        let b = a.translate(Vec3::new(0.01, 0.0, 0.0));
        let d = b.relative_to(a);
        assert!((d.x - 0.01).abs() < 1e-5);
    }

    #[test]
    fn chunk_at_level_floors_negative() {
        let w = WorldPos::from_metres(DVec3::new(-1.0, 0.0, 40.0));
        assert_eq!(w.chunk_at_level(0), ChunkCoord([-1, 0, 2]));
        assert_eq!(w.chunk_at_level(1), ChunkCoord([-1, 0, 1]));
        assert_eq!(w.chunk_at_level(2), ChunkCoord([-1, 0, 0]));
    }

    #[test]
    fn wrap_slot_negative() {
        assert_eq!(ChunkCoord([-1, 8, -9]).wrap_slot(8), [7, 0, 7]);
    }
}
