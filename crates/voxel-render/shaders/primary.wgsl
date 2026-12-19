// Primary visibility: one ray per internal pixel. Writes hit distance,
// a packed surface id (face, level, material, AO, variation, fallback) and
// the step count, plus, per 8x8 tile, how far the tile's rays are known to
// be clear ("reach"), which next frame's rays use to start further along.

@group(1) @binding(0) var depth_out: texture_storage_2d<r32float, write>;
@group(1) @binding(1) var id_out: texture_storage_2d<r32uint, write>;
@group(1) @binding(2) var steps_out: texture_storage_2d<r32uint, write>;
@group(1) @binding(3) var beam_in: texture_2d<f32>;
// PRIMARY_SPLIT_STEPS: rays to continue (packed pixel, t) and their count
// (shaders::RESUME_ARGS turns it into the resume pass's dispatch size).
@group(1) @binding(7) var<storage, read_write> resume_queue: array<vec2<u32>>;
@group(1) @binding(8) var<storage, read_write> resume_count: array<atomic<u32>, 4>;
// REUSE {
// Everything up to "REUSE }" is left out of the shader when OPT_REUSE_TILES
// is off (shaders::primary): with workgroup memory and the barrier merely
// present, the M5's walk cost ~0.01 ms more per step per pixel.
// Per 8x8 tile, this frame / last frame: x = minimum reach of its pixels,
// y = maximum distance at which one of them started walking.
@group(1) @binding(4) var reach_out: texture_storage_2d<rg32float, write>;
@group(1) @binding(5) var prev_reach: texture_2d<f32>;
// Per 8x8 tile: non-zero where the world may have changed since last frame.
@group(1) @binding(6) var change_mask: texture_2d<u32>;

// Minimum reach of this workgroup's pixels, as the complement of the float's
// bits (zero-initialised, so atomicMax of the complement is a minimum), and
// their maximum start (bits of a non-negative float order like the float).
var<workgroup> tile_reach: atomic<u32>;
var<workgroup> tile_start: atomic<u32>;

// ---------------------------------------------------------------------------
// Reusing last frame's depth.
//
// A pixel ray walks from its *start* (where the beam prepass let it begin)
// and stops at its *reach* (the hit, or where it ran out of steps or met an
// unloaded chunk). In between, every point of the ray is outside all solid
// level 0 voxels and all unloaded chunks, as long as the point lies in the
// frame's *zone*: where every ray certainly walks level 0 (inside the level 0
// box shrunk by the largest cross-fade margin, nearer than the cone limit)
// and a level 0 voxel covers at least REUSE_VOXEL_PX pixels.
//
// This frame, a ray may skip [s_lo, t_hi] when for every point q of that
// stretch (all in both frames' zones, world unchanged along the ray) and
// all previous pixels around q's projection:
//   their largest start + 2 voxels <= distance(previous camera, q)
//   distance(previous camera, q) + 2 voxels <= their smallest reach.
// Why that is enough: suppose q lay in a solid voxel V (or unloaded chunk).
// At >= 1.5 px per voxel the previous pixel grid has a ray through V within
// (0.71 + 1.23 / cos(off-axis angle)) px of q's projection, plus 1 px for
// that frame's jitter (the padding below). That ray meets V at most
// sqrt(3) voxels from q, between its start and its reach, where it found
// nothing: contradiction. By induction the same holds for stretches the
// previous ray itself skipped. So the stretch is clear and the full trace
// would arrive at t_hi on level 0 without a hit; starting there walks the
// same cells from then on, which is what the beam start already relies on.
// The ray still walks [beam start, s_lo] itself, so nothing the beam
// prepass claimed in an earlier frame is carried over.
//
// The result is the one a full trace gives, except that a ray that used to
// run out of steps can now get further. The price of the proof: rays are
// compared at level 0 only and only where voxels are larger than pixels,
// so nothing is skipped beyond vs0 / (1.5 * pixel angle) (27 m at 1280 px
// and 90 degrees), and the tile minimum loses up to two tiles of depth
// slope, which is about what the beam prepass loses too. A smaller
// REUSE_VOXEL_PX extends the range, at the risk of dropping voxels that fit
// between last frame's rays.
// Measured on the terrain scene at 1280x800 (lavapipe, 7 camera paths): the
// image is identical; primary steps fall 3 to 17% with the beam prepass off
// and about 0.1% with it on, because empty space is cheap to cross and the
// steps that remain are next to surfaces, mostly beyond the zone.
// REUSE_REFRESH bounds how long a wrong reach, whatever its cause (float
// rounding, a hole in the change mask), can survive.
// ---------------------------------------------------------------------------

