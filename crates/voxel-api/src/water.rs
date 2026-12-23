//! Water: the `fill_water` edit. It floods a hollow from a point up to a
//! level, the way water would settle, inside a bounded box. Like the other
//! world-reading ops it is baked into stamps when committed, so replay is
//! exact and never floods again.
//!
//! Water is ordinary voxels of a liquid material: it does not flow, and it
//! lets one see in, less the deeper it is (its material's transparency). What makes it water is
//! that collision, path finding, rays and ground queries pass through it
//! (see `Materials::liquids`).

use std::collections::BTreeMap;

use glam::IVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::format::cell512;
use voxel_gen::{MODEL_KEEP, VoxelModel};

use crate::error::{ApiError, ApiResult};
use crate::limits::VOXEL;
use crate::materials::MaterialRef;
use crate::ops::{StoredOp, Vec3m};
use crate::query::Sampler;
use crate::session::{Cancel, Session};

/// Largest side of the box a fill may cover, metres.
pub const MAX_WATER_SIDE: f64 = 64.0;
/// Deepest a fill reaches below its level, metres.
pub const MAX_WATER_DEPTH: f64 = 32.0;
const DEFAULT_SIDE: f64 = 32.0;
const DEFAULT_DEPTH: f64 = 8.0;
/// Stamps cover squares this many voxels on a side (8 m).
const TILE: i32 = 128;

/// Fill a hollow with water: flood from `at` through air, sideways and
/// down, up to `level`, stopping at solid voxels. The flood must stay
/// inside a box (`size` wide around `at`, `depth` deep below `level`); if
/// it would run out, nothing is placed and the error says where.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FillWater {
    /// A point in the open hollow: over the pond's deepest part, at or
    /// above the bed. Above `level` is fine (the flood starts below it).
    pub at: Vec3m,
    /// Height of the water surface, metres. Left out: the height of `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f64>,
    /// Sides [x, z] of the box the water must stay in, centred on `at`,
    /// metres (default [32, 32], at most 64 each).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
    /// How far below `level` the box reaches, metres (default 8, at most
    /// 32).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// A liquid material (default "water"; a project material defined
    /// with liquid = true works too, for lava or a swamp).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialRef>,
}

/// Where a fill would run out of its box.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Leak {
    /// The first voxel outside the box the water reaches, metres.
    pub point: Vec3m,
    /// The side of the box: "+x", "-x", "+z", "-z" or "bottom".
    pub side: String,
    /// What to change, in words.
    pub fix: String,
}

/// What a fill would do (the dry run), or did.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WaterPlan {
    /// False if the water would leak out of the box (`leak` says where):
    /// the edit op would be refused.
    pub fits: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leak: Option<Leak>,
    /// Air voxels that would become water.
    pub voxels: u64,
    /// Voxels in the flood that are liquid already.
    pub already_liquid: u64,
    /// Water added, cubic metres.
    pub volume_m3: f64,
    /// Area of the water seen from above, square metres.
    pub surface_m2: f64,
    /// The surface height used (snapped to the voxel grid), metres.
    pub level: f64,
    /// Deepest water, metres.
    pub deepest_m: f64,
    /// Corners of what the water covers, metres.
    pub min: Vec3m,
    pub max: Vec3m,
    /// Corners of the box the flood was kept in, metres.
    pub box_min: Vec3m,
    pub box_max: Vec3m,
    pub material: String,
    /// Things worth telling the person.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(skip)]
    material_id: u16,
    /// Flooded runs per stamp tile: (x, z, lowest row, highest row), in
    /// level-0 voxels.
    #[serde(skip)]
    runs: BTreeMap<(i32, i32), Vec<[i32; 4]>>,
}

/// One column's open (air or liquid) stretch of rows.
#[derive(Clone, Copy)]
struct Run {
    y0: i32,
    y1: i32,
    /// Air voxels in it.
    air: u32,
    flooded: bool,
}

