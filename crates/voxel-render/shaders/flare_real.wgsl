// The lifelike look (`look real` in the language, REAL in a quad's flags):
// the same shapes as light, smoke and water really are. No outline, no flat
// bands; edges melt. Every drawing makes its own opacity (d = 1) and is gone
// before it reaches the rim of its quad.

// Four octaves, each turned; about 0.15 to 0.85.
fn fbm(p0: vec2<f32>) -> f32 {
    var p = p0;
    var sum = 0.0;
    var a = 0.5;
    for (var i = 0; i < 4; i++) {
        sum += a * noise(p);
        p = vec2<f32>(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y) * 2.07 + 19.1;
        a *= 0.52;
    }
    return sum * 1.07;
}

// Thin bright veins where noise crosses its middle.
fn ridge(p: vec2<f32>) -> f32 {
    let a = 1.0 - abs(noise(p) * 2.0 - 1.0);
    let b = 1.0 - abs(noise(vec2<f32>(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y) * 2.1 + 31.0) * 2.0 - 1.0);
    return a * a * 0.65 + b * b * 0.35;
}

// Glowing things: 0 dark rim, 0.5 the main colour, 1 the white-hot heart.
fn hot(q: Quad, i: f32) -> vec3<f32> {
    let k = clamp(i, 0.0, 1.0);
    let c = mix(q.edge.rgb, q.body.rgb, smoothstep(0.05, 0.5, k));
    return mix(c, q.core.rgb, smoothstep(0.5, 0.95, k));
}

fn real_flame(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let t = q.time;
    let tall = max(q.aspect, 0.6);
    let x = uv.x * 2.0 - 1.0;
    let y = uv.y;
    // Hot air drags it up and rolls it over: more the higher it is.
    let flow = vec2<f32>(x * 1.1 + s, y * tall * 1.25 - t * 1.7);
    let bend = vec2<f32>(fbm(flow * 1.3), fbm(flow * 1.3 + 17.3)) - 0.5;
    let wild = 0.7 + 0.8 * q.rough;
    let px = x + bend.x * (0.25 + 1.25 * y) * wild;
    let py = y + bend.y * 0.35 * y;
    // Sheets of fire: stretched tongues with dark air between them.
    let sheet = fbm(vec2<f32>(px * 2.6 + s * 1.7, py * tall * 1.1 - t * 2.4));
    let vein = ridge(vec2<f32>(px * 3.4 + s, py * tall * 1.3 - t * 2.9));
    let breadth = 0.78 * sqrt(clamp(py * 5.0 + 0.12, 0.0, 1.0)) * pow(max(1.0 - py, 0.0), 0.62);
    let inside = 1.0 - abs(px) / max(breadth, 0.02);
    var heat = inside * 1.25 - (0.72 - sheet) * (0.5 + 2.1 * py) - q.eaten * 1.5;
    heat *= smoothstep(1.0, 0.8, abs(x)) * smoothstep(1.0, 0.86, y) * smoothstep(0.0, 0.05, y);
    let i = smoothstep(0.0, 0.9, heat);
    let a = smoothstep(0.02, 0.34, heat) * (0.62 + 0.38 * vein);
    let glow = i * (0.62 + 0.55 * vein) + 0.12 * (1.0 - y);
    return Ink(vec4<f32>(hot(q, glow), q.body.a), 1.0, a);
}

// Haze: smoke so soft that only its large shapes show, at a third the cost.
fn real_haze(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let r = length(p);
    if (r >= 1.0) {
        return Ink(q.body, 1.0, 0.0);
    }
    let at = p * cells_of(q, 2.2) * 0.75 + s;
    let t = q.time * 0.12;
    let z = at + (noise(at * 1.3 + t) - 0.5) * (0.9 + 1.2 * q.rough);
    let n = noise(z * 1.6 + 7.0) * 0.6 + noise(z * 3.4 - t) * 0.3 + noise(z * 7.1 + 3.0) * 0.14;
    let thick = (1.0 - r) * 1.3 + (n - 0.5) * 0.85 - 0.12 - q.eaten * 1.1;
    let lit = clamp(0.45 + (n - 0.5) * 0.9 + 0.3 * dot(p, light), 0.0, 1.0);
    var c = mix(q.edge.rgb, q.body.rgb, smoothstep(0.1, 0.55, lit));
    c = mix(c, q.core.rgb, smoothstep(0.55, 1.0, lit));
    let a = (1.0 - exp(-max(thick, 0.0) * mix(3.2, 0.9, q.soft))) * smoothstep(1.0, 0.72, r);
    return Ink(vec4<f32>(c, q.body.a), 1.0, a * (1.0 - 0.6 * q.eaten));
}

