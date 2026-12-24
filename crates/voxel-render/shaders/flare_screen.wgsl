// The finished picture with drawn effects over it, and what an effect does
// to the whole picture: bending, smear, colour split, dimming, the impact
// frame, the flash and manga focus lines (src/flare.rs).

// `ScreenGpu` in src/flare.rs.
struct Screen {
    flash: vec4<f32>,
    ink: vec4<f32>,
    // a: where paper begins, brightness as seen.
    paper: vec4<f32>,
    lines: vec4<f32>,
    size: vec2<f32>,
    centre: vec2<f32>,
    // What the ink's alpha would hold is `impact`.
    impact: f32,
    dim: f32,
    blur: f32,
    split: f32,
    hole: f32,
    lines_seed: f32,
    bends: f32,
    // Sticks of `sticks` in use.
    count: f32,
    // The tone of bodies in the impact frame; a: whether they have one.
    bodies: vec4<f32>,
    // Effects keep their colours in it; bodies keep theirs while the rest dims.
    keep: f32,
    spare: f32,
    _b: vec2<f32>,
}

// `Look` in src/flare.rs.
struct Look {
    forward: vec3<f32>,
    depth_w: f32,
    right: vec3<f32>,
    depth_h: f32,
    up: vec3<f32>,
    _a: f32,
    jitter: vec2<f32>,
    size: vec2<f32>,
}

// A stick of a body: its ends, metres from the eye, and how far around it
// surfaces belong to the body.
struct Stick {
    a: vec4<f32>,
    b: vec4<f32>,
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var fx: texture_2d<f32>;
@group(0) @binding(3) var warp: texture_2d<f32>;
@group(0) @binding(4) var smooth_edge: sampler;
@group(0) @binding(5) var scene_depth: texture_2d<f32>;
@group(0) @binding(6) var<uniform> look: Look;
@group(0) @binding(7) var<storage, read> sticks: array<Stick>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    // Where paper begins.
    @location(0) @interpolate(flat) cut: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.cut = screen.paper.a;
    if (o.cut < 0.0 && screen.impact > 0.0) {
        // The picture's own middle brightness, from 144 places in it.
        var sum = 0.0;
        for (var k = 0; k < 144; k++) {
            let uv = (vec2<f32>(f32(k % 16), f32(k / 16)) + 0.5) / vec2<f32>(16.0, 9.0);
            sum += seen_bright(dimmed(textureSampleLevel(picture, smooth_edge, uv, 0.0).rgb, 1.0));
        }
        o.cut = sum / 144.0;
    }
    return o;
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
        for (var k = 0; k < i32(screen.count); k++) {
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

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);
const TAU: f32 = 6.2831853;

fn hash1(n: f32) -> f32 {
    var p = fract(n * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}

// `k`: how much of the dimming reaches it.
fn dimmed(c: vec3<f32>, k: f32) -> vec3<f32> {
    let dim = screen.dim * k;
    // Drained first, then dark, with a breath of blue: night in a drawing.
    let grey = dot(c, LUMA) * vec3<f32>(0.92, 0.97, 1.12);
    return mix(c, grey, min(dim * 1.15, 1.0)) * (1.0 - 0.82 * dim);
}

// The world behind the effects at a place in the picture.
fn behind(uv: vec2<f32>, k: f32) -> vec3<f32> {
    var c = vec3<f32>(0.0);
    if (screen.blur > 0.0) {
        let tall = vec2<f32>(screen.size.x / screen.size.y, 1.0);
        let off = (uv - screen.centre) * tall;
        let r = length(off);
        let reach = off / max(r, 1.0e-4) * screen.blur * smoothstep(0.02, 0.6, r) / tall;
        var sum = 0.0;
        for (var i = 0; i < 14; i++) {
            let far = f32(i) / 13.0;
            let w = 1.0 - 0.7 * far;
            c += textureSampleLevel(picture, smooth_edge, uv - reach * far, 0.0).rgb * w;
            sum += w;
        }
        c /= sum;
    } else {
        c = textureSampleLevel(picture, smooth_edge, uv, 0.0).rgb;
    }
    return dimmed(c, k);
}

fn seen_bright(c: vec3<f32>) -> f32 {
    return pow(max(dot(min(c, vec3<f32>(1.0)), LUMA), 0.0), 1.0 / 2.2);
}

// Wedges from the rim towards the middle, each with its own length, place
// and weight; `px` is pixels per unit (the picture's height).
fn wedges(at: vec2<f32>, count: f32, seed: f32, fat: f32, px: f32) -> f32 {
    let r = length(at);
    let turns = (atan2(at.y, at.x) / TAU + 0.5) * count;
    let i = floor(turns);
    var best = 0.0;
    for (var k = -1; k <= 1; k++) {
        let id = i + f32(k);
        let n = id - floor(id / count) * count;
        let h = vec3<f32>(hash1(n + seed), hash1(n * 1.7 + seed + 31.0), hash1(n * 2.3 + seed + 77.0));
        // Bundles: some stretches of the ring stay nearly empty.
        let crowd = hash1(floor(n / 5.0) + seed + 151.0);
        let mid = id + 0.5 + (h.x - 0.5) * 0.9;
        let off = abs(turns - mid) / count * TAU * r;
        let start = screen.hole * (0.85 + 0.9 * h.y * h.y + 0.35 * crowd);
        let grow = (0.12 + 0.88 * h.z * h.z) * fat * (0.45 + 0.8 * crowd);
        let hw = (r - start) * grow * TAU / count;
        best = max(best, clamp((hw - off) * px + 0.5, 0.0, 1.0) * step(0.0, hw));
    }
    return best;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let pos = in.pos;
    let at = vec2<i32>(pos.xy);
    var uv = pos.xy / screen.size;
    if (screen.bends > 0.0) {
        uv = clamp(uv + textureLoad(warp, at, 0).xy, vec2<f32>(0.0), vec2<f32>(1.0));
    }
    let drawn = textureLoad(fx, at, 0);
    var body = 0.0;
    if (screen.count > 0.0) {
        body = body_at(uv);
    }
    let reach = 1.0 - screen.spare * body;
    var c = behind(uv, reach) * (1.0 - drawn.a) + drawn.rgb;
    if (screen.split > 0.0) {
        // Red to one side and blue to the other, effects too.
        let o = vec2<f32>(screen.split * screen.size.y / screen.size.x, screen.split * 0.25);
        let here = pos.xy / screen.size;
        let a = textureSampleLevel(fx, smooth_edge, here + o, 0.0);
        let b = textureSampleLevel(fx, smooth_edge, here - o, 0.0);
        c.r = behind(uv + o, reach).r * (1.0 - a.a) + a.r;
        c.b = behind(uv - o, reach).b * (1.0 - b.a) + b.b;
    }
    c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));

