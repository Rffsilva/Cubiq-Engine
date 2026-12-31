// World data and the hierarchical ray walk. Prepended (after common.wgsl)
// to every pass that reads the world. Mirrors
// crates/voxel-trace-cpu/src/trace.rs step for step; keep the two in sync.

struct Level {
    // Camera in level voxels, relative to the box's min corner.
    cam_local: vec3<f32>,
    voxel_size: f32,
    slot_offset: vec3<i32>,
    box_chunks: i32,
    box_min: vec3<i32>,
    // Solid voxels lie below this y (level voxels, box-relative).
    top: i32,
}

// Must match `FrameUniform` in src/frame.rs.
struct Frame {
    forward: vec3<f32>,
    width: u32,
    // Scaled by tan(hfov / 2) and tan(vfov / 2).
    right: vec3<f32>,
    height: u32,
    up: vec3<f32>,
    frame_index: u32,
    sun: vec3<f32>,
    num_levels: u32,
    jitter: vec2<f32>,
    cone_slope: f32,
    cone0: f32,
    table: i32,
    max_steps: u32,
    flags: u32,
    debug_view: u32,
    prev_forward: vec3<f32>,
    out_width: u32,
    prev_right: vec3<f32>,
    out_height: u32,
    prev_up: vec3<f32>,
    time: f32,
    // Previous camera position minus this one, metres.
    prev_delta: vec3<f32>,
    history_valid: u32,
    // Word offsets of the Bits2, Bits4 and Raw16 material regions.
    mat_base: vec3<u32>,
    shadow_steps: u32,
    alloc_size: vec2<u32>,
    prev_size: vec2<u32>,
    levels: array<Level, 8>,
}

const FLAG_CROSSFADE: u32 = 1u;
const FLAG_CONE_LOD: u32 = 2u;
const FLAG_BEAM: u32 = 4u;
const FLAG_SHADOWS: u32 = 8u;
const FLAG_TEMPORAL: u32 = 16u;
const FLAG_AO: u32 = 32u;
const FLAG_REUSE: u32 = 64u;
const FLAG_SHADOW_REUSE: u32 = 128u;
const FLAG_GI: u32 = 256u;
const FLAG_TEXTURES: u32 = 512u;
const FLAG_ROUND: u32 = 1024u;
const FLAG_PEOPLE: u32 = 4096u;
const FLAG_ALONE: u32 = 8192u;

const CHUNK_VOXELS: i32 = 256;
const CHUNK_WORDS: u32 = 66u;
const SECTOR_WORDS: u32 = 528u;
const BRICK_WORDS: u32 = 16u;
const CLIP_NOT_LOADED: u32 = 0u;
const CLIP_EMPTY: u32 = 1u;
const SOLID_BIT: u32 = 0x80000000u;
// Stored child reference: index + 1 in the low 23 bits, 8-bit 4^3-block
// summary in bits 23..30 (format.rs).
const REF_INDEX_MASK: u32 = 0x7fffffu;

fn ref_index(r: u32) -> u32 {
    return (r & REF_INDEX_MASK) - 1u;
}

// Is 4^3 block h of a stored child empty, by the reference's summary?
fn summary_empty(r: u32, h: vec3<i32>) -> bool {
    return ((r >> (23u + u32(h.x + 2 * h.y + 4 * h.z))) & 1u) == 0u;
}
// Empty child with a box hint (voxel-core hints.rs): both top bits set, box
// minimum and maximum (inclusive) in chunk bricks, 5 bits per axis.
const HINT_BITS: u32 = 0xc0000000u;

fn ref_is_empty(r: u32) -> bool {
    return r == 0u || r >= HINT_BITS;
}

// Where a ray leaves the cell [lo, hi): distance (level voxels) and axis.
struct CellExit {
    t: f32,
    axis: u32,
}

fn cell_exit(lo: vec3<i32>, hi: vec3<i32>, o: vec3<f32>, inv: vec3<f32>, pos: vec3<bool>) -> CellExit {
    let tx = (select(vec3<f32>(lo), vec3<f32>(hi), pos) - o) * inv;
    if (tx.x <= tx.y && tx.x <= tx.z) {
        return CellExit(tx.x, 0u);
    } else if (tx.y <= tx.z) {
        return CellExit(tx.y, 1u);
    }
    return CellExit(tx.z, 2u);
}

