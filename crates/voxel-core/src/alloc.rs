//! Fixed-capacity page allocators for the GPU pools.
//!
//! Every pool is allocated once at startup. A chunk's records are written
//! in runs of whole pages, so uploading a chunk costs one buffer write per
//! page instead of one per brick. Pages come from a free list; nothing ever
//! grows or moves.

#[derive(Clone, Debug)]
pub struct PageAllocator {
    page_size: u32,
    free: Vec<u32>,
    pages: u32,
    high_water: u32,
}

impl PageAllocator {
    /// `capacity` elements in pages of `page_size` elements.
    pub fn new(capacity: u32, page_size: u32) -> Self {
        assert!(page_size > 0);
        let pages = capacity / page_size;
        Self {
            page_size,
            free: (0..pages).rev().collect(),
            pages,
            high_water: 0,
        }
    }

    pub fn page_size(&self) -> u32 {
        self.page_size
    }

    pub fn capacity(&self) -> u32 {
        self.pages * self.page_size
    }

    pub fn pages_needed(&self, elements: usize) -> usize {
        elements.div_ceil(self.page_size as usize)
    }

    /// Allocate enough pages for `elements`, or none if the pool is full.
    pub fn alloc(&mut self, elements: usize) -> Option<Vec<u32>> {
        let n = self.pages_needed(elements);
        if n > self.free.len() {
            return None;
        }
        let at = self.free.len() - n;
        let pages = self.free.split_off(at);
        self.high_water = self.high_water.max(self.used_pages());
        Some(pages)
    }

    pub fn free(&mut self, pages: &[u32]) {
        self.free.extend_from_slice(pages);
        debug_assert!(self.free.len() as u32 <= self.pages);
    }

    pub fn used_pages(&self) -> u32 {
        self.pages - self.free.len() as u32
    }

    pub fn used_elements(&self) -> u32 {
        self.used_pages() * self.page_size
    }

    pub fn high_water_elements(&self) -> u32 {
        self.high_water * self.page_size
    }

    /// Global element index of local element `i` within an allocation.
    #[inline]
    pub fn global(&self, pages: &[u32], i: usize) -> u32 {
        let p = self.page_size as usize;
        pages[i / p] * self.page_size + (i % p) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_free_cycle() {
        let mut a = PageAllocator::new(1000, 100);
        let x = a.alloc(250).unwrap();
        assert_eq!(x.len(), 3);
        assert_eq!(a.used_pages(), 3);
        let y = a.alloc(700).unwrap();
        assert_eq!(y.len(), 7);
        assert!(a.alloc(1).is_none());
        a.free(&x);
        assert_eq!(a.used_pages(), 7);
        assert!(a.alloc(300).is_some());
        assert_eq!(a.high_water_elements(), 1000);
    }

    #[test]
    fn global_indices_are_unique() {
        let mut a = PageAllocator::new(64, 8);
        let _skip = a.alloc(8).unwrap();
        let p = a.alloc(20).unwrap();
        let g: std::collections::HashSet<u32> = (0..20).map(|i| a.global(&p, i)).collect();
        assert_eq!(g.len(), 20);
        assert!(g.iter().all(|&v| v < 64));
    }

    #[test]
    fn zero_elements_need_no_pages() {
        let mut a = PageAllocator::new(64, 8);
        assert_eq!(a.alloc(0).unwrap().len(), 0);
    }
}
