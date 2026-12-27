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

mod asleep;
pub mod blocks;
pub mod builder;
pub mod city;
pub mod covered;
pub mod edits;
pub mod features;
pub mod flat;
pub mod forest;
pub mod lattice;
pub mod layered;
pub mod noise;
pub mod places;
pub mod terrain;

use glam::{DVec3, IVec3};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use voxel_core::coords::CHUNK_VOXELS;
use voxel_core::format::ChunkData;
use voxel_core::hash::IntMap;
use voxel_core::{ChunkCoord, LevelIndex};

pub use asleep::{models_awake, set_model_room};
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
    /// As `generate` (same result), for chunks being edited: keeps the
    /// chunk, so after the next edit only the bricks it reached are worked
    /// out. Costs memory, so it is for chunks near the player. Runs on
    /// worker threads.
    fn regenerate(&self, level: LevelIndex, chunk: ChunkCoord) -> ChunkData {
        self.generate(level, chunk)
    }
    /// A reasonable camera start, in metres.
    fn spawn_point(&self) -> DVec3;
    /// Approximate ground height at (x, z) in metres (camera placement).
    fn ground_height(&self, x: f64, z: f64) -> f64;
    /// Name of the biome at (x, z), for generators that have biomes.
    fn biome(&self, _x: f64, _z: f64) -> Option<String> {
        None
    }
    /// Rivers, sites and roads, for generators that have them.
    fn places(&self) -> Option<Arc<places::Places>> {
        None
    }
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
    /// Work out and remember what `classify` needs to answer without a
    /// context. Runs on worker threads, before a chunk is generated.
    fn prepare(&self, _level: LevelIndex, _chunk: ChunkCoord) {}
    /// See [`ChunkSource::places`].
    fn places(&self) -> Option<&Arc<places::Places>> {
        None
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
    /// See [`ChunkSource::biome`].
    fn biome(&self, _x: f64, _z: f64) -> Option<String> {
        None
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

/// A chunk kept for quick rebuilding after edits.
struct Kept<C> {
    ctx: Arc<C>,
    data: ChunkData,
    /// `data` holds at least every edit before this.
    mark: edits::EditMark,
}

type KeptKey = (LevelIndex, ChunkCoord);
type KeptEntry<C> = (KeptKey, Arc<Kept<C>>);

/// Chunks kept (about 1 MB each): those around the player at every level.
const KEPT_CHUNKS: usize = 64;
/// More edits than this at once are patched as one box around them all.
const PATCH_BOXES: usize = 64;

/// A field plus the edit list, as a [`ChunkSource`].
pub struct Source<F: Field> {
    pub field: F,
    pub edits: Arc<EditList>,
    pub name: &'static str,
    ctx_cache: Mutex<VecDeque<(CtxKey, Arc<F::Ctx>)>>,
    /// Least recently used first.
    kept: Mutex<VecDeque<KeptEntry<F::Ctx>>>,
}

impl<F: Field> Source<F> {
    pub fn new(field: F, edits: Arc<EditList>, name: &'static str) -> Self {
        Self {
            field,
            edits,
            name,
            ctx_cache: Mutex::new(VecDeque::new()),
            kept: Mutex::new(VecDeque::new()),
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

    fn kept(&self, key: KeptKey) -> Option<Arc<Kept<F::Ctx>>> {
        let mut kept = self.kept.lock().unwrap();
        let i = kept.iter().position(|(k, _)| *k == key)?;
        let e = kept.remove(i)?;
        let out = e.1.clone();
        kept.push_back(e);
        Some(out)
    }

    /// A context of the same column that a kept chunk already holds.
    fn kept_context(&self, level: LevelIndex, chunk: ChunkCoord) -> Option<Arc<F::Ctx>> {
        let want = self.field.context_key(chunk);
        let kept = self.kept.lock().unwrap();
        let found = kept.iter().find(|((l, c), _)| *l == level && self.field.context_key(*c) == want);
        found.map(|(_, k)| k.ctx.clone())
    }

    fn keep(&self, key: KeptKey, k: Kept<F::Ctx>) {
        let mut kept = self.kept.lock().unwrap();
        if let Some(i) = kept.iter().position(|(o, _)| *o == key) {
            kept.remove(i);
        } else if kept.len() >= KEPT_CHUNKS {
            kept.pop_front();
        }
        kept.push_back((key, Arc::new(k)));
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

    fn regenerate(&self, level: LevelIndex, chunk: ChunkCoord) -> ChunkData {
        let key = (level, chunk);
        // Taken first: an edit that arrives meanwhile may already be in the
        // result, and is worked out again next time.
        let mark = self.edits.mark();
        let old = self.kept(key);
        let since = old.as_ref().and_then(|o| self.edits.since(o.mark));
        let (ctx, data) = match (old, since) {
            (Some(old), Some(edits)) => {
                let vs = voxel_core::coords::voxel_size(level);
                let mut boxes: Vec<(DVec3, DVec3)> = edits;
                if boxes.len() > PATCH_BOXES {
                    boxes = union_bounds(boxes).into_iter().collect();
                }
                let cb = builder::chunk_box(chunk);
                let (c0, c1) = (cb.min, cb.min + IVec3::splat(cb.size - 1));
                let changed: Vec<(IVec3, IVec3)> = boxes
                    .iter()
                    .map(|(lo, hi)| {
                        (
                            (*lo / vs).floor().as_ivec3() - IVec3::ONE,
                            (*hi / vs).floor().as_ivec3() + IVec3::ONE,
                        )
                    })
                    .filter(|(lo, hi)| lo.cmple(c1).all() && hi.cmpge(c0).all())
                    .collect();
                if changed.is_empty() {
                    return old.data.clone();
                }
                let patch = builder::Patch {
                    old: &old.data,
                    changed: &changed,
                };
                let data = builder::build_chunk(&self.field, &self.edits, &old.ctx, level, chunk, Some(&patch));
                (old.ctx.clone(), data)
            }
            _ => {
                let ctx = self
                    .kept_context(level, chunk)
                    .unwrap_or_else(|| Arc::new(self.field.context(level, chunk)));
                let data = builder::build_chunk(&self.field, &self.edits, &ctx, level, chunk, None);
                (ctx, data)
            }
        };
        let out = data.clone();
        self.keep(key, Kept { ctx, data, mark });
        out
    }

    fn spawn_point(&self) -> DVec3 {
        self.field.spawn_point()
    }

    fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.field.ground_height(x, z)
    }

    fn biome(&self, x: f64, z: f64) -> Option<String> {
        self.field.biome(x, z)
    }

    fn places(&self) -> Option<Arc<places::Places>> {
        self.field.places().cloned()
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
    /// A world of whole 1 m blocks, described by data.
    Blocks(Box<blocks::BlocksSpec<u16>>),
}

impl Generator {
    /// For generators with biomes: how far out it looked (metres from
    /// the centre: six biome regions, 2 to 20 km) and the share of the
    /// land each biome covers there, in the order of the spec, with its
    /// name. None for generators without biomes.
    pub fn biome_coverage(&self, seed: u32) -> Option<(f32, Vec<(String, f32)>)> {
        let mut spec = match self {
            Generator::Layered(s) => (**s).clone(),
            Generator::Blocks(b) => b.land.clone(),
            _ => return None,
        };
        spec.scatter.clear();
        spec.places = None;
        let radius = (6.0 * spec.biome_size_m).clamp(2000.0, 20000.0);
        let names: Vec<String> = spec.biomes.iter().map(|b| b.name.clone()).collect();
        let share = layered::Layered::new(spec, seed).biome_coverage(radius);
        Some((radius, names.into_iter().zip(share).collect()))
    }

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
            Generator::Blocks(spec) => Arc::new(Source::new(blocks::Blocks::new((**spec).clone(), seed), edits, "blocks")),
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
