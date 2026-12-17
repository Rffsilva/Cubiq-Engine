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
    // All nine samples lie in the plane next to the face; most share the
    // brick of `base`, so look that brick up once and only descend again for
    // samples that fall into a neighbouring brick.
    let bc = brick_ref_at(h.level, base);
    let s_u0 = ao_solid(h.level, bc, base - eu);
    let s_u1 = ao_solid(h.level, bc, base + eu);
    let s_v0 = ao_solid(h.level, bc, base - ev);
    let s_v1 = ao_solid(h.level, bc, base + ev);
    let c00 = ao_solid(h.level, bc, base - eu - ev);
    let c10 = ao_solid(h.level, bc, base + eu - ev);
    let c01 = ao_solid(h.level, bc, base - eu + ev);
    let c11 = ao_solid(h.level, bc, base + eu + ev);
    let a00 = corner_ao(s_u0, s_v0, c00);
    let a10 = corner_ao(s_u1, s_v0, c10);
    let a01 = corner_ao(s_u0, s_v1, c01);
    let a11 = corner_ao(s_u1, s_v1, c11);
    // Also darken by the side faces' own distance so edges read clearly.
    let edge = min(min(mix(1.0, 0.6, s_u0 * (1.0 - fu)), mix(1.0, 0.6, s_u1 * fu)), min(mix(1.0, 0.6, s_v0 * (1.0 - fv)), mix(1.0, 0.6, s_v1 * fv)));
    return mix(mix(a00, a10, fu), mix(a01, a11, fu), fv) * edge;
}

struct BrickRef {
    cell: vec3<i32>, // brick coordinate (voxel >> 3)
    state: u32,      // 0 empty, 1 solid, 2 mixed (index valid), 3 unknown
    index: u32,
}

// The brick holding voxel `ip`, resolved once.
fn brick_ref_at(level: u32, ip: vec3<i32>) -> BrickRef {
    var r: BrickRef;
    r.cell = ip >> vec3<u32>(3u);
    r.state = 3u;
    r.index = 0u;
    let l = frame.levels[level];
    let bv = l.box_chunks * CHUNK_VOXELS;
    if (any(ip < vec3<i32>(0)) || any(ip >= vec3<i32>(bv))) {
        return r;
    }
    let e = clip_entry(level, ip >> vec3<u32>(8u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        r.state = 0u;
        return r;
    }
    if ((e & SOLID_BIT) != 0u) {
        r.state = 1u;
        return r;
    }
    let sr = chunks[(e - 2u) * CHUNK_WORDS + 2u + cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3))];
    if (sr == 0u) {
        r.state = 0u;
        return r;
    }
    if ((sr & SOLID_BIT) != 0u) {
        r.state = 1u;
        return r;
    }
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7))];
    if (br == 0u) {
        r.state = 0u;
    } else if ((br & SOLID_BIT) != 0u) {
        r.state = 1u;
    } else {
        r.state = 2u;
        r.index = ref_index(br);
    }
    return r;
}

// Same answer as solid_at, using the cached brick when `ip` lies in it.
fn ao_solid(level: u32, b: BrickRef, ip: vec3<i32>) -> f32 {
    var s = false;
    if (b.state != 3u && all((ip >> vec3<u32>(3u)) == b.cell)) {
        if (b.state == 2u) {
            let vi = cell512(ip & vec3<i32>(7));
            s = ((bricks[b.index * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
        } else {
            s = b.state == 1u;
        }
    } else {
        s = solid_at(level, ip);
    }
    return select(0.0, 1.0, s);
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
        let tile = vec2<i32>(gid.xy / BEAM_TILE);
        let tiles = vec2<i32>((vec2<u32>(frame.width, frame.height) + vec2<u32>(BEAM_TILE - 1u)) / BEAM_TILE);
        var tb = 3.0e38;
        for (var j = -1; j <= 1; j++) {
            for (var i = -1; i <= 1; i++) {
                let c = clamp(tile + vec2<i32>(i, j), vec2<i32>(0), tiles - 1);
                tb = min(tb, textureLoad(beam_in, c, 0).x);
            }
        }
        t0 = max(tb - (frame.cone0 + frame.cone_slope * f32(BEAM_TILE) * 1.5 * tb), 0.0);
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
    textureStore(depth_out, vec2<i32>(gid.xy), vec4<f32>(t, 0.0, 0.0, 1.0));
    textureStore(id_out, vec2<i32>(gid.xy), vec4<u32>(id, 0u, 0u, 0u));
    textureStore(steps_out, vec2<i32>(gid.xy), vec4<u32>(h.steps, 0u, 0u, 0u));
}