// Replace an empty cell's bounds by its hint's box, which holds the cell.
// c0: the chunk's first voxel. Bounds in level voxels, hi exclusive.
fn hint_box(hint: u32, c0: vec3<i32>, lo: ptr<function, vec3<i32>>, hi: ptr<function, vec3<i32>>) {
    let h = vec3<u32>(hint, hint >> 5u, hint >> 10u);
    *lo = c0 + (vec3<i32>(h & vec3<u32>(31u)) << vec3<u32>(3u));
    *hi = c0 + ((vec3<i32>((h >> vec3<u32>(15u)) & vec3<u32>(31u)) + vec3<i32>(1)) << vec3<u32>(3u));
}
const CROSSFADE: f32 = 0.12;
const MISS_T: f32 = 1.0e9;
// Optimisation switches for A/B profiling (VOXEL_WGSL_CONSTS, shaders.rs).
// None changes what a ray hits, only how it gets there.
const OPT_WORD_CACHE: bool = false;
// Off for speed comparisons only: what moving objects cost by being in the
// shaders at all, used or not.
const OPT_OBJECTS: bool = true;
const OPT_PAIR_SKIP: bool = true;
// The same for the voxels of moving objects.
const OPT_OBJ_PAIR_SKIP: bool = true;
// Largest aligned skip size (voxels) at which the walk reads the empty
// cell's box hint and leaves through the box's faces instead of the cell's:
// 0 = never, 32 = empty bricks only, 128 = empty sectors too.
const BOX_HINT_MAX: i32 = 128;
// Smallest skip size that reads the hint: smaller empty cells (mostly next
// to surfaces, where boxes are small) skip the extra memory read. 8 = all.
const BOX_HINT_MIN: i32 = 8;
// true: box steps never move the point where a ray changes level, so hits
// are those of the walk without hints, bit for bit. false lets a box step
// overshoot the level's reach, through space the finer level knows is empty:
// about 2 in 100,000 pixels change, and the check it saves cost an M1 2 to
// 3 ms a frame (13 ms in lattice).
const BOX_HINT_EXACT: bool = false;
// Temporal clamp over the 5-pixel cross instead of the full 3x3.
const OPT_TEMPORAL_CROSS: bool = false;
// Temporal pass takes hit distances from colour.a (half float, written by
// shade.wgsl) instead of a second texture: 9 fewer loads per pixel.
const OPT_TEMPORAL_PACKED_DEPTH: bool = false;
// Temporal pass filters the current colour from its neighbourhood taps
// (exact bilinear weights) instead of a separate filtered sample.
const OPT_TEMPORAL_TAP_FILTER: bool = false;
// Temporal pass resolves a 2x2 output quad per thread from one 4x4 block
// of internal taps (upscaling): 4 instead of 9 loads per output pixel.
// The dispatch size follows this value (passes.rs).
const OPT_TEMPORAL_QUAD: bool = false;
// Temporal history as one u32 per pixel (8-bit shared-exponent colour and
// an age code, common.wgsl) instead of rgba16float: halves the history
// read, write and present read. Host code follows (shaders.rs, passes.rs).
const OPT_TEMPORAL_PACKED_HISTORY: bool = false;
// Depth reuse support in primary: per-8x8-tile reach reduction through
// workgroup atomics and a barrier. The barrier is paid by every pixel even
// with reuse off (it made terrain/forest primary ~10% slower on the M5), so
// it is compiled out unless this is true; the renderer keeps FLAG_REUSE off
// without it (shaders::world_const_bool).
const OPT_REUSE_TILES: bool = false;
// Depth reuse (primary.wgsl): only where a level 0 voxel covers at least
// this many pixels in both frames, so that no voxel fits between the
// previous frame's pixel rays. 1.5 is the proven bound (sqrt(2) plus slack);
// below it small voxels can be skipped.
const REUSE_VOXEL_PX: f32 = 1.5;
// Every tile traces in full once per this many frames (staggered), which
// bounds how long any error can be carried from frame to frame. 0 = never.
const REUSE_REFRESH: u32 = 16u;
// Sun shadows (shadow.wgsl).
// Exact: pack each workgroup's rays that need tracing into its first lanes,
// so that SIMD groups are not held up by lanes with nothing to trace
// (sky, faces turned away from the sun, reused results).
const SHADOW_COMPACT: bool = true;
// Shadow reuse (FLAG_SHADOW_REUSE, Toggles::shadow_reuse): 8x8 tiles of
// shadow rays trace on alternate frames; the other tiles take last frame's
// result at the reprojected point when it was traced from a surface at the
// same distance and is less than this many frames old, else trace.
const SHADOW_REUSE_MAX_AGE: f32 = 2.0;
// Beam prepass tile edge in pixels; replaced from passes::beam_tile().
const BEAM_TILE: u32 = 8u;

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> clip_table: array<u32>;
@group(0) @binding(2) var<storage, read> chunks: array<u32>;
@group(0) @binding(3) var<storage, read> sectors: array<u32>;
@group(0) @binding(4) var<storage, read> bricks: array<u32>;
@group(0) @binding(5) var<storage, read> brick_mats: array<u32>;
@group(0) @binding(6) var<storage, read> materials: array<u32>;
// xyz linear albedo, w unused.
struct Material {
    // Linear colour; w: packed bits, see voxel-core materials.rs.
    base: vec4<f32>,
    // Texture layer + 1 (0 none), tiles per metre, relief, roundness.
    surface: vec4<f32>,
}
@group(0) @binding(7) var<storage, read> mat_table: array<Material>;
// Moving voxel objects (src/objects.rs has the layouts).
@group(0) @binding(8) var<storage, read> obj_meta: array<u32>;
@group(0) @binding(9) var<storage, read> obj_vox: array<u32>;

struct RayParams {
    cone0: f32,
    cone_slope: f32,
    noise: f32,
    max_steps: u32,
    crossfade: bool,
    cone_lod: bool,
    beam: bool,
    bias: f32,
}

struct Hit {
    hit: bool,
    t: f32,
    level: u32,
    face: u32,
    material: u32,
    voxel: vec3<i32>,
    steps: u32,
    fallback: bool,
    // Distance at which the ray first met a chunk that is not loaded
    // (MISS_T if none); set by trace(). Beyond it the ray walked a coarser
    // level than it would have with the chunk present.
    unknown_t: f32,
}

