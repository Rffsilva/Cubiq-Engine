//! Destruction support: find pieces of the world that an edit cut loose
//! (no longer connected to the rest of the world), and lift them out as
//! models so the game can drop them as rigid bodies.
//!
//! The search only looks a margin around the edit. A piece that reaches the
//! edge of that region, or is bigger than the size cap, counts as held up,
//! which keeps each check bounded at 6.25 cm voxels. The region reaches
//! further up than sideways, for tall things cut near their foot.
//!
//! It walks blocks of 8 x 8 x 8 voxels, each held as 512 bits, so a wall is
//! crossed a block at a time rather than a voxel at a time.
//!
//! A [`PieceJob`] owns all it needs, so a game can look for a big piece on
//! another thread while it keeps running.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::hash::IntMap;
use voxel_core::materials::Liquids;
use voxel_gen::edits::EditMark;
use voxel_gen::{ChunkSource, EditList, MAX_MODEL_EDGE, MAX_MODEL_VOXELS, MODEL_KEEP, Region, VoxelBox, VoxelModel};

use super::Session;
use crate::error::{ApiError, ApiResult};
use crate::limits::VOXEL;
use crate::models::Prepared;
use crate::ops::StoredOp;

/// Default distance around the edit that is searched, metres.
pub const DEFAULT_MARGIN_M: f64 = 3.0;
/// Default largest piece that can come loose, voxels: 524288 voxels of
/// 6.25 cm, which is 128 cubic metres (a 5 m cube).
pub const DEFAULT_MAX_PIECE: usize = 8192 * 64;
/// Largest piece size a game may allow, voxels (1024 cubic metres).
pub const MAX_PIECE_LIMIT: usize = 1 << 22;
/// How much further the search looks up than sideways, metres.
pub const TALL_REACH_M: f64 = 32.0;
/// Voxels in one cubic metre.
pub const VOXELS_PER_M3: f64 = 4096.0;
/// Most voxels a search region may hold, before [`TALL_REACH_M`].
pub const MAX_REGION_VOXELS: i64 = 64_000_000;
/// Most voxels in a changed box that is checked (with a little around it).
const MAX_CHANGED_VOXELS: i64 = 16_000_000;
/// Most pieces lifted out by one check.
pub const MAX_PIECES: usize = 32;
/// Author of the journal entries that lift pieces out.
pub const PHYSICS_AUTHOR: &str = "physics";

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct PieceSearch {
    /// The changed box, metres (an edit's bounds).
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// How far around the box to look, metres (default 3, or the edge of
    /// a cube of `max_piece_voxels` when that is larger). A piece that
    /// reaches the edge of the searched area counts as held up; without a
    /// `margin_m`, tall pieces are followed up to 32 m higher.
    #[serde(default)]
    pub margin_m: Option<f64>,
    /// Biggest piece that can come loose, voxels (default 524288, which is
    /// 128 cubic metres; at most 4194304). Bigger ones count as held up.
    #[serde(default)]
    pub max_piece_voxels: Option<usize>,
}

/// A piece of the world that nothing holds up.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Piece {
    /// Solid voxels in it.
    pub voxels: usize,
    /// Its box, metres.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Average of its voxel centres, metres.
    pub centroid: [f64; 3],
    /// Most common material.
    pub material: u16,
}

/// A piece lifted out of the world, stored as a model.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DetachedPiece {
    pub piece: Piece,
    /// Model with the piece's voxels (other voxels air), by content hash.
    pub model: String,
    /// World voxel of the model's minimum corner.
    pub origin: [i32; 3],
    pub size: [i32; 3],
}

/// A piece that may be hanging in the air but is bigger than the size
/// limit, so it was left in place.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TooBig {
    /// Where the search stopped, metres: part of the piece.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// The limit it went over, voxels.
    pub limit_voxels: usize,
}

/// What [`Session::detach_pieces_report`] found.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Detached {
    pub pieces: Vec<DetachedPiece>,
    pub too_big: Vec<TooBig>,
}

