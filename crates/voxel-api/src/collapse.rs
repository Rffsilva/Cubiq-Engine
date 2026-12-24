//! Buildings that come down (`game.collapse`).
//!
//! What stands in a box is taken out of the world in one change, which also
//! leaves the rubble. The falling pieces and the dust are for the eye only:
//! where each is follows from the building's voxels, a [`Collapse`] and the
//! time alone, so a server sends one entity per building and simulates
//! nothing, and every viewer draws as many pieces as it can see from where
//! it is. A street that falls costs the game little more than its holes.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use glam::{DQuat, DVec3, IVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::materials::Liquids;
use voxel_gen::{ChunkSource, MODEL_KEEP, Region, VoxelBox, VoxelModel};
pub use voxel_sim::Collapse;
use voxel_sim::body::BODY_GRAVITY;

use super::Session;
use super::breaking::{Strengths, USUAL_POWER};
use crate::error::{ApiError, ApiResult};
use crate::limits::VOXEL;
use crate::models::Prepared;
use crate::ops::{ShapeSpec, StoredOp};

/// Largest box one collapse may take, voxels: 16,384 cubic metres, a tower
/// of 20 x 20 m and 40 m.
pub const MAX_VOXELS: i64 = 1 << 26;
/// Larger buildings are kept as several models, at most this many voxels
/// each.
const PART_VOXELS: i64 = 1 << 23;
/// Pieces seen from near when a game does not say.
pub const USUAL_PIECES: u16 = 24;
pub const MAX_PIECES: u16 = 64;
/// Share of the building that stays as rubble when a game does not say.
pub const USUAL_RUBBLE: f64 = 0.35;
/// Author of the journal entries.
const AUTHOR: &str = "physics";

fn usual_power() -> f64 {
    USUAL_POWER
}
fn usual_rubble() -> f64 {
    USUAL_RUBBLE
}

/// A building to take down.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CollapseSpec {
    /// The box of the building, metres: `min` y is the ground it stands on.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// Materials stronger than this stay standing (default 10, that of
    /// explosions), and so do kept places.
    #[serde(default = "usual_power")]
    pub power: f64,
    /// Share of the building that stays as a heap of rubble, 0 to 1.
    #[serde(default = "usual_rubble")]
    pub rubble: f64,
}

/// What a collapse takes and leaves.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Taken {
    /// Voxels that come down, by material.
    pub falls: BTreeMap<String, usize>,
    /// Voxels that stay: too strong, or in a kept place.
    pub held: BTreeMap<String, usize>,
    /// How high the rubble lies in the middle, metres.
    pub rubble_m: f64,
    /// Seconds from the moment it gives way until it lies on the ground.
    pub seconds: f64,
}

/// A building worked out apart from the game (see [`CollapseJob::run`]).
pub struct Plan {
    parts: Vec<Part>,
    /// Voxels that come down and that stay, by material.
    falls: BTreeMap<u16, usize>,
    held: BTreeMap<u16, usize>,
    rubble_m: f64,
    /// Its size, metres.
    whole: DVec3,
    /// Boxes (metres) beside it that it held on to: a bridge, the next
    /// house. What is there may fall too.
    touched: Vec<(DVec3, DVec3)>,
    /// The box (metres) to empty before the parts' stamps, when nothing in
    /// it stays. Seen from afar the world is made of larger voxels, for
    /// which a box takes away all that boxes built, and a stamp may not.
    clear: Option<(DVec3, DVec3)>,
}

impl Plan {
    /// Nothing comes down.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

/// One model's worth of a building.
struct Part {
    /// World voxel of its lowest corner.
    origin: IVec3,
    /// The hole with the rubble in it.
    stamp: Prepared,
    body: Prepared,
}

impl Part {
    /// Bottom centre, metres: where its entity stands.
    fn foot(&self) -> DVec3 {
        let s = self.body.model().size().as_dvec3();
        (self.origin.as_dvec3() + DVec3::new(s.x * 0.5, 0.0, s.z * 0.5)) * VOXEL
    }

