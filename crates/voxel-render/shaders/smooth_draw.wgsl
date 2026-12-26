// Draws figures over the world: what is seen, not yet lit.

struct View {
    forward: vec3<f32>,
    width: f32,
    right: vec3<f32>,
    height: f32,
    up: vec3<f32>,
    frame: u32,
    jitter: vec2<f32>,
    // 1: also draw what is behind the world's first surface, which may be
    // water or glass (smooth_light.wgsl finds out), at a negative distance.
    through: f32,
    _pad: f32,
}
struct Look {
    colour: vec3<f32>,
    rough: f32,
    metal: f32,
    surface: u32,
    relief_repeat: f32,
    relief_depth: f32,
    cut: u32,
    has_relief: u32,
    glow: f32,
    // Above 0: glass, as solid as the picture's alpha times this.
    glass: f32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> joints: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> people: People;
@group(1) @binding(0) var<uniform> look: Look;
@group(1) @binding(1) var picture: texture_2d<f32>;
@group(1) @binding(2) var relief: texture_2d<f32>;
@group(1) @binding(3) var smp: sampler;

struct In {
    @location(0) at: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) joint: vec4<u32>,
    @location(5) weight: vec4<f32>,
    @location(6) tint: vec4<f32>,
    @builtin(instance_index) who: u32,
}

struct Posed {
    at: vec3<f32>,
    normal: vec3<f32>,
    tangent: vec3<f32>,
}

fn posed(v: In) -> Posed {
    // No branch on the weight: software drivers read through a null buffer
    // for corners that skip it.
    let j = (vec4<u32>(people.figures[v.who].joints) + v.joint) * 3u;
    let w = v.weight;
    let a = joints[j.x] * w.x + joints[j.y] * w.y + joints[j.z] * w.z + joints[j.w] * w.w;
    let b = joints[j.x + 1u] * w.x + joints[j.y + 1u] * w.y + joints[j.z + 1u] * w.z + joints[j.w + 1u] * w.w;
    let c = joints[j.x + 2u] * w.x + joints[j.y + 2u] * w.y + joints[j.z + 2u] * w.z + joints[j.w + 2u] * w.w;
    let p = vec4<f32>(v.at, 1.0);
    let t = v.tangent.xyz;
    var o: Posed;
    o.at = vec3<f32>(dot(a, p), dot(b, p), dot(c, p));
    o.normal = vec3<f32>(dot(a.xyz, v.normal), dot(b.xyz, v.normal), dot(c.xyz, v.normal));
    o.tangent = vec3<f32>(dot(a.xyz, t), dot(b.xyz, t), dot(c.xyz, t));
    return o;
}

// A see-through edge as a pattern that the temporal pass averages.
fn keep(alpha: f32, px: vec2<f32>, n: u32) -> bool {
    let q = px + 5.588238 * f32(n & 31u);
    let noise = fract(52.9829189 * fract(dot(q, vec2<f32>(0.06711056, 0.00583715))));
    return alpha > noise * 0.96 + 0.02;
}
// CAST {
@group(0) @binding(3) var world_depth: texture_2d<f32>;
// How far the layer of glass drawn before this one is: 0 nothing there.
@group(0) @binding(4) var peel: texture_2d<f32>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) tint: vec4<f32>,
    // The figure it belongs to, for the light (several may overlap).
    @location(5) @interpolate(flat) who: u32,
}

@vertex
fn vs(v: In) -> Out {
    let p = posed(v);
    let z = dot(p.at, view.forward);
    let x = dot(p.at, view.right) / dot(view.right, view.right);
    let y = dot(p.at, view.up) / dot(view.up, view.up);
    // Rays go through pixel centre + jitter; move the picture the other way.
    let j = vec2<f32>(-2.0 * view.jitter.x / view.width, 2.0 * view.jitter.y / view.height);
    var o: Out;
    o.clip = vec4<f32>(x + j.x * z, y + j.y * z, 0.02, z);
    o.at = p.at;
    o.normal = p.normal;
    o.tangent = vec4<f32>(p.tangent, v.tangent.w);
    o.uv = v.uv;
    o.tint = v.tint;
    o.who = v.who;
    return o;
}

struct Seen {
    @location(0) colour: vec4<f32>,
    // Fine normal, and the smooth one (hair: along the strand).
    @location(1) normal: vec4<f32>,
    // Surface and figure, metal, how open to light, dents.
    @location(2) extra: vec4<f32>,
    @location(3) far: f32,
}

fn oct(n: vec3<f32>) -> vec2<f32> {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    return select((1.0 - abs(p.yx)) * s, p, n.z >= 0.0);
}

@fragment
fn fs(v: Out, @builtin(front_facing) front: bool) -> Seen {
    return seen(v, front, false);
}

// Glass in front of all that is solid: how solid it is goes where dents do.
@fragment
fn fs_glass(v: Out, @builtin(front_facing) front: bool) -> Seen {
    return seen(v, front, true);
}

fn seen(v: Out, front: bool, glass: bool) -> Seen {
    let c = textureSample(picture, smp, v.uv);
    let last = textureLoad(peel, vec2<i32>(v.clip.xy), 0).x;
    let fine = textureSample(relief, smp, v.uv * look.relief_repeat);
    let far = length(v.at);
    let behind = far > textureLoad(world_depth, vec2<i32>(v.clip.xy), 0).x;
    if (behind && (glass || view.through == 0.0) || !behind && !glass && look.glass > 0.0) {
        discard;
    }
    if (glass && far > last * 0.99999) {
        discard;
    }
    // Hair is nearly whole or nearly nothing: a wide faint edge breaks up
    // into dots. Brows are too fine for that.
    let solid = c.a * look.glass;
    let edge = select(min(c.a * 1.5, 1.0), smoothstep(0.15, 0.6, c.a), look.surface == 2u);
    let whole = select(edge, solid, look.glass > 0.0);
    if (look.cut != 0u && !glass && !keep(whole, v.clip.xy, view.frame)) {
        discard;
    }
    var n = normalize(v.normal);
    var t = normalize(v.tangent.xyz - n * dot(n, v.tangent.xyz) + vec3<f32>(1e-6));
    let b = cross(n, t) * v.tangent.w;
    if (!front && look.surface != 2u) {
        n = -n;
    }
    var m = n;
    var dent = 1.0;
    if (look.has_relief != 0u) {
        let e = (fine.xy * 2.0 - 1.0) * look.relief_depth;
        m = normalize(n + t * e.x + b * e.y);
        dent = mix(1.0, fine.z, min(look.relief_depth, 1.0));
    }
    var o: Seen;
    o.colour = vec4<f32>(c.rgb * look.colour * v.tint.rgb, look.rough * select(1.0, 0.3 + 0.7 * c.a, look.surface == 1u));
    o.normal = vec4<f32>(oct(m), oct(select(n, t, look.surface == 2u)));
    // The surface and which figure, as one whole number (exact in 16 bits
    // up to 2048: 8 surfaces, 256 figures).
    o.extra = vec4<f32>(f32(look.surface + 8u * v.who) + 1.0, look.metal + 2.0 * floor(look.glow * 8.0 + 0.5), v.tint.a, select(dent, solid, glass));
    o.far = select(far, -far, behind);
    return o;
}
// CAST }