    if (screen.impact > 0.0) {
        // The world's fine grain is smoothed away first, so that it falls
        // into flat shapes; drawn effects keep their own sharp edges.
        var wide = vec3<f32>(0.0);
        let o = 0.0035 * vec2<f32>(screen.size.y / screen.size.x, 1.0);
        for (var i = 0; i < 9; i++) {
            let k = vec2<f32>(f32(i % 3) - 1.0, f32(i / 3) - 1.0);
            wide += dimmed(textureSampleLevel(picture, smooth_edge, uv + k * o, 0.0).rgb, 1.0) / 9.0;
        }
        let flat_c = wide * (1.0 - drawn.a) + drawn.rgb;
        let l = seen_bright(flat_c) - in.cut;
        let g = clamp(length(vec2<f32>(dpdx(l), dpdy(l))), 1.0e-4, 0.25);
        var tone = mix(screen.ink.rgb, screen.paper.rgb, clamp(l / g + 0.5, 0.0, 1.0));
        if (screen.bodies.a > 0.0) {
            // A line of the other tone round them, or ink on ink would vanish.
            let off = vec2<f32>(screen.size.y / screen.size.x, 1.0) * 0.004;
            let near = max(
                max(body_at(uv + vec2<f32>(off.x, off.y)), body_at(uv + vec2<f32>(-off.x, off.y))),
                max(body_at(uv + vec2<f32>(off.x, -off.y)), body_at(uv - off)),
            );
            let own = seen_bright(screen.bodies.rgb);
            let ink_off = abs(seen_bright(screen.ink.rgb) - own);
            let paper_off = abs(seen_bright(screen.paper.rgb) - own);
            let other = select(screen.ink.rgb, screen.paper.rgb, paper_off > ink_off);
            tone = mix(tone, other, near * (1.0 - drawn.a));
            tone = mix(tone, screen.bodies.rgb, body * (1.0 - drawn.a));
        }
        // An ink line round solid effects, or white on white would vanish.
        let w = max(screen.size.y * 0.0022, 0.75);
        let e = vec4<f32>(
            textureSampleLevel(fx, smooth_edge, (pos.xy + vec2<f32>(w, w)) / screen.size, 0.0).a,
            textureSampleLevel(fx, smooth_edge, (pos.xy + vec2<f32>(-w, w)) / screen.size, 0.0).a,
            textureSampleLevel(fx, smooth_edge, (pos.xy + vec2<f32>(w, -w)) / screen.size, 0.0).a,
            textureSampleLevel(fx, smooth_edge, (pos.xy - vec2<f32>(w, w)) / screen.size, 0.0).a,
        );
        let step_in = max(max(e.x, e.y), max(e.z, e.w)) - min(min(e.x, e.y), min(e.z, e.w));
        let inked = mix(tone, screen.ink.rgb, smoothstep(0.4, 0.75, step_in));
        let own = tone * (1.0 - drawn.a) + drawn.rgb;
        c = mix(c, mix(inked, own, screen.keep), min(screen.impact, 1.0));
    }
    c = mix(c, screen.flash.rgb, clamp(screen.flash.a, 0.0, 1.0));
    if (screen.lines.a > 0.0) {
        let v = (pos.xy - screen.centre * screen.size) / screen.size.y;
        let seed = fract(screen.lines_seed * 0.618034) * 613.0;
        let w = max(wedges(v, 150.0, seed, 0.55, screen.size.y), wedges(v, 64.0, seed + 311.0, 0.32, screen.size.y));
        c = mix(c, screen.lines.rgb, w * clamp(screen.lines.a, 0.0, 1.0));
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
