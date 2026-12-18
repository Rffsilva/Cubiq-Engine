//! Edits that read the world and are baked into stamps when committed:
//! material painting with patterns (`texture`) and scattering prefabs
//! over the ground (`scatter`, for vegetation, rocks, props). Like sculpt
//! strokes, the journal stores the result (content-hashed stamps of the
//! changed voxels, or one stamp per placed prefab), so replay is exact on
//! every machine and never re-runs the pattern.

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use voxel_gen::{ChunkSource, MODEL_KEEP, Shape, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::MaterialRef;
use crate::models::Prepared;
use crate::ops::{Anchor, EditOp, ShapeSpec, StoredOp};
use crate::query::Sampler;
use crate::session::{Cancel, Session};

/// Most voxels one texture op may look at.
pub const MAX_TEXTURE_VOXELS: usize = 1 << 28;
/// Texture bakes work in cubes this many voxels on a side (8 m).
const TILE: i32 = 128;
/// Most prefabs one scatter op places.
pub const MAX_SCATTER: usize = 2000;
/// Largest scatter area side, metres.
pub const MAX_SCATTER_SIDE: f64 = 512.0;

/// A material and how much of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mix {
    pub material: MaterialRef,
    /// Share of the voxels (any positive numbers; they are normalised).
    #[serde(default = "one")]
    pub weight: f64,
}

fn one() -> f64 {
    1.0
}

/// How the materials are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    /// Each voxel picks a material at random (by weight): speckle, gravel.
    Random,
    /// Smooth patches about `scale` metres across: moss on stone, dirt
    /// in grass.
    #[default]
    Patches,
    /// Horizontal bands `scale` metres thick, in order: rock strata.
    Layers,
    /// Bottom to top of the shape, in order (with a soft border).
    Height,
    /// By steepness: flat surfaces get the first material, steep ones the
    /// last (grass on top, rock on cliffs).
    Slope,
}

/// Paint solid voxels with a pattern of several materials.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Texture {
    pub shape: ShapeSpec,
    /// Two or more materials (one works too: plain paint).
    pub materials: Vec<Mix>,
    #[serde(default)]
    pub pattern: Pattern,
    /// Size of patches or bands, metres (default 1).
    #[serde(default = "one")]
    pub scale: f64,
    /// Only voxels within this many metres of air (the skin of the
    /// ground); left out: every solid voxel in the shape.
    #[serde(default)]
    pub depth: Option<f64>,
    /// Only repaint voxels of these materials (left out: any).
    #[serde(default)]
    pub only: Vec<MaterialRef>,
    /// Change it for a different layout with the same settings.
    #[serde(default)]
    pub seed: u32,
}

/// A prefab and how often it is picked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScatterItem {
    pub prefab: String,
    #[serde(default = "one")]
    pub weight: f64,
}

/// Place prefabs over the ground of an area: forests, flowers, boulders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scatter {
    pub prefabs: Vec<ScatterItem>,
    /// Corners of the area, [x, z] metres.
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// Prefabs per 100 square metres (a 10 x 10 m patch).
    pub density: f64,
    /// Closest two may be, metres (default 1).
    #[serde(default = "one")]
    pub spacing: f64,
    /// Steepest ground to place on, degrees (default 30).
    #[serde(default = "thirty")]
    pub max_slope: f64,
    /// Only on these ground materials (left out: any).
    #[serde(default)]
    pub on: Vec<MaterialRef>,
    /// Only where the ground is between these heights, metres.
    #[serde(default)]
    pub heights: Option<[f64; 2]>,
    /// Turn each copy by a random quarter turn (default true).
    #[serde(default = "yes")]
    pub turn: bool,
    /// Sink copies this far into the ground, metres (roots, uneven feet).
    #[serde(default)]
    pub sink: f64,
    #[serde(default)]
    pub seed: u32,
}

fn thirty() -> f64 {
    30.0
}
fn yes() -> bool {
    true
}

