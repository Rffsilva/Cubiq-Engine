// Seen from inside something see-through (camera under water): what shade
// and clear do to a finished pixel. Appended to both when see-through
// materials are drawn (shaders.rs).

// medium.wgsl: word 6 = the material the camera is in, 0 = none. (Shade
// also writes to it: shaders::shade.)
@group(1) @binding(9) var<storage, read> medium: array<u32>;

// Light on the body of a medium: dim, because it absorbs most of it.
fn medium_light(sun: f32, ao: f32) -> vec3<f32> {
    return light.sun_colour * (sun * 0.2) + light.ambient_sky * (ao * 0.4);
}

// `col` seen along d at distance t, through the camera's own medium. The
// submerged primary pass leaves the medium's end in the low half of the
// steps image (half float).
fn under(col: vec3<f32>, d: vec3<f32>, t: f32, steps_obj: u32) -> vec3<f32> {
    let m = mat_table[medium[6]].base;
    let exit = unpack2x16float(steps_obj & 0xffffu).x;
    let body = m.xyz * medium_light(max(frame.sun.y, 0.0), 1.0);
    var far = col;
    let liquid = (bitcast<u32>(m.w) & MAT_LIQUID) != 0u;
    if (!liquid) {
        return col * pane_pass(m) + body * (1.0 - mat_clear(bitcast<u32>(m.w)));
    }
    if (exit < t && d.y > 0.0) {
        // Looking up out of the water: past about 48 degrees from straight
        // up the surface mirrors the deep instead of showing the sky.
        let g = wave_slope(light.water_origin + (d * exit).xz, frame.time) * light.water_waves;
        let up = dot(normalize(vec3<f32>(-g.x, 1.0, -g.y)), d);
        far = mix(body * 1.6, col, smoothstep(0.55, 0.72, up));
    }
    let pass_through = liquid_pass(m, min(t, exit));
    return far * pass_through + body * (vec3<f32>(1.0) - pass_through);
}
