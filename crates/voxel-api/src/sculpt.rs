//! Sculpting: brushes that reshape the ground along a stroke.
//!
//! Raise, lower, flatten, smooth and erode all depend on what is already
//! there, so a stroke is *baked* when it is applied: the session reads the
//! world under the stroke, works out the new ground, and journals the
//! result as a stamp of a content-hashed voxel block. Replaying the
//! journal, on this machine or a client, then gives exactly the same
//! world without re-running the brush, and the stroke is one undo step.
//!
//! Brushes work on the ground as a height field: each column's topmost
//! surface moves up or down and keeps its surface layer (grass stays on
//! top). Overhangs and caves under the surface are left as they are.

use glam::{DVec2, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MODEL_KEEP, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::MaterialRef;
use crate::ops::{StoredOp, Vec3m};
use crate::query::Sampler;
use crate::session::Session;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SculptBrush {
    /// Push the ground up.
    Raise,
    /// Push the ground down.
    Lower,
    /// Pull the ground towards `target_height` (default: the first path
    /// point's height).
    Flatten,
    /// Even out bumps and steps.
    Smooth,
    /// Wear down steep slopes, piling material at their feet.
    Erode,
}

/// One brush stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SculptStroke {
    pub brush: SculptBrush,
    /// Points the brush passes through, metres (1 to 256). Only x and z
    /// steer the brush; y is used for flatten's default target.
    pub path: Vec<Vec3m>,
    /// Brush radius, metres (0.25 to 6).
    pub radius: f64,
    /// 0 to 1. Raise and lower move the centre by up to `strength * radius`
    /// metres; flatten, smooth and erode blend this far towards their goal.
    #[serde(default = "half")]
    pub strength: f64,
    /// Flatten only: the height to flatten to, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_height: Option<f64>,
    /// Raise only: material for new ground below the surface layer
    /// (default: whatever is under the surface there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
}

fn half() -> f64 {
    0.5
}

/// Most voxels one part of a stroke may read and write (long strokes are
/// baked in parts; see [`Session::sculpt_bake`]).
pub const MAX_STROKE_VOXELS: i64 = 16 * 1024 * 1024;
/// Largest brush radius, metres: a part of a stroke at this radius with
/// one [`PART_STEP`] segment still fits the voxel limit.
pub const MAX_SCULPT_RADIUS: f64 = 6.0;
const MAX_PATH: usize = 256;
/// Longest segment of a baked part, metres: longer segments are cut into
/// pieces this long first, so any path fits at any radius.
const PART_STEP: f64 = 2.0;

/// The ground under a stroke as a dense block of voxels.
pub struct Block {
    pub min: IVec3,
    pub size: IVec3,
    pub voxels: Vec<u16>,
}

impl Block {
    fn idx(&self, x: i32, y: i32, z: i32) -> usize {
        (x + self.size.x * (y + self.size.y * z)) as usize
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        self.voxels[self.idx(x, y, z)]
    }

    fn set(&mut self, x: i32, y: i32, z: i32, m: u16) {
        let i = self.idx(x, y, z);
        self.voxels[i] = m;
    }

    /// Topmost solid voxel with air (or the block top) above it.
    fn top(&self, x: i32, z: i32) -> Option<i32> {
        (0..self.size.y).rev().find(|&y| self.get(x, y, z) != 0)
    }
}

fn smooth_falloff(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let u = 1.0 - t * t;
    u * u
}

fn dist_to_path(p: DVec2, path: &[DVec2]) -> f64 {
    if path.len() == 1 {
        return (p - path[0]).length();
    }
    path.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let l2 = ab.length_squared();
            let t = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            (p - (a + ab * t)).length()
        })
        .fold(f64::MAX, f64::min)
}