/// Integer hash of a voxel and a seed (same on every machine).
pub fn hash3(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

pub(crate) fn unit(h: u32) -> f64 {
    h as f64 / u32::MAX as f64
}

/// Smooth value noise in 0..1, features about `scale` voxels apart.
pub(crate) fn noise(p: DVec3, seed: u32) -> f64 {
    let f = p.floor();
    let t = p - f;
    let s = t * t * (DVec3::splat(3.0) - 2.0 * t);
    let i = f.as_ivec3();
    let c = |dx, dy, dz| unit(hash3(i.x + dx, i.y + dy, i.z + dz, seed));
    let lerp = |a: f64, b: f64, k: f64| a + (b - a) * k;
    let x00 = lerp(c(0, 0, 0), c(1, 0, 0), s.x);
    let x10 = lerp(c(0, 1, 0), c(1, 1, 0), s.x);
    let x01 = lerp(c(0, 0, 1), c(1, 0, 1), s.x);
    let x11 = lerp(c(0, 1, 1), c(1, 1, 1), s.x);
    lerp(lerp(x00, x10, s.y), lerp(x01, x11, s.y), s.z)
}

/// [`noise`] for runs of nearby points: the eight corner values of the
/// lattice cell used last are kept, so they are hashed once per cell
/// instead of once per point. The arithmetic is that of `noise`, so the
/// values are the same to the last bit.
pub(crate) struct NoiseCell {
    seed: u32,
    cell: IVec3,
    c: [f64; 8],
}

impl NoiseCell {
    pub(crate) fn new(seed: u32) -> Self {
        Self {
            seed,
            // No point floors to this cell (`as_ivec3` saturates at MAX
            // only for positions far outside any world).
            cell: IVec3::splat(i32::MIN),
            c: [0.0; 8],
        }
    }

    /// The lattice cell and blend weight of one coordinate.
    #[inline]
    pub(crate) fn axis(p: f64) -> (i32, f64) {
        let f = p.floor();
        let t = p - f;
        (f as i32, t * t * (3.0 - 2.0 * t))
    }

    /// The noise at a point given as its three [`Self::axis`] parts.
    #[inline]
    pub(crate) fn at(&mut self, i: IVec3, s: DVec3) -> f64 {
        if i != self.cell {
            let seed = self.seed;
            let c = |dx, dy, dz| unit(hash3(i.x + dx, i.y + dy, i.z + dz, seed));
            self.c = [
                c(0, 0, 0),
                c(1, 0, 0),
                c(0, 1, 0),
                c(1, 1, 0),
                c(0, 0, 1),
                c(1, 0, 1),
                c(0, 1, 1),
                c(1, 1, 1),
            ];
            self.cell = i;
        }
        let c = &self.c;
        let lerp = |a: f64, b: f64, k: f64| a + (b - a) * k;
        let x00 = lerp(c[0], c[1], s.x);
        let x10 = lerp(c[2], c[3], s.x);
        let x01 = lerp(c[4], c[5], s.x);
        let x11 = lerp(c[6], c[7], s.x);
        lerp(lerp(x00, x10, s.y), lerp(x01, x11, s.y), s.z)
    }
}

/// True where a voxel has air within `d` voxels along every axis (a cube
/// around it), for a block of `rs` voxels (x fastest, then y, then z):
/// "is air" spread `d` voxels along x, then y, then z.
fn near_air(block: &[u16], rs: IVec3, d: i32) -> Vec<bool> {
    let mut cur: Vec<bool> = block.iter().map(|v| *v == 0).collect();
    if !cur.iter().any(|air| *air) {
        return cur;
    }
    let mut next = vec![false; cur.len()];
    let (rx, rxy) = (rs.x as usize, rs.x as usize * rs.y as usize);
    let d = d as usize;
    for (len, slab) in [(rs.x as usize, 1), (rs.y as usize, rx), (rs.z as usize, rxy)] {
        // Along this axis the block is runs of `len` slabs of `slab`
        // voxels. A window of slabs slides along each run; `count` holds,
        // per voxel of a slab, the air voxels inside the window.
        let mut count = vec![0u32; slab];
        for (run, out) in cur.chunks_exact(len * slab).zip(next.chunks_exact_mut(len * slab)) {
            let row = |i: usize| &run[i * slab..(i + 1) * slab];
            count.fill(0);
            for i in 0..=d.min(len - 1) {
                for (c, air) in count.iter_mut().zip(row(i)) {
                    *c += *air as u32;
                }
            }
            for i in 0..len {
                for (o, c) in out[i * slab..(i + 1) * slab].iter_mut().zip(&count) {
                    *o = *c > 0;
                }
                // Slide: slab i + d + 1 comes in, slab i - d goes out.
                if i + d + 1 < len {
                    for (c, air) in count.iter_mut().zip(row(i + d + 1)) {
                        *c += *air as u32;
                    }
                }
                if i >= d {
                    for (c, air) in count.iter_mut().zip(row(i - d)) {
                        *c -= *air as u32;
                    }
                }
            }
        }
        std::mem::swap(&mut cur, &mut next);
    }
    cur
}

/// Pick from weights with a 0..1 value.
pub(crate) fn pick(cum: &[f64], v: f64) -> usize {
    cum.iter().position(|c| v < *c).unwrap_or(cum.len() - 1)
}

/// What a texture bake needs to work out one tile, shareable between
/// threads.
struct TextureJob<'a> {
    source: Arc<dyn ChunkSource>,
    shape: &'a Shape,
    pattern: Pattern,
    /// Pattern scale in voxels.
    scale_v: f64,
    seed: u32,
    mats: &'a [u16],
    cum: &'a [f64],
    only: &'a [u16],
    /// Skin depth in voxels.
    depth: Option<i32>,
    /// The whole bake's box: min corner and size, voxels.
    ga: IVec3,
    gsize: IVec3,
    mask: Option<&'a (dyn Fn(i32, i32) -> bool + Sync)>,
    /// Liquids count as air: never repainted, and the bed under them is
    /// skin.
    liquids: voxel_core::materials::Liquids,
}

