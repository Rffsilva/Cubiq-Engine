//! From a recipe to pixels.

use crate::lang::{Op, Pattern, Photo, Recipe, Where};
use crate::{SLOPE_MAX, TINT_MAX};

/// A finished tile with every smaller size of it (mips), ready for a GPU.
/// Rows go up: pixel (0, 0) is the tile's lower left corner.
#[derive(Clone, Debug)]
pub struct Baked {
    pub side: u32,
    /// Metres one tile covers.
    pub size: f32,
    /// Per mip: RGB = sqrt(tint / TINT_MAX), A = 0.5 + roughness change / 2.
    pub colour: Vec<Vec<u8>>,
    /// Per mip: slope towards +u and +v, / SLOPE_MAX, as signed bytes.
    pub slope: Vec<Vec<i8>>,
    /// Height in metres, full size (reports and pictures).
    pub height: Vec<f32>,
    /// Tint, full size.
    pub tint: Vec<[f32; 3]>,
}

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = seed.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    for v in [x as u32, y as u32] {
        h ^= v;
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846c_a68b);
        h ^= h >> 16;
    }
    h
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return (x >= a) as u32 as f32;
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Value noise on an `n[0]` x `n[1]` lattice that wraps; p in tiles.
fn value(p: [f32; 2], n: [i32; 2], seed: u32) -> f32 {
    let q = [p[0] * n[0] as f32, p[1] * n[1] as f32];
    let i = q.map(|v| v.floor());
    let f = [q[0] - i[0], q[1] - i[1]].map(|v| v * v * v * (v * (v * 6.0 - 15.0) + 10.0));
    let at = |dx: i32, dy: i32| unit(hash((i[0] as i32 + dx).rem_euclid(n[0]), (i[1] as i32 + dy).rem_euclid(n[1]), seed));
    mix(mix(at(0, 0), at(1, 0), f[0]), mix(at(0, 1), at(1, 1), f[0]), f[1])
}

fn counts(cell: [f32; 2], size: f32) -> [i32; 2] {
    cell.map(|c| ((size / c).round() as i32).clamp(1, 4096))
}

struct At {
    /// 0 to 1.
    v: f32,
    /// Random number of the cell, brick or stroke, -1 to 1.
    id: f32,
    /// A colour of its own (pictures).
    own: Option<[f32; 3]>,
}

fn at(v: f32) -> At {
    At { v, id: 0.0, own: None }
}

/// The two nearest cell points: distances in cells, and whose it is.
fn cells(p: [f32; 2], n: [i32; 2], seed: u32) -> (f32, f32, u32) {
    let q = [p[0] * n[0] as f32, p[1] * n[1] as f32];
    let i = q.map(|v| v.floor() as i32);
    let (mut a, mut b, mut id) = (9.0f32, 9.0f32, 0);
    for y in -2..=2 {
        for x in -2..=2 {
            let c = [i[0] + x, i[1] + y];
            let h = hash(c[0].rem_euclid(n[0]), c[1].rem_euclid(n[1]), seed);
            let h2 = hash(h as i32, 7, seed);
            let d = [c[0] as f32 + 0.1 + 0.8 * unit(h) - q[0], c[1] as f32 + 0.1 + 0.8 * unit(h2) - q[1]];
            let d = d[0].hypot(d[1]);
            if d < a {
                (b, a, id) = (a, d, h);
            } else if d < b {
                b = d;
            }
        }
    }
    (a, b, id)
}

