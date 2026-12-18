// Light cache resolve (gi.wgsl): one thread per slot. Folds this frame's
// samples into the slot's running average, clears them, and forgets slots
// nobody sampled for GI_EVICT_FRAMES.

// Unused here, but gi.wgsl's helpers read it.
@group(1) @binding(0) var<uniform> light: Light;

@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let s = gid.x;
    if (s > GI_SLOT_MASK) {
        return;
    }
    let now = frame.frame_index & 0xffffffu;
    let b = s * 4u;
    let n = atomicLoad(&gi_accum[b + 3u]);
    let v = gi_vals[s];
    if (n > 0u) {
        let sum = vec3<f32>(f32(atomicLoad(&gi_accum[b])), f32(atomicLoad(&gi_accum[b + 1u])), f32(atomicLoad(&gi_accum[b + 2u])));
        atomicStore(&gi_accum[b], 0u);
        atomicStore(&gi_accum[b + 1u], 0u);
        atomicStore(&gi_accum[b + 2u], 0u);
        atomicStore(&gi_accum[b + 3u], 0u);
        let mean = sum / (f32(n) * GI_FIXED);
        let had = select(0u, min(v.y & 255u, GI_MAX_HISTORY), v.y != 0u);
        let old = unpack_history_rgb(v.x);
        let rgb = mix(old, mean, f32(n) / f32(n + had));
        let dither = f32(hash_u32(s ^ (frame.frame_index * 0x9e3779b9u)) >> 8u) / 16777216.0;
        gi_vals[s] = vec2<u32>(pack_history(rgb, 0u, dither), min(had + n, 255u) | (now << 8u));
    } else if (v.y != 0u && ((now - (v.y >> 8u)) & 0xffffffu) > GI_EVICT_FRAMES) {
        gi_vals[s] = vec2<u32>(0u);
        atomicStore(&gi_keys[s], 0u);
    }
}
