
struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(v: In) -> Out {
    let f = people.figures[v.who];
    let p = vec4<f32>(posed(v).at, 1.0);
    let q = vec3<f32>(dot(f.to_x, p), dot(f.to_y, p), dot(f.to_z, p));
    let uv = f.tile.xy + clamp(q.xy, vec2<f32>(0.0), vec2<f32>(1.0)) * f.tile.z;
    var o: Out;
    o.clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, clamp(q.z, 0.0, 1.0), 1.0);
    o.uv = v.uv;
    return o;
}

@fragment
fn fs(v: Out) {
    if (!keep(textureSample(picture, smp, v.uv).a, v.clip.xy, view.frame)) {
        discard;
    }
}