fn sample(op: &Op, p: [f32; 2], size: f32, px: f32) -> At {
    let n = counts(op.cell, size);
    let seed = op.seed.wrapping_mul(0x51_7cc1);
    let rnd = |h: u32| unit(h) * 2.0 - 1.0;
    match &op.pattern {
        Pattern::Flat => at(1.0),
        Pattern::Noise { octaves, ridged } => {
            let (mut sum, mut amp, mut all, mut m) = (0.0, 1.0, 0.0, n);
            for k in 0..*octaves {
                // Finer than two pixels: only its average is left.
                let v = if m[0].max(m[1]) as f32 * px > size * 0.5 {
                    0.5
                } else {
                    value(p, m, seed + k)
                };
                sum += amp * if *ridged { 1.0 - (2.0 * v - 1.0).abs() } else { v };
                all += amp;
                amp *= 0.5;
                m = m.map(|v| v * 2);
            }
            let v = sum / all;
            // Sums of noise crowd the middle: spread them out again.
            at(if *ridged { v } else { smooth(0.2, 0.8, v) })
        }
        Pattern::Cells { gap } => {
            let (a, b, id) = cells(p, n, seed);
            At {
                v: smooth(0.0, gap.max(1e-4), b - a),
                id: rnd(id),
                own: None,
            }
        }
        Pattern::Dots { size: fill } => {
            let (a, _, id) = cells(p, n, seed);
            let r = fill * 0.5 * (0.6 + 0.4 * unit(hash(id as i32, 3, seed)));
            At {
                v: (1.0 - (a / r).powi(2)).max(0.0).sqrt(),
                id: rnd(id),
                own: None,
            }
        }
        Pattern::Bricks { gap, shift, bevel } => {
            let row = (p[1] * n[1] as f32).floor();
            let r = (row as i32).rem_euclid(n[1]);
            // Rows shift by a fixed share, wrapped so the tile still meets.
            let off = (r as f32 * shift).fract();
            let x = p[0] * n[0] as f32 + off;
            let c = (x.floor() as i32).rem_euclid(n[0]);
            let f = [x - x.floor(), p[1] * n[1] as f32 - row];
            let edge = |f: f32, k: i32| f.min(1.0 - f) * size / k as f32;
            let e = edge(f[0], n[0]).min(edge(f[1], n[1])) - gap * 0.5;
            At {
                v: smooth(-px * 0.5, bevel.max(px * 0.5), e),
                id: rnd(hash(c, r, seed)),
                own: None,
            }
        }
        Pattern::Scales => {
            // Rows of rounded plates, each lying over the one below it.
            let rows = (n[1] + n[1] % 2).max(2);
            let y = p[1] * rows as f32;
            let mut best = at(0.0);
            for k in 0..3 {
                let row = y.floor() as i32 + 1 - k;
                let r = row.rem_euclid(rows);
                let x = p[0] * n[0] as f32 + 0.5 * (r & 1) as f32;
                let fx = x - x.floor() - 0.5;
                let fy = y - row as f32;
                // From the tip (0) up to where it is covered.
                let up = fy + 0.5 - 1.6 * fx * fx;
                if up > 0.0 {
                    let id = hash((x.floor() as i32).rem_euclid(n[0]), r, seed);
                    best = At {
                        v: smooth(0.0, 0.18, up) * (1.0 - 0.45 * (up / 1.5).min(1.0)) * (1.0 - 0.5 * fx * fx),
                        id: rnd(id),
                        own: None,
                    };
                    break;
                }
            }
            best
        }
        Pattern::Waves => at(0.5 + 0.5 * (std::f32::consts::TAU * p[1] * n[1] as f32).sin()),
        Pattern::Weave => {
            let n = n.map(|v| v + v % 2);
            let q = [p[0] * n[0] as f32, p[1] * n[1] as f32];
            let i = q.map(|v| v.floor() as i32);
            let f = [q[0] - i[0] as f32 - 0.5, q[1] - i[1] as f32 - 0.5];
            let over = (i[0] + i[1]).rem_euclid(2) == 0;
            let (along, across) = if over { (f[0], f[1]) } else { (f[1], f[0]) };
            let v = (1.0 - (across * 2.0).powi(2)).max(0.0).sqrt() * (1.0 - 1.6 * along * along);
            let id = if over {
                hash(-1, i[1].rem_euclid(n[1]), seed)
            } else {
                hash(i[0].rem_euclid(n[0]), -1, seed)
            };
            At {
                v: v.clamp(0.0, 1.0),
                id: rnd(id),
                own: None,
            }
        }
        Pattern::Picture(f) => {
            let c = photo_at(f, p);
            At {
                v: (c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722).max(0.0).sqrt(),
                id: 0.0,
                own: Some(c),
            }
        }
        // Drawn all at once, see `strokes`.
        Pattern::Strokes { .. } => at(0.0),
    }
}

/// Bilinear, wrapping; the picture's top is the tile's top.
fn photo_at(f: &Photo, p: [f32; 2]) -> [f32; 3] {
    let x = p[0].rem_euclid(1.0) * f.w as f32 - 0.5;
    let y = (1.0 - p[1].rem_euclid(1.0)) * f.h as f32 - 0.5;
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let g = |dx: i32, dy: i32| {
        let (x, y) = ((ix as i32 + dx).rem_euclid(f.w as i32), (iy as i32 + dy).rem_euclid(f.h as i32));
        f.px[(y as u32 * f.w + x as u32) as usize]
    };
    let (a, b, c, d) = (g(0, 0), g(1, 0), g(0, 1), g(1, 1));
    std::array::from_fn(|i| mix(mix(a[i], b[i], fx), mix(c[i], d[i], fx), fy))
}

