//! Edits that read the world and are baked into stamps when committed:
//! material painting with patterns (`texture`) and scattering prefabs
//! over the ground (`scatter`, for vegetation, rocks, props). Like sculpt
//! strokes, the journal stores the result (content-hashed stamps of the
//! changed voxels, or one stamp per placed prefab), so replay is exact on
//! every machine and never re-runs the pattern.

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MODEL_KEEP, Shape, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::MaterialRef;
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

/// Pick from weights with a 0..1 value.
pub(crate) fn pick(cum: &[f64], v: f64) -> usize {
    cum.iter().position(|c| v < *c).unwrap_or(cum.len() - 1)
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
        mask: Option<&dyn Fn(i32, i32) -> bool>,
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
        let mut ops = Vec::new();
        for tz in (ga.z..gb.z).step_by(TILE as usize) {
            for ty in (ga.y..gb.y).step_by(TILE as usize) {
                for tx in (ga.x..gb.x).step_by(TILE as usize) {
                    let a = IVec3::new(tx, ty, tz);
                    let size = (gb - a).min(IVec3::splat(TILE));
                    if let Some(op) = self.texture_tile(t, &shape, &mats, &cum, &only, depth, (ga, gsize), a, size, mask)? {
                        ops.push(op);
                    }
                }
            }
        }
        Ok(ops)
    }

    /// One tile of a texture bake: the stamp for the box `a`..`a+size`.
    #[allow(clippy::too_many_arguments)]
    fn texture_tile(
        &self,
        t: &Texture,
        shape: &Shape,
        mats: &[u16],
        cum: &[f64],
        only: &[u16],
        depth: Option<i32>,
        (ga, gsize): (IVec3, IVec3),
        a: IVec3,
        size: IVec3,
        mask: Option<&dyn Fn(i32, i32) -> bool>,
    ) -> ApiResult<Option<StoredOp>> {
        let n = size.x as usize * size.y as usize * size.z as usize;
        let (_, source, _) = self.world_source()?;
        let mut s = Sampler::new(source, 0);
        let liquids = self.liquids();
        // Read the block with a margin of `depth` (and 2 for slopes).
        let m = depth.unwrap_or(0).max(if t.pattern == Pattern::Slope { 2 } else { 0 });
        let ra = a - IVec3::splat(m);
        let rs = size + IVec3::splat(2 * m);
        let mut block = vec![0u16; rs.x as usize * rs.y as usize * rs.z as usize];
        let idx = |v: IVec3| (v.x + rs.x * (v.y + rs.y * v.z)) as usize;
        for z in 0..rs.z {
            for y in 0..rs.y {
                for x in 0..rs.x {
                    // Liquids count as air: never repainted, and the
                    // bed under them is skin.
                    let v = IVec3::new(x, y, z);
                    let m = s.voxel(ra + v);
                    block[idx(v)] = if liquids.is(m) { 0 } else { m };
                }
            }
        }
        let get = |w: IVec3| -> u16 {
            let l = w - ra;
            if l.min_element() < 0 || l.x >= rs.x || l.y >= rs.y || l.z >= rs.z {
                0
            } else {
                block[idx(l)]
            }
        };
        // Voxels with air within `depth` (a cube around them): a min
        // filter of "is air", one axis at a time.
        let near: Vec<bool> = match depth {
            None => Vec::new(),
            Some(d) => {
                let mut cur: Vec<bool> = block.iter().map(|v| *v == 0).collect();
                for axis in 0..3 {
                    let mut next = vec![false; cur.len()];
                    let len = [rs.x, rs.y, rs.z][axis];
                    let stride = [1, rs.x, rs.x * rs.y][axis] as usize;
                    for z in 0..rs.z {
                        for y in 0..rs.y {
                            for x in 0..rs.x {
                                let v = [x, y, z];
                                if v[axis] != 0 {
                                    continue;
                                }
                                // One line along the axis: prefix counts.
                                let base = idx(IVec3::new(x, y, z));
                                let mut pre = vec![0i32; len as usize + 1];
                                for i in 0..len as usize {
                                    pre[i + 1] = pre[i] + cur[base + i * stride] as i32;
                                }
                                for i in 0..len {
                                    let a0 = (i - d).max(0) as usize;
                                    let b0 = (i + d + 1).min(len) as usize;
                                    next[base + i as usize * stride] = pre[b0] - pre[a0] > 0;
                                }
                            }
                        }
                    }
                    cur = next;
                }
                cur
            }
        };
        let scale_v = t.scale / VOXEL;
        let mut out = vec![MODEL_KEEP; n];
        let mut changed = false;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let w = a + IVec3::new(x, y, z);
                    let cur = get(w);
                    if cur == 0 || (!only.is_empty() && !only.contains(&cur)) {
                        continue;
                    }
                    if mask.is_some_and(|m| !m(w.x, w.z)) {
                        continue;
                    }
                    let centre = (w.as_dvec3() + 0.5) * VOXEL;
                    if shape.sdf(centre) > 0.0 {
                        continue;
                    }
                    if !near.is_empty() && !near[idx(w - ra)] {
                        continue;
                    }
                    let v = match t.pattern {
                        Pattern::Random => unit(hash3(w.x, w.y, w.z, t.seed)),
                        Pattern::Patches => {
                            let p = w.as_dvec3() / scale_v;
                            // Two octaves, then spread to fill 0..1.
                            let n = noise(p, t.seed) * 0.7 + noise(p * 2.3, t.seed ^ 0x55) * 0.3;
                            ((n - 0.5) * 2.2 + 0.5).clamp(0.0, 0.9999)
                        }
                        Pattern::Layers => {
                            let band = (w.y as f64 / scale_v).floor() as i32;
                            (band.rem_euclid(mats.len() as i32) as f64 + 0.5) / mats.len() as f64
                        }
                        Pattern::Height => {
                            let f = ((w.y - ga.y) as f64 + 0.5) / gsize.y as f64;
                            let jitter = (unit(hash3(w.x, w.y, w.z, t.seed)) - 0.5) * 0.15;
                            (f + jitter).clamp(0.0, 0.9999)
                        }
                        Pattern::Slope => {
                            // Normal from solid neighbours: points to the air.
                            let mut nrm = DVec3::ZERO;
                            for dz in -2..=2 {
                                for dy in -2..=2 {
                                    for dx in -2..=2 {
                                        if get(w + IVec3::new(dx, dy, dz)) == 0 {
                                            nrm += DVec3::new(dx as f64, dy as f64, dz as f64);
                                        }
                                    }
                                }
                            }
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
            return Ok(None);
        }
        let model = VoxelModel::new(size, out).ok_or_else(|| ApiError::internal("texture block out of model limits"))?;
        let (hash, _) = self.models.put(model)?;
        let op = StoredOp::Stamp {
            model: hash,
            origin: a.to_array(),
            turns: 0,
            mirror: false,
            carve_air: true,
        };
        self.world_source()?.2.push(op.to_edit(&self.models)?);
        Ok(Some(op))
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
