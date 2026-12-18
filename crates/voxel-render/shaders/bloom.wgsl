// Bloom: a chain of half-size images from the output colour, then back up
// with a tent filter, each level adding its own. present.wgsl adds the top
// of the chain. Every entry point reads `src` with bilinear taps and writes
// `dst`; sizes come from the textures.

struct BloomParams {
    exposure: f32,
    // Soft threshold: colour (after exposure) brighter than this blooms.
    threshold: f32,
    knee: f32,
    _pad: f32,
}

@group(0) @binding(0) var<uniform> bp: BloomParams;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var lin: sampler;
// up: this level's downsampled image, added to the upsampled coarser one.
@group(0) @binding(3) var add_in: texture_2d<f32>;
@group(0) @binding(4) var dst: texture_storage_2d<rgba16float, write>;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn dst_uv(gid: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(gid) + 0.5) / vec2<f32>(textureDimensions(dst));
}

fn tap(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(src, lin, uv, 0.0).rgb;
}

// First level, from the output colour (any power-of-two step down): four
// bilinear taps, each weighted down by its brightness so single very bright
// pixels do not flicker, then the soft threshold.
@compute @workgroup_size(8, 8, 1)
fn prefilter(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid.xy >= textureDimensions(dst))) {
        return;
    }
    let uv = dst_uv(gid.xy);
    let step = vec2<f32>(textureDimensions(src)) / vec2<f32>(textureDimensions(dst));
    let o = 0.25 * step / vec2<f32>(textureDimensions(src));
    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var i = 0; i < 4; i++) {
        let s = vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0);
        let c = max(tap(uv + s * o), vec3<f32>(0.0)) * bp.exposure;
        let w = 1.0 / (1.0 + luma(c));
        sum += c * w;
        wsum += w;
    }
    let c = sum / wsum;
    let l = luma(c);
    var soft = clamp(l - bp.threshold + bp.knee, 0.0, 2.0 * bp.knee);
    soft = soft * soft / (4.0 * bp.knee + 1e-4);
    let k = max(soft, l - bp.threshold) / max(l, 1e-4);
    textureStore(dst, gid.xy, vec4<f32>(c * k, 1.0));
}

// Half size: four bilinear taps one source texel from the centre (a 4x4
// box).
@compute @workgroup_size(8, 8, 1)
fn down(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid.xy >= textureDimensions(dst))) {
        return;
    }
    let uv = dst_uv(gid.xy);
    let o = 1.0 / vec2<f32>(textureDimensions(src));
    let c = tap(uv + vec2<f32>(-o.x, -o.y)) + tap(uv + vec2<f32>(o.x, -o.y)) + tap(uv + vec2<f32>(-o.x, o.y)) + tap(uv + o);
    textureStore(dst, gid.xy, vec4<f32>(c * 0.25, 1.0));
}

// Double size: 3x3 tent of the coarser level plus this level.
@compute @workgroup_size(8, 8, 1)
fn up(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid.xy >= textureDimensions(dst))) {
        return;
    }
    let uv = dst_uv(gid.xy);
    let o = 1.0 / vec2<f32>(textureDimensions(src));
    var c = tap(uv) * 4.0;
    c += (tap(uv + vec2<f32>(o.x, 0.0)) + tap(uv - vec2<f32>(o.x, 0.0)) + tap(uv + vec2<f32>(0.0, o.y)) + tap(uv - vec2<f32>(0.0, o.y))) * 2.0;
    c += tap(uv + o) + tap(uv - o) + tap(uv + vec2<f32>(o.x, -o.y)) + tap(uv + vec2<f32>(-o.x, o.y));
    let own = textureLoad(add_in, vec2<i32>(gid.xy), 0).rgb;
    textureStore(dst, gid.xy, vec4<f32>(c / 16.0 + own, 1.0));
}
