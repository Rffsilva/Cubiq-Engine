// Counters and indirect arguments of the strand passes. `begin` clears the
// counters and sets how dense strands may be so that they fit the buffers;
// `size_gather` and `size_rest` turn counts into indirect arguments.

@group(0) @binding(0) var<storage, read_write> ctl: array<u32>;
// [0..3] gather dispatch, [4..8] draw, [8..11] light, [12..15] cull_bricks.
@group(0) @binding(1) var<storage, read_write> args: array<u32>;
struct ArgParams {
    range: f32,
    tuft_cap: u32,
    strand_cap: u32,
    cand_cap: u32,
    _a: vec4<f32>,
    _b: vec4<f32>,
    grid: u32,
    pushers: u32,
    reset: u32,
    density: f32,
}
@group(0) @binding(2) var<uniform> ap: ArgParams;
// medium.wgsl's answer: word 6 = the material the camera is in, 0 = none.
@group(0) @binding(3) var<storage, read> medium: array<u32>;

@compute @workgroup_size(1)
fn begin() {
    var scale = bitcast<f32>(ctl[3]);
    if (ap.reset != 0u || !(scale > 0.0)) {
        scale = 1.0;
    } else {
        // Last frame's demand against the room there is, with some to spare.
        let full = max(f32(ctl[2]) / f32(ap.strand_cap), f32(ctl[1]) / f32(ap.tuft_cap));
        if (full > 0.95) {
            scale *= 0.85 / full;
        } else if (full < 0.8) {
            scale = min(scale * 1.02, 1.0);
        }
        scale = clamp(scale, 0.02, 1.0);
    }
    ctl[0] = 0u;
    ctl[1] = 0u;
    ctl[2] = 0u;
    ctl[3] = bitcast<u32>(scale);
    ctl[4] = 0u;
}

@compute @workgroup_size(1)
fn size_cull() {
    args[12] = min(ctl[4], 4096u);
    args[13] = 1u;
    args[14] = 1u;
}

@compute @workgroup_size(1)
fn size_gather() {
    args[0] = min(ctl[0], ap.cand_cap);
    args[1] = 1u;
    args[2] = 1u;
}

@compute @workgroup_size(1)
fn size_rest() {
    args[4] = 5u;
    // None for a camera under water: strands know nothing of its haze.
    args[5] = select(0u, min(ctl[2], ap.strand_cap), medium[6] == 0u);
    args[6] = 0u;
    args[7] = 0u;
    args[8] = (min(ctl[1], ap.tuft_cap) + 63u) / 64u;
    args[9] = 1u;
    args[10] = 1u;
}
