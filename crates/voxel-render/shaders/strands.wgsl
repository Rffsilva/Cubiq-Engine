// Grass, leaves and fur: shared by the passes that place strands
// (strands_gather.wgsl) and the one that draws them (strands_draw.wgsl).
//
// A material with strands (voxel-core strands.rs) grows them on the open
// faces of its voxels. Every frame the GPU finds such voxels near the
// camera, writes one *tuft* per voxel (where it is, how it is lit, how the
// wind and passing bodies push it) and a list of single strands, and draws
// each strand as a thin ribbon of three triangles on top of the traced
// picture. The world's data does not change: collision, edits and rays
// know nothing of strands.

struct StrandParams {
    // Farthest strands, metres.
    range: f32,
    tuft_cap: u32,
    strand_cap: u32,
    cand_cap: u32,
    // Wind: unit heading (x, z), strength (1 = breeze), objects to gather.
    wind_dir: vec2<f32>,
    wind: f32,
    obj_cands: u32,
    // Two wave vectors (x, z) of the gusts, whole cycles per WIND_PERIOD.
    gust_a: vec2<f32>,
    gust_b: vec2<f32>,
    // Sector grid of the cull pass: edge in sectors.
    grid: u32,
    pushers: u32,
    reset: u32,
    // Multiplies every material's density (Settings).
    density: f32,
    // Longest strand of any material, metres.
    longest: f32,
    // Edge of the tile_far grid in tiles.
    tiles: vec2<u32>,
    // Bodies that press strands down: centre (metres from the camera), radius.
    push: array<vec4<f32>, 24>,
}

// One material's strands (StrandsGpu in voxel-core strands.rs).
struct StrandMat {
    // 0 none, 1 grass, 2 leaves, 3 fur.
    kind: u32,
    length: f32,
    width: f32,
    // Strands per square metre up close.
    density: f32,
    tip: vec3<f32>,
    // 0 stiff to 1 limp.
    bend: f32,
}

struct Tuft {
    // The voxel's centre, metres from the camera.
    pos: vec3<f32>,
    // Sunlight reaching it, 0 to 1.
    lit: f32,
    // Sky and bounced light (pack_history).
    ambient: u32,
    // Material (12 bits), variation (4), open faces (6).
    what: u32,
    seed: u32,
    // Smooth surface normal (pack4x8snorm).
    normal: u32,
    // Sideways push by wind and bodies, in strand lengths.
    push: vec3<f32>,
    // Moving object index + 1, 0 = the world.
    obj: u32,
}

const KIND_GRASS: u32 = 1u;
const KIND_LEAVES: u32 = 2u;
const KIND_FUR: u32 = 3u;
// Most strands on one voxel (6 bits in the strand list).
const STRANDS_MAX: f32 = 63.0;

// How many times wider and fewer strands get at distance t, so that none is
// much thinner than a pixel. Leaves merge sooner: a crown needs a rough
// edge, not single leaves.
fn strand_merge(m: StrandMat, t: f32) -> f32 {
    return max(1.0, frame.cone_slope * t * select(0.9, 2.5, m.kind == KIND_LEAVES) / m.width);
}

// The share of strands kept at distance t when `scale` of all would fit the
// buffers: far ones go first, those at one's feet stay.
fn strand_thin(t: f32, scale: f32) -> f32 {
    return mix(1.0, scale, smoothstep(4.0, 14.0, t));
}

// Strands on one open face of a voxel of edge vs at distance t (a fraction:
// the last strand grows in as one comes closer).
fn strand_count(m: StrandMat, vs: f32, t: f32, scale: f32) -> f32 {
    let merge = strand_merge(m, t);
    return m.density * sp.density * vs * vs * strand_thin(t, scale) / (merge * sqrt(merge));
}

// Strands are this many times wider at distance t: they stand for the
// merged and the thinned ones.
fn strand_widen(m: StrandMat, t: f32, scale: f32) -> f32 {
    return strand_merge(m, t) * min(1.0 / sqrt(strand_thin(t, scale)), 2.5);
}

// Strands shrink into the surface before the range ends.
fn strand_fade(t: f32, range: f32) -> f32 {
    return 1.0 - smoothstep(0.7 * range, range, t);
}

fn strand_rand(seed: u32, k: u32) -> vec4<f32> {
    let a = hash_u32(seed ^ (k * 0x9e3779b9u + 0x7f4a7c15u));
    let b = hash_u32(a ^ 0x68e31da4u);
    return vec4<f32>(f32(a & 0xffffu), f32(a >> 16u), f32(b & 0xffffu), f32(b >> 16u)) / 65536.0;
}
