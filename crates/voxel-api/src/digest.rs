//! Digests of a world for agents: what is in it in one call
//! ([`Session::world_describe`]), a text map an agent can read
//! ([`Session::world_text_map`]) and what changed since a journal entry
//! ([`Session::world_changes`]).
//!
//! Everything is sampled column by column, never scanned voxel by voxel,
//! so the cost follows the size of the answer, not the size of the world.
//! Output is deterministic: the same world always gives the same text.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;

use super::{Cancel, Session, op_bounds};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::history::StepKind;
use crate::ops::{StoredOp, Vec3m};
use crate::query::Sampler;

/// Default size budget of a `world_describe` answer, bytes of JSON.
pub const DESCRIBE_BUDGET: usize = 8 * 1024;
/// Largest side of an area any digest looks at, metres.
pub const MAX_AREA_SIDE: f64 = 8192.0;
/// Most characters in a text map row and most rows.
pub const MAX_MAP_COLS: usize = 120;
pub const MAX_MAP_ROWS: usize = 60;
/// Most ground columns one call samples.
const MAX_COLUMNS: usize = 20_000;
/// Air under a top surface at least this tall (metres), with solid below,
/// makes a cell "roofed" (rooms, bridges, overhangs, caves).
const MIN_GAP: f64 = 1.0;
/// A top this far above (or below) the generator's own terrain counts as
/// raised (walls, roofs, trees) or dug.
const RAISED: f64 = 1.0;

// ------------------------------------------------------------------ inputs