impl TextureJob<'_> {
    /// One tile of a texture bake: the stamp voxels for the box
    /// `a`..`a+size`, or None if nothing in it changes.
    fn tile(&self, a: IVec3, size: IVec3) -> Option<Prepared> {
        let n = size.x as usize * size.y as usize * size.z as usize;
        let mut s = Sampler::new(self.source.clone(), 0);
        // Read the block with a margin of `depth` (and 2 for slopes).
        let m = self.depth.unwrap_or(0).max(if self.pattern == Pattern::Slope { 2 } else { 0 });
        let ra = a - IVec3::splat(m);
        let rs = size + IVec3::splat(2 * m);
        let mut block = vec![0u16; rs.x as usize * rs.y as usize * rs.z as usize];
        s.read_box(ra, rs, &mut block);
        drop(s);
        for m in block.iter_mut() {
            if self.liquids.is(*m) {
                *m = 0;
            }
        }
        let (rx, rxy) = (rs.x as usize, rs.x as usize * rs.y as usize);
        let idx = |v: IVec3| v.x as usize + rx * v.y as usize + rxy * v.z as usize;
        // Voxels with air within `depth` (a cube around them).
        let near: Vec<bool> = match self.depth {
            None => Vec::new(),
            Some(d) => near_air(&block, rs, d),
        };
        if self.depth.is_some() && !near.iter().any(|n| *n) {
            // Solid through and through: no skin here.
            return None;
        }
        let scale_v = self.scale_v;
        let (mats, cum, only) = (self.mats, self.cum, self.only);
        let mut out = vec![MODEL_KEEP; n];
        let mut changed = false;
        // What depends on x alone, worked out once per tile; the same
        // goes for y and z once per row. The arithmetic per coordinate is
        // the one `Shape::sdf` and `noise` do, so nothing changes.
        let centre = |v: i32| (v as f64 + 0.5) * VOXEL;
        let boxed = match *self.shape {
            Shape::Box { min, max } => Some(((min + max) * 0.5, (max - min) * 0.5)),
            _ => None,
        };
        let box_x: Vec<f64> = match boxed {
            Some((c, h)) => (0..size.x).map(|x| (centre(a.x + x) - c.x).abs() - h.x).collect(),
            None => Vec::new(),
        };
        let patches = self.pattern == Pattern::Patches;
        let octave_x = |k: f64| -> Vec<(i32, f64)> {
            let xs = if patches { 0..size.x } else { 0..0 };
            xs.map(|x| NoiseCell::axis((a.x + x) as f64 / scale_v * k)).collect()
        };
        let (x1, x2) = (octave_x(1.0), octave_x(2.3));
        let mut octave1 = NoiseCell::new(self.seed);
        let mut octave2 = NoiseCell::new(self.seed ^ 0x55);
        for z in 0..size.z {
            for y in 0..size.y {
                // This row in the block that was read.
                let row = idx(IVec3::new(m, y + m, z + m));
                let line = &block[row..row + size.x as usize];
                if line.iter().all(|v| *v == 0) {
                    continue;
                }
                let (wy, wz) = (a.y + y, a.z + z);
                let box_yz = boxed.map(|(c, h)| ((centre(wy) - c.y).abs() - h.y, (centre(wz) - c.z).abs() - h.z));
                let (py, pz) = (wy as f64 / scale_v, wz as f64 / scale_v);
                let (y1, z1) = (NoiseCell::axis(py), NoiseCell::axis(pz));
                let (y2, z2) = (NoiseCell::axis(py * 2.3), NoiseCell::axis(pz * 2.3));
                for x in 0..size.x {
                    let at = row + x as usize;
                    let cur = block[at];
                    if cur == 0 || (!only.is_empty() && !only.contains(&cur)) {
                        continue;
                    }
                    if !near.is_empty() && !near[at] {
                        continue;
                    }
                    let w = IVec3::new(a.x + x, wy, wz);
                    if self.mask.is_some_and(|m| !m(w.x, w.z)) {
                        continue;
                    }
                    let outside = match box_yz {
                        Some((qy, qz)) => {
                            // `Shape::sdf` of a box, with its three
                            // per-axis distances taken from the tables.
                            let q = DVec3::new(box_x[x as usize], qy, qz);
                            q.max_element() > 0.0 && q.max(DVec3::ZERO).length() + q.max_element().min(0.0) > 0.0
                        }
                        None => self.shape.sdf((w.as_dvec3() + 0.5) * VOXEL) > 0.0,
                    };
                    if outside {
                        continue;
                    }
                    let v = match self.pattern {
                        Pattern::Random => unit(hash3(w.x, w.y, w.z, self.seed)),
                        Pattern::Patches => {
                            // Two octaves, then spread to fill 0..1.
                            let ((ix1, sx1), (ix2, sx2)) = (x1[x as usize], x2[x as usize]);
                            let n1 = octave1.at(IVec3::new(ix1, y1.0, z1.0), DVec3::new(sx1, y1.1, z1.1));
                            let n2 = octave2.at(IVec3::new(ix2, y2.0, z2.0), DVec3::new(sx2, y2.1, z2.1));
                            let n = n1 * 0.7 + n2 * 0.3;
                            ((n - 0.5) * 2.2 + 0.5).clamp(0.0, 0.9999)
                        }
                        Pattern::Layers => {
                            let band = (w.y as f64 / scale_v).floor() as i32;
                            (band.rem_euclid(mats.len() as i32) as f64 + 0.5) / mats.len() as f64
                        }
                        Pattern::Height => {
                            let f = ((w.y - self.ga.y) as f64 + 0.5) / self.gsize.y as f64;
                            let jitter = (unit(hash3(w.x, w.y, w.z, self.seed)) - 0.5) * 0.15;
                            (f + jitter).clamp(0.0, 0.9999)
                        }
                        Pattern::Slope => {
                            // Normal from solid neighbours: points to the
                            // air. The margin read around the tile (2 or
                            // more) covers every neighbour. The offsets
                            // are small whole numbers, so adding them up
                            // as integers is exact.
                            let mut sum = IVec3::ZERO;
                            for dz in -2..=2i32 {
                                for dy in -2..=2i32 {
                                    let line = (at as isize + dy as isize * rx as isize + dz as isize * rxy as isize - 2) as usize;
                                    for (k, v) in block[line..line + 5].iter().enumerate() {
                                        if *v == 0 {
                                            sum += IVec3::new(k as i32 - 2, dy, dz);
                                        }
                                    }
                                }
                            }
                            let nrm = sum.as_dvec3();
                            let up = if nrm.length() > 1e-9 { nrm.normalize().y } else { 1.0 };
                            // Flat (up = 1) is 0, vertical (up = 0) is ~1.
                            (1.0 - up.clamp(0.0, 1.0)).clamp(0.0, 0.9999)
                        }
                    };
                    let mat = mats[pick(cum, v)];
                    if mat != cur {
                        out[(x + size.x * (y + size.y * z)) as usize] = mat;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return None;
        }
        // The stamp's file bytes and hash, while still off the main thread.
        VoxelModel::new(size, out).map(Prepared::new)
    }
}

impl Session {
    /// Bake a texture op into one stamp of the voxels it repaints.
    pub(crate) fn texture_bake(&self, field: &str, t: &Texture) -> ApiResult<Vec<StoredOp>> {
        self.texture_bake_masked(field, t, None)
    }

    /// A texture bake limited to the voxel columns `mask(x, z)` (voxel
    /// coordinates) accepts.
    pub(crate) fn texture_bake_masked(
        &self,
        field: &str,
        t: &Texture,
        mask: Option<&(dyn Fn(i32, i32) -> bool + Sync)>,
    ) -> ApiResult<Vec<StoredOp>> {
        let shape = t.shape.to_shape(&format!("{field}.shape"))?;
        if t.materials.is_empty() || t.materials.len() > 16 {
            return Err(ApiError::invalid(format!("{field}.materials"), "give 1 to 16 materials"));
        }
        if !(t.scale.is_finite() && (VOXEL..=1000.0).contains(&t.scale)) {
            return Err(ApiError::invalid(format!("{field}.scale"), format!("{VOXEL} to 1000 m")));
        }
        let mut mats = Vec::new();
        let mut cum = Vec::new();
        let mut total = 0.0;
        for (i, m) in t.materials.iter().enumerate() {
            if !(m.weight.is_finite() && m.weight > 0.0) {
                return Err(ApiError::invalid(format!("{field}.materials[{i}].weight"), "must be above 0"));
            }
            mats.push(self.materials().resolve(&format!("{field}.materials[{i}].material"), &m.material)?);
            total += m.weight;
            cum.push(total);
        }
        for c in &mut cum {
            *c /= total;
        }
        let only: Vec<u16> = t
            .only
            .iter()
            .enumerate()
            .map(|(i, m)| self.materials().resolve(&format!("{field}.only[{i}]"), m))
            .collect::<ApiResult<_>>()?;
        let depth = match t.depth {
            Some(d) if !(d.is_finite() && (VOXEL * 0.5..=8.0).contains(&d)) => {
                return Err(ApiError::invalid(format!("{field}.depth"), "0.03 to 8 m"));
            }
            Some(d) => Some(((d / VOXEL).round() as i32).max(1)),
            None => None,
        };
        let (lo, hi) = shape.bounds();
        let ga = (lo / VOXEL).floor().as_ivec3();
        let gb = (hi / VOXEL).ceil().as_ivec3();
        let gsize = gb - ga;
        let n = gsize.x as usize * gsize.y as usize * gsize.z as usize;
        if n > MAX_TEXTURE_VOXELS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("{field}: the shape covers too many voxels (most is about 64 x 64 x 16 m); split it"),
            ));
        }
        // Bake in tiles so memory stays small; each changed tile is a stamp.
        // A tile reads the world but never another tile's result (a
        // texture changes materials, never what is solid, and a tile only
        // looks at materials inside itself), so tiles are worked out side
        // by side, a few at a time, and stored in order.
        let mut tiles = Vec::new();
        for tz in (ga.z..gb.z).step_by(TILE as usize) {
            for ty in (ga.y..gb.y).step_by(TILE as usize) {
                for tx in (ga.x..gb.x).step_by(TILE as usize) {
                    let a = IVec3::new(tx, ty, tz);
                    tiles.push((a, (gb - a).min(IVec3::splat(TILE))));
                }
            }
        }
        let (_, source, edits) = self.world_source()?;
        let job = TextureJob {
            source,
            shape: &shape,
            pattern: t.pattern,
            scale_v: t.scale / VOXEL,
            seed: t.seed,
            mats: &mats,
            cum: &cum,
            only: &only,
            depth,
            ga,
            gsize,
            mask,
            liquids: self.liquids(),
        };
        let mut ops = Vec::new();
        let threads = crate::par::threads();
        for batch in tiles.chunks(threads * 2) {
            let baked = crate::par::map_on(threads, batch.len(), |i| job.tile(batch[i].0, batch[i].1));
            for ((a, _), model) in batch.iter().zip(baked) {
                let Some(model) = model else { continue };
                let (hash, _) = self.models.put_prepared(model)?;
                let op = StoredOp::Stamp {
                    model: hash,
                    origin: a.to_array(),
                    turns: 0,
                    mirror: false,
                    carve_air: true,
                };
                edits.push(op.to_edit(&self.models)?);
                ops.push(op);
            }
        }
        Ok(ops)
    }

    /// Bake a scatter op into one stamp per prefab placed.
    pub(crate) fn scatter_bake(&self, field: &str, sc: &Scatter) -> ApiResult<Vec<StoredOp>> {
        self.scatter_bake_masked(field, sc, None)
    }

    /// A scatter where each spot is kept with the chance `mask(x, z,
    /// ground y, slope degrees)` gives (0 to 1).
    pub(crate) fn scatter_bake_masked(
        &self,
        field: &str,
        sc: &Scatter,
        mask: Option<&dyn Fn(f64, f64, f64, f64) -> f64>,
    ) -> ApiResult<Vec<StoredOp>> {
        let f = |s: &str| format!("{field}.{s}");
        if sc.prefabs.is_empty() || sc.prefabs.len() > 32 {
            return Err(ApiError::invalid(f("prefabs"), "give 1 to 32 prefabs"));
        }
        let (lo, hi) = (
            [sc.min[0].min(sc.max[0]), sc.min[1].min(sc.max[1])],
            [sc.min[0].max(sc.max[0]), sc.min[1].max(sc.max[1])],
        );
        if lo.iter().chain(&hi).any(|c| !c.is_finite()) || hi[0] - lo[0] > MAX_SCATTER_SIDE || hi[1] - lo[1] > MAX_SCATTER_SIDE {
            return Err(ApiError::invalid(
                f("min"),
                format!("finite corners, sides at most {MAX_SCATTER_SIDE} m"),
            ));
        }
        if !(sc.density.is_finite() && sc.density > 0.0 && sc.density <= 400.0) {
            return Err(ApiError::invalid(f("density"), "above 0, at most 400 per 100 m²"));
        }
        if !(sc.spacing.is_finite() && (0.25..=100.0).contains(&sc.spacing)) {
            return Err(ApiError::invalid(f("spacing"), "0.25 to 100 m"));
        }
        let mut total = 0.0;
        let mut cum = Vec::new();
        for (i, it) in sc.prefabs.iter().enumerate() {
            self.models
                .prefab(&it.prefab)
                .map_err(|e| e.with_field(format!("{field}.prefabs[{i}].prefab")))?;
            if !(it.weight.is_finite() && it.weight > 0.0) {
                return Err(ApiError::invalid(format!("{field}.prefabs[{i}].weight"), "must be above 0"));
            }
            total += it.weight;
            cum.push(total);
        }
        for c in &mut cum {
            *c /= total;
        }
        let on: Vec<u16> = sc
            .on
            .iter()
            .enumerate()
            .map(|(i, m)| self.materials().resolve(&format!("{field}.on[{i}]"), m))
            .collect::<ApiResult<_>>()?;
        // A jittered grid: one candidate per cell, kept with the chance
        // that gives the density; cells are at least `spacing` apart.
        let cell = sc.spacing.max((100.0 / sc.density).sqrt() * 0.5);
        let keep = (sc.density * cell * cell / 100.0).min(1.0);
        let nx = ((hi[0] - lo[0]) / cell).ceil() as i64;
        let nz = ((hi[1] - lo[1]) / cell).ceil() as i64;
        if nx * nz > 400_000 {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                "too many candidate spots; raise spacing or split the area",
            ));
        }
        let mut spots = Vec::new();
        for iz in 0..nz {
            for ix in 0..nx {
                let h = hash3(ix as i32, 7, iz as i32, sc.seed);
                if unit(h) >= keep {
                    continue;
                }
                // Jitter inside the inner 60% of the cell keeps neighbours
                // apart by at least 0.4 cell.
                let jx = 0.2 + 0.6 * unit(hash3(ix as i32, 11, iz as i32, sc.seed));
                let jz = 0.2 + 0.6 * unit(hash3(ix as i32, 13, iz as i32, sc.seed));
                let x = lo[0] + (ix as f64 + jx) * cell;
                let z = lo[1] + (iz as f64 + jz) * cell;
                if x <= hi[0] && z <= hi[1] {
                    spots.push((x, z, hash3(ix as i32, 17, iz as i32, sc.seed)));
                }
            }
        }
        if spots.len() > MAX_SCATTER * 4 {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("more than {MAX_SCATTER} prefabs; lower density or split the area"),
            ));
        }
        let cancel = Cancel::default();
        let mut out = Vec::new();
        let d = 0.5;
        for chunk in spots.chunks(50) {
            let mut pts = Vec::new();
            for (x, z, _) in chunk {
                pts.extend([[*x, *z], [x + d, *z], [*x, z + d]]);
            }
            let g = self.ground_height(&pts, &cancel)?;
            for (k, (x, z, h)) in chunk.iter().enumerate() {
                let (c, gx, gz) = (&g[k * 3], &g[k * 3 + 1], &g[k * 3 + 2]);
                let Some(y) = c.height else { continue };
                // Nothing is planted under water.
                if c.water.is_some() {
                    continue;
                }
                if let Some([a, b]) = sc.heights
                    && !(y >= a.min(b) && y <= a.max(b))
                {
                    continue;
                }
                let sx = (gx.height.unwrap_or(y) - y) / d;
                let sz = (gz.height.unwrap_or(y) - y) / d;
                let slope = (sx * sx + sz * sz).sqrt().atan().to_degrees();
                if slope > sc.max_slope {
                    continue;
                }
                if let Some(m) = mask
                    && unit(h.rotate_left(13) ^ 0x9e37_79b9) >= m(*x, *z, y, slope)
                {
                    continue;
                }
                if !on.is_empty() {
                    let m = self.voxel_get(&[[*x, y - VOXEL * 0.5, *z]])?;
                    if !on.contains(&m[0].material) {
                        continue;
                    }
                }
                let item = &sc.prefabs[pick(&cum, unit(*h))];
                let rotation = if sc.turn { ((h >> 8) % 4) as u16 * 90 } else { 0 };
                let op = EditOp::Stamp {
                    prefab: item.prefab.clone(),
                    at: [*x, y - sc.sink.clamp(0.0, 4.0), *z],
                    rotation,
                    mirror: false,
                    carve_air: false,
                    anchor: Anchor::BottomCenter,
                };
                out.push(op.resolve(field, &self.models, self.materials())?);
                if out.len() >= MAX_SCATTER {
                    break;
                }
            }
            if out.len() >= MAX_SCATTER {
                break;
            }
        }
        // Later ops in the batch see the placed prefabs.
        for op in &out {
            self.world_source()?.2.push(op.to_edit(&self.models)?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_noise_are_stable() {
        assert_eq!(hash3(1, 2, 3, 4), hash3(1, 2, 3, 4));
        assert_ne!(hash3(1, 2, 3, 4), hash3(1, 2, 3, 5));
        let a = noise(DVec3::new(0.3, 1.7, 2.2), 9);
        assert!((0.0..=1.0).contains(&a));
        // Smooth: close points, close values.
        let b = noise(DVec3::new(0.31, 1.7, 2.2), 9);
        assert!((a - b).abs() < 0.05);
    }
}
