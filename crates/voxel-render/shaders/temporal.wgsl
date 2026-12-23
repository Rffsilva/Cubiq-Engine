// Temporal upscaler: reprojects last frame's output-resolution history with
// this frame's depth, clamps it to the current 3x3 neighbourhood and blends
// in the new jittered samples. Alpha holds the history age in frames.
//
// Cost is texture traffic at output resolution. Per output pixel (2x
// upscale, OPT_ defaults): 4 internal texel loads (a thread resolves a 2x2
// output quad from one 4x4 internal block: colour with the distance packed
// in alpha by shade.wgsl), one bilinear history fetch, one previous-depth
// load and one store. The current colour is filtered from the loaded taps
// instead of a second sample.
//
// DRAM bytes per output pixel (internal texels count 1/4 at 2x):
//   before: colour 8/4 + depth 4/4 + prev depth 4/4 + history 8 + store 8
//           = 20, then present reads 8 (and writes the 4-byte surface).
//   now:    colour 8/4 + prev depth 4/4 + history 4 + store 4 = 11, and
//           present reads 4 (OPT_TEMPORAL_PACKED_HISTORY).

@group(1) @binding(0) var colour_in: texture_2d<f32>;
@group(1) @binding(1) var depth_in: texture_2d<f32>;
@group(1) @binding(2) var prev_depth_in: texture_2d<f32>;
@group(1) @binding(4) var lin: sampler;

// HISTORY IO {
// Replaced by temporal_packed_io.wgsl when OPT_TEMPORAL_PACKED_HISTORY is
// on (shaders.rs): the binding types differ, which a const cannot switch.
@group(1) @binding(3) var history_in: texture_2d<f32>;
@group(1) @binding(5) var history_out: texture_storage_2d<rgba16float, write>;

// Last frame's colour (rgb) and age (a), bilinear at uv.
fn history_sample(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(history_in, lin, uv, 0.0);
}

fn history_store(p: vec2<u32>, v: vec4<f32>) {
    textureStore(history_out, vec2<i32>(p), v);
}
// HISTORY IO }

const MAX_AGE: f32 = 24.0;
// Distances at or above this in colour.a are sky (half float range).
const PACKED_SKY: f32 = 65000.0;

// Internal colour (rgb) and hit distance (w) at q.
fn tap(q: vec2<i32>) -> vec4<f32> {
    let c = textureLoad(colour_in, q, 0);
    if (OPT_TEMPORAL_PACKED_DEPTH) {
        return vec4<f32>(c.rgb, select(c.a, MISS_T, c.a >= PACKED_SKY));
    }
    return vec4<f32>(c.rgb, textureLoad(depth_in, q, 0).x);
}

fn tent(d: f32) -> f32 {
    return max(1.0 - abs(d), 0.0);
}

// Current frame's bilinear colour at internal position sp (OPT off: a
// hardware sample; on: filtered by the caller from its loaded taps).
fn sample_cur(sp: vec2<f32>) -> vec3<f32> {
    // Clamped to the rendered sub-rect: with dynamic resolution the texels
    // past it hold an older, larger frame (identical result at full size).
    let in_size = vec2<f32>(f32(frame.width), f32(frame.height));
    let c = clamp(sp, vec2<f32>(0.5), in_size - 0.5);
    return textureSampleLevel(colour_in, lin, c / vec2<f32>(frame.alloc_size), 0.0).rgb;
}

