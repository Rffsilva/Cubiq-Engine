// A painted picture in the world's place (voxel_flare::Painting), laid over
// the world's own before drawn effects, behind the bodies that stay
// (src/flare.rs). flare_body.wgsl comes with it.

// `PaintGpu` in src/flare.rs.
struct Paint {
    // a: which picture (voxel_flare::Paint).
    core: vec4<f32>,
    // a: 1 when the world is not in the picture at all.
    body: vec4<f32>,
    // a: how far it has opened, 0 to 1.
    edge: vec4<f32>,
    size: vec2<f32>,
    centre: vec2<f32>,
    // The way things move: right and up.
    way: vec2<f32>,
    eaten: f32,
    fade: f32,
    time: f32,
    seed: f32,
    points: f32,
    rough: f32,
    hole: f32,
    // Sticks of `sticks` in use.
    count: f32,
    _b: vec2<f32>,
}

@group(0) @binding(0) var<uniform> paint: Paint;
@group(0) @binding(1) var<uniform> look: Look;
@group(0) @binding(2) var<storage, read> sticks: array<Stick>;
@group(0) @binding(3) var scene_depth: texture_2d<f32>;

fn stick_count() -> i32 {
    return i32(paint.count);
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

const TAU: f32 = 6.2831853;

fn h1(n: f32) -> f32 {
    var p = fract(n * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}

fn h2(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(h2(i), h2(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(h2(i + vec2<f32>(0.0, 1.0)), h2(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

fn cloud(p0: vec2<f32>) -> f32 {
    var p = p0;
    var sum = 0.0;
    var w = 0.5;
    for (var i = 0; i < 4; i++) {
        sum += noise(p) * w;
        p = vec2<f32>(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + 17.3;
        w *= 0.5;
    }
    return sum / 0.9375;
}

// A drawn edge at 0, one pixel sharp; `v` grows by `slope` a pixel.
fn cut(v: f32, slope: f32) -> f32 {
    return clamp(v / max(slope, 1.0e-5) + 0.5, 0.0, 1.0);
}

// One ring of wedges with their tips towards the middle. x: how much of a
// wedge is here, y: its number between 0 and 1.
fn burst_ring(v: vec2<f32>, n: f32, seed: f32, start: f32, fat: f32, px: f32) -> vec2<f32> {
    let r = length(v);
    // Hands shake: the rays bend a little.
    let bend = (noise(vec2<f32>(r * 5.0 + seed, seed)) - 0.5) * 0.012 * paint.rough;
    let turns = (atan2(v.y, v.x) / TAU + 0.5 + bend) * n;
    let i = floor(turns);
    var best = vec2<f32>(0.0);
    for (var k = -1; k <= 1; k++) {
        let id = i + f32(k);
        let m = id - floor(id / n) * n;
        let a = h1(m * 1.31 + seed);
        let b = h1(m * 2.17 + seed + 41.0);
        let c = h1(m * 3.71 + seed + 97.0);
        let off = abs(turns - (id + 0.5 + (a - 0.5) * 0.8)) / n * TAU * r;
        let from_r = start * (0.55 + 1.3 * b);
        let wide = (r - from_r) * TAU / n * fat * (0.1 + 0.9 * c * c);
        // Dry bristles along both sides.
        let dry = (noise(vec2<f32>(r * 9.0, m * 7.0 + turns * 26.0)) - 0.5) * wide * 0.5 * paint.rough;
        let here = cut(wide + dry - off, px) * step(0.0, wide);
        if (here > best.x) {
            best = vec2<f32>(here, a);
        }
    }
    return best;
}

fn burst(v: vec2<f32>, px: f32) -> vec3<f32> {
    let s = paint.seed;
    let n = select(paint.points, 44.0, paint.points <= 0.0);
    let r = length(v);
    var c = paint.body.rgb;
    // Darker towards the rim, in two flat steps with ragged borders.
    let wob = (cloud(v * 4.0 + s) - 0.5) * 0.5 * paint.rough;
    c = mix(c, mix(paint.body.rgb, paint.edge.rgb, 0.4), cut(r + wob - 0.62, px * 3.0));
    let hole = max(paint.hole, 0.02);
    let deep = burst_ring(v, n * 0.6, s + 13.0, hole * 0.9, 0.9, px);
    c = mix(c, paint.edge.rgb, deep.x * 0.9);
    let mid = burst_ring(v, n, s, hole * 0.6, 0.62, px);
    c = mix(c, mix(paint.body.rgb, paint.core.rgb, 0.35 + 0.3 * mid.y), mid.x);
    let hot = burst_ring(v, n * 1.4, s + 71.0, hole * 0.35, 0.34, px);
    c = mix(c, paint.core.rgb, hot.x);
    // The blaze in the middle.
    let ray = burst_ring(v, 23.0, s + 5.0, 0.0, 1.0, px).y;
    let blaze = hole * (0.5 + 0.35 * ray + 0.3 * (noise(v * 14.0 + s) - 0.5) * paint.rough);
    c = mix(c, mix(paint.body.rgb, paint.core.rgb, 0.6), cut(blaze * 1.35 - r, px * 2.0) * 0.8);
    c = mix(c, paint.core.rgb, cut(blaze - r, px * 2.0));
    return c;
}

// Streaks along x that race by. `rows`: how many beside each other over the
// picture's height.
fn streaks(x: f32, y: f32, rows: f32, seed: f32, fat: f32, long: f32, speed: f32, px: f32) -> f32 {
    let row = floor(y * rows);
    var best = 0.0;
    for (var k = -1; k <= 1; k++) {
        let n = row + f32(k);
        let a = h1(n + seed);
        let run = x / (long * (0.6 + 0.9 * h1(n * 1.7 + seed + 9.0))) + paint.time * speed * (0.75 + 0.5 * a) + a * 57.0;
        let cell = floor(run);
        let b = h2(vec2<f32>(cell + 0.5, n + seed));
        if (b > 0.62) {
            continue;
        }
        let at = (run - cell) * 2.0 - 1.0;
        // Blunt in front, a long thin tail behind.
        let body = pow(clamp(1.0 - at * at, 0.0, 1.0), 0.8) * mix(0.35, 1.0, smoothstep(1.0, -0.6, at));
        let half = fat / rows * (0.15 + 0.85 * b / 0.62) * body;
        let off = abs(y - (n + 0.5 + (a - 0.5) * 0.7) / rows);
        best = max(best, cut(half - off, px) * smoothstep(0.0, px * 1.5, half));
    }
    return best;
}

fn lines(p: vec2<f32>, px: f32) -> vec3<f32> {
    let s = floor(paint.seed) % 613.0;
    let n = select(paint.points, 46.0, paint.points <= 0.0);
    // Bands of tone far behind.
    let wave = noise(vec2<f32>(p.x * 0.5 + paint.time * 1.4, p.y * 7.0 + s)) * 0.6
        + noise(vec2<f32>(p.x * 0.9 + paint.time * 2.6, p.y * 19.0 + s)) * 0.4;
    var c = mix(paint.edge.rgb, paint.body.rgb, 0.45 + 0.55 * cut(wave - 0.34, px * 5.0));
    c = mix(c, mix(paint.body.rgb, paint.core.rgb, 0.3), cut(wave - 0.62, px * 5.0));
    // The hotter towards the middle of the picture, the more light.
    let y = abs(p.y);
    let clear = smoothstep(paint.hole * 0.25, max(paint.hole, 0.05), y);
    c = mix(c, paint.edge.rgb, streaks(p.x, p.y, n * 0.45, s + 7.0, 0.42, 1.5, 2.2, px));
    c = mix(c, mix(paint.body.rgb, paint.core.rgb, 0.6), streaks(p.x, p.y, n, s + 31.0, 0.3, 1.1, 3.4, px) * (0.35 + 0.65 * clear));
    c = mix(c, paint.core.rgb, streaks(p.x, p.y, n * 1.7, s + 83.0, 0.2, 0.9, 5.0, px) * (0.25 + 0.75 * clear));
    return c;
}

// `p`: x across, y the way sparks rise.
fn embers(p: vec2<f32>, px: f32) -> vec3<f32> {
    let s = floor(paint.seed) % 613.0;
    let t = paint.time;
    // Tongues of fire: noise pulled long, that climbs and bends.
    let sway = (noise(vec2<f32>(p.x * 2.0 + s, p.y * 1.5 - t * 1.1)) - 0.5) * 0.35 * (0.3 + paint.rough);
    let q = vec2<f32>((p.x + sway) * 4.2, p.y * 1.7 - t * 1.5) + s;
    let high = cloud(q) * 1.05 - (p.y + 0.5) * 0.72;
    var c = paint.edge.rgb * (0.55 + 0.45 * smoothstep(0.7, -0.5, p.y));
    c = mix(c, mix(paint.edge.rgb, paint.body.rgb, 0.35), cut(high + 0.2, px * 4.0));
    c = mix(c, paint.body.rgb, cut(high - 0.04, px * 4.0));
    c = mix(c, mix(paint.body.rgb, paint.core.rgb, 0.75), cut(high - 0.3, px * 4.0));
    // Sparks, three depths of them.
    let n = select(paint.points, 9.0, paint.points <= 0.0);
    for (var k = 0; k < 3; k++) {
        let f = f32(k);
        let cells = n * (1.0 - 0.27 * f);
        let shift = vec2<f32>(f * 3.7 + s, -t * (0.45 + 0.35 * f));
        let g = p * cells + shift * cells;
        let cell = floor(g);
        let a = h2(cell + f * 19.0);
        let b = h2(cell + 7.7 + f * 31.0);
        if (b > 0.55) {
            continue;
        }
        let wind = vec2<f32>(sin(t * (1.5 + 2.0 * a) + a * 40.0) * 0.1, 0.0);
        let off = g - cell - (vec2<f32>(0.3 + 0.4 * a, 0.3 + 0.4 * h1(b * 91.0)) + wind);
        // A little longer than broad, along its way.
        let d = length(off * vec2<f32>(1.35, 0.8));
        let size = (0.045 + 0.07 * a * a) * (0.6 + 0.4 * sin(t * (5.0 + 9.0 * b) + a * 60.0));
        // Gone before the border of its cell.
        let near = max(1.0 - length(off) / 0.2, 0.0);
        let glow = near * near * size * 6.0;
        c += paint.body.rgb * glow;
        c = mix(c, paint.core.rgb, cut(size - d, px * cells));
    }
    return c;
}

fn brush(p: vec2<f32>, px: f32) -> vec3<f32> {
    let s = floor(paint.seed) % 613.0;
    let bend = (noise(vec2<f32>(p.x * 0.8 + s, p.y * 0.8)) - 0.5) * 0.5;
    let y = p.y + bend * (0.2 + paint.rough);
    let x = p.x + paint.time * 0.35;
    let n = select(paint.points, 7.0, paint.points <= 0.0);
    // Bristles: fine lines that run with the stroke and break off.
    let hair = noise(vec2<f32>(x * 1.6, y * 130.0 + s)) * 0.6 + noise(vec2<f32>(x * 4.0, y * 51.0 + s)) * 0.4;
    var c = mix(paint.body.rgb, paint.edge.rgb, 0.55 * cut(hair - 0.6, px * 60.0));
    for (var k = 0; k < 3; k++) {
        let f = f32(k);
        let v = y * n * (0.7 + 0.25 * f) + f * 0.37 + s;
        let id = floor(v);
        let a = h1(id * 1.9 + f * 53.0 + s);
        let side = abs(v - id - 0.5);
        // Where the brush was set down and where it ran dry.
        let run = x * (0.5 + 0.4 * a) + a * 13.0;
        let wet = noise(vec2<f32>(run * 1.3, id * 3.1 + f * 7.0));
        let ink = wet * 1.25 - 0.32 - side * 0.55 - (hair - 0.5) * (0.45 + 0.75 * paint.rough) * smoothstep(0.75, 0.35, wet);
        var tone = paint.edge.rgb;
        if (k == 1) {
            tone = mix(paint.body.rgb, paint.core.rgb, 0.35);
        } else if (k == 2) {
            tone = paint.core.rgb;
        }
        let less = select(0.0, 0.2, k == 2);
        c = mix(c, tone, cut(ink - less, px * 9.0));
    }
    return c;
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / paint.size;
    let px = 1.0 / paint.size.y;
    let tall = paint.size.x * px;
    // Shares of the picture's height from the middle of the picture, and
    // from the place it bursts from; up is up.
    let mid = (uv - 0.5) * vec2<f32>(tall, -1.0);
    let v = (uv - paint.centre) * vec2<f32>(tall, -1.0);
    let way = paint.way;
    let along = vec2<f32>(dot(mid, way), dot(v, vec2<f32>(-way.y, way.x)));
    let up = vec2<f32>(dot(mid, vec2<f32>(way.y, -way.x)), dot(mid, way));
    var c = paint.body.rgb;
    switch u32(paint.core.a + 0.5) {
        case 0u: { c = burst(v, px); }
        case 1u: { c = lines(along, px); }
        case 2u: { c = embers(up, px); }
        case 3u: { c = brush(along, px); }
        default: {}
    }
    c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));

    if (paint.body.a > 0.5) {
        // Only those who stay are in the picture, on black. Their half
        // covered rim lets nothing through: a thin dark line, never a halo.
        return vec4<f32>(c * (1.0 - alone(uv)), 0.0);
    }
    var cover = paint.fade;
    if (paint.edge.a < 1.0) {
        // Opens like an iris, torn at the rim.
        let far = max(paint.centre, 1.0 - paint.centre) * vec2<f32>(tall, 1.0);
        let r = length(v);
        let turn = atan2(v.y, v.x);
        let tear = noise(vec2<f32>(cos(turn), sin(turn)) * 6.0 + paint.seed) - 0.5;
        let rim = paint.edge.a * length(far) * (1.0 + 0.35 * tear * paint.rough) + 0.06 * paint.edge.a * tear;
        cover *= cut(rim - r, px);
        c = mix(paint.core.rgb, c, cut(rim - 0.012 - r, px));
    }
    if (paint.eaten > 0.0) {
        let left = cloud(vec2<f32>(along.x * 2.5, along.y * 6.0) + paint.seed) * 0.8 + 0.1 - paint.eaten;
        cover *= cut(left, px * 5.0);
        c = mix(paint.core.rgb, c, cut(left - 0.02, px * 5.0));
    }
    cover *= 1.0 - body_at(uv);
    return vec4<f32>(c * cover, cover);
}

// How much of this pixel shows anything at all: the depth picture is empty
// but for those who stay. Four texels blended, as `body_at`.
fn alone(uv: vec2<f32>) -> f32 {
    let size = vec2<f32>(look.depth_w, look.depth_h);
    let px = uv * size - 0.5 - look.jitter;
    let base = floor(px);
    let f = px - base;
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let c = clamp(base + o, vec2<f32>(0.0), size - 1.0);
        let t = textureLoad(scene_depth, vec2<i32>(c), 0).x;
        sum += mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y) * select(0.0, 1.0, t < 1.0e8);
    }
    return smoothstep(0.0, 0.6, sum);
}
