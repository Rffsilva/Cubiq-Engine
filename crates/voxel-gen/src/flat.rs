//! Flat ground and empty space: the starting points for hand-built levels.

use glam::{DVec3, IVec3};
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::{Field, Region, VoxelBox};

/// Level ground at `height` metres: `top` material for the upper
/// `top_depth` metres, `under` below that, all the way down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flat {
    pub height: f64,
    pub top: u16,
    pub under: u16,
    pub top_depth: f64,
}

impl Flat {
    fn material_at(&self, y: f64, vs: f64) -> u16 {
        // Solid when the signed distance (y - height) is within a quarter
        // voxel, the same rule every field uses.
        if y - self.height > 0.25 * vs {
            0
        } else if y > self.height - self.top_depth || (self.top_depth > 0.0 && y + 0.75 * vs > self.height) {
            // The top material, and always on the topmost solid voxel: at
            // coarse levels a voxel is thicker than the top layer, and
            // without this far ground would show the material under it.
            self.top
        } else {
            self.under
        }
    }
}

impl Field for Flat {
    type Ctx = ();

    fn context(&self, _: LevelIndex, _: ChunkCoord) {}

    fn classify(&self, _: Option<&()>, level: LevelIndex, b: VoxelBox) -> Region {
        let vs = voxel_size(level);
        let y0 = b.min.y as f64 * vs;
        let y1 = (b.min.y + b.size) as f64 * vs;
        if y0 > self.height + vs {
            Region::Empty
        } else if y1 < self.height - self.top_depth - vs {
            Region::Solid(self.under)
        } else if self.top == self.under && y1 < self.height - vs {
            Region::Solid(self.top)
        } else {
            Region::Mixed
        }
    }

    fn fill(&self, _: &(), level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let vs = voxel_size(level);
        for y in 0..8 {
            let m = self.material_at((min.y + y) as f64 * vs + 0.5 * vs, vs);
            for z in 0..8 {
                for x in 0..8 {
                    out[cell512(x as u32, y as u32, z as u32) as usize] = m;
                }
            }
        }
    }

    fn spawn_point(&self) -> DVec3 {
        DVec3::new(0.0, self.height + 1.8, 0.0)
    }

    fn ground_height(&self, _x: f64, _z: f64) -> f64 {
        self.height
    }
}

/// Nothing at all: build everything with edits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Void;

impl Field for Void {
    type Ctx = ();

    fn context(&self, _: LevelIndex, _: ChunkCoord) {}

    fn classify(&self, _: Option<&()>, _: LevelIndex, _: VoxelBox) -> Region {
        Region::Empty
    }

    fn fill(&self, _: &(), _: LevelIndex, _: IVec3, out: &mut [u16; 512]) {
        out.fill(0);
    }

    fn spawn_point(&self) -> DVec3 {
        DVec3::new(0.0, 1.8, 0.0)
    }

    fn ground_height(&self, _x: f64, _z: f64) -> f64 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::generate_chunk;
    use crate::edits::EditList;
    use voxel_core::format::ChunkData;

    #[test]
    fn flat_layers() {
        let f = Flat {
            height: 2.0,
            top: 1,
            under: 2,
            top_depth: 0.5,
        };
        let vs = 0.0625;
        assert_eq!(f.material_at(2.5, vs), 0);
        assert_eq!(f.material_at(1.97, vs), 1);
        assert_eq!(f.material_at(1.0, vs), 2);
        // A coarse voxel (1 m, thicker than the 0.5 m top layer) at the
        // surface is still `top`; the one under it is `under`.
        assert_eq!(f.material_at(1.5, 1.0), 1);
        assert_eq!(f.material_at(0.5, 1.0), 2);
        // A coarse voxel thicker than the top layer still shows the top.
        assert_eq!(f.material_at(0.0, 4.0), 1);
        assert_eq!(f.material_at(-4.0, 4.0), 2);
        let e = EditList::default();
        assert!(matches!(generate_chunk(&f, &e, 0, ChunkCoord([0, 1, 0])), ChunkData::Empty));
        assert!(matches!(generate_chunk(&f, &e, 0, ChunkCoord([0, -1, 0])), ChunkData::Solid(2)));
        assert!(matches!(generate_chunk(&f, &e, 0, ChunkCoord([0, 0, 0])), ChunkData::Mixed(_)));
        assert!(matches!(generate_chunk(&Void, &e, 3, ChunkCoord([0, 0, 0])), ChunkData::Empty));
    }
}
