//! Destruction support: find pieces of the world that an edit cut loose
//! (no longer connected to the rest of the world), and lift them out as
//! models so the game can drop them as rigid bodies.
//!
//! The search only looks a margin around the edit. A piece that reaches the
//! edge of that region, or is bigger than the size cap, counts as held up,
//! which keeps each check bounded at 6.25 cm voxels.

use std::collections::HashMap;

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MODEL_KEEP, VoxelModel};

use super::Session;
use crate::error::{ApiError, ApiResult};
use crate::limits::VOXEL;
use crate::ops::StoredOp;
use crate::query::Sampler;

/// Default distance around the edit that is searched, metres.
pub const DEFAULT_MARGIN_M: f64 = 3.0;
/// Default largest piece that can come loose, voxels (2 cubic metres).
pub const DEFAULT_MAX_PIECE: usize = 8192 * 64;
/// Most voxels a search region may hold.
pub const MAX_REGION_VOXELS: i64 = 8_000_000;
/// Most pieces lifted out by one check.
pub const MAX_PIECES: usize = 32;
/// Author of the journal entries that lift pieces out.
pub const PHYSICS_AUTHOR: &str = "physics";

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct PieceSearch {
    /// The changed box, metres (an edit's bounds).
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// How far around the box to look, metres (default 3).
    #[serde(default)]
    pub margin_m: Option<f64>,
    /// Biggest piece that can come loose, voxels (default 524288, about
    /// 2 cubic metres). Bigger ones count as held up.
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

struct Found {
    voxels: Vec<(IVec3, u16)>,
    lo: IVec3,
    hi: IVec3,
}

impl Session {
    /// Pieces near a change that nothing holds up (a query: changes nothing).
    pub fn find_pieces(&self, q: &PieceSearch) -> ApiResult<Vec<Piece>> {
        Ok(self.search(q)?.iter().map(piece_of).collect())
    }

    /// Lift loose pieces near a change out of the world (one journal entry
    /// by "physics" each) and return them as models.
    pub fn detach_pieces(&mut self, q: &PieceSearch) -> ApiResult<Vec<DetachedPiece>> {
        let found = self.search(q)?;
        let mut out = Vec::new();
        for f in found {
            let size = f.hi - f.lo + IVec3::ONE;
            let n = (size.x * size.y * size.z) as usize;
            let mut keep = vec![MODEL_KEEP; n];
            let mut solid = vec![0u16; n];
            for (v, m) in &f.voxels {
                let l = *v - f.lo;
                let i = (l.x + size.x * (l.y + size.y * l.z)) as usize;
                keep[i] = 0;
                solid[i] = *m;
            }
            let erase = VoxelModel::new(size, keep).ok_or_else(|| ApiError::internal("piece too large"))?;
            let body = VoxelModel::new(size, solid).ok_or_else(|| ApiError::internal("piece too large"))?;
            let (erase_hash, _) = self.models.put(erase)?;
            let (body_hash, _) = self.models.put(body)?;
            self.commit_stored(
                PHYSICS_AUTHOR,
                Some("piece broke off"),
                vec![StoredOp::Stamp {
                    model: erase_hash,
                    origin: f.lo.to_array(),
                    turns: 0,
                    mirror: false,
                    carve_air: true,
                }],
                1,
            )?;
            out.push(DetachedPiece {
                piece: piece_of(&f),
                model: body_hash,
                origin: f.lo.to_array(),
                size: size.to_array(),
            });
        }
        Ok(out)
    }

    fn search(&self, q: &PieceSearch) -> ApiResult<Vec<Found>> {
        let w = self.world()?;
        let (min, max) = (DVec3::from_array(q.min), DVec3::from_array(q.max));
        if !min.is_finite() || !max.is_finite() || min.cmpgt(max).any() {
            return Err(ApiError::invalid("min", "min and max must be finite with min <= max"));
        }
        let cap = q.max_piece_voxels.unwrap_or(DEFAULT_MAX_PIECE).clamp(1, 1 << 22);
        let mut margin = q.margin_m.unwrap_or(DEFAULT_MARGIN_M).clamp(0.25, 16.0);
        let edit_lo = (min / VOXEL).floor().as_ivec3() - IVec3::ONE;
        let edit_hi = (max / VOXEL).ceil().as_ivec3() + IVec3::ONE;
        // Shrink the margin until the region fits.
        let (lo, hi) = loop {
            let m = (margin / VOXEL).ceil() as i32;
            let (lo, hi) = (edit_lo - IVec3::splat(m), edit_hi + IVec3::splat(m));
            let s = (hi - lo + IVec3::ONE).as_i64vec3();
            if s.x * s.y * s.z <= MAX_REGION_VOXELS || margin <= 0.25 {
                break (lo, hi);
            }
            margin *= 0.75;
        };
        let size = hi - lo + IVec3::ONE;
        if (size.x as i64) * (size.y as i64) * (size.z as i64) > MAX_REGION_VOXELS * 2 {
            return Err(ApiError::invalid("max", "the changed box is too large to check for loose pieces"));
        }
        let mut sampler = Sampler::new(w.source.clone(), 0);
        // Liquids hold nothing up and never break off: they count as air.
        let liquids = self.liquids();
        let index = |v: IVec3| -> Option<usize> {
            let l = v - lo;
            (l.cmpge(IVec3::ZERO).all() && l.cmplt(size).all()).then(|| (l.x + size.x * (l.y + size.y * l.z)) as usize)
        };
        // 0 unknown, 1 held up, 2 loose (taken), 3 in the current search,
        // 4 air.
        let mut state = vec![0u8; (size.x * size.y * size.z) as usize];
        let mut out = Vec::new();
        // Down first: ground is usually below, so held-up searches end fast.
        const DIRS: [IVec3; 6] = [IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y];
        for z in edit_lo.z..=edit_hi.z {
            for y in edit_lo.y..=edit_hi.y {
                for x in edit_lo.x..=edit_hi.x {
                    let seed = IVec3::new(x, y, z);
                    let Some(si) = index(seed) else { continue };
                    if state[si] != 0 {
                        continue;
                    }
                    let m = sampler.voxel(seed);
                    if !liquids.solid(m) {
                        state[si] = 4;
                        continue;
                    }
                    let mut stack = vec![seed];
                    let mut comp: Vec<(IVec3, u16)> = vec![(seed, m)];
                    state[si] = 3;
                    let mut held = false;
                    while let Some(v) = stack.pop() {
                        for d in DIRS {
                            let n = v + d;
                            let Some(ni) = index(n) else {
                                held = true;
                                break;
                            };
                            match state[ni] {
                                1 => {
                                    held = true;
                                    break;
                                }
                                2..=4 => continue,
                                _ => {}
                            }
                            let nm = sampler.voxel(n);
                            if !liquids.solid(nm) {
                                state[ni] = 4;
                                continue;
                            }
                            state[ni] = 3;
                            comp.push((n, nm));
                            stack.push(n);
                        }
                        if held || comp.len() > cap {
                            held = true;
                            break;
                        }
                    }
                    let mark = if held { 1 } else { 2 };
                    for (v, _) in &comp {
                        state[index(*v).unwrap()] = mark;
                    }
                    if !held {
                        let (mut a, mut b) = (comp[0].0, comp[0].0);
                        for (v, _) in &comp {
                            a = a.min(*v);
                            b = b.max(*v);
                        }
                        out.push(Found {
                            voxels: comp,
                            lo: a,
                            hi: b,
                        });
                        if out.len() >= MAX_PIECES {
                            return Ok(out);
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

fn piece_of(f: &Found) -> Piece {
    let mut sum = DVec3::ZERO;
    let mut counts: HashMap<u16, usize> = HashMap::new();
    for (v, m) in &f.voxels {
        sum += v.as_dvec3();
        *counts.entry(*m).or_default() += 1;
    }
    let n = f.voxels.len().max(1) as f64;
    let material = counts.into_iter().max_by_key(|(m, c)| (*c, u16::MAX - m)).map_or(0, |x| x.0);
    Piece {
        voxels: f.voxels.len(),
        min: (f.lo.as_dvec3() * VOXEL).to_array(),
        max: ((f.hi + IVec3::ONE).as_dvec3() * VOXEL).to_array(),
        centroid: ((sum / n + DVec3::splat(0.5)) * VOXEL).to_array(),
        material,
    }
}