fn real_smoke(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    if (q.soft > 0.6) {
        return real_haze(q, p, s, light);
    }
    let t = q.time * 0.12;
    let cells = cells_of(q, 2.2);
    let r = length(p);
    // Where even the thickest noise (fbm at most 1.04) leaves nothing.
    if (r >= 1.0 || (1.0 - r) * 1.3 + 0.47 - q.eaten * 1.1 <= 0.0) {
        return Ink(q.body, 1.0, 0.0);
    }
    let at = p * cells * 0.75 + s;
    let roll = vec2<f32>(fbm(at + t), fbm(at + 23.7 - t)) - 0.5;
    let z = at + roll * (0.9 + 1.2 * q.rough);
    // Billows: rounded tops, sharp creases, like a cauliflower.
    let bill = 1.0 - ridge(z * 1.15);
    let n = fbm(z * 1.6 + 7.0);
    let high = (1.0 - r) * 1.3 + (n - 0.5) * 0.85 + (bill - 0.6) * 0.32;
    let thick = high - 0.12 - q.eaten * 1.1;
    if (thick <= 0.0) {
        return Ink(q.body, 1.0, 0.0);
    }
    // The side towards the light: how much it falls that way.
    let step = light * 0.16;
    let z2 = (p + step) * cells * 0.75 + s + roll * (0.9 + 1.2 * q.rough);
    let high2 = (1.0 - length(p + step)) * 1.3 + (fbm(z2 * 1.6 + 7.0) - 0.5) * 0.85 + (0.4 - ridge(z2 * 1.15)) * 0.32;
    let lit = clamp(0.5 + (high - high2) * 1.35 + 0.22 * dot(p, light), 0.0, 1.0);
    var c = mix(q.edge.rgb, q.body.rgb, smoothstep(0.1, 0.55, lit));
    c = mix(c, q.core.rgb, smoothstep(0.55, 1.0, lit));
    let gone = smoothstep(1.0, 0.72, r);
    let a = (1.0 - exp(-max(thick, 0.0) * mix(3.2, 0.9, q.soft))) * gone;
    return Ink(vec4<f32>(c, q.body.a), 1.0, a * (1.0 - 0.6 * q.eaten));
}

// A rolling ball of fire: smoke whose creases burn.
fn real_ball(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 2.4);
    let r = length(p);
    let at = p * cells * 0.8 + s;
    let roll = vec2<f32>(fbm(at - q.time * 0.35), fbm(at + 11.9 + q.time * 0.3)) - 0.5;
    let z = at + roll * 1.7;
    let crease = ridge(z * 1.2);
    let n = fbm(z * 1.7 + 5.0);
    let high = (1.0 - r) * 1.3 + (n - 0.5) * (0.8 + 0.6 * q.rough) - 0.1;
    let a = smoothstep(0.0, 0.28, high) * smoothstep(1.0, 0.8, r);
    let i = (0.42 + 0.62 * n + 0.45 * crease * (1.0 - q.eaten)) * (0.55 + 0.6 * (1.0 - r)) - q.eaten * 0.75;
    return Ink(vec4<f32>(hot(q, i), q.body.a), 1.0, a * (1.0 - smoothstep(0.55, 1.0, q.eaten)));
}

fn real_glow(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let r = length(p) / max(1.0 - q.eaten, 1.0e-3);
    let far = sq(max(1.0 - r * r, 0.0));
    let g = far * (0.22 / (0.04 + r * r * 3.0)) * 0.18;
    let flicker = 1.0 - q.rough * 0.3 * wave1(q.time * 14.0, s);
    let k = clamp(g * flicker, 0.0, 1.0);
    return Ink(vec4<f32>(hot(q, 0.25 + k * 0.9), q.body.a), 1.0, k);
}

