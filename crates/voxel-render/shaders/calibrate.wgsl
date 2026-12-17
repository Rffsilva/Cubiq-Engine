// P0 calibration: every pixel's ray takes exactly `steps` DDA steps through
// the bit volume, reading one mask word and testing one bit per step. No
// early exit, so the cost is steps x pixels and the result is a throughput
// figure: hierarchy steps per millisecond.
//
// Mode 0 (coherent): pinhole camera rays, neighbours read neighbouring
// memory, like primary rays. Mode 1 (incoherent): hashed origin and
// direction per pixel, like shadow or bounce rays.

struct CalibParams {
    origin: vec3<f32>,
    steps: u32,
    forward: vec3<f32>,
    mode: u32,
    right: vec3<f32>,
    width: u32,
    up: vec3<f32>,
    height: u32,
    n: i32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

@group(0) @binding(0) var<uniform> params: CalibParams;
@group(0) @binding(1) var<storage, read> volume: array<u32>;
@group(0) @binding(2) var<storage, read_write> checksums: array<u32>;

fn unit_from_bits(h: u32) -> f32 {
    return f32(h & 0xffffu) / 32768.0 - 1.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.width || gid.y >= params.height) {
        return;
    }
    let n = params.n;
    var o: vec3<f32>;
    var d: vec3<f32>;
    if (params.mode == 0u) {
        let u = (f32(gid.x) + 0.5) / f32(params.width) * 2.0 - 1.0;
        let v = 1.0 - (f32(gid.y) + 0.5) / f32(params.height) * 2.0;
        o = params.origin;
        d = params.forward + u * params.right + v * params.up;
    } else {
        let h = hash_u32(gid.x * 0x9e3779b9u ^ (gid.y + 1u) * 0x85ebca6bu);
        let h1 = hash_u32(h ^ 1u);
        let h2 = hash_u32(h ^ 2u);
        let h3 = hash_u32(h ^ 3u);
        o = vec3<f32>(f32(h1 >> 16u), f32(h2 >> 16u), f32(h3 >> 16u)) / 65536.0 * f32(n);
        d = vec3<f32>(unit_from_bits(h1), unit_from_bits(h2), unit_from_bits(h3));
    }
    d = select(d, vec3<f32>(1e-6), abs(d) < vec3<f32>(1e-6));

    var cell = vec3<i32>(floor(o));
    let step = vec3<i32>(sign(d));
    let inv = 1.0 / d;
    let t_delta = abs(inv);
    var t_max = (vec3<f32>(cell) + select(vec3<f32>(0.0), vec3<f32>(1.0), d > vec3<f32>(0.0)) - o) * inv;
    let mask = n - 1;

    var acc = 2166136261u;
    for (var k = 0u; k < params.steps; k++) {
        let c = cell & vec3<i32>(mask);
        let word = volume[calib_word_index(c, n)];
        let bit = (word >> u32(c.x & 31)) & 1u;
        acc = (acc ^ (word + bit)) * 16777619u;
        if (t_max.x < t_max.y && t_max.x < t_max.z) {
            cell.x += step.x;
            t_max.x += t_delta.x;
        } else if (t_max.y < t_max.z) {
            cell.y += step.y;
            t_max.y += t_delta.y;
        } else {
            cell.z += step.z;
            t_max.z += t_delta.z;
        }
    }
    checksums[gid.y * params.width + gid.x] = acc;
}