/// Blades, hairs, needles, scratches: thin strokes drawn one over another.
fn strokes(op: &Op, side: usize, size: f32) -> Vec<(f32, f32)> {
    let Pattern::Strokes {
        length,
        width,
        angle,
        spread,
        count,
    } = op.pattern
    else {
        return Vec::new();
    };
    let mut out = vec![(0.0f32, 0.0f32); side * side];
    let px = size / side as f32;
    let n = ((size * size / (length * width) * count) as usize).clamp(1, 60_000);
    let seed = op.seed.wrapping_mul(0x2545_f491);
    let half = (width * 0.5).max(px * 0.6);
    for k in 0..n as i32 {
        let r = |j: i32| unit(hash(k, j, seed));
        let a = angle + (r(0) + r(1) - 1.0) * spread;
        let len = length * (0.6 + 0.4 * r(2));
        let bend = (r(3) - 0.5) * 0.5;
        let root = [r(4) * size, r(5) * size];
        let id = r(6) * 2.0 - 1.0;
        // Later strokes lie higher.
        let base = 0.35 + 0.4 * k as f32 / n as f32;
        let steps = (len / (half * 0.7)).ceil().clamp(2.0, 400.0) as i32;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let dir = a + bend * t;
            let c = [root[0] + dir.cos() * len * t, root[1] + dir.sin() * len * t];
            let w = half * (1.0 - 0.75 * t * t);
            let rad = (w / px).ceil() as i32;
            let (cx, cy) = ((c[0] / px).floor() as i32, (c[1] / px).floor() as i32);
            for y in -rad..=rad {
                for x in -rad..=rad {
                    let d = [(cx + x) as f32 + 0.5 - c[0] / px, (cy + y) as f32 + 0.5 - c[1] / px];
                    let d = d[0].hypot(d[1]) * px / w;
                    if d > 1.0 {
                        continue;
                    }
                    let v = (base + 0.25 * t) * (1.0 - 0.5 * d * d);
                    let i = (cy + y).rem_euclid(side as i32) as usize * side + (cx + x).rem_euclid(side as i32) as usize;
                    if v > out[i].0 {
                        out[i] = (v, id);
                    }
                }
            }
        }
    }
    out
}