// Previous-frame pixel coordinates of a point relative to the previous
// camera: (px, valid).
fn prev_px(rel: vec3<f32>) -> vec3<f32> {
    let pr = project_prev(rel);
    return vec3<f32>(pr.xy * vec2<f32>(frame.prev_size), pr.z);
}

// The stretch (s_lo, t_hi) of the ray along `d` (a pixel of 8x8 tile
// `tile`) that last frame proves clear, with s_lo >= t_beam. Nothing to
// skip when t_hi <= s_lo.
fn reuse_range(d: vec3<f32>, t_beam: f32, tile: vec2<i32>) -> vec2<f32> {
    let none = vec2<f32>(0.0, -1.0);
    let l = frame.levels[0];
    let vs = l.voxel_size;
    let delta = frame.prev_delta;
    let dl = length(delta);
    let pr2 = dot(frame.prev_right, frame.prev_right);
    let pu2 = dot(frame.prev_up, frame.prev_up);
    let prev_size = vec2<f32>(frame.prev_size);
    let prev_slope = 2.0 * sqrt(pr2) / prev_size.x;
    let slope = max(frame.cone_slope, prev_slope);
    // Both frames' zones along this ray. A witness point is within 2
    // voxels of q, and at most |q| + dl from the previous camera.
    var t_max = min(vs / (REUSE_VOXEL_PX * slope), (2.0 * vs - frame.cone0) / slope) - dl - 2.0 * vs;
    let bv = f32(l.box_chunks * CHUNK_VOXELS);
    let m = CROSSFADE * 0.5 * bv + 3.0;
    let o = l.cam_local;
    // Both cameras inside the shrunk box (the level 0 box is the same in
    // both frames, or the renderer clears FLAG_REUSE): then both walk level
    // 0 from the camera to every point of the box within the cone limit.
    let o_prev = o + delta / vs;
    if (any(min(o, o_prev) < vec3<f32>(m)) || any(max(o, o_prev) >= vec3<f32>(bv - m))) {
        return none;
    }
    let tiny = select(vec3<f32>(1e-8), vec3<f32>(-1e-8), d < vec3<f32>(0.0));
    let dd = select(d, tiny, abs(d) < vec3<f32>(1e-8));
    let tb = (select(vec3<f32>(m), vec3<f32>(bv - m), dd > vec3<f32>(0.0)) - o) / dd;
    t_max = min(t_max, min(tb.x, min(tb.y, tb.z)) * vs);
    let margin = 2.0 * vs;
    let min_gain = 8.0 * vs;
    if (t_max <= t_beam + min_gain) {
        // The usual case with the beam prepass on: it already starts the
        // ray beyond the zone. Nothing has been read yet.
        return none;
    }
    let refresh = REUSE_REFRESH != 0u && (hash2(tile.x, tile.y, 0x5eedu) + frame.frame_index) % max(REUSE_REFRESH, 1u) == 0u;
    if (refresh || textureLoad(change_mask, tile, 0).x != 0u) {
        return none;
    }
    // A first guess of how far the ray is clear, from the tile where its far
    // end fell. Only a guess: the test below decides.
    let far = prev_px(d * t_max - delta);
    if (far.z <= 0.0 || any(far.xy < vec2<f32>(0.0)) || any(far.xy >= prev_size)) {
        return none;
    }
    let guess = textureLoad(prev_reach, vec2<i32>(far.xy) >> vec2<u32>(3u), 0).xy;
    var t_hi = min(t_max, guess.x - dl - margin);
    var s_lo = max(max(t_beam, guess.y + dl + margin), 2.0 * dl + 0.05);
    if (t_hi <= s_lo + min_gain) {
        return none;
    }
    // Previous pixels that can hold the witness ray of any point of the
    // stretch: the box around the projected end points (a segment in front
    // of the camera projects to a segment), padded as derived above.
    let pad = 1.75 + 1.25 * sqrt(1.0 + pr2 + pu2);
    let b = prev_px(d * t_hi - delta);
    var found = false;
    var tlo = vec2<i32>(0);
    var thi = vec2<i32>(0);
    for (var k = 0; k < 5; k++) {
        let a = prev_px(d * s_lo - delta);
        if (a.z > 0.0 && b.z > 0.0) {
            let lo = min(a.xy, b.xy) - pad;
            let hi = max(a.xy, b.xy) + pad;
            if (all(lo >= vec2<f32>(0.0)) && all(hi < prev_size)) {
                tlo = vec2<i32>(lo) >> vec2<u32>(3u);
                thi = vec2<i32>(hi) >> vec2<u32>(3u);
                let n = thi - tlo + 1;
                if (n.x * n.y <= 16) {
                    found = true;
                    break;
                }
            }
        }
        // Too wide (parallax grows towards the camera) or off screen: give
        // up the near half.
        s_lo = 0.5 * (s_lo + t_hi);
    }
    if (!found) {
        return none;
    }
    var reach = 3.0e38;
    var begin = 0.0;
    for (var j = tlo.y; j <= thi.y; j++) {
        for (var i = tlo.x; i <= thi.x; i++) {
            let r = textureLoad(prev_reach, vec2<i32>(i, j), 0).xy;
            reach = min(reach, r.x);
            begin = max(begin, r.y);
        }
    }
    // A point at s is between s - dl and s + dl from the previous camera.
    // Shortening the stretch keeps it inside the same pixel box.
    t_hi = min(t_hi, reach - dl - margin);
    s_lo = max(s_lo, begin + dl + margin);
    if (t_hi <= s_lo + min_gain) {
        return none;
    }
    return vec2<f32>(s_lo, t_hi);
}
// REUSE }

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
    if (ref_is_empty(sr)) {
        r.state = 0u;
        return r;
    }
    if ((sr & SOLID_BIT) != 0u) {
        r.state = 1u;
        return r;
    }
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7))];
    if (ref_is_empty(br)) {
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

// MAIN {
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (!OPT_REUSE_TILES) {
        if (gid.x < frame.width && gid.y < frame.height) {
            _ = shade_pixel(gid.xy);
        }
        return;
    }
    if (gid.x < frame.width && gid.y < frame.height) {
        let r = shade_pixel(gid.xy);
        atomicMax(&tile_reach, ~bitcast<u32>(max(r.x, 0.0)));
        atomicMax(&tile_start, bitcast<u32>(max(r.y, 0.0)));
    }
    workgroupBarrier();
    if (li == 0u) {
        let r = bitcast<f32>(~atomicLoad(&tile_reach));
        let b = bitcast<f32>(atomicLoad(&tile_start));
        textureStore(reach_out, vec2<i32>(gid.xy >> vec2<u32>(3u)), vec4<f32>(r, b, 0.0, 1.0));
    }
}
// MAIN }

