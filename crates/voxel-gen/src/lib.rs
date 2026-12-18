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
pub mod flat;
pub mod forest;
pub mod lattice;
pub mod layered;
pub mod noise;
pub mod terrain;

use glam::{DVec3, IVec3};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use voxel_core::coords::CHUNK_VOXELS;
use voxel_core::format::ChunkData;
use voxel_core::hash::IntMap;
use voxel_core::{ChunkCoord, LevelIndex};

pub use builder::generate_chunk;
pub use edits::{Edit, EditList, EditMode, MAX_MODEL_EDGE, MAX_MODEL_VOXELS, MODEL_KEEP, Placement, Shape, VoxelModel, union_bounds};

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
    /// Materials of the 8^3 voxels at `min` (level voxel coordinates, a
    /// multiple of 8), edits included. For queries; not on the streaming path.
    fn sample_brick(&self, level: LevelIndex, min: IVec3, out: &mut [u16; 512]);
    /// Cheap, conservative answer for any cube of voxels, edits included:
    /// `Empty` and `Solid` are promises, `Mixed` means "look". Queries use
    /// it to step over air a sector at a time. For queries; not on the
    /// streaming path.
    fn classify_box(&self, _level: LevelIndex, _b: VoxelBox) -> Region {
        Region::Mixed
    }
}

/// A scene's density field, evaluated by the shared chunk builder.
pub trait Field: Send + Sync {
    /// Per-chunk precomputation (height maps, nearby features).
    type Ctx;
    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> Self::Ctx;
    /// Chunks with the same key (at one level) share a context. A field
    /// whose context does not depend on height returns the same key for a
    /// whole column of chunks, so queries build its height map once.
    fn context_key(&self, chunk: ChunkCoord) -> [i32; 3] {
        chunk.0
    }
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

/// Chunk contexts kept for queries (terrain height maps cost milliseconds
/// and half a megabyte each).
const CTX_CACHE: usize = 32;

/// Height bounds of brick and sector footprints, remembered. A field
/// works them out from a grid of height samples, which costs far more
/// than the brick itself, and the answer is the same for every box above
/// and below: a query that walks down a column asks dozens of times.
#[derive(Default)]
pub(crate) struct BoundsCache(Mutex<IntMap<Footprint, (f32, f32)>>);

/// Level, size and x, z corner of a box of voxels.
type Footprint = (LevelIndex, i32, i32, i32);

/// Footprints remembered (28 bytes each) before starting over.
const BOUNDS_KEPT: usize = 1 << 18;

impl BoundsCache {
    /// The bounds of `b`'s footprint, from `compute` the first time.
    pub(crate) fn get(&self, level: LevelIndex, b: VoxelBox, compute: impl FnOnce() -> (f32, f32)) -> (f32, f32) {
        if b.size > 64 {
            return compute();
        }
        let key = (level, b.size, b.min.x, b.min.z);
        if let Some(v) = self.0.lock().unwrap().get(&key) {
            return *v;
        }
        // Worked out outside the lock: other threads keep going.
        let v = compute();
        let mut cache = self.0.lock().unwrap();
        if cache.len() >= BOUNDS_KEPT {
            cache.clear();
        }
        cache.insert(key, v);
        v
    }
}

type CtxKey = (LevelIndex, [i32; 3]);

/// A field plus the edit list, as a [`ChunkSource`].
pub struct Source<F: Field> {
    pub field: F,
    pub edits: Arc<EditList>,
    pub name: &'static str,
    ctx_cache: Mutex<VecDeque<(CtxKey, Arc<F::Ctx>)>>,
}

impl<F: Field> Source<F> {
    pub fn new(field: F, edits: Arc<EditList>, name: &'static str) -> Self {
        Self {
            field,
            edits,
            name,
            ctx_cache: Mutex::new(VecDeque::new()),
        }
    }

    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> Arc<F::Ctx> {
        let key = (level, self.field.context_key(chunk));
        if let Some((_, c)) = self.ctx_cache.lock().unwrap().iter().find(|(k, _)| *k == key) {
            return c.clone();
        }
        // Built outside the lock: other queries keep going meanwhile.
        let c = Arc::new(self.field.context(level, chunk));
        let mut cache = self.ctx_cache.lock().unwrap();
        if cache.len() >= CTX_CACHE {
            cache.pop_front();
        }
        cache.push_back((key, c.clone()));
        c
    }
}

impl<F: Field> ChunkSource for Source<F>
where
    F::Ctx: Send + Sync,
{
    fn classify(&self, level: LevelIndex, chunk: ChunkCoord) -> Region {
        let b = builder::chunk_box(chunk);
        let r = self.field.classify(None, level, b);
        if r != Region::Mixed && self.edits.touches_region(level, b, r) {
            return Region::Mixed;
        }
        r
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

    fn classify_box(&self, level: LevelIndex, b: VoxelBox) -> Region {
        let r = self.field.classify(None, level, b);
        if r != Region::Mixed && self.edits.touches_region(level, b, r) {
            return Region::Mixed;
        }
        r
    }

    fn sample_brick(&self, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let b = VoxelBox { min, size: 8 };
        match self.field.classify(None, level, b) {
            Region::Empty if !self.edits.touches_region(level, b, Region::Empty) => out.fill(0),
            Region::Solid(m) if !self.edits.touches_region(level, b, Region::Solid(m)) => out.fill(m),
            _ => {
                let chunk = ChunkCoord(min.div_euclid(IVec3::splat(CHUNK_VOXELS)).to_array());
                let ctx = self.context(level, chunk);
                self.field.fill(&ctx, level, min, out);
                self.edits.apply(level, min, out);
            }
        }
    }
}

/// A world generator and its settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Generator {
    /// Mountains with overhangs (`gentle`: the forest scene's rolling hills).
    Terrain {
        gentle: bool,
    },
    Forest,
    City,
    Lattice,
    Flat(flat::Flat),
    Empty,
    /// A world described by data: height layers, biomes, caves, scatter.
    Layered(Box<layered::LayeredSpec<u16>>),
}

impl Generator {
    pub fn source(&self, seed: u32, edits: Arc<EditList>) -> Arc<dyn ChunkSource> {
        use terrain::{Terrain, TerrainStyle};
        match self {
            &Generator::Terrain { gentle } => {
                let style = if gentle { TerrainStyle::Gentle } else { TerrainStyle::Mountains };
                Arc::new(Source::new(Terrain::new(seed, style), edits, "terrain"))
            }
            Generator::Forest => Arc::new(Source::new(forest::Forest::new(seed), edits, "forest")),
            Generator::City => Arc::new(Source::new(city::City::new(seed), edits, "city")),
            Generator::Lattice => Arc::new(Source::new(lattice::Lattice::new(seed), edits, "lattice")),
            Generator::Flat(f) => Arc::new(Source::new(*f, edits, "flat")),
            Generator::Empty => Arc::new(Source::new(flat::Void, edits, "empty")),
            Generator::Layered(spec) => Arc::new(Source::new(layered::Layered::new((**spec).clone(), seed), edits, "layered")),
        }
    }
}

pub fn make_source(scene: Scene, seed: u32, edits: Arc<EditList>) -> Arc<dyn ChunkSource> {
    let g = match scene {
        Scene::Terrain => Generator::Terrain { gentle: false },
        Scene::Forest => Generator::Forest,
        Scene::City => Generator::City,
        Scene::Lattice => Generator::Lattice,
    };
    g.source(seed, edits)
}
