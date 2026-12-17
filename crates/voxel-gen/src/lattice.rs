//! Lattice stress world: a sparse 3D field of small floating cubes with no
//! ground. Deliberately pathological: rays take the maximum number of steps
//! and the beam prepass finds nothing to skip.

use glam::{DVec3, IVec3, Vec3};
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::features::box_metres;
use crate::noise::{cell_hash3, rand01};
use crate::{Field, Region, VoxelBox};

const CELL: f32 = 3.0;
const HALF_EXTENT: f32 = 320.0;
const Y0: f32 = 0.0;
const Y1: f32 = 140.0;

pub struct Lattice {
    seed: u32,
}

impl Lattice {
    pub fn new(seed: u32) -> Self {
        Self { seed }
    }

    /// Cube in cell (cx, cy, cz): centre and half size, if any.
    fn cube(&self, c: IVec3) -> Option<(Vec3, f32, u16)> {
        let r = |k: u32| rand01(cell_hash3(c.x, c.y, c.z, self.seed ^ k));
        if r(0) > 0.07 {
            return None;
        }
        let half = 0.12 + 0.35 * r(1);
        let pos = (c.as_vec3() + Vec3::new(0.2 + 0.6 * r(2), 0.2 + 0.6 * r(3), 0.2 + 0.6 * r(4))) * CELL;
        if pos.x.abs() > HALF_EXTENT || pos.z.abs() > HALF_EXTENT || pos.y < Y0 || pos.y > Y1 {
            return None;
        }
        Some((pos, half, if r(5) > 0.5 { id::LATTICE_A } else { id::LATTICE_B }))
    }
}

impl Field for Lattice {
    type Ctx = ();

    fn context(&self, _: LevelIndex, _: ChunkCoord) {}

    fn classify(&self, _: Option<&()>, level: LevelIndex, b: VoxelBox) -> Region {
        let (lo, hi) = box_metres(level, b);
        let pad = 0.5 + voxel_size(level) as f32;
        if hi.y < Y0 - pad
            || lo.y > Y1 + pad
            || lo.x > HALF_EXTENT + pad
            || hi.x < -HALF_EXTENT - pad
            || lo.z > HALF_EXTENT + pad
            || hi.z < -HALF_EXTENT - pad
        {
            return Region::Empty;
        }
        // Small boxes: check the cells directly.
        if b.size <= 8 {
            let c0 = ((lo - Vec3::splat(pad)) / CELL).floor().as_ivec3();
            let c1 = ((hi + Vec3::splat(pad)) / CELL).floor().as_ivec3();
            for cz in c0.z..=c1.z {
                for cy in c0.y..=c1.y {
                    for cx in c0.x..=c1.x {
                        if self.cube(IVec3::new(cx, cy, cz)).is_some() {
                            return Region::Mixed;
                        }
                    }
                }
            }
            return Region::Empty;
        }
        Region::Mixed
    }

    fn fill(&self, _: &(), level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let vs = voxel_size(level) as f32;
        let (lo, hi) = box_metres(level, VoxelBox { min, size: 8 });
        let pad = 0.5 + vs;
        let c0 = ((lo - Vec3::splat(pad)) / CELL).floor().as_ivec3();
        let c1 = ((hi + Vec3::splat(pad)) / CELL).floor().as_ivec3();
        let quarter = 0.25 * vs * vs * vs;
        for cz in c0.z..=c1.z {
            for cy in c0.y..=c1.y {
                for cx in c0.x..=c1.x {
                    let Some((c, half, m)) = self.cube(IVec3::new(cx, cy, cz)) else {
                        continue;
                    };
                    for z in 0..8 {
                        for y in 0..8 {
                            for x in 0..8 {
                                // Exact quarter-volume rule: overlap of the
                                // cube with the voxel.
                                let v0 = (min + IVec3::new(x, y, z)).as_vec3() * vs;
                                let o = ((v0 + Vec3::splat(vs)).min(c + Vec3::splat(half)) - v0.max(c - Vec3::splat(half))).max(Vec3::ZERO);
                                if o.x * o.y * o.z >= quarter {
                                    out[cell512(x as u32, y as u32, z as u32) as usize] = m;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn spawn_point(&self) -> DVec3 {
        DVec3::new(0.0, 110.0, 0.0)
    }
}