fn pixel_dir(px_i: vec2<u32>) -> vec3<f32> {
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    return camera_dir(vec2<f32>(px_i) + 0.5 + frame.jitter, size);
}

fn pixel_params(px_i: vec2<u32>) -> RayParams {
    var p: RayParams;
    p.cone0 = frame.cone0;
    p.cone_slope = frame.cone_slope;
    p.noise = pixel_noise(px_i.x, px_i.y);
    p.max_steps = frame.max_steps;
    p.crossfade = (frame.flags & FLAG_CROSSFADE) != 0u;
    p.cone_lod = (frame.flags & FLAG_CONE_LOD) != 0u;
    p.beam = false;
    p.bias = 0.0;
    return p;
}

fn split_on() -> bool {
    return PRIMARY_SPLIT_STEPS > 0u && frame.max_steps > PRIMARY_SPLIT_STEPS;
}

// Rays queued by `main` (PRIMARY_SPLIT_STEPS), packed: each lane continues
// one from where it stopped.
@compute @workgroup_size(64, 1, 1)
fn resume(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= atomicLoad(&resume_count[0])) {
        return;
    }
    let e = resume_queue[gid.x];
    let px_i = vec2<u32>(e.x & 0x7fffu, (e.x >> 15u) & 0x7fffu);
    let d = pixel_dir(px_i);
    var p = pixel_params(px_i);
    p.max_steps = frame.max_steps - PRIMARY_SPLIT_STEPS;
    var h = trace(vec3<f32>(0.0), d, bitcast<f32>(e.y), MISS_T, 0u, p);
    h.fallback = h.fallback || ((e.x >> 30u) & 1u) != 0u;
    h.steps += PRIMARY_SPLIT_STEPS;
    _ = finish_pixel(px_i, d, h, h.steps, frame.max_steps);
}


