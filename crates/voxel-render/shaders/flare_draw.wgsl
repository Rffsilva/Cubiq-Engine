// Drawn effects: every shape of voxel-flare's `Quad`, inked by formula so
// that its edges are one screen pixel sharp at any distance. Runs at the
// output's resolution, after tonemapping (src/flare.rs).
//
// Rules the shapes keep: noise depends on uv, seed and time only, so it
// never swims when the camera moves; every shape has a true inside distance
// `d` (in shares of the shape), from which edge, outline and glow follow.

struct Quad {
    corner: array<vec4<f32>, 4>,
    uv: array<vec2<f32>, 4>,
    core: vec4<f32>,
    body: vec4<f32>,
    edge: vec4<f32>,
    eaten: f32,
    rough: f32,
    cells: f32,
    time: f32,
    width: f32,
    points: f32,
    twist: f32,
    outline: f32,
    soft: f32,
    add: f32,
    warp: f32,
    aspect: f32,
    shape: u32,
    flags: u32,
    seed: f32,
    depth: f32,
}

// `Look` in src/flare.rs.
struct Look {
    forward: vec3<f32>,
    // The depth picture's size, texels.
    depth_w: f32,
    // Scaled by the tangents of half the angles of view, like Frame's.
    right: vec3<f32>,
    depth_h: f32,
    up: vec3<f32>,
    // Share of the picture's breadth it is drawn at.
    coarse: f32,
    jitter: vec2<f32>,
    size: vec2<f32>,
}

@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var<storage, read> quads: array<Quad>;
@group(0) @binding(2) var scene_depth: texture_2d<f32>;

const GLOW: u32 = 0u;
const DISC: u32 = 1u;
const RING: u32 = 2u;
const STAR: u32 = 3u;
const FLAME: u32 = 4u;
const SMOKE: u32 = 5u;
const STREAK: u32 = 6u;
const SLASH: u32 = 7u;
const TRAIL: u32 = 8u;
const BEAM: u32 = 9u;
const BOLT: u32 = 10u;
const SHARD: u32 = 11u;
const ORB: u32 = 12u;
const CRACK: u32 = 13u;
const LINES: u32 = 14u;
const GLEAM: u32 = 15u;
const SPRAY: u32 = 16u;
const BUBBLE: u32 = 17u;
const CURTAIN: u32 = 18u;
const CRUST: u32 = 19u;
const POOL: u32 = 20u;

// Bits of `flags`.
const ON_TOP: u32 = 1u;
const REAL: u32 = 2u;

const TAU: f32 = 6.2831853;
// Nothing thinner than this many pixels is drawn: it fades instead.
const THIN: f32 = 2.5;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    // Metres from the eye.
    @location(0) at: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) seen: f32,
    @location(3) @interpolate(flat) index: u32,
    // Which way is up in the drawing, and the shape's breadth in metres.
    @location(4) @interpolate(flat) light: vec2<f32>,
    @location(5) @interpolate(flat) breadth: f32,
}

fn to_clip(p: vec3<f32>) -> vec4<f32> {
    let z = dot(p, look.forward);
    let x = dot(p, look.right) / dot(look.right, look.right);
    let y = dot(p, look.up) / dot(look.up, look.up);
    // Cut off 5 cm before the eye; nothing else uses this depth.
    return vec4<f32>(x, y, z - 0.05, z);
}

fn on_screen(p: vec3<f32>) -> vec2<f32> {
    let c = to_clip(p);
    return c.xy / max(c.w, 0.05) * 0.5 * look.size * look.coarse;
}

