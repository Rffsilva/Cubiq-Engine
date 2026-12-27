//! Splines: roads, paths, walls, fences, trenches and rivers laid along a
//! smooth curve through control points. The curve is a Catmull-Rom spline
//! (it passes through every point); the `spline` edit op bakes into
//! content-hashed stamps like every other baked op, so it is one undo step
//! and replays exactly on every machine.
//!
//! Roads, paths, trenches and rivers reshape the ground: the surface is
//! level across the curve and follows a smoothed height along it; higher
//! ground is cut away, hollows are filled with dirt, and a shoulder on
//! each side blends back into the ground. Walls and fences are built on
//! top of the ground and leave it alone.

use std::collections::BTreeMap;

use glam::{DVec2, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::materials::id;
use voxel_gen::{MODEL_KEEP, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::MaterialRef;
use crate::ops::StoredOp;
use crate::query::Sampler;
use crate::sculpt::{AIR_ABOVE, air_above};
use crate::session::Session;

/// Most control points in one spline.
pub const MAX_SPLINE_POINTS: usize = 64;
/// Longest curve one spline op builds, metres.
pub const MAX_SPLINE_LENGTH: f64 = 256.0;
/// Widest road, path, trench or river, metres.
pub const MAX_SPLINE_WIDTH: f64 = 16.0;
/// A road steeper than this (percent) gets a warning in the preview.
pub const ROAD_STEEP_PERCENT: f64 = 15.0;
/// Distance between samples of the curve, metres.
const STEP: f64 = 0.25;
/// The band is baked in columns of this many voxels a side (8 m).
const TILE: i32 = 128;
/// Hollows under a road are filled with dirt up to this deep, metres;
/// deeper ones are bridged with a slab.
const FILL_DEPTH: f64 = 2.0;
/// A river's water stays this far below its banks, metres.
const FREEBOARD: f64 = 0.25;

/// What is built along the curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SplineKind {
    /// A levelled road (default 6 m wide, asphalt).
    #[default]
    Road,
    /// A narrow footpath (default 2 m wide, sand).
    Path,
    /// A solid wall (default 0.5 m thick, 3 m high, concrete).
    Wall,
    /// Posts joined by two rails (default 1.2 m high, bark).
    Fence,
    /// A ditch with sloped sides (default 2 m wide, 1.5 m deep).
    Trench,
    /// A carved bed with sloped banks, filled with water (the built-in
    /// `water` material, or the liquid `material` names).
    River,
}

impl SplineKind {
    pub const ALL: [SplineKind; 6] = [
        SplineKind::Road,
        SplineKind::Path,
        SplineKind::Wall,
        SplineKind::Fence,
        SplineKind::Trench,
        SplineKind::River,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SplineKind::Road => "road",
            SplineKind::Path => "path",
            SplineKind::Wall => "wall",
            SplineKind::Fence => "fence",
            SplineKind::Trench => "trench",
            SplineKind::River => "river",
        }
    }

    /// Roads, paths, trenches and rivers reshape the ground.
    pub fn shapes_ground(self) -> bool {
        !matches!(self, SplineKind::Wall | SplineKind::Fence)
    }

    /// Width used when none is given, metres.
    pub fn default_width(self) -> f64 {
        match self {
            SplineKind::Road => 6.0,
            SplineKind::Path => 2.0,
            SplineKind::Wall => 0.5,
            SplineKind::Fence => 0.25,
            SplineKind::Trench => 2.0,
            SplineKind::River => 5.0,
        }
    }

    /// Material used when none is given (trenches and rivers: none).
    pub fn default_material(self) -> Option<&'static str> {
        match self {
            SplineKind::Road => Some("asphalt"),
            SplineKind::Path => Some("sand"),
            SplineKind::Wall => Some("concrete"),
            SplineKind::Fence => Some("bark"),
            SplineKind::Trench | SplineKind::River => None,
        }
    }
}

/// Build something along a smooth curve through `points`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplineRun {
    /// Control points [x, y, z] in metres, 2 to 64; the curve passes
    /// through each. With `follow_ground` the y values are ignored.
    pub points: Vec<[f64; 3]>,
    #[serde(default)]
    pub kind: SplineKind,
    /// Full width, metres. Defaults: road 6, path 2, wall 0.5, fence 0.25
    /// (post thickness), trench 2, river 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Walls and fences: height above the ground, metres (wall 3, fence
    /// 1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Trenches and rivers: depth at the middle, metres (default 1.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// Road or path surface, wall, fence rails, trench lining, or a
    /// river's water. Defaults: road asphalt, path sand, wall concrete,
    /// fence bark, trench bare ground, river the built-in "water".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
    /// Road or path: a strip along both edges (kerb). Wall: the top
    /// course. Fence: the posts. River: the bed and banks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_material: Option<MaterialRef>,
    /// Sit on the ground under the curve (default true). False: use the
    /// points' own heights (bridges, ramps, walls at a fixed level).
    #[serde(default = "yes")]
    pub follow_ground: bool,
    /// Join the last point back to the first (a loop; 3 or more points).
    #[serde(default)]
    pub closed: bool,
    /// Fences: metres between posts (default 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_spacing: Option<f64>,
}

