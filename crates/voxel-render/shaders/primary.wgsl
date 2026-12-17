// Primary visibility: one ray per internal pixel. Writes hit distance,
// a packed surface id (face, level, material, AO, variation, fallback) and
// the step count.

@group(1) @binding(0) var depth_out: texture_storage_2d<r32float, write>;
@group(1) @binding(1) var id_out: texture_storage_2d<r32uint, write>;
@group(1) @binding(2) var steps_out: texture_storage_2d<r32uint, write>;
@group(1) @binding(3) var beam_in: texture_2d<f32>;

// Per-vertex ambient occlusion (0 = fully occluded corner, 1 = open),
// interpolated across the face.
fn face_ao(h: Hit, hit_local: vec3<f32>) -> f32 {
    let axis = h.face / 2u;
    let n = vec3<i32>(face_normal(h.face));
    let u_axis = (axis + 1u) % 3u;
    let v_axis = (axis + 2u) % 3u;
    var eu = vec3<i32>(0);
    eu[u_axis] = 1;
    var ev = vec3<i32>(0);
    ev[v_axis] = 1;
    let base = h.voxel + n;
    let f = hit_local - vec3<f32>(h.voxel);
    let fu = clamp(f[u_axis], 0.0, 1.0);
    let fv = clamp(f[v_axis], 0.0, 1.0);
    let s_u0 = select(0.0, 1.0, solid_at(h.level, base - eu));
    let s_u1 = select(0.0, 1.0, solid_at(h.level, base + eu));
    let s_v0 = select(0.0, 1.0, solid_at(h.level, base - ev));
    let s_v1 = select(0.0, 1.0, solid_at(h.level, base + ev));
    let c00 = select(0.0, 1.0, solid_at(h.level, base - eu - ev));
    let c10 = select(0.0, 1.0, solid_at(h.level, base + eu - ev));
    let c01 = select(0.0, 1.0, solid_at(h.level, base - eu + ev));
    let c11 = select(0.0, 1.0, solid_at(h.level, base + eu + ev));
    let a00 = corner_ao(s_u0, s_v0, c00);
    let a10 = corner_ao(s_u1, s_v0, c10);
    let a01 = corner_ao(s_u0, s_v1, c01);
    let a11 = corner_ao(s_u1, s_v1, c11);
    // Also darken by the side faces' own distance so edges read clearly.
    let edge = min(min(mix(1.0, 0.6, s_u0 * (1.0 - fu)), mix(1.0, 0.6, s_u1 * fu)), min(mix(1.0, 0.6, s_v0 * (1.0 - fv)), mix(1.0, 0.6, s_v1 * fv)));
    return mix(mix(a00, a10, fu), mix(a01, a11, fu), fv) * edge;
}

fn corner_ao(s1: f32, s2: f32, c: f32) -> f32 {
    if (s1 > 0.5 && s2 > 0.5) {
        return 0.25;
    }
    return 1.0 - (s1 + s2 + c) * 0.25;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= frame.width || gid.y >= frame.height) {
        return;
    }
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let px = vec2<f32>(gid.xy) + 0.5 + frame.jitter;
    let d = camera_dir(px, size);
    var p: RayParams;
    p.cone0 = frame.cone0;
    p.cone_slope = frame.cone_slope;
    p.noise = pixel_noise(gid.x, gid.y);
    p.max_steps = frame.max_steps;
    p.crossfade = (frame.flags & FLAG_CROSSFADE) != 0u;
    p.cone_lod = (frame.flags & FLAG_CONE_LOD) != 0u;
    p.beam = false;
    p.bias = 0.0;
    var t0 = 0.0;
    if ((frame.flags & FLAG_BEAM) != 0u) {
        // Most conservative of this tile and its neighbours, minus a cone.
        let tile = vec2<i32>(gid.xy / 8u);
        let tiles = vec2<i32>((vec2<u32>(frame.width, frame.height) + vec2<u32>(7u)) / 8u);
        var tb = 3.0e38;
        for (var j = -1; j <= 1; j++) {
            for (var i = -1; i <= 1; i++) {
                let c = clamp(tile + vec2<i32>(i, j), vec2<i32>(0), tiles - 1);
                tb = min(tb, textureLoad(beam_in, c, 0).x);
            }
        }
        t0 = max(tb - (frame.cone0 + frame.cone_slope * 12.0 * tb), 0.0);
    }
    let h = trace(vec3<f32>(0.0), d, t0, MISS_T, 0u, p);
    var id = pack_id(7u, 7u, 0u, 15u, 0u, h.fallback);
    var t = MISS_T;
    if (h.hit) {
        t = h.t;
        let l = frame.levels[h.level];
        var ao = 1.0;
        if ((frame.flags & FLAG_AO) != 0u) {
            let hit_local = l.cam_local + d * (h.t / l.voxel_size);
            ao = face_ao(h, hit_local);
        }
        let abs_voxel = h.voxel + l.box_min * CHUNK_VOXELS;
        let variation = hash3(abs_voxel.x, abs_voxel.y, abs_voxel.z, 17u) & 15u;
        id = pack_id(h.face, h.level, h.material, u32(round(ao * 15.0)), variation, h.fallback);
    }
    // Moving objects in front of the world. Their index rides in the high
    // half of the steps image so shadow and shade can find their normals.
    var steps = min(h.steps, 0xffffu);
    let oh = trace_objects(vec3<f32>(0.0), d, t, false);
    if (oh.hit) {
        t = oh.t;
        let variation = hash3(oh.voxel.x, oh.voxel.y, oh.voxel.z, 31u + oh.index) & 15u;
        id = pack_id(oh.face, 0u, oh.material, 15u, variation, false);
        steps = steps | ((oh.index + 1u) << 16u);
    }
    textureStore(depth_out, vec2<i32>(gid.xy), vec4<f32>(t, 0.0, 0.0, 1.0));
    textureStore(id_out, vec2<i32>(gid.xy), vec4<u32>(id, 0u, 0u, 0u));
    textureStore(steps_out, vec2<i32>(gid.xy), vec4<u32>(steps, 0u, 0u, 0u));
}