impl SculptStroke {
    /// Check everything but the size (long strokes are split).
    pub fn plan_points(&self, field: &str) -> ApiResult<()> {
        let mut one = self.clone();
        one.path.truncate(1);
        if self.path.len() > MAX_PATH {
            return Err(ApiError::invalid(format!("{field}.path"), format!("needs 1 to {MAX_PATH} points")));
        }
        for (i, p) in self.path.iter().enumerate() {
            if p.iter().any(|c| !c.is_finite() || c.abs() > crate::limits::MAX_COORD) {
                return Err(ApiError::invalid(
                    format!("{field}.path[{i}]"),
                    "must be finite and within the world",
                ));
            }
        }
        one.plan(field).map(|_| ())
    }

    /// Check the stroke; returns the voxel box it may read and write.
    pub fn plan(&self, field: &str) -> ApiResult<(IVec3, IVec3)> {
        if self.path.is_empty() || self.path.len() > MAX_PATH {
            return Err(ApiError::invalid(format!("{field}.path"), format!("needs 1 to {MAX_PATH} points")));
        }
        for (i, p) in self.path.iter().enumerate() {
            if p.iter().any(|c| !c.is_finite() || c.abs() > crate::limits::MAX_COORD) {
                return Err(ApiError::invalid(
                    format!("{field}.path[{i}]"),
                    "must be finite and within the world",
                ));
            }
        }
        if !(0.25..=MAX_SCULPT_RADIUS).contains(&self.radius) {
            return Err(ApiError::invalid(
                format!("{field}.radius"),
                format!("must be 0.25 to {MAX_SCULPT_RADIUS} metres (for wider changes use several strokes side by side)"),
            ));
        }
        if !(0.0..=1.0).contains(&self.strength) {
            return Err(ApiError::invalid(format!("{field}.strength"), "must be 0 to 1"));
        }
        if let Some(t) = self.target_height
            && !(t.is_finite() && t.abs() <= crate::limits::MAX_COORD)
        {
            return Err(ApiError::invalid(format!("{field}.target_height"), "must be a finite height"));
        }
        let pts: Vec<DVec3> = self.path.iter().map(|p| DVec3::from_array(*p)).collect();
        let lo = pts.iter().fold(DVec3::MAX, |a, &p| a.min(p));
        let hi = pts.iter().fold(DVec3::MIN, |a, &p| a.max(p));
        let r = self.radius;
        // Vertical room: the surface can be a radius or two away from the
        // path height, and raise/lower move it by up to a radius.
        let mut ylo = lo.y - 1.5 * r - 1.0;
        let mut yhi = hi.y + 1.5 * r + 1.0;
        if let Some(t) = self.target_height {
            ylo = ylo.min(t - 1.0);
            yhi = yhi.max(t + 1.0);
        }
        let vlo = (DVec3::new(lo.x - r, ylo, lo.z - r) / VOXEL).floor().as_ivec3() - IVec3::ONE;
        let vhi = (DVec3::new(hi.x + r, yhi, hi.z + r) / VOXEL).ceil().as_ivec3() + IVec3::ONE;
        let n = (vhi - vlo).as_i64vec3();
        if n.x * n.y * n.z > MAX_STROKE_VOXELS || n.max_element() > voxel_gen::MAX_MODEL_EDGE as i64 {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "the stroke covers {} x {} x {} voxels; the limit is {}M voxels and 1024 per side",
                    n.x,
                    n.y,
                    n.z,
                    MAX_STROKE_VOXELS >> 20
                ),
            )
            .with_field(field.to_string())
            .with_hint("use a shorter path (split it into several strokes) or a smaller radius"));
        }
        Ok((vlo, vhi))
    }
}

/// Apply a stroke to a block. Returns whether anything changed.
pub fn apply(stroke: &SculptStroke, block: &mut Block, fill_material: Option<u16>) -> bool {
    apply_part(stroke, &[], block, fill_material)
}

