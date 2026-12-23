// Bounced light: a world-space light cache on voxel faces.
//
// The idea comes from hashed radiance caches (NVIDIA SHaRC, AMD GI-1.0,
// 2022-24): space is cut into cells, each cell face facing one of the six
// axis directions holds the light arriving at surfaces there, and a hash
// table stores only the cells someone looked at. Cells grow with distance
// from the camera (GI_CELL_PER_M), on the clipmap levels' own grids, so a
// cell is a few dozen pixels wide wherever it is.
//
// Each frame gi_update.wgsl traces one ray from one pixel per GI_TILE^2
// tile in a cosine-weighted direction, lights its hit by the sun (with a
// shadow ray), its glow and the cache itself (so light keeps bouncing over
// frames), and adds the result to the pixel's cell; gi_resolve.wgsl folds
// the frame's samples into each cell's running average and forgets cells
// nobody sampled for GI_EVICT_FRAMES. shade.wgsl reads the cell at every
// pixel instead of the old constant sky ambient. Lookups jitter within
// the surface plane and between neighbouring cell sizes, and the temporal
// pass averages the jitter into smooth light.
//
// Prepended (after world.wgsl and light.wgsl) to shade, gi_update and
// gi_resolve. The table size is set by shaders.rs (GiCache::SLOTS).

@group(2) @binding(0) var<storage, read_write> gi_keys: array<atomic<u32>>;
// Per slot: r, g, b sums (GI_FIXED fixed point) and a sample count, for
// this frame; gi_resolve clears them.
@group(2) @binding(1) var<storage, read_write> gi_accum: array<atomic<u32>>;
// Per slot: x = light (pack_history, common.wgsl), y = samples so far
// (low 8 bits, capped) | last frame sampled << 8. y == 0: no light yet.
@group(2) @binding(2) var<storage, read_write> gi_vals: array<vec2<u32>>;

// Glowing voxels the cache has seen (emitters), for sampling them
// directly: a small hash table of emitter cells (GI_EMIT_SLOTS) and, built
// from it at the end of each frame, a dense list the next frame samples.
// emit_keys: check word per slot. emit_data: x, y, z = absolute cell
// (bitcast i32), w = glow (pack_history). emit_meta: level | last frame
// seen << 8. emit_list[0] = count, then slot indices.
@group(2) @binding(3) var<storage, read_write> emit_keys: array<atomic<u32>>;
@group(2) @binding(4) var<storage, read_write> emit_data: array<vec4<u32>>;
@group(2) @binding(5) var<storage, read_write> emit_meta: array<u32>;
@group(2) @binding(6) var<storage, read_write> emit_list: array<u32>;

const GI_EMIT_SLOTS: u32 = 4096u;
// Most emitter cells sampled from (the list's capacity).
const GI_EMIT_LIST: u32 = 1024u;
// Emitter cell edge in voxels of the level they were seen on (4: 25 cm
// on level 0).
const GI_EMIT_SHIFT: u32 = 2u;
// Emitters farther than this (metres) are not sampled directly; their
// light still arrives through the cache rays.
const GI_EMIT_RANGE: f32 = 48.0;
const GI_EMIT_EVICT_FRAMES: u32 = 300u;

const GI_SLOT_MASK: u32 = 262143u;
// Slots tried after the hashed one before giving up.
const GI_PROBES: u32 = 8u;
// Cell edge in voxels of its level, as a power of two: 8 = 50 cm on
// level 0, 32 m on level 6.
const GI_CELL_SHIFT: u32 = 3u;
// Cell edge grows by this much per metre from the camera (1/24: a 1 m
// cell at 24 m, 8 m at 190 m).
const GI_CELL_PER_M: f32 = 0.041666668;
// Cells read per shaded pixel (jittered, averaged): fewer blotches.
const GI_TAPS: u32 = 2u;
const GI_FIXED: f32 = 256.0;
// Samples a cell's average keeps (more = smoother, slower to follow
// changing light).
const GI_MAX_HISTORY: u32 = 192u;
// Samples at which shading trusts a cell fully (fewer: blend toward the
// constant sky ambient).
const GI_CONFIDENT: f32 = 6.0;
const GI_EVICT_FRAMES: u32 = 600u;

struct GiKey {
    slot: u32,
    check: u32,
}