/// A changed place to check for loose pieces, with all the check needs, so
/// it can run on another thread (see [`Session::piece_job`]). It sees the
/// world as it was when the job was made.
pub struct PieceJob {
    source: Arc<dyn ChunkSource>,
    liquids: Liquids,
    /// The changed box, voxels, both ends included.
    seeds: (IVec3, IVec3),
    /// The searched blocks: first one, and how many each way.
    first: IVec3,
    blocks: IVec3,
    cap: usize,
    /// Where the project keeps its models.
    models: Option<PathBuf>,
    edits: Arc<EditList>,
    mark: EditMark,
}

/// How far a check may go before it gives up (see [`PieceJob::try_run`]).
#[derive(Clone, Copy, Debug)]
pub struct Effort {
    /// Blocks of 8 x 8 x 8 voxels looked at.
    pub blocks: usize,
    /// Voxels in the boxes of the pieces found.
    pub voxels: usize,
}

/// Loose pieces, ready to be lifted out of the world.
pub struct FoundPieces {
    pub pieces: Vec<ReadyPiece>,
    pub too_big: Vec<TooBig>,
    edits: Arc<EditList>,
    mark: EditMark,
}

/// A loose piece with its models made (see [`Session::lift_piece`]).
pub struct ReadyPiece {
    pub piece: Piece,
    pub origin: [i32; 3],
    erase: Prepared,
    body: Prepared,
}

impl ReadyPiece {
    /// The piece's voxels (others air).
    pub fn model(&self) -> &VoxelModel {
        self.body.model()
    }
}

/// 8 x 8 x 8 bits: bit x + 8y of word z.
type Bits = [u64; 8];

/// One bit per row at x = 0 and at x = 7.
const X0: u64 = 0x0101_0101_0101_0101;
const X7: u64 = X0 << 7;

/// A block of the searched region that is not all air.
struct Block {
    solid: Bits,
    /// Found held up, or found loose and taken.
    held: Bits,
    loose: Bits,
    /// In the piece being walked now.
    now: Bits,
    mats: Mats,
}

enum Mats {
    One(u16),
    Each(Box<[u16; 512]>),
}

impl Mats {
    fn get(&self, i: usize) -> u16 {
        match self {
            Self::One(m) => *m,
            Self::Each(v) => v[i],
        }
    }
}

/// `from` spread through `open` to every bit joined to it by a face.
fn spread(mut from: Bits, open: &Bits) -> Bits {
    for z in 0..8 {
        from[z] &= open[z];
    }
    loop {
        let mut grew = false;
        let mut step = |f: &mut Bits, z: usize, near: u64| {
            let mut n = (f[z] | near) & open[z];
            loop {
                let more = (n | (n & !X7) << 1 | (n & !X0) >> 1 | n << 8 | n >> 8) & open[z];
                if more == n {
                    break;
                }
                n = more;
            }
            grew |= n != f[z];
            f[z] = n;
        };
        for z in 0..8 {
            let near = if z > 0 { from[z - 1] } else { 0 };
            step(&mut from, z, near);
        }
        for z in (0..7).rev() {
            let near = from[z + 1];
            step(&mut from, z, near);
        }
        if !grew {
            return from;
        }
    }
}

/// Directions to walk on in, the last one first: ground is usually below,
/// so a search that is held up ends fast.
const DIRS: [IVec3; 6] = [IVec3::Y, IVec3::NEG_Z, IVec3::Z, IVec3::NEG_X, IVec3::X, IVec3::NEG_Y];

/// The bits of the next block in direction `d` that touch `b`.
fn across(b: &Bits, d: IVec3) -> Bits {
    match (d.x, d.y, d.z) {
        (1, _, _) => b.map(|w| (w & X7) >> 7),
        (-1, _, _) => b.map(|w| (w & X0) << 7),
        (_, 1, _) => b.map(|w| w >> 56),
        (_, -1, _) => b.map(|w| w << 56),
        (_, _, 1) => [b[7], 0, 0, 0, 0, 0, 0, 0],
        _ => [0, 0, 0, 0, 0, 0, 0, b[0]],
    }
}