/// Apply the part of a long stroke after `prior` (earlier points, already
/// applied): each column gets the brush weight the whole stroke so far
/// gives it, minus what `prior` gave it, so splitting a stroke into parts
/// sums to the same result as one pass.
fn apply_part(stroke: &SculptStroke, prior: &[DVec2], block: &mut Block, fill_material: Option<u16>) -> bool {
    let (sx, sy, sz) = (block.size.x, block.size.y, block.size.z);
    let mut path: Vec<DVec2> = prior.to_vec();
    path.extend(stroke.path.iter().map(|p| DVec2::new(p[0], p[2])));
    let n = (sx * sz) as usize;
    let col = |x: i32, z: i32| (x + sx * z) as usize;
    // Height of each column's surface (top of the top voxel), in voxels
    // from the block bottom; NaN where the column has no ground.
    let mut h = vec![f64::NAN; n];
    let mut weight = vec![0f64; n];
    for z in 0..sz {
        for x in 0..sx {
            let c = DVec2::new(block.min.x as f64 + x as f64 + 0.5, block.min.z as f64 + z as f64 + 0.5) * VOXEL;
            let before = if prior.is_empty() {
                0.0
            } else {
                smooth_falloff(dist_to_path(c, prior) / stroke.radius)
            };
            weight[col(x, z)] = (smooth_falloff(dist_to_path(c, &path) / stroke.radius) - before).max(0.0);
            if let Some(t) = block.top(x, z) {
                h[col(x, z)] = (t + 1) as f64;
            }
        }
    }
    let s = stroke.strength;
    let r_vox = stroke.radius / VOXEL;
    let target: Vec<f64> = match stroke.brush {
        SculptBrush::Raise => h.iter().zip(&weight).map(|(&h, &w)| h + s * r_vox * w).collect(),
        SculptBrush::Lower => h.iter().zip(&weight).map(|(&h, &w)| h - s * r_vox * w).collect(),
        SculptBrush::Flatten => {
            let t = stroke.target_height.unwrap_or(stroke.path[0][1]) / VOXEL - block.min.y as f64;
            h.iter().zip(&weight).map(|(&h, &w)| h + (t - h) * w * s).collect()
        }
        SculptBrush::Smooth => {
            let k = ((r_vox / 4.0).round() as i32).clamp(1, 16);
            let mut a = h.clone();
            for _ in 0..3 {
                a = blur(&a, sx, sz, k);
            }
            h.iter().zip(&a).zip(&weight).map(|((&h, &b), &w)| h + (b - h) * w * s).collect()
        }
        SculptBrush::Erode => {
            let mut a = h.clone();
            let talus = 1.0;
            for _ in 0..(8.0 * s).ceil() as i32 {
                let mut next = a.clone();
                for z in 1..sz - 1 {
                    for x in 1..sx - 1 {
                        let i = col(x, z);
                        if a[i].is_nan() || weight[i] <= 0.0 {
                            continue;
                        }
                        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let j = col(x + dx, z + dz);
                            if a[j].is_nan() {
                                continue;
                            }
                            let d = a[i] - a[j];
                            if d > talus {
                                let mv = (d - talus) * 0.2 * weight[i];
                                next[i] -= mv;
                                next[j] += mv;
                            }
                        }
                    }
                }
                a = next;
            }
            a
        }
    };
    let mut changed = false;
    for z in 0..sz {
        for x in 0..sx {
            let i = col(x, z);
            if h[i].is_nan() || weight[i] <= 0.0 {
                continue;
            }
            let old_top = h[i] as i32; // first air voxel
            let new_top = target[i].round().clamp(1.0, (sy - 1) as f64) as i32;
            if new_top == old_top {
                continue;
            }
            changed = true;
            // The surface layer: identical voxels at the top (grass, sand).
            let surf = block.get(x, old_top - 1, z);
            let mut layer = 1;
            while layer < 8 && old_top - 1 - layer >= 0 && block.get(x, old_top - 1 - layer, z) == surf {
                layer += 1;
            }
            let below = if old_top - 1 - layer >= 0 {
                block.get(x, old_top - 1 - layer, z)
            } else {
                surf
            };
            let below = if below == 0 { surf } else { below };
            if new_top > old_top {
                let filler = fill_material.unwrap_or(below);
                for y in old_top - layer..new_top {
                    block.set(x, y, z, if y >= new_top - layer { surf } else { filler });
                }
            } else {
                for y in new_top..old_top {
                    block.set(x, y, z, 0);
                }
                for y in (new_top - layer).max(0)..new_top {
                    if block.get(x, y, z) != 0 {
                        block.set(x, y, z, surf);
                    }
                }
            }
        }
    }
    changed
}