fn miss_hit(t: f32, steps: u32, fallback: bool) -> Hit {
    return Hit(false, t, frame.num_levels, 7u, 0u, vec3<i32>(0), steps, fallback, MISS_T);
}

fn cell512(c: vec3<i32>) -> u32 {
    return u32(c.x + 8 * c.y + 64 * c.z);
}

fn cell64(c: vec3<i32>) -> u32 {
    return u32(c.x + 4 * c.y + 16 * c.z);
}

fn clip_entry(level: u32, lc: vec3<i32>) -> u32 {
    let l = frame.levels[level];
    let t = frame.table;
    let s = (lc + l.slot_offset) & vec3<i32>(t - 1);
    let slots = u32(t * t * t);
    return clip_table[level * slots + u32(s.x + t * (s.y + t * s.z))];
}

fn material_of(brick: u32, v: u32) -> u32 {
    let r = brick_mats[brick];
    let kind = r >> 30u;
    let idx = r & 0x3fffffffu;
    if (kind == 0u) {
        return idx & 0xffffu;
    }
    if (kind == 3u) {
        let base = frame.mat_base.z + idx * 256u;
        return (materials[base + (v >> 1u)] >> ((v & 1u) * 16u)) & 0xffffu;
    }
    var bits = 2u;
    var pal = 2u;
    var words = 34u;
    var base0 = frame.mat_base.x;
    if (kind == 2u) {
        bits = 4u;
        pal = 8u;
        words = 72u;
        base0 = frame.mat_base.y;
    }
    let base = base0 + idx * words;
    let bit = v * bits;
    let pi = (materials[base + pal + (bit >> 5u)] >> (bit & 31u)) & ((1u << bits) - 1u);
    return (materials[base + (pi >> 1u)] >> ((pi & 1u) * 16u)) & 0xffffu;
}

