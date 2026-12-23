//! Reading the world without a GPU: voxels, rays and region statistics,
//! answered from the generator plus edits, brick by brick.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::Serialize;
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;
use voxel_core::hash::IntMap;
use voxel_gen::{ChunkSource, Region, VoxelBox};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::name_of;

/// Brick cache for one query. Sampling a brick of terrain costs a height
/// map the first time per chunk; neighbouring rays reuse it.
///
/// Two things keep it cheap. Reads mostly stay in one brick for several
/// voxels in a row (a ray, a column, a block copied row by row), so the
/// brick used last is kept at hand and only a change of brick pays for a
/// table lookup. And the source is asked about whole sectors (64 voxels a
/// side): where one is all air, its bricks are never sampled or stored,
/// so a ray falling through the sky costs next to nothing.
pub struct Sampler {
    source: Arc<dyn ChunkSource>,
    level: i8,
    vs: f64,
    /// Brick coordinate to its slot in `bricks`.
    index: IntMap<IVec3, u32>,
    /// Slot 0 is the brick of air every empty sector shares.
    bricks: Vec<[u16; 512]>,
    /// Slots of `bricks` that `forget` emptied.
    free: Vec<u32>,
    /// The brick read last and its slot.
    last: Option<(IVec3, u32)>,
    /// Sectors asked about: true when all air.
    sectors: IntMap<IVec3, bool>,
    /// The all-air sector met last.
    air: Option<IVec3>,
}

/// Bricks one sampler keeps (1 KB each) before it starts over.
const MAX_BRICKS: usize = 65_536;
/// The shared brick of air.
const AIR: u32 = 0;

impl Sampler {
    pub fn new(source: Arc<dyn ChunkSource>, level: i8) -> Self {
        Self {
            source,
            level,
            vs: voxel_size(level),
            index: IntMap::default(),
            bricks: vec![[0u16; 512]],
            free: Vec::new(),
            last: None,
            sectors: IntMap::default(),
            air: None,
        }
    }

    pub fn voxel_size(&self) -> f64 {
        self.vs
    }

    /// Slot of brick `b`, sampling it on first use.
    #[inline]
    fn slot(&mut self, b: IVec3) -> u32 {
        if let Some((lb, slot)) = self.last
            && lb == b
        {
            return slot;
        }
        let sector = b >> 3i32;
        if self.air == Some(sector) {
            return AIR;
        }
        let slot = match self.index.get(&b) {
            Some(&slot) => slot,
            None => self.load(b, sector),
        };
        if slot != AIR {
            self.last = Some((b, slot));
        }
        slot
    }

    /// Whether a sector (8 bricks a side) is nothing but air.
    fn is_air(&mut self, sector: IVec3) -> bool {
        if self.air == Some(sector) {
            return true;
        }
        let (source, level) = (&self.source, self.level);
        let air = *self.sectors.entry(sector).or_insert_with(|| {
            let cube = VoxelBox {
                min: sector * 64,
                size: 64,
            };
            source.classify_box(level, cube) == Region::Empty
        });
        if air {
            self.air = Some(sector);
        }
        air
    }

    #[cold]
    fn load(&mut self, b: IVec3, sector: IVec3) -> u32 {
        if self.index.len() > MAX_BRICKS || self.sectors.len() > MAX_BRICKS {
            self.index.clear();
            self.bricks.truncate(1);
            self.free.clear();
            self.sectors.clear();
            self.last = None;
        }
        if self.is_air(sector) {
            return AIR;
        }
        let slot = match self.free.pop() {
            Some(slot) => slot,
            None => {
                self.bricks.push([0u16; 512]);
                self.bricks.len() as u32 - 1
            }
        };
        let m = &mut self.bricks[slot as usize];
        m.fill(0);
        self.source.sample_brick(self.level, b * 8, m);
        self.index.insert(b, slot);
        slot
    }

    /// Material of the voxel at integer coordinates (this level's grid).
    #[inline]
    pub fn voxel(&mut self, v: IVec3) -> u16 {
        let b = IVec3::new(v.x >> 3, v.y >> 3, v.z >> 3);
        let slot = self.slot(b);
        let i = (v.x & 7) | (v.y & 7) << 3 | (v.z & 7) << 6;
        self.bricks[slot as usize][i as usize]
    }

    /// Drop cached bricks touching the box (metres) after the world changed
    /// there.
    pub fn forget(&mut self, lo: DVec3, hi: DVec3) {
        let b0 = (lo / self.vs).floor().as_ivec3().div_euclid(IVec3::splat(8)) - IVec3::ONE;
        let b1 = (hi / self.vs).floor().as_ivec3().div_euclid(IVec3::splat(8)) + IVec3::ONE;
        let free = &mut self.free;
        self.index.retain(|b, slot| {
            let keep = b.cmplt(b0).any() || b.cmpgt(b1).any();
            if !keep {
                free.push(*slot);
            }
            keep
        });
        self.last = None;
        self.sectors.clear();
        self.air = None;
    }

