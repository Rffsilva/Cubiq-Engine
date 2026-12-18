// Fills the calibration volume: one invocation per 32-voxel word.

struct InitParams {
    n: i32,
    words: u32,
    _pad0: u32,
    _pad1: u32,
}

@group(0) @binding(0) var<uniform> params: InitParams;
@group(0) @binding(1) var<storage, read_write> volume: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let index = gid.x + gid.y * nwg.x * 64u;
    if (index >= params.words) {
        return;
    }
    let n = params.n;
    let wpr = u32(n >> 5u);
    let x0 = i32((index % wpr) * 32u);
    let row = index / wpr;
    let y = i32(row % u32(n));
    let z = i32(row / u32(n));
    var word = 0u;
    for (var b = 0; b < 32; b++) {
        if (calib_solid(x0 + b, y, z, n)) {
            word |= 1u << u32(b);
        }
    }
    volume[index] = word;
}