// A flash: a blinding heart and faint uneven rays, as a lens sees it.
fn real_flash(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let r = length(p);
    let turns = atan2(p.y, p.x) / TAU + 0.5;
    let n = max(or_usual(q.points, 13.0), 3.0);
    let ray = round_noise(turns, n * 2.0, 0.5, s) * 0.6 + round_noise(turns, n * 5.0, 3.5, s) * 0.4;
    let fall = sq(max(1.0 - r, 0.0));
    let heart = 0.03 / (0.02 + r * r) * fall;
    let k = clamp(heart * 0.55 + fall * sq(ray) * 1.6 * (0.4 + or_usual(q.width, 0.28)), 0.0, 1.0) * (1.0 - q.eaten);
    return Ink(vec4<f32>(hot(q, 0.2 + k), q.body.a), 1.0, k);
}

// A front of pressed air and dust: bright outside, thinning inward.
fn real_ring(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let r = length(p);
    let turns = atan2(p.y, p.x) / TAU + 0.5;
    let n = round_noise(turns, 9.0, 0.5, s) * 0.5 + round_noise(turns, 31.0, r * 5.0, s) * 0.5;
    let w = or_usual(q.width, 0.3) * 0.7;
    let front = 0.9 - 0.06 * n;
    let k = select(exp(-(front - r) / max(w, 0.02) * 2.2), exp(-sq((r - front) / 0.03)), r > front);
    let a = k * (0.35 + 0.65 * n) * (1.0 - q.eaten) * smoothstep(1.0, 0.96, r);
    return Ink(vec4<f32>(mix(q.body.rgb, q.core.rgb, sq(k) * n), q.body.a), 1.0, a);
}

// A glowing crumb smeared by its flight.
fn real_streak(q: Quad, uv: vec2<f32>) -> Ink {
    let u = clamp((uv.x - q.eaten) / max(1.0 - q.eaten, 1.0e-3), 0.0, 1.0);
    let y = (uv.y * 2.0 - 1.0) * mix(1.9, 1.0, u);
    let head = clamp(1.4 / max(q.aspect, 1.0), 0.02, 0.5);
    let tip = smoothstep(1.0, 1.0 - head, u);
    let along = pow(u, 1.3) * tip;
    let across = exp(-y * y * 9.0) * 0.75 + exp(-y * y * 2.6) * 0.25;
    let k = along * across * smoothstep(1.0, 0.8, abs(uv.y * 2.0 - 1.0));
    return Ink(vec4<f32>(hot(q, 0.25 + k * 0.95), q.body.a), 1.0, clamp(k * 1.5, 0.0, 1.0));
}

// The path of real lightning: strokes within strokes, never a clean zigzag.
fn fork_path(x: f32, s: f32) -> f32 {
    return zig(x, s) + zig(x * 2.3 + 5.0, s + 37.0) * 0.5 + zig(x * 5.7 + 2.0, s + 71.0) * 0.24 + zig(x * 13.0, s + 11.0) * 0.1;
}

