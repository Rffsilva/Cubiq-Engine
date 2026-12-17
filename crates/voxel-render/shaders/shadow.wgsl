// Sun shadow at half resolution: one ray per 2x2 pixel block, from a pixel
// of the block that rotates every frame (the temporal pass averages them),
// toward a slightly jittered sun. Writes (lit, distance of the traced pixel)
// so shading can reject samples from another surface.

@group(1) @binding(0) var depth_in: texture_2d<f32>;
@group(1) @binding(1) var id_in: texture_2d<u32>;
@group(1) @binding(2) var shadow_out: texture_storage_2d<rg32float, write>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) hid: vec3<u32>) {
    let half = (vec2<u32>(frame.width, frame.height) + vec2<u32>(1u)) / 2u;
    if (hid.x >= half.x || hid.y >= half.y) {
        return;
    }
    let k = frame.frame_index % 4u;
    let pick = vec2<u32>(k & 1u, (k >> 1u) ^ (k & 1u));
    let gid = min(hid.xy * 2u + pick, vec2<u32>(frame.width, frame.height) - 1u);
    let c = vec2<i32>(gid.xy);
    let t = textureLoad(depth_in, c, 0).x;
    let id = textureLoad(id_in, c, 0).x;
    var lit = 1.0;
    let face = id_face(id);
    if (face < 6u && (frame.flags & FLAG_SHADOWS) != 0u) {
        let n = face_normal(face);
        if (dot(n, frame.sun) <= 0.0) {
            lit = 0.0;
        } else {
            let size = vec2<f32>(f32(frame.width), f32(frame.height));
            let d = camera_dir(vec2<f32>(gid.xy) + 0.5 + frame.jitter, size);
            let level = id_level(id);
            let vs = frame.levels[level].voxel_size;
            let o = d * t + n * (0.5 * vs);
            // Soft-ish sun: jitter the direction a little each frame; the
            // temporal pass averages it.
            let r = hash3(i32(gid.x), i32(gid.y), i32(frame.frame_index), 23u);
            let j = vec2<f32>(f32(r & 0xffffu), f32(r >> 16u)) / 65536.0 - 0.5;
            let tang = normalize(cross(frame.sun, vec3<f32>(0.0, 1.0, 0.0001)));
            let bit = cross(frame.sun, tang);
            let sd = normalize(frame.sun + (tang * j.x + bit * j.y) * 0.008);
            var p: RayParams;
            p.cone0 = frame.cone0 + frame.cone_slope * t;
            p.cone_slope = frame.cone_slope * 4.0;
            p.noise = 0.0;
            p.max_steps = frame.shadow_steps;
            p.crossfade = false;
            p.cone_lod = true;
            p.beam = false;
            p.bias = 1.5;
            let h = trace(o, sd, 0.0, 4000.0, level, p);
            lit = select(1.0, 0.0, h.hit);
        }
    }
    textureStore(shadow_out, vec2<i32>(hid.xy), vec4<f32>(lit, t, 0.0, 1.0));
}
