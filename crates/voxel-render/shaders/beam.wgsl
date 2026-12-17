// Beam prepass: one coarse cone ray per BEAM_TILE^2 pixel tile finds how far the
// tile's rays can skip before anything could be hit.

@group(1) @binding(0) var beam_out: texture_storage_2d<r32float, write>;

const TILE: u32 = BEAM_TILE;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let tiles = (vec2<u32>(frame.width, frame.height) + vec2<u32>(TILE - 1u)) / TILE;
    if (gid.x >= tiles.x || gid.y >= tiles.y) {
        return;
    }
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let centre = (vec2<f32>(gid.xy) + 0.5) * f32(TILE);
    let d = camera_dir(centre, size);
    // The cone covers the whole tile (diagonal) with some slack.
    var p: RayParams;
    p.cone0 = frame.cone0;
    p.cone_slope = frame.cone_slope * f32(TILE) * 1.5;
    p.noise = 0.0;
    p.max_steps = frame.max_steps;
    p.crossfade = false;
    p.cone_lod = (frame.flags & FLAG_CONE_LOD) != 0u;
    p.beam = true;
    p.bias = 0.0;
    // Level choice follows the pixel cone, not the wide beam cone.
    var lod = p;
    lod.cone_slope = frame.cone_slope;
    let h = trace_beam(d, p, lod);
    textureStore(beam_out, vec2<i32>(gid.xy), vec4<f32>(h, 0.0, 0.0, 1.0));
}

// Like trace(), but the beam-stop test uses the wide cone while level
// changes follow the pixel cone (so it walks the same levels the pixels do).
fn trace_beam(d: vec3<f32>, p: RayParams, lod: RayParams) -> f32 {
    let n = frame.num_levels;
    var t = 0.0;
    var steps = 0u;
    var level = 0u;
    loop {
        if (level >= n) {
            break;
        }
        if (inside_level(level, vec3<f32>(0.0), t, d, 0.0) && t <= lod_limit(level, lod)) {
            break;
        }
        level += 1u;
    }
    loop {
        if (level >= n) {
            break;
        }
        let limit = lod_limit(level, lod);
        let w = walk(level, vec3<f32>(0.0), d, t, limit, p, &steps);
        if (w.kind == WALK_HIT) {
            return w.t;
        }
        t = w.t;
        if (w.kind == WALK_NOT_LOADED || steps >= p.max_steps) {
            // Unknown data ahead: let the pixels start here.
            return t;
        }
        level += 1u;
    }
    return t;
}
