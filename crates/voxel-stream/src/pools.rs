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
/// The 2-bit and the 4-bit blocks share one region, handed out in slabs that
/// hold either kind: 18 pages of 2-bit or 17 pages of 4-bit blocks.
const SLAB_WORDS: usize = 39_168;
const SLAB_PAGES: [u32; 2] = [18, 17];

#[derive(Clone, Debug, Serialize)]
pub struct PoolLayout {
    pub chunks: u32,
    pub sectors: u32,
    pub bricks: u32,
    /// Blocks per material kind (Bits2, Bits4, Raw16). The first two only
    /// say how much room they get together: how much of it each kind takes
    /// is up to the world (one with many materials needs far more 4-bit).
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
    /// Slabs that the 2-bit and 4-bit blocks share.
    fn slabs(&self) -> usize {
        let words = |k: MatKind| self.mat_blocks[k.index()] as usize * k.block_words();
        (words(MatKind::Bits2) + words(MatKind::Bits4)).div_ceil(SLAB_WORDS).max(2)
    }
    /// Word offset of each kind's region in the material buffer. Two kinds
    /// share one: their block numbers count the same words.
    pub fn mat_region_base(&self, kind: MatKind) -> usize {
        if kind == MatKind::Raw16 { self.slabs() * SLAB_WORDS } else { 0 }
    }
    pub fn material_words(&self) -> usize {
        let raw = MatKind::Raw16;
        self.slabs() * SLAB_WORDS + self.mat_blocks[raw.index()] as usize * raw.block_words()
    }
    pub fn total_bytes(&self) -> u64 {
        4 * (self.chunk_words() + self.sector_words() + self.brick_words() + self.brick_mat_words() + self.material_words()) as u64
    }
}

/// Pages of 2-bit and 4-bit material blocks out of shared slabs. A slab
/// belongs to one kind while any of its pages is used.
#[derive(Clone, Debug)]
struct Slabs {
    /// Used pages of each slab, a bit each.
    used: Vec<u32>,
    /// Slabs nobody uses.
    empty: Vec<u32>,
    /// Slabs of a kind with free pages.
    open: [Vec<u32>; 2],
    /// Pages in use per kind, now and at most.
    pages: [u32; 2],
    high: [u32; 2],
}

impl Slabs {
    fn new(n: usize) -> Self {
        Self {
            used: vec![0; n],
            empty: (0..n as u32).rev().collect(),
            open: Default::default(),
            pages: [0; 2],
            high: [0; 2],
        }
    }

    /// Pages this kind could still get.
    fn room(&self, k: usize) -> usize {
        let n = SLAB_PAGES[k];
        let open: u32 = self.open[k].iter().map(|&s| n - self.used[s as usize].count_ones()).sum();
        (open + self.empty.len() as u32 * n) as usize
    }

    fn alloc(&mut self, k: usize, pages: usize) -> Option<Vec<u32>> {
        if pages > self.room(k) {
            return None;
        }
        let n = SLAB_PAGES[k];
        let mut out = Vec::with_capacity(pages);
        while out.len() < pages {
            if self.open[k].is_empty() {
                self.open[k].extend(self.empty.pop());
            }
            let Some(&s) = self.open[k].last() else { break };
            let bits = &mut self.used[s as usize];
            while out.len() < pages && bits.count_ones() < n {
                let p = bits.trailing_ones();
                *bits |= 1 << p;
                out.push(s * n + p);
            }
            if bits.count_ones() == n {
                self.open[k].pop();
            }
        }
        self.pages[k] += pages as u32;
        self.high[k] = self.high[k].max(self.pages[k]);
        Some(out)
    }

    fn free(&mut self, k: usize, pages: &[u32]) {
        let n = SLAB_PAGES[k];
        for &p in pages {
            let s = p / n;
            let bits = &mut self.used[s as usize];
            debug_assert!(*bits & (1 << (p % n)) != 0, "a page freed twice");
            if bits.count_ones() == n {
                self.open[k].push(s);
            }
            *bits &= !(1 << (p % n));
            if *bits == 0 {
                self.open[k].retain(|&o| o != s);
                self.empty.push(s);
            }
        }
        self.pages[k] -= pages.len() as u32;
    }
}

/// Page allocator of the material blocks, by kind (`MatKind::index`).
#[derive(Clone, Debug)]
pub struct MatPools {
    slabs: Slabs,
    raw: PageAllocator,
}

impl MatPools {
    fn new(l: &PoolLayout) -> Self {
        Self {
            slabs: Slabs::new(l.slabs()),
            raw: PageAllocator::new(l.mat_blocks[2], MAT_PAGES[2]),
        }
    }

    pub fn page_size(&self, k: usize) -> u32 {
        MAT_PAGES[k]
    }

