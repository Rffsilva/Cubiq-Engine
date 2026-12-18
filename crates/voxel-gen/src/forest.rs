//! Forest stress world: gentle terrain covered in voxel trees, undergrowth
//! and rocks. The worst case for brick count, thin features and grazing
//! rays.

use glam::{DVec3, IVec3, Vec3};
use voxel_core::coords::{CHUNK_VOXELS, voxel_size};
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::features::{Feature, Shape, box_metres, stamp};
use crate::noise::{cell_hash2, rand01};
use crate::terrain::{Terrain, TerrainCtx, TerrainStyle};
use crate::{Field, Region, VoxelBox};

const TREE_CELL: f32 = 7.0;
const BUSH_CELL: f32 = 2.6;
const ROCK_CELL: f32 = 9.0;
/// Tallest tree top above its base, and widest reach.
const MAX_TREE_H: f32 = 19.0;
const MAX_REACH: f32 = 4.5;

pub struct Forest {
    terrain: Terrain,
    seed: u32,
}

pub struct ForestCtx {
    terrain: TerrainCtx,
    features: Vec<Feature>,
    /// Feature indices binned by 2D footprint, 8x8 bins of 32 voxels.
    bins: Vec<Vec<u32>>,
    origin: IVec3,
}

const BIN: i32 = 32;
const BINS: i32 = CHUNK_VOXELS / BIN;

impl ForestCtx {
    /// Features that may overlap a box (deduplicated, in feature order).
    fn near(&self, level: LevelIndex, b: VoxelBox) -> impl Iterator<Item = &Feature> {
        let vs = voxel_size(level) as f32;
        let (lo, hi) = box_metres(level, b);
        let bx0 = ((b.min.x - self.origin.x) / BIN).clamp(0, BINS - 1);
        let bx1 = ((b.min.x + b.size - 1 - self.origin.x) / BIN).clamp(0, BINS - 1);
        let bz0 = ((b.min.z - self.origin.z) / BIN).clamp(0, BINS - 1);
        let bz1 = ((b.min.z + b.size - 1 - self.origin.z) / BIN).clamp(0, BINS - 1);
        let mut idx: Vec<u32> = Vec::new();
        for bz in bz0..=bz1 {
            for bx in bx0..=bx1 {
                idx.extend_from_slice(&self.bins[(bz * BINS + bx) as usize]);
            }
        }
        // Each bin's list is already ascending; only merging bins needs it.
        if bx0 != bx1 || bz0 != bz1 {
            idx.sort_unstable();
            idx.dedup();
        }
        idx.into_iter()
            .map(|i| &self.features[i as usize])
            .filter(move |f| f.overlaps(lo, hi, vs))
    }
}

impl Forest {
    pub fn new(seed: u32) -> Self {
        Self {
            terrain: Terrain::new(seed, TerrainStyle::Gentle),
            seed,
        }
    }

    /// Features whose cells fall in a metre rectangle (x0..x1, z0..z1).
    fn features_in(&self, x0: f32, z0: f32, x1: f32, z1: f32, level: LevelIndex) -> Vec<Feature> {
        let mut out = Vec::new();
        let ground = |x: f32, z: f32| self.terrain.height(x, z, level.min(2));
        // Trees.
        let (cx0, cx1) = (
            ((x0 - MAX_REACH) / TREE_CELL).floor() as i32,
            ((x1 + MAX_REACH) / TREE_CELL).floor() as i32,
        );
        let (cz0, cz1) = (
            ((z0 - MAX_REACH) / TREE_CELL).floor() as i32,
            ((z1 + MAX_REACH) / TREE_CELL).floor() as i32,
        );
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let h = cell_hash2(cx, cz, self.seed ^ 0x7e3e);
                if rand01(h) > 0.62 {
                    continue;
                }
                let r = |k: u32| rand01(cell_hash2(cx, cz, self.seed ^ k));
                let x = (cx as f32 + 0.15 + 0.7 * r(1)) * TREE_CELL;
                let z = (cz as f32 + 0.15 + 0.7 * r(2)) * TREE_CELL;
                let base = Vec3::new(x, ground(x, z) - 0.5, z);
                let height = 8.0 + 9.0 * r(3);
                let trunk_r = 0.22 + 0.18 * r(4);
                out.push(Feature::new(
                    Shape::Cylinder {
                        base,
                        radius: trunk_r,
                        height,
                    },
                    id::BARK,
                    1.0,
                ));
                let crown_r = 2.2 + 1.6 * r(5);
                let top = base + Vec3::Y * height;
                let leaves = if r(6) > 0.5 { id::LEAVES } else { id::LEAVES_DARK };
                out.push(Feature::new(
                    Shape::Sphere {
                        center: top,
                        radius: crown_r,
                    },
                    leaves,
                    0.62,
                ));
                for k in 0..3u32 {
                    let a = r(10 + k) * std::f32::consts::TAU;
                    let off = Vec3::new(a.cos(), -0.4 - 0.5 * r(20 + k), a.sin()) * crown_r * 0.75;
                    out.push(Feature::new(
                        Shape::Sphere {
                            center: top + off,
                            radius: crown_r * (0.55 + 0.2 * r(30 + k)),
                        },
                        leaves,
                        0.62,
                    ));
                }
            }
        }
        // Undergrowth only matters up close.
        if level <= 2 {
            let (bx0, bx1) = (((x0 - 1.0) / BUSH_CELL).floor() as i32, ((x1 + 1.0) / BUSH_CELL).floor() as i32);
            let (bz0, bz1) = (((z0 - 1.0) / BUSH_CELL).floor() as i32, ((z1 + 1.0) / BUSH_CELL).floor() as i32);
            for cz in bz0..=bz1 {
                for cx in bx0..=bx1 {
                    let r = |k: u32| rand01(cell_hash2(cx, cz, self.seed ^ 0xb054 ^ k));
                    if r(0) > 0.22 {
                        continue;
                    }
                    let x = (cx as f32 + r(1)) * BUSH_CELL;
                    let z = (cz as f32 + r(2)) * BUSH_CELL;
                    let rad = 0.35 + 0.55 * r(3);
                    let c = Vec3::new(x, ground(x, z) + rad * 0.4, z);
                    out.push(Feature::new(Shape::Sphere { center: c, radius: rad }, id::UNDERGROWTH, 0.5));
                }
            }
        }
        // Rocks.
        let (rx0, rx1) = (((x0 - 2.5) / ROCK_CELL).floor() as i32, ((x1 + 2.5) / ROCK_CELL).floor() as i32);
        let (rz0, rz1) = (((z0 - 2.5) / ROCK_CELL).floor() as i32, ((z1 + 2.5) / ROCK_CELL).floor() as i32);
        for cz in rz0..=rz1 {
            for cx in rx0..=rx1 {
                let r = |k: u32| rand01(cell_hash2(cx, cz, self.seed ^ 0x40c4 ^ k));
                if r(0) > 0.22 {
                    continue;
                }
                let x = (cx as f32 + r(1)) * ROCK_CELL;
                let z = (cz as f32 + r(2)) * ROCK_CELL;
                let radii = Vec3::new(0.7 + 1.5 * r(3), 0.5 + 0.9 * r(4), 0.7 + 1.5 * r(5));
                let c = Vec3::new(x, ground(x, z), z);
                out.push(Feature::new(
                    Shape::Ellipsoid { center: c, radii },
                    if r(6) > 0.5 { id::MOSS_ROCK } else { id::ROCK },
                    1.0,
                ));
            }
        }
        out
    }
}

