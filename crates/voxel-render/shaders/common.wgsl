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

// Packed temporal history (OPT_TEMPORAL_PACKED_HISTORY): one u32 per pixel,
// half the bytes of rgba16float. Bits 0-23: r, g, b mantissas (8 bits each)
// under a shared exponent in bits 24-28 (0 = black); bits 29-31: an age
// code (HISTORY_AGES). Relative precision is 1/256 of the brightest
// channel; the encoder rounds stochastically so the 8% per-frame blend
// cannot stall on a rounding step.
const HISTORY_EXP_BIAS: i32 = 20;
// Above this, colours saturate (2^11).
const HISTORY_MAX: f32 = 2047.0;

fn history_age(code: u32) -> f32 {
    // Ages the blend can tell apart: w = max(1/age, 0.08) stops changing at
    // 12.5, and 7 -> 8 and 9 -> 12 differ by a few percent of weight.
    var ages = array<f32, 8>(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 13.0);
    return ages[min(code, 7u)];
}

// Smallest code whose age is at least `age`, so age + 1 always advances.
fn history_age_code(age: f32) -> u32 {
    if (age <= 6.0) {
        return u32(max(ceil(age), 1.0)) - 1u;
    }
    return select(7u, 6u, age <= 8.0);
}

// `dither` in [0, 1): stochastic rounding offset.
fn pack_history(rgb: vec3<f32>, code: u32, dither: f32) -> u32 {
    let c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(HISTORY_MAX));
    let m = max(c.r, max(c.g, c.b));
    if (!(m >= 1.0e-6)) {
        return code << 29u;
    }
    // m = fract * 2^e with fract in [0.5, 1): e in -19..11.
    let e = max(frexp(m).exp, 1 - HISTORY_EXP_BIAS);
    let q = vec3<u32>(min(floor(c * exp2(f32(8 - e)) + dither), vec3<f32>(255.0)));
    return q.r | (q.g << 8u) | (q.b << 16u) | (u32(e + HISTORY_EXP_BIAS) << 24u) | (code << 29u);
}

fn unpack_history_rgb(v: u32) -> vec3<f32> {
    let eb = (v >> 24u) & 31u;
    let q = vec3<f32>(vec3<u32>(v, v >> 8u, v >> 16u) & vec3<u32>(255u));
    return select(vec3<f32>(0.0), q * exp2(f32(i32(eb) - HISTORY_EXP_BIAS - 8)), eb != 0u);
}