// Solidity of one voxel (ambient occlusion), without stepping.
fn solid_at(level: u32, ip: vec3<i32>) -> bool {
    let l = frame.levels[level];
    let bv = l.box_chunks * CHUNK_VOXELS;
    if (any(ip < vec3<i32>(0)) || any(ip >= vec3<i32>(bv))) {
        return false;
    }
    let e = clip_entry(level, ip >> vec3<u32>(8u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        return false;
    }
    if ((e & SOLID_BIT) != 0u) {
        return true;
    }
    let chunk = e - 2u;
    let si = cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3));
    let sr = chunks[chunk * CHUNK_WORDS + 2u + si];
    if (ref_is_empty(sr)) {
        return false;
    }
    if ((sr & SOLID_BIT) != 0u) {
        return true;
    }
    let bi = cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7));
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + bi];
    if (ref_is_empty(br)) {
        return false;
    }
    if ((br & SOLID_BIT) != 0u) {
        return true;
    }
    let vi = cell512(ip & vec3<i32>(7));
    return ((bricks[ref_index(br) * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
}

fn level_margin(level: u32, p: RayParams) -> f32 {
    if (p.crossfade && level + 1u < frame.num_levels) {
        return p.noise * CROSSFADE * 0.5 * f32(frame.levels[level].box_chunks * CHUNK_VOXELS);
    }
    return 0.0;
}

fn lod_limit(level: u32, p: RayParams) -> f32 {
    if (!p.cone_lod || p.cone_slope <= 0.0 || level + 1u >= frame.num_levels) {
        return 3.0e38;
    }
    return (2.0 * frame.levels[level].voxel_size - p.cone0) / p.cone_slope;
}

fn inside_level(level: u32, o_rel: vec3<f32>, t: f32, d: vec3<f32>, m: f32) -> bool {
    let l = frame.levels[level];
    let p = l.cam_local + (o_rel + d * t) / l.voxel_size;
    let bv = f32(l.box_chunks * CHUNK_VOXELS);
    return l.box_chunks > 0 && all(p >= vec3<f32>(m)) && all(p < vec3<f32>(bv - m));
}

const WALK_HIT: u32 = 0u;
const WALK_EXIT: u32 = 1u;
const WALK_NOT_LOADED: u32 = 2u;

struct WalkResult {
    kind: u32,
    t: f32,
    hit: Hit,
}

fn walk_exit(kind: u32, t: f32) -> WalkResult {
    return WalkResult(kind, t, miss_hit(t, 0u, false));
}

fn walk_beam(t: f32, vs: f32, level: u32, steps: u32) -> WalkResult {
    return WalkResult(WALK_HIT, t * vs, Hit(true, t * vs, level, 7u, 0u, vec3<i32>(0), steps, false, MISS_T));
}

// Is the 2x2x2 group of sectors (h in {0, 1}^3) of a chunk's 64-bit mask
// (bit x + 4y + 16z, already in registers) empty?
fn group2_empty_mask(mask: vec2<u32>, h: vec3<i32>) -> bool {
    let row = 0x3u << (2u * u32(h.x));
    let m = ((row | (row << 4u)) << (8u * u32(h.y))) * 0x10001u;
    return (mask[h.z] & m) == 0u;
}

// Is the aligned 2x2x2 group holding cell c (0..8 per axis) of a 512-bit
// mask (16 words at base, bit x + 8y + 64z) empty? Words: slices z0, z0 + 1.
fn pair_mask(c: vec3<i32>) -> vec2<u32> {
    let x0 = u32(c.x & ~1);
    let y0 = u32(c.y & ~1);
    let z0 = u32(c.z & ~1);
    return vec2<u32>(0x0303u << (x0 + 8u * (y0 & 3u)), (y0 >> 2u) + 2u * z0);
}

fn pair_empty_sector(base: u32, c: vec3<i32>) -> bool {
    let m = pair_mask(c);
    return ((sectors[base + m.y] | sectors[base + m.y + 2u]) & m.x) == 0u;
}

fn pair_empty_brick(base: u32, c: vec3<i32>) -> bool {
    let m = pair_mask(c);
    return ((bricks[base + m.y] | bricks[base + m.y + 2u]) & m.x) == 0u;
}

// One-entry caches for mask words.
fn sector_word(i: u32, key: ptr<function, u32>, val: ptr<function, u32>) -> u32 {
    if (!OPT_WORD_CACHE) {
        return sectors[i];
    }
    if (*key != i) {
        *key = i;
        *val = sectors[i];
    }
    return *val;
}

fn brick_word(i: u32, key: ptr<function, u32>, val: ptr<function, u32>) -> u32 {
    if (!OPT_WORD_CACHE) {
        return bricks[i];
    }
    if (*key != i) {
        *key = i;
        *val = bricks[i];
    }
    return *val;
}

fn walk(level: u32, o_rel: vec3<f32>, d: vec3<f32>, t_enter: f32, t_limit: f32, p: RayParams, steps: ptr<function, u32>) -> WalkResult {
    let l = frame.levels[level];
    let vs = l.voxel_size;
    let o = l.cam_local + o_rel / vs;
    let m = level_margin(level, p);
    let bv = f32(l.box_chunks * CHUNK_VOXELS);
    let tiny = select(vec3<f32>(1e-8), vec3<f32>(-1e-8), d < vec3<f32>(0.0));
    let dd = select(d, tiny, abs(d) < vec3<f32>(1e-8));
    let inv = vec3<f32>(1.0) / dd;
    let pos = dd > vec3<f32>(0.0);
    var t = t_enter / vs + 1e-4;
    let tl = t_limit / vs;
    var axis = 2u;
    // Clip table addressing, hoisted out of the loop.
    let tb = frame.table;
    let slot_base = level * u32(tb * tb * tb);
    let slot_off = l.slot_offset;
    // Descent cache: the chunk, sector and brick the last step was in.
    var c_chunk = vec3<i32>(-2147483647);
    var c_e = 0u;
    var c_sector = vec3<i32>(-2147483647);
    var c_sr = 0u;
    var c_brick = vec3<i32>(-2147483647);
    var c_br = 0u;
    // The chunk's 64-bit sector mask, and the last sector-mask and
    // brick-occupancy words read (key = buffer index), kept in registers.
    var c_mask = vec2<u32>(0u);
    var c_sw_key = 0xffffffffu;
    var c_sw = 0u;
    var c_bw_key = 0xffffffffu;
    var c_bw = 0u;
    // CLEAR VARS
    var ip = vec3<i32>(floor(o + dd * t));
    // If the first cell is already solid (a walk that starts on a surface:
    // a level switch at a grazing angle, a resumed trace), its face is the
    // one the ray crossed last to get into that voxel, not the major axis
    // (which showed as specks of side faces along a flat horizon).
    {
        let te = (select(vec3<f32>(ip) + 1.0, vec3<f32>(ip), pos) - o) * inv;
        if (te.x >= te.y && te.x >= te.z) {
            axis = 0u;
        } else if (te.y >= te.z) {
            axis = 1u;
        } else {
            axis = 2u;
        }
    }
    loop {
        if (*steps >= p.max_steps) {
            return walk_exit(WALK_EXIT, t * vs);
        }
        *steps += 1u;
        let pf = o + dd * t;
        if (t > tl || any(pf < vec3<f32>(m)) || any(pf >= vec3<f32>(bv - m))) {
            return walk_exit(WALK_EXIT, t * vs);
        }
        if (dd.y > 0.0 && pf.y >= f32(l.top)) {
            // Going up above everything in this level: straight to its exit.
            let tb = (select(vec3<f32>(m), vec3<f32>(bv - m), pos) - o) * inv;
            return walk_exit(WALK_EXIT, max(min(min(tb.x, min(tb.y, tb.z)), tl), t) * vs);
        }
        let cone = (p.cone0 + p.cone_slope * t * vs) / vs;
        let lc = ip >> vec3<u32>(8u);
        if (any(lc != c_chunk)) {
            c_chunk = lc;
            let s = (lc + slot_off) & vec3<i32>(tb - 1);
            c_e = clip_table[slot_base + u32(s.x + tb * (s.y + tb * s.z))];
            if (c_e > CLIP_EMPTY && (c_e & SOLID_BIT) == 0u) {
                let cb = (c_e - 2u) * CHUNK_WORDS;
                c_mask = vec2<u32>(chunks[cb], chunks[cb + 1u]);
            }
            c_sector = vec3<i32>(-2147483647);
            c_brick = vec3<i32>(-2147483647);
        }
        let e = c_e;
        var size = 256;
        var solid = false;
        var mat = 0u;
        // The empty cell's own reference word (box hint), when read.
        var hint = 0u;
        if (e == CLIP_NOT_LOADED) {
            return walk_exit(WALK_NOT_LOADED, t * vs);
        }
        if (e != CLIP_EMPTY) {
            if ((e & SOLID_BIT) != 0u) {
                solid = true; // CLEAR SIZE 256
                mat = e & 0xffffu;
            } else {
                let cbase = (e - 2u) * CHUNK_WORDS;
                let sc = (ip >> vec3<u32>(6u)) & vec3<i32>(3);
                let si = cell64(sc);
                if (group2_empty_mask(c_mask, sc >> vec3<u32>(1u))) {
                    size = 128;
                    if (BOX_HINT_MAX >= 128 && BOX_HINT_MIN <= 128) {
                        hint = chunks[cbase + 2u + si];
                    }
                } else if (((c_mask[si >> 5u] >> (si & 31u)) & 1u) == 0u) {
                    size = 64;
                    if (BOX_HINT_MAX >= 64 && BOX_HINT_MIN <= 64) {
                        hint = chunks[cbase + 2u + si];
                    }
                } else {
                    if (p.beam && 256.0 <= cone) {
                        return walk_beam(t, vs, level, *steps);
                    }
                    let sk = ip >> vec3<u32>(6u);
                    if (any(sk != c_sector)) {
                        c_sector = sk;
                        c_sr = chunks[cbase + 2u + si];
                        c_brick = vec3<i32>(-2147483647);
                    }
                    let sr = c_sr;
                    if ((sr & SOLID_BIT) != 0u) {
                        solid = true; // CLEAR SIZE 64
                        mat = sr & 0xffffu;
                    } else {
                        let sbase = ref_index(sr) * SECTOR_WORDS;
                        let bc = (ip >> vec3<u32>(3u)) & vec3<i32>(7);
                        let bi = cell512(bc);
                        if (summary_empty(sr, bc >> vec3<u32>(2u))) {
                            size = 32;
                        } else if (OPT_PAIR_SKIP && pair_empty_sector(sbase, bc)) {
                            size = 16;
                        } else if (((sector_word(sbase + (bi >> 5u), &c_sw_key, &c_sw) >> (bi & 31u)) & 1u) == 0u) {
                            size = 8;
                        }
                        if (size <= BOX_HINT_MAX && size >= BOX_HINT_MIN) {
                            hint = sectors[sbase + 16u + bi];
                        }
                        if (size == 256) {
                            if (p.beam && 64.0 <= cone) {
                                return walk_beam(t, vs, level, *steps);
                            }
                            let bk = ip >> vec3<u32>(3u);
                            if (any(bk != c_brick)) {
                                c_brick = bk;
                                c_br = sectors[sbase + 16u + bi];
                            }
                            let br = c_br;
                            if ((br & SOLID_BIT) != 0u) {
                                solid = true; // CLEAR SIZE 8
                                mat = br & 0xffffu;
                            } else {
                                if (p.beam && 8.0 <= cone) {
                                    return walk_beam(t, vs, level, *steps);
                                }
                                let brick = ref_index(br);
                                let bbase = brick * BRICK_WORDS;
                                let vc = ip & vec3<i32>(7);
                                let vi = cell512(vc);
                                if (summary_empty(br, vc >> vec3<u32>(2u))) {
                                    size = 4;
                                } else if (OPT_PAIR_SKIP && pair_empty_brick(bbase, vc)) {
                                    size = 2;
                                } else if (((brick_word(bbase + (vi >> 5u), &c_bw_key, &c_bw) >> (vi & 31u)) & 1u) == 0u) {
                                    size = 1;
                                } else {
                                    solid = true;
                                    mat = material_of(brick, vi);
                                    // CLEAR SIZE 1
                                }
                            }
                        }
                    }
                }
            }
        }
        // CLEAR WALK
        if (solid) {
            var face = axis * 2u;
            if (pos[axis]) {
                face += 1u;
            }
            let th = max(t - 1e-4, 0.0) * vs;
            return WalkResult(WALK_HIT, th, Hit(true, th, level, face, mat, ip, *steps, false, MISS_T));
        }
        // Leave the empty cell.
        var lo = ip & vec3<i32>(~(size - 1));
        var hi = lo + vec3<i32>(size);
        // CLEAR BOX
        var ex = cell_exit(lo, hi, o, inv, pos);
        if (BOX_HINT_MAX > 0 && hint >= HINT_BITS) {
            var blo = lo;
            var bhi = hi;
            hint_box(hint, lc << vec3<u32>(8u), &blo, &bhi);
            let bx = cell_exit(blo, bhi, o, inv, pos);
            // A box step is the same as the cell steps it replaces only if
            // none of those would have left the level (loop head): true when
            // the box's exit point is still within the level's reach.
            let pe = o + dd * max(bx.t, t);
            if (!BOX_HINT_EXACT || (bx.t <= tl && all(pe >= vec3<f32>(m)) && all(pe < vec3<f32>(bv - m)))) {
                lo = blo;
                hi = bhi;
                ex = bx;
            } else {
                // Otherwise go to just short of the level's reach, inside
                // the box, and leave by cell steps from there: the ray then
                // changes level at the very point it does without hints.
                let tm = (select(vec3<f32>(m), vec3<f32>(bv - m), pos) - o) * inv;
                let tj = min(tl, min(tm.x, min(tm.y, tm.z))) - 0.05;
                let pj = o + dd * tj;
                if (tj > ex.t + f32(size) && all(pj >= vec3<f32>(m)) && all(pj < vec3<f32>(bv - m)) && !(dd.y > 0.0 && pj.y >= f32(l.top))) {
                    t = tj;
                    ip = clamp(vec3<i32>(floor(pj)), blo, bhi - vec3<i32>(1));
                    continue;
                }
            }
        }
        let te = ex.t;
        let ax = ex.axis;
        t = max(te, t);
        axis = ax;
        let prev = ip;
        ip = vec3<i32>(floor(o + dd * t));
        ip = select(min(ip, prev), max(ip, prev), pos);
        if (pos[ax]) {
            ip[ax] = hi[ax];
        } else {
            ip[ax] = lo[ax] - 1;
        }
    }
    return walk_exit(WALK_EXIT, t * vs);
}

fn trace(o_rel: vec3<f32>, d: vec3<f32>, t0: f32, t_max: f32, start_level: u32, p: RayParams) -> Hit {
    // CLEAR START
    let n = frame.num_levels;
    var t = t0;
    var steps = 0u;
    var level = start_level;
    loop {
        if (level >= n) {
            break;
        }
        if (inside_level(level, o_rel, t, d, level_margin(level, p)) && t <= lod_limit(level, p)) {
            break;
        }
        level += 1u;
    }
    var fallback = false;
    var unknown_t = MISS_T;
    loop {
        if (level >= n) {
            break;
        }
        let limit = min(t_max, lod_limit(level, p));
        t = max(t, p.bias * frame.levels[level].voxel_size);
        let w = walk(level, o_rel, d, t, limit, p, &steps);
        if (w.kind == WALK_HIT) {
            var h = w.hit;
            h.fallback = fallback;
            h.unknown_t = unknown_t;
            // CLEAR END HIT
            return h;
        }
        t = w.t;
        if (w.kind == WALK_NOT_LOADED) {
            fallback = true;
            if (OPT_REUSE_TILES) {
                unknown_t = min(unknown_t, t);
            }
        }
        if (t >= t_max || steps >= p.max_steps) {
            break;
        }
        level += 1u;
    }
    var h = miss_hit(t, steps, fallback);
    h.unknown_t = unknown_t;
    // CLEAR END MISS
    return h;
}

// Shared camera helpers.

// Where a point (relative to the previous camera, metres) fell in the
// previous frame: (uv, valid).
fn project_prev(rel: vec3<f32>) -> vec3<f32> {
    let z = dot(rel, frame.prev_forward);
    if (z <= 1e-4) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let sx = dot(rel, frame.prev_right) / (z * dot(frame.prev_right, frame.prev_right));
    let sy = dot(rel, frame.prev_up) / (z * dot(frame.prev_up, frame.prev_up));
    return vec3<f32>(sx * 0.5 + 0.5, 0.5 - sy * 0.5, 1.0);
}

// Unit ray direction through internal pixel coordinate `px` (pixel centre =
// integer + 0.5, already jittered) of a `size` image.
fn camera_dir(px: vec2<f32>, size: vec2<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(px.x / size.x * 2.0 - 1.0, 1.0 - px.y / size.y * 2.0);
    return normalize(frame.forward + frame.right * ndc.x + frame.up * ndc.y);
}

// Per-pixel cross-fade threshold in [0, 1).
// One value per 8x8 tile (one primary workgroup), new every frame: every
// lane of a SIMD group then switches level at the same distance, which avoids
// divergence. The temporal pass averages the tile pattern away.
fn pixel_noise(x: u32, y: u32) -> f32 {
    return f32(hash2(i32(x >> 3u), i32(y >> 3u), frame.frame_index) >> 8u) / 16777216.0;
}

// Cone growth per metre for one internal pixel.
fn pixel_cone_slope() -> f32 {
    return frame.cone_slope;
}

fn face_normal(face: u32) -> vec3<f32> {
    let axis = face / 2u;
    var n = vec3<f32>(0.0);
    if (axis < 3u) {
        n[axis] = select(1.0, -1.0, (face & 1u) == 1u);
    }
    return n;
}

// Surface id packing shared by primary, shadow and shade.
fn pack_id(face: u32, level: u32, material: u32, variation: u32, fallback: bool) -> u32 {
    return (face & 7u) | ((level & 7u) << 3u) | ((material & 0xffffu) << 6u) | ((variation & 15u) << 22u) | (select(0u, 1u, fallback) << 26u);
}

fn id_face(id: u32) -> u32 { return id & 7u; }
fn id_level(id: u32) -> u32 { return (id >> 3u) & 7u; }
fn id_material(id: u32) -> u32 { return (id >> 6u) & 0xffffu; }
fn id_variation(id: u32) -> f32 { return f32((id >> 22u) & 15u) / 15.0; }
fn id_fallback(id: u32) -> bool { return ((id >> 26u) & 1u) != 0u; }

// Coloured sunlight in the shadow image's x: the brightest channel (lit,
// 0 to 1) + 2 * age + 8 * tint, where tint holds how much each channel
// lacks of the brightest, 4 bits each (0 = white, so plain shadows are just
// lit + 2 * age).
fn shadow_pack(c: vec3<f32>) -> f32 {
    let lit = max(c.x, max(c.y, c.z));
    if (lit <= 0.0) {
        return 0.0;
    }
    let lack = vec3<u32>(round((vec3<f32>(1.0) - c / lit) * 15.0));
    return lit + 8.0 * f32(lack.x | (lack.y << 4u) | (lack.z << 8u));
}

fn shadow_unpack(x: f32) -> vec3<f32> {
    let lit = x - 2.0 * floor(x * 0.5);
    let lack = u32(max(x, 0.0) * 0.125);
    return lit * (vec3<f32>(1.0) - vec3<f32>(vec3<u32>(lack, lack >> 4u, lack >> 8u) & vec3<u32>(15u)) / 15.0);
}

// ------------------------------------------------------- moving objects

// Bits of a node index of the hierarchy (2 * MAX_INSTANCES nodes).
const OBJ_NODE_MASK: u32 = 0x3fffu;

struct ObjHit {
    hit: bool,
    t: f32,
    face: u32,
    material: u32,
    // Index of the instance in obj_meta order.
    index: u32,
    voxel: vec3<i32>,
}

fn obj_miss(t: f32) -> ObjHit {
    return ObjHit(false, t, 7u, 0u, 0u, vec3<i32>(0));
}

fn obj_f(i: u32) -> f32 {
    return bitcast<f32>(obj_meta[i]);
}

fn obj_row(b: u32) -> vec4<f32> {
    return vec4<f32>(obj_f(b), obj_f(b + 1u), obj_f(b + 2u), obj_f(b + 3u));
}

// Entry and exit t of a ray against a box (exit < entry: miss).
fn ray_box(o: vec3<f32>, inv: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let a = (lo - o) * inv;
    let b = (hi - o) * inv;
    let tn = min(a, b);
    let tf = max(a, b);
    return vec2<f32>(max(max(tn.x, tn.y), tn.z), min(min(tf.x, tf.y), tf.z));
}

fn safe_dir(d: vec3<f32>) -> vec3<f32> {
    let tiny = select(vec3<f32>(1e-8), vec3<f32>(-1e-8), d < vec3<f32>(0.0));
    return select(d, tiny, abs(d) < vec3<f32>(1e-8));
}

// World-space normal of an object's face (rows hold world-to-voxel).
fn obj_normal(index: u32, face: u32) -> vec3<f32> {
    let b = obj_meta[3u] + index * 16u;
    let r0 = obj_row(b).xyz;
    let r1 = obj_row(b + 4u).xyz;
    let r2 = obj_row(b + 8u).xyz;
    let n = face_normal(face);
    return normalize(r0 * n.x + r1 * n.y + r2 * n.z);
}

// Edge of one of an object's voxels, metres.
fn obj_voxel_size(index: u32) -> f32 {
    let b = obj_meta[3u] + index * 16u;
    return 1.0 / max(length(obj_row(b).xyz), 1e-6);
}

// The material an instance draws instead of its model's `mat`: its word 15
// points at a list of pairs (model's material | drawn << 16), 0: none.
fn obj_recolour(b: u32, mat: u32) -> u32 {
    let at = obj_meta[b + 15u];
    if (at == 0u) {
        return mat;
    }
    let n = min(obj_meta[at], 128u);
    for (var k = 1u; k <= n; k++) {
        let p = obj_meta[at + k];
        if ((p & 0xffffu) == mat) {
            return p >> 16u;
        }
    }
    return mat;
}

// One instance: walk its voxel grid between t_lo and t_hi (ray t in the
// caller's units; the transform is linear so t carries over).
fn obj_ray(index: u32, o: vec3<f32>, d: vec3<f32>, t_lo: f32, t_hi: f32) -> ObjHit {
    let b = obj_meta[3u] + index * 16u;
    let r0 = obj_row(b);
    let r1 = obj_row(b + 4u);
    let r2 = obj_row(b + 8u);
    let model = obj_meta[b + 12u];
    let dims = vec3<i32>(i32(obj_meta[b + 13u] & 0xffffu), i32(obj_meta[b + 13u] >> 16u), i32(obj_meta[b + 14u]));
    let oo = vec3<f32>(dot(r0.xyz, o) + r0.w, dot(r1.xyz, o) + r1.w, dot(r2.xyz, o) + r2.w);
    let dd = safe_dir(vec3<f32>(dot(r0.xyz, d), dot(r1.xyz, d), dot(r2.xyz, d)));
    let inv = vec3<f32>(1.0) / dd;
    let pos = dd > vec3<f32>(0.0);
    let bx = ray_box(oo, inv, vec3<f32>(0.0), vec3<f32>(dims));
    var t = max(bx.x, t_lo);
    let t_end = min(bx.y, t_hi);
    if (t >= t_end) {
        return obj_miss(t_hi);
    }
    // Entry axis: the slab that was entered last.
    let tn = min(-oo * inv, (vec3<f32>(dims) - oo) * inv);
    var axis = 2u;
    if (tn.x >= tn.y && tn.x >= tn.z) {
        axis = 0u;
    } else if (tn.y >= tn.z) {
        axis = 1u;
    }
    let bd = (dims + vec3<i32>(7)) / 8;
    var ip = clamp(vec3<i32>(floor(oo + dd * t)), vec3<i32>(0), dims - vec3<i32>(1));
    let max_steps = u32(dims.x + dims.y + dims.z) * 2u + 8u;
    for (var step = 0u; step < max_steps; step++) {
        if (any(ip < vec3<i32>(0)) || any(ip >= dims)) {
            break;
        }
        let bc = ip >> vec3<u32>(3u);
        let bref = obj_vox[model + u32(bc.x + bd.x * (bc.y + bd.y * bc.z))];
        var size = 8;
        // CLEAR OBJ CELL
        if (bref != 0u) {
            let vi = cell512(ip & vec3<i32>(7));
            if (((obj_vox[bref + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u) {
                let mat = obj_recolour(b, (obj_vox[bref + 16u + (vi >> 1u)] >> ((vi & 1u) * 16u)) & 0xffffu);
                // CLEAR OBJ {
                var face = axis * 2u;
                if (pos[axis]) {
                    face += 1u;
                }
                return ObjHit(true, t, face, mat, index, ip);
                // CLEAR OBJ }
            }
            size = 1;
            // Step over the empty 2^3 cell round this voxel at once: two
            // rows of two bits in each of two words.
            if (OPT_OBJ_PAIR_SKIP) {
                let w = bref + (vi >> 5u);
                let two = obj_vox[w] | obj_vox[bref + ((vi ^ 64u) >> 5u)];
                if ((two & (0x303u << (vi & 22u))) == 0u) {
                    size = 2;
                }
            }
        }
        let lo = ip & vec3<i32>(~(size - 1));
        // CLEAR OBJ STEP
        let bound = select(vec3<f32>(lo), vec3<f32>(lo + vec3<i32>(size)), pos);
        let tx = (bound - oo) * inv;
        var te = tx.z;
        var ax = 2u;
        if (tx.x <= tx.y && tx.x <= tx.z) {
            te = tx.x;
            ax = 0u;
        } else if (tx.y <= tx.z) {
            te = tx.y;
            ax = 1u;
        }
        t = max(te, t);
        if (t >= t_end) {
            break;
        }
        axis = ax;
        let prev = ip;
        ip = vec3<i32>(floor(oo + dd * t));
        ip = select(min(ip, prev), max(ip, prev), pos);
        if (pos[ax]) {
            ip[ax] = lo[ax] + size;
        } else {
            ip[ax] = lo[ax] - 1;
        }
    }
    // CLEAR OBJ END
    return obj_miss(t_hi);
}

// Where a ray enters node `n` (word base), or -1 if it misses the box or
// enters it only past t_max.
fn obj_node(nb: u32, o: vec3<f32>, inv: vec3<f32>, t_max: f32) -> f32 {
    let r = ray_box(o, inv, vec3<f32>(obj_f(nb), obj_f(nb + 1u), obj_f(nb + 2u)), vec3<f32>(obj_f(nb + 4u), obj_f(nb + 5u), obj_f(nb + 6u)));
    let t = max(r.x, 0.0);
    return select(t, -1.0, t > r.y || t >= t_max);
}

// Nearest object hit before t_max (any hit with `any_hit`, for shadows).
// Goes through the hierarchy nearest first: in a crowd the first body hit
// then rules out all those behind it.
fn trace_objects(o: vec3<f32>, d: vec3<f32>, t_max: f32, any_hit: bool) -> ObjHit {
    var best = obj_miss(t_max);
    if (!OPT_OBJECTS || obj_meta[0u] == 0u) {
        return best;
    }
    let inv = vec3<f32>(1.0) / safe_dir(d);
    let nb0 = obj_meta[2u];
    if (obj_node(nb0, o, inv, t_max) < 0.0) {
        return best;
    }
    // Nodes still to visit: the index in the low OBJ_NODE_BITS, above it the
    // entry distance as a float cut short (never too far). One per level of
    // the hierarchy at most, which halves MAX_INSTANCES down to 2.
    var stack: array<u32, 16>;
    var sp = 0u;
    var node = 0u;
    loop {
        let nb = nb0 + node * 8u;
        let first = obj_meta[nb + 3u];
        let count = obj_meta[nb + 7u];
        if (count == 0u) {
            let a = obj_node(nb0 + first * 8u, o, inv, best.t);
            let b = obj_node(nb0 + first * 8u + 8u, o, inv, best.t);
            if (a >= 0.0 && b >= 0.0) {
                let swap = b < a;
                node = first + u32(swap);
                stack[sp & 15u] = (bitcast<u32>(max(a, b)) & ~OBJ_NODE_MASK) | (first + u32(!swap));
                sp += 1u;
                continue;
            }
            if (a >= 0.0 || b >= 0.0) {
                node = first + u32(b >= 0.0);
                continue;
            }
        }
        for (var k = 0u; k < count; k++) {
            let h = obj_ray(first + k, o, d, 0.0, best.t);
            if (h.hit && h.t < best.t) {
                best = h;
                if (any_hit) {
                    return best;
                }
            }
        }
        // On to the nearest node left that starts before the best hit.
        var more = false;
        while (sp > 0u && !more) {
            sp -= 1u;
            let e = stack[sp & 15u];
            node = e & OBJ_NODE_MASK;
            more = bitcast<f32>(e & ~OBJ_NODE_MASK) < best.t;
        }
        if (!more) {
            return best;
        }
    }
    return best;
}