impl Field for Forest {
    type Ctx = ForestCtx;

    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> ForestCtx {
        let vs = voxel_size(level) as f32;
        let o = chunk.as_ivec3() * CHUNK_VOXELS;
        let size = CHUNK_VOXELS as f32 * vs;
        let (x0, z0) = (o.x as f32 * vs, o.z as f32 * vs);
        let (lo, hi) = box_metres(level, crate::builder::chunk_box(chunk));
        let features: Vec<Feature> = self
            .features_in(x0, z0, x0 + size, z0 + size, level)
            .into_iter()
            .filter(|f| f.overlaps(lo, hi, vs))
            .collect();
        let mut bins = vec![Vec::new(); (BINS * BINS) as usize];
        let bin_m = BIN as f32 * vs;
        for (i, f) in features.iter().enumerate() {
            let bx0 = (((f.lo.x - vs - x0) / bin_m).floor() as i32).clamp(0, BINS - 1);
            let bx1 = (((f.hi.x + vs - x0) / bin_m).floor() as i32).clamp(0, BINS - 1);
            let bz0 = (((f.lo.z - vs - z0) / bin_m).floor() as i32).clamp(0, BINS - 1);
            let bz1 = (((f.hi.z + vs - z0) / bin_m).floor() as i32).clamp(0, BINS - 1);
            for bz in bz0..=bz1 {
                for bx in bx0..=bx1 {
                    bins[(bz * BINS + bx) as usize].push(i as u32);
                }
            }
        }
        ForestCtx {
            terrain: self.terrain.build_ctx(level, chunk),
            features,
            bins,
            origin: o,
        }
    }

    fn classify(&self, ctx: Option<&ForestCtx>, level: LevelIndex, b: VoxelBox) -> Region {
        let t = self.terrain.classify_terrain(ctx.map(|c| &c.terrain), level, b);
        if t != Region::Empty {
            return t;
        }
        let vs = voxel_size(level) as f32;
        let (lo, hi) = box_metres(level, b);
        match ctx {
            Some(c) => {
                let _ = (lo, hi, vs);
                if c.near(level, b).next().is_some() {
                    Region::Mixed
                } else {
                    Region::Empty
                }
            }
            None => {
                // Nothing reaches higher than the tallest tree over the
                // highest ground in the footprint.
                let probe = VoxelBox {
                    min: IVec3::new(b.min.x, b.min.y - ((MAX_TREE_H + MAX_REACH) / vs).ceil() as i32 - 1, b.min.z),
                    size: b.size,
                };
                let _ = hi;
                if self.terrain.classify_terrain(None, level, probe) == Region::Empty {
                    Region::Empty
                } else {
                    Region::Mixed
                }
            }
        }
    }

    fn fill(&self, ctx: &ForestCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        self.terrain.fill_terrain(&ctx.terrain, level, min, out);
        stamp(ctx.near(level, VoxelBox { min, size: 8 }), level, min, out);
    }

    fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.terrain.height(x as f32, z as f32, 0) as f64
    }

    fn spawn_point(&self) -> DVec3 {
        let h = self.terrain.height(3.0, 3.0, 0) as f64;
        DVec3::new(3.0, h + 2.0, 3.0)
    }
}
