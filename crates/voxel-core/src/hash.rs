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
}