/// Box blur of a height field, ignoring columns without ground.
fn blur(h: &[f64], sx: i32, sz: i32, k: i32) -> Vec<f64> {
    let mut out = h.to_vec();
    for z in 0..sz {
        for x in 0..sx {
            let i = (x + sx * z) as usize;
            if h[i].is_nan() {
                continue;
            }
            let (mut sum, mut cnt) = (0.0, 0.0);
            for dz in -k..=k {
                for dx in -k..=k {
                    let (xx, zz) = (x + dx, z + dz);
                    if xx < 0 || zz < 0 || xx >= sx || zz >= sz {
                        continue;
                    }
                    let v = h[(xx + sx * zz) as usize];
                    if !v.is_nan() {
                        sum += v;
                        cnt += 1.0;
                    }
                }
            }
            out[i] = sum / cnt;
        }
    }
    out
}

/// The same path with extra points on it so no segment is longer than
/// `step` metres. Points on a segment change no distance to the path, so
/// the stroke is the same; only the parts it is baked in get smaller.
fn densify(path: &[Vec3m], step: f64) -> Vec<Vec3m> {
    let mut out = Vec::with_capacity(path.len());
    for (i, p) in path.iter().enumerate() {
        if i > 0 {
            let (a, b) = (DVec3::from_array(path[i - 1]), DVec3::from_array(*p));
            let n = ((b - a).length() / step).ceil().min(10_000.0) as usize;
            for k in 1..n {
                out.push(a.lerp(b, k as f64 / n as f64).to_array());
            }
        }
        out.push(*p);
    }
    out
}

/// Voxels of air a stamp of changed ground keeps above it.
pub(crate) const AIR_ABOVE: i32 = 4;

/// Write down the air just above what a stamp changes. A stamp holds only
/// its changes, and far away ground is made of bigger voxels that round up:
/// their centre lies up to a quarter voxel above the surface, where the
/// stamp would say nothing and the ground from before would show through,
/// as strips of grass across a road. `air` tells what was air, by the
/// voxel's place in the stamp.
pub(crate) fn air_above(out: &mut [u16], size: IVec3, air: impl Fn(IVec3) -> bool) {
    let idx = |x: i32, y: i32, z: i32| (x + size.x * (y + size.y * z)) as usize;
    for z in 0..size.z {
        for x in 0..size.x {
            // From the top, so that air written here is not taken for a
            // change of the stamp's own.
            for y in (0..size.y).rev() {
                if out[idx(x, y, z)] == MODEL_KEEP {
                    continue;
                }
                for up in y + 1..=(y + AIR_ABOVE).min(size.y - 1) {
                    let i = idx(x, up, z);
                    if out[i] == MODEL_KEEP {
                        if !air(IVec3::new(x, up, z)) {
                            break;
                        }
                        out[i] = 0;
                    }
                }
            }
        }
    }
}

