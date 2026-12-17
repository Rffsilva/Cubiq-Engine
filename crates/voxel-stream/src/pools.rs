//! Pool capacities, page sizes and the per-kind regions of the material
//! buffer, plus the allocators that hand out pages.

use serde::Serialize;
use voxel_core::Settings;
use voxel_core::alloc::PageAllocator;
use voxel_core::format::{BRICK_WORDS, CHUNK_WORDS, MatKind, SECTOR_WORDS};

pub const BRICK_PAGE: u32 = 256;
pub const SECTOR_PAGE: u32 = 4;
pub const CHUNK_PAGE: u32 = 1;
pub const MAT_PAGES: [u32; 3] = [64, 32, 8];

#[derive(Clone, Debug, Serialize)]
pub struct PoolLayout {
    pub chunks: u32,
    pub sectors: u32,
    pub bricks: u32,
    /// Blocks per material kind (Bits2, Bits4, Raw16).
    pub mat_blocks: [u32; 3],
}

impl PoolLayout {
    /// Capacities from settings, scaled (CI uses small pools).
    pub fn from_settings(s: &Settings, scale: f64) -> Self {
        let sc = |v: u32, page: u32| (((v as f64 * scale) as u32) / page).max(4) * page;
        // Sector and brick references address at most MAX_REF_POOL children.
        let cap = |n: u32, page: u32| n.min(voxel_core::format::MAX_REF_POOL / page * page);
        let b = s.brick_pool as f64;
        let m = s.mat_blocks_per_brick;
        Self {
            chunks: sc(s.chunk_pool, CHUNK_PAGE),
            sectors: cap(sc(s.sector_pool, SECTOR_PAGE), SECTOR_PAGE),
            bricks: cap(sc(s.brick_pool, BRICK_PAGE), BRICK_PAGE),
            mat_blocks: [
                sc((b * m[0] as f64) as u32, MAT_PAGES[0]),
                sc((b * m[1] as f64) as u32, MAT_PAGES[1]),
                sc((b * m[2] as f64) as u32, MAT_PAGES[2]),
            ],
        }
    }

    pub fn chunk_words(&self) -> usize {
        self.chunks as usize * CHUNK_WORDS
    }
    pub fn sector_words(&self) -> usize {
        self.sectors as usize * SECTOR_WORDS
    }
    pub fn brick_words(&self) -> usize {
        self.bricks as usize * BRICK_WORDS
    }
    pub fn brick_mat_words(&self) -> usize {
        self.bricks as usize
    }
    /// Word offset of each kind's region in the material buffer.
    pub fn mat_region_base(&self, kind: MatKind) -> usize {
        let mut base = 0;
        for k in MatKind::ALL {
            if k == kind {
                return base;
            }
            base += self.mat_blocks[k.index()] as usize * k.block_words();
        }
        base
    }
    pub fn material_words(&self) -> usize {
        MatKind::ALL
            .iter()
            .map(|k| self.mat_blocks[k.index()] as usize * k.block_words())
            .sum()
    }
    pub fn total_bytes(&self) -> u64 {
        4 * (self.chunk_words() + self.sector_words() + self.brick_words() + self.brick_mat_words() + self.material_words()) as u64
    }
}

/// Page allocators for every pool.
pub struct Pools {
    pub layout: PoolLayout,
    pub chunk: PageAllocator,
    pub sector: PageAllocator,
    pub brick: PageAllocator,
    pub mats: [PageAllocator; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Allocation {
    pub chunk: Vec<u32>,
    pub sector: Vec<u32>,
    pub brick: Vec<u32>,
    pub mats: [Vec<u32>; 3],
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PoolUsage {
    pub chunks: (u32, u32, u32),
    pub sectors: (u32, u32, u32),
    pub bricks: (u32, u32, u32),
    pub mat_blocks: [(u32, u32, u32); 3],
}

impl Pools {
    pub fn new(layout: PoolLayout) -> Self {
        Self {
            chunk: PageAllocator::new(layout.chunks, CHUNK_PAGE),
            sector: PageAllocator::new(layout.sectors, SECTOR_PAGE),
            brick: PageAllocator::new(layout.bricks, BRICK_PAGE),
            mats: [
                PageAllocator::new(layout.mat_blocks[0], MAT_PAGES[0]),
                PageAllocator::new(layout.mat_blocks[1], MAT_PAGES[1]),
                PageAllocator::new(layout.mat_blocks[2], MAT_PAGES[2]),
            ],
            layout,
        }
    }

    /// All or nothing.
    pub fn alloc(&mut self, chunks: usize, sectors: usize, bricks: usize, blocks: [usize; 3]) -> Option<Allocation> {
        let mut a = Allocation::default();
        let ok = (|| {
            a.chunk = self.chunk.alloc(chunks)?;
            a.sector = self.sector.alloc(sectors)?;
            a.brick = self.brick.alloc(bricks)?;
            for ((dst, pool), n) in a.mats.iter_mut().zip(self.mats.iter_mut()).zip(blocks) {
                *dst = pool.alloc(n)?;
            }
            Some(())
        })();
        if ok.is_none() {
            self.free(&a);
            return None;
        }
        Some(a)
    }

    pub fn free(&mut self, a: &Allocation) {
        self.chunk.free(&a.chunk);
        self.sector.free(&a.sector);
        self.brick.free(&a.brick);
        for (pool, m) in self.mats.iter_mut().zip(&a.mats) {
            pool.free(m);
        }
    }

    pub fn usage(&self) -> PoolUsage {
        let u = |a: &PageAllocator| (a.used_elements(), a.high_water_elements(), a.capacity());
        PoolUsage {
            chunks: u(&self.chunk),
            sectors: u(&self.sector),
            bricks: u(&self.brick),
            mat_blocks: [u(&self.mats[0]), u(&self.mats[1]), u(&self.mats[2])],
        }
    }

    /// Fraction of the fullest pool in use.
    pub fn fill(&self) -> f64 {
        let f = |a: &PageAllocator| a.used_elements() as f64 / a.capacity().max(1) as f64;
        [
            f(&self.chunk),
            f(&self.sector),
            f(&self.brick),
            f(&self.mats[0]),
            f(&self.mats[1]),
            f(&self.mats[2]),
        ]
        .into_iter()
        .fold(0.0, f64::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxel_core::Preset;

    #[test]
    fn m1_pools_fit_the_plan_budget() {
        let l = PoolLayout::from_settings(&Settings::preset(Preset::M1), 1.0);
        let mb = l.total_bytes() as f64 / (1 << 20) as f64;
        assert!(mb > 300.0 && mb < 420.0, "M1 voxel pools {mb:.0} MB");
        assert!(l.mat_region_base(MatKind::Raw16) > l.mat_region_base(MatKind::Bits4));
    }

    #[test]
    fn all_or_nothing() {
        let l = PoolLayout {
            chunks: 4,
            sectors: 8,
            bricks: 512,
            mat_blocks: [64, 32, 8],
        };
        let mut p = Pools::new(l);
        assert!(p.alloc(1, 4, 300, [10, 0, 0]).is_some());
        assert!(p.alloc(1, 4, 300, [0, 0, 0]).is_none(), "bricks exhausted");
        assert_eq!(p.chunk.used_pages(), 1, "failed alloc must not leak");
    }
}