fn yes() -> bool {
    true
}

impl Default for SplineRun {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            kind: SplineKind::Road,
            width: None,
            height: None,
            depth: None,
            material: None,
            edge_material: None,
            follow_ground: true,
            closed: false,
            post_spacing: None,
        }
    }
}

/// The smooth curve through `points`, sampled about every `step` metres
/// (at least 0.05). An open curve ends on the last point; a closed one
/// stops one step short of the first. Fewer than two points come back
/// unchanged.
pub fn sample_curve(points: &[[f64; 3]], closed: bool, step: f64) -> Vec<[f64; 3]> {
    let n = points.len();
    let closed = closed && n >= 3;
    if n < 2 {
        return points.to_vec();
    }
    let step = step.max(0.05);
    let p: Vec<DVec3> = points.iter().map(|p| DVec3::from_array(*p)).collect();
    let at = |i: isize| -> DVec3 {
        if closed {
            p[i.rem_euclid(n as isize) as usize]
        } else if i < 0 {
            // Mirror the neighbour so the curve leaves the end straight.
            p[0] * 2.0 - p[1]
        } else if i as usize >= n {
            p[n - 1] * 2.0 - p[n - 2]
        } else {
            p[i as usize]
        }
    };
    let segs = if closed { n } else { n - 1 };
    let mut out = Vec::new();
    for s in 0..segs as isize {
        let (p0, p1, p2, p3) = (at(s - 1), at(s), at(s + 1), at(s + 2));
        let q = |t: f64| {
            0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t)
        };
        let mut len = 0.0;
        let mut last = p1;
        for k in 1..=8 {
            let c = q(k as f64 / 8.0);
            len += (c - last).length();
            last = c;
        }
        let parts = ((len / step).ceil() as usize).clamp(1, 100_000);
        for k in 0..parts {
            out.push(q(k as f64 / parts as f64).to_array());
        }
    }
    if !closed {
        out.push(points[n - 1]);
    }
    out
}

