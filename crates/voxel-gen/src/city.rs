//! City stress world: a grid of hollow box buildings with floors and window
//! openings, streets and towers. Hard edges, thin walls at coarse levels,
//! and long streets for shadow rays.

use glam::{DVec3, IVec3, Vec3};
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::features::box_metres;
use crate::noise::{cell_hash2, rand01};
use crate::{Field, Region, VoxelBox};

const BLOCK: f32 = 80.0;
const STREET: f32 = 14.0;
const SIDEWALK: f32 = 3.0;
const WALL: f32 = 0.4;
const FLOOR_H: f32 = 3.6;
const SLAB: f32 = 0.3;
const MAX_H: f32 = 150.0;

#[derive(Clone, Copy, Debug)]
pub struct Building {
    lo: Vec3,
    hi: Vec3,
    wall_mat: u16,
    window_w: f32,
    window_pitch: f32,
}

pub struct City {
    seed: u32,
}

pub struct CityCtx {
    buildings: Vec<Building>,
}

fn sd_box(p: Vec3, lo: Vec3, hi: Vec3) -> f32 {
    let c = (lo + hi) * 0.5;
    let e = (hi - lo) * 0.5;
    let q = (p - c).abs() - e;
    q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
}

impl City {
    pub fn new(seed: u32) -> Self {
        Self { seed }
    }

    fn buildings_in(&self, x0: f32, z0: f32, x1: f32, z1: f32) -> Vec<Building> {
        let mut out = Vec::new();
        let (bx0, bx1) = ((x0 / BLOCK).floor() as i32, (x1 / BLOCK).floor() as i32);
        let (bz0, bz1) = ((z0 / BLOCK).floor() as i32, (z1 / BLOCK).floor() as i32);
        let lot = (BLOCK - STREET) / 2.0;
        for bz in bz0..=bz1 {
            for bx in bx0..=bx1 {
                for lz in 0..2 {
                    for lx in 0..2 {
                        let k = (lx + 2 * lz) as u32;
                        let r = |s: u32| rand01(cell_hash2(bx, bz, self.seed ^ (k * 977 + s)));
                        if r(0) < 0.08 {
                            continue; // a plaza
                        }
                        let ox = bx as f32 * BLOCK + STREET * 0.5 + SIDEWALK + lx as f32 * lot;
                        let oz = bz as f32 * BLOCK + STREET * 0.5 + SIDEWALK + lz as f32 * lot;
                        let w = lot - SIDEWALK - 1.5 - 6.0 * r(1);
                        let d = lot - SIDEWALK - 1.5 - 6.0 * r(2);
                        let tower = r(3) > 0.85;
                        let floors = if tower { 22.0 + 18.0 * r(4) } else { 3.0 + 12.0 * r(4) * r(5) };
                        let h = (floors.floor() * FLOOR_H + SLAB).min(MAX_H);
                        let (w, d) = if tower { (w * 0.7, d * 0.7) } else { (w, d) };
                        out.push(Building {
                            lo: Vec3::new(ox, 0.0, oz),
                            hi: Vec3::new(ox + w, h, oz + d),
                            wall_mat: if r(6) > 0.5 { id::CONCRETE } else { id::BRICK_RED },
                            window_w: 1.2 + 0.8 * r(7),
                            window_pitch: 2.6 + 1.0 * r(8),
                        });
                    }
                }
            }
        }
        out
    }

    fn ground(&self, x: f32, z: f32, y: f32) -> u16 {
        // Street grid: asphalt within STREET/2 of block edges.
        let fx = x.rem_euclid(BLOCK);
        let fz = z.rem_euclid(BLOCK);
        let d = fx.min(BLOCK - fx).min(fz).min(BLOCK - fz);
        if d < STREET * 0.5 {
            if y < -0.0 { id::ASPHALT } else { 0 }
        } else if d < STREET * 0.5 + SIDEWALK {
            if y < 0.15 { id::CONCRETE } else { 0 }
        } else if y < 0.0 {
            id::DIRT
        } else {
            0
        }
    }

