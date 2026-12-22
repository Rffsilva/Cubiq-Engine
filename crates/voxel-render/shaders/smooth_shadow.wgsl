// How much sun a point gets past the figures. Needs smooth_shadow_map and
// people bound by the pass.

const SMOOTH_SIDE: f32 = 2048.0;

// p: metres from the camera; `turn`: 0..1, new for each pixel and frame.
// `wide`: how far to look round the point, metres. 1 = full sun.
fn smooth_sun(p: vec3<f32>, turn: f32, wide: f32) -> f32 {
    var lit = 1.0;
    for (var i = 0u; i < people.count; i++) {
        let f = people.figures[i];
        if (f.tile.z <= 0.0) {
            continue;
        }
        // Is the figure between this point and the sun?
        let to = f.ball.xyz - p;
        let along = dot(to, frame.sun);
        if (along < -f.ball.w || dot(to, to) - along * along > f.ball.w * f.ball.w) {
            continue;
        }
        let q = vec3<f32>(dot(f.to_x.xyz, p) + f.to_x.w, dot(f.to_y.xyz, p) + f.to_y.w, dot(f.to_z.xyz, p) + f.to_z.w);
        // Softer the farther the shadow falls.
        let r = (wide + 0.0045 * max(along, 0.0)) * 0.5 / f.ball.w;
        var sum = 0.0;
        for (var k = 0; k < 6; k++) {
            let a = 6.2831853 * (turn + f32(k) * 0.381966);
            let s = sqrt((f32(k) + turn) / 6.0) * r;
            let uv = q.xy + vec2<f32>(cos(a), sin(a)) * s;
            if (any(uv < vec2<f32>(0.001)) || any(uv > vec2<f32>(0.999))) {
                sum += 1.0;
                continue;
            }
            let c = vec2<i32>((f.tile.xy + uv * f.tile.z) * SMOOTH_SIDE);
            sum += select(0.0, 1.0, min(q.z, 0.9999) <= textureLoad(smooth_shadow_map, c, 0));
        }
        lit = min(lit, sum / 6.0);
        if (lit <= 0.0) {
            return 0.0;
        }
    }
    return lit;
}