    fn size(&self) -> DVec3 {
        self.body.model().size().as_dvec3() * VOXEL
    }
}

/// Everything needed to work out a collapse on another thread.
pub struct CollapseJob {
    source: Arc<dyn ChunkSource>,
    liquids: Liquids,
    strengths: Strengths,
    /// The box, voxels: first and one past the last.
    lo: IVec3,
    hi: IVec3,
    power: f64,
    rubble: f64,
    seed: u32,
    models: Option<PathBuf>,
}

/// A stable mix of two numbers.
fn mix(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// 0 to 1, for number `k` of thing `i`.
fn dice(seed: u32, i: usize, k: u32) -> f64 {
    mix(mix(seed, i as u32), k) as f64 / u32::MAX as f64
}

fn at(size: IVec3, v: IVec3) -> usize {
    v.x as usize + size.x as usize * (v.y as usize + size.y as usize * v.z as usize)
}

/// A slab lying in the rubble.
struct Slab {
    centre: DVec3,
    half: DVec3,
    turn: DQuat,
    material: u16,
}

impl CollapseJob {
    /// Read the building, and work out the hole, the rubble and the models
    /// its pieces are cut from.
    pub fn run(&self) -> ApiResult<Plan> {
        // One voxel more all around: rubble lies where there is ground, and
        // what the building touches may lose its hold.
        let base = self.lo - IVec3::ONE;
        let size = self.hi - base + IVec3::ONE;
        let mut all = vec![0u16; (size.x as usize) * (size.y as usize) * (size.z as usize)];
        self.read(base, size, &mut all);
        let (mut falls, mut held) = (BTreeMap::<u16, usize>::new(), BTreeMap::<u16, usize>::new());
        let keeps = !self.strengths.keep.is_empty();
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        // Out of the building: what stays, and liquids.
        let mut samples = Vec::new();
        let mut liquid = false;
        let mut ground = vec![false; (size.x * size.z) as usize];
        let mut stays = vec![false; (size.x * size.z) as usize];
        for z in 1..size.z - 1 {
            for x in 1..size.x - 1 {
                let m = all[at(size, IVec3::new(x, 0, z))];
                ground[(x + size.x * z) as usize] = self.liquids.solid(m);
            }
            for y in 1..size.y - 1 {
                let start = at(size, IVec3::new(0, y, z));
                let row = &mut all[start..start + size.x as usize - 1];
                if row.iter().all(|m| *m == 0) {
                    continue;
                }
                for (x, m) in row.iter_mut().enumerate().skip(1) {
                    if *m == 0 {
                        continue;
                    }
                    if !self.liquids.solid(*m) {
                        *m = MODEL_KEEP;
                        liquid = true;
                        continue;
                    }
                    let v = IVec3::new(x as i32, y, z);
                    if self.strengths.of(*m) > self.power
                        || keeps && self.strengths.kept(((base + v).as_dvec3() + DVec3::splat(0.5)) * VOXEL).is_some()
                    {
                        *held.entry(*m).or_default() += 1;
                        *m = MODEL_KEEP;
                        stays[(v.x + size.x * z) as usize] = true;
                        continue;
                    }
                    let n = falls.entry(*m).or_default();
                    *n += 1;
                    if n.is_multiple_of(61) || *n == 1 {
                        samples.push(*m);
                    }
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
        let mut plan = Plan {
            parts: Vec::new(),
            falls,
            held,
            rubble_m: 0.0,
            whole: DVec3::ZERO,
            touched: Vec::new(),
            clear: None,
        };
        if lo.x > hi.x {
            return Ok(plan);
        }
        plan.touched = self.touched(base, size, &all);
        // The box of what falls, from the ground up.
        lo.y = 1;
        let whole = hi - lo + IVec3::ONE;
        if plan.held.is_empty() && !liquid {
            // Not down to the ground, which is not to be harmed.
            let from = lo + IVec3::Y * (whole.y / 10).min(8);
            let m = |v: IVec3| (base + v).as_dvec3() * VOXEL;
            plan.clear = Some((m(from), m(hi + IVec3::ONE)));
        }
        plan.whole = whole.as_dvec3() * VOXEL;
        let heap = self.heap(&samples, plan.falls.values().sum(), whole);
        plan.rubble_m = heap.top as f64 * VOXEL;
        for (from, n) in split(whole) {
            let from = lo + from;
            let count = (n.x as usize) * (n.y as usize) * (n.z as usize);
            let mut stamp = vec![MODEL_KEEP; count];
            let mut body = vec![0u16; count];
            let mut any = false;
            let mut i = 0;
            for z in 0..n.z {
                for y in 0..n.y {
                    let v = from + IVec3::new(0, y, z);
                    let row = at(size, v);
                    let low = v.y - 1 < heap.size.y;
                    for x in 0..n.x {
                        let m = all[row + x as usize];
                        if m != MODEL_KEEP {
                            body[i] = m;
                            stamp[i] = 0;
                            any |= m != 0;
                        }
                        let column = (v.x + x + size.x * v.z) as usize;
                        if low && m != MODEL_KEEP && ground[column] && !stays[column] {
                            let r = heap.voxels[at(heap.size, IVec3::new(v.x + x - lo.x, v.y - 1, v.z - lo.z))];
                            if r != 0 {
                                stamp[i] = r;
                            }
                        }
                        i += 1;
                    }
                }
            }
            if !any {
                continue;
            }
            let bad = || ApiError::internal("a part of the building is too large");
            let (stamp, body) = std::thread::scope(|s| {
                let stamp = s.spawn(|| Prepared::from_voxels(n, stamp));
                let body = Prepared::from_voxels(n, body);
                (stamp.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), body)
            });
            let part = Part {
                origin: base + from,
                stamp: stamp.ok_or_else(bad)?,
                body: body.ok_or_else(bad)?,
            };
            // Best effort: what is missing is written when it is used.
            if let Some(dir) = &self.models {
                let _ = part.stamp.write_to(dir);
                let _ = part.body.write_to(dir);
            }
            plan.parts.push(part);
        }
        Ok(plan)
    }

    /// Where something solid outside the box, at a side or on top, touches
    /// what falls: a box for each face. `all` has one voxel more all
    /// around.
    fn touched(&self, base: IVec3, size: IVec3, all: &[u16]) -> Vec<(DVec3, DVec3)> {
        let falls = |m: u16| m != 0 && m != MODEL_KEEP;
        let last = size - IVec3::ONE;
        let faces = [
            (0, 0, IVec3::X),
            (0, last.x, IVec3::NEG_X),
            (2, 0, IVec3::Z),
            (2, last.z, IVec3::NEG_Z),
            (1, last.y, IVec3::NEG_Y),
        ];
        let mut out = Vec::new();
        for (axis, layer, inward) in faces {
            let (a, b) = [(1, 2), (0, 2), (0, 1)][axis];
            let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
            for i in 1..last[a] {
                for j in 1..last[b] {
                    let mut v = IVec3::ZERO;
                    (v[axis], v[a], v[b]) = (layer, i, j);
                    let m = all[at(size, v)];
                    if m != 0 && self.liquids.solid(m) && falls(all[at(size, v + inward)]) {
                        (lo, hi) = (lo.min(v), hi.max(v));
                    }
                }
            }
            if lo.x <= hi.x {
                let m = |v: IVec3| (base + v).as_dvec3() * VOXEL;
                out.push((m(lo), m(hi + IVec3::ONE)));
            }
        }
        out
    }

    /// The materials of a box of the world, x fastest.
    fn read(&self, base: IVec3, size: IVec3, out: &mut [u16]) {
        let (b0, b1): (IVec3, IVec3) = (base >> 3, (base + size - IVec3::ONE) >> 3);
        let mut brick = [0u16; 512];
        let mut known = voxel_core::hash::IntMap::<IVec3, Region>::default();
        for z in b0.z..=b1.z {
            for y in b0.y..=b1.y {
                for x in b0.x..=b1.x {
                    let b = IVec3::new(x, y, z);
                    let sector = b >> 3;
                    let whole = *known.entry(sector).or_insert_with(|| {
                        self.source.classify_box(
                            0,
                            VoxelBox {
                                min: sector * 64,
                                size: 64,
                            },
                        )
                    });
                    match whole {
                        Region::Empty => continue,
                        Region::Solid(m) => brick.fill(m),
                        Region::Mixed => self.source.sample_brick(0, b * 8, &mut brick),
                    }
                    let lo = (b * 8).max(base);
                    let hi = (b * 8 + 8).min(base + size);
                    for vz in lo.z..hi.z {
                        for vy in lo.y..hi.y {
                            let l = IVec3::new(lo.x, vy, vz) - b * 8;
                            let from = (l.x + 8 * l.y + 64 * l.z) as usize;
                            let to = at(size, IVec3::new(lo.x, vy, vz) - base);
                            let n = (hi.x - lo.x) as usize;
                            out[to..to + n].copy_from_slice(&brick[from..from + n]);
                        }
                    }
                }
            }
        }
    }

    /// The rubble: a heap of lumps, highest in the middle, with slabs of
    /// wall and floor in it.
    fn heap(&self, samples: &[u16], solid: usize, whole: IVec3) -> Heap {
        let area = whole.x as f64 * whole.z as f64;
        let mean = (solid as f64 * self.rubble / area).min(whole.y as f64 * 0.35);
        if mean < 0.5 || samples.is_empty() {
            return Heap {
                size: IVec3::ZERO,
                voxels: Vec::new(),
                top: 0,
            };
        }
        // The middle of the heap is about 1.4 times as high as it is on
        // average; slabs stick out of it.
        let top = (mean * 1.4).ceil();
        let size = IVec3::new(whole.x, ((top + 0.7 / VOXEL) as i32).min(whole.y), whole.z);
        let mut voxels = vec![0u16; (size.x * size.y * size.z) as usize];
        let pick = |h: u32| samples[h as usize % samples.len()];
        let lump = |v: IVec3| mix(mix(self.seed ^ v.x as u32, v.y as u32), v.z as u32);
        let high = |x: f64, z: f64| {
            // Highest in the middle, with round corners and a ragged rim.
            let side = |v: f64, n: i32| (v / n as f64 * 2.0 - 1.0).abs().powi(3);
            let rim = smooth_noise(self.seed ^ 3, x / 6.0, z / 6.0) * 0.4 - 0.1;
            let shape = 1.7 * (1.0 - side(x, whole.x) - side(z, whole.z) - rim).max(0.0);
            let bumps = smooth_noise(self.seed, x / 9.0, z / 9.0) * 0.5 + smooth_noise(self.seed ^ 7, x / 3.5, z / 3.5) * 0.5;
            mean * shape * (0.55 + 0.9 * bumps)
        };
        for z in 0..size.z {
            for x in 0..size.x {
                let h = (high(x as f64, z as f64).round() as i32).min(size.y);
                for y in 0..h {
                    // Uneven lumps, each of one material.
                    let v = IVec3::new(x + (lump(IVec3::new(0, y / 2, z / 3)) & 1) as i32, y, z);
                    voxels[at(size, IVec3::new(x, y, z))] = pick(lump(IVec3::new(v.x / 7, v.y / 3, v.z / 5)));
                }
            }
        }
        let m = 1.0 / VOXEL;
        let slabs = ((area * VOXEL * VOXEL / 2.5) as usize).clamp(3, 120);
        for i in 0..slabs {
            let r = |k: u32| dice(self.seed ^ 0x51ab, i, k);
            let (x, z) = (r(0) * whole.x as f64, r(1) * whole.z as f64);
            let slab = Slab {
                centre: DVec3::new(x, high(x, z) * (0.6 + 0.5 * r(2)), z),
                half: DVec3::new(0.3 + 0.55 * r(3), 0.06 + 0.07 * r(4), 0.2 + 0.4 * r(5)) * m,
                turn: DQuat::from_rotation_y(r(6) * std::f64::consts::TAU) * DQuat::from_rotation_z((r(7) - 0.5) * 1.3),
                material: pick(mix(self.seed, i as u32)),
            };
            lay(&slab, size, &mut voxels);
        }
        Heap {
            size,
            voxels,
            top: top as i32,
        }
    }
}

struct Heap {
    size: IVec3,
    voxels: Vec<u16>,
    /// Height of its middle, voxels.
    top: i32,
}

fn lay(s: &Slab, size: IVec3, voxels: &mut [u16]) {
    let reach = s.half.length();
    let lo = (s.centre - reach).floor().as_ivec3().max(IVec3::ZERO);
    let hi = (s.centre + reach).ceil().as_ivec3().min(size);
    let back = s.turn.inverse();
    for z in lo.z..hi.z {
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let v = IVec3::new(x, y, z);
                let l = back * (v.as_dvec3() + DVec3::splat(0.5) - s.centre);
                if l.abs().cmple(s.half).all() {
                    voxels[at(size, v)] = s.material;
                }
            }
        }
    }
}

/// 0 to 1, much alike for places near each other.
fn smooth_noise(seed: u32, x: f64, z: f64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let at = |i: f64, j: f64| mix(mix(seed, (x0 + i) as i32 as u32), (z0 + j) as i32 as u32) as f64 / u32::MAX as f64;
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(x - x0), ease(z - z0));
    let a = at(0.0, 0.0) * (1.0 - u) + at(1.0, 0.0) * u;
    let b = at(0.0, 1.0) * (1.0 - u) + at(1.0, 1.0) * u;
    a * (1.0 - v) + b * v
}

/// A box in boxes of at most [`PART_VOXELS`]: corners and sizes.
fn split(size: IVec3) -> Vec<(IVec3, IVec3)> {
    let mut out = vec![(IVec3::ZERO, size)];
    let mut i = 0;
    while i < out.len() {
        let (lo, n) = out[i];
        let s = n.as_i64vec3();
        if s.x * s.y * s.z <= PART_VOXELS && n.max_element() <= voxel_gen::MAX_MODEL_EDGE {
            i += 1;
            continue;
        }
        let long = (0..3).max_by_key(|a| n[*a]).unwrap_or(1);
        // On a line of blocks, so both halves pack well.
        let half = ((n[long] / 2 + 7) & !7).min(n[long] - 1);
        let (mut a, mut b, mut c) = (n, n, lo);
        a[long] = half;
        b[long] = n[long] - half;
        c[long] += half;
        out[i] = (lo, a);
        out.push((c, b));
    }
    out
}

impl Session {
    /// A collapse to work out on another thread; it sees the world as it is
    /// now.
    pub fn collapse_job(&self, spec: &CollapseSpec, strengths: &Strengths, seed: u32) -> ApiResult<CollapseJob> {
        let w = self.world()?;
        let (min, max) = (DVec3::from_array(spec.min), DVec3::from_array(spec.max));
        for (name, v) in [("min", min), ("max", max)] {
            if !v.is_finite() || v.abs().max_element() > crate::limits::MAX_COORD {
                return Err(ApiError::invalid(name, "must be three numbers inside the world"));
            }
        }
        let (lo, hi) = ((min / VOXEL).round().as_ivec3(), (max / VOXEL).round().as_ivec3());
        if lo.cmpge(hi).any() {
            return Err(ApiError::invalid("max", "min must be below max on every axis"));
        }
        let s = (hi - lo).as_i64vec3();
        if s.x.saturating_mul(s.y).saturating_mul(s.z) > MAX_VOXELS {
            return Err(ApiError::invalid(
                "max",
                format!(
                    "the box is larger than {} cubic metres",
                    MAX_VOXELS as f64 / super::destruction::VOXELS_PER_M3
                ),
            )
            .with_hint("take a large building down in several boxes, each from the ground up"));
        }
        if !(0.0..=1.0).contains(&spec.rubble) {
            return Err(ApiError::invalid("rubble", "must be from 0 to 1"));
        }
        if spec.power.is_nan() || spec.power < 0.0 {
            return Err(ApiError::invalid("power", "must be a number, 0 or more"));
        }
        let near = w
            .edits
            .near((lo - IVec3::splat(8)).as_dvec3() * VOXEL, (hi + IVec3::splat(8)).as_dvec3() * VOXEL);
        Ok(CollapseJob {
            source: w.generator.source(w.config.seed, Arc::new(near)),
            liquids: self.liquids(),
            strengths: strengths.clone(),
            lo,
            hi,
            power: spec.power,
            rubble: spec.rubble,
            seed,
            models: self.models.dir(),
        })
    }