impl Session {
    /// Bake a stroke against the open world into a stamp of the changed
    /// voxels. `None` when the brush changes nothing.
    pub(crate) fn sculpt_bake(&self, field: &str, stroke: &SculptStroke) -> ApiResult<Vec<StoredOp>> {
        stroke.plan_points(field)?;
        let fill = stroke
            .material
            .as_ref()
            .map(|m| self.materials().resolve(&format!("{field}.material"), m))
            .transpose()?;
        // Long strokes are baked in parts that each fit the voxel budget.
        // Each part is pushed into the world's edit list before the next
        // part reads the world, so parts build on each other.
        let mut out = Vec::new();
        let mut start = 0;
        let pts = &densify(&stroke.path, PART_STEP);
        while start < pts.len() {
            let mut end = start + 1;
            let part = |a: usize, b: usize| {
                let mut p = stroke.clone();
                // The part's geometry includes the segment from the last
                // point before it.
                p.path = pts[a.saturating_sub(1).max(if a == 0 { 0 } else { a - 1 })..b].to_vec();
                p
            };
            while end < pts.len() && part(start, end + 1).plan(field).is_ok() {
                end += 1;
            }
            let p = part(start, end);
            let prior: Vec<DVec2> = pts[..start.saturating_sub(1)].iter().map(|q| DVec2::new(q[0], q[2])).collect();
            // `p.path` starts at point start-1 (when start > 0), which is
            // also the end of the prior path: include it in prior too.
            let prior = if start > 0 {
                let mut v = prior;
                v.push(DVec2::new(pts[start - 1][0], pts[start - 1][2]));
                v
            } else {
                prior
            };
            if let Some(op) = self.bake_part(field, &p, &prior, fill)? {
                self.world_source()?.2.push(op.to_edit(&self.models)?);
                out.push(op);
            }
            start = end;
        }
        Ok(out)
    }

