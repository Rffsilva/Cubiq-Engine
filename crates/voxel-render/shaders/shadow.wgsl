// Sun shadow at half resolution: one ray per 2x2 pixel block, from a pixel
// of the block that rotates every frame (the temporal pass averages them),
// toward a slightly jittered sun. Writes (lit + 2 * age, distance of the
// traced pixel) so shading can reject samples from another surface; age is
// 0 for a ray traced this frame (see SHADOW_REUSE_MAX_AGE in world.wgsl),
// so without reuse x is plain `lit`. Sunlight that came through coloured
// glass or water adds 8 * its tint (shadow_pack, world.wgsl). Switches: SHADOW_* in world.wgsl.

@group(1) @binding(0) var depth_in: texture_2d<f32>;
@group(1) @binding(1) var id_in: texture_2d<u32>;
@group(1) @binding(2) var shadow_out: texture_storage_2d<rg32float, write>;
// Steps; the high half holds a moving object's index + 1.
@group(1) @binding(3) var steps_in: texture_2d<u32>;
// Last frame's shadow image (the other one of the ping-pong pair).
@group(1) @binding(4) var shadow_prev: texture_2d<f32>;
// PEOPLE {
// Left out of the text when no smooth figure is drawn (shaders::shadow).
@group(1) @binding(5) var smooth_shadow_map: texture_depth_2d;
@group(1) @binding(6) var<storage, read> people: People;
// PEOPLE }

// SHADOW_COMPACT: this workgroup's rays to trace, as packed half-res texels.
var<workgroup> job_count: atomic<u32>;
var<workgroup> jobs: array<u32, 64>;

// Last frame's shadow at the point `p` (metres, relative to this camera):
// (lit, its age + 1), or a negative age if there is none to reuse.
fn reuse_prev(p: vec3<f32>) -> vec2<f32> {
    let rel = p - frame.prev_delta;
    let pp = project_prev(rel);
    let ph = (frame.prev_size + vec2<u32>(1u)) / 2u;
    let qf = floor(pp.xy * vec2<f32>(ph));
    if (pp.z == 0.0 || any(qf < vec2<f32>(0.0)) || any(qf >= vec2<f32>(ph))) {
        return vec2<f32>(0.0, -1.0);
    }
    let s = textureLoad(shadow_prev, vec2<i32>(qf), 0).xy;
    let age = floor(s.x * 0.5) % 4.0;
    let dist = length(rel);
    if (age >= SHADOW_REUSE_MAX_AGE || abs(s.y - dist) > 0.03 * dist + 0.1) {
        return vec2<f32>(0.0, -1.0);
    }
    return vec2<f32>(s.x - 2.0 * age, age + 1.0);
}

// The full-resolution pixel that half-res texel `h` samples this frame, and
// whether the texel traces this frame (else it may reuse).
struct Pick {
    gid: vec2<u32>,
    fresh: bool,
}

fn pick_pixel(h: vec2<u32>) -> Pick {
    let reuse = (frame.flags & FLAG_SHADOW_REUSE) != 0u;
    // With reuse a tile traces every other frame; the pick then advances
    // once per traced frame so all four pixels of a block still take turns.
    let phase = frame.frame_index + select(0u, (h.x >> 3u) + (h.y >> 3u), reuse);
    let k = select(frame.frame_index, phase >> 1u, reuse) % 4u;
    let o = vec2<u32>(k & 1u, (k >> 1u) ^ (k & 1u));
    let gid = min(h * 2u + o, vec2<u32>(frame.width, frame.height) - 1u);
    return Pick(gid, !reuse || (phase & 1u) == 0u);
}

fn view_dir(gid: vec2<u32>) -> vec3<f32> {
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    return camera_dir(vec2<f32>(gid) + 0.5 + frame.jitter, size);
}

// The moving object (index + 1) seen at pixel `gid`, or 0 for the world.
fn obj_at(gid: vec2<u32>) -> u32 {
    return textureLoad(steps_in, vec2<i32>(gid), 0).x >> 16u;
}