    /// What a collapse would do (a query: changes nothing).
    pub fn collapse_preview(&self, spec: &CollapseSpec) -> ApiResult<Taken> {
        let plan = self.collapse_job(spec, &self.strengths(&self.breaking()?)?, 0)?.run()?;
        Ok(self.collapse_taken(&plan))
    }

    /// A plan's facts, in the project's names.
    pub fn collapse_taken(&self, plan: &Plan) -> Taken {
        let names = |m: &BTreeMap<u16, usize>| m.iter().map(|(m, n)| (self.materials().label(*m), *n)).collect();
        Taken {
            falls: names(&plan.falls),
            held: names(&plan.held),
            rubble_m: plan.rubble_m,
            seconds: down_after(plan.whole.y),
        }
    }

    /// Keep the models of a building, for [`Self::collapse_lower`] and for
    /// who draws it.
    pub fn collapse_tell(&self, plan: Plan) -> ApiResult<Told> {
        let keep = |part: Part| {
            let (foot, size) = (part.foot(), part.size());
            Ok(ToldPart {
                foot,
                size,
                model: self.models.put_prepared(part.body)?.0,
                stamp: self.models.put_prepared(part.stamp)?.0,
                origin: part.origin.to_array(),
            })
        };
        Ok(Told {
            parts: plan.parts.into_iter().map(keep).collect::<ApiResult<_>>()?,
            whole: plan.whole,
            rubble_m: plan.rubble_m,
            touched: plan.touched,
            clear: plan.clear,
        })
    }