/// A top-down rectangle. Corners are [x, z] or [x, y, z] (y is ignored).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub min: Vec<f64>,
    pub max: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    /// 8 x 8 grid, few names: the smallest answer.
    Low,
    /// 16 x 16 grid (the default).
    #[default]
    Normal,
    /// 32 x 32 grid and more names; may pass the size budget.
    High,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DescribeArgs {
    /// Area to summarise. Default: everything built and every entity,
    /// with a margin (64 m around the spawn on an untouched world).
    #[serde(default)]
    pub area: Option<Area>,
    #[serde(default)]
    pub detail: Option<Detail>,
    /// Most entities listed one by one (default 12 low, 24 normal, 100
    /// high; at most 500). Spawns and triggers come first; the rest are
    /// counted by kind.
    #[serde(default)]
    pub max_entities: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MapMode {
    /// Top-down, one letter per cell for the material on top (default).
    /// UPPERCASE: the top is raised 1 m or more above the terrain.
    #[default]
    Top,
    /// Top-down, digits 0-9 for height bands (legend gives the metres).
    Height,
    /// Top-down shapes: . plain ground, ^ raised (walls, hills, trees),
    /// R roofed (air under the top: rooms, bridges, overhangs), v dug, - none.
    Shape,
    /// A vertical slice (side view): rows are heights, top row highest;
    /// letters are materials, '.' air. Choose the plane with axis and at.
    Side,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Columns run along x; the slice is at z = `at`.
    #[default]
    X,
    /// Columns run along z; the slice is at x = `at`.
    Z,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextMapArgs {
    /// Corner [x, z] (or [x, y, z]), metres. Default: the area
    /// world_describe uses (everything built plus entities).
    #[serde(default)]
    pub min: Option<Vec<f64>>,
    #[serde(default)]
    pub max: Option<Vec<f64>>,
    /// Metres per character, 0.25 to 64. Default: the smallest that keeps
    /// the map within 120 columns and 60 rows.
    #[serde(default)]
    pub cell: Option<f64>,
    #[serde(default)]
    pub mode: Option<MapMode>,
    /// Side view only: which way the slice runs (default x).
    #[serde(default)]
    pub axis: Option<Axis>,
    /// Side view only: z (axis x) or x (axis z) of the slice, metres.
    /// Default: the middle of the area.
    #[serde(default)]
    pub at: Option<f64>,
    /// Side view only: [lowest, highest] height shown, metres. Default:
    /// from a little under the lowest ground to just over the highest top.
    #[serde(default)]
    pub y: Option<[f64; 2]>,
    /// Draw entities over the map (default true): S spawn, T trigger,
    /// P prop, @ other named entity, * other unnamed entity.
    #[serde(default)]
    pub entities: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangesArgs {
    /// Entries after this journal entry number (an edit result's seq, a
    /// history_list item, or a previous answer's next_since).
    #[serde(default)]
    pub since: Option<u64>,
    /// Without since: the last this many entries (default 20).
    #[serde(default)]
    pub last: Option<usize>,
    /// Only this author's entries.
    #[serde(default)]
    pub author: Option<String>,
    /// Most entries listed one by one (default 50, at most 500); the
    /// per-author summary covers all of them.
    #[serde(default)]
    pub max_entries: Option<usize>,
}

// ----------------------------------------------------------------- outputs

#[derive(Clone, Debug, Serialize, JsonSchema, PartialEq)]
pub struct Bounds {
    pub min: Vec3m,
    pub max: Vec3m,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AreaInfo {
    /// [x, z] corners, metres.
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// "given", "content" (built things and entities) or "spawn"
    /// (untouched world: around the spawn point).
    pub from: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BiomeShare {
    pub biome: String,
    /// Of the area's samples, 0 to 1.
    pub share: f64,
    /// [x, z] of a sample in it nearest the area's middle, metres.
    pub at: [f64; 2],
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GroundSummary {
    /// Lowest and highest top surface in the area, metres.
    pub min: f64,
    pub max: f64,
    /// Share of the grid's samples with no ground at all (void).
    #[serde(skip_serializing_if = "is_zero")]
    pub void_share: f64,
}

/// A coarse top-down summary: row r, column c covers
/// x in [origin.x + c*cell, +cell], z in [origin.z + r*cell, +cell].
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Grid {
    /// [x, z] of the min corner of row 0, column 0.
    pub origin: [f64; 2],
    pub cell: f64,
    pub cols: usize,
    pub rows: usize,
    /// Highest top in each cell, metres (null: no ground), row by row.
    pub heights: Vec<Vec<Option<f64>>>,
    /// One letter per cell for the material on top (see legend).
    pub top: Vec<String>,
    /// One character per cell: . plain, ^ raised, R roofed, v dug, - none.
    pub shape: Vec<String>,
    pub legend: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MaterialShare {
    pub name: String,
    /// Cubic metres in the sampled box.
    pub m3: f64,
    /// Share of the solid volume in the box.
    pub share: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EntityBrief {
    pub id: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub pos: Vec3m,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<Vec3m>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct KindGroup {
    pub count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<EntityBrief>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EntitySummary {
    pub total: usize,
    /// Entities listed one by one (spawns and triggers first).
    pub listed: usize,
    pub by_kind: BTreeMap<String, KindGroup>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct StampGroup {
    /// Prefab name (null: the prefab was deleted or changed since).
    pub prefab: Option<String>,
    /// First 12 characters of the model's content hash.
    pub model: String,
    pub count: usize,
    /// Metres along x, y, z (unturned).
    pub size_m: Vec3m,
    /// Bottom centres of the first copies, metres.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<Vec3m>,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Listed {
    pub count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct AssetSummary {
    pub prefabs: Listed,
    pub scripts: Listed,
    pub cutscenes: Listed,
    /// Project effects (built-ins not counted); drawn ones as "name.flare".
    pub effects: Listed,
    /// Project rigs (the built-in "player" not counted).
    pub rigs: Listed,
    /// Project sounds (built-ins not counted).
    pub sounds: Listed,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LightSummary {
    /// Hour of the day, or null for the classic fixed afternoon light.
    pub time: Option<f64>,
    /// Sun (or moon) height above the horizon, degrees.
    pub sun_elevation: f64,
    pub fog_m: f64,
    pub exposure: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AuthorStat {
    pub author: String,
    /// Edit batches by this author (active or not).
    pub batches: usize,
    pub last_seq: u64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LastChange {
    pub seq: u64,
    pub author: String,
    pub time: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct JournalSummary {
    /// Journal entries written so far (the last seq).
    pub entries: u64,
    pub edit_batches: usize,
    pub active_batches: usize,
    pub active_ops: usize,
    pub last_change: Option<LastChange>,
    /// Most recent authors first.
    pub authors: Vec<AuthorStat>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<String>,
}

/// Everything an agent needs to start working on a world, in one answer.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldDigest {
    pub world: String,
    pub generator: String,
    pub seed: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The generator's own start point (used when there is no spawn entity).
    pub spawn_point: Vec3m,
    pub area: AreaInfo,
    /// Box of every edit in effect (null: the world is untouched terrain).
    pub content: Option<Bounds>,
    pub ground: Option<GroundSummary>,
    /// Biomes of the area's land (worlds whose generator has biomes), most
    /// land first, each with a point inside it. `game.biome(x, z)` and
    /// `ground_height` name the biome at any point.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub biomes: Vec<BiomeShare>,
    pub grid: Grid,
    /// Solid materials between 1 m under the lowest ground and the highest
    /// top of the area, most volume first.
    pub materials: Vec<MaterialShare>,
    /// Edit ops in effect by kind (fill, carve, paint, replace, stamp).
    pub ops: BTreeMap<String, usize>,
    /// Prefab copies placed with stamp ops, most copies first.
    pub stamps: Vec<StampGroup>,
    pub entities: EntitySummary,
    pub assets: AssetSummary,
    pub lighting: Option<LightSummary>,
    pub journal: JournalSummary,
    /// Warnings worth acting on: missing spawn, spawn in the air, triggers
    /// nothing listens to, missing scripts or prefabs.
    pub notes: Vec<String>,
    /// Calls that show more.
    pub next: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MapMark {
    pub symbol: String,
    pub id: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub col: usize,
    pub row: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TextMap {
    pub mode: MapMode,
    pub cell: f64,
    pub cols: usize,
    pub rows: usize,
    /// Top-down: [x, z] of the min corner of the top-left cell. Side
    /// view: [horizontal coordinate of the left edge, height of the top
    /// edge].
    pub origin: [f64; 2],
    /// How rows and columns map to world coordinates.
    pub axes: String,
    /// The map, one string per row.
    pub map: Vec<String>,
    pub legend: Vec<String>,
    /// Entities drawn on the map, with their cells.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<MapMark>,
    /// Lowest and highest top (top-down) or the heights shown (side), metres.
    pub y_range: Option<[f64; 2]>,
    /// Set when the map was cut short to fit 120 x 60 characters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ChangeEntry {
    pub seq: u64,
    pub author: String,
    pub time: String,
    /// "edit", "undo", "redo", "checkpoint" or "revert".
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Edits: still in effect (false once undone or reverted).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    /// Edits: ops by kind.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ops: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prefabs: Vec<String>,
    /// Box the entry changed (for undo and redo: the target's box).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds>,
    /// Undo and redo: the edit entry turned off or on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<u64>,
    /// Checkpoint name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Revert: every edit after this entry was turned off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<u64>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AuthorChanges {
    pub author: String,
    pub entries: usize,
    pub edits: usize,
    /// Edit entries still in effect.
    pub active_edits: usize,
    pub ops: usize,
    /// Undo, redo and revert entries.
    pub steps: usize,
    pub first_seq: u64,
    pub last_seq: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Bounds>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prefabs: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Changes {
    pub world: String,
    /// The last journal entry.
    pub last_seq: u64,
    /// Entries after this one are covered.
    pub since: u64,
    /// Entries covered (after the author filter).
    pub total: usize,
    /// Newest first, at most max_entries.
    pub entries: Vec<ChangeEntry>,
    /// Per author over every covered entry, most recent first.
    pub by_author: Vec<AuthorChanges>,
    /// Box of every covered edit.
    pub bounds: Option<Bounds>,
    /// Pass as since next time to see only newer entries.
    pub next_since: u64,
    pub notes: Vec<String>,
}

// ----------------------------------------------------------------- helpers

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn r2v(v: [f64; 3]) -> Vec3m {
    [r2(v[0]), r2(v[1]), r2(v[2])]
}

fn bounds_of(b: Option<(DVec3, DVec3)>) -> Option<Bounds> {
    b.map(|(lo, hi)| Bounds {
        min: r2v(lo.to_array()),
        max: r2v(hi.to_array()),
    })
}

fn xz(field: &str, v: &[f64]) -> ApiResult<[f64; 2]> {
    let p = match v.len() {
        2 => [v[0], v[1]],
        3 => [v[0], v[2]],
        _ => return Err(ApiError::invalid(field, "give [x, z] or [x, y, z] metres")),
    };
    crate::ops::finite3_pub(field, [p[0], 0.0, p[1]])?;
    Ok(p)
}

fn rect(min: &[f64], max: &[f64], field: &str) -> ApiResult<([f64; 2], [f64; 2])> {
    let a = xz(&format!("{field}min"), min)?;
    let b = xz(&format!("{field}max"), max)?;
    let lo = [a[0].min(b[0]), a[1].min(b[1])];
    let hi = [a[0].max(b[0]), a[1].max(b[1])];
    if hi[0] - lo[0] < 0.25 || hi[1] - lo[1] < 0.25 {
        return Err(ApiError::invalid(
            format!("{field}max"),
            "the area must be at least 0.25 m on each side",
        ));
    }
    if hi[0] - lo[0] > MAX_AREA_SIDE || hi[1] - lo[1] > MAX_AREA_SIDE {
        return Err(ApiError::new(
            ErrorCode::LimitExceeded,
            format!("the area is more than {MAX_AREA_SIDE} m on a side"),
        )
        .with_field(format!("{field}max"))
        .with_hint("describe a smaller area"));
    }
    Ok((lo, hi))
}

fn op_kind(op: &StoredOp) -> &'static str {
    match op {
        StoredOp::Carve { .. } => "carve",
        StoredOp::Fill { .. } => "fill",
        StoredOp::Paint { .. } => "paint",
        StoredOp::Replace { .. } => "replace",
        StoredOp::Stamp { .. } => "stamp",
    }
}

/// The smallest of 0.25, 0.5, 1, 2, 4, ... metres that is at least `want`.
fn nice_cell(want: f64) -> f64 {
    let mut c = 0.25;
    while c < want && c < 1024.0 {
        c *= 2.0;
    }
    c
}

/// Query level whose voxels are about `cell / 8`, from full detail (6.25
/// cm) to 25 cm.
fn level_for(cell: f64) -> i8 {
    let mut l = 0i8;
    while l < 2 && voxel_size(l + 1) <= cell / 8.0 {
        l += 1;
    }
    l
}

/// One sampled column of the world.
#[derive(Clone, Copy, Debug, Default)]
struct Col {
    /// Top of the highest solid voxel, metres.
    top: Option<f64>,
    mat: u16,
    /// An air gap of at least MIN_GAP under the top, with solid below.
    roofed: bool,
    /// The generator's own terrain height here.
    terrain: f64,
}

impl Col {
    fn shape(&self) -> char {
        match self.top {
            None => '-',
            Some(_) if self.roofed => 'R',
            Some(t) if t >= self.terrain + RAISED => '^',
            Some(t) if t <= self.terrain - RAISED => 'v',
            Some(_) => '.',
        }
    }

    fn raised(&self) -> bool {
        self.top.is_some_and(|t| t >= self.terrain + RAISED)
    }
}

/// Highest top of the solid-adding edits over each 16 m square, so a
/// column scan can start just above them.
struct EditCeiling {
    squares: HashMap<(i32, i32), f64>,
    /// Edits too wide to index by square.
    wide: Option<f64>,
}

impl EditCeiling {
    const SQUARE: f64 = 16.0;

    fn new(edits: &[voxel_gen::Edit]) -> Self {
        let mut squares: HashMap<(i32, i32), f64> = HashMap::new();
        let mut wide: Option<f64> = None;
        for e in edits.iter().filter(|e| e.adds_solid()) {
            let (lo, hi) = e.shape.bounds();
            let (x0, z0) = ((lo.x / Self::SQUARE).floor() as i64, (lo.z / Self::SQUARE).floor() as i64);
            let (x1, z1) = ((hi.x / Self::SQUARE).floor() as i64, (hi.z / Self::SQUARE).floor() as i64);
            if (x1 - x0 + 1) * (z1 - z0 + 1) > 1024 {
                wide = Some(wide.map_or(hi.y, |w| w.max(hi.y)));
                continue;
            }
            for sz in z0..=z1 {
                for sx in x0..=x1 {
                    let v = squares.entry((sx as i32, sz as i32)).or_insert(f64::NEG_INFINITY);
                    *v = v.max(hi.y);
                }
            }
        }
        Self { squares, wide }
    }

    fn at(&self, x: f64, z: f64) -> Option<f64> {
        let k = ((x / Self::SQUARE).floor() as i32, (z / Self::SQUARE).floor() as i32);
        match (self.squares.get(&k).copied(), self.wide) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

/// Query level of the coarse pass that finds roughly where the top of a
/// column is (2 m voxels, 16 m bricks: empty sky costs almost nothing).
const COARSE_LEVEL: i8 = 5;

/// What every column reader of one call shares (readers on several
/// threads each keep their own brick caches).
struct ScanShared {
    source: std::sync::Arc<dyn voxel_gen::ChunkSource>,
    edits: Option<(DVec3, DVec3)>,
    ceiling: std::sync::Arc<EditCeiling>,
}

impl ScanShared {
    fn new(session: &Session) -> ApiResult<Self> {
        let w = session.world()?;
        Ok(Self {
            source: w.source.clone(),
            edits: w.edits.bounds_of_last(usize::MAX),
            ceiling: std::sync::Arc::new(EditCeiling::new(&w.edits.snapshot())),
        })
    }
}

/// Column reader: a coarse pass finds the surface, a fine pass reads it.
struct Scanner {
    s: Sampler,
    coarse: Sampler,
    source: std::sync::Arc<dyn voxel_gen::ChunkSource>,
    vs: f64,
    edits: Option<(DVec3, DVec3)>,
    ceiling: std::sync::Arc<EditCeiling>,
}

/// The first voxel from `from` down to `to` (inclusive) that is solid
/// (`solid`) or air (`!solid`), with its material.
fn find(s: &mut Sampler, vx: i32, vz: i32, from: i32, to: i32, solid: bool) -> Option<(i32, u16)> {
    let (bx, bz) = (vx.div_euclid(8), vz.div_euclid(8));
    let (lx, lz) = (vx.rem_euclid(8) as u32, vz.rem_euclid(8) as u32);
    let mut y = from;
    while y >= to {
        let by = y.div_euclid(8);
        let lo = (by * 8).max(to);
        let brick = s.brick(IVec3::new(bx, by, bz));
        for yy in (lo..=y).rev() {
            let m = brick[cell512(lx, (yy - by * 8) as u32, lz) as usize];
            if (m != 0) == solid {
                return Some((yy, m));
            }
        }
        y = lo - 1;
    }
    None
}

impl Scanner {
    fn new(sh: &ScanShared, level: i8) -> Self {
        Self {
            s: Sampler::new(sh.source.clone(), level),
            coarse: Sampler::new(sh.source.clone(), COARSE_LEVEL),
            source: sh.source.clone(),
            vs: voxel_size(level),
            edits: sh.edits,
            ceiling: sh.ceiling.clone(),
        }
    }

    fn find(&mut self, vx: i32, vz: i32, from: i32, to: i32, solid: bool) -> Option<(i32, u16)> {
        find(&mut self.s, vx, vz, from, to, solid)
    }

    fn column(&mut self, x: f64, z: f64) -> Col {
        let vs = self.vs;
        let g = self.source.ground_height(x, z);
        let terrain = if g.is_finite() { g } else { 0.0 };
        // Coarse pass from high in the sky; small things may vanish at
        // this level, so the fine pass starts two coarse voxels above what
        // it found, and above every edit that can add solid here.
        let cvs = voxel_size(COARSE_LEVEL);
        let mut sky = terrain + 256.0;
        if let Some((_, b)) = self.edits {
            sky = sky.max(b.y + cvs);
        }
        let (cx, cz) = ((x / cvs).floor() as i32, (z / cvs).floor() as i32);
        let coarse = find(
            &mut self.coarse,
            cx,
            cz,
            (sky / cvs).floor() as i32,
            ((terrain - 64.0) / cvs).floor() as i32,
            true,
        )
        .map(|(y, _)| (y + 1) as f64 * cvs);
        let mut hi = coarse.map_or(terrain + 2.0 * cvs, |t| t + 2.0 * cvs);
        if let Some(c) = self.ceiling.at(x, z) {
            hi = hi.max(c + vs);
        }
        let mut lo = coarse.unwrap_or(terrain).min(terrain) - 32.0;
        if let Some((a, _)) = self.edits {
            lo = lo.min(a.y - 1.0);
        }
        let (vx, vz) = ((x / vs).floor() as i32, (z / vs).floor() as i32);
        let Some((yt, mat)) = self.find(vx, vz, (hi / vs).floor() as i32, (lo / vs).floor() as i32, true) else {
            return Col {
                terrain,
                ..Default::default()
            };
        };
        let top = (yt + 1) as f64 * vs;
        // Look for rooms, bridges and overhangs: an air gap under the top
        // with something solid below it, down to 3 m under the terrain.
        let deep = ((top.min(terrain) - 3.0) / vs).floor() as i32;
        let gap = (MIN_GAP / vs).ceil() as i32;
        let mut roofed = false;
        let mut y = yt - 1;
        for _ in 0..6 {
            let Some((ya, _)) = self.find(vx, vz, y, deep, false) else { break };
            let Some((yb, _)) = self.find(vx, vz, ya - 1, deep, true) else {
                break;
            };
            if ya - yb >= gap {
                roofed = true;
                break;
            }
            y = yb - 1;
        }
        Col {
            top: Some(top),
            mat,
            roofed,
            terrain,
        }
    }
}

/// Letters for materials: the name's first letter when free, else another
/// letter of the name, else any free letter. s, t and p stay free so the
/// uppercase entity symbols never mean a material.
struct Letters {
    map: BTreeMap<u16, char>,
}

impl Letters {
    fn new(session: &Session, counts: &HashMap<u16, usize>) -> Self {
        let mut mats: Vec<(u16, usize)> = counts.iter().map(|(m, c)| (*m, *c)).collect();
        mats.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut used: BTreeSet<char> = ['s', 't', 'p'].into_iter().collect();
        let mut map = BTreeMap::new();
        for (m, _) in mats {
            let name = session.materials().label(m).to_ascii_lowercase();
            if name.contains("water") && !used.contains(&'~') {
                used.insert('~');
                map.insert(m, '~');
                continue;
            }
            let pick = name
                .chars()
                .filter(|c| c.is_ascii_lowercase())
                .chain('a'..='z')
                .find(|c| !used.contains(c))
                .unwrap_or('?');
            used.insert(pick);
            map.insert(m, pick);
        }
        Self { map }
    }

    fn of(&self, m: u16, raised: bool) -> char {
        let c = self.map.get(&m).copied().unwrap_or('?');
        if raised { c.to_ascii_uppercase() } else { c }
    }

    fn legend(&self, session: &Session) -> Vec<String> {
        let mut v: Vec<(char, String)> = self.map.iter().map(|(m, c)| (*c, session.materials().label(*m))).collect();
        v.sort();
        v.into_iter().map(|(c, n)| format!("{c} {n}")).collect()
    }
}

/// Sampled columns over a grid of cells, `k` x `k` per cell.
struct CellGrid {
    /// The highest column of each cell, row by row.
    cells: Vec<Col>,
    /// Samples per cell with no ground, and all samples.
    void: usize,
    samples: usize,
}

fn sample_grid(session: &Session, origin: [f64; 2], cell: f64, cols: usize, rows: usize, k: usize, cancel: &Cancel) -> ApiResult<CellGrid> {
    let shared = ScanShared::new(session)?;
    let level = level_for(cell);
    // Rows are split over threads; each row comes out the same whichever
    // thread reads it, so the answer does not depend on the split.
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 8)
        .min(rows.max(1));
    let per = rows.div_ceil(threads).max(1);
    let read_rows = |r0: usize, r1: usize| -> ApiResult<(Vec<Col>, usize)> {
        let mut sc = Scanner::new(&shared, level);
        let mut cells = Vec::with_capacity((r1 - r0) * cols);
        let mut void = 0;
        for r in r0..r1 {
            cancel.check()?;
            for c in 0..cols {
                let mut best: Option<Col> = None;
                for j in 0..k {
                    for i in 0..k {
                        let x = origin[0] + (c as f64 + (i as f64 + 0.5) / k as f64) * cell;
                        let z = origin[1] + (r as f64 + (j as f64 + 0.5) / k as f64) * cell;
                        let col = sc.column(x, z);
                        if col.top.is_none() {
                            void += 1;
                        }
                        best = Some(match best {
                            None => col,
                            Some(b) => {
                                let mut keep = if col.top > b.top { col } else { b };
                                keep.roofed = b.roofed || col.roofed;
                                keep
                            }
                        });
                    }
                }
                cells.push(best.unwrap_or_default());
            }
        }
        Ok((cells, void))
    };
    let parts: Vec<ApiResult<(Vec<Col>, usize)>> = std::thread::scope(|scope| {
        let read_rows = &read_rows;
        let handles: Vec<_> = (0..rows)
            .step_by(per)
            .map(|r0| scope.spawn(move || read_rows(r0, (r0 + per).min(rows))))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err(ApiError::internal("a map worker stopped"))))
            .collect()
    });
    let mut cells = Vec::with_capacity(cols * rows);
    let mut void = 0;
    for p in parts {
        let (c, v) = p?;
        cells.extend(c);
        void += v;
    }
    Ok(CellGrid {
        cells,
        void,
        samples: cols * rows * k * k,
    })
}

/// A grid of at most `max_cols` x `max_rows` nice cells over a rectangle,
/// its origin snapped to the cell size.
fn fit(lo: [f64; 2], hi: [f64; 2], max_cols: usize, max_rows: usize, cell: Option<f64>) -> ApiResult<([f64; 2], f64, usize, usize)> {
    let (w, d) = (hi[0] - lo[0], hi[1] - lo[1]);
    let cell = match cell {
        Some(c) if c.is_finite() && (0.25..=64.0).contains(&c) => c,
        Some(_) => return Err(ApiError::invalid("cell", "must be 0.25 to 64 m")),
        None => nice_cell((w / max_cols as f64).max(d / max_rows as f64)),
    };
    let origin = [(lo[0] / cell).floor() * cell, (lo[1] / cell).floor() * cell];
    let cols = ((hi[0] - origin[0]) / cell).ceil().max(1.0) as usize;
    let rows = ((hi[1] - origin[1]) / cell).ceil().max(1.0) as usize;
    Ok((origin, cell, cols.min(max_cols), rows.min(max_rows)))
}

// ----------------------------------------------------------------- session

impl Session {
    /// The default area of a digest: everything built plus entities, with
    /// a margin, or 64 m around the spawn point of an untouched world.
    fn digest_area(&self, entities: &[crate::session::entities::LevelEntity]) -> ApiResult<([f64; 2], [f64; 2], &'static str)> {
        let w = self.world()?;
        let mut b = w.edits.bounds_of_last(usize::MAX).map(|(lo, hi)| ([lo.x, lo.z], [hi.x, hi.z]));
        for e in entities {
            let s = e.size.unwrap_or([0.0; 3]);
            let (a, c) = (
                [e.pos[0] - s[0] / 2.0, e.pos[2] - s[2] / 2.0],
                [e.pos[0] + s[0] / 2.0, e.pos[2] + s[2] / 2.0],
            );
            b = Some(match b {
                None => (a, c),
                Some((lo, hi)) => ([lo[0].min(a[0]), lo[1].min(a[1])], [hi[0].max(c[0]), hi[1].max(c[1])]),
            });
        }
        let lim = crate::limits::MAX_COORD;
        Ok(match b {
            Some((lo, hi)) => {
                let m = 4.0;
                let lo = [(lo[0] - m).max(-lim), (lo[1] - m).max(-lim)];
                let mut hi = [(hi[0] + m).min(lim), (hi[1] + m).min(lim)];
                // Keep within the largest area a digest reads, from the min corner.
                hi[0] = hi[0].min(lo[0] + MAX_AREA_SIDE);
                hi[1] = hi[1].min(lo[1] + MAX_AREA_SIDE);
                (lo, hi, "content")
            }
            None => {
                let s = w.source.spawn_point();
                ([s.x - 32.0, s.z - 32.0], [s.x + 32.0, s.z + 32.0], "spawn")
            }
        })
    }

    /// Prefab names by model content hash (main and fine models).
    fn prefab_names_by_hash(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        for n in self.models.prefab_names().unwrap_or_default().into_iter().take(5000) {
            if let Ok(p) = self.models.prefab(&n) {
                if let Some(f) = &p.fine {
                    out.entry(f.model.clone()).or_insert_with(|| n.clone());
                }
                out.entry(p.model).or_insert(n);
            }
        }
        out
    }

    /// One compact answer about the open world: area, ground, a coarse
    /// grid, materials, stamps, entities, assets, light, journal and notes.
    pub fn world_describe(&self, args: &DescribeArgs, cancel: &Cancel) -> ApiResult<WorldDigest> {
        let w = self.world()?;
        let detail = args.detail.unwrap_or_default();
        let (n, default_max) = match detail {
            Detail::Low => (8, 12),
            Detail::Normal => (16, 24),
            Detail::High => (32, 100),
        };
        let max_entities = args.max_entities.unwrap_or(default_max);
        if max_entities > 500 {
            return Err(ApiError::invalid("max_entities", "at most 500"));
        }
        let mut notes = Vec::new();
        let entities = self.entity_list().unwrap_or_else(|e| {
            notes.push(format!("entities could not be read: {e}"));
            Vec::new()
        });
        let (lo, hi, from) = match &args.area {
            Some(a) => {
                let (lo, hi) = rect(&a.min, &a.max, "area.")?;
                (lo, hi, "given")
            }
            None => self.digest_area(&entities)?,
        };

        // Grid.
        let (origin, cell, cols, rows) = fit(lo, hi, n, n, None)?;
        let k = ((cell / 0.5).ceil() as usize).clamp(2, 4);
        let g = sample_grid(self, origin, cell, cols, rows, k, cancel)?;
        let mut counts: HashMap<u16, usize> = HashMap::new();
        for c in &g.cells {
            if c.top.is_some() {
                *counts.entry(c.mat).or_default() += 1;
            }
        }
        let letters = Letters::new(self, &counts);
        let mut heights = Vec::with_capacity(rows);
        let (mut top, mut shape) = (Vec::with_capacity(rows), Vec::with_capacity(rows));
        let (mut gmin, mut gmax) = (f64::INFINITY, f64::NEG_INFINITY);
        for r in 0..rows {
            let row = &g.cells[r * cols..(r + 1) * cols];
            heights.push(row.iter().map(|c| c.top.map(|t| (t * 10.0).round() / 10.0)).collect());
            top.push(
                row.iter()
                    .map(|c| if c.top.is_some() { letters.of(c.mat, c.raised()) } else { '-' })
                    .collect(),
            );
            shape.push(row.iter().map(Col::shape).collect());
            for t in row.iter().filter_map(|c| c.top) {
                gmin = gmin.min(t);
                gmax = gmax.max(t);
            }
        }
        let mut legend = letters.legend(self);
        legend.push("UPPERCASE: top raised 1 m or more above the terrain; - no ground".into());
        legend.push("shape: . plain, ^ raised (walls, hills, trees), R roofed (air under the top), v dug, - none".into());
        let ground = gmin.is_finite().then(|| GroundSummary {
            min: r2(gmin),
            max: r2(gmax),
            void_share: r2(g.void as f64 / g.samples.max(1) as f64),
        });
        let grid = Grid {
            origin,
            cell,
            cols,
            rows,
            heights,
            top,
            shape,
            legend,
        };

        // Materials by volume, from just under the ground to the highest top.
        let mut materials = Vec::new();
        if let Some(gs) = &ground {
            let y0 = gs.min - 1.0;
            let y1 = gs.max + 0.25;
            // A coarse count is enough for shares; a full one costs seconds.
            let st = crate::query::region_stats_within(
                w.source.clone(),
                DVec3::new(lo[0], y0, lo[1]),
                DVec3::new(hi[0], y1, hi[1]),
                1 << 20,
                &|| cancel.is_cancelled(),
            );
            if let Ok(st) = st {
                let solid: u64 = st.materials.iter().map(|m| m.voxels).sum();
                let v3 = st.voxel_size.powi(3);
                for m in st.materials.iter().take(8) {
                    materials.push(MaterialShare {
                        name: self.materials().label(m.material),
                        m3: r2(m.voxels as f64 * v3),
                        share: r2(m.voxels as f64 / solid.max(1) as f64),
                    });
                }
            }
        }
        cancel.check()?;

        // Ops and stamps in effect.
        let names = self.prefab_names_by_hash();
        let mut ops: BTreeMap<String, usize> = BTreeMap::new();
        let mut stamps: BTreeMap<String, (usize, Vec<Vec3m>, Vec3m)> = BTreeMap::new();
        for op in w.history.active_ops() {
            *ops.entry(op_kind(op).into()).or_default() += 1;
            if let StoredOp::Stamp { model, .. } = op {
                let e = stamps.entry(model.clone()).or_insert_with(|| {
                    let size = self
                        .models
                        .get(model)
                        .map(|m| {
                            let s = m.size().as_dvec3() * voxel_size(0);
                            r2v(s.to_array())
                        })
                        .unwrap_or([0.0; 3]);
                    (0, Vec::new(), size)
                });
                e.0 += 1;
                if e.1.len() < 6
                    && let Ok(ed) = op.to_edit(&self.models)
                {
                    let (a, b) = ed.shape.bounds();
                    e.1.push(r2v([(a.x + b.x) / 2.0, a.y, (a.z + b.z) / 2.0]));
                }
            }
        }
        let mut stamps: Vec<StampGroup> = stamps
            .into_iter()
            .map(|(hash, (count, at, size_m))| StampGroup {
                prefab: names.get(&hash).cloned(),
                model: hash.chars().take(12).collect(),
                count,
                size_m,
                at,
            })
            .collect();
        stamps.sort_by(|a, b| b.count.cmp(&a.count).then(a.prefab.cmp(&b.prefab)).then(a.model.cmp(&b.model)));
        stamps.truncate(16);

        // Entities: spawns and triggers first, then by id.
        let total = entities.len();
        let mut order: Vec<&crate::session::entities::LevelEntity> = entities.iter().collect();
        order.sort_by_key(|e| (kind_rank(&e.kind), e.id));
        let mut by_kind: BTreeMap<String, KindGroup> = BTreeMap::new();
        for (i, e) in order.iter().enumerate() {
            let g = by_kind.entry(e.kind.clone()).or_insert(KindGroup {
                count: 0,
                items: Vec::new(),
            });
            g.count += 1;
            if i < max_entities {
                g.items.push(EntityBrief {
                    id: e.id,
                    name: e.name.clone(),
                    pos: r2v(e.pos),
                    size: e.size.map(r2v),
                    script: e.script.clone(),
                    model: e.model.clone(),
                    rig: e.rig.clone(),
                });
            }
        }
        let listed = total.min(max_entities);

        // Assets.
        let mut assets = AssetSummary::default();
        let cap = match detail {
            Detail::Low => 8,
            Detail::Normal => 20,
            Detail::High => 60,
        };
        let listed_of = |mut v: Vec<String>| {
            v.sort();
            let count = v.len();
            v.truncate(cap);
            Listed { count, names: v }
        };
        let prefab_names = self.models.prefab_names().unwrap_or_default();
        assets.prefabs = listed_of(prefab_names.clone());
        let scripts = self.script_list().unwrap_or_default();
        assets.scripts = listed_of(scripts.iter().map(|s| s.name.clone()).collect());
        assets.cutscenes = listed_of(self.cutscene_list().unwrap_or_default().into_iter().map(|c| c.name).collect());
        assets.effects = listed_of(
            self.effect_list()
                .unwrap_or_default()
                .into_iter()
                .filter(|e| !e.builtin)
                .map(|e| e.name)
                .chain(self.own_flares())
                .collect(),
        );
        let rigs = self.rig_list().unwrap_or_default();
        assets.rigs = listed_of(rigs.iter().filter(|r| !r.builtin).map(|r| r.name.clone()).collect());
        assets.sounds = listed_of(
            self.sound_list()
                .unwrap_or_default()
                .into_iter()
                .filter(|s| !s.builtin)
                .map(|s| s.name)
                .collect(),
        );

        // Light.
        let lighting = self.lighting().ok().and_then(|l| {
            let p = l.params().ok()?;
            Some(LightSummary {
                time: l.time,
                sun_elevation: r2(p.sun_elevation as f64),
                fog_m: r2(l.fog_m),
                exposure: r2(l.exposure),
            })
        });

        // Journal.
        let h = &w.history;
        let mut authors: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for gr in &h.groups {
            let a = authors.entry(gr.author.as_str()).or_default();
            a.0 += 1;
            a.1 = a.1.max(gr.seq);
        }
        for st in &h.steps {
            let a = authors.entry(st.author.as_str()).or_default();
            a.1 = a.1.max(st.seq);
        }
        let mut authors: Vec<AuthorStat> = authors
            .into_iter()
            .map(|(a, (batches, last_seq))| AuthorStat {
                author: a.into(),
                batches,
                last_seq,
            })
            .collect();
        authors.sort_by_key(|a| std::cmp::Reverse(a.last_seq));
        authors.truncate(6);
        let last_edit = h.groups.last();
        let last_step = h.steps.last();
        let last_change = match (last_edit, last_step) {
            (Some(g), s) if s.is_none_or(|s| s.seq < g.seq) => Some(LastChange {
                seq: g.seq,
                author: g.author.clone(),
                time: g.time.clone(),
                kind: "edit".into(),
                label: g.label.clone(),
            }),
            (_, Some(s)) => Some(LastChange {
                seq: s.seq,
                author: s.author.clone(),
                time: s.time.clone(),
                kind: step_name(&s.kind).into(),
                label: None,
            }),
            _ => None,
        };
        let journal = JournalSummary {
            entries: h.last_seq(),
            edit_batches: h.groups.len(),
            active_batches: h.groups.iter().filter(|g| g.active).count(),
            active_ops: h.active_op_count(),
            last_change,
            authors,
            checkpoints: h.checkpoints.iter().rev().take(5).map(|c| c.0.clone()).collect(),
        };

        // Notes.
        self.digest_notes(&entities, &scripts, &prefab_names, &rigs, &mut notes, cancel)?;
        if h.active_op_count() == 0 {
            notes.push("no edits in effect: the world is the generator's terrain only".into());
        }
        if total > listed {
            notes.push(format!("{listed} of {total} {ENTITIES_NOTE}"));
        }
        notes.extend(self.world_info("")?.notes);

        let next = vec![
            format!(
                "world_text_map {{\"min\":[{},{}],\"max\":[{},{}]}}",
                r2(lo[0]),
                r2(lo[1]),
                r2(hi[0]),
                r2(hi[1])
            ),
            format!(
                "render_map {{\"center\":[{},{}],\"size\":{}}}",
                r2((lo[0] + hi[0]) / 2.0),
                r2((lo[1] + hi[1]) / 2.0),
                ((hi[0] - lo[0]).max(hi[1] - lo[1]).clamp(8.0, 2000.0)).ceil()
            ),
        ];

        let mut d = WorldDigest {
            world: w.name.clone(),
            generator: w.config.generator.clone(),
            seed: w.config.seed,
            description: w.config.description.clone(),
            spawn_point: r2v(w.source.spawn_point().to_array()),
            area: AreaInfo {
                min: [r2(lo[0]), r2(lo[1])],
                max: [r2(hi[0]), r2(hi[1])],
                from: from.into(),
            },
            content: bounds_of(w.edits.bounds_of_last(usize::MAX)),
            ground,
            biomes: biome_shares(&*w.source, lo, hi),
            grid,
            materials,
            ops,
            stamps,
            entities: EntitySummary { total, listed, by_kind },
            assets,
            lighting,
            journal,
            notes,
            next,
        };
        if detail != Detail::High {
            fit_budget(&mut d, DESCRIBE_BUDGET);
        }
        Ok(d)
    }

    fn digest_notes(
        &self,
        entities: &[crate::session::entities::LevelEntity],
        scripts: &[crate::session::scripts::ScriptInfo],
        prefabs: &[String],
        rigs: &[crate::session::rigs::RigInfo],
        notes: &mut Vec<String>,
        cancel: &Cancel,
    ) -> ApiResult<()> {
        let label = |e: &crate::session::entities::LevelEntity| {
            if e.name.is_empty() {
                format!("{} {}", e.kind, e.id)
            } else {
                format!("{} {} '{}'", e.kind, e.id, e.name)
            }
        };
        let spawns: Vec<_> = entities.iter().filter(|e| e.kind == "spawn").collect();
        if spawns.is_empty() {
            let s = self.world()?.source.spawn_point();
            notes.push(format!(
                "no spawn entity: players start at the generator's point [{}, {}, {}]; place one with entity_place {{\"kind\":\"spawn\",\"pos\":[x, ground_y, z]}}",
                r2(s.x),
                r2(s.y),
                r2(s.z)
            ));
        }
        // Spawns must stand on something with room above (checks.rs).
        let specs: Vec<crate::checks::CheckSpec> = spawns
            .iter()
            .take(16)
            .map(|e| crate::checks::CheckSpec {
                label: Some(label(e)),
                check: crate::checks::Check::Standable {
                    at: [e.pos[0], e.pos[2]],
                    ground: Some(crate::checks::Range {
                        min: Some(e.pos[1] - 0.5),
                        max: Some(e.pos[1] + 0.5),
                    }),
                    height: 1.8,
                    width: 0.6,
                    below: Some(e.pos[1] + 0.5),
                },
            })
            .collect();
        if !specs.is_empty()
            && let Ok(rep) = crate::checks::run(self, &specs, cancel)
        {
            for r in rep.results.iter().filter(|r| !r.passed) {
                notes.push(format!(
                    "{} is not standable (in the air, buried or boxed in): {}",
                    r.label.clone().unwrap_or_default(),
                    r.detail
                ));
            }
        }
        // Things placed inside solid voxels (a coin in a hill): nobody can
        // see or reach them. Rules entities and trigger boxes may overlap
        // the ground; spawns are checked above.
        let placed: Vec<_> = entities
            .iter()
            .filter(|e| !matches!(e.kind.as_str(), "spawn" | "trigger" | "rules" | "platform" | "debris"))
            .take(256)
            .collect();
        if !placed.is_empty() {
            let points: Vec<Vec3m> = placed.iter().map(|e| [e.pos[0], e.pos[1] + 0.2, e.pos[2]]).collect();
            if let Ok(samples) = self.voxel_get(&points) {
                for (e, v) in placed.iter().zip(samples).filter(|(_, v)| v.solid) {
                    let top = self
                        .ground_height(&[[e.pos[0], e.pos[2]]], cancel)
                        .ok()
                        .and_then(|g| g.first().and_then(|g| g.height));
                    notes.push(match top {
                        Some(h) => format!(
                            "{} is buried inside {} at [{}, {}, {}]: nobody can see or reach it; the ground there is at y {} (entity_update its pos to y {})",
                            label(e),
                            v.material_name,
                            r2(e.pos[0]),
                            r2(e.pos[1]),
                            r2(e.pos[2]),
                            r2(h),
                            r2(h + 0.5)
                        ),
                        None => format!("{} is buried inside {}: nobody can see or reach it", label(e), v.material_name),
                    });
                }
            }
        }
        cancel.check()?;
        // Scripts' text, to see whether anything mentions a trigger.
        let names: BTreeSet<&str> = scripts.iter().map(|s| s.name.as_str()).collect();
        let mut text = String::new();
        for s in scripts.iter().take(200) {
            if text.len() > 4 << 20 {
                break;
            }
            if let Ok(t) = self.script_read(&s.name) {
                text.push_str(&t);
            }
        }
        let mut silent = Vec::new();
        for e in entities {
            if let Some(s) = &e.script
                && !names.contains(s.as_str())
                && !crate::session::scripts::is_kit_script(s)
            {
                notes.push(format!("{} uses script '{s}', which does not exist", label(e)));
            }
            if let Some(m) = &e.model
                && !prefabs.iter().any(|p| p == m)
            {
                notes.push(format!("{} draws prefab '{m}', which does not exist", label(e)));
            }
            if let Some(r) = &e.rig
                && !rigs.iter().any(|x| &x.name == r)
            {
                notes.push(format!("{} uses rig '{r}', which does not exist", label(e)));
            }
            if e.kind == "trigger" && e.script.is_none() {
                let mentioned =
                    !e.name.is_empty() && (text.contains(&format!("\"{}\"", e.name)) || text.contains(&format!("'{}'", e.name)));
                if !mentioned {
                    silent.push(label(e));
                }
            }
        }
        if !silent.is_empty() {
            let n = silent.len();
            silent.truncate(6);
            notes.push(format!(
                "{n} trigger(s) with no script that no script names, so entering them does nothing: {}",
                silent.join(", ")
            ));
        }
        notes.truncate(24);
        Ok(())
    }

    /// A top-down or side text map of an area, one character per cell.
    pub fn world_text_map(&self, args: &TextMapArgs, cancel: &Cancel) -> ApiResult<TextMap> {
        let entities = self.entity_list().unwrap_or_default();
        let (lo, hi) = match (&args.min, &args.max) {
            (Some(a), Some(b)) => rect(a, b, "")?,
            (None, None) => {
                let (lo, hi, _) = self.digest_area(&entities)?;
                (lo, hi)
            }
            _ => return Err(ApiError::invalid("max", "give both min and max, or neither")),
        };
        let mode = args.mode.unwrap_or_default();
        let show = args.entities.unwrap_or(true);
        if mode == MapMode::Side {
            return self.side_map(args, lo, hi, &entities, show, cancel);
        }
        let (origin, cell, cols, rows) = fit(lo, hi, MAX_MAP_COLS, MAX_MAP_ROWS, args.cell)?;
        let notes = cut_notes([origin[0] + cols as f64 * cell, origin[1] + rows as f64 * cell], hi, ["x", "z"]);
        let mut k = ((cell / 0.5).ceil() as usize).clamp(1, 3);
        while k > 1 && cols * rows * k * k > MAX_COLUMNS {
            k -= 1;
        }
        let g = sample_grid(self, origin, cell, cols, rows, k, cancel)?;
        let tops: Vec<f64> = g.cells.iter().filter_map(|c| c.top).collect();
        let y_range = (!tops.is_empty()).then(|| {
            let a = tops.iter().copied().fold(f64::INFINITY, f64::min);
            let b = tops.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            [r2(a), r2(b)]
        });
        let mut grid: Vec<Vec<char>> = vec![vec!['-'; cols]; rows];
        let mut legend = Vec::new();
        match mode {
            MapMode::Top => {
                let mut counts: HashMap<u16, usize> = HashMap::new();
                for c in g.cells.iter().filter(|c| c.top.is_some()) {
                    *counts.entry(c.mat).or_default() += 1;
                }
                let letters = Letters::new(self, &counts);
                for (i, c) in g.cells.iter().enumerate() {
                    if c.top.is_some() {
                        grid[i / cols][i % cols] = letters.of(c.mat, c.raised());
                    }
                }
                legend = letters.legend(self);
                legend.push("UPPERCASE: top raised 1 m or more above the terrain (walls, roofs, trees)".into());
                legend.push("- no ground".into());
            }
            MapMode::Height => {
                if let Some([a, b]) = y_range {
                    let span = (b - a).max(1e-9);
                    for (i, c) in g.cells.iter().enumerate() {
                        if let Some(t) = c.top {
                            let d = (((t - a) / span) * 10.0).floor().clamp(0.0, 9.0) as u8;
                            grid[i / cols][i % cols] = (b'0' + d) as char;
                        }
                    }
                    let step = (b - a) / 10.0;
                    legend.push(format!(
                        "digit d: top between {} + d*{} and {} + (d+1)*{} m",
                        r2(a),
                        r2(step),
                        r2(a),
                        r2(step)
                    ));
                }
                legend.push("- no ground".into());
            }
            MapMode::Shape => {
                for (i, c) in g.cells.iter().enumerate() {
                    grid[i / cols][i % cols] = c.shape();
                }
                legend.push(". plain ground".into());
                legend.push("^ raised 1 m or more above the terrain (walls, hills, trees)".into());
                legend.push("R roofed: air under the top (rooms, bridges, overhangs, caves)".into());
                legend.push("v dug 1 m or more below the terrain".into());
                legend.push("- no ground".into());
            }
            MapMode::Side => unreachable!(),
        }
        let marks = if show {
            overlay(&mut grid, &entities, |p| {
                let c = ((p[0] - origin[0]) / cell).floor();
                let r = ((p[2] - origin[1]) / cell).floor();
                (c >= 0.0 && r >= 0.0 && (c as usize) < cols && (r as usize) < rows).then_some((c as usize, r as usize))
            })
        } else {
            Vec::new()
        };
        if !marks.is_empty() {
            legend.push("S spawn, T trigger (its whole box), P prop, @ named entity, * other entity".into());
        }
        Ok(TextMap {
            mode,
            cell,
            cols,
            rows,
            origin,
            axes: format!(
                "top-down: column c covers x {} + c*{cell} .. +{cell}; row r covers z {} + r*{cell} .. +{cell}; +x to the right, +z down (row 0 is the smallest z)",
                origin[0], origin[1]
            ),
            map: grid.into_iter().map(|r| r.into_iter().collect()).collect(),
            legend,
            marks,
            y_range,
            notes,
        })
    }

    fn side_map(
        &self,
        args: &TextMapArgs,
        lo: [f64; 2],
        hi: [f64; 2],
        entities: &[crate::session::entities::LevelEntity],
        show: bool,
        cancel: &Cancel,
    ) -> ApiResult<TextMap> {
        let axis = args.axis.unwrap_or_default();
        // h: the horizontal coordinate along the slice; at: the fixed one.
        let (h0, h1, at) = match axis {
            Axis::X => (lo[0], hi[0], args.at.unwrap_or((lo[1] + hi[1]) / 2.0)),
            Axis::Z => (lo[1], hi[1], args.at.unwrap_or((lo[0] + hi[0]) / 2.0)),
        };
        crate::ops::finite3_pub("at", [at, 0.0, 0.0])?;
        let point = |h: f64, y: f64| match axis {
            Axis::X => DVec3::new(h, y, at),
            Axis::Z => DVec3::new(at, y, h),
        };
        // Height range: from the tops along the slice unless given.
        let (y0, y1) = match args.y {
            Some([a, b]) => {
                crate::ops::finite3_pub("y", [a, b, 0.0])?;
                if (b - a).abs() < 0.25 {
                    return Err(ApiError::invalid("y", "the height range must be at least 0.25 m"));
                }
                (a.min(b), a.max(b))
            }
            None => {
                let mut sc = Scanner::new(&ScanShared::new(self)?, 1);
                let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
                for i in 0..=64 {
                    let h = h0 + (h1 - h0) * i as f64 / 64.0;
                    let p = point(h, 0.0);
                    let c = sc.column(p.x, p.z);
                    let t = c.top.unwrap_or(c.terrain);
                    a = a.min(t.min(c.terrain));
                    b = b.max(t);
                }
                (a - 4.0, b + 1.0)
            }
        };
        let cell = match args.cell {
            Some(c) if c.is_finite() && (0.25..=64.0).contains(&c) => c,
            Some(_) => return Err(ApiError::invalid("cell", "must be 0.25 to 64 m")),
            None => nice_cell(((h1 - h0) / MAX_MAP_COLS as f64).max((y1 - y0) / MAX_MAP_ROWS as f64)),
        };
        let origin_h = (h0 / cell).floor() * cell;
        let cols = (((h1 - origin_h) / cell).ceil().max(1.0) as usize).min(MAX_MAP_COLS);
        let top_y = (y1 / cell).ceil() * cell;
        let rows = (((top_y - y0) / cell).ceil().max(1.0) as usize).min(MAX_MAP_ROWS);
        let mut notes = cut_notes([origin_h + cols as f64 * cell, 0.0], [h1, 0.0], [hname_of(axis), "-"]);
        if top_y - rows as f64 * cell > y0 + 1e-9 {
            notes.push(format!(
                "cut short at {} rows: heights below {} m are not shown (use a larger cell or a smaller y range)",
                MAX_MAP_ROWS,
                r2(top_y - rows as f64 * cell)
            ));
        }
        let mut s = Sampler::new(self.world()?.source.clone(), level_for(cell));
        let k = ((cell / 0.25).round() as usize).clamp(1, 3);
        let mut mats = vec![0u16; cols * rows];
        let mut counts: HashMap<u16, usize> = HashMap::new();
        for r in 0..rows {
            cancel.check()?;
            for c in 0..cols {
                let mut here: HashMap<u16, usize> = HashMap::new();
                for j in 0..k {
                    for i in 0..k {
                        let h = origin_h + (c as f64 + (i as f64 + 0.5) / k as f64) * cell;
                        let y = top_y - (r as f64 + (j as f64 + 0.5) / k as f64) * cell;
                        let m = s.voxel_at(point(h, y));
                        if m != 0 {
                            *here.entry(m).or_default() += 1;
                        }
                    }
                }
                if let Some((m, _)) = here.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))) {
                    mats[r * cols + c] = m;
                    *counts.entry(m).or_default() += 1;
                }
            }
        }
        let letters = Letters::new(self, &counts);
        let mut grid: Vec<Vec<char>> = (0..rows)
            .map(|r| {
                (0..cols)
                    .map(|c| match mats[r * cols + c] {
                        0 => '.',
                        m => letters.of(m, false),
                    })
                    .collect()
            })
            .collect();
        let mut legend = letters.legend(self);
        legend.push(". air".into());
        let marks = if show {
            let near: Vec<_> = entities
                .iter()
                .filter(|e| {
                    let off = match axis {
                        Axis::X => (e.pos[2] - at).abs(),
                        Axis::Z => (e.pos[0] - at).abs(),
                    };
                    let half = e.size.map(|s| (s[0].max(s[2])) / 2.0).unwrap_or(0.0);
                    off <= half.max(cell)
                })
                .cloned()
                .collect();
            overlay_side(&mut grid, &near, |p| {
                let h = match axis {
                    Axis::X => p[0],
                    Axis::Z => p[2],
                };
                let c = ((h - origin_h) / cell).floor();
                let r = ((top_y - p[1]) / cell).floor();
                (c >= 0.0 && r >= 0.0 && (c as usize) < cols && (r as usize) < rows).then_some((c as usize, r as usize))
            })
        } else {
            Vec::new()
        };
        if !marks.is_empty() {
            legend.push("S spawn, T trigger, P prop, @ named entity, * other entity (within a cell of the slice)".into());
        }
        let (hname, fixed) = match axis {
            Axis::X => ("x", "z"),
            Axis::Z => ("z", "x"),
        };
        Ok(TextMap {
            mode: MapMode::Side,
            cell,
            cols,
            rows,
            origin: [origin_h, top_y],
            axes: format!(
                "side view of the slice {fixed} = {}: column c covers {hname} {origin_h} + c*{cell} .. +{cell} (+{hname} to the right); row r covers heights {top_y} - (r+1)*{cell} .. {top_y} - r*{cell} (row 0 is the highest)",
                r2(at)
            ),
            map: grid.into_iter().map(|r| r.into_iter().collect()).collect(),
            legend,
            marks,
            y_range: Some([r2(top_y - rows as f64 * cell), r2(top_y)]),
            notes,
        })
    }

    /// Journal entries after `since` (or the last few): who changed what,
    /// where, with which materials and prefabs, and a summary per author.
    pub fn world_changes(&self, args: &ChangesArgs) -> ApiResult<Changes> {
        let w = self.world()?;
        let h = &w.history;
        let last_seq = h.last_seq();
        let max_entries = args.max_entries.unwrap_or(50);
        if !(1..=500).contains(&max_entries) {
            return Err(ApiError::invalid("max_entries", "1 to 500"));
        }
        let since = match (args.since, args.last) {
            (Some(s), _) => s.min(last_seq),
            (None, l) => {
                let l = l.unwrap_or(20);
                if !(1..=10_000).contains(&l) {
                    return Err(ApiError::invalid("last", "1 to 10000"));
                }
                // The seq before the last `l` entries of the journal
                // (entries are numbered without gaps).
                last_seq.saturating_sub(l as u64)
            }
        };
        let author = args.author.as_deref();
        let names = self.prefab_names_by_hash();
        let mut notes = Vec::new();
        // Edits and steps after `since`, oldest first.
        let gi = h.groups.partition_point(|g| g.seq <= since);
        let si = h.steps.partition_point(|s| s.seq <= since);
        let mut items: Vec<(u64, Option<&crate::history::Group>, Option<&crate::history::Step>)> = h.groups[gi..]
            .iter()
            .filter(|g| author.is_none_or(|a| g.author == a))
            .map(|g| (g.seq, Some(g), None))
            .chain(
                h.steps[si..]
                    .iter()
                    .filter(|s| author.is_none_or(|a| s.author == a))
                    .map(|s| (s.seq, None, Some(s))),
            )
            .collect();
        items.sort_by_key(|i| i.0);
        const MAX_SUMMARY: usize = 5000;
        if items.len() > MAX_SUMMARY {
            notes.push(format!(
                "{} entries since {since}; the summary covers the newest {MAX_SUMMARY}",
                items.len()
            ));
            items.drain(..items.len() - MAX_SUMMARY);
        }
        let group_of = |seq: u64| h.groups.binary_search_by_key(&seq, |g| g.seq).ok().map(|i| &h.groups[i]);
        let describe_ops = |ops: &[StoredOp]| {
            let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
            let mut mats: BTreeSet<String> = BTreeSet::new();
            let mut prefabs: BTreeSet<String> = BTreeSet::new();
            for op in ops {
                *kinds.entry(op_kind(op).into()).or_default() += 1;
                match op {
                    StoredOp::Fill { material, .. } | StoredOp::Paint { material, .. } => {
                        mats.insert(self.materials().label(*material));
                    }
                    StoredOp::Replace { to, .. } => {
                        mats.insert(self.materials().label(*to));
                    }
                    StoredOp::Stamp { model, .. } => {
                        prefabs.insert(
                            names
                                .get(model)
                                .cloned()
                                .unwrap_or_else(|| format!("model {}", &model[..model.len().min(12)])),
                        );
                    }
                    StoredOp::Carve { .. } => {}
                }
            }
            (kinds, mats, prefabs)
        };
        let mut entries = Vec::new();
        let mut per: BTreeMap<String, AuthorChanges> = BTreeMap::new();
        let mut all: Option<(DVec3, DVec3)> = None;
        let union = |a: Option<(DVec3, DVec3)>, b: Option<(DVec3, DVec3)>| voxel_gen::union_bounds(a.into_iter().chain(b));
        for (seq, g, s) in items.iter().rev() {
            let (author, time) = match (g, s) {
                (Some(g), _) => (&g.author, &g.time),
                (_, Some(s)) => (&s.author, &s.time),
                _ => unreachable!(),
            };
            let a = per.entry(author.clone()).or_insert_with(|| AuthorChanges {
                author: author.clone(),
                entries: 0,
                edits: 0,
                active_edits: 0,
                ops: 0,
                steps: 0,
                first_seq: *seq,
                last_seq: *seq,
                bounds: None,
                materials: Vec::new(),
                prefabs: Vec::new(),
            });
            a.entries += 1;
            a.first_seq = a.first_seq.min(*seq);
            a.last_seq = a.last_seq.max(*seq);
            let mut e = ChangeEntry {
                seq: *seq,
                author: author.clone(),
                time: time.clone(),
                kind: String::new(),
                label: None,
                active: None,
                ops: BTreeMap::new(),
                materials: Vec::new(),
                prefabs: Vec::new(),
                bounds: None,
                target: None,
                name: None,
                to: None,
            };
            let mut b = None;
            if let Some(g) = g {
                let (kinds, mats, prefabs) = describe_ops(&g.ops);
                b = op_bounds(&g.ops, &self.models).ok().flatten();
                a.edits += 1;
                a.active_edits += usize::from(g.active);
                a.ops += g.ops.len();
                for m in &mats {
                    if !a.materials.contains(m) {
                        a.materials.push(m.clone());
                    }
                }
                for p in &prefabs {
                    if !a.prefabs.contains(p) {
                        a.prefabs.push(p.clone());
                    }
                }
                e.kind = "edit".into();
                e.label = g.label.clone();
                e.active = Some(g.active);
                e.ops = kinds;
                e.materials = mats.into_iter().collect();
                e.prefabs = prefabs.into_iter().collect();
            } else if let Some(s) = s {
                e.kind = step_name(&s.kind).into();
                match &s.kind {
                    StepKind::Undo { target } | StepKind::Redo { target } => {
                        a.steps += 1;
                        e.target = Some(*target);
                        if let Some(t) = group_of(*target) {
                            b = op_bounds(&t.ops, &self.models).ok().flatten();
                            e.label = t.label.clone();
                        }
                    }
                    StepKind::Revert { to } => {
                        a.steps += 1;
                        e.to = Some(*to);
                    }
                    StepKind::Checkpoint { name } => e.name = Some(name.clone()),
                }
            }
            a.bounds = bounds_of(union(a.bounds.as_ref().map(|x| (DVec3::from(x.min), DVec3::from(x.max))), b));
            all = union(all, b);
            e.bounds = bounds_of(b);
            if entries.len() < max_entries {
                entries.push(e);
            }
        }
        let total = items.len();
        if total > entries.len() {
            notes.push(format!(
                "{} of {total} entries listed (newest first); by_author covers all of them",
                entries.len()
            ));
        }
        if total == 0 {
            notes.push(format!("nothing changed after entry {since}"));
        }
        notes.push("entities, scripts and other assets are saved as files, not journaled: world_describe shows their current state".into());
        let mut by_author: Vec<AuthorChanges> = per.into_values().collect();
        for a in &mut by_author {
            a.materials.sort();
            a.prefabs.sort();
        }
        by_author.sort_by(|a, b| b.last_seq.cmp(&a.last_seq).then(a.author.cmp(&b.author)));
        Ok(Changes {
            world: w.name.clone(),
            last_seq,
            since,
            total,
            entries,
            by_author,
            bounds: bounds_of(all),
            next_since: last_seq,
            notes,
        })
    }
}

const ENTITIES_NOTE: &str = "entities listed; raise max_entities or call entity_list for all";

fn kind_rank(k: &str) -> u8 {
    match k {
        "spawn" => 0,
        "trigger" => 1,
        _ => 2,
    }
}

fn hname_of(a: Axis) -> &'static str {
    match a {
        Axis::X => "x",
        Axis::Z => "z",
    }
}

/// Notes for a map that ends before the area does.
fn cut_notes(end: [f64; 2], want: [f64; 2], axis: [&str; 2]) -> Vec<String> {
    let mut v = Vec::new();
    for i in 0..2 {
        if end[i] < want[i] - 1e-9 {
            v.push(format!(
                "cut short to fit 120 x 60 characters: {} beyond {} m is not shown (use a larger cell or a smaller area)",
                axis[i],
                r2(end[i])
            ));
        }
    }
    v
}

fn step_name(k: &StepKind) -> &'static str {
    match k {
        StepKind::Undo { .. } => "undo",
        StepKind::Redo { .. } => "redo",
        StepKind::Checkpoint { .. } => "checkpoint",
        StepKind::Revert { .. } => "revert",
    }
}

fn symbol(e: &crate::session::entities::LevelEntity) -> char {
    match e.kind.as_str() {
        "spawn" => 'S',
        "trigger" => 'T',
        "prop" => 'P',
        _ if !e.name.is_empty() => '@',
        _ => '*',
    }
}

const MAX_MARKS: usize = 40;

/// Draw entities on a top-down map: trigger boxes first (whole
/// footprint), then every entity at its cell.
fn overlay(
    grid: &mut [Vec<char>],
    entities: &[crate::session::entities::LevelEntity],
    cell_of: impl Fn([f64; 3]) -> Option<(usize, usize)>,
) -> Vec<MapMark> {
    for e in entities.iter().filter(|e| e.kind == "trigger") {
        let s = e.size.unwrap_or([2.0; 3]);
        let (a, b) = (
            cell_of([e.pos[0] - s[0] / 2.0 + 1e-6, 0.0, e.pos[2] - s[2] / 2.0 + 1e-6]),
            cell_of([e.pos[0] + s[0] / 2.0 - 1e-6, 0.0, e.pos[2] + s[2] / 2.0 - 1e-6]),
        );
        if let (Some(a), Some(b)) = (a, b) {
            for row in grid.iter_mut().take(b.1 + 1).skip(a.1) {
                for c in row.iter_mut().take(b.0 + 1).skip(a.0) {
                    *c = 'T';
                }
            }
        }
    }
    overlay_side(grid, entities, cell_of)
}

fn overlay_side(
    grid: &mut [Vec<char>],
    entities: &[crate::session::entities::LevelEntity],
    cell_of: impl Fn([f64; 3]) -> Option<(usize, usize)>,
) -> Vec<MapMark> {
    let mut marks = Vec::new();
    // Triggers first so spawns and named things drawn later stay visible.
    let mut order: Vec<_> = entities.iter().collect();
    order.sort_by_key(|e| (e.kind != "trigger", e.id));
    for e in order {
        let Some((c, r)) = cell_of(e.pos) else { continue };
        let sym = symbol(e);
        grid[r][c] = sym;
        if marks.len() < MAX_MARKS {
            marks.push(MapMark {
                symbol: sym.to_string(),
                id: e.id,
                kind: e.kind.clone(),
                name: e.name.clone(),
                col: c,
                row: r,
            });
        }
    }
    marks.sort_by_key(|m| m.id);
    marks
}

/// Shrink a digest until its JSON fits `budget` bytes: fewer stamp
/// positions, entity items, asset names and grid heights, in that order.
fn fit_budget(d: &mut WorldDigest, budget: usize) {
    let size = |d: &WorldDigest| serde_json::to_vec(d).map(|v| v.len()).unwrap_or(0);
    let mut stage = 0;
    while size(d) > budget && stage < 8 {
        match stage {
            0 => d.stamps.iter_mut().for_each(|s| s.at.truncate(1)),
            1..=3 => {
                let keep = d.entities.listed / 2;
                let mut left = keep;
                let mut kinds: Vec<String> = d.entities.by_kind.keys().cloned().collect();
                kinds.sort_by_key(|k| (kind_rank(k), k.clone()));
                for k in kinds {
                    let g = d.entities.by_kind.get_mut(&k).expect("listed kind");
                    let n = g.items.len().min(left);
                    g.items.truncate(n);
                    left -= n;
                }
                d.entities.listed = keep;
                d.notes.retain(|n| !n.contains(ENTITIES_NOTE));
                d.notes.push(format!("{keep} of {} {ENTITIES_NOTE}", d.entities.total));
            }
            4 => {
                for l in [
                    &mut d.assets.prefabs,
                    &mut d.assets.scripts,
                    &mut d.assets.cutscenes,
                    &mut d.assets.effects,
                    &mut d.assets.rigs,
                    &mut d.assets.sounds,
                ] {
                    l.names.truncate(5);
                }
                d.stamps.truncate(6);
            }
            5 => {
                d.grid.heights.clear();
                d.notes
                    .push("grid heights left out to keep the answer small: use world_text_map mode height".into());
            }
            6 => d.notes.truncate(10),
            _ => d.entities.by_kind.values_mut().for_each(|g| g.items.clear()),
        }
        stage += 1;
    }
}

/// Biomes over the area from a 32 x 32 sample grid (empty for generators
/// without biomes).
fn biome_shares(source: &dyn voxel_gen::ChunkSource, lo: [f64; 2], hi: [f64; 2]) -> Vec<BiomeShare> {
    const N: usize = 32;
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    // Name -> (samples, nearest point to the middle, its distance²).
    let mut found: BTreeMap<String, (usize, [f64; 2], f64)> = BTreeMap::new();
    for i in 0..N {
        for j in 0..N {
            let x = lo[0] + (hi[0] - lo[0]) * (i as f64 + 0.5) / N as f64;
            let z = lo[1] + (hi[1] - lo[1]) * (j as f64 + 0.5) / N as f64;
            let Some(b) = source.biome(x, z) else { continue };
            let d = (x - mid[0]).powi(2) + (z - mid[1]).powi(2);
            let e = found.entry(b).or_insert((0, [x, z], d));
            e.0 += 1;
            if d < e.2 {
                e.1 = [x, z];
                e.2 = d;
            }
        }
    }
    let mut out: Vec<BiomeShare> = found
        .into_iter()
        .map(|(biome, (n, at, _))| BiomeShare {
            biome,
            share: r2(n as f64 / (N * N) as f64),
            at: [r2(at[0]), r2(at[1])],
        })
        .collect();
    out.sort_by(|a, b| b.share.total_cmp(&a.share).then_with(|| a.biome.cmp(&b.biome)));
    out
}