impl Session {
    /// Work out a `fill_water` without changing anything: how much water,
    /// where, and whether it stays in its box. A leak is reported in the
    /// plan (`fits` false), not as an error; bad arguments are errors.
    pub fn water_plan(&self, field: &str, f: &FillWater, cancel: &Cancel) -> ApiResult<WaterPlan> {
        let fl = |s: &str| format!("{field}.{s}");
        let at = crate::ops::finite3_pub(&fl("at"), f.at)?;
        let level = f.level.unwrap_or(at.y);
        crate::ops::finite3_pub(&fl("level"), [0.0, level, 0.0]).map_err(|e| e.with_field(fl("level")))?;
        let size = f.size.unwrap_or([DEFAULT_SIDE; 2]);
        for (i, s) in size.iter().enumerate() {
            if !(s.is_finite() && (1.0..=MAX_WATER_SIDE).contains(s)) {
                return Err(
                    ApiError::invalid(format!("{}[{i}]", fl("size")), format!("must be 1 to {MAX_WATER_SIDE} m, got {s}")).with_hint(
                        "for a bigger lake fill it in parts, each closed off by a bank, or use the terrain's own shape and several fills",
                    ),
                );
            }
        }
        let depth = f.depth.unwrap_or(DEFAULT_DEPTH);
        if !(depth.is_finite() && (0.25..=MAX_WATER_DEPTH).contains(&depth)) {
            return Err(ApiError::invalid(
                fl("depth"),
                format!("must be 0.25 to {MAX_WATER_DEPTH} m, got {depth}"),
            ));
        }
        let mats = self.materials();
        let material = match &f.material {
            Some(m) => mats.resolve(&fl("material"), m)?,
            None => mats
                .resolve("material", &MaterialRef::Name("water".into()))
                .unwrap_or(voxel_core::materials::id::WATER),
        };
        let liquids = self.liquids();
        if !liquids.is(material) {
            return Err(
                ApiError::invalid(fl("material"), format!("'{}' is not a liquid", mats.label(material))).with_hint(
                    "use \"water\", or a project material made with material_define and liquid = true; for solid material use the fill op",
                ),
            );
        }

        // The box, in voxels: rows `bottom..=top` hold water.
        let top = (level / VOXEL).round() as i32 - 1;
        let rows = (depth / VOXEL).ceil() as i32;
        let bottom = top - rows + 1;
        let c = (at / VOXEL).floor().as_ivec3();
        let half = [
            ((size[0] * 0.5) / VOXEL).round().max(1.0) as i32,
            ((size[1] * 0.5) / VOXEL).round().max(1.0) as i32,
        ];
        let (x0, z0) = (c.x - half[0], c.z - half[1]);
        let (nx, nz) = (half[0] * 2, half[1] * 2);
        let metres = |v: IVec3| (v.as_dvec3() * VOXEL).to_array();
        let mut plan = WaterPlan {
            fits: true,
            leak: None,
            voxels: 0,
            already_liquid: 0,
            volume_m3: 0.0,
            surface_m2: 0.0,
            level: (top + 1) as f64 * VOXEL,
            deepest_m: 0.0,
            min: [0.0; 3],
            max: [0.0; 3],
            box_min: metres(IVec3::new(x0, bottom, z0)),
            box_max: metres(IVec3::new(x0 + nx, top + 1, z0 + nz)),
            material: mats.label(material),
            notes: Vec::new(),
            material_id: material,
            runs: BTreeMap::new(),
        };

        let (_, source, _) = self.world_source()?;
        let mut sampler = Sampler::new(source, 0);
        // Open runs of each column looked at so far. One row below the
        // box is read too: a run reaching it leaks through the bottom.
        let mut columns: Vec<Option<Vec<Run>>> = vec![None; (nx * nz) as usize];
        let read = |sampler: &mut Sampler, x: i32, z: i32| -> Vec<Run> {
            let mut runs: Vec<Run> = Vec::new();
            let mut open = false;
            let lo = bottom - 1;
            for by in lo.div_euclid(8)..=top.div_euclid(8) {
                let b = IVec3::new(x.div_euclid(8), by, z.div_euclid(8));
                let brick = sampler.brick(b);
                for ly in 0..8 {
                    let y = by * 8 + ly;
                    if y < lo || y > top {
                        continue;
                    }
                    let m = brick[cell512(x.rem_euclid(8) as u32, ly as u32, z.rem_euclid(8) as u32) as usize];
                    if liquids.solid(m) {
                        open = false;
                        continue;
                    }
                    if !open {
                        runs.push(Run {
                            y0: y,
                            y1: y,
                            air: 0,
                            flooded: false,
                        });
                        open = true;
                    }
                    let r = runs.last_mut().expect("just pushed");
                    r.y1 = y;
                    r.air += u32::from(m == 0);
                }
            }
            runs
        };

        // Where the flood starts: at `at`, or straight below it at the
        // surface row when `at` is above the level.
        let start_row = c.y.min(top);
        if start_row < bottom {
            return Err(ApiError::invalid(
                fl("at"),
                format!("is {:.2} m below the level, deeper than the box ({depth} m)", level - at.y),
            )
            .with_hint("give a larger depth (up to 32), a lower level, or a point nearer the surface"));
        }
        let idx = |x: i32, z: i32| ((x - x0) + nx * (z - z0)) as usize;
        let first = read(&mut sampler, c.x, c.z);
        let Some(start) = first.iter().position(|r| r.y0 <= start_row && start_row <= r.y1) else {
            let ground = self.ground_height(&[[at.x, at.z]], cancel)?[0].height;
            let what = match ground {
                Some(g) if g > plan.level => format!(
                    "the ground at `at` is {g:.2} m high, above the water level {:.2} m: there is no hollow to fill there",
                    plan.level
                ),
                _ => "`at` is inside solid ground".to_string(),
            };
            return Err(ApiError::invalid(fl("at"), what).with_hint(
                "put `at` over the open hollow (ground_height gives the bed there) and `level` above the bed and below the banks; carve or sculpt a hollow first if there is none",
            ));
        };
        columns[idx(c.x, c.z)] = Some(first);
        columns[idx(c.x, c.z)].as_mut().expect("set")[start].flooded = true;
        let mut stack = vec![(c.x, c.z, start)];
        let (mut lo, mut hi) = (IVec3::splat(i32::MAX), IVec3::splat(i32::MIN));
        let mut surface = vec![false; (nx * nz) as usize];
        let mut n = 0u32;
        'flood: while let Some((x, z, ri)) = stack.pop() {
            n += 1;
            if n.is_multiple_of(4096) {
                cancel.check()?;
            }
            let run = columns[idx(x, z)].as_ref().expect("flooded columns are read")[ri];
            if run.y0 < bottom {
                plan.leak = Some(Leak {
                    point: metres(IVec3::new(x, bottom - 1, z)),
                    side: "bottom".into(),
                    fix: format!(
                        "the hollow is deeper than the box ({depth} m below the level): give a larger depth (up to {MAX_WATER_DEPTH}), or it is a shaft or cave to close off first"
                    ),
                });
                break 'flood;
            }
            plan.voxels += run.air as u64;
            plan.already_liquid += (run.y1 - run.y0 + 1) as u64 - run.air as u64;
            lo = lo.min(IVec3::new(x, run.y0, z));
            hi = hi.max(IVec3::new(x, run.y1, z));
            surface[idx(x, z)] = true;
            plan.deepest_m = plan.deepest_m.max((top - run.y0 + 1) as f64 * VOXEL);
            plan.runs
                .entry((x.div_euclid(TILE), z.div_euclid(TILE)))
                .or_default()
                .push([x, z, run.y0, run.y1]);
            for (dx, dz, side) in [(1, 0, "+x"), (-1, 0, "-x"), (0, 1, "+z"), (0, -1, "-z")] {
                let (ax, az) = (x + dx, z + dz);
                let outside = ax < x0 || ax >= x0 + nx || az < z0 || az >= z0 + nz;
                if outside {
                    // Out of the box: a leak if it is open there.
                    let open = (run.y0..=run.y1)
                        .rev()
                        .find(|&y| !liquids.solid(sampler.voxel(IVec3::new(ax, y, az))));
                    if let Some(y) = open {
                        plan.leak = Some(Leak {
                            point: metres(IVec3::new(ax, y, az)),
                            side: side.into(),
                            fix: format!(
                                "the ground on the {side} side is open down to {:.2} m, below the level {:.2} m: lower `level` under the lowest bank, raise the bank there (fill or sculpt), or, if the hollow simply is wider, give a larger `size` (up to {MAX_WATER_SIDE} m) or move `at`",
                                y as f64 * VOXEL,
                                plan.level
                            ),
                        });
                        break 'flood;
                    }
                    continue;
                }
                let i = idx(ax, az);
                if columns[i].is_none() {
                    columns[i] = Some(read(&mut sampler, ax, az));
                }
                for (k, r) in columns[i].as_mut().expect("read").iter_mut().enumerate() {
                    if !r.flooded && r.y0 <= run.y1 && run.y0 <= r.y1 {
                        r.flooded = true;
                        stack.push((ax, az, k));
                    }
                }
            }
        }
        cancel.check()?;
        plan.fits = plan.leak.is_none();
        plan.volume_m3 = plan.voxels as f64 * VOXEL * VOXEL * VOXEL;
        plan.surface_m2 = surface.iter().filter(|s| **s).count() as f64 * VOXEL * VOXEL;
        if hi.x >= lo.x {
            plan.min = metres(lo);
            plan.max = metres(hi + IVec3::ONE);
        }
        if !plan.fits {
            plan.runs.clear();
            plan.notes
                .push("the counts are of the part flooded before the leak was found, not of a finished fill".into());
        } else if plan.voxels == 0 {
            plan.notes
                .push("the hollow is already full up to this level: the fill would change nothing".into());
        } else if plan.deepest_m < 0.5 {
            plan.notes
                .push("the water is under 0.5 m deep everywhere: characters wade through it rather than swim".into());
        }
        Ok(plan)
    }

    /// Bake a `fill_water` op into stamps, one per 8 m square of water.
    pub(crate) fn water_bake(&self, field: &str, f: &FillWater) -> ApiResult<Vec<StoredOp>> {
        let plan = self.water_plan(field, f, &Cancel::default())?;
        if let Some(l) = &plan.leak {
            return Err(ApiError::precondition(format!(
                "the water would leak out of its box at [{:.2}, {:.2}, {:.2}] ({} side), so nothing was filled",
                l.point[0], l.point[1], l.point[2], l.side
            ))
            .with_field(format!("{field}.level"))
            .with_hint(format!("{}; water_preview shows the same check without changing anything", l.fix)));
        }
        if plan.voxels == 0 {
            return Err(
                ApiError::precondition("the hollow at `at` is already full of liquid up to this level; nothing to fill")
                    .with_field(format!("{field}.level"))
                    .with_hint("raise `level`, or undo the earlier fill first"),
            );
        }
        let mut ops = Vec::new();
        for (&(tx, tz), runs) in &plan.runs {
            let (mut lo, mut hi) = (IVec3::splat(i32::MAX), IVec3::splat(i32::MIN));
            for &[x, z, y0, y1] in runs {
                lo = lo.min(IVec3::new(x, y0, z));
                hi = hi.max(IVec3::new(x, y1, z));
            }
            debug_assert!(lo.x >= tx * TILE && hi.x < (tx + 1) * TILE && lo.z >= tz * TILE && hi.z < (tz + 1) * TILE);
            let size = hi - lo + IVec3::ONE;
            let mut voxels = vec![MODEL_KEEP; (size.x * size.y * size.z) as usize];
            for &[x, z, y0, y1] in runs {
                for y in y0..=y1 {
                    let l = IVec3::new(x, y, z) - lo;
                    voxels[(l.x + size.x * (l.y + size.y * l.z)) as usize] = plan.material_id;
                }
            }
            let model = VoxelModel::new(size, voxels).ok_or_else(|| ApiError::internal("water block out of model limits"))?;
            let (hash, _) = self.models.put(model)?;
            let op = StoredOp::Stamp {
                model: hash,
                origin: lo.to_array(),
                turns: 0,
                mirror: false,
                carve_air: false,
            };
            // Later ops in the batch see the water.
            self.world_source()?.2.push(op.to_edit(&self.models)?);
            ops.push(op);
        }
        Ok(ops)
    }
}