/// Bit positions set in a block, as x, y, z.
fn each_bit(b: &Bits, mut f: impl FnMut(IVec3)) {
    for (z, w) in b.iter().enumerate() {
        let mut w = *w;
        while w != 0 {
            let i = w.trailing_zeros() as i32;
            w &= w - 1;
            f(IVec3::new(i & 7, i >> 3, z as i32));
        }
    }
}

const NOT_LOADED: u32 = 0;
const AIR: u32 = 1;

/// The blocks of one search, read as they are reached.
struct Grid<'a> {
    job: &'a PieceJob,
    /// For each block of the region: not read yet, air, or 2 + its place
    /// in `blocks`.
    index: Vec<u32>,
    blocks: Vec<Block>,
    /// Whole answers for cubes of 8 blocks.
    sectors: IntMap<IVec3, Region>,
    read: usize,
}

impl Grid<'_> {
    fn slot(&self, b: IVec3) -> Option<usize> {
        let (l, n) = (b - self.job.first, self.job.blocks);
        (l.cmpge(IVec3::ZERO).all() && l.cmplt(n).all()).then(|| (l.x + n.x * (l.y + n.y * l.z)) as usize)
    }

    /// The block at slot `at`, coordinates `b`, unless it is air.
    fn load(&mut self, at: usize, b: IVec3) -> Option<usize> {
        match self.index[at] {
            NOT_LOADED => {}
            AIR => return None,
            i => return Some(i as usize - 2),
        }
        let source = &self.job.source;
        let sector = b >> 3;
        let whole = *self.sectors.entry(sector).or_insert_with(|| {
            source.classify_box(
                0,
                VoxelBox {
                    min: sector * 64,
                    size: 64,
                },
            )
        });
        let liquids = &self.job.liquids;
        let mats = match whole {
            Region::Empty => Mats::One(0),
            Region::Solid(m) => Mats::One(m),
            Region::Mixed => {
                self.read += 1;
                let mut v = Box::new([0u16; 512]);
                source.sample_brick(0, b * 8, &mut v);
                if v.iter().all(|m| *m == v[0]) {
                    Mats::One(v[0])
                } else {
                    Mats::Each(v)
                }
            }
        };
        let mut solid = [0u64; 8];
        match &mats {
            Mats::One(m) => {
                if liquids.solid(*m) {
                    solid = [!0; 8];
                }
            }
            Mats::Each(v) => {
                for (w, layer) in solid.iter_mut().zip(v.as_chunks::<64>().0) {
                    for (i, m) in layer.iter().enumerate() {
                        *w |= (liquids.solid(*m) as u64) << i;
                    }
                }
            }
        }
        if solid == [0; 8] {
            self.index[at] = AIR;
            return None;
        }
        self.blocks.push(Block {
            solid,
            held: [0; 8],
            loose: [0; 8],
            now: [0; 8],
            mats,
        });
        self.index[at] = self.blocks.len() as u32 + 1;
        Some(self.blocks.len() - 1)
    }
}

/// The voxels of one piece.
struct Walk {
    /// Its blocks: coordinates, place in the grid, and which voxels.
    parts: Vec<(IVec3, usize, Bits)>,
    count: usize,
    /// Joined to something that stays.
    held: bool,
    /// Went over the size limit (then it counts as held).
    over: bool,
}

impl Walk {
    /// Its box, voxels, both ends included.
    fn bounds(&self) -> (IVec3, IVec3) {
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for (b, _, bits) in &self.parts {
            let at = *b * 8;
            // Whole blocks inside the box so far say nothing new.
            if at.cmpge(lo).all() && (at + 7).cmple(hi).all() {
                continue;
            }
            each_bit(bits, |l| {
                lo = lo.min(at + l);
                hi = hi.max(at + l);
            });
        }
        (lo, hi)
    }
}

