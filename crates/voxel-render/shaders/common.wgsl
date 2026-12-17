// Shared helpers. Prepended to every shader module by voxel-render.
// The hashes and the calibration volume content must match
// voxel-core/src/hash.rs and voxel-trace-cpu/src/calibration.rs bit for bit.

fn hash_u32(v: u32) -> u32 {
    var x = v;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

fn hash3(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    var h = hash_u32(seed ^ 0x9e3779b9u);
    h = hash_u32(h ^ bitcast<u32>(x));
    h = hash_u32(h ^ bitcast<u32>(y));
    return hash_u32(h ^ bitcast<u32>(z));
}

fn hash2(x: i32, z: i32, seed: u32) -> u32 {
    var h = hash_u32(seed ^ 0x85ebca6bu);
    h = hash_u32(h ^ bitcast<u32>(x));
    return hash_u32(h ^ bitcast<u32>(z));
}

// P0 calibration volume: an N^3 bit grid (N a power of two, 1024 = 128 MB).
// Blocky terrain plus sparse floating cubes, all integer math so the CPU
// reference reproduces it exactly.
fn calib_solid(x: i32, y: i32, z: i32, n: i32) -> bool {
    let h = n / 4 + i32(hash2(x >> 6u, z >> 6u, 1u) & 31u) + i32(hash2(x >> 3u, z >> 3u, 2u) & 7u);
    if (y < h) {
        return true;
    }
    if ((hash3(x >> 4u, y >> 4u, z >> 4u, 3u) & 63u) == 0u) {
        let l = vec3<i32>(x & 15, y & 15, z & 15);
        return all(l >= vec3<i32>(6)) && all(l < vec3<i32>(10));
    }
    return false;
}

// Word index of voxel (x, y, z) in an N^3 bit volume stored as u32 words
// along x.
fn calib_word_index(c: vec3<i32>, n: i32) -> u32 {
    let w = n >> 5u;
    return u32((c.z * n + c.y) * w + (c.x >> 5u));
}