fn real_bolt(q: Quad, uv: vec2<f32>, s0: f32) -> Ink {
    let s = s0 + floor(q.time * 12.0) * 7.31;
    let y = uv.y * 2.0 - 1.0;
    let long = max(q.aspect, 1.0) * 2.0;
    let x = uv.x * long;
    let cells = cells_of(q, 5.0) / long;
    let ends = min(1.0, 6.4 * uv.x * (1.0 - uv.x));
    let sway = clamp(q.rough, 0.0, 1.0) * 1.0;
    let here = fork_path(x * cells, s) * sway * ends;
    let next = fork_path((x + 0.04) * cells, s) * sway * ends;
    let lean = 1.0 / sqrt(1.0 + sq((next - here) / 0.04));
    let w = or_usual(q.width, 0.1) * 0.22 * (0.7 + 0.6 * wave1(x * cells * 2.0, s));
    let off = abs(y - here) * lean;
    var k = 0.0;
    var halo = 0.0;
    let done = smoothstep(0.0, 0.03, uv.x) * smoothstep(1.0, 0.97, uv.x);
    k = smoothstep(w * 1.8, w * 0.6, off) * done;
    halo = w / (w + off * 1.6) * done;
    let forks = i32(clamp(q.points, 0.0, 5.0)) * 2;
    for (var i = 0; i < forks; i++) {
        let f = f32(i);
        let start = long * (0.04 + 0.85 * (f + hash1(f * 3.3 + s)) / f32(forks));
        let reach = long * (0.08 + 0.2 * hash1(f + s + 9.0));
        let g = clamp((x - start) / reach, 0.0, 1.0);
        let root = fork_path(start * cells, s) * sway * min(1.0, 6.4 * start / long * (1.0 - start / long));
        let way = select(-1.0, 1.0, hash1(f + s + 4.0) > 0.5);
        let there = root + way * g * (0.35 + 0.5 * hash1(f + s + 2.0)) + fork_path(g * 3.0, s + f * 11.0) * 0.3 * sway * min(g * 4.0, 1.0);
        let o = length(vec2<f32>(x - start - g * reach, (y - there) * 0.8));
        let thin = w * 0.5 * (1.0 - 0.7 * g);
        let dim = 0.75 * (1.0 - g * 0.8);
        k = max(k, smoothstep(thin * 1.9, thin * 0.5, o) * dim);
        halo = max(halo, thin / (thin + o * 1.8) * dim);
    }
    let rim = smoothstep(1.0, 0.55, abs(y));
    let life = 1.0 - q.eaten * q.eaten;
    let a = clamp(k + halo * 0.7 * rim, 0.0, 1.0) * life;
    return Ink(vec4<f32>(mix(hot(q, halo), q.core.rgb, k), q.body.a), 1.0, a);
}

// Splinters of stone: rough faces, a soft lit side.
fn real_shard(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    var i = draw_shard(q, p + (vec2<f32>(noise(p * 4.0 + s), noise(p * 4.0 + s + 7.0)) - 0.5) * 0.22, s, light);
    let grain = fbm(p * 5.0 + s);
    i.a = smoothstep(0.0, 0.05, i.d);
    i.c = vec4<f32>(mix(i.c.rgb, q.body.rgb, 0.45) * (0.55 + 0.9 * grain), i.c.a);
    i.d = 1.0;
    return i;
}

// A knot of plasma: threads round a bright heart.
fn real_orb(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let r = length(p);
    let w = turn(p, q.time * 1.3 + 1.2 / (0.35 + r));
    let thread = ridge(w * cells_of(q, 2.6) + s + q.time * 0.2);
    let ball = smoothstep(0.78, 0.4, r + (fbm(p * 3.0 + s - q.time * 0.6) - 0.5) * 0.3);
    let heart = 0.03 / (0.025 + r * r);
    let k = clamp(heart * 0.6 + ball * (0.18 + 0.85 * thread * thread) + 0.25 * sq(max(1.0 - r, 0.0)), 0.0, 1.0);
    return Ink(vec4<f32>(hot(q, k), q.body.a), 1.0, k * smoothstep(1.0, 0.85, r) * (1.0 - q.eaten));
}

// A shaft of light with dust in it.
fn real_beam(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let y = uv.y * 2.0 - 1.0;
    let x = uv.x * max(q.aspect, 0.1) * 2.0;
    let dust = fbm(vec2<f32>(x * 0.35 - q.time * 1.5 + s, y * 0.8 + s));
    let w = or_usual(q.width, 0.5);
    let heart = exp(-sq(y / (w * 0.35 + 0.02)));
    let k = clamp(heart * 0.85 + exp(-y * y * 5.0) * 0.4 * (0.4 + 1.2 * dust * (0.4 + q.rough)), 0.0, 1.0);
    let ends = smoothstep(0.0, 0.02, uv.x) * smoothstep(1.0, 0.9, uv.x);
    return Ink(vec4<f32>(hot(q, k), q.body.a), 1.0, k * ends * smoothstep(1.0, 0.75, abs(y)) * (1.0 - q.eaten));
}