// Blend the reprojected history into `cur` for output pixel `p`.
// `lo`/`hi`: the neighbourhood colour bounds, `t`: its nearest distance.
fn resolve(p: vec2<u32>, cur: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>, t: f32) -> vec4<f32> {
    var out = vec4<f32>(cur, 1.0);
    if ((frame.flags & FLAG_TEMPORAL) != 0u && frame.history_valid != 0u) {
        let out_size = vec2<f32>(f32(frame.out_width), f32(frame.out_height));
        let uv = (vec2<f32>(p) + 0.5) / out_size;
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
            var ok = t >= 1.0e8 || abs(pt - expect) <= 0.04 * expect + 0.25;
            if (!ok && (frame.flags & FLAG_PEOPLE) != 0u) {
                // Hair: a hole last frame, a strand beside it.
                for (var k = 0; k < 4; k++) {
                    let o = vec2<i32>(select(0, select(-1, 1, k == 0), k < 2), select(0, select(-1, 1, k == 2), k >= 2));
                    let q = clamp(pp + o, vec2<i32>(0), vec2<i32>(frame.prev_size) - 1);
                    ok = ok || abs(textureLoad(prev_depth_in, q, 0).x - expect) <= 0.04 * expect + 0.25;
                }
            }
            if (ok) {
                let h = history_sample(pr.xy);
                let age = min(h.a + 1.0, MAX_AGE);
                let clamped = clamp(h.rgb, lo, hi);
                let w = 1.0 / age;
                out = vec4<f32>(mix(clamped, cur, max(w, 0.08)), age);
            }
        }
    }
    return out;
}