impl PieceJob {
    /// Look for loose pieces and make their models.
    pub fn run(&self) -> ApiResult<FoundPieces> {
        let all = Effort {
            blocks: usize::MAX,
            voxels: usize::MAX,
        };
        Ok(self.try_run(all)?.expect("no limit was given"))
    }

    /// [`Self::run`], giving up (None) when it would take more than
    /// `effort`. The answer depends only on the world, never on the
    /// machine's speed.
    pub fn try_run(&self, effort: Effort) -> ApiResult<Option<FoundPieces>> {
        let Some((loose, mut too_big, grid)) = self.walk(effort.blocks) else {
            return Ok(None);
        };
        let mut boxed = Vec::new();
        let mut volume = 0;
        for w in &loose {
            let (lo, hi) = w.bounds();
            let s = (hi - lo + IVec3::ONE).as_i64vec3();
            let n = (s.x * s.y * s.z) as usize;
            if n > MAX_MODEL_VOXELS || s.max_element() > MAX_MODEL_EDGE as i64 {
                too_big.push((lo, hi));
                continue;
            }
            volume += n;
            boxed.push((w, lo, hi));
        }
        if volume > effort.voxels {
            return Ok(None);
        }
        let pieces = boxed
            .into_iter()
            .map(|(w, lo, hi)| ready(&grid, w, lo, hi))
            .collect::<ApiResult<_>>()?;
        Ok(Some(FoundPieces {
            pieces,
            too_big: too_big
                .into_iter()
                .map(|(lo, hi)| TooBig {
                    min: (lo.as_dvec3() * VOXEL).to_array(),
                    max: ((hi + IVec3::ONE).as_dvec3() * VOXEL).to_array(),
                    limit_voxels: self.cap,
                })
                .collect(),
            edits: self.edits.clone(),
            mark: self.mark,
        }))
    }

    /// Write the models of these pieces to the project ahead of
    /// [`Session::lift_piece`], which then has no files to wait for.
    pub fn store(&self, found: &FoundPieces) {
        let Some(dir) = &self.models else { return };
        // Best effort: what is missing is written later. The project's
        // folder may be gone by now; it must not come back.
        for p in &found.pieces {
            let _ = p.erase.write_to(dir);
            let _ = p.body.write_to(dir);
        }
    }

    /// The loose pieces and the boxes of those that went over the limit.
    /// None: more than `max_blocks` blocks had to be read.
    #[allow(clippy::type_complexity)]
    fn walk(&self, max_blocks: usize) -> Option<(Vec<Walk>, Vec<(IVec3, IVec3)>, Grid<'_>)> {
        let mut grid = Grid {
            job: self,
            index: vec![NOT_LOADED; (self.blocks.x * self.blocks.y * self.blocks.z) as usize],
            blocks: Vec::new(),
            sectors: IntMap::default(),
            read: 0,
        };
        let mut out: Vec<Walk> = Vec::new();
        let mut too_big = Vec::new();
        let (s0, s1) = self.seeds;
        let (b0, b1): (IVec3, IVec3) = (s0 >> 3, s1 >> 3);
        for z in b0.z..=b1.z {
            for y in b0.y..=b1.y {
                for x in b0.x..=b1.x {
                    let b = IVec3::new(x, y, z);
                    let Some(i) = grid.slot(b).and_then(|at| grid.load(at, b)) else {
                        continue;
                    };
                    if grid.read > max_blocks {
                        return None;
                    }
                    let changed = box_bits(s0 - b * 8, s1 - b * 8);
                    loop {
                        let k = &grid.blocks[i];
                        let mut from = [0u64; 8];
                        for (z, f) in from.iter_mut().enumerate() {
                            let w = k.solid[z] & changed[z] & !k.held[z] & !k.loose[z];
                            if w != 0 {
                                *f = w & w.wrapping_neg();
                                break;
                            }
                        }
                        if from == [0; 8] {
                            break;
                        }
                        let w = self.follow(&mut grid, b, from, max_blocks)?;
                        for (_, i, bits) in &w.parts {
                            let k = &mut grid.blocks[*i];
                            let mark = if w.held { &mut k.held } else { &mut k.loose };
                            for z in 0..8 {
                                mark[z] |= bits[z];
                            }
                        }
                        if w.over && too_big.len() < MAX_PIECES {
                            too_big.push(w.bounds());
                        }
                        if !w.held {
                            out.push(w);
                            if out.len() >= MAX_PIECES {
                                return Some((out, too_big, grid));
                            }
                        }
                    }
                }
            }
        }
        Some((out, too_big, grid))
    }

