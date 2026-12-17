//! Occupancy masks.
//!
//! A brick holds 8x8x8 voxels and a sector holds 8x8x8 bricks; both are
//! described by a 512-bit mask stored as sixteen `u32` words, bit order
//! `x + 8y + 64z`, so two consecutive words are one z-slice. A chunk holds
//! 4x4x4 sectors in a 64-bit mask, bit order `x + 4y + 16z`.

use bytemuck::{Pod, Zeroable};

/// 512-bit occupancy mask for an 8^3 cell group.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct Mask512(pub [u32; 16]);

impl Mask512 {
    pub const FULL: Self = Self([u32::MAX; 16]);

    #[inline]
    pub fn index(x: u32, y: u32, z: u32) -> u32 {
        debug_assert!(x < 8 && y < 8 && z < 8);
        x + 8 * y + 64 * z
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32, z: u32) -> bool {
        let i = Self::index(x, y, z);
        (self.0[(i >> 5) as usize] >> (i & 31)) & 1 != 0
    }

    #[inline]
    pub fn set(&mut self, x: u32, y: u32, z: u32, v: bool) {
        let i = Self::index(x, y, z);
        let w = &mut self.0[(i >> 5) as usize];
        if v {
            *w |= 1 << (i & 31);
        } else {
            *w &= !(1 << (i & 31));
        }
    }

    pub fn count(&self) -> u32 {
        self.0.iter().map(|w| w.count_ones()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&w| w == 0)
    }

    pub fn is_full(&self) -> bool {
        self.0.iter().all(|&w| w == u32::MAX)
    }
}

/// 64-bit occupancy mask for a 4^3 cell group, as two `u32` words.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct Mask64(pub [u32; 2]);

impl Mask64 {
    #[inline]
    pub fn index(x: u32, y: u32, z: u32) -> u32 {
        debug_assert!(x < 4 && y < 4 && z < 4);
        x + 4 * y + 16 * z
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32, z: u32) -> bool {
        let i = Self::index(x, y, z);
        (self.0[(i >> 5) as usize] >> (i & 31)) & 1 != 0
    }

    #[inline]
    pub fn set(&mut self, x: u32, y: u32, z: u32, v: bool) {
        let i = Self::index(x, y, z);
        let w = &mut self.0[(i >> 5) as usize];
        if v {
            *w |= 1 << (i & 31);
        } else {
            *w &= !(1 << (i & 31));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0 == [0, 0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask512_order_and_slices() {
        let mut m = Mask512::default();
        m.set(7, 7, 0, true);
        // x + 8y = 63 -> second word of the z = 0 slice.
        assert_eq!(m.0[1], 1 << 31);
        m.set(0, 0, 1, true);
        assert_eq!(m.0[2], 1);
        assert_eq!(m.count(), 2);
        m.set(7, 7, 0, false);
        assert!(!m.get(7, 7, 0));
        assert!(m.get(0, 0, 1));
    }

    #[test]
    fn mask512_every_bit_unique() {
        let mut m = Mask512::default();
        for z in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    assert!(!m.get(x, y, z));
                    m.set(x, y, z, true);
                }
            }
        }
        assert!(m.is_full());
    }

    #[test]
    fn mask64_every_bit_unique() {
        let mut m = Mask64::default();
        for z in 0..4 {
            for y in 0..4 {
                for x in 0..4 {
                    assert!(!m.get(x, y, z));
                    m.set(x, y, z, true);
                }
            }
        }
        assert_eq!(m.0, [u32::MAX; 2]);
    }
}
