// Packed history source for present.wgsl (OPT_TEMPORAL_PACKED_HISTORY):
// the history is at output size, so each fragment loads its own texel.
@group(0) @binding(1) var src: texture_2d<u32>;

fn src_colour(uv: vec2<f32>, px: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(src));
    return unpack_history_rgb(textureLoad(src, clamp(vec2<i32>(px), vec2<i32>(0), size - 1), 0).x);
}