    fn alloc(&mut self, k: usize, blocks: usize) -> Option<Vec<u32>> {
        match k {
            2 => self.raw.alloc(blocks),
            _ => self.slabs.alloc(k, blocks.div_ceil(MAT_PAGES[k] as usize)),
        }
    }

    fn free(&mut self, k: usize, pages: &[u32]) {
        match k {
            2 => self.raw.free(pages),
            _ => self.slabs.free(k, pages),
        }
    }

    /// Block number in the kind's region of local block `i`.
    #[inline]
    pub fn global(&self, k: usize, pages: &[u32], i: usize) -> u32 {
        let p = MAT_PAGES[k] as usize;
        pages[i / p] * MAT_PAGES[k] + (i % p) as u32
    }

    /// Blocks in use, the most so far, and how many there could be now.
    fn usage(&self, k: usize) -> (u32, u32, u32) {
        if k == 2 {
            return (self.raw.used_elements(), self.raw.high_water_elements(), self.raw.capacity());
        }
        let s = &self.slabs;
        let most = s.pages[k] + s.room(k) as u32;
        (s.pages[k] * MAT_PAGES[k], s.high[k] * MAT_PAGES[k], most * MAT_PAGES[k])
    }

    fn fill(&self) -> f64 {
        let s = &self.slabs;
        let shared = 1.0 - s.empty.len() as f64 / s.used.len() as f64;
        shared.max(self.raw.used_elements() as f64 / self.raw.capacity().max(1) as f64)
    }
}

/// Page allocators for every pool.
pub struct Pools {
    pub layout: PoolLayout,
    pub chunk: PageAllocator,
    pub sector: PageAllocator,
    pub brick: PageAllocator,
    pub mats: MatPools,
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
            mats: MatPools::new(&layout),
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
            for (k, n) in blocks.into_iter().enumerate() {
                a.mats[k] = self.mats.alloc(k, n)?;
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
        for (k, m) in a.mats.iter().enumerate() {
            self.mats.free(k, m);
        }
    }

    pub fn usage(&self) -> PoolUsage {
        let u = |a: &PageAllocator| (a.used_elements(), a.high_water_elements(), a.capacity());
        PoolUsage {
            chunks: u(&self.chunk),
            sectors: u(&self.sector),
            bricks: u(&self.brick),
            mat_blocks: [0, 1, 2].map(|k| self.mats.usage(k)),
        }
    }

    /// Fraction of the fullest pool in use.
    pub fn fill(&self) -> f64 {
        let f = |a: &PageAllocator| a.used_elements() as f64 / a.capacity().max(1) as f64;
        [f(&self.chunk), f(&self.sector), f(&self.brick), self.mats.fill()]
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
    fn material_kinds_share_their_room() {
        let l = PoolLayout {
            chunks: 4,
            sectors: 8,
            bricks: 512,
            mat_blocks: [64 * 18 * 3, 32 * 17, 8],
        };
        let w = MatKind::ALL.map(MatKind::block_words);
        for k in 0..2 {
            assert_eq!(SLAB_PAGES[k] as usize * MAT_PAGES[k] as usize * w[k], SLAB_WORDS);
        }
        // Four slabs. All of them for either kind.
        let mut p = MatPools::new(&l);
        let all = p.alloc(1, 32 * 17 * 4).unwrap();
        assert!(p.alloc(1, 1).is_none() && p.alloc(0, 1).is_none());
        assert_eq!(p.fill(), 1.0);
        p.free(1, &all);
        assert_eq!((p.fill(), p.usage(0).0, p.usage(1).0), (0.0, 0, 0));
        // Mixed, no two blocks share a word, and what is freed comes back.
        let mut held: Vec<(usize, Vec<u32>)> = Vec::new();
        for step in 0..4000usize {
            if step % 3 == 2 && !held.is_empty() {
                let (k, pages) = held.swap_remove((step * 7) % held.len());
                p.free(k, &pages);
            } else if let Some(pages) = p.alloc(step * 5 % 2, 1 + step * 37 % 300) {
                held.push((step * 5 % 2, pages));
            }
            if step % 100 == 0 {
                let mut words = std::collections::HashSet::new();
                for (k, pages) in &held {
                    let size = MAT_PAGES[*k] as usize * SLAB_WORDS / (SLAB_PAGES[*k] * MAT_PAGES[*k]) as usize;
                    for q in pages {
                        let at = *q as usize * size;
                        assert!(at + size <= 4 * SLAB_WORDS);
                        assert!((at..at + size).step_by(2).all(|w| words.insert(w)), "two blocks in one place");
                    }
                }
            }
        }
        for (k, pages) in held {
            p.free(k, &pages);
        }
        assert_eq!(p.fill(), 0.0);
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