    /// Walk all that is joined to the voxel `from` in block `b`, until it
    /// is known to be held up.
    fn follow(&self, grid: &mut Grid<'_>, b: IVec3, from: Bits, max_blocks: usize) -> Option<Walk> {
        let mut seen: Vec<(IVec3, usize)> = Vec::new();
        let (mut count, mut held, mut over) = (0, false, false);
        let mut todo = vec![(b, from)];
        'walk: while let Some((b, from)) = todo.pop() {
            let Some(i) = grid.slot(b).and_then(|at| grid.load(at, b)) else {
                continue;
            };
            if grid.read > max_blocks {
                return None;
            }
            let k = &mut grid.blocks[i];
            let open: Bits = std::array::from_fn(|z| k.solid[z] & !k.now[z]);
            let new = spread(from, &open);
            if new == [0; 8] {
                continue;
            }
            if k.now == [0; 8] {
                seen.push((b, i));
            }
            for (z, w) in new.iter().enumerate() {
                k.now[z] |= w;
                count += w.count_ones() as usize;
                held |= w & k.held[z] != 0;
            }
            if held {
                break;
            }
            for d in DIRS {
                let next = across(&new, d);
                if next == [0; 8] {
                    continue;
                }
                if grid.slot(b + d).is_none() {
                    held = true;
                    break 'walk;
                }
                todo.push((b + d, next));
            }
            if count > self.cap {
                (held, over) = (true, true);
                break;
            }
        }
        let parts = seen
            .into_iter()
            .map(|(b, i)| (b, i, std::mem::take(&mut grid.blocks[i].now)))
            .collect();
        Some(Walk { parts, count, held, over })
    }
}

/// The bits of a block inside a box given from the block's corner, both
/// ends included.
fn box_bits(lo: IVec3, hi: IVec3) -> Bits {
    let (lo, hi) = (lo.max(IVec3::ZERO), hi.min(IVec3::splat(7)));
    let mut out = [0; 8];
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                out[z as usize] |= 1 << (x + 8 * y);
            }
        }
    }
    out
}