/// Bake `r` as a square of `side` pixels (a power of two, 16 to 2048).
pub fn bake(r: &Recipe, side: u32) -> Baked {
    let side = side.next_power_of_two().clamp(16, 2048);
    let n = side as usize;
    let px = r.size / side as f32;
    let mut height = vec![0.0f32; n * n];
    let mut tint = vec![[1.0f32; 3]; n * n];
    let mut rough = vec![0.0f32; n * n];
    for op in &r.ops {
        let drawn = strokes(op, n, r.size);
        // Hollows and raised parts are judged by the relief so far.
        let (lo, hi) = height.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
        let span = (hi - lo).max(1e-9);
        let photo_mean = match &op.pattern {
            Pattern::Picture(f) => {
                let s = f.px.iter().fold([0.0f64; 3], |s, p| std::array::from_fn(|i| s[i] + p[i] as f64));
                s.map(|v| ((v / f.px.len().max(1) as f64) as f32).max(0.004))
            }
            _ => [1.0; 3],
        };
        let warp_n = counts([op.warp_cell; 2], r.size);
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                let mut p = [(x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32];
                if op.warp > 0.0 {
                    let w = [value(p, warp_n, op.seed + 1000), value(p, warp_n, op.seed + 2000)];
                    p = std::array::from_fn(|k| p[k] + (w[k] - 0.5) * 2.0 * op.warp / r.size);
                }
                let mut a = if drawn.is_empty() {
                    sample(op, p.map(|v| v.rem_euclid(1.0)), r.size, px)
                } else {
                    // Bent strokes read the drawing at the bent place.
                    let q = p.map(|v| ((v.rem_euclid(1.0) * n as f32) as usize).min(n - 1));
                    let d = drawn[q[1] * n + q[0]];
                    At {
                        v: d.0,
                        id: d.1,
                        own: None,
                    }
                };
                if op.contrast != 1.0 {
                    a.v = ((a.v - 0.5) * op.contrast + 0.5).clamp(0.0, 1.0);
                }
                let h = (height[i] - lo) / span;
                let k = op.amount
                    * match op.place {
                        Where::All => 1.0,
                        Where::Low => 1.0 - smooth(0.25, 0.6, h),
                        Where::High => smooth(0.4, 0.75, h),
                    };
                if k <= 0.0 {
                    continue;
                }
                let own = 1.0 + op.vary * a.id;
                for c in 0..3 {
                    let mut t = mix(op.low[c], op.high[c], a.v) * own;
                    if let Some(p) = a.own {
                        t *= p[c] / photo_mean[c];
                    }
                    tint[i][c] = (tint[i][c] * mix(1.0, t, k)).clamp(0.0, TINT_MAX);
                }
                height[i] += op.height * a.v * k * (1.0 + 0.5 * op.vary * a.id);
                rough[i] += op.rough * a.v * k;
            }
        }
    }
    hollows(r, n, px, &height, &mut tint);
    if r.level {
        for c in 0..3 {
            let mean = tint.iter().map(|t| t[c] as f64).sum::<f64>() / (n * n) as f64;
            if mean > 1e-4 {
                tint.iter_mut().for_each(|t| t[c] = (t[c] / mean as f32).min(TINT_MAX));
            }
        }
    }
    let slope: Vec<[f32; 2]> = (0..n * n)
        .map(|i| {
            let (x, y) = (i % n, i / n);
            let h = |x: usize, y: usize| height[(y % n) * n + x % n];
            [
                (h(x + 1, y) - h(x + n - 1, y)) / (2.0 * px),
                (h(x, y + 1) - h(x, y + n - 1)) / (2.0 * px),
            ]
        })
        .collect();
    let mut out = Baked {
        side,
        size: r.size,
        colour: Vec::new(),
        slope: Vec::new(),
        height,
        tint: tint.clone(),
    };
    let (mut m, mut t, mut s, mut q) = (n, tint, slope, rough);
    loop {
        out.colour.push(
            (0..m * m)
                .flat_map(|i| {
                    let c = t[i].map(|v| ((v / TINT_MAX).sqrt() * 255.0).round() as u8);
                    [c[0], c[1], c[2], ((0.5 + 0.5 * q[i].clamp(-1.0, 1.0)) * 255.0).round() as u8]
                })
                .collect(),
        );
        out.slope.push(
            s.iter()
                .flat_map(|v| v.map(|v| ((v / SLOPE_MAX).clamp(-1.0, 1.0) * 127.0).round() as i8))
                .collect(),
        );
        if m == 1 {
            return out;
        }
        let half = m / 2;
        let four = |i: usize| {
            let (x, y) = (i % half * 2, i / half * 2);
            [y * m + x, y * m + x + 1, (y + 1) * m + x, (y + 1) * m + x + 1]
        };
        t = (0..half * half)
            .map(|i| std::array::from_fn(|c| four(i).iter().map(|j| t[*j][c]).sum::<f32>() / 4.0))
            .collect();
        s = (0..half * half)
            .map(|i| std::array::from_fn(|c| four(i).iter().map(|j| s[*j][c]).sum::<f32>() / 4.0))
            .collect();
        q = (0..half * half).map(|i| four(i).iter().map(|j| q[*j]).sum::<f32>() / 4.0).collect();
        m = half;
    }
}

/// Darken places that lie lower than what is around them.
fn hollows(r: &Recipe, n: usize, px: f32, height: &[f32], tint: &mut [[f32; 3]]) {
    let (lo, hi) = height.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
    if r.shade <= 0.0 || hi - lo < 1e-6 {
        return;
    }
    // As far as the relief is deep, a few times over.
    let rad = (((hi - lo) * 1.5 / px) as usize).clamp(1, n / 8);
    let blur = |src: &[f32], step: usize| -> Vec<f32> {
        let across = if step == 1 { n } else { 1 };
        let mut out = vec![0.0; n * n];
        for line in 0..n {
            let g = |k: usize| src[line * across + (k % n) * step];
            let mut sum: f64 = (0..=2 * rad).map(|k| g(k + n - rad) as f64).sum();
            for k in 0..n {
                out[line * across + k * step] = (sum / (2 * rad + 1) as f64) as f32;
                sum += g(k + rad + 1) as f64 - g(k + n - rad) as f64;
            }
        }
        out
    };
    let soft = blur(&blur(height, 1), n);
    let depth = (hi - lo) * 0.5;
    for (i, t) in tint.iter_mut().enumerate() {
        let d = ((soft[i] - height[i]) / depth).clamp(-0.5, 1.0);
        let k = 1.0 - r.shade * d;
        *t = t.map(|v| (v * k).clamp(0.0, TINT_MAX));
    }
}