    pub fn voxel_at(&mut self, p: DVec3) -> u16 {
        self.voxel((p / self.vs).floor().as_ivec3())
    }

    pub fn brick(&mut self, b: IVec3) -> &[u16; 512] {
        let slot = self.slot(b);
        &self.bricks[slot as usize]
    }

    /// Brick `b` sampled into `out` and not kept, for callers that keep
    /// something smaller of it. False when it is all air (`out` is then
    /// left as it was).
    pub(crate) fn brick_once(&mut self, b: IVec3, out: &mut [u16; 512]) -> bool {
        if self.sectors.len() > MAX_BRICKS {
            self.sectors.clear();
        }
        if self.is_air(b >> 3i32) {
            return false;
        }
        out.fill(0);
        self.source.sample_brick(self.level, b * 8, out);
        true
    }

    /// Copy the box of voxels at `min` (this level's grid) into `out`, x
    /// fastest, then y, then z: the same values as [`Self::voxel`] gives
    /// one by one, copied a brick row at a time.
    pub fn read_box(&mut self, min: IVec3, size: IVec3, out: &mut [u16]) {
        assert_eq!(out.len(), size.x.max(0) as usize * size.y.max(0) as usize * size.z.max(0) as usize);
        let mut at = 0usize;
        for z in min.z..min.z + size.z {
            for y in min.y..min.y + size.y {
                let row = ((y & 7) << 3 | (z & 7) << 6) as usize;
                let mut x = min.x;
                let end = min.x + size.x;
                while x < end {
                    // The part of this row inside one brick.
                    let n = (8 - (x & 7)).min(end - x) as usize;
                    let slot = self.slot(IVec3::new(x >> 3, y >> 3, z >> 3));
                    let from = row + (x & 7) as usize;
                    out[at..at + n].copy_from_slice(&self.bricks[slot as usize][from..from + n]);
                    at += n;
                    x += n as i32;
                }
            }
        }
    }