    /// Take a building out of the world and lay its rubble (one journal
    /// entry by "physics").
    pub fn collapse_lower(&mut self, b: &Told) -> ApiResult<()> {
        let clear = b.clear.map(|(min, max)| StoredOp::Carve {
            shape: ShapeSpec::Box {
                min: min.to_array(),
                max: max.to_array(),
            },
        });
        let stamps = b.parts.iter().map(|p| StoredOp::Stamp {
            model: p.stamp.clone(),
            origin: p.origin,
            turns: 0,
            mirror: false,
            carve_air: true,
        });
        let ops = clear.into_iter().chain(stamps).collect();
        self.commit_stored(AUTHOR, Some("building came down"), ops, 1)?;
        Ok(())
    }
}

/// A building whose models are kept, still standing.
pub struct Told {
    pub parts: Vec<ToldPart>,
    /// Its size, metres.
    pub whole: DVec3,
    pub rubble_m: f64,
    /// See [`Plan::touched`].
    pub touched: Vec<(DVec3, DVec3)>,
    clear: Option<(DVec3, DVec3)>,
}

pub struct ToldPart {
    /// Bottom centre and size, metres.
    pub foot: DVec3,
    pub size: DVec3,
    /// The model its pieces are cut from, by content hash.
    pub model: String,
    /// The hole with the rubble in it.
    stamp: String,
    origin: [i32; 3],
}

// ------------------------------------------------------- pieces and dust

/// How finely a viewer shows a collapse: 0 from near, 1 and 2 from further
/// away, with fewer pieces of bigger voxels.
pub type Detail = u8;

/// The detail that is enough for a building of this size (metres, its
/// longest side) this far away.
pub fn detail_at(distance: f64, size: f64) -> Detail {
    match distance / size.max(1.0) {
        d if d < 5.0 => 0,
        d if d < 12.0 => 1,
        _ => 2,
    }
}

/// One falling piece of a building.
pub struct Chunk {
    pub size: IVec3,
    /// Materials, x fastest; 0: air.
    pub voxels: Vec<u16>,
    /// Metres per voxel.
    pub voxel: f64,
    /// Its middle, metres from the bottom centre of the model.
    pub middle: DVec3,
}

/// The same model with voxels twice as big. Where half of the eight are
/// filled or more, so thin walls stay.
fn halve(size: IVec3, voxels: &[u16]) -> (IVec3, Vec<u16>) {
    let half = (size + 1) / 2;
    let mut out = vec![0u16; (half.x * half.y * half.z) as usize];
    for z in 0..half.z {
        for y in 0..half.y {
            for x in 0..half.x {
                let (mut n, mut last) = (0, 0);
                for k in 0..8 {
                    let v = IVec3::new(x, y, z) * 2 + IVec3::new(k & 1, k >> 1 & 1, k >> 2 & 1);
                    if v.cmplt(size).all() {
                        let m = voxels[at(size, v)];
                        if m != 0 {
                            (n, last) = (n + 1, m);
                        }
                    }
                }
                if n >= 4 {
                    out[at(half, IVec3::new(x, y, z))] = last;
                }
            }
        }
    }
    (half, out)
}

/// The pieces a building's model falls into. Takes tens of milliseconds for
/// a house: do it on another thread.
pub fn chunks(model: &VoxelModel, c: &Collapse, detail: Detail) -> Vec<Chunk> {
    let (mut size, mut voxel) = (model.size(), VOXEL);
    let mut voxels = model.voxels();
    for _ in 0..detail {
        let (s, v) = halve(size, &voxels);
        (size, voxel, voxels) = (s, voxel * 2.0, v.into());
    }
    let whole = DVec3::from_array(c.whole);
    let share = (model.size().as_dvec3() * VOXEL).element_product() / whole.element_product().max(1e-9);
    let want = (c.pieces.clamp(1, MAX_PIECES) as f64 * share.clamp(0.1, 1.0) / [1.0, 2.0, 4.0][detail.min(2) as usize]).ceil();
    // Seeds in solid voxels, even over the building.
    let blocks = (size + 7) / 8;
    let mut full: Vec<(IVec3, u32)> = Vec::new();
    for z in 0..blocks.z {
        for y in 0..blocks.y {
            for x in 0..blocks.x {
                let lo = IVec3::new(x, y, z) * 8;
                let hi = (lo + 8).min(size);
                let n: usize = (lo.z..hi.z)
                    .flat_map(|z| (lo.y..hi.y).map(move |y| (y, z)))
                    .map(|(y, z)| {
                        let r = at(size, IVec3::new(lo.x, y, z));
                        voxels[r..r + (hi.x - lo.x) as usize].iter().filter(|m| **m != 0).count()
                    })
                    .sum();
                if n > 0 {
                    full.push((lo, n as u32));
                }
            }
        }
    }
    if full.is_empty() {
        return Vec::new();
    }
    let mut seeds: Vec<Vec3> = Vec::new();
    for i in 0..want as usize {
        // The one of a few that is furthest from the others.
        let best = (0..6u32)
            .map(|k| {
                let (b, _) = full[mix(mix(c.seed, i as u32), k) as usize % full.len()];
                let r = |j: u32| dice(c.seed ^ 0x33, i, k * 4 + j) as f32 * 8.0;
                b.as_vec3() + Vec3::new(r(0), r(1), r(2))
            })
            .map(|p| (seeds.iter().map(|s| s.distance_squared(p)).fold(f32::MAX, f32::min), p))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, p)) = best
            && d > 4.0
        {
            seeds.push(p);
        }
    }
    // Which piece each voxel is in. A block asks only the seeds that can be
    // nearest to something in it.
    let mut label = vec![u8::MAX; voxels.len()];
    let mut boxes = vec![(IVec3::MAX, IVec3::MIN); seeds.len()];
    let mut near: Vec<usize> = Vec::new();
    for (lo, _) in &full {
        let mid = lo.as_vec3() + Vec3::splat(4.0);
        let first = seeds.iter().map(|s| s.distance(mid)).fold(f32::MAX, f32::min);
        near.clear();
        near.extend((0..seeds.len()).filter(|i| seeds[*i].distance(mid) <= first + 14.0));
        let hi = (*lo + 8).min(size);
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                let row = at(size, IVec3::new(0, y, z));
                for x in lo.x..hi.x {
                    if voxels[row + x as usize] == 0 {
                        continue;
                    }
                    let p = IVec3::new(x, y, z).as_vec3() + Vec3::splat(0.5);
                    let mut best = (0, f32::MAX);
                    for &i in &near {
                        let d = seeds[i].distance_squared(p);
                        if d < best.1 {
                            best = (i, d);
                        }
                    }
                    label[row + x as usize] = best.0 as u8;
                    let b = &mut boxes[best.0];
                    *b = (b.0.min(IVec3::new(x, y, z)), b.1.max(IVec3::new(x, y, z)));
                }
            }
        }
    }
    let foot = DVec3::new(size.x as f64 * 0.5, 0.0, size.z as f64 * 0.5);
    boxes
        .iter()
        .enumerate()
        .filter(|(_, b)| b.0.x <= b.1.x)
        .map(|(i, (lo, hi))| {
            let n = *hi - *lo + IVec3::ONE;
            let mut out = Vec::with_capacity((n.x * n.y * n.z) as usize);
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    let r = at(size, IVec3::new(lo.x, y, z));
                    out.extend((r..r + n.x as usize).map(|k| if label[k] == i as u8 { voxels[k] } else { 0 }));
                }
            }
            Chunk {
                size: n,
                voxels: out,
                voxel,
                middle: (lo.as_dvec3() + n.as_dvec3() * 0.5 - foot) * voxel,
            }
        })
        .collect()
}

