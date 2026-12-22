//! Destruction support: find pieces of the world that an edit cut loose
//! (no longer connected to the rest of the world), and lift them out as
//! models so the game can drop them as rigid bodies.
//!
//! The search only looks a margin around the edit. A piece that reaches the
//! edge of that region, or is bigger than the size cap, counts as held up,
//! which keeps each check bounded at 6.25 cm voxels. A piece that only
//! leaves through the top (a tall tree cut near its foot) is searched once
//! more in a taller region.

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
/// Default largest piece that can come loose, voxels: 524288 voxels of
/// 6.25 cm, which is 128 cubic metres (a 5 m cube).
pub const DEFAULT_MAX_PIECE: usize = 8192 * 64;
/// Largest piece size a game may allow, voxels (1024 cubic metres).
pub const MAX_PIECE_LIMIT: usize = 1 << 22;
/// How much higher the search looks when a piece leaves only through the top
/// of the searched area, metres.
pub const TALL_REACH_M: f64 = 32.0;
/// Voxels in one cubic metre.
pub const VOXELS_PER_M3: f64 = 4096.0;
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

struct Found {
    voxels: Vec<(IVec3, u16)>,
    lo: IVec3,
    hi: IVec3,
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

impl Session {
    /// Pieces near a change that nothing holds up (a query: changes nothing).
    pub fn find_pieces(&self, q: &PieceSearch) -> ApiResult<Vec<Piece>> {
        Ok(self.search(q)?.0.iter().map(piece_of).collect())
    }

    /// Lift loose pieces near a change out of the world (one journal entry
    /// by "physics" each) and return them as models.
    pub fn detach_pieces(&mut self, q: &PieceSearch) -> ApiResult<Vec<DetachedPiece>> {
        Ok(self.detach_pieces_report(q)?.pieces)
    }

    /// [`Self::detach_pieces`], also naming pieces that may hang in the
    /// air but are over the size limit, so stay where they are.
    pub fn detach_pieces_report(&mut self, q: &PieceSearch) -> ApiResult<Detached> {
        let (found, too_big) = self.search(q)?;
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
        let too_big = too_big
            .into_iter()
            .map(|(lo, hi)| TooBig {
                min: (lo.as_dvec3() * VOXEL).to_array(),
                max: ((hi + IVec3::ONE).as_dvec3() * VOXEL).to_array(),
                limit_voxels: piece_cap(q),
            })
            .collect();
        Ok(Detached { pieces: out, too_big })
    }

    /// Loose pieces near a change, and the places where a piece went over
    /// the size limit (its box so far).
    #[allow(clippy::type_complexity)]
    fn search(&self, q: &PieceSearch) -> ApiResult<(Vec<Found>, Vec<(IVec3, IVec3)>)> {
        let (found, too_big, tall) = self.search_reach(q, 0.0)?;
        if tall && q.margin_m.is_none() {
            let (found, too_big, _) = self.search_reach(q, TALL_REACH_M)?;
            return Ok((found, too_big));
        }
        Ok((found, too_big))
    }

    /// One search with the region raised by `up` metres. The last value says
    /// that some piece left the region through its top and nowhere else.
    #[allow(clippy::type_complexity)]
    fn search_reach(&self, q: &PieceSearch, up: f64) -> ApiResult<(Vec<Found>, Vec<(IVec3, IVec3)>, bool)> {
        let w = self.world()?;
        let (min, max) = (DVec3::from_array(q.min), DVec3::from_array(q.max));
        if !min.is_finite() || !max.is_finite() || min.cmpgt(max).any() {
            return Err(ApiError::invalid("min", "min and max must be finite with min <= max"));
        }
        let cap = piece_cap(q);
        // By default the search reaches as far as a cube of the size limit,
        // so a piece up to the limit fits in it.
        let fits = (cap as f64 / VOXELS_PER_M3).cbrt();
        let mut margin = q.margin_m.unwrap_or(DEFAULT_MARGIN_M.max(fits)).clamp(0.25, 16.0);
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
        let hi = hi + IVec3::Y * (up / VOXEL).ceil() as i32;
        let size = hi - lo + IVec3::ONE;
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
        let mut too_big = Vec::new();
        let mut tall = false;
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
                    let mut over = false;
                    let mut leaves_top = false;
                    while let Some(v) = stack.pop() {
                        for d in DIRS {
                            let n = v + d;
                            let Some(ni) = index(n) else {
                                if n.y > hi.y {
                                    leaves_top = true;
                                    continue;
                                }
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
                        if held {
                            break;
                        }
                        if comp.len() > cap {
                            held = true;
                            over = true;
                            break;
                        }
                    }
                    if leaves_top && !held {
                        tall = true;
                        held = true;
                    }
                    if over && too_big.len() < MAX_PIECES {
                        let (mut a, mut b) = (comp[0].0, comp[0].0);
                        for (v, _) in &comp {
                            a = a.min(*v);
                            b = b.max(*v);
                        }
                        too_big.push((a, b));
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
                            return Ok((out, too_big, tall));
                        }
                    }
                }
            }
        }
        Ok((out, too_big, tall))
    }
}

fn piece_cap(q: &PieceSearch) -> usize {
    q.max_piece_voxels.unwrap_or(DEFAULT_MAX_PIECE).clamp(1, MAX_PIECE_LIMIT)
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