// Water torn apart (v 1 is the way it flies): webs of foam that break into
// drops, each with a dark side and a glint.
fn real_spray(q: Quad, uv: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let p = uv * 2.0 - 1.0;
    let cells = cells_of(q, 5.0);
    let r = length(p * vec2<f32>(1.0, 0.92));
    // Runs from a dense foot to loose drops at the rim.
    let foot = vec2<f32>(p.x, uv.y * 1.1);
    let out = length(foot);
    let fan = vec2<f32>(atan2(foot.x, foot.y + 0.45) * 1.7, out * 1.35 - q.time * 0.25);
    let body = 1.0 - out - q.eaten * 0.9;
    let web = ridge(fan * vec2<f32>(cells * 0.4, cells * 0.42) + s) * 0.6 + fbm(fan * cells + s) * 0.55;
    let film = smoothstep(0.62, 0.9, web + body * 0.75);
    var a = film * 0.85;
    var c = mix(q.edge.rgb, q.core.rgb, smoothstep(0.55, 1.05, web + 0.25 * body));
    for (var k = 0; k < 3; k++) {
        let f = f32(k);
        let g = uv * cells * (1.7 + 1.5 * f) + s + f * 13.1;
        let id = floor(g);
        let h = vec3<f32>(hash21(id + s), hash21(id + s + 5.2), hash21(id + s + 9.8));
        let at = g - id - 0.5 - (h.xy - 0.5) * 0.55;
        let size = (0.07 + 0.26 * h.z * h.z);
        let there = step(h.x * 0.85 + 0.1, 1.15 - out * 0.8 - q.eaten * 0.8);
        let o = length(at) / size;
        let drop = smoothstep(1.0, 0.75, o) * there;
        // Lit through: bright low side, dark rim, a small glint.
        let glint = smoothstep(0.42, 0.2, length(at / size - light * 0.45));
        var tone = mix(q.edge.rgb, q.body.rgb, smoothstep(0.5, -0.7, dot(at / size, light)));
        tone = mix(tone, q.core.rgb, glint);
        c = mix(c, tone, drop);
        a = max(a, drop * (0.55 + 0.45 * glint));
    }
    return Ink(vec4<f32>(c, q.body.a), 1.0, a * smoothstep(1.0, 0.8, r));
}

// A soap bubble: clear in the middle, colours of oil towards the rim.
fn real_bubble(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let r = length(p) / 0.94;
    if (r > 1.0) {
        return Ink(q.edge, 1.0, 0.0);
    }
    let deep = sqrt(1.0 - r * r);
    let rim = pow(1.0 - deep, 2.2);
    let film = fbm(p * 1.6 + vec2<f32>(s, s - q.time * 0.15)) * 2.0 + p.y * 1.1 + deep;
    let oil = 0.5 + 0.5 * cos(TAU * (film * 1.3 + vec3<f32>(0.0, 0.33, 0.67)));
    let window = smoothstep(0.26, 0.1, length((p - light * 0.52) * vec2<f32>(1.0, 1.5)));
    let below = smoothstep(0.2, 0.06, length((p + light * 0.6) * vec2<f32>(0.8, 1.6))) * 0.55;
    let c = mix(mix(q.body.rgb, oil, 0.55), q.core.rgb, clamp(window + below, 0.0, 1.0));
    let a = clamp(rim * 1.1 + 0.05 + window * 0.9 + below, 0.0, 1.0) * smoothstep(1.0, 0.97, r);
    return Ink(vec4<f32>(c, q.body.a), 1.0, a * (1.0 - smoothstep(0.7, 1.0, q.eaten)));
}