/// Seconds after giving way until a building this high lies on the ground.
pub fn down_after(height: f64) -> f64 {
    0.4 + (2.0 * height.max(0.0) / BODY_GRAVITY).sqrt()
}

/// Seconds after giving way until nothing moves any more: the pieces have
/// sunk into the rubble and the dust has settled.
pub fn over_after(height: f64) -> f64 {
    down_after(height) + 3.2
}

/// Seconds a piece takes to sink into the rubble.
const SINK: f64 = 1.1;

/// Where piece `i` is `t` seconds after the building gave way: its middle,
/// metres from the bottom centre of the model, and its turn. None: it is in
/// the rubble. `middle` and `size`: the piece as it stood, metres.
pub fn piece_at(c: &Collapse, i: usize, middle: DVec3, size: DVec3, t: f64) -> Option<(DVec3, DQuat)> {
    let r = |k: u32| dice(c.seed ^ 0xfa11, i, k);
    let whole = DVec3::from_array(c.whole).max(DVec3::splat(0.1));
    let up = ((middle.y + c.up) / whole.y).clamp(0.0, 1.0);
    let out = DVec3::new(middle.x / whole.x, 0.0, middle.z / whole.z) * 2.0;
    let toward = c.toward.map_or(DVec3::ZERO, |d| DVec3::new(d[0], 0.0, d[1]));
    // From the foot up, and first on the side it topples to.
    let wait = 0.16 * up + 0.12 * r(0) + 0.06 * (toward.length() - out.dot(toward)).max(0.0);
    let t = t - wait;
    if t <= 0.0 {
        return Some((middle, DQuat::IDENTITY));
    }
    // How high its middle comes to lie: flat on the heap, or on others.
    let thin = size.min_element();
    let low = c.rubble * 0.7 + thin * (0.35 + 0.4 * r(1)) - c.up;
    let fall = (2.0 * (middle.y - low).max(0.0) / BODY_GRAVITY).sqrt();
    let v = out * (0.3 + 1.1 * r(2)) + toward * (0.7 + 3.2 * up) + DVec3::new(r(3) - 0.5, 0.0, r(4) - 0.5) * 0.9;
    let flying = t.min(fall);
    let slid = (1.0 - (-5.0 * (t - fall).max(0.0)).exp()) * 0.2;
    let mut p = middle + v * (flying + slid);
    p.y = middle.y - 0.5 * BODY_GRAVITY * flying * flying;
    let side = DVec3::Y.cross(v).normalize_or(DVec3::X);
    let axis = (side + DVec3::new(r(5) - 0.5, (r(6) - 0.5) * 0.6, r(7) - 0.5)).normalize_or(DVec3::X);
    let turn = ((0.35 + 1.5 * r(8)) * fall.min(1.2)).min(1.6);
    let turned = if fall > 0.0 { turn * (flying / fall).powf(1.3) } else { 0.0 };
    // Then it goes into the heap.
    let rest = t - fall - 0.15 - 0.8 * r(9);
    if rest > 0.0 {
        let s = rest / SINK;
        if s >= 1.0 {
            return None;
        }
        p.y -= (size.length() * 0.5 + c.rubble * 0.7) * s * s;
    }
    Some((p, DQuat::from_axis_angle(axis, turned)))
}

