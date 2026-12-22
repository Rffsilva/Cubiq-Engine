// See-through materials (water, glass).
//
// Transparency means two things:
// - a solid (glass): the share of light that gets through one pane,
//   however thick, so far panes (drawn with bigger voxels) look the same;
// - a liquid (water): the share that gets through one metre of it, so deep
//   water hides its bed. Light of the liquid's own colour gets further.

const MAT_LIQUID: u32 = 0x20000u;
// Pixels the clear pass draws: liquids and anything with transparency.
const MAT_SEE_THROUGH: u32 = 0xfe0000u;

// Transparency of a material's packed word (bits 18-23), 0 to 1.
fn mat_clear(packed: u32) -> f32 {
    return f32((packed >> 18u) & 63u) / 63.0;
}

fn is_clear(material: u32) -> bool {
    return ((bitcast<u32>(mat_table[material].base.w) >> 18u) & 63u) != 0u;
}

// The material's colour with its brightest channel at 1.
fn hue_of(albedo: vec3<f32>) -> vec3<f32> {
    return albedo / max(max(albedo.x, max(albedo.y, albedo.z)), 1e-3);
}

// Share of light left after `len` metres of a liquid.
fn liquid_pass(m: vec4<f32>, len: f32) -> vec3<f32> {
    let through = clamp(mat_clear(bitcast<u32>(m.w)), 0.01, 0.999);
    return exp((log(through) * max(len, 0.0)) * mix(vec3<f32>(1.7), vec3<f32>(0.45), hue_of(m.xyz)));
}

// Share of light left after one pane of a see-through solid.
fn pane_pass(m: vec4<f32>) -> vec3<f32> {
    return mat_clear(bitcast<u32>(m.w)) * hue_of(m.xyz);
}

// Edge of the aligned block of one material around voxel vc of a stored
// brick that a ray can cross at once: 4 or 1.
fn same_block(brick: u32, vc: vec3<i32>) -> i32 {
    let r = brick_mats[brick];
    let kind = r >> 30u;
    if (kind > 1u) {
        return 1;
    }
    let row = 0x0f0f0f0fu << u32(vc.x & 4);
    let w = brick * BRICK_WORDS + u32((vc.y >> 2u) + (vc.z & 4) * 2);
    if ((bricks[w] & bricks[w + 2u] & bricks[w + 4u] & bricks[w + 6u] & row) != row) {
        return 1;
    }
    if (kind == 0u) {
        return 4;
    }
    // 2-bit palette indices, two rows of 8 to a word.
    let b = frame.mat_base.x + (r & 0x3fffffffu) * 34u + 2u + u32((vc.y & 4) / 2 + (vc.z & 4) * 4);
    let first = (materials[b] >> u32((vc.x & 4) * 2)) & 3u;
    let want = first * 0x00550055u;
    var off = 0u;
    for (var z = 0u; z < 16u; z += 4u) {
        off |= (materials[b + z] >> u32((vc.x & 4) * 2)) ^ want;
        off |= (materials[b + z + 1u] >> u32((vc.x & 4) * 2)) ^ want;
    }
    return select(1, 4, (off & 0x00ff00ffu) == 0u);
}

// Voxels the box hint of a solid brick (voxel-core hints.rs) reaches out
// beyond the brick towards + (side 0) and - (side 1) of each axis.
fn solid_reach(br: u32, side: u32) -> vec3<i32> {
    let s = vec3<u32>(16u, 20u, 24u) + side * 2u;
    return ((vec3<i32>(1) << ((vec3<u32>(br) >> s) & vec3<u32>(3u))) - vec3<i32>(1)) * 8;
}

// What of a brick reference (not an empty one) is see-through: 0 nothing,
// 1 all of it, 2 some of it, with something else (not told for the rare
// bricks of more than 16 materials).
fn clear_part(br: u32) -> u32 {
    if ((br & SOLID_BIT) != 0u) {
        return select(0u, 1u, is_clear(br & 0xffffu));
    }
    let r = brick_mats[ref_index(br)];
    let kind = r >> 30u;
    let idx = r & 0x3fffffffu;
    if (kind == 0u) {
        return select(0u, 1u, is_clear(idx & 0xffffu));
    }
    if (kind == 3u) {
        return 0u;
    }
    let small = kind == 1u;
    let at = select(frame.mat_base.y + idx * 72u, frame.mat_base.x + idx * 34u, small);
    for (var i = 0u; i < select(8u, 2u, small); i++) {
        let two = materials[at + i];
        if (is_clear(two & 0xffffu) || is_clear(two >> 16u)) {
            return 2u;
        }
    }
    return 0u;
}
