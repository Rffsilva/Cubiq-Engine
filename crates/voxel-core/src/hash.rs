//! Integer hashes shared bit-for-bit with the WGSL shaders.
//!
//! Any change here must be mirrored in `voxel-render/shaders/common.wgsl`;
//! the self test compares GPU and CPU results.

/// 32-bit integer hash (lowbias32 by Chris Wellons).
#[inline]
pub fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// Hash of three integer coordinates and a seed.
#[inline]
pub fn hash3(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = hash_u32(seed ^ 0x9e37_79b9);
    h = hash_u32(h ^ x as u32);
    h = hash_u32(h ^ y as u32);
    hash_u32(h ^ z as u32)
}

/// Hash of two integer coordinates and a seed.
#[inline]
pub fn hash2(x: i32, z: i32, seed: u32) -> u32 {
    let mut h = hash_u32(seed ^ 0x85eb_ca6b);
    h = hash_u32(h ^ x as u32);
    hash_u32(h ^ z as u32)
}

/// A fast hasher for small integer keys (voxel, brick and cell
/// coordinates) in hash maps that are never fed hostile input. Much
/// cheaper than the standard SipHash; the result does not depend on the
/// machine, so iteration order is the same everywhere.
#[derive(Clone, Copy, Default)]
pub struct IntHasher(u64);

impl IntHasher {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

impl std::hash::Hasher for IntHasher {
    #[inline]
    fn finish(&self) -> u64 {
        // Mix the high bits down: the table uses both ends of the hash.
        let h = self.0;
        (h ^ (h >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(26)
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            self.add(u64::from_le_bytes(b));
        }
    }
    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }
    #[inline]
    fn write_u16(&mut self, v: u16) {
        self.add(v as u64);
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.add(v as u64);
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
    #[inline]
    fn write_i8(&mut self, v: i8) {
        self.add(v as u8 as u64);
    }
    #[inline]
    fn write_i16(&mut self, v: i16) {
        self.add(v as u16 as u64);
    }
    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.add(v as u32 as u64);
    }
    #[inline]
    fn write_i64(&mut self, v: i64) {
        self.add(v as u64);
    }
}

/// `HashMap` with [`IntHasher`].
pub type IntMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<IntHasher>>;
/// `HashSet` with [`IntHasher`].
pub type IntSet<K> = std::collections::HashSet<K, std::hash::BuildHasherDefault<IntHasher>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        // Pinned so an accidental change to the hash is caught: the WGSL copy
        // has the same values checked by the GPU self test.
        assert_eq!(hash_u32(0), 0);
        assert_eq!(hash_u32(1), 1_753_845_952);
        assert_ne!(hash3(1, 2, 3, 7), hash3(3, 2, 1, 7));
    }

    #[test]
    fn int_map_spreads_coordinates() {
        use std::hash::{BuildHasher, BuildHasherDefault};
        let b = BuildHasherDefault::<IntHasher>::default();
        // Neighbouring coordinates must differ in the low bits and in the
        // top seven (the table's control byte).
        let mut low = std::collections::HashSet::new();
        let mut high = std::collections::HashSet::new();
        for x in -8..8i32 {
            for y in -8..8i32 {
                for z in -8..8i32 {
                    let h = b.hash_one([x, y, z]);
                    low.insert(h & 0xfff);
                    high.insert(h >> 57);
                }
            }
        }
        assert!(low.len() > 2400, "low bits collide: {}", low.len());
        assert_eq!(high.len(), 128);
        let mut m: IntMap<(i8, i32, i32), u32> = IntMap::default();
        m.insert((0, 3, -4), 7);
        assert_eq!(m.get(&(0, 3, -4)), Some(&7));
    }
}