fn smoothstep(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Checked settings of one spline, materials resolved.
#[derive(Clone, Debug)]
struct Spec {
    kind: SplineKind,
    /// Half the width, metres.
    hw: f64,
    /// Width of the blend back into the ground on each side, metres.
    shoulder: f64,
    height: f64,
    depth: f64,
    /// Space cleared above the surface, metres.
    clearance: f64,
    material: Option<u16>,
    edge: Option<u16>,
    post_spacing: f64,
}

/// Distance and position along the curve for every voxel column near it.
#[derive(Default)]
struct Band {
    /// Per tile (x, z in units of `TILE` voxels): `[distance m, sample
    /// index with fraction]` for each column; distance `f32::MAX` is
    /// outside the band.
    tiles: BTreeMap<(i32, i32), Vec<[f32; 2]>>,
}

/// A spline worked out but not built: the curve, the heights it will get
/// and the ground it covers. Made by [`Session::spline_plan`].
pub struct SplinePlan {
    pub kind: SplineKind,
    pub closed: bool,
    /// Full width used, metres.
    pub width: f64,
    /// Width of the blend into the ground on each side, metres (0 for
    /// walls and fences).
    pub shoulder: f64,
    /// Points along the curve about every 0.25 m: x, built surface height
    /// (the base, for walls and fences), z.
    pub samples: Vec<[f64; 3]>,
    /// Height of the ground under each sample before building.
    pub ground: Vec<f64>,
    /// Distance along the curve of each sample, metres.
    pub along: Vec<f64>,
    /// Length of the curve, metres.
    pub length: f64,
    /// Corners [x, z] of everything the spline may touch.
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// Things worth telling the person (for example: no water material).
    pub notes: Vec<String>,
    spec: Spec,
    band: Band,
}

impl SplinePlan {
    /// Metres from the centre line at a point of the map, when the point
    /// is inside the band (shoulders included).
    pub fn distance(&self, x: f64, z: f64) -> Option<f64> {
        let (vx, vz) = ((x / VOXEL).floor() as i32, (z / VOXEL).floor() as i32);
        let t = self.band.tiles.get(&(vx.div_euclid(TILE), vz.div_euclid(TILE)))?;
        let d = t[(vx.rem_euclid(TILE) + TILE * vz.rem_euclid(TILE)) as usize][0];
        (d != f32::MAX).then_some(d as f64)
    }

    /// Square metres covered: the strip itself, and with its shoulders.
    pub fn area(&self) -> (f64, f64) {
        let (mut core, mut all) = (0usize, 0usize);
        for t in self.band.tiles.values() {
            for c in t {
                if c[0] != f32::MAX {
                    all += 1;
                    if c[0] as f64 <= self.spec.hw {
                        core += 1;
                    }
                }
            }
        }
        (core as f64 * VOXEL * VOXEL, all as f64 * VOXEL * VOXEL)
    }

    /// The steepest metre of the built surface along the curve: percent
    /// (metres climbed per 100 m) and where.
    pub fn steepest(&self) -> (f64, [f64; 3]) {
        let n = self.samples.len();
        let span = ((1.0 / STEP) as usize).min(n.saturating_sub(1)).max(1);
        let mut best = (0.0, self.samples[0]);
        let count = if self.closed { n } else { n - span };
        for i in 0..count {
            let j = (i + span) % n;
            let run = if j > i {
                self.along[j] - self.along[i]
            } else {
                self.length - self.along[i] + self.along[j]
            };
            if run < 1e-6 {
                continue;
            }
            let g = (self.samples[j][1] - self.samples[i][1]).abs() / run * 100.0;
            if g > best.0 {
                best = (g, self.samples[i]);
            }
        }
        best
    }

    /// Metres the surface climbs and drops in total, first point to last.
    pub fn climb_and_drop(&self) -> (f64, f64) {
        let (mut up, mut down) = (0.0, 0.0);
        for w in self.samples.windows(2) {
            let d = w[1][1] - w[0][1];
            if d > 0.0 {
                up += d;
            } else {
                down -= d;
            }
        }
        (up, down)
    }

    /// Surface height and distance along at a sample index with fraction.
    fn at(&self, t: f32) -> (f64, f64) {
        let n = self.samples.len();
        let i = (t.floor() as usize).min(n - 1);
        let u = (t as f64 - i as f64).clamp(0.0, 1.0);
        let j = if i + 1 < n {
            i + 1
        } else if self.closed {
            0
        } else {
            i
        };
        let sj = if j == 0 && i > 0 { self.length } else { self.along[j] };
        (
            self.samples[i][1] + (self.samples[j][1] - self.samples[i][1]) * u,
            self.along[i] + (sj - self.along[i]) * u,
        )
    }

    /// Surface height at a distance along the curve.
    fn height_along(&self, s: f64) -> f64 {
        let i = self.along.partition_point(|a| *a <= s).clamp(1, self.along.len()) - 1;
        let n = self.samples.len();
        let j = if i + 1 < n {
            i + 1
        } else if self.closed {
            0
        } else {
            i
        };
        let sj = if j == 0 && i > 0 { self.length } else { self.along[j] };
        let u = if sj > self.along[i] {
            ((s - self.along[i]) / (sj - self.along[i])).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.samples[i][1] + (self.samples[j][1] - self.samples[i][1]) * u
    }
}

/// Average each value with its neighbours `r` either side, twice.
fn smooth(v: &mut Vec<f64>, r: usize, wrap: bool) {
    let n = v.len();
    if r == 0 || n < 3 {
        return;
    }
    for _ in 0..2 {
        let get = |i: isize| -> f64 {
            if wrap {
                v[i.rem_euclid(n as isize) as usize]
            } else {
                v[i.clamp(0, n as isize - 1) as usize]
            }
        };
        let r = r as isize;
        let mut sum: f64 = (-r..=r).map(get).sum();
        let mut out = Vec::with_capacity(n);
        for i in 0..n as isize {
            out.push(sum / (2 * r + 1) as f64);
            sum += get(i + r + 1) - get(i - r);
        }
        *v = out;
    }
}

impl Session {
    fn spline_spec(&self, field: &str, run: &SplineRun, notes: &mut Vec<String>) -> ApiResult<Spec> {
        let f = |s: &str| format!("{field}.{s}");
        let kind = run.kind;
        let range = |name: &str, v: Option<f64>, default: f64, lo: f64, hi: f64| -> ApiResult<f64> {
            let v = v.unwrap_or(default);
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                return Err(ApiError::invalid(f(name), format!("{lo} to {hi} m for a {}", kind.name())));
            }
            Ok(v)
        };
        let (wlo, whi) = match kind {
            SplineKind::Wall => (VOXEL * 2.0, 8.0),
            SplineKind::Fence => (VOXEL * 2.0, 1.0),
            _ => (0.5, MAX_SPLINE_WIDTH),
        };
        let width = range("width", run.width, kind.default_width(), wlo, whi)?;
        let height = match kind {
            SplineKind::Wall => range("height", run.height, 3.0, 0.25, 16.0)?,
            SplineKind::Fence => range("height", run.height, 1.2, 0.5, 4.0)?,
            _ => 0.0,
        };
        let depth = match kind {
            SplineKind::Trench | SplineKind::River => range("depth", run.depth, 1.5, 0.25, 8.0)?,
            _ => 0.0,
        };
        let post_spacing = match kind {
            SplineKind::Fence => range("post_spacing", run.post_spacing, 2.0, 0.5, 16.0)?,
            _ => 2.0,
        };
        let mats = self.materials();
        let mut material = run.material.as_ref().map(|m| mats.resolve(&f("material"), m)).transpose()?;
        if kind == SplineKind::River
            && let Some(m) = material
            && !self.liquids().is(m)
        {
            notes.push(format!(
                "'{}' is not a liquid, so characters will walk on this river instead of swimming; leave `material` out for water, or define the material with liquid = true",
                mats.label(m)
            ));
        }
        let edge = run
            .edge_material
            .as_ref()
            .map(|m| mats.resolve(&f("edge_material"), m))
            .transpose()?;
        if material.is_none() {
            material = match kind {
                // The built-in water (or the project's own material of
                // that name, from before water was built in).
                SplineKind::River => Some(mats.resolve("material", &MaterialRef::Name("water".into())).unwrap_or(id::WATER)),
                _ => kind
                    .default_material()
                    .map(|n| mats.resolve(&f("material"), &MaterialRef::Name(n.into())))
                    .transpose()?,
            };
        }
        let hw = width * 0.5;
        let (shoulder, clearance) = match kind {
            SplineKind::Road => (2.0, 4.0),
            SplineKind::Path => (1.0, 3.0),
            SplineKind::Trench => (1.0, 3.0),
            SplineKind::River => (1.5, 3.0),
            SplineKind::Wall | SplineKind::Fence => (0.0, 0.0),
        };
        Ok(Spec {
            kind,
            hw,
            shoulder,
            height,
            depth,
            clearance,
            material,
            edge,
            post_spacing,
        })
    }

    /// Check a spline and work out its curve, heights and footprint,
    /// without changing the world.
    pub fn spline_plan(&self, field: &str, run: &SplineRun) -> ApiResult<SplinePlan> {
        let f = |s: &str| format!("{field}.{s}");
        let n = run.points.len();
        if !(2..=MAX_SPLINE_POINTS).contains(&n) {
            return Err(ApiError::invalid(
                f("points"),
                format!("give 2 to {MAX_SPLINE_POINTS} points, got {n}"),
            ));
        }
        if run.closed && n < 3 {
            return Err(ApiError::invalid(f("closed"), "a loop needs at least 3 points"));
        }
        for (i, p) in run.points.iter().enumerate() {
            crate::ops::finite3_pub(&format!("{field}.points[{i}]"), *p)?;
        }
        let near = |a: &[f64; 3], b: &[f64; 3]| DVec2::new(a[0] - b[0], a[2] - b[2]).length() < 0.1;
        for i in 1..n {
            if near(&run.points[i - 1], &run.points[i]) {
                return Err(ApiError::invalid(
                    format!("{field}.points[{i}]"),
                    "is on top of the point before it; keep points at least 0.1 m apart on the map",
                ));
            }
        }
        if run.closed && near(&run.points[0], &run.points[n - 1]) {
            return Err(ApiError::invalid(
                f("points"),
                "the last point is on top of the first; with closed the loop is joined for you, so leave the repeat out",
            ));
        }
        // A cheap first check so a huge request fails before any work.
        let mut straight = 0.0;
        for i in 1..n {
            straight += DVec2::new(run.points[i][0] - run.points[i - 1][0], run.points[i][2] - run.points[i - 1][2]).length();
        }
        let too_long = |len: f64| {
            ApiError::new(
                ErrorCode::LimitExceeded,
                format!("the curve is {len:.0} m long; one spline builds up to {MAX_SPLINE_LENGTH} m"),
            )
            .with_field(f("points"))
            .with_hint("split it into several splines that share an end point")
        };
        if straight > MAX_SPLINE_LENGTH {
            return Err(too_long(straight));
        }
        let mut notes = Vec::new();
        let spec = self.spline_spec(field, run, &mut notes)?;

        let curve = sample_curve(&run.points, run.closed, STEP);
        let count = curve.len();
        let mut along = Vec::with_capacity(count);
        let mut length = 0.0;
        for i in 0..count {
            along.push(length);
            let j = if i + 1 < count {
                i + 1
            } else if run.closed {
                0
            } else {
                break;
            };
            length += DVec2::new(curve[j][0] - curve[i][0], curve[j][2] - curve[i][2]).length();
        }
        if length > MAX_SPLINE_LENGTH {
            return Err(too_long(length));
        }
        if length < 0.5 {
            return Err(ApiError::invalid(f("points"), "the curve is shorter than 0.5 m"));
        }

        // Heights: the ground under the curve about every metre, smoothed
        // along the curve so the surface has no bumps or steps.
        let every = (1.0 / STEP) as usize;
        let mut idx: Vec<usize> = (0..count).step_by(every).collect();
        if *idx.last().unwrap() != count - 1 {
            idx.push(count - 1);
        }
        let pts: Vec<[f64; 2]> = idx.iter().map(|&i| [curve[i][0], curve[i][2]]).collect();
        let hs: Vec<Option<f64>> = self.ground_heights(&pts)?;
        let given: Vec<f64> = curve.iter().map(|p| p[1]).collect();
        let (ground, surface) = match hs.iter().flatten().next().copied() {
            Some(first) => {
                let mut last = first;
                let hs: Vec<f64> = hs
                    .into_iter()
                    .map(|h| {
                        last = h.unwrap_or(last);
                        last
                    })
                    .collect();
                let mut ground = Vec::with_capacity(count);
                for i in 0..count {
                    let k = (i / every).min(idx.len() - 1);
                    let k1 = (k + 1).min(idx.len() - 1);
                    let u = if idx[k1] > idx[k] {
                        (i - idx[k]) as f64 / (idx[k1] - idx[k]) as f64
                    } else {
                        0.0
                    };
                    ground.push(hs[k] + (hs[k1] - hs[k]) * u.clamp(0.0, 1.0));
                }
                if run.follow_ground {
                    let metres = match spec.kind {
                        SplineKind::Road | SplineKind::River => 4.0,
                        SplineKind::Path | SplineKind::Trench => 2.0,
                        SplineKind::Wall | SplineKind::Fence => 1.0,
                    };
                    let mut surface = ground.clone();
                    smooth(&mut surface, (metres / STEP) as usize, run.closed);
                    (ground, surface)
                } else {
                    (ground, given)
                }
            }
            None if run.follow_ground => {
                return Err(ApiError::precondition("there is no ground under the curve")
                    .with_field(f("points"))
                    .with_hint("move the points over land, or set follow_ground to false and give each point its height"));
            }
            None => (given.clone(), given),
        };
        let samples: Vec<[f64; 3]> = curve.iter().zip(&surface).map(|(p, y)| [p[0], *y, p[2]]).collect();

        // The band: for every voxel column near the curve, how far it is
        // from the centre line and where along the curve it sits.
        let reach = match spec.kind {
            SplineKind::Fence => spec.hw.max(VOXEL),
            _ => spec.hw + spec.shoulder,
        };
        let mut band = Band::default();
        let segs = if run.closed { count } else { count - 1 };
        let (mut lo, mut hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
        // The pieces of the curve that reach each tile, in order; then
        // every tile on its own (tiles side by side): a column keeps the
        // nearest piece, the earliest on a tie, as when the pieces are
        // gone through once for the whole band.
        let mut reach_tiles: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        let ends = |i: usize| {
            let j = (i + 1) % count;
            (DVec2::new(samples[i][0], samples[i][2]), DVec2::new(samples[j][0], samples[j][2]))
        };
        let columns = |a: DVec2, b: DVec2| {
            (
                ((a.min(b) - reach) / VOXEL).floor().as_ivec2(),
                ((a.max(b) + reach) / VOXEL).floor().as_ivec2(),
            )
        };
        for i in 0..segs {
            let (a, b) = ends(i);
            lo = lo.min(a.min(b) - reach);
            hi = hi.max(a.max(b) + reach);
            let (c0, c1) = columns(a, b);
            for tz in c0.y.div_euclid(TILE)..=c1.y.div_euclid(TILE) {
                for tx in c0.x.div_euclid(TILE)..=c1.x.div_euclid(TILE) {
                    reach_tiles.entry((tx, tz)).or_default().push(i);
                }
            }
        }
        let keys: Vec<(&(i32, i32), &Vec<usize>)> = reach_tiles.iter().collect();
        let tiles = crate::par::map(keys.len(), |k| {
            let (&(tx, tz), pieces) = keys[k];
            let mut tile = vec![[f32::MAX, 0.0]; (TILE * TILE) as usize];
            for &i in pieces {
                let (a, b) = ends(i);
                let ab = b - a;
                let len2 = ab.length_squared();
                let (c0, c1) = columns(a, b);
                for z in c0.y.max(tz * TILE)..=c1.y.min(tz * TILE + TILE - 1) {
                    for x in c0.x.max(tx * TILE)..=c1.x.min(tx * TILE + TILE - 1) {
                        let c = DVec2::new((x as f64 + 0.5) * VOXEL, (z as f64 + 0.5) * VOXEL);
                        let u = if len2 > 1e-12 {
                            ((c - a).dot(ab) / len2).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let d = (c - (a + ab * u)).length();
                        let cell = &mut tile[((x - tx * TILE) + TILE * (z - tz * TILE)) as usize];
                        if d <= reach && (d as f32) < cell[0] {
                            *cell = [d as f32, i as f32 + u as f32];
                        }
                    }
                }
            }
            tile
        });
        for ((key, _), tile) in keys.iter().zip(tiles) {
            band.tiles.insert(**key, tile);
        }
        band.tiles.retain(|_, t| t.iter().any(|c| c[0] != f32::MAX));
        Ok(SplinePlan {
            kind: spec.kind,
            closed: run.closed,
            width: spec.hw * 2.0,
            shoulder: spec.shoulder,
            samples,
            ground,
            along,
            length,
            min: lo.to_array(),
            max: hi.to_array(),
            notes,
            spec,
            band,
        })
    }

    /// Bake a spline op into stamps, one per 8 m square of its band.
    pub(crate) fn spline_bake(&self, field: &str, run: &SplineRun) -> ApiResult<Vec<StoredOp>> {
        let plan = self.spline_plan(field, run)?;
        let (_, source, edits) = self.world_source()?;
        // A tile reads and changes only its own columns, so tiles are
        // worked out side by side, a few at a time, and stored in order.
        let tiles: Vec<_> = plan.band.tiles.iter().collect();
        let mut ops = Vec::new();
        let threads = crate::par::threads();
        let liquids = self.liquids();
        for batch in tiles.chunks(threads * 2) {
            let baked = crate::par::map_on(threads, batch.len(), |i| {
                spline_tile(&source, field, &plan, liquids, *batch[i].0, batch[i].1)
            });
            for stamp in baked {
                let Some((model, origin)) = stamp? else { continue };
                let (hash, _) = self.models.put_prepared(model)?;
                let op = StoredOp::Stamp {
                    model: hash,
                    origin,
                    turns: 0,
                    mirror: false,
                    carve_air: true,
                };
                // Later ops in the batch see what was built.
                edits.push(op.to_edit(&self.models)?);
                ops.push(op);
            }
        }
        Ok(ops)
    }
}

/// One 8 m square of a spline: the stamp of the voxels it changes and
/// where it goes.
fn spline_tile(
    source: &std::sync::Arc<dyn voxel_gen::ChunkSource>,
    field: &str,
    plan: &SplinePlan,
    liquids: voxel_core::materials::Liquids,
    (tx, tz): (i32, i32),
    cells: &[[f32; 2]],
) -> ApiResult<Option<(crate::models::Prepared, [i32; 3])>> {
    {
        let spec = &plan.spec;
        let cell = |x: i32, z: i32| cells[(x + TILE * z) as usize];
        // The part of the tile the band covers, and its surface heights.
        let (mut x0, mut x1, mut z0, mut z1) = (TILE, -1, TILE, -1);
        let (mut p_lo, mut p_hi) = (f64::MAX, f64::MIN);
        for z in 0..TILE {
            for x in 0..TILE {
                let c = cell(x, z);
                if c[0] == f32::MAX {
                    continue;
                }
                (x0, x1, z0, z1) = (x0.min(x), x1.max(x), z0.min(z), z1.max(z));
                let p = plan.at(c[1]).0;
                p_lo = p_lo.min(p);
                p_hi = p_hi.max(p);
            }
        }
        if x1 < 0 {
            return Ok(None);
        }
        let (sx, sz) = (x1 - x0 + 1, z1 - z0 + 1);
        let shaping = spec.kind.shapes_ground();
        let (below, above) = if shaping {
            (spec.depth + FILL_DEPTH + 0.5, spec.clearance)
        } else {
            // Walls and posts reach down to the ground on slopes.
            (5.0, spec.height + 1.0)
        };
        let y0 = ((p_lo - below) / VOXEL).floor() as i32;
        let mut y1 = ((p_hi + above) / VOXEL).ceil() as i32 + 1;
        let fits = |sy: i32| sx as usize * sy as usize * sz as usize <= voxel_gen::MAX_MODEL_VOXELS && sy <= voxel_gen::MAX_MODEL_EDGE;
        if !fits(y1 - y0) {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                "the curve climbs too much within a few metres to build in one go",
            )
            .with_field(format!("{field}.points"))
            .with_hint("use gentler heights, or split the spline at the steep part"));
        }
        let origin = IVec3::new(tx * TILE + x0, y0, tz * TILE + z0);
        let mut sampler = Sampler::new(source.clone(), 0);
        let dirt = id::DIRT;
        // Ground taller than the space cleared above a road is read (and
        // cut) further up, 8 m at a time.
        let mut grown = 0;
        loop {
            let sy = y1 - y0;
            let idx = |x: i32, y: i32, z: i32| (x + sx * (y + sy * z)) as usize;
            let mut block = vec![0u16; (sx * sy * sz) as usize];
            for z in 0..sz {
                for x in 0..sx {
                    if cell(x0 + x, z0 + z)[0] == f32::MAX {
                        continue;
                    }
                    for y in 0..sy {
                        block[idx(x, y, z)] = sampler.voxel(origin + IVec3::new(x, y, z));
                    }
                }
            }
            let may_grow = shaping && grown < 6 && fits(sy + 128);
            let mut ceiling = false;
            let mut out = vec![MODEL_KEEP; block.len()];
            let (mut c_lo, mut c_hi) = (sy, -1);
            let mut col = vec![0u16; sy as usize];
            // Voxel index (in the block) of the top solid voxel of a
            // surface at height `h` metres.
            let top_of = |h: f64| (h / VOXEL).round() as i32 - 1 - y0;
            'columns: for z in 0..sz {
                for x in 0..sx {
                    let c = cell(x0 + x, z0 + z);
                    if c[0] == f32::MAX {
                        continue;
                    }
                    let d = c[0] as f64;
                    let (p, s) = plan.at(c[1]);
                    for y in 0..sy {
                        col[y as usize] = block[idx(x, y, z)];
                    }
                    let solid = |col: &[u16], y: i32| y >= 0 && y < sy && liquids.solid(col[y as usize]);
                    let put = |col: &mut [u16], y: i32, m: u16| {
                        if y >= 0 && y < sy {
                            col[y as usize] = m;
                        }
                    };
                    let pv = top_of(p).clamp(0, sy - 1);
                    match spec.kind {
                        SplineKind::Road | SplineKind::Path | SplineKind::Trench | SplineKind::River => {
                            // Ground joined to the surface level and
                            // reaching the top of the block: read higher.
                            let mut top = None;
                            if solid(&col, pv) {
                                let mut y = pv;
                                while solid(&col, y + 1) {
                                    y += 1;
                                }
                                if y == sy - 1 && may_grow {
                                    ceiling = true;
                                    break 'columns;
                                }
                                top = Some(y);
                            } else if d > spec.hw {
                                top = (0..pv).rev().find(|&y| solid(&col, y));
                            }
                            if d <= spec.hw {
                                // Trenches and rivers: a flat bed with
                                // banks sloping up to the edges.
                                let off = if spec.depth > 0.0 {
                                    let run = spec.depth.min(spec.hw * 0.6).max(VOXEL);
                                    -spec.depth * ((spec.hw - d) / run).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let t = top_of(p + off);
                                let water = if spec.kind == SplineKind::River { spec.material } else { None };
                                let level = top_of(p - FREEBOARD);
                                for y in (t + 1).max(0)..sy {
                                    put(&mut col, y, if y <= level { water.unwrap_or(0) } else { 0 });
                                }
                                let surface = match spec.kind {
                                    SplineKind::River => spec.edge,
                                    SplineKind::Trench => spec.material,
                                    _ => {
                                        let strip = (spec.hw * 0.25).clamp(VOXEL * 2.0, 0.5);
                                        if d > spec.hw - strip {
                                            spec.edge.or(spec.material)
                                        } else {
                                            spec.material
                                        }
                                    }
                                };
                                if !solid(&col, t) {
                                    let deep = (FILL_DEPTH / VOXEL) as i32;
                                    match (t - deep..t).rev().find(|&y| solid(&col, y)) {
                                        // A hollow: fill it with dirt.
                                        Some(g) => {
                                            for y in g + 1..=t {
                                                put(&mut col, y, dirt);
                                            }
                                        }
                                        // A gap: bridge it with a slab.
                                        None => {
                                            for y in t - 7..=t {
                                                put(&mut col, y, surface.unwrap_or(dirt));
                                            }
                                        }
                                    }
                                }
                                if let Some(m) = surface {
                                    for y in t - 3..=t {
                                        if solid(&col, y) {
                                            put(&mut col, y, m);
                                        }
                                    }
                                }
                            } else if let Some(top) = top {
                                // Shoulder: from the surface level at the
                                // edge back to the ground as it was.
                                let skin = col[top as usize];
                                let top_h = (top + 1 + y0) as f64 * VOXEL;
                                let e = smoothstep((d - spec.hw) / spec.shoulder.max(VOXEL));
                                let t = top_of(p + (top_h - p) * e);
                                if top > t {
                                    for y in t + 1..=top {
                                        put(&mut col, y, 0);
                                    }
                                    for y in t - 2..=t {
                                        if solid(&col, y) {
                                            put(&mut col, y, skin);
                                        }
                                    }
                                } else {
                                    for y in top + 1..=t {
                                        put(&mut col, y, if y > t - 3 { skin } else { dirt });
                                    }
                                }
                            }
                        }
                        SplineKind::Wall => {
                            let m = spec.material.unwrap_or(id::CONCRETE);
                            let t = top_of(p + spec.height);
                            let mut y = t;
                            // Half a metre into the ground, then on down
                            // until it stands on something.
                            while y >= 0 && (y > pv - 8 || !solid(&col, y)) {
                                put(&mut col, y, if y > t - 4 { spec.edge.unwrap_or(m) } else { m });
                                y -= 1;
                            }
                        }
                        SplineKind::Fence => {
                            let m = spec.material.unwrap_or(id::BARK);
                            let posts = (plan.length / spec.post_spacing).round().max(1.0);
                            let gap = plan.length / posts;
                            let post = (s / gap).round();
                            if (s - post * gap).abs() <= spec.hw {
                                let base = plan.height_along(if plan.closed {
                                    (post * gap).rem_euclid(plan.length)
                                } else {
                                    post * gap
                                });
                                let foot = top_of(base);
                                let mut y = top_of(base + spec.height);
                                while y >= 0 && (y > foot - 8 || !solid(&col, y)) {
                                    put(&mut col, y, spec.edge.unwrap_or(m));
                                    y -= 1;
                                }
                            } else if d <= VOXEL {
                                for h in [0.4, 0.8] {
                                    let y = top_of(p + spec.height * h);
                                    put(&mut col, y, m);
                                    put(&mut col, y + 1, m);
                                }
                            }
                        }
                    }
                    for y in 0..sy {
                        if col[y as usize] != block[idx(x, y, z)] {
                            out[idx(x, y, z)] = col[y as usize];
                            c_lo = c_lo.min(y);
                            c_hi = c_hi.max(y);
                        }
                    }
                }
            }
            if ceiling {
                y1 += 128;
                grown += 1;
                continue;
            }
            if c_hi < 0 {
                return Ok(None);
            }
            c_hi = (c_hi + AIR_ABOVE).min(sy - 1);
            air_above(&mut out, IVec3::new(sx, sy, sz), |v| block[idx(v.x, v.y, v.z)] == 0);
            // Keep only the layers that changed.
            let ny = c_hi - c_lo + 1;
            let mut trimmed = Vec::with_capacity((sx * ny * sz) as usize);
            for z in 0..sz {
                for y in c_lo..=c_hi {
                    trimmed.extend_from_slice(&out[idx(0, y, z)..idx(0, y, z) + sx as usize]);
                }
            }
            let model =
                VoxelModel::new(IVec3::new(sx, ny, sz), trimmed).ok_or_else(|| ApiError::internal("spline block out of model limits"))?;
            return Ok(Some((crate::models::Prepared::new(model), [origin.x, y0 + c_lo, origin.z])));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_passes_through_its_points() {
        let pts = [[0.0, 0.0, 0.0], [10.0, 1.0, 0.0], [10.0, 2.0, 10.0], [0.0, 0.0, 10.0]];
        let c = sample_curve(&pts, false, 0.25);
        assert_eq!(c[0], pts[0]);
        assert_eq!(*c.last().unwrap(), pts[3]);
        for p in &pts {
            let near = c.iter().any(|q| (DVec3::from_array(*q) - DVec3::from_array(*p)).length() < 1e-9);
            assert!(near, "curve misses {p:?}");
        }
        // Samples are close together and the curve is smooth.
        for w in c.windows(2) {
            let d = (DVec3::from_array(w[1]) - DVec3::from_array(w[0])).length();
            assert!(d < 0.5, "gap {d}");
        }
        // A loop comes back round without repeating the first point.
        let l = sample_curve(&pts, true, 0.25);
        assert!(l.len() > c.len());
        let gap = (DVec3::from_array(*l.last().unwrap()) - DVec3::from_array(l[0])).length();
        assert!(gap > 0.0 && gap < 0.5);
        // Too few points come back as they are.
        assert_eq!(sample_curve(&pts[..1], false, 0.25), vec![pts[0]]);
    }

    #[test]
    fn smoothing_keeps_flat_flat_and_rounds_a_step() {
        let mut flat = vec![3.0; 20];
        smooth(&mut flat, 4, false);
        assert!(flat.iter().all(|v| (*v - 3.0).abs() < 1e-9));
        let mut step: Vec<f64> = (0..40).map(|i| if i < 20 { 0.0 } else { 1.0 }).collect();
        smooth(&mut step, 4, false);
        assert!(step.windows(2).all(|w| w[1] >= w[0] - 1e-12 && w[1] - w[0] < 0.2));
        assert!(step[0].abs() < 1e-9 && (step[39] - 1.0).abs() < 1e-9);
    }
}