/// A cube of dust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puff {
    /// Metres from the bottom centre of the model.
    pub pos: DVec3,
    pub turn: DQuat,
    pub size: f64,
}

/// The dust `t` seconds after the building gave way, appended to `out`:
/// rolling out from the foot, trailing the fall, and thrown up when it
/// lands. Parts above the ground have none.
pub fn dust_at(c: &Collapse, detail: Detail, t: f64, out: &mut Vec<Puff>) {
    let whole = DVec3::from_array(c.whole);
    if c.up > 0.0 || c.dust <= 0.0 || t < 0.0 || t > over_after(whole.y) {
        return;
    }
    let d = detail.min(2) as usize;
    let grow = ((whole.x * whole.z).sqrt() / 7.0).clamp(0.4, 3.0);
    let n = ([220.0, 90.0, 20.0][d] * c.dust.min(3.0) * grow.min(2.0)) as usize;
    let big = [1.0, 1.5, 3.0][d] * grow.sqrt();
    let down = down_after(whole.y);
    for i in 0..n {
        let r = |k: u32| dice(c.seed ^ 0xd057, i, k);
        let (kind, life) = (i % 4, 1.1 + 1.7 * r(0));
        let born = match kind {
            0 | 1 => r(1) * down * 0.8,
            2 => r(1) * down,
            _ => down - 0.25 + 0.4 * r(1),
        };
        let u = (t - born) / life;
        if !(0.0..1.0).contains(&u) {
            continue;
        }
        let age = t - born;
        let a = r(2) * std::f64::consts::TAU;
        let way = DVec3::new(a.cos(), 0.0, a.sin());
        // On the walls, in this direction.
        let edge = 0.5 / (way.x.abs() / whole.x).max(way.z.abs() / whole.z).max(1e-9);
        let (from, v) = match kind {
            0 | 1 => (way * edge * 0.9, way * (2.0 + 4.5 * r(3)) + DVec3::Y * (0.3 + 1.3 * r(4))),
            2 => {
                let fell = (whole.y - 0.5 * BODY_GRAVITY * born * born).max(0.3);
                (way * edge * r(3).sqrt() + DVec3::Y * fell * r(4), way * 1.2 + DVec3::Y * 0.6)
            }
            _ => (way * edge * r(3).sqrt(), way * (1.0 + 3.0 * r(5)) + DVec3::Y * (1.5 + 3.0 * r(4))),
        };
        let drag = 1.7;
        let pos = from + DVec3::Y * (c.rubble * 0.5 + 0.1) + v * ((1.0 - (-drag * age).exp()) / drag);
        let axis = DVec3::new(r(6) - 0.5, r(7) - 0.5, r(8) - 0.5).normalize_or(DVec3::Y);
        out.push(Puff {
            pos,
            turn: DQuat::from_axis_angle(axis, a + age * (r(9) - 0.5) * 2.0),
            size: (0.08 + 0.36 * r(10) * r(11)) * big * (u / 0.18).min(1.0) * (1.0 - u * u),
        });
    }
}