// A sheet of water coming down, strand by strand (soft 0), or light that
// hangs in folds, sharp below and lost above (soft 1).
fn real_curtain(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let t = q.time;
    let cells = cells_of(q, 7.0);
    let tall = max(q.aspect, 0.2);
    let y = uv.y;
    var c = vec3<f32>(0.0);
    var wet = 0.0;
    var k = 0.0;
    if (q.soft < 1.0) {
        // Water: long strands that run down, torn at the sides.
        let sway = (noise(vec2<f32>(uv.x * 3.0 + s, y * tall * 0.8)) - 0.5) * 0.12;
        let x = (uv.x + sway) * cells;
        let big = fbm(vec2<f32>(x * 0.9 + s, y * tall * 0.35 + t * 0.8));
        let fine = fbm(vec2<f32>(x * 3.6 + s + 9.0, y * tall * 0.9 + t * 1.7));
        let strand = big * 0.55 + fine * 0.6;
        let torn = 0.03 + 0.22 * q.rough * noise(vec2<f32>(s + 3.0, y * tall * 1.5 + t * 0.7));
        let torn2 = 0.03 + 0.22 * q.rough * noise(vec2<f32>(s + 31.0, y * tall * 1.5 + t * 0.7));
        let sides = smoothstep(0.0, 0.1, uv.x - torn) * smoothstep(0.0, 0.1, 1.0 - uv.x - torn2);
        let ends = smoothstep(1.0, 0.97, y) * smoothstep(0.0, 0.18, y);
        wet = smoothstep(0.3, 0.62, strand) * sides * ends;
        c = mix(q.edge.rgb, q.body.rgb, smoothstep(0.3, 0.6, strand));
        c = mix(c, q.core.rgb, smoothstep(0.55, 0.8, strand));
    }
    if (q.soft > 0.0) {
        // Light: a foot that wanders, rays above it, dense where it folds.
        let u = uv.x * cells * 0.35 + s;
        let foot = 0.07 + 0.34 * fbm(vec2<f32>(u * 0.9, t * 0.12));
        let up = (y - foot) / (1.0 - foot);
        let bend = u * 2.2 + noise(vec2<f32>(u * 1.3, t * 0.2)) * 2.4;
        let ray = fbm(vec2<f32>(bend * 3.1, t * 0.35 + up * 0.25)) * 0.6 + fbm(vec2<f32>(bend * 9.0, t * 0.5)) * 0.5;
        let fold = 0.45 + 0.9 * sq(noise(vec2<f32>(bend * 0.9 + 4.0, t * 0.15)));
        let veil = smoothstep(0.0, 0.07, up) * exp(-max(up, 0.0) * mix(4.2, 1.8, sq(ray))) * smoothstep(1.0, 0.75, up);
        k = clamp(veil * ray * fold * 1.9, 0.0, 1.0) * smoothstep(0.0, 0.14, uv.x) * smoothstep(1.0, 0.86, uv.x);
        let shine = mix(hot(q, 0.32 + k * 0.75), q.edge.rgb, smoothstep(0.25, 0.9, up) * 0.7);
        c = mix(c, shine, q.soft);
    }
    let a = mix(wet, k, q.soft);
    return Ink(vec4<f32>(c, q.body.a), 1.0, clamp(a * (1.0 - q.eaten), 0.0, 1.0));
}

// Plates of dark crust drifting apart over what still glows.
fn real_crust(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let cells = cells_of(q, 5.0);
    let bent = p + (vec2<f32>(fbm(p * 2.2 + s), fbm(p * 2.2 + s + 13.0)) - 0.5) * 0.5;
    let g = bent * cells + s + vec2<f32>(q.time * 0.05, 0.0);
    let id = floor(g);
    // Nearest and next plate.
    var near = 9.0;
    var next = 9.0;
    var tone = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let c = id + vec2<f32>(f32(i), f32(j));
            let at = c + 0.5 + (vec2<f32>(hash21(c + s), hash21(c + s + 7.7)) - 0.5) * 0.85;
            let o = length(g - at);
            if (o < near) {
                next = near;
                near = o;
                tone = hash21(c + s + 3.1);
            } else if (o < next) {
                next = o;
            }
        }
    }
    let heat = fbm(p * 1.7 + s + 40.0 + q.time * 0.06);
    let w = or_usual(q.width, 0.16) * (0.25 + 2.4 * heat * heat);
    let grain = fbm(g * 2.6);
    let seam = smoothstep(w, w * 0.15, next - near + (grain - 0.5) * 0.12);
    let open = smoothstep(0.86 - 0.5 * q.rough, 1.05 - 0.45 * q.rough, heat + grain * 0.25 + 0.1);
    let glow = max(seam * (0.42 + 0.6 * heat), open * (0.5 + 0.65 * grain));
    // Ropes and pits in the rock, lit from one side, red where heat is near.
    let e = light * 0.1;
    let relief = clamp(0.5 + (grain - fbm(g * 2.6 + e * 2.6)) * 3.0, 0.0, 1.0);
    let rock = q.edge.rgb * (0.25 + 1.1 * relief) * (0.6 + 0.6 * tone)
        + q.body.rgb * 0.16 * smoothstep(w * 3.5, w * 0.6, next - near);
    let r = length(p) + (fbm(p * 3.0 + s + 5.0) - 0.5) * 0.45;
    let a = smoothstep(0.93, 0.82, r) * smoothstep(1.0, 0.94, length(p));
    let c = mix(rock, hot(q, 0.2 + glow * 0.8), clamp(glow * 1.7 * (1.0 - q.eaten), 0.0, 1.0));
    return Ink(vec4<f32>(c, q.body.a), 1.0, a);
}