/// A piece's models and facts. `lo` to `hi` is its box.
fn ready(grid: &Grid<'_>, w: &Walk, lo: IVec3, hi: IVec3) -> ApiResult<ReadyPiece> {
    let size = hi - lo + IVec3::ONE;
    let n = (size.x * size.y * size.z) as usize;
    let mut keep = vec![MODEL_KEEP; n];
    let mut solid = vec![0u16; n];
    let mut sum = DVec3::ZERO;
    let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
    for (b, i, bits) in &w.parts {
        let mats = &grid.blocks[*i].mats;
        let (mut inside, mut last, mut run) = (IVec3::ZERO, 0, 0);
        each_bit(bits, |l| {
            let m = mats.get((l.x + 8 * l.y + 64 * l.z) as usize);
            let v = *b * 8 + l - lo;
            let at = (v.x + size.x * (v.y + size.y * v.z)) as usize;
            keep[at] = 0;
            solid[at] = m;
            inside += l;
            if m != last && run > 0 {
                *counts.entry(last).or_default() += run;
                run = 0;
            }
            last = m;
            run += 1;
        });
        *counts.entry(last).or_default() += run;
        let n: u32 = bits.iter().map(|w| w.count_ones()).sum();
        sum += inside.as_dvec3() + (*b * 8).as_dvec3() * n as f64;
    }
    let pack = |v: Vec<u16>| Prepared::from_voxels(size, v);
    // A thread costs more than packing a small piece.
    let (erase, body) = if n > 1 << 18 {
        std::thread::scope(|s| {
            let erase = s.spawn(|| pack(keep));
            let body = pack(solid);
            (erase.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), body)
        })
    } else {
        (pack(keep), pack(solid))
    };
    let too_large = || ApiError::internal("piece too large");
    let material = counts.into_iter().max_by_key(|(m, c)| (*c, u16::MAX - m)).map_or(0, |x| x.0);
    Ok(ReadyPiece {
        piece: Piece {
            voxels: w.count,
            min: (lo.as_dvec3() * VOXEL).to_array(),
            max: ((hi + IVec3::ONE).as_dvec3() * VOXEL).to_array(),
            centroid: ((sum / w.count.max(1) as f64 + DVec3::splat(0.5)) * VOXEL).to_array(),
            material,
        },
        origin: lo.to_array(),
        erase: erase.ok_or_else(too_large)?,
        body: body.ok_or_else(too_large)?,
    })
}

impl Session {
    /// Pieces near a change that nothing holds up (a query: changes nothing).
    pub fn find_pieces(&self, q: &PieceSearch) -> ApiResult<Vec<Piece>> {
        Ok(self.piece_job(q)?.run()?.pieces.into_iter().map(|p| p.piece).collect())
    }

    /// Lift loose pieces near a change out of the world (one journal entry
    /// by "physics" each) and return them as models.
    pub fn detach_pieces(&mut self, q: &PieceSearch) -> ApiResult<Vec<DetachedPiece>> {
        Ok(self.detach_pieces_report(q)?.pieces)
    }

    /// [`Self::detach_pieces`], also naming pieces that may hang in the
    /// air but are over the size limit, so stay where they are.
    pub fn detach_pieces_report(&mut self, q: &PieceSearch) -> ApiResult<Detached> {
        let found = self.piece_job(q)?.run()?;
        let mut pieces = Vec::new();
        for p in found.pieces {
            pieces.push(self.lift_piece(p)?);
        }
        Ok(Detached {
            pieces,
            too_big: found.too_big,
        })
    }

    /// A check for loose pieces near a change, to run now.
    pub fn piece_job(&self, q: &PieceSearch) -> ApiResult<PieceJob> {
        let w = self.world()?;
        let (min, max) = (DVec3::from_array(q.min), DVec3::from_array(q.max));
        if !min.is_finite() || !max.is_finite() || min.cmpgt(max).any() {
            return Err(ApiError::invalid("min", "min and max must be finite with min <= max"));
        }
        let cap = q.max_piece_voxels.unwrap_or(DEFAULT_MAX_PIECE).clamp(1, MAX_PIECE_LIMIT);
        // By default the search reaches as far as a cube of the size limit,
        // so a piece up to the limit fits in it.
        let fits = (cap as f64 / VOXELS_PER_M3).cbrt();
        let mut margin = q.margin_m.unwrap_or(DEFAULT_MARGIN_M.max(fits)).clamp(0.25, 16.0);
        let seeds = (
            (min / VOXEL).floor().as_ivec3() - IVec3::ONE,
            (max / VOXEL).ceil().as_ivec3() + IVec3::ONE,
        );
        let region = |margin: f64| {
            let m = IVec3::splat((margin / VOXEL).ceil() as i32);
            (seeds.0 - m, seeds.1 + m)
        };
        let volume = |(lo, hi): (IVec3, IVec3)| {
            let s = (hi - lo + IVec3::ONE).as_i64vec3();
            s.x.saturating_mul(s.y).saturating_mul(s.z)
        };
        if volume(region(0.25)) > MAX_CHANGED_VOXELS {
            return Err(ApiError::invalid("max", "the changed box is too large to check for loose pieces"));
        }
        // Shrink the margin until the region fits.
        while volume(region(margin)) > MAX_REGION_VOXELS && margin > 0.25 {
            margin = (margin * 0.75).max(0.25);
        }
        let (lo, mut hi) = region(margin);
        if q.margin_m.is_none() {
            hi.y += (TALL_REACH_M / VOXEL) as i32;
        }
        let first = lo >> 3;
        Ok(PieceJob {
            source: w.source.clone(),
            // Liquids hold nothing up and never break off: they count as air.
            liquids: self.liquids(),
            seeds,
            first,
            blocks: (hi >> 3) - first + IVec3::ONE,
            cap,
            models: self.models.dir(),
            edits: w.edits.clone(),
            mark: w.edits.mark(),
        })
    }

