// Temporal upscaler: reprojects last frame's output-resolution history with
// this frame's depth, clamps it to the current 3x3 neighbourhood and blends
// in the new jittered samples. Alpha holds the history age in frames.

@group(1) @binding(0) var colour_in: texture_2d<f32>;
@group(1) @binding(1) var depth_in: texture_2d<f32>;
@group(1) @binding(2) var prev_depth_in: texture_2d<f32>;
@group(1) @binding(3) var history_in: texture_2d<f32>;
@group(1) @binding(4) var lin: sampler;
@group(1) @binding(5) var history_out: texture_storage_2d<rgba16float, write>;

const MAX_AGE: f32 = 24.0;

fn project_prev(rel: vec3<f32>) -> vec3<f32> {
    // Returns (uv, valid).
    let z = dot(rel, frame.prev_forward);
    if (z <= 1e-4) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let sx = dot(rel, frame.prev_right) / (z * dot(frame.prev_right, frame.prev_right));
    let sy = dot(rel, frame.prev_up) / (z * dot(frame.prev_up, frame.prev_up));
    return vec3<f32>(sx * 0.5 + 0.5, 0.5 - sy * 0.5, 1.0);
}

// The 3x3 neighbourhoods of a workgroup's 8x8 output pixels cover at most
// TILE_N x TILE_N internal pixels (upscaling): colour and depth are loaded
// into workgroup memory once instead of 18 texture reads per output pixel.
const TILE_N: i32 = 12;
var<workgroup> tile_cd: array<vec4<f32>, 144>;

fn group_base(wid: vec2<u32>, out_size: vec2<f32>, in_size: vec2<f32>) -> vec2<i32> {
    let uv0 = (vec2<f32>(wid * 8u) + 0.5) / out_size;
    return vec2<i32>(floor(uv0 * in_size - frame.jitter)) - 1;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let out_size = vec2<f32>(f32(frame.out_width), f32(frame.out_height));
    let in_size = vec2<f32>(f32(frame.width), f32(frame.height));
    let base = group_base(wid.xy, out_size, in_size);
    for (var k = li; OPT_TEMPORAL_TILE && k < u32(TILE_N * TILE_N); k += 64u) {
        let q = clamp(base + vec2<i32>(i32(k) % TILE_N, i32(k) / TILE_N), vec2<i32>(0), vec2<i32>(in_size) - 1);
        tile_cd[k] = vec4<f32>(textureLoad(colour_in, q, 0).rgb, textureLoad(depth_in, q, 0).x);
    }
    workgroupBarrier();
    if (gid.x >= frame.out_width || gid.y >= frame.out_height) {
        return;
    }
    let alloc = vec2<f32>(frame.alloc_size);
    let uv = (vec2<f32>(gid.xy) + 0.5) / out_size;

    // Current frame: sample position in internal pixels, undoing the jitter.
    let sp = uv * in_size - frame.jitter;
    let cur = textureSampleLevel(colour_in, lin, sp / alloc, 0.0).rgb;
    let ci = clamp(vec2<i32>(floor(sp)), vec2<i32>(0), vec2<i32>(in_size) - 1);
    var lo = vec3<f32>(1e9);
    var hi = vec3<f32>(-1e9);
    var t = 3.0e38;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            if (OPT_TEMPORAL_CROSS && i != 0 && j != 0) {
                continue;
            }
            let q = clamp(ci + vec2<i32>(i, j), vec2<i32>(0), vec2<i32>(in_size) - 1);
            let r = q - base;
            var s: vec4<f32>;
            if (OPT_TEMPORAL_TILE && all(r >= vec2<i32>(0)) && all(r < vec2<i32>(TILE_N))) {
                s = tile_cd[r.y * TILE_N + r.x];
            } else {
                // Downscaling (internal larger than output): read directly.
                s = vec4<f32>(textureLoad(colour_in, q, 0).rgb, textureLoad(depth_in, q, 0).x);
            }
            lo = min(lo, s.rgb);
            hi = max(hi, s.rgb);
            // Nearest depth in the neighbourhood keeps thin edges stable.
            t = min(t, s.w);
        }
    }

    var out = vec4<f32>(cur, 1.0);
    if ((frame.flags & FLAG_TEMPORAL) != 0u && frame.history_valid != 0u) {
        let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let d = normalize(frame.forward + frame.right * ndc.x + frame.up * ndc.y);
        let world = d * min(t, 1.0e6);
        let rel = world - frame.prev_delta;
        let pr = project_prev(rel);
        if (pr.z > 0.0 && all(pr.xy >= vec2<f32>(0.0)) && all(pr.xy <= vec2<f32>(1.0))) {
            // Disocclusion check against last frame's depth.
            let pp = clamp(vec2<i32>(pr.xy * vec2<f32>(frame.prev_size)), vec2<i32>(0), vec2<i32>(frame.prev_size) - 1);
            let pt = textureLoad(prev_depth_in, pp, 0).x;
            let expect = length(rel);
            let ok = t >= 1.0e8 || abs(pt - expect) <= 0.04 * expect + 0.25;
            if (ok) {
                let h = textureSampleLevel(history_in, lin, pr.xy, 0.0);
                let age = min(h.a + 1.0, MAX_AGE);
                let clamped = clamp(h.rgb, lo, hi);
                let w = 1.0 / age;
                out = vec4<f32>(mix(clamped, cur, max(w, 0.08)), age);
            }
        }
    }
    textureStore(history_out, vec2<i32>(gid.xy), out);
}
