//! World content sources.
//!
//! The streaming system only knows [`ChunkSource`]; it does not know what
//! produces a chunk. The four stress worlds implement [`Field`] and are
//! turned into chunks by one shared builder, which also applies world
//! edits, so an edit shows up consistently at every level of detail. The
//! real world generator later implements the same traits.
//!
//! Coarse levels are generated directly at their own voxel size, never
//! downsampled. A coarse voxel is solid when the field's signed distance at
//! its centre is at most a quarter of the voxel size: the generator-side
//! version of "solid when at least a quarter of its volume would be solid",
//! which also keeps thin walls and trunks from vanishing.

pub mod builder;
pub mod city;
pub mod edits;
pub mod features;
pub mod forest;
pub mod lattice;
pub mod noise;
pub mod terrain;

use glam::{DVec3, IVec3};
use std::sync::Arc;
use voxel_core::format::ChunkData;
use voxel_core::{ChunkCoord, LevelIndex};

pub use builder::generate_chunk;
pub use edits::{Edit, EditList};

/// Cheap answer for a box of space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Empty,
    Solid(u16),
    Mixed,
}

/// A box of voxels at one level: min corner in level voxel coordinates and
/// edge length in voxels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelBox {
    pub min: IVec3,
    pub size: i32,
}

/// What the streaming system calls.
pub trait ChunkSource: Send + Sync {
    /// Cheap, conservative answer for a whole chunk. Runs on the main
    /// thread when a chunk enters a level box.
    fn classify(&self, level: LevelIndex, chunk: ChunkCoord) -> Region;
    /// Fill one chunk. Deterministic. Runs on worker threads.
    fn generate(&self, level: LevelIndex, chunk: ChunkCoord) -> ChunkData;
    /// A reasonable camera start, in metres.
    fn spawn_point(&self) -> DVec3;
    /// Approximate ground height at (x, z) in metres (camera placement).
    fn ground_height(&self, x: f64, z: f64) -> f64;
    /// Radius around the spawn that scripted camera paths should stay
    /// within (finite scenes); None = unbounded.
    fn play_radius(&self) -> Option<f64> {
        None
    }
    fn name(&self) -> &'static str;
}

/// A scene's density field, evaluated by the shared chunk builder.
pub trait Field: Send + Sync {
    /// Per-chunk precomputation (height maps, nearby features).
    type Ctx;
    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> Self::Ctx;
    /// Conservative classification. With no context it must be cheap.
    fn classify(&self, ctx: Option<&Self::Ctx>, level: LevelIndex, b: VoxelBox) -> Region;
    /// Materials of the 8^3 voxels at `min` (index `x + 8y + 64z`), 0 = air.
    fn fill(&self, ctx: &Self::Ctx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]);
    fn spawn_point(&self) -> DVec3;
    /// Approximate ground height at (x, z), metres.
    fn ground_height(&self, _x: f64, _z: f64) -> f64 {
        self.spawn_point().y - 1.8
    }
    /// See [`ChunkSource::play_radius`].
    fn play_radius(&self) -> Option<f64> {
        None
    }
}

/// Scenes from the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scene {
    Terrain,
    Forest,
    City,
    Lattice,
}

impl Scene {
    pub const ALL: [Scene; 4] = [Scene::Terrain, Scene::Forest, Scene::City, Scene::Lattice];

    pub fn name(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Forest => "forest",
            Self::City => "city",
            Self::Lattice => "lattice",
        }
    }
}

impl std::str::FromStr for Scene {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "terrain" => Ok(Self::Terrain),
            "forest" => Ok(Self::Forest),
            "city" => Ok(Self::City),
            "lattice" => Ok(Self::Lattice),
            o => Err(format!("unknown scene '{o}' (terrain, forest, city, lattice)")),
        }
    }
}

impl std::fmt::Display for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// A field plus the edit list, as a [`ChunkSource`].
pub struct Source<F: Field> {
    pub field: F,
    pub edits: Arc<EditList>,
    pub name: &'static str,
}

impl<F: Field> ChunkSource for Source<F> {
    fn classify(&self, level: LevelIndex, chunk: ChunkCoord) -> Region {
        let b = builder::chunk_box(chunk);
        if self.edits.touches(level, b) {
            return Region::Mixed;
        }
        self.field.classify(None, level, b)
    }

    fn generate(&self, level: LevelIndex, chunk: ChunkCoord) -> ChunkData {
        generate_chunk(&self.field, &self.edits, level, chunk)
    }

    fn spawn_point(&self) -> DVec3 {
        self.field.spawn_point()
    }

    fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.field.ground_height(x, z)
    }

    fn play_radius(&self) -> Option<f64> {
        self.field.play_radius()
    }

    fn name(&self) -> &'static str {
        self.name
    }
}

pub fn make_source(scene: Scene, seed: u32, edits: Arc<EditList>) -> Arc<dyn ChunkSource> {
    let name = scene.name();
    match scene {
        Scene::Terrain => Arc::new(Source {
            field: terrain::Terrain::new(seed, terrain::TerrainStyle::Mountains),
            edits,
            name,
        }),
        Scene::Forest => Arc::new(Source {
            field: forest::Forest::new(seed),
            edits,
            name,
        }),
        Scene::City => Arc::new(Source {
            field: city::City::new(seed),
            edits,
            name,
        }),
        Scene::Lattice => Arc::new(Source {
            field: lattice::Lattice::new(seed),
            edits,
            name,
        }),
    }
}