// Traces one pixel, writes its outputs and returns (reach, start).
fn shade_pixel(px_i: vec2<u32>) -> vec2<f32> {
    let d = pixel_dir(px_i);
    var p = pixel_params(px_i);
    var t0 = 0.0;
    if ((frame.flags & FLAG_BEAM) != 0u) {
        // Most conservative of this tile and its neighbours, minus a cone.
        let tile = vec2<i32>(px_i / BEAM_TILE);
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
    // Last frame's depth: start at t_hi, after tracing [t0, s_lo] if the
    // proof does not reach back to t0.
    var start = t0;
    var limit = MISS_T;
    var resume = -1.0;
    // REUSE CALL {
    if (OPT_REUSE_TILES && (frame.flags & FLAG_REUSE) != 0u && frame.history_valid != 0u && frame.num_levels > 0u) {
        let r = reuse_range(d, t0, vec2<i32>(px_i >> vec2<u32>(3u)));
        if (r.y > r.x) {
            if (r.x <= t0) {
                start = r.y;
            } else {
                limit = r.x;
                resume = r.y;
            }
        }
    }
    // REUSE CALL }
    var h: Hit;
    var steps = 0u;
    if (!OPT_REUSE_TILES) {
        // Reuse compiled out: one plain trace (the loop below and its
        // variable bounds cost 4-7% of this pass on the M5).
        if (split_on()) {
            p.max_steps = PRIMARY_SPLIT_STEPS;
        }
        h = trace(vec3<f32>(0.0), d, t0, MISS_T, 0u, p);
        steps = h.steps;
        if (split_on() && !h.hit && h.steps >= p.max_steps && h.t < MISS_T) {
            // Still walking: the resume pass finishes this pixel.
            let i = atomicAdd(&resume_count[0], 1u);
            let f = select(0u, 1u << 30u, h.fallback);
            resume_queue[i] = vec2<u32>(px_i.x | (px_i.y << 15u) | f, bitcast<u32>(h.t));
            return vec2<f32>(0.0, t0);
        }
    }
    for (var phase = 0; phase < select(0, 2, OPT_REUSE_TILES); phase++) {
        h = trace(vec3<f32>(0.0), d, start, limit, 0u, p);
        steps += h.steps;
        if (h.hit || resume < 0.0 || h.steps >= p.max_steps) {
            break;
        }
        // Nothing in [t0, s_lo]. The walk stops at a cell boundary at or
        // past s_lo, possibly past t_hi. Even then go on from t_hi, not from
        // that boundary: the cell behind it may be solid, and a walk that
        // starts in a solid cell reports the hit with its initial axis, not
        // the face it entered by (wrong normals on floors seen through box
        // hints). [t_hi, h.t] is clear, so this only costs a step or two.
        start = resume;
        if (h.unknown_t < MISS_T) {
            // It crossed an unloaded chunk and went on at a coarser level,
            // which the full trace would keep: do the full trace.
            start = t0;
        } else {
            p.max_steps -= h.steps;
        }
        limit = MISS_T;
        resume = -1.0;
    }
    return vec2<f32>(min(finish_pixel(px_i, d, h, steps, p.max_steps), h.unknown_t), t0);
}

// Writes a traced pixel's depth, id and steps (and any moving object in
// front); returns its reach.
fn finish_pixel(px_i: vec2<u32>, d: vec3<f32>, h: Hit, steps_in: u32, max_steps: u32) -> f32 {
    var steps = steps_in;
    var id = pack_id(7u, 7u, 0u, 15u, 0u, h.fallback);
    var t = MISS_T;
    var reach = MISS_T;
    if (h.hit) {
        t = h.t;
        reach = h.t;
        let l = frame.levels[h.level];
        var ao = 1.0;
        if ((frame.flags & FLAG_AO) != 0u) {
            let hit_local = l.cam_local + d * (h.t / l.voxel_size);
            ao = face_ao(h, hit_local);
        }
        let abs_voxel = h.voxel + l.box_min * CHUNK_VOXELS;
        let variation = hash3(abs_voxel.x, abs_voxel.y, abs_voxel.z, 17u) & 15u;
        id = pack_id(h.face, h.level, h.material, u32(round(ao * 15.0)), variation, h.fallback);
    } else if (h.steps >= max_steps) {
        // Out of steps: clear only as far as the ray got.
        reach = h.t;
    }
    // Moving objects in front of the world. Their index rides in the high
    // half of the steps image so shadow and shade can find their normals.
    steps = min(steps, 0xffffu);
    let oh = trace_objects(vec3<f32>(0.0), d, t, false);
    if (oh.hit) {
        t = oh.t;
        let variation = hash3(oh.voxel.x, oh.voxel.y, oh.voxel.z, 31u + oh.index) & 15u;
        id = pack_id(oh.face, 0u, oh.material, 15u, variation, false);
        steps = steps | ((oh.index + 1u) << 16u);
    }
    textureStore(depth_out, vec2<i32>(px_i), vec4<f32>(t, 0.0, 0.0, 1.0));
    textureStore(id_out, vec2<i32>(px_i), vec4<u32>(id, 0u, 0u, 0u));
    textureStore(steps_out, vec2<i32>(px_i), vec4<u32>(steps, 0u, 0u, 0u));
    return reach;
}
