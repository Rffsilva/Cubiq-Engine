//! World content sources.
//!
//! The streaming system only knows this trait; it does not know what
//! produces a chunk. P1 adds the terrain stress world, P2 the forest, city
//! and lattice scenes, and the real world generator later implements the
//! same trait.

use glam::DVec3;
use voxel_core::{ChunkCoord, LevelIndex};

/// Axis-aligned box in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: DVec3,
    pub max: DVec3,
}

/// Cheap answer for a box of space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Empty,
    Solid(u16),
    Mixed,
}

/// Output of one chunk generation. The packed byte layout arrives in P1.
#[derive(Default)]
pub struct ChunkPayload {
    pub bytes: Vec<u8>,
}

pub trait ChunkSource: Send + Sync {
    /// Cheap bound for a box of space: lets the caller skip it entirely.
    fn classify(&self, level: LevelIndex, region: Aabb) -> Region;
    /// Fill one chunk: sectors, brick masks, material blocks. Deterministic.
    fn generate(&self, level: LevelIndex, chunk: ChunkCoord, out: &mut ChunkPayload);
}

/// Scenes named in the plan. Only the name exists in P0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Terrain,
    Forest,
    City,
    Lattice,
}

impl std::str::FromStr for Scene {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "terrain" => Ok(Self::Terrain),
            "forest" => Ok(Self::Forest),
            "city" => Ok(Self::City),
            "lattice" => Ok(Self::Lattice),
            o => Err(format!("unknown scene '{o}'")),
        }
    }
}