// Cell level for a surface `dist` metres away; `r` in [0, 1) dithers
// between the two nearest sizes.
fn gi_level(dist: f32, r: f32) -> u32 {
    let base = frame.levels[0].voxel_size * f32(1u << GI_CELL_SHIFT);
    let lf = log2(max(dist * GI_CELL_PER_M / base, 1.0)) + r;
    return min(u32(lf), frame.num_levels - 1u);
}

// Key of the cell holding point `p` (metres from the camera, just inside
// the surface) for surfaces facing `face`, on level `lvl`'s grid.
fn gi_key(p: vec3<f32>, face: u32, lvl: u32) -> GiKey {
    let l = frame.levels[lvl];
    let v = vec3<i32>(floor(l.cam_local + p / l.voxel_size)) + l.box_min * CHUNK_VOXELS;
    let c = v >> vec3<u32>(GI_CELL_SHIFT);
    let tag = lvl * 8u + face;
    let slot = hash3(c.x, c.y, c.z, tag) & GI_SLOT_MASK;
    let check = hash3(c.x, c.y, c.z, tag ^ 0x5bd1e995u) | 1u;
    return GiKey(slot, check);
}

fn gi_find(k: GiKey) -> i32 {
    for (var i = 0u; i < GI_PROBES; i++) {
        let s = (k.slot + i) & GI_SLOT_MASK;
        let v = atomicLoad(&gi_keys[s]);
        if (v == k.check) {
            return i32(s);
        }
        if (v == 0u) {
            return -1;
        }
    }
    return -1;
}

fn gi_insert(k: GiKey) -> i32 {
    for (var i = 0u; i < GI_PROBES; i++) {
        let s = (k.slot + i) & GI_SLOT_MASK;
        let r = atomicCompareExchangeWeak(&gi_keys[s], 0u, k.check);
        if (r.exchanged || r.old_value == k.check) {
            return i32(s);
        }
    }
    return -1;
}

// The axis face closest to a (turned) normal.
fn gi_face(n: vec3<f32>) -> u32 {
    let a = abs(n);
    if (a.x >= a.y && a.x >= a.z) {
        return select(0u, 1u, n.x < 0.0);
    }
    if (a.y >= a.z) {
        return select(2u, 3u, n.y < 0.0);
    }
    return select(4u, 5u, n.z < 0.0);
}

// The old constant light: sky from above, the ground's bounce from below.
fn gi_ambient(n: vec3<f32>) -> vec3<f32> {
    return light.ambient_sky * (0.65 + 0.35 * n.y) + light.ambient_ground * (0.5 - 0.5 * n.y);
}

// Light from the sky along `dir` for a ray that met nothing. Over a
// cosine-weighted upper hemisphere it averages to ambient_sky, so open
// ground facing up gets the same light as without the cache.
fn gi_sky(dir: vec3<f32>) -> vec3<f32> {
    if (dir.y >= 0.0) {
        return light.ambient_sky * (0.5 + 0.75 * dir.y);
    }
    return light.ambient_ground * 2.0;
}

// gi_light averaged over GI_TAPS jittered cells. A tap that found nothing
// leaves the light to the others: it must not count as open sky.
fn gi_light_smooth(p: vec3<f32>, n: vec3<f32>, dist: f32, r: vec3<f32>) -> vec4<f32> {
    var sum = vec4<f32>(0.0);
    var q = r;
    for (var i = 0u; i < GI_TAPS; i++) {
        let g = gi_light(p, n, dist, q);
        sum += vec4<f32>(g.xyz * g.w, g.w);
        // Next tap: the opposite side of the cell, a new size dither.
        q = fract(q + vec3<f32>(0.5, 0.5, 0.618034));
    }
    if (sum.w <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum.xyz / sum.w, min(sum.w, 1.0));
}

// Light in one cell and how much to trust it (0: nothing known).
fn gi_cell(p: vec3<f32>, face: u32, lvl: u32) -> vec4<f32> {
    let s = gi_find(gi_key(p, face, lvl));
    if (s < 0) {
        return vec4<f32>(0.0);
    }
    let v = gi_vals[u32(s)];
    if (v.y == 0u) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(unpack_history_rgb(v.x), min(f32(v.y & 255u) / max(GI_CONFIDENT * light.room_light, 1.0), 1.0));
}

