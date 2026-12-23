//! Journal compaction: make a world with a long edit history fast to load
//! and to stream again, without changing a single voxel.
//!
//! The journal of a world is rewritten as one entry holding the ops still
//! in effect. With `bake`, the small shape ops (most of a hand-built level:
//! thousands of fills and carves) are replaced by a few exact snapshots:
//! the world is cut into 4 m blocks, every block such an op touches is
//! copied voxel for voxel into a model, and the block is stamped back with
//! `carve_air`. Ops that are kept (large shapes, prefab stamps) go first and
//! the blocks after them; since a block holds the final state of its box,
//! the result is the same world. Every baked block is checked against the
//! old world before the new journal replaces the old one, and the old
//! journal is kept under `worlds/<name>/history/`.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::Serialize;
use voxel_core::format::cell512;
use voxel_gen::VoxelModel;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::ops::StoredOp;
use crate::session::{Cancel, Session};

/// Edge of a baked block, in voxels (4 m).
pub const BLOCK: i32 = 64;
/// Ops whose box is wider than this many voxels on any side stay as ops.
pub const MAX_BAKED_OP_EDGE: i32 = 256;
/// Default and largest number of blocks one compaction bakes.
pub const DEFAULT_MAX_BLOCKS: usize = 1024;
pub const MAX_BLOCKS: usize = 8192;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CompactReport {
    pub world: String,
    /// Journal entries before and after.
    pub entries_before: u64,
    pub entries_after: u64,
    /// Ops in effect before and after.
    pub ops_before: usize,
    pub ops_after: usize,
    /// Shape ops replaced by baked blocks.
    pub ops_baked: usize,
    /// 4 m blocks baked.
    pub blocks: usize,
    /// Blocks of one material (or air), written as box ops.
    pub uniform_blocks: usize,
    /// Distinct mixed-block models stored (identical blocks share one).
    pub block_models: usize,
    /// Memory the block models take while the world is open, MB.
    pub block_models_mb: f64,
    pub journal_bytes_before: u64,
    pub journal_bytes_after: u64,
    /// The old journal, relative to the project.
    pub backup: String,
    /// Voxels compared between the old and the new world: all must match.
    pub voxels_checked: u64,
    pub seconds: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn block_range(lo: DVec3, hi: DVec3) -> (IVec3, IVec3) {
    // One voxel of padding: the quarter-voxel rule can reach that far.
    let a = (lo / VOXEL).floor().as_ivec3() - IVec3::ONE;
    let b = (hi / VOXEL).ceil().as_ivec3() + IVec3::ONE;
    (a.div_euclid(IVec3::splat(BLOCK)), (b - IVec3::ONE).div_euclid(IVec3::splat(BLOCK)))
}

fn blocks_of(lo: DVec3, hi: DVec3) -> Vec<IVec3> {
    let (a, b) = block_range(lo, hi);
    let mut out = Vec::new();
    for z in a.z..=b.z {
        for y in a.y..=b.y {
            for x in a.x..=b.x {
                out.push(IVec3::new(x, y, z));
            }
        }
    }
    out
}

/// A box op on 4 m block boundaries, as compaction writes them.
fn is_block_box(op: &StoredOp) -> bool {
    let shape = match op {
        StoredOp::Carve { shape } | StoredOp::Fill { shape, .. } => shape,
        _ => return false,
    };
    let crate::ops::ShapeSpec::Box { min, max } = shape else {
        return false;
    };
    let edge = BLOCK as f64 * VOXEL;
    min.iter().chain(max).all(|c| (c / edge).fract() == 0.0)
}

/// The final voxels of one block, x fastest.
fn read_block(source: &dyn voxel_gen::ChunkSource, block: IVec3) -> Vec<u16> {
    let n = BLOCK as usize;
    let mut out = vec![0u16; n * n * n];
    let mut brick = [0u16; 512];
    let base = block * BLOCK;
    for bz in 0..BLOCK / 8 {
        for by in 0..BLOCK / 8 {
            for bx in 0..BLOCK / 8 {
                let b = IVec3::new(bx, by, bz) * 8;
                source.sample_brick(0, base + b, &mut brick);
                for z in 0..8 {
                    for y in 0..8 {
                        for x in 0..8 {
                            let v = b + IVec3::new(x, y, z);
                            out[(v.z as usize * n + v.y as usize) * n + v.x as usize] =
                                brick[cell512(x as u32, y as u32, z as u32) as usize];
                        }
                    }
                }
            }
        }
    }
    out
}

impl Session {
    /// Rewrite the open world's journal as one entry; with `bake`, replace
    /// small shape ops by exact 4 m snapshots. Undo history before this
    /// point is dropped (every author's); checkpoints too. The world looks
    /// exactly the same afterwards.
    pub fn world_compact(&mut self, author: &str, bake: bool, max_blocks: Option<usize>, cancel: &Cancel) -> ApiResult<CompactReport> {
        let t0 = std::time::Instant::now();
        let max_blocks = max_blocks.unwrap_or(DEFAULT_MAX_BLOCKS);
        if max_blocks > MAX_BLOCKS {
            return Err(ApiError::invalid("max_blocks", format!("at most {MAX_BLOCKS}")));
        }
        let (world, source, _) = self.world_source()?;
        let snap = self.compact_snapshot()?;
        let root = self.project_root()?;
        let ops_before = snap.ops.len();

        // Which ops to bake, and the blocks they need.
        // Keyed by array so the order (and the journal) is deterministic.
        let mut blocks: BTreeSet<[i32; 3]> = BTreeSet::new();
        let mut baked = vec![false; snap.ops.len()];
        let mut notes = Vec::new();
        let mut over_budget = 0usize;
        if bake {
            for (i, op) in snap.ops.iter().enumerate() {
                // Stamps are already snapshots; block boxes come from an
                // earlier compaction.
                if matches!(op, StoredOp::Stamp { .. }) || is_block_box(op) {
                    continue;
                }
                let (lo, hi) = op.to_edit(&self.models)?.shape.bounds();
                let edge = ((hi - lo) / VOXEL).max_element();
                if edge > MAX_BAKED_OP_EDGE as f64 {
                    continue;
                }
                let need: Vec<[i32; 3]> = blocks_of(lo, hi)
                    .into_iter()
                    .map(|b| b.to_array())
                    .filter(|b| !blocks.contains(b))
                    .collect();
                if blocks.len() + need.len() > max_blocks {
                    over_budget += 1;
                    continue;
                }
                blocks.extend(need);
                baked[i] = true;
            }
            if over_budget > 0 {
                notes.push(format!(
                    "{over_budget} ops were kept as ops because baking them needs more than {max_blocks} blocks; run world_compact again with a larger max_blocks"
                ));
            }
        }
        let ops_baked = baked.iter().filter(|b| **b).count();
        if ops_baked < 2 && snap.entries <= 1 {
            return Err(ApiError::new(
                ErrorCode::FailedPrecondition,
                "nothing to compact: the world has at most one journal entry and nothing to bake",
            )
            .with_hint("compaction helps worlds with many edits; see active_ops and journal_entries in world_info"));
        }

        // Snapshot each block from the current world. A block of one
        // material (or all air) becomes a box op; runs of such blocks along
        // x share one box. Mixed blocks become models, stored once each.
        let mut kinds: BTreeMap<[i32; 3], Baked> = BTreeMap::new();
        let mut distinct = BTreeSet::new();
        for key in &blocks {
            cancel.check()?;
            let b = IVec3::from_array(*key);
            let voxels = read_block(source.as_ref(), b);
            let first = voxels[0];
            let kind = if voxels.iter().all(|v| *v == first) {
                Baked::Uniform(first)
            } else {
                let model = VoxelModel::new(IVec3::splat(BLOCK), voxels).expect("block size is valid");
                let (hash, _) = self.models.put(model)?;
                distinct.insert(hash.clone());
                Baked::Model(hash)
            };
            kinds.insert(*key, kind);
        }
        let mut ops: Vec<StoredOp> = snap.ops.iter().zip(&baked).filter(|(_, b)| !**b).map(|(o, _)| o.clone()).collect();
        let metres = |v: IVec3| (v.as_dvec3() * VOXEL).to_array();
        let mut run: Option<([i32; 3], i32, u16)> = None; // start, length, material
        let flush = |run: &mut Option<([i32; 3], i32, u16)>, ops: &mut Vec<StoredOp>| {
            if let Some((start, len, m)) = run.take() {
                let lo = IVec3::from_array(start) * BLOCK;
                let hi = lo + IVec3::new(len * BLOCK, BLOCK, BLOCK);
                let shape = crate::ops::ShapeSpec::Box {
                    min: metres(lo),
                    max: metres(hi),
                };
                ops.push(if m == 0 {
                    StoredOp::Carve { shape }
                } else {
                    StoredOp::Fill { shape, material: m }
                });
            }
        };
        for (key, kind) in &kinds {
            match kind {
                Baked::Uniform(m) => {
                    let extends = run.is_some_and(|(st, len, rm)| rm == *m && st[1] == key[1] && st[2] == key[2] && st[0] + len == key[0]);
                    if extends {
                        if let Some(r) = run.as_mut() {
                            r.1 += 1;
                        }
                    } else {
                        flush(&mut run, &mut ops);
                        run = Some((*key, 1, *m));
                    }
                }
                Baked::Model(hash) => {
                    flush(&mut run, &mut ops);
                    ops.push(StoredOp::Stamp {
                        model: hash.clone(),
                        origin: (IVec3::from_array(*key) * BLOCK).to_array(),
                        turns: 0,
                        mirror: false,
                        carve_air: true,
                    });
                }
            }
        }
        flush(&mut run, &mut ops);
        let ops_after = ops.len();

        // Check the new op list gives the same blocks, before touching disk.
        let check_edits = std::sync::Arc::new(voxel_gen::EditList::default());
        let mut list = Vec::with_capacity(ops.len());
        for op in &ops {
            list.push(op.to_edit(&self.models)?);
        }
        check_edits.set_all(list);
        let check_source = self.compact_source(check_edits)?;
        let mut checked = 0u64;
        for (key, kind) in &kinds {
            cancel.check()?;
            let b = IVec3::from_array(*key);
            let got = read_block(check_source.as_ref(), b);
            checked += got.len() as u64;
            let bad = match kind {
                Baked::Uniform(m) => got.iter().position(|g| g != m),
                Baked::Model(h) => {
                    let want = self.models.get(h)?;
                    got.iter().zip(want.voxels().iter()).position(|(g, w)| g != w)
                }
            };
            if let Some(i) = bad {
                let n = BLOCK as usize;
                let v = b * BLOCK + IVec3::new((i % n) as i32, ((i / n) % n) as i32, (i / (n * n)) as i32);
                return Err(ApiError::internal(format!(
                    "compaction would change voxel {:?} (block {:?}); nothing was changed",
                    v.to_array(),
                    key
                )));
            }
        }
        // Also spot-check kept ops' surroundings outside the blocks: the
        // centre of each kept op's box.
        let mut old_s = crate::query::Sampler::new(source.clone(), 0);
        let mut new_s = crate::query::Sampler::new(check_source.clone(), 0);
        for op in snap.ops.iter().zip(&baked).filter(|(_, b)| !**b).map(|(o, _)| o) {
            let (lo, hi) = op.to_edit(&self.models)?.shape.bounds();
            for p in [lo, (lo + hi) * 0.5, hi - DVec3::splat(VOXEL * 0.5)] {
                checked += 1;
                if old_s.voxel_at(p) != new_s.voxel_at(p) {
                    return Err(ApiError::internal(format!(
                        "compaction would change the voxel at {:?}; nothing was changed",
                        p.to_array()
                    )));
                }
            }
        }

        let uniform_blocks = kinds.values().filter(|k| matches!(k, Baked::Uniform(_))).count();
        let label = format!("compacted {} entries ({ops_before} ops)", snap.entries);
        let (backup, bytes_before, bytes_after) = self.compact_replace_journal(author, &label, ops)?;
        Ok(CompactReport {
            world,
            entries_before: snap.entries,
            entries_after: 1,
            ops_before,
            ops_after,
            ops_baked,
            blocks: blocks.len(),
            uniform_blocks,
            block_models: distinct.len(),
            block_models_mb: distinct.len() as f64 * (BLOCK as f64).powi(3) * 2.0 / 1e6,
            journal_bytes_before: bytes_before,
            journal_bytes_after: bytes_after,
            backup: backup.strip_prefix(&root).unwrap_or(&backup).display().to_string(),
            voxels_checked: checked,
            seconds: t0.elapsed().as_secs_f64(),
            notes,
        })
    }
}

enum Baked {
    Uniform(u16),
    Model(String),
}

/// What compaction needs from the open world.
pub(crate) struct Snapshot {
    pub entries: u64,
    pub ops: Vec<StoredOp>,
}