type Cut = (String, u32, u16, Detail);

/// The pieces of a stored model as models of their own, for pictures: the
/// last few are kept.
pub(crate) fn models(hash: &str, model: &VoxelModel, c: &Collapse, detail: Detail) -> Arc<Vec<(Arc<VoxelModel>, f64, DVec3)>> {
    type Kept = Vec<(Cut, Arc<Vec<(Arc<VoxelModel>, f64, DVec3)>>)>;
    static SHELF: Mutex<Kept> = Mutex::new(Vec::new());
    let key: Cut = (hash.into(), c.seed, c.pieces, detail);
    let shelf = || SHELF.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, m)) = shelf().iter().find(|s| s.0 == key) {
        return m.clone();
    }
    let made: Arc<Vec<_>> = Arc::new(
        chunks(model, c, detail)
            .into_iter()
            .filter_map(|k| Some((Arc::new(VoxelModel::new(k.size, k.voxels)?), k.voxel, k.middle)))
            .collect(),
    );
    let mut all = shelf();
    if all.len() >= 64 {
        all.remove(0);
    }
    all.push((key, made.clone()));
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of walls, 3 voxels thick.
    fn hut() -> VoxelModel {
        let n = IVec3::new(100, 120, 90);
        let mut v = vec![0u16; (n.x * n.y * n.z) as usize];
        for z in 0..n.z {
            for y in 0..n.y {
                for x in 0..n.x {
                    let p = IVec3::new(x, y, z);
                    if p.min(n - IVec3::ONE - p).min_element() < 3 {
                        v[at(n, p)] = 5;
                    }
                }
            }
        }
        VoxelModel::new(n, v).unwrap()
    }

    fn how(m: &VoxelModel) -> Collapse {
        Collapse {
            start: 0,
            seed: 9,
            pieces: USUAL_PIECES,
            up: 0.0,
            whole: (m.size().as_dvec3() * VOXEL).to_array(),
            rubble: 0.5,
            toward: None,
            dust: 1.0,
            dust_material: String::new(),
        }
    }

    #[test]
    fn pieces_make_up_the_whole_building() {
        let m = hut();
        let c = how(&m);
        let near = chunks(&m, &c, 0);
        let solid = |v: &[u16]| v.iter().filter(|m| **m != 0).count();
        assert!(
            (USUAL_PIECES as usize / 2..=USUAL_PIECES as usize).contains(&near.len()),
            "{}",
            near.len()
        );
        let mine: usize = near.iter().map(|k| solid(&k.voxels)).sum();
        assert_eq!(mine, solid(&m.voxels()), "every voxel is in one piece");
        // From afar: fewer, of bigger voxels, and still about as much.
        let far = chunks(&m, &c, 2);
        assert!(far.len() < near.len() && far[0].voxel == VOXEL * 4.0);
        let volume = |k: &[Chunk]| k.iter().map(|k| solid(&k.voxels) as f64 * k.voxel.powi(3)).sum::<f64>();
        let share = volume(&far) / volume(&near);
        assert!((0.6..1.7).contains(&share), "{share}");
    }

    #[test]
    fn pieces_fall_from_where_they_were_and_go() {
        let m = hut();
        let c = how(&m);
        let end = over_after(c.whole[1]);
        for (i, k) in chunks(&m, &c, 0).iter().enumerate() {
            let size = k.size.as_dvec3() * k.voxel;
            assert_eq!(piece_at(&c, i, k.middle, size, 0.0), Some((k.middle, DQuat::IDENTITY)));
            let mut last = k.middle.y;
            for step in 1..=(end * 30.0) as usize {
                let Some((p, _)) = piece_at(&c, i, k.middle, size, step as f64 / 30.0) else {
                    break;
                };
                assert!(p.y <= last + 1e-9 && (last - p.y) < 1.0, "piece {i} jumps");
                last = p.y;
            }
            assert_eq!(piece_at(&c, i, k.middle, size, end), None, "piece {i} stays");
        }
        let mut dust = Vec::new();
        dust_at(&c, 0, 0.5, &mut dust);
        assert!(dust.len() > 10 && dust.iter().all(|p| p.size < 1.5));
        dust.clear();
        dust_at(&c, 0, end + 0.1, &mut dust);
        assert!(dust.is_empty());
    }

    #[test]
    fn nothing_is_left_hanging_in_what_is_seen_from_afar() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::SessionConfig {
            projects_root: Some(dir.path().into()),
        });
        s.project_create("g", None, "").unwrap();
        s.world_create("w", "flat", &serde_json::json!({"height": 0}), 1, "", true).unwrap();
        let fill = |lo: [f64; 3], hi: [f64; 3], m: &str| {
            serde_json::from_value(serde_json::json!({"op": "fill", "material": m,
                "shape": {"kind": "box", "min": lo, "max": hi}}))
            .unwrap()
        };
        let ops = [
            fill([10.0, 0.0, 10.0], [17.0, 6.0, 18.0], "brick_red"),
            fill([9.9, 6.0, 9.9], [17.1, 6.1, 18.1], "roof"),
            fill([12.0, 6.1, 12.0], [12.1, 9.0, 12.1], "bark"),
        ];
        s.edit("t", &ops, None).unwrap();
        let spec = CollapseSpec {
            min: [9.5, 0.0, 9.5],
            max: [17.5, 9.5, 18.5],
            power: USUAL_POWER,
            rubble: USUAL_RUBBLE,
        };
        let before = s.collapse_preview(&spec).unwrap();
        assert!(before.falls["brick_red"] > 100_000 && before.held.is_empty());
        let job = s.collapse_job(&spec, &s.strengths(&Default::default()).unwrap(), 1).unwrap();
        let told = s.collapse_tell(job.run().unwrap()).unwrap();
        s.collapse_lower(&told).unwrap();
        let (_, source, _) = s.world_source().unwrap();
        for lod in 0..5i8 {
            let cell = VOXEL * f64::from(1u32 << lod) * 8.0;
            let lo = (DVec3::new(9.0, told.rubble_m + 1.0, 9.0) / cell).ceil().as_ivec3();
            let hi = (DVec3::new(18.0, 11.0, 19.0) / cell).ceil().as_ivec3();
            for z in lo.z - 1..hi.z {
                for y in lo.y..hi.y {
                    for x in lo.x - 1..hi.x {
                        let mut b = [0u16; 512];
                        source.sample_brick(lod, IVec3::new(x, y, z) * 8, &mut b);
                        assert!(b.iter().all(|m| *m == 0), "left over at level {lod}");
                    }
                }
            }
        }
    }
}