    /// [`Self::piece_job`] with its own copy of the world there, to run on
    /// another thread while the world goes on changing.
    pub fn piece_job_apart(&self, q: &PieceSearch) -> ApiResult<PieceJob> {
        let mut job = self.piece_job(q)?;
        let w = self.world()?;
        let lo = (job.first * 8).as_dvec3() * VOXEL;
        let hi = lo + (job.blocks * 8).as_dvec3() * VOXEL;
        job.source = w.generator.source(w.config.seed, Arc::new(w.edits.near(lo, hi)));
        Ok(job)
    }

    /// Boxes (metres) that changed since these pieces were looked for.
    /// None: anything may have.
    pub fn changed_since(&self, found: &FoundPieces) -> Option<Vec<(DVec3, DVec3)>> {
        let w = self.world.as_ref().filter(|w| Arc::ptr_eq(&w.edits, &found.edits))?;
        w.edits.since(found.mark)
    }

    /// Lift a piece out of the world (one journal entry by "physics"). It
    /// must still be there as it was found (see [`Self::changed_since`]).
    pub fn lift_piece(&mut self, p: ReadyPiece) -> ApiResult<DetachedPiece> {
        let size = p.model().size().to_array();
        let (erase, _) = self.models.put_prepared(p.erase)?;
        let (model, _) = self.models.put_prepared(p.body)?;
        self.commit_stored(
            PHYSICS_AUTHOR,
            Some("piece broke off"),
            vec![StoredOp::Stamp {
                model: erase,
                origin: p.origin,
                turns: 0,
                mirror: false,
                carve_air: true,
            }],
            1,
        )?;
        Ok(DetachedPiece {
            piece: p.piece,
            model,
            origin: p.origin,
            size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The walk by blocks finds what a plain walk by voxels finds.
    #[test]
    fn spreading_through_a_block_matches_a_plain_walk() {
        let mut r = 7u64;
        let mut random = || {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            r
        };
        for round in 0..200 {
            let mut open: Bits = std::array::from_fn(|_| random() | if round % 2 == 0 { random() } else { 0 });
            let start = (random() % 512) as usize;
            open[start / 64] |= 1 << (start % 64);
            let mut from = [0u64; 8];
            from[start / 64] = 1 << (start % 64);
            let mut want = [0u64; 8];
            let mut todo = vec![IVec3::new(start as i32 % 8, start as i32 / 8 % 8, start as i32 / 64)];
            while let Some(v) = todo.pop() {
                if v.min_element() < 0 || v.max_element() > 7 {
                    continue;
                }
                let bit = 1u64 << (v.x + 8 * v.y);
                let z = v.z as usize;
                if open[z] & bit == 0 || want[z] & bit != 0 {
                    continue;
                }
                want[z] |= bit;
                todo.extend(DIRS.map(|d| v + d));
            }
            assert_eq!(spread(from, &open), want);
        }
    }
}