    /// Brick `b` straight from the source, not kept (for walks over a
    /// whole region, which never come back to a brick).
    pub fn brick_uncached(&self, b: IVec3) -> [u16; 512] {
        let mut m = [0u16; 512];
        self.source.sample_brick(self.level, b * 8, &mut m);
        m
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RayHit {
    /// Where the ray enters the voxel, metres.
    pub point: [f64; 3],
    /// Outward face normal of the voxel that was hit (zero when the ray
    /// starts inside solid).
    pub normal: [f64; 3],
    pub distance: f64,
    pub material: u16,
    pub material_name: String,
    /// Centre of the voxel that was hit, metres.
    pub voxel_center: [f64; 3],
}

/// March voxels along a ray (Amanatides and Woo). `cancelled` is polled.
pub fn raycast(s: &mut Sampler, origin: DVec3, dir: DVec3, max_dist: f64, cancelled: &dyn Fn() -> bool) -> ApiResult<Option<RayHit>> {
    raycast_past(s, origin, dir, max_dist, &|_| false, cancelled)
}

/// [`raycast`], going on through the materials `pass` names (water).
pub fn raycast_past(
    s: &mut Sampler,
    origin: DVec3,
    dir: DVec3,
    max_dist: f64,
    pass: &dyn Fn(u16) -> bool,
    cancelled: &dyn Fn() -> bool,
) -> ApiResult<Option<RayHit>> {
    let len = dir.length();
    if !(len.is_finite() && len > 1e-9) {
        return Err(ApiError::invalid("direction", "must be a non-zero vector"));
    }
    let d = dir / len;
    let vs = s.voxel_size();
    let mut v = (origin / vs).floor().as_ivec3();
    let step = IVec3::new(sgn(d.x), sgn(d.y), sgn(d.z));
    let next_boundary = |c: i32, st: i32| (c + i32::from(st > 0)) as f64 * vs;
    let t_for = |o: f64, dd: f64, b: f64| if dd.abs() < 1e-12 { f64::INFINITY } else { (b - o) / dd };
    let mut t_max = DVec3::new(
        t_for(origin.x, d.x, next_boundary(v.x, step.x)),
        t_for(origin.y, d.y, next_boundary(v.y, step.y)),
        t_for(origin.z, d.z, next_boundary(v.z, step.z)),
    );
    let t_delta = DVec3::new(
        if d.x == 0.0 { f64::INFINITY } else { vs / d.x.abs() },
        if d.y == 0.0 { f64::INFINITY } else { vs / d.y.abs() },
        if d.z == 0.0 { f64::INFINITY } else { vs / d.z.abs() },
    );
    let mut t = 0.0;
    let mut normal = DVec3::ZERO;
    let mut n = 0u64;
    loop {
        let m = s.voxel(v);
        if m != 0 && !pass(m) {
            let p = origin + d * t;
            return Ok(Some(RayHit {
                point: p.to_array(),
                normal: normal.to_array(),
                distance: t,
                material: m,
                material_name: name_of(m).unwrap_or("unknown").to_string(),
                voxel_center: ((v.as_dvec3() + 0.5) * vs).to_array(),
            }));
        }
        n += 1;
        if n.is_multiple_of(4096) && cancelled() {
            return Err(ApiError::new(ErrorCode::Cancelled, "ray query cancelled"));
        }
        if t_max.x < t_max.y && t_max.x < t_max.z {
            t = t_max.x;
            v.x += step.x;
            t_max.x += t_delta.x;
            normal = DVec3::new(-step.x as f64, 0.0, 0.0);
        } else if t_max.y < t_max.z {
            t = t_max.y;
            v.y += step.y;
            t_max.y += t_delta.y;
            normal = DVec3::new(0.0, -step.y as f64, 0.0);
        } else {
            t = t_max.z;
            v.z += step.z;
            t_max.z += t_delta.z;
            normal = DVec3::new(0.0, 0.0, -step.z as f64);
        }
        if t > max_dist {
            return Ok(None);
        }
    }
}

fn sgn(x: f64) -> i32 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MaterialCount {
    pub material: u16,
    pub name: String,
    pub voxels: u64,
    /// Share of the region's volume.
    pub fraction: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RegionStats {
    /// Level sampled; level 0 is full detail, each level up doubles the voxel.
    pub level: i8,
    pub voxel_size: f64,
    pub voxels: u64,
    pub solid_fraction: f64,
    /// Solid materials, most common first.
    pub materials: Vec<MaterialCount>,
    /// Lowest and highest solid voxel centre heights, metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid_y_range: Option<[f64; 2]>,
}

/// Count materials in a box. Chooses the finest level that keeps the
/// sample count under the limit.
pub fn region_stats(source: Arc<dyn ChunkSource>, lo: DVec3, hi: DVec3, cancelled: &dyn Fn() -> bool) -> ApiResult<RegionStats> {
    region_stats_within(source, lo, hi, crate::limits::MAX_QUERY_VOXELS, cancelled)
}

/// [`region_stats`] at the finest level that samples at most `max_voxels`
/// (a smaller budget gives a quicker, coarser count).
pub fn region_stats_within(
    source: Arc<dyn ChunkSource>,
    lo: DVec3,
    hi: DVec3,
    max_voxels: u64,
    cancelled: &dyn Fn() -> bool,
) -> ApiResult<RegionStats> {
    let mut level = 0i8;
    let count = |l: i8| {
        let vs = voxel_size(l);
        let n = ((hi - lo) / vs).ceil().max(DVec3::ONE);
        n.x * n.y * n.z
    };
    while count(level) > max_voxels as f64 {
        level += 1;
        if level > 8 {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, "region is too large to sample").with_hint("query a box under 1 km on each side")
            );
        }
    }
    let s = Sampler::new(source, level);
    let vs = s.voxel_size();
    let v0 = (lo / vs).floor().as_ivec3();
    let v1 = (hi / vs).ceil().as_ivec3() - IVec3::ONE;
    let mut counts: HashMap<u16, u64> = HashMap::new();
    let mut total = 0u64;
    let (mut ymin, mut ymax) = (i32::MAX, i32::MIN);
    let b0 = v0.div_euclid(IVec3::splat(8));
    let b1 = v1.div_euclid(IVec3::splat(8));
    for bz in b0.z..=b1.z {
        if cancelled() {
            return Err(ApiError::new(ErrorCode::Cancelled, "region query cancelled"));
        }
        for by in b0.y..=b1.y {
            for bx in b0.x..=b1.x {
                let b = IVec3::new(bx, by, bz);
                let lo_v = (b * 8).max(v0);
                let hi_v = (b * 8 + IVec3::splat(7)).min(v1);
                let brick = s.brick_uncached(b);
                for z in lo_v.z..=hi_v.z {
                    for y in lo_v.y..=hi_v.y {
                        for x in lo_v.x..=hi_v.x {
                            let l = IVec3::new(x, y, z) - b * 8;
                            let m = brick[cell512(l.x as u32, l.y as u32, l.z as u32) as usize];
                            total += 1;
                            if m != 0 {
                                *counts.entry(m).or_default() += 1;
                                ymin = ymin.min(y);
                                ymax = ymax.max(y);
                            }
                        }
                    }
                }
            }
        }
    }
    let solid: u64 = counts.values().sum();
    let mut materials: Vec<MaterialCount> = counts
        .into_iter()
        .map(|(m, c)| MaterialCount {
            material: m,
            name: name_of(m).unwrap_or("unknown").to_string(),
            voxels: c,
            fraction: c as f64 / total.max(1) as f64,
        })
        .collect();
    materials.sort_by(|a, b| b.voxels.cmp(&a.voxels).then(a.material.cmp(&b.material)));
    Ok(RegionStats {
        level,
        voxel_size: vs,
        voxels: total,
        solid_fraction: solid as f64 / total.max(1) as f64,
        materials,
        solid_y_range: (solid > 0).then_some([(ymin as f64 + 0.5) * vs, (ymax as f64 + 0.5) * vs]),
    })
}