// Water seen from above: what its waves mirror.
fn pool_height(q: Quad, p: vec2<f32>, s: f32) -> f32 {
    let r = length(p);
    let turns = atan2(p.y, p.x);
    let arms = floor(q.twist + 0.5);
    let wave = sin(r * cells_of(q, 6.0) * TAU - q.time * 2.4 + turns * arms + log(r + 0.05) * arms * 1.6);
    let ring = wave * 0.05 * smoothstep(1.0, 0.25, r) * (1.0 - q.eaten);
    let w = turn(p, select(0.0, 2.2 / (0.3 + r), arms > 0.5));
    return ring + (fbm(w * vec2<f32>(5.0, 8.0) + s + q.time * 0.15) - 0.5) * 0.14 * q.rough;
}

fn real_pool(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let e = 0.012;
    let h = pool_height(q, p, s);
    let n = vec2<f32>(pool_height(q, p + vec2<f32>(e, 0.0), s) - h, pool_height(q, p + vec2<f32>(0.0, e), s) - h) / e;
    let r = length(p);
    let lean = dot(n, normalize(light + vec2<f32>(0.25, 0.0)));
    let k = clamp(0.5 + lean * 0.55 + p.y * 0.2, 0.0, 1.0);
    var c = mix(q.edge.rgb, q.body.rgb, smoothstep(0.1, 0.65, k));
    c = mix(c, q.core.rgb, smoothstep(0.7, 1.0, k) * 0.85);
    if (q.twist > 0.5) {
        // Foam drawn out along the spin, and the dark throat.
        let turns = atan2(p.y, p.x) / TAU + 0.5;
        let along = turns * 6.0 + log(r + 0.05) * 3.2 * 0.9 - q.time * 0.35;
        let foam = fbm(vec2<f32>(sin(along * TAU / 6.0) * 2.0 + r * 11.0, cos(along * TAU / 6.0) * 2.0 + s));
        c = mix(c, q.core.rgb, smoothstep(0.52, 0.75, foam) * smoothstep(0.08, 0.3, r) * 0.85);
        c *= 0.25 + 0.75 * smoothstep(0.0, 0.26, r);
    }
    return Ink(vec4<f32>(c, q.body.a), 1.0, smoothstep(1.0, 0.72, r + (fbm(p * 4.0 + s) - 0.5) * 0.12) * smoothstep(1.0, 0.97, r));
}

fn real_shape(q: Quad, uv: vec2<f32>, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    switch q.shape {
        case GLOW: { return real_glow(q, p, s); }
        case DISC: { return real_ball(q, p, s); }
        case RING: { return real_ring(q, p, s); }
        case STAR, GLEAM: { return real_flash(q, p, s); }
        case FLAME: { return real_flame(q, uv, s); }
        case SMOKE: { return real_smoke(q, p, s, light); }
        case STREAK: { return real_streak(q, uv); }
        case BEAM: { return real_beam(q, uv, s); }
        case BOLT: { return real_bolt(q, uv, s); }
        case SHARD: { return real_shard(q, p, s, light); }
        case ORB: { return real_orb(q, p, s); }
        case SPRAY: { return real_spray(q, uv, s, light); }
        case CURTAIN: { return real_curtain(q, uv, s); }
        case CRUST: { return real_crust(q, p, s, light); }
        case POOL: { return real_pool(q, p, s, light); }
        default: { return real_bubble(q, p, s, light); }
    }
}

// Shapes that exist only as drawings (blades' arcs, trails, cracks, lines).
fn has_real(shape: u32) -> bool {
    return !(shape == SLASH || shape == TRAIL || shape == CRACK || shape == LINES);
}