    fn building_voxel(&self, b: &Building, p: Vec3, vs: f32) -> u16 {
        let dil = 0.25 * vs;
        let outer = sd_box(p, b.lo, b.hi);
        if outer > dil {
            return 0;
        }
        // Hollow shell: walls, floor slabs and roof.
        let inner = sd_box(p, b.lo + Vec3::new(WALL, 0.0, WALL), b.hi - Vec3::new(WALL, SLAB, WALL));
        let in_wall = -inner <= dil + 0.0 && inner <= 0.0 || inner > 0.0;
        let floor_y = (p.y - b.lo.y).rem_euclid(FLOOR_H);
        let in_slab = floor_y < SLAB + dil || p.y > b.hi.y - SLAB - dil;
        if inner > 0.0 || in_wall && -inner < WALL + dil {
            // In the wall band: cut windows where voxels are small enough to
            // show them.
            if vs <= 0.5 && inner > -dil && !in_slab {
                let along = if (p.x - b.lo.x).min(b.hi.x - p.x) < WALL + dil {
                    p.z - b.lo.z
                } else {
                    p.x - b.lo.x
                };
                let u = along.rem_euclid(b.window_pitch);
                let v = floor_y;
                let edge = 1.0;
                if u > edge && u < edge + b.window_w && v > 0.9 && v < 2.6 {
                    return 0;
                }
            }
            return b.wall_mat;
        }
        if in_slab {
            return if p.y > b.hi.y - SLAB - dil { id::ROOF } else { id::CONCRETE };
        }
        0
    }
}

impl Field for City {
    type Ctx = CityCtx;

    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> CityCtx {
        let (lo, hi) = box_metres(level, crate::builder::chunk_box(chunk));
        let pad = voxel_size(level) as f32;
        let buildings = self
            .buildings_in(lo.x - pad, lo.z - pad, hi.x + pad, hi.z + pad)
            .into_iter()
            .filter(|b| {
                b.lo.x - pad <= hi.x
                    && b.hi.x + pad >= lo.x
                    && b.lo.z - pad <= hi.z
                    && b.hi.z + pad >= lo.z
                    && b.lo.y - pad <= hi.y
                    && b.hi.y + pad >= lo.y
            })
            .collect();
        CityCtx { buildings }
    }

    fn classify(&self, ctx: Option<&CityCtx>, level: LevelIndex, b: VoxelBox) -> Region {
        let (lo, hi) = box_metres(level, b);
        let vs = voxel_size(level) as f32;
        if hi.y < -1.0 - vs {
            return Region::Solid(id::DIRT);
        }
        let ground_band = lo.y <= 0.15 + vs;
        if lo.y > MAX_H + vs {
            return Region::Empty;
        }
        let near_building = match ctx {
            Some(c) => c.buildings.iter().any(|bd| {
                bd.lo.x - vs <= hi.x
                    && bd.hi.x + vs >= lo.x
                    && bd.lo.z - vs <= hi.z
                    && bd.hi.z + vs >= lo.z
                    && bd.lo.y - vs <= hi.y
                    && bd.hi.y + vs >= lo.y
            }),
            None => !self.buildings_in(lo.x - vs, lo.z - vs, hi.x + vs, hi.z + vs).is_empty(),
        };
        if near_building || ground_band {
            Region::Mixed
        } else {
            Region::Empty
        }
    }

    fn fill(&self, ctx: &CityCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let vs = voxel_size(level) as f32;
        let (lo, hi) = box_metres(level, VoxelBox { min, size: 8 });
        let near: Vec<&Building> = ctx
            .buildings
            .iter()
            .filter(|bd| {
                bd.lo.x - vs <= hi.x
                    && bd.hi.x + vs >= lo.x
                    && bd.lo.z - vs <= hi.z
                    && bd.hi.z + vs >= lo.z
                    && bd.lo.y - vs <= hi.y
                    && bd.hi.y + vs >= lo.y
            })
            .collect();
        for z in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    let p = (min + IVec3::new(x, y, z)).as_vec3() * vs + Vec3::splat(0.5 * vs);
                    let mut m = self.ground(p.x, p.z, p.y - 0.25 * vs);
                    for b in &near {
                        let v = self.building_voxel(b, p, vs);
                        if v != 0 {
                            m = v;
                        }
                    }
                    out[cell512(x as u32, y as u32, z as u32) as usize] = m;
                }
            }
        }
    }

    fn spawn_point(&self) -> DVec3 {
        DVec3::new(0.5, 1.8, 0.5)
    }
}
