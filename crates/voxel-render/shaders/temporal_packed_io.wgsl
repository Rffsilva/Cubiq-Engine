// Packed history IO for temporal.wgsl (OPT_TEMPORAL_PACKED_HISTORY; see
// pack_history in common.wgsl). Replaces the HISTORY IO block.
@group(1) @binding(3) var history_in: texture_2d<u32>;
@group(1) @binding(5) var history_out: texture_storage_2d<r32uint, write>;

// Bilinear over four loads (integer textures do not filter). The age is
// filtered as its code and rounded, like the float path filters the age.
fn history_sample(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(history_in));
    let x = uv * vec2<f32>(size) - 0.5;
    let fl = floor(x);
    let f = x - fl;
    let i0 = clamp(vec2<i32>(fl), vec2<i32>(0), size - 1);
    let i1 = min(vec2<i32>(fl) + 1, size - 1);
    let a = textureLoad(history_in, i0, 0).x;
    let b = textureLoad(history_in, vec2<i32>(i1.x, i0.y), 0).x;
    let c = textureLoad(history_in, vec2<i32>(i0.x, i1.y), 0).x;
    let d = textureLoad(history_in, i1, 0).x;
    let top = mix(vec4<f32>(unpack_history_rgb(a), f32(a >> 29u)), vec4<f32>(unpack_history_rgb(b), f32(b >> 29u)), f.x);
    let bot = mix(vec4<f32>(unpack_history_rgb(c), f32(c >> 29u)), vec4<f32>(unpack_history_rgb(d), f32(d >> 29u)), f.x);
    let h = mix(top, bot, f.y);
    return vec4<f32>(h.rgb, history_age(u32(h.a + 0.5)));
}

fn history_store(p: vec2<u32>, v: vec4<f32>) {
    let dither = f32(hash3(i32(p.x), i32(p.y), i32(frame.frame_index), 0x51f1u) >> 8u) * (1.0 / 16777216.0);
    textureStore(history_out, vec2<i32>(p), vec4<u32>(pack_history(v.rgb, history_age_code(v.a), dither), 0u, 0u, 0u));
}
