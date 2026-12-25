// Where a body is in the finished picture. The shader it is joined to has
// `look`, `scene_depth`, `sticks` and `stick_count()`.

// `Look` in src/flare.rs.
struct Look {
    forward: vec3<f32>,
    depth_w: f32,
    right: vec3<f32>,
    depth_h: f32,
    up: vec3<f32>,
    coarse: f32,
    jitter: vec2<f32>,
    size: vec2<f32>,
}

// A stick of a body: its ends, metres from the eye, and how far around it
// surfaces belong to the body.
struct Stick {
    a: vec4<f32>,
    b: vec4<f32>,
}

// How much of this pixel shows a body: the surface seen here lies close to
// one of the sticks. Four texels of the depth picture blended, as shapes are
// hidden (flare_draw.wgsl).
fn body_at(uv: vec2<f32>) -> f32 {
    let size = vec2<f32>(look.depth_w, look.depth_h);
    let px = uv * size - 0.5 - look.jitter;
    let base = floor(px);
    let f = px - base;
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let c = clamp(base + o, vec2<f32>(0.0), size - 1.0);
        let t = textureLoad(scene_depth, vec2<i32>(c), 0).x;
        let at = (c + 0.5 + look.jitter) / size;
        let ray = normalize(look.forward + look.right * (at.x * 2.0 - 1.0) + look.up * (1.0 - at.y * 2.0));
        let p = ray * t;
        for (var k = 0; k < stick_count(); k++) {
            let s = sticks[k];
            let ab = s.b.xyz - s.a.xyz;
            let g = clamp(dot(p - s.a.xyz, ab) / max(dot(ab, ab), 1.0e-6), 0.0, 1.0);
            // The floor they stand on (b.a: its height) is not theirs.
            if (distance(p, s.a.xyz + ab * g) < s.a.a && p.y > s.b.a) {
                sum += mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
                break;
            }
        }
    }
    return smoothstep(0.2, 0.8, sum);
}