    fn bake_part(&self, field: &str, stroke: &SculptStroke, prior: &[DVec2], fill: Option<u16>) -> ApiResult<Option<StoredOp>> {
        let (lo, hi) = stroke.plan(field)?;
        let (_, source, _) = self.world_source()?;
        let mut sampler = Sampler::new(source, 0);
        let size = hi - lo;
        let mut voxels = Vec::with_capacity((size.x * size.y * size.z) as usize);
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    voxels.push(sampler.voxel(lo + IVec3::new(x, y, z)));
                }
            }
        }
        let mut block = Block { min: lo, size, voxels };
        let before = block.voxels.clone();
        if !apply_part(stroke, prior, &mut block, fill) {
            return Ok(None);
        }
        // Keep only the part that changed.
        let (mut cmin, mut cmax) = (size, IVec3::splat(-1));
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let i = block.idx(x, y, z);
                    if block.voxels[i] != before[i] {
                        let v = IVec3::new(x, y, z);
                        cmin = cmin.min(v);
                        cmax = cmax.max(v);
                    }
                }
            }
        }
        if cmax.x < 0 {
            return Ok(None);
        }
        cmax.y = (cmax.y + AIR_ABOVE).min(size.y - 1);
        let csize = cmax - cmin + IVec3::ONE;
        let mut out = Vec::with_capacity((csize.x * csize.y * csize.z) as usize);
        for z in cmin.z..=cmax.z {
            for y in cmin.y..=cmax.y {
                for x in cmin.x..=cmax.x {
                    // Unchanged voxels are left to whatever is under the
                    // stamp at replay, so undoing an older edit (another
                    // author's) still shows through a later stroke.
                    let i = block.idx(x, y, z);
                    out.push(if block.voxels[i] == before[i] {
                        MODEL_KEEP
                    } else {
                        block.voxels[i]
                    });
                }
            }
        }
        air_above(&mut out, csize, |v| {
            before[block.idx(v.x + cmin.x, v.y + cmin.y, v.z + cmin.z)] == 0
        });
        let model = VoxelModel::new(csize, out).ok_or_else(|| ApiError::internal("sculpt block out of model limits"))?;
        let (hash, _) = self.models.put(model)?;
        Ok(Some(StoredOp::Stamp {
            model: hash,
            origin: (lo + cmin).to_array(),
            turns: 0,
            mirror: false,
            carve_air: true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flat ground 10 voxels deep: 2 grass on 8 dirt, air above.
    fn ground(sx: i32, sy: i32, sz: i32) -> Block {
        let mut v = vec![0u16; (sx * sy * sz) as usize];
        for z in 0..sz {
            for y in 0..10 {
                for x in 0..sx {
                    v[(x + sx * (y + sy * z)) as usize] = if y >= 8 { 1 } else { 2 };
                }
            }
        }
        Block {
            min: IVec3::ZERO,
            size: IVec3::new(sx, sy, sz),
            voxels: v,
        }
    }

    fn stroke(brush: SculptBrush, radius: f64, strength: f64) -> SculptStroke {
        SculptStroke {
            brush,
            path: vec![[1.0, 0.625, 1.0]],
            radius,
            strength,
            target_height: None,
            material: None,
        }
    }

    #[test]
    fn raise_keeps_grass_on_top_and_peaks_in_the_middle() {
        let mut b = ground(48, 40, 32);
        assert!(apply(&stroke(SculptBrush::Raise, 1.0, 1.0), &mut b, None));
        let c = b.top(16, 16).unwrap();
        let edge = b.top(40, 16).unwrap();
        assert!(c >= 9 + 14, "centre raised by about a radius: top {c}");
        assert_eq!(edge, 9, "outside the brush is untouched");
        assert_eq!(b.get(16, c, 16), 1, "grass on top");
        assert_eq!(b.get(16, c - 5, 16), 2, "dirt underneath");
    }

    #[test]
    fn lower_then_flatten_restores_level_ground() {
        let mut b = ground(32, 40, 32);
        apply(&stroke(SculptBrush::Lower, 1.0, 0.5), &mut b, None);
        assert!(b.top(16, 16).unwrap() < 9);
        assert_eq!(b.get(16, b.top(16, 16).unwrap(), 16), 1, "grass moved down with the surface");
        let mut f = stroke(SculptBrush::Flatten, 1.2, 1.0);
        f.target_height = Some(0.625);
        apply(&f, &mut b, None);
        assert_eq!(b.top(16, 16), Some(9));
    }

    #[test]
    fn smooth_reduces_a_step() {
        let mut b = ground(32, 40, 32);
        // A one-column spike in the middle.
        for y in 10..20 {
            b.set(16, y, 16, 1);
        }
        apply(&stroke(SculptBrush::Smooth, 1.0, 1.0), &mut b, None);
        assert!(b.top(16, 16).unwrap() < 15);
    }

    #[test]
    fn plan_limits() {
        let mut s = stroke(SculptBrush::Raise, 1.0, 0.5);
        assert!(s.plan("ops[0]").is_ok());
        s.radius = 100.0;
        assert_eq!(s.plan("ops[0]").unwrap_err().field.as_deref(), Some("ops[0].radius"));
        s.radius = MAX_SCULPT_RADIUS;
        assert!(s.plan("ops[0]").is_ok(), "the largest radius fits at one point");
        s.path = (0..200).map(|i| [i as f64 * 10.0, 0.0, 0.0]).collect();
        assert!(s.plan("ops[0]").is_err());
        // Baked parts: one segment of PART_STEP at the largest radius,
        // even on a steep path, fits.
        s.path = vec![[0.0, 0.0, 0.0], [PART_STEP / 2f64.sqrt(), PART_STEP / 2f64.sqrt(), 0.0]];
        assert!(s.plan("ops[0]").is_ok(), "{:?}", s.plan("ops[0]"));
    }

    #[test]
    fn densify_keeps_points_and_cuts_segments() {
        let d = densify(&[[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5.0, 0.0, 1.0]], 2.0);
        assert_eq!(d.len(), 5);
        assert_eq!(d[0], [0.0, 0.0, 0.0]);
        assert_eq!(d[3], [5.0, 0.0, 0.0]);
        assert_eq!(d[4], [5.0, 0.0, 1.0]);
        assert!(
            d.windows(2)
                .all(|w| DVec3::from_array(w[0]).distance(DVec3::from_array(w[1])) <= 2.0)
        );
    }
}