// The surface normal at pixel `gid`: an object's turned face, or the
// world's.
fn normal_at(gid: vec2<u32>, id: u32) -> vec3<f32> {
    let obj = obj_at(gid);
    if (obj > 0u) {
        return obj_normal(obj - 1u, id_face(id));
    }
    return face_normal(id_face(id));
}

// Trace the sun ray from pixel `gid` (surface at distance t, id): 1 = lit.
// Moving objects cast shadows too.
fn sun_ray(gid: vec2<u32>, t: f32, id: u32) -> f32 {
    let obj = obj_at(gid);
    let n = normal_at(gid, id);
    let level = id_level(id);
    var vs = frame.levels[level].voxel_size;
    if (obj > 0u) {
        vs = obj_voxel_size(obj - 1u);
    }
    let o = view_dir(gid) * t + n * (0.5 * vs);
    // Soft-ish sun: jitter the direction a little each frame; the temporal
    // pass averages it.
    let r = hash3(i32(gid.x), i32(gid.y), i32(frame.frame_index), 23u);
    let j = vec2<f32>(f32(r & 0xffffu), f32(r >> 16u)) / 65536.0 - 0.5;
    let tang = normalize(cross(frame.sun, vec3<f32>(0.0, 1.0, 0.0001)));
    let bit = cross(frame.sun, tang);
    let sd = normalize(frame.sun + (tang * j.x + bit * j.y) * 0.008);
// PEOPLE {
    let past = smooth_sun(o, f32(r >> 16u) / 65536.0, 0.008);
    if (f32(r & 0xffffu) / 65536.0 >= past) {
        return 0.0;
    }
// PEOPLE }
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
    if (h.hit || trace_objects(o, sd, 4000.0, true).hit) {
        return 0.0;
    }
    // CLEAR SHADOW
    return 1.0;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) hid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let half = (vec2<u32>(frame.width, frame.height) + vec2<u32>(1u)) / 2u;
    // job_count starts at zero (workgroup memory is zero-initialised).
    // No early return: the compacted path has barriers.
    let inside = hid.x < half.x && hid.y < half.y;
    var need = false;
    if (inside) {
        let pk = pick_pixel(hid.xy);
        let c = vec2<i32>(pk.gid);
        let t = textureLoad(depth_in, c, 0).x;
        let id = textureLoad(id_in, c, 0).x;
        var lit = 1.0;
        var age = 0.0;
        let face = id_face(id);
        if (face < 6u && (frame.flags & FLAG_SHADOWS) != 0u) {
            if (dot(normal_at(pk.gid, id), frame.sun) <= 0.0) {
                lit = 0.0;
            } else {
                need = true;
                // Objects move, so their shadows are never reused.
                if (!pk.fresh && obj_at(pk.gid) == 0u) {
                    let r = reuse_prev(view_dir(pk.gid) * t);
                    if (r.y >= 0.0) {
                        lit = r.x;
                        age = r.y;
                        need = false;
                    }
                }
                if (need && !SHADOW_COMPACT) {
                    lit = sun_ray(pk.gid, t, id);
                }
            }
        }
        if (!need || !SHADOW_COMPACT) {
            textureStore(shadow_out, vec2<i32>(hid.xy), vec4<f32>(lit + 2.0 * age, t, 0.0, 1.0));
        }
    }
    if (!SHADOW_COMPACT) {
        return;
    }
    workgroupBarrier();
    if (need) {
        jobs[atomicAdd(&job_count, 1u)] = hid.x | (hid.y << 16u);
    }
    workgroupBarrier();
    if (li < atomicLoad(&job_count)) {
        let job = jobs[li];
        let h = vec2<u32>(job & 0xffffu, job >> 16u);
        let pk = pick_pixel(h);
        let c = vec2<i32>(pk.gid);
        let t = textureLoad(depth_in, c, 0).x;
        let id = textureLoad(id_in, c, 0).x;
        textureStore(shadow_out, vec2<i32>(h), vec4<f32>(sun_ray(pk.gid, t, id), t, 0.0, 1.0));
    }
}