// One output pixel from its own 3x3 neighbourhood (downscaling, or
// OPT_TEMPORAL_QUAD off).
fn resolve_pixel(p: vec2<u32>) {
    let out_size = vec2<f32>(f32(frame.out_width), f32(frame.out_height));
    let in_size = vec2<f32>(f32(frame.width), f32(frame.height));
    let uv = (vec2<f32>(p) + 0.5) / out_size;
    // Current frame: sample position in internal pixels, undoing the jitter.
    let sp = uv * in_size - frame.jitter;
    let ci = clamp(vec2<i32>(floor(sp)), vec2<i32>(0), vec2<i32>(in_size) - 1);
    var lo = vec3<f32>(1e9);
    var hi = vec3<f32>(-1e9);
    var t = 3.0e38;
    var cur = vec3<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let cross_skip = OPT_TEMPORAL_CROSS && i != 0 && j != 0;
            if (cross_skip && !OPT_TEMPORAL_TAP_FILTER) {
                continue;
            }
            let q = clamp(ci + vec2<i32>(i, j), vec2<i32>(0), vec2<i32>(in_size) - 1);
            let s = tap(q);
            if (OPT_TEMPORAL_TAP_FILTER) {
                // Tent weights = bilinear filter at sp (texel centres at
                // unclamped positions: clamp-to-edge like the sampler).
                let c = vec2<f32>(ci + vec2<i32>(i, j)) + 0.5;
                cur += s.rgb * (tent(sp.x - c.x) * tent(sp.y - c.y));
            }
            if (cross_skip) {
                continue;
            }
            lo = min(lo, s.rgb);
            hi = max(hi, s.rgb);
            // Nearest depth in the neighbourhood keeps thin edges stable.
            t = min(t, s.w);
        }
    }
    if (!OPT_TEMPORAL_TAP_FILTER) {
        cur = sample_cur(sp);
    }
    history_store(p, resolve(p, cur, lo, hi, t));
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!OPT_TEMPORAL_QUAD) {
        if (gid.x < frame.out_width && gid.y < frame.out_height) {
            resolve_pixel(gid.xy);
        }
        return;
    }
    // One 2x2 output quad per thread.
    let p0 = gid.xy * 2u;
    if (p0.x >= frame.out_width || p0.y >= frame.out_height) {
        return;
    }
    let out_size = vec2<f32>(f32(frame.out_width), f32(frame.out_height));
    let in_size = vec2<f32>(f32(frame.width), f32(frame.height));
    if (in_size.x > out_size.x || in_size.y > out_size.y || OPT_TEMPORAL_CROSS) {
        // Downscaling: a quad's neighbourhoods need not fit one 4x4 block.
        for (var k = 0u; k < 4u; k++) {
            let p = p0 + vec2<u32>(k & 1u, k >> 1u);
            if (p.x < frame.out_width && p.y < frame.out_height) {
                resolve_pixel(p);
            }
        }
        return;
    }
    // Upscaling: neighbouring output pixels are at most one internal pixel
    // apart, so the quad's four 3x3 neighbourhoods lie in the 4x4 block
    // around the top-left pixel's internal pixel cb. The block is walked a
    // row at a time and folded into per-pixel bounds and filtered colour,
    // so few registers stay live (occupancy).
    let maxc = vec2<i32>(in_size) - 1;
    let sp0 = (vec2<f32>(p0) + 0.5) / out_size * in_size - frame.jitter;
    let cb = clamp(vec2<i32>(floor(sp0)), vec2<i32>(0), maxc);
    var sp: array<vec2<f32>, 4>;
    var right: array<bool, 4>;
    var down: array<bool, 4>;
    var lo: array<vec4<f32>, 4>;
    var hi: array<vec3<f32>, 4>;
    var cur: array<vec3<f32>, 4>;
    for (var k = 0; k < 4; k++) {
        let p = p0 + vec2<u32>(u32(k & 1), u32(k >> 1u));
        sp[k] = (vec2<f32>(p) + 0.5) / out_size * in_size - frame.jitter;
        let ci = clamp(vec2<i32>(floor(sp[k])), vec2<i32>(0), maxc);
        // 0 or 1 per axis (clamped against float rounding at integers).
        let o = clamp(ci - cb, vec2<i32>(0), vec2<i32>(1));
        right[k] = o.x != 0;
        down[k] = o.y != 0;
        lo[k] = vec4<f32>(3.0e38);
        hi[k] = vec3<f32>(-3.0e38);
        cur[k] = vec3<f32>(0.0);
    }
    for (var r = 0; r < 4; r++) {
        let y = cb.y + r - 1;
        let qy = clamp(y, 0, maxc.y);
        let a = tap(vec2<i32>(clamp(cb.x - 1, 0, maxc.x), qy));
        let b = tap(vec2<i32>(cb.x, qy));
        let c = tap(vec2<i32>(min(cb.x + 1, maxc.x), qy));
        let d = tap(vec2<i32>(min(cb.x + 2, maxc.x), qy));
        // Row bounds over columns 0..2 (l) and 1..3 (r); w: nearest distance.
        let lm = min(b, c);
        let hm = max(b.rgb, c.rgb);
        let lo_l = min(lm, a);
        let lo_r = min(lm, d);
        let hi_l = max(hm, a.rgb);
        let hi_r = max(hm, d.rgb);
        let cy = f32(y) + 0.5;
        let cx = f32(cb.x - 1) + 0.5;
        for (var k = 0; k < 4; k++) {
            // Row r is in pixel k's neighbourhood unless it is row 3 (k is
            // not down) or row 0 (k is down).
            let in_rows = select(r != 3, r != 0, down[k]);
            if (in_rows) {
                lo[k] = min(lo[k], select(lo_l, lo_r, right[k]));
                hi[k] = max(hi[k], select(hi_l, hi_r, right[k]));
            }
            if (OPT_TEMPORAL_TAP_FILTER) {
                // Tent weights = bilinear filter at sp (texel centres at
                // unclamped positions: clamp-to-edge like the sampler).
                let s = sp[k];
                let wy = tent(s.y - cy);
                let wx = vec4<f32>(tent(s.x - cx), tent(s.x - cx - 1.0), tent(s.x - cx - 2.0), tent(s.x - cx - 3.0)) * wy;
                cur[k] += a.rgb * wx.x + b.rgb * wx.y + c.rgb * wx.z + d.rgb * wx.w;
            }
        }
    }
    for (var k = 0; k < 4; k++) {
        let p = p0 + vec2<u32>(u32(k & 1), u32(k >> 1u));
        if (p.x >= frame.out_width || p.y >= frame.out_height) {
            continue;
        }
        var c = cur[k];
        if (!OPT_TEMPORAL_TAP_FILTER) {
            c = sample_cur(sp[k]);
        }
        history_store(p, resolve(p, c, lo[k].rgb, hi[k], lo[k].w));
    }
}