@vertex
fn vs_main(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VsOut {
    var order = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let k = order[v];
    let c = quads[i].corner[k];
    var p = c.xyz;
    var seen = c.w;
    let shape = quads[i].shape;
    // Thin things far away keep a breadth that pixels can show.
    if (shape == STREAK || (shape >= SLASH && shape <= BOLT)) {
        let q = quads[i].corner[3u - k].xyz;
        let s = distance(on_screen(p), on_screen(q));
        if (s > 0.02 && s < THIN) {
            let mid = (p + q) * 0.5;
            p = mid + (p - mid) * (THIN / s);
            seen *= sqrt(s / THIN);
        }
    }
    let across = quads[i].corner[1].xyz - quads[i].corner[0].xyz;
    let along = quads[i].corner[3].xyz - quads[i].corner[0].xyz;
    var light = vec2<f32>(across.y / max(length(across), 1.0e-4), along.y / max(length(along), 1.0e-4));
    // Seen from above there is no up: light the drawing's own top.
    light += vec2<f32>(0.0, 0.05);
    var o: VsOut;
    o.pos = to_clip(p);
    if (quads[i].eaten >= 1.0 && quads[i].warp <= 0.0) {
        o.pos = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    }
    o.at = p;
    o.uv = quads[i].uv[k];
    o.seen = seen;
    o.index = i;
    o.light = normalize(light);
    o.breadth = min(length(across), length(along));
    return o;
}

// Noise ---------------------------------------------------------------

fn hash1(n: f32) -> f32 {
    var p = fract(n * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}

fn hash21(q: vec2<f32>) -> f32 {
    var p = fract(vec3<f32>(q.xyx) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x);
    let b = mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x);
    return mix(a, b, u.y);
}

// Two octaves, turned against each other so no grid shows; about 0.1 to 0.9.
fn noise2(p: vec2<f32>) -> f32 {
    let q = vec2<f32>(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y) * 2.03 + 17.7;
    return noise(p) * 0.68 + noise(q) * 0.32;
}

// Along a line, joined smoothly.
fn wave1(x: f32, seed: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    return mix(hash1(i + seed), hash1(i + 1.0 + seed), f * f * (3.0 - 2.0 * f));
}

// Along a line, joined by straight strokes: a zigzag of hands, not machines.
fn zig(x: f32, seed: f32) -> f32 {
    let i = floor(x);
    return mix(hash1(i + seed), hash1(i + 1.0 + seed), x - i) - 0.5;
}

fn turn(p: vec2<f32>, a: f32) -> vec2<f32> {
    let s = sin(a);
    let c = cos(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

// Edges ---------------------------------------------------------------

// How much of this pixel lies where d > 0: an edge exactly one pixel wide.
fn aa(d: f32) -> f32 {
    return clamp(d / max(length(vec2<f32>(dpdx(d), dpdy(d))), 1.0e-6) + 0.5, 0.0, 1.0);
}

// The same where d jumps between cells and its slope is known: `px` is
// pixels per unit of d.
fn aa_px(d: f32, px: f32) -> f32 {
    return clamp(d * px + 0.5, 0.0, 1.0);
}

struct Ink {
    // Colour and opacity.
    c: vec4<f32>,
    // How far inside the outline, shares of the shape.
    d: f32,
    // Opacity of its own besides the edge.
    a: f32,
}

// Flat bands of colour: h 0 at the rim to 1 at the heart.
fn bands(q: Quad, h: f32, body_at: f32, core_at: f32) -> vec4<f32> {
    let s = 0.22;
    let b = mix(aa(h - body_at), smoothstep(body_at - s, body_at + s, h), q.soft);
    let c = mix(aa(h - core_at), smoothstep(core_at - s, core_at + s, h), q.soft);
    return mix(mix(q.edge, q.body, b), q.core, c);
}

// What noise leaves of a shape: above 0 stays.
fn left_over(n: f32, eaten: f32) -> f32 {
    return clamp((n - 0.16) / 0.68, 0.0, 1.0) - select(-1.0, mix(-0.02, 1.04, eaten), eaten > 0.0);
}

fn cells_of(q: Quad, usual: f32) -> f32 {
    return select(usual, q.cells, q.cells > 0.0);
}

// The outline pushed in and out by noise.
fn roughen(q: Quad, p: vec2<f32>, seed: f32, cells: f32, amount: f32) -> vec2<f32> {
    let n = vec2<f32>(noise2(p * cells + seed), noise2(p * cells + seed + 41.3)) - 0.5;
    return p + n * q.rough * amount;
}

// Shapes --------------------------------------------------------------
// (flare_shapes.wgsl drawn, flare_real.wgsl lifelike)

// The part of a pixel in front of the world. The scene's depth is a coarser
// picture: each of the four nearest texels says yes or no for the plane of
// this quad at its own ray, and the answers are blended, so silhouettes stay
// crisp without stairs. `melt`: metres over which the shape sinks in.
fn in_front(at: vec3<f32>, slope: vec3<f32>, frag: vec2<f32>, melt: f32, lift: f32) -> f32 {
    let size = vec2<f32>(look.depth_w, look.depth_h);
    let px = frag / (look.size * look.coarse) * size - 0.5 - look.jitter;
    let base = floor(px);
    let f = px - base;
    let k = dot(slope, at);
    let mine = length(at);
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let c = clamp(base + o, vec2<f32>(0.0), size - 1.0);
        let t = textureLoad(scene_depth, vec2<i32>(c), 0).x;
        let uv = (c + 0.5 + look.jitter) / size;
        let ray = normalize(look.forward + look.right * (uv.x * 2.0 - 1.0) + look.up * (1.0 - uv.y * 2.0));
        // Edge-on planes run away to infinity: stay near this pixel's own.
        let g = dot(slope, ray);
        let here = clamp(select(mine, k / g, abs(g) > 1.0e-4), mine * 0.9, mine * 1.1);
        let gap = t - here + lift;
        let w = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
        sum += w * select(step(0.0, gap), smoothstep(0.0, 1.0, gap / max(melt, 1.0e-3)), melt > 0.0);
    }
    // Four yes-or-no answers make a ramp a texel wide; steepen it.
    return select(smoothstep(0.2, 0.8, sum), sum, melt > 0.0);
}

struct Inked {
    colour: vec4<f32>,
    push: vec2<f32>,
}

fn draw(in: VsOut) -> Inked {
    let q = quads[in.index];
    let ink = shape(q, in.uv, in.light);
    let far = length(in.at);
    // The plane of the quad, from how the place changes over a pixel.
    let slope = normalize(cross(dpdx(in.at), dpdy(in.at)) + vec3<f32>(1.0e-20));

    var a = ink.a * ink.c.a * clamp(in.seen, 0.0, 1.0);
    if ((q.flags & ON_TOP) == 0u && a > 0.0) {
        var melt = 0.0;
        if (q.shape == GLOW || q.shape == SMOKE || q.shape == FLAME || q.shape == ORB || q.shape == SPRAY) {
            melt = clamp(in.breadth * 0.18, 0.02, 1.2);
        }
        // Cracks and rings lie on a ground of voxels: over its unevenness.
        var lift = 0.02 + far * 0.002;
        if (q.shape == CRACK) {
            lift += 0.12;
        }
        a *= in_front(in.at, slope, in.pos.xy, melt, lift);
    }
    var o: Inked;
    o.colour = vec4<f32>(ink.c.rgb * a, a * (1.0 - clamp(q.add, 0.0, 1.0)));

    // Bending: away from the middle, strongest inside the drawing.
    o.push = vec2<f32>(0.0);
    if (q.warp > 0.0) {
        let u = quads[in.index].corner[1].xyz - quads[in.index].corner[0].xyz;
        let v = quads[in.index].corner[3].xyz - quads[in.index].corner[0].xyz;
        let p = in.uv * 2.0 - 1.0;
        let r = length(p);
        var way = p / max(r, 1.0e-3);
        var much = smoothstep(1.0, 0.75, r) * smoothstep(0.0, 0.5, r);
        if (q.shape == FLAME || q.shape == SMOKE || q.shape == TRAIL || q.shape == BEAM) {
            // Hot air: the push wavers upward.
            let h = vec2<f32>(in.uv.x * 3.0, in.uv.y * 3.0 - q.time * 1.7) + q.seed * 0.37;
            way = vec2<f32>(noise2(h * 1.5), noise2(h * 1.5 + 9.1)) * 2.0 - 1.0;
            much = smoothstep(1.0, 0.5, abs(p.x)) * smoothstep(1.0, 0.6, abs(p.y));
        }
        if (q.shape == RING) {
            let hw = max(q.width, 0.05);
            much = exp(-pow((r - (1.0 - hw * 0.5)) / (hw * 0.5 + 0.05), 2.0)) * smoothstep(1.0, 0.9, r);
        }
        let push = (normalize(u + 1.0e-9) * way.x + normalize(v + 1.0e-9) * way.y) * q.warp;
        let z = max(dot(in.at, look.forward), 0.05);
        let s = vec2<f32>(dot(push, look.right) / dot(look.right, look.right), -dot(push, look.up) / dot(look.up, look.up));
        var shown = clamp(in.seen, 0.0, 1.0);
        if (q.flags & ON_TOP) == 0u {
            shown *= in_front(in.at, slope, in.pos.xy, 0.0, 0.05 + far * 0.002);
        }
        // Read back from where the picture came: the other way.
        o.push = -s * 0.5 / z * much * shown * (1.0 - clamp(q.eaten, 0.0, 1.0));
    }
    return o;
}

struct Both {
    @location(0) colour: vec4<f32>,
    @location(1) push: vec2<f32>,
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let i = draw(in);
    if (max(i.colour.a, max(i.colour.r, max(i.colour.g, i.colour.b))) < 0.002) {
        discard;
    }
    return i.colour;
}

@fragment
fn fs_warp(in: VsOut) -> Both {
    let i = draw(in);
    return Both(i.colour, i.push);
}