// Light arriving at a surface point: p just inside the surface (metres
// from the camera), its normal n, `dist` from the camera, `r` a random
// vec3 in [0, 1)^3 (jitter). x, y, z: light; w: how much to trust it.
fn gi_light(p: vec3<f32>, n: vec3<f32>, dist: f32, r: vec3<f32>) -> vec4<f32> {
    let face = gi_face(n);
    let lvl = gi_level(dist, r.z);
    let cell = frame.levels[lvl].voxel_size * f32(1u << GI_CELL_SHIFT);
    // Jitter within the surface plane by up to half a cell each way.
    let a = face / 2u;
    var j = vec3<f32>(0.0);
    j[(a + 1u) % 3u] = (r.x - 0.5) * cell;
    j[(a + 2u) % 3u] = (r.y - 0.5) * cell;
    var g = gi_cell(p + j, face, lvl);
    // Past the edge of the surface (a corner, a window) there is no light
    // to find: the point's own cell has it.
    if (g.w <= 0.0) {
        g = gi_cell(p, face, lvl);
    }
    return g;
}

// gi_light blended toward the constant ambient where the cache knows
// little (dimmed by room_light: the place may be a closed room).
fn gi_light_or_ambient(p: vec3<f32>, n: vec3<f32>, dist: f32, r: vec3<f32>) -> vec3<f32> {
    let g = gi_light(p, n, dist, r);
    return mix(gi_ambient(n) * light.room_light, g.xyz, g.w);
}

fn gi_rand3(a: u32, b: u32, seed: u32) -> vec3<f32> {
    let h0 = hash3(i32(a), i32(b), i32(frame.frame_index), seed);
    let h1 = hash_u32(h0 ^ 0x68e31da4u);
    return vec3<f32>(f32(h0 & 0xffffu), f32(h0 >> 16u), f32(h1 & 0xffffu)) / 65536.0;
}

// Remember a glowing voxel: `ip` box-relative on `level`, glow = its
// emitted light.
fn gi_emit_note(level: u32, ip: vec3<i32>, glow: vec3<f32>) {
    let l = frame.levels[level];
    let c = (ip + l.box_min * CHUNK_VOXELS) >> vec3<u32>(GI_EMIT_SHIFT);
    let h = hash3(c.x, c.y, c.z, 0x2545f491u + level);
    let check = hash3(c.x, c.y, c.z, 0x9e3779b1u ^ level) | 1u;
    for (var i = 0u; i < 8u; i++) {
        let s = (h + i) & (GI_EMIT_SLOTS - 1u);
        let r = atomicCompareExchangeWeak(&emit_keys[s], 0u, check);
        if (r.exchanged || r.old_value == check) {
            // Racing writers store the same cell; any glow of it will do.
            emit_data[s] = vec4<u32>(bitcast<vec3<u32>>(c), pack_history(glow, 0u, 0.5));
            emit_meta[s] = level | ((frame.frame_index & 0xffffffu) << 8u);
            return;
        }
    }
}

struct Emitter {
    // Centre, metres from the camera.
    pos: vec3<f32>,
    radius: f32,
    glow: vec3<f32>,
    // 1 / probability of having picked it; 0 = none.
    weight: f32,
}

// One emitter cell from last frame's list, picked uniformly by `u`.
fn gi_emit_pick(u: f32) -> Emitter {
    var e: Emitter;
    e.weight = 0.0;
    let n = min(emit_list[0], GI_EMIT_LIST);
    if (n == 0u) {
        return e;
    }
    let s = emit_list[1u + min(u32(u * f32(n)), n - 1u)];
    let level = emit_meta[s] & 255u;
    if (level >= frame.num_levels) {
        return e;
    }
    let l = frame.levels[level];
    let d = emit_data[s];
    let cell = f32(1u << GI_EMIT_SHIFT);
    let rel = (bitcast<vec3<i32>>(d.xyz) << vec3<u32>(GI_EMIT_SHIFT)) - l.box_min * CHUNK_VOXELS;
    let centre = vec3<f32>(rel) + 0.5 * cell;
    e.pos = (centre - l.cam_local) * l.voxel_size;
    e.radius = 0.5 * cell * l.voxel_size;
    e.glow = unpack_history_rgb(d.w);
    e.weight = f32(n);
    return e;
}
