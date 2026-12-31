//! How alike two effects are, each cut out of its pictures ([`Cutout`]):
//! colours, shape, timing, motion and look, each 0 to 100, and what differs
//! in words that say what to change.
//!
//! Where in the picture an effect is, how large it is and which way round
//! it lies left to right do not count: a camera decides that.

use schemars::JsonSchema;
use serde::Serialize;

use crate::clip::{Cutout, apart, around, blur, hex_of};

/// Moments of an effect's life that are held against each other.
const K: usize = 16;
/// Cells of the square both are laid on.
const G: usize = 32;
/// Half the square's width, in radii of the effect.
const REACH: f32 = 2.2;

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Alike {
    /// 0 to 100. The same effect filmed another way is 90 and up, one with
    /// a few things changed 60 to 90, unrelated ones mostly under 55. Two
    /// pieces of one real fire or smoke are about 78.
    pub score: f32,
    pub parts: Parts,
    /// What differs, the worst first, and what to change.
    pub differences: Vec<String>,
    /// The first: the clip to match. The second: the one held against it.
    pub clip: Told,
    pub yours: Told,
    /// The clip matches better seen in a mirror (it was compared so).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    /// Degrees to turn yours (counter-clockwise in the picture) for a much
    /// better match in shape; the score is without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_deg: Option<f32>,
}

/// Each 0 to 100.
#[derive(Clone, Copy, Debug, Default, Serialize, JsonSchema)]
pub struct Parts {
    /// Which colours, and how much of each, at each stage of its life.
    pub colour: f32,
    /// Outline, where it is full or hollow, one piece or many.
    pub shape: f32,
    /// How long, when it is biggest, how fast it comes and goes.
    pub timing: f32,
    /// How fast it grows, drifts and changes its shape.
    pub motion: f32,
    /// Hard or soft edges, flat or finely structured.
    pub look: f32,
}

/// One effect in numbers.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Told {
    /// Seconds it shows; of one that goes on, the seconds seen.
    pub seconds: f32,
    /// It did not end: a loop, or cut short.
    pub goes_on: bool,
    /// Seconds after its start when it covers most.
    pub biggest_at: f32,
    /// Seconds after its start when it has grown to half its biggest, and
    /// when it is back to half.
    pub half_at: [f32; 2],
    /// Its colours, most first: "#rrggbb" and percent of the effect.
    pub colours: Vec<(String, f32)>,
    /// Width over height, over its whole life.
    pub wide: f32,
    /// Separate pieces in a usual picture.
    pub pieces: f32,
    /// Share of the disc round it that it fills.
    pub full: f32,
    /// Its own radii a second it moves to the right and up.
    pub drift: [f32; 2],
    /// Seconds until half of its shape has changed.
    pub changes_in: f32,
    /// Share of it that is a hard edge.
    pub hard: f32,
    /// Seconds at which the whole picture flashed.
    pub flashes: Vec<f32>,
}

/// One effect, measured.
struct Measured {
    told: Told,
    /// Its middle and radius over its life, pixels.
    mid: [f32; 2],
    radius: f32,
    /// The moments that are compared: how full each cell is.
    moments: Vec<Vec<f32>>,
    /// Colours of each moment, spread evenly over the effect.
    paints: Vec<Vec<[f32; 3]>>,
    rays: Vec<[f32; 10]>,
    waves: Vec<[f32; 8]>,
    pieces: Vec<f32>,
    /// How much shows in each picture, 0 to 1.
    curve: Vec<f32>,
    fps: f32,
    /// Radii a second it spreads while it grows.
    growth: f32,
    flicker: f32,
    detail: [f32; 4],
}

fn grid(c: &Cutout, i: usize, mid: [f32; 2], cell: f32, flip: bool, turn: f32) -> Vec<f32> {
    let cover = &c.cover[i];
    let (sin, cos) = turn.sin_cos();
    let mut out = vec![0.0; G * G];
    // Several looks into each cell, so thin things are not missed.
    let n = (cell.ceil() as usize).clamp(1, 4);
    for (k, o) in out.iter_mut().enumerate() {
        let mut sum = 0.0;
        for s in 0..n * n {
            let off = |v: usize| (v as f32 + 0.5) / n as f32 - 0.5;
            let u = ((k % G) as f32 + 0.5 - G as f32 / 2.0 + off(s % n)) * cell;
            let v = ((k / G) as f32 + 0.5 - G as f32 / 2.0 + off(s / n)) * cell;
            let u = if flip { -u } else { u };
            let (x, y) = (mid[0] + u * cos - v * sin, mid[1] + u * sin + v * cos);
            if x >= 0.0 && y >= 0.0 && (x as usize) < c.width && (y as usize) < c.height {
                sum += cover[y as usize * c.width + x as usize];
            }
        }
        *o = sum / (n * n) as f32;
    }
    out
}

/// Pieces of a picture that are not joined, by how much of it they are:
/// one large with crumbs counts little over one.
fn pieces(cover: &[f32], w: usize, h: usize) -> f32 {
    let mut left: Vec<bool> = cover.iter().map(|v| *v > 0.35).collect();
    let mut sizes = Vec::new();
    let mut next = Vec::new();
    for i in 0..w * h {
        if !left[i] {
            continue;
        }
        left[i] = false;
        next.push(i);
        let mut size = 0.0f32;
        while let Some(p) = next.pop() {
            size += 1.0;
            for q in around(p, w, h) {
                if left[q] {
                    left[q] = false;
                    next.push(q);
                }
            }
        }
        if size > 2.0 {
            // Large ones count less than their area.
            sizes.push(size.sqrt());
        }
    }
    let all: f32 = sizes.iter().sum();
    if all <= 0.0 {
        return 1.0;
    }
    1.0 / sizes.iter().map(|s| (s / all).powi(2)).sum::<f32>()
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn middle(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// The pictures of its life.
fn life(c: &Cutout) -> std::ops::RangeInclusive<usize> {
    c.first..=c.last
}

fn measure(c: &Cutout, blurred: f32) -> Measured {
    let (w, h) = (c.width, c.height);
    let n = c.last - c.first + 1;
    let mut heat = vec![0.0f32; w * h];
    let mass: Vec<f32> = c.cover.iter().map(|p| p.iter().sum()).collect();
    let most = mass.iter().copied().fold(1e-3, f32::max);
    for i in life(c) {
        // Every stage of its life says where it is, large or small.
        let k = 1.0 / (mass[i] + most * 0.25);
        heat.iter_mut().zip(&c.cover[i]).for_each(|(a, b)| *a += b * k);
    }
    let sum: f32 = heat.iter().sum::<f32>().max(1e-6);
    let over = |f: &dyn Fn(f32, f32) -> f32| {
        heat.iter()
            .enumerate()
            .map(|(i, v)| v * f((i % w) as f32 + 0.5, (i / w) as f32 + 0.5))
            .sum::<f32>()
            / sum
    };
    let mid = [over(&|x, _| x), over(&|_, y| y)];
    let (sx, sy) = (
        over(&|x, _| (x - mid[0]).powi(2)).sqrt().max(0.5),
        over(&|_, y| (y - mid[1]).powi(2)).sqrt().max(0.5),
    );
    let radius = (sx * sx + sy * sy).sqrt().max(1.5);

    let mut m = Measured {
        told: Told::default(),
        mid,
        radius,
        moments: Vec::new(),
        paints: Vec::new(),
        rays: Vec::new(),
        waves: Vec::new(),
        pieces: Vec::new(),
        curve: mass[c.first..=c.last].iter().map(|v| v / most).collect(),
        fps: c.fps as f32,
        growth: 0.0,
        flicker: 0.0,
        detail: [0.0; 4],
    };

    let mut all: Vec<[f32; 3]> = Vec::new();
    for k in 0..K {
        let i = c.moment(k, K);
        m.moments.push(grid(c, i, mid, radius * 2.0 * REACH / G as f32, false, 0.0));
        let paint = paint(c, i, 160);
        all.extend(&paint);
        m.paints.push(paint);
        let (rays, waves) = around_it(c, i);
        m.rays.push(rays);
        m.waves.push(waves);
        m.pieces.push(pieces(&c.cover[i], w, h));
    }

    // Timing.
    let sec = |i: f32| i / c.fps as f32;
    let smooth = blur(&m.curve, n, 1, (c.fps * 0.04) as usize);
    let top = smooth.iter().copied().fold(0.0, f32::max);
    let peak = smooth.iter().position(|v| *v >= top * 0.97).unwrap_or(0);
    let up = smooth[..=peak].iter().position(|v| *v >= top * 0.5).unwrap_or(0);
    let down = smooth.iter().rposition(|v| *v >= top * 0.5).unwrap_or(n - 1);
    let wobble: Vec<f32> = {
        let slow = blur(&m.curve, n, 1, (c.fps * 0.25) as usize);
        m.curve.iter().zip(&slow).map(|(a, b)| (a - b).abs() / (b + 0.1)).collect()
    };
    m.flicker = mean(&wobble);

    // Motion.
    let (drift, last) = moves(c, mid, radius);
    let size = |i: usize| (mass[i].max(0.0) / std::f32::consts::PI).sqrt() / radius;
    let step = ((c.fps * 0.08).round() as usize).max(1);
    m.growth = (c.first..c.last.saturating_sub(step))
        .map(|i| (size(i + step) - size(i)) * c.fps as f32 / step as f32)
        .fold(0.0, f32::max);

    // Look.
    m.detail = detail(c, mid, radius, blurred);

    let (colours, _) = swatches(&all);
    m.told = Told {
        seconds: sec(n as f32),
        goes_on: c.open[1],
        biggest_at: sec(peak as f32),
        half_at: [sec(up as f32), sec(down as f32 + 1.0)],
        colours,
        wide: sx / sy,
        pieces: middle(m.pieces.clone()),
        full: middle(m.rays.iter().map(|r| r[..7].iter().sum::<f32>() / 7.0).collect()),
        drift,
        changes_in: last,
        hard: m.detail[0],
        flashes: (0..c.flashes.len())
            .filter(|&i| c.flashes[i] && (i == 0 || !c.flashes[i - 1]))
            .map(|i| sec(i as f32 - c.first as f32))
            .collect(),
    };
    m
}

/// Colours of the effect in one picture, picked evenly over what covers.
fn paint(c: &Cutout, i: usize, many: usize) -> Vec<[f32; 3]> {
    let cover = &c.cover[i];
    let sum: f32 = cover.iter().map(|v| v * v).sum();
    if sum <= 0.5 {
        return Vec::new();
    }
    let step = sum / many as f32;
    let (mut at, mut out) = (step * 0.5, Vec::with_capacity(many));
    let mut run = 0.0;
    for (v, l) in cover.iter().zip(&c.lab[i]) {
        run += v * v;
        while at < run && out.len() < many {
            out.push(*l);
            at += step;
        }
    }
    while out.len() < many {
        let last = out[out.len() - 1];
        out.push(last);
    }
    out
}

/// How full it is from its middle outward, and how it varies round it:
/// neither depends on where a spark happens to fly.
fn around_it(c: &Cutout, i: usize) -> ([f32; 10], [f32; 8]) {
    let (w, cover) = (c.width, &c.cover[i]);
    let sum: f32 = cover.iter().sum::<f32>().max(1e-3);
    let (mut x, mut y) = (0.0, 0.0);
    for (p, v) in cover.iter().enumerate() {
        x += v * (p % w) as f32;
        y += v * (p / w) as f32;
    }
    (x, y) = (x / sum, y / sum);
    let spread = cover
        .iter()
        .enumerate()
        .map(|(p, v)| v * (((p % w) as f32 - x).powi(2) + ((p / w) as f32 - y).powi(2)))
        .sum::<f32>()
        / sum;
    let r = spread.sqrt().max(1.0);
    let (mut rays, mut count) = ([0.0f32; 10], [0.0f32; 10]);
    let mut turn = [0.0f32; 48];
    for (p, v) in cover.iter().enumerate() {
        let (dx, dy) = ((p % w) as f32 - x, (p / w) as f32 - y);
        let d = (dx * dx + dy * dy).sqrt() / r;
        let ring = (d * 4.0) as usize;
        if ring < 10 {
            rays[ring] += v;
            count[ring] += 1.0;
        }
        let a = (dy.atan2(dx) / std::f32::consts::TAU + 0.5) * 48.0;
        turn[(a as usize).min(47)] += v * d;
    }
    rays.iter_mut().zip(count).for_each(|(v, n)| *v /= n.max(1.0));
    let all = turn.iter().sum::<f32>().max(1e-3);
    let waves = std::array::from_fn(|k| {
        let f = (k + 1) as f32;
        let (mut re, mut im) = (0.0, 0.0);
        for (a, v) in turn.iter().enumerate() {
            let q = a as f32 / 48.0 * std::f32::consts::TAU * f;
            re += v * q.cos();
            im += v * q.sin();
        }
        (re * re + im * im).sqrt() / all
    });
    (rays, waves)
}

/// Where it drifts (radii a second, right and up) and how long its shape
/// lasts.
fn moves(c: &Cutout, mid: [f32; 2], radius: f32) -> ([f32; 2], f32) {
    let cell = radius * 2.0 * REACH / G as f32;
    let step = ((c.fps / 15.0).round() as usize).max(1);
    let rate = c.fps as f32 / step as f32;
    let ids: Vec<usize> = (c.first..=c.last).step_by(step).take(90).collect();
    // Light as well as outline: things move inside it.
    let g: Vec<Vec<f32>> = ids
        .iter()
        .map(|&i| {
            let lit = Cutout {
                width: c.width,
                height: c.height,
                cover: vec![
                    c.cover[i]
                        .iter()
                        .zip(&c.lab[i])
                        .zip(&c.behind)
                        .map(|((v, l), b)| v * (0.4 + apart(*l, *b) / 60.0))
                        .collect(),
                ],
                ..Default::default()
            };
            grid(&lit, 0, mid, cell, false, 0.0)
        })
        .collect();
    let n = g.len();
    if n < 3 {
        return ([0.0; 2], c.fps as f32);
    }
    let same = |a: &[f32], b: &[f32], dx: i32, dy: i32| {
        let (mut ab, mut aa, mut bb) = (0.0, 1e-6, 1e-6);
        for y in 0..G as i32 {
            for x in 0..G as i32 {
                let (u, v) = (x + dx, y + dy);
                if u < 0 || v < 0 || u >= G as i32 || v >= G as i32 {
                    continue;
                }
                let (p, q) = (a[(y * G as i32 + x) as usize], b[(v * G as i32 + u) as usize]);
                ab += p * q;
                aa += p * p;
                bb += q * q;
            }
        }
        ab / f32::sqrt(aa * bb)
    };
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for lag in [1usize, 3] {
        for i in 0..n.saturating_sub(lag) {
            let (a, b) = (&g[i], &g[i + lag]);
            if a.iter().sum::<f32>() < 2.0 || b.iter().sum::<f32>() < 2.0 {
                continue;
            }
            let (mut best, mut to) = (same(a, b, 0, 0) + 0.004, (0, 0));
            for dy in -5..=5 {
                for dx in -5..=5 {
                    let s = same(a, b, dx, dy) - 0.0005 * (dx * dx + dy * dy) as f32;
                    if s > best {
                        (best, to) = (s, (dx, dy));
                    }
                }
            }
            let k = cell / radius * rate / lag as f32;
            xs.push(to.0 as f32 * k);
            ys.push(-to.1 as f32 * k);
        }
    }
    // How long until the picture is half another one.
    let avg: Vec<f32> = (0..G * G).map(|p| g.iter().map(|f| f[p]).sum::<f32>() / n as f32).collect();
    let off: Vec<Vec<f32>> = g.iter().map(|f| f.iter().zip(&avg).map(|(a, b)| a - b * 0.8).collect()).collect();
    let mut last = n as f32 / rate;
    let mut before = 1.0;
    for lag in 1..n.saturating_sub(1) {
        let s = mean(&(0..n - lag).map(|i| same(&off[i], &off[i + lag], 0, 0)).collect::<Vec<_>>());
        if s < 0.5 {
            last = (lag as f32 - (0.5 - s) / (before - s).max(1e-3)) / rate;
            break;
        }
        before = s;
    }
    ([mean(&xs), mean(&ys)], last.max(0.02))
}

/// Pixels of a side of the square the look is judged on.
const L: usize = 72;

/// Share that is a hard edge, and how strong its structure is in fine,
/// middling and coarse steps.
fn detail(c: &Cutout, mid: [f32; 2], radius: f32, blurred: f32) -> [f32; 4] {
    let mut sums = [0.0f32; 4];
    let mut n = 0.0;
    let cell = radius * 3.4 / L as f32;
    for k in 0..K {
        let i = c.moment(k, K);
        let (mut l, mut cover) = (vec![0.0; L * L], vec![0.0; L * L]);
        let at = |x: f32, y: f32| {
            let (x, y) = (x.clamp(0.0, c.width as f32 - 1.001), y.clamp(0.0, c.height as f32 - 1.001));
            let (u, v) = (x.fract(), y.fract());
            let p = y as usize * c.width + x as usize;
            let (dx, dy) = (usize::from(c.width > 1), if c.height > 1 { c.width } else { 0 });
            let mix = |f: &dyn Fn(usize) -> f32| {
                (f(p) * (1.0 - u) + f(p + dx) * u) * (1.0 - v) + (f(p + dy) * (1.0 - u) + f(p + dx + dy) * u) * v
            };
            (
                mix(&|q| c.behind[q][0] + (c.lab[i][q][0] - c.behind[q][0]) * c.cover[i][q].min(1.0)),
                mix(&|q| c.cover[i][q]),
            )
        };
        for (q, (a, b)) in l.iter_mut().zip(&mut cover).enumerate() {
            let x = mid[0] + ((q % L) as f32 + 0.5 - L as f32 / 2.0) * cell;
            let y = mid[1] + ((q / L) as f32 + 0.5 - L as f32 / 2.0) * cell;
            (*a, *b) = at(x, y);
        }
        let area: f32 = cover.iter().sum();
        if area < 8.0 {
            continue;
        }
        // As coarse as the coarser of the two.
        let r = blurred.round() as usize;
        if r > 0 {
            l = blur(&l, L, L, r);
            cover = blur(&cover, L, L, r);
        }
        let (mut hard, mut rim) = (0.0, 1e-3);
        for y in 1..L - 1 {
            for x in 1..L - 1 {
                let p = y * L + x;
                let g = ((cover[p + 1] - cover[p - 1]).powi(2) + (cover[p + L] - cover[p - L]).powi(2)).sqrt() * 0.5;
                hard += g * g;
                rim += g;
            }
        }
        let mut row = [hard / rim, 0.0, 0.0, 0.0];
        let mut from = l;
        for (band, v) in row[1..].iter_mut().enumerate() {
            let to = blur(&from, L, L, 1 << band);
            *v = from
                .iter()
                .zip(&to)
                .zip(&cover)
                .map(|((a, b), c)| (a - b).abs() * c.min(1.0))
                .sum::<f32>()
                / area;
            from = to;
        }
        sums.iter_mut().zip(row).for_each(|(s, v)| *s += v);
        n += 1.0;
    }
    sums.map(|s| s / f32::max(n, 1.0))
}

/// The handful of colours that say most, with their share in percent, and
/// each picked colour's swatch.
fn swatches(all: &[[f32; 3]]) -> (Vec<(String, f32)>, Vec<[f32; 3]>) {
    if all.is_empty() {
        return Default::default();
    }
    // Starts far apart, then settles.
    let mut mids = vec![all[all.len() / 2]];
    while mids.len() < 5 {
        let near = |c: &[f32; 3]| mids.iter().map(|m| apart(*m, *c)).fold(f32::MAX, f32::min);
        let mut far: Vec<(f32, [f32; 3])> = all.iter().step_by(3).map(|c| (near(c), *c)).collect();
        far.sort_by(|a, b| a.0.total_cmp(&b.0));
        let pick = far[far.len() * 97 / 100];
        if pick.0 < 9.0 {
            break;
        }
        mids.push(pick.1);
    }
    let mut share = vec![0.0f32; mids.len()];
    for _ in 0..8 {
        let mut sum = vec![[0.0f32; 3]; mids.len()];
        share.fill(0.0);
        for c in all {
            let k = (0..mids.len())
                .min_by(|a, b| apart(mids[*a], *c).total_cmp(&apart(mids[*b], *c)))
                .unwrap_or(0);
            (0..3).for_each(|i| sum[k][i] += c[i]);
            share[k] += 1.0;
        }
        for (m, (s, n)) in mids.iter_mut().zip(sum.iter().zip(&share)) {
            if *n > 0.0 {
                *m = s.map(|v| v / n);
            }
        }
    }
    let mut order: Vec<usize> = (0..mids.len()).filter(|k| share[*k] > 0.0).collect();
    order.sort_by(|a, b| share[*b].total_cmp(&share[*a]));
    let n = all.len() as f32;
    (
        order
            .iter()
            .map(|&k| (hex_of(mids[k]), (share[k] / n * 100.0).round()))
            .filter(|s| s.1 >= 2.0)
            .collect(),
        order.iter().map(|&k| mids[k]).collect(),
    )
}

/// How far apart two spreads of colour are (Oklab steps): the work of
/// repainting one into the other, seen from several sides.
fn repaint(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return if a.is_empty() && b.is_empty() { 0.0 } else { 40.0 };
    }
    // Hue counts more than light, which depends on what lies behind.
    const WAYS: [[f32; 3]; 7] = [
        [0.8, 0.0, 0.0],
        [0.0, 1.6, 0.0],
        [0.0, 0.0, 1.6],
        [0.0, 1.13, 1.13],
        [0.0, 1.13, -1.13],
        [0.55, 0.8, 0.8],
        [0.55, -0.8, 0.8],
    ];
    let mut sum = 0.0;
    for way in WAYS {
        let line = |v: &[[f32; 3]]| {
            let mut l: Vec<f32> = v.iter().map(|c| c[0] * way[0] + c[1] * way[1] + c[2] * way[2]).collect();
            l.sort_by(f32::total_cmp);
            l
        };
        let (p, q) = (line(a), line(b));
        let n = p.len().min(q.len());
        sum += (0..n).map(|i| (p[i * p.len() / n] - q[i * q.len() / n]).abs()).sum::<f32>() / n as f32;
    }
    sum / WAYS.len() as f32
}

/// How much of two pictures lies on each other, looked at softly.
fn overlap(a: &[Vec<f32>; 2], b: &[Vec<f32>; 2]) -> f32 {
    let one = |a: &[f32], b: &[f32]| {
        let (mut lo, mut hi) = (0.0, 1e-3);
        for (p, q) in a.iter().zip(b) {
            lo += p.min(*q);
            hi += p.max(*q);
        }
        lo / hi
    };
    (one(&a[0], &b[0]) + one(&a[1], &b[1])) * 0.5
}

fn soft(g: &[f32]) -> [Vec<f32>; 2] {
    let one = blur(g, G, G, 1);
    let two = blur(&one, G, G, 3);
    [one, two]
}

/// 100 at no difference, 50 at `half`.
fn mark(d: f32, half: f32) -> f32 {
    100.0 * 0.5f32.powf((d / half).max(0.0).powf(1.2))
}

/// How many times one is the other, as a distance: ln.
fn times(a: f32, b: f32, least: f32) -> f32 {
    ((a.max(0.0) + least) / (b.max(0.0) + least)).ln().abs()
}

/// How the second of two is laid over the first.
#[derive(Clone, Copy)]
struct Laid {
    mid: [f32; 2],
    scale: f32,
    flip: bool,
    turn: f32,
}

struct Shapes {
    overlap: f32,
    laid: Laid,
}

/// Finds how `b` lies best over `a`.
fn lay(a: &Measured, cb: &Cutout, b: &Measured, pairs: &[(usize, usize)], turns: &[f32]) -> Shapes {
    let some: Vec<(usize, usize)> = pairs.iter().step_by((pairs.len() / 8).max(1)).copied().collect();
    let want: Vec<[Vec<f32>; 2]> = some.iter().map(|p| soft(&a.moments[p.0])).collect();
    let ids: Vec<usize> = some.iter().map(|p| cb.moment(p.1, K)).collect();
    let cell = |s: f32| b.radius * s * 2.0 * REACH / G as f32;
    let judge = |l: &Laid| {
        let s: f32 = ids
            .iter()
            .zip(&want)
            .map(|(&i, w)| overlap(w, &soft(&grid(cb, i, l.mid, cell(l.scale), l.flip, l.turn))))
            .sum();
        s / ids.len() as f32
    };
    let mut best: Option<(f32, Laid)> = None;
    for &turn in turns {
        for flip in [false, true] {
            let mut now = Laid {
                mid: b.mid,
                scale: 1.0,
                flip,
                turn,
            };
            let mut s = judge(&now);
            // A mirror only when it truly helps.
            let cost = if flip { 0.015 } else { 0.0 };
            for step in [0.24f32, 0.1, 0.05] {
                for _ in 0..4 {
                    let was = s;
                    for (dx, dy, ds) in [
                        (step, 0.0, 1.0),
                        (-step, 0.0, 1.0),
                        (0.0, step, 1.0),
                        (0.0, -step, 1.0),
                        (0.0, 0.0, 1.0 + step),
                        (0.0, 0.0, 1.0 / (1.0 + step)),
                    ] {
                        let next = Laid {
                            mid: [now.mid[0] + dx * b.radius, now.mid[1] + dy * b.radius],
                            scale: (now.scale * ds).clamp(0.6, 1.7),
                            ..now
                        };
                        let v = judge(&next);
                        if v > s + 1e-4 {
                            (s, now) = (v, next);
                        }
                    }
                    if s <= was + 1e-3 {
                        break;
                    }
                }
            }
            if best.as_ref().is_none_or(|b| s - cost > b.0) {
                best = Some((s - cost, now));
            }
        }
    }
    let (_, laid) = best.expect("at least one turn");
    let full = |p: &(usize, usize)| {
        overlap(
            &soft(&a.moments[p.0]),
            &soft(&grid(cb, cb.moment(p.1, K), laid.mid, cell(laid.scale), laid.flip, laid.turn)),
        )
    };
    Shapes {
        overlap: mean(&pairs.iter().map(full).collect::<Vec<_>>()),
        laid,
    }
}

fn gap<const N: usize>(a: &[f32; N], b: &[f32; N]) -> f32 {
    let (mut d, mut s) = (0.0, 1e-3);
    for (p, q) in a.iter().zip(b) {
        d += (p - q).abs();
        s += p.max(*q);
    }
    d / s
}

fn usual<const N: usize>(v: &[[f32; N]]) -> [f32; N] {
    std::array::from_fn(|k| v.iter().map(|r| r[k]).sum::<f32>() / v.len().max(1) as f32)
}

/// Which moments of the two belong together: a little earlier or later is
/// a matter of timing, not of shape.
fn pair(cost: &dyn Fn(usize, usize) -> f32) -> Vec<(usize, usize)> {
    const BAND: usize = 3;
    let mut sum = vec![[f32::MAX; K]; K];
    for i in 0..K {
        for j in i.saturating_sub(BAND)..(i + BAND + 1).min(K) {
            let before = match (i, j) {
                (0, 0) => 0.0,
                _ => {
                    let a = if i > 0 { sum[i - 1][j] + 0.02 } else { f32::MAX };
                    let b = if j > 0 { sum[i][j - 1] + 0.02 } else { f32::MAX };
                    let c = if i > 0 && j > 0 { sum[i - 1][j - 1] } else { f32::MAX };
                    a.min(b).min(c)
                }
            };
            sum[i][j] = before + cost(i, j);
        }
    }
    let (mut i, mut j) = (K - 1, K - 1);
    let mut out = vec![(i, j)];
    while (i, j) != (0, 0) {
        let at = |i: Option<usize>, j: Option<usize>| match (i, j) {
            (Some(i), Some(j)) => sum[i][j],
            _ => f32::MAX,
        };
        let (a, b, c) = (
            at(i.checked_sub(1), Some(j)),
            at(Some(i), j.checked_sub(1)),
            at(i.checked_sub(1), j.checked_sub(1)),
        );
        if c <= a && c <= b {
            (i, j) = (i - 1, j - 1);
        } else if a <= b {
            i -= 1;
        } else {
            j -= 1;
        }
        out.push((i, j));
    }
    out.reverse();
    out
}

/// How alike two effects are. `a` is the one to match.
pub fn alike(a: &Cutout, b: &Cutout) -> Alike {
    // Faint parts that grain hides in one do not count in the other.
    let (ga, gb) = (a.as_grainy_as(b.low), b.as_grainy_as(a.low));
    let (a, b) = (ga.as_ref().unwrap_or(a), gb.as_ref().unwrap_or(b));
    // What is small in its pictures is coarse: judge both as coarse.
    let first = [measure(a, 0.0), measure(b, 0.0)];
    let grain = |m: &Measured| L as f32 / (m.radius * 3.4);
    let blurred = ((grain(&first[0]).max(grain(&first[1])) - 1.0) * 0.5).clamp(0.0, 6.0);
    let [mut ma, mut mb] = first;
    if blurred >= 0.5 {
        ma.detail = detail(a, ma.mid, ma.radius, blurred);
        mb.detail = detail(b, mb.mid, mb.radius, blurred);
    }

    let near = |i: usize, j: usize| {
        let form = 1.0 - overlap(&soft(&ma.moments[i]), &soft(&mb.moments[j]));
        form + repaint(&ma.paints[i], &mb.paints[j]) / 60.0
    };
    let mut table = vec![[0.0f32; K]; K];
    for (i, row) in table.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate().skip(i.saturating_sub(3)).take(7) {
            *v = near(i, j);
        }
    }
    let loops = ma.told.goes_on && mb.told.goes_on;
    let pairs = pair(&|i, j| table[i][j]);

    // Colour: moment by moment, and all in all.
    let over = |m: &Measured| m.paints.iter().flatten().copied().collect::<Vec<_>>();
    let whole = repaint(&over(&ma), &over(&mb));
    let each = mean(
        &pairs
            .iter()
            .map(|&(i, j)| repaint(&ma.paints[i], &mb.paints[j]))
            .collect::<Vec<_>>(),
    );
    // Of what burns on and on no moment belongs to one of the other's.
    let colour_gap = if loops {
        whole * 0.85 + each * 0.15
    } else {
        whole * 0.6 + each * 0.4
    };
    let colour = mark(colour_gap - 0.6, 6.5);

    // Shape.
    let mut shapes = lay(&ma, b, &mb, &pairs, &[0.0]);
    if loops {
        let own = |c: &Cutout, m: &Measured, l: Option<&Laid>| {
            let l = l.copied().unwrap_or(Laid {
                mid: m.mid,
                scale: 1.0,
                flip: false,
                turn: 0.0,
            });
            let cell = m.radius * l.scale * 2.0 * REACH / G as f32;
            let mut sum = vec![0.0; G * G];
            for k in 0..K {
                let g = grid(c, c.moment(k, K), l.mid, cell, l.flip, l.turn);
                sum.iter_mut().zip(g).for_each(|(s, v)| *s += v / K as f32);
            }
            soft(&sum)
        };
        let mean = overlap(&own(a, &ma, None), &own(b, &mb, Some(&shapes.laid)));
        shapes.overlap = shapes.overlap.max(0.35 * shapes.overlap + 0.65 * mean);
    }
    let (rays, waves) = if loops {
        (gap(&usual(&ma.rays), &usual(&mb.rays)), gap(&usual(&ma.waves), &usual(&mb.waves)))
    } else {
        (
            mean(&pairs.iter().map(|&(i, j)| gap(&ma.rays[i], &mb.rays[j])).collect::<Vec<_>>()),
            mean(&pairs.iter().map(|&(i, j)| gap(&ma.waves[i], &mb.waves[j])).collect::<Vec<_>>()),
        )
    };
    let apiece = mean(
        &pairs
            .iter()
            .map(|&(i, j)| times(ma.pieces[i], mb.pieces[j], 1.0))
            .collect::<Vec<_>>(),
    );
    let wide = times(ma.told.wide, mb.told.wide, 0.1);
    let form = |o: f32| {
        0.5 * mark(0.88 - o, 0.36)
            + 0.18 * mark(rays - 0.12, 0.28)
            + 0.1 * mark(waves - 0.15, 0.35)
            + 0.1 * mark(apiece - 0.2, 0.4)
            + 0.12 * mark(wide - 0.04, 0.36)
    };
    let shape = form(shapes.overlap);
    // Would it fit if it lay another way?
    let mut turn_deg = None;
    if shapes.overlap < 0.55 {
        let turns: Vec<f32> = (1..12).map(|k| k as f32 * std::f32::consts::TAU / 12.0).collect();
        let other = lay(&ma, b, &mb, &pairs, &turns);
        if other.overlap > shapes.overlap + 0.12 {
            let mut d = other.laid.turn.to_degrees();
            if other.laid.flip {
                d = -d;
            }
            turn_deg = Some(if d > 180.0 { d - 360.0 } else { d });
        }
    }

    // Timing.
    let (ta, tb) = (&ma.told, &mb.told);
    let long = times(ta.seconds, tb.seconds, 0.03);
    let curve = {
        // Of two that do not end, what both show.
        let long = if loops {
            ta.seconds.min(tb.seconds)
        } else {
            ta.seconds.max(tb.seconds)
        };
        let n = (long * 60.0) as usize + 1;
        let at = |m: &Measured, k: usize| m.curve.get((k as f32 / 60.0 * m.fps) as usize).copied().unwrap_or(0.0);
        let (mut d, mut s) = (0.0, 1e-3);
        for k in 0..n {
            let (p, q) = (at(&ma, k), at(&mb, k));
            d += (p - q).abs();
            s += p.max(q);
        }
        d / s
    };
    let peak = times(ta.biggest_at, tb.biggest_at, 0.12);
    let flick = times(ma.flicker, mb.flicker, 0.03);
    let timing = if loops && !a.open[0] && !b.open[0] {
        0.6 * mark(curve - 0.05, 0.38) + 0.2 * mark(flick, 0.9) + 0.2 * mark(times(ta.half_at[0], tb.half_at[0], 0.12), 0.8)
    } else if loops {
        0.5 * mark(flick, 0.9) + 0.5 * mark(times(ta.changes_in, tb.changes_in, 0.03), 0.6)
    } else if ta.goes_on != tb.goes_on {
        0.5 * mark(curve, 0.5) + 0.2 * mark(flick, 0.9) + 0.3 * mark(peak, 0.8)
    } else {
        0.4 * mark(long - 0.03, 0.45) + 0.4 * mark(curve - 0.05, 0.38) + 0.2 * mark(peak - 0.05, 0.7)
    };

    // Motion.
    let mut db = tb.drift;
    if shapes.laid.flip {
        db[0] = -db[0];
    }
    let drift = ((ta.drift[0] - db[0]).powi(2) + (ta.drift[1] - db[1]).powi(2)).sqrt();
    let fast = drift / (0.5 + (ta.drift[0].hypot(ta.drift[1])).max(db[0].hypot(db[1])));
    let last = times(ta.changes_in, tb.changes_in, 0.03);
    let grow = times(ma.growth, mb.growth, 0.6);
    let motion = 0.4 * mark(last, 0.8) + 0.35 * mark(fast, 0.6) + 0.25 * mark(grow, 0.8);

    // Look.
    let fine: Vec<f32> = (1..4).map(|k| times(ma.detail[k], mb.detail[k], 0.4)).collect();
    let hard = times(ma.detail[0], mb.detail[0], 0.02);
    let look = 0.4 * mark(hard, 0.6) + 0.6 * mark(mean(&fine), 0.55);

    let parts = Parts {
        colour,
        shape,
        timing,
        motion,
        look,
    };
    // One bad part spoils the whole more than a good one saves it.
    let score = [(colour, 0.22), (shape, 0.38), (timing, 0.16), (motion, 0.12), (look, 0.12)]
        .iter()
        .map(|(v, w)| v.max(20.0).ln() * w)
        .sum::<f32>()
        .exp();
    let differences = words(&ma, &mb, &parts, loops, turn_deg);
    let round = |v: f32| (v * 10.0).round() / 10.0;
    Alike {
        score: round(score),
        parts: Parts {
            colour: round(colour),
            shape: round(shape),
            timing: round(timing),
            motion: round(motion),
            look: round(look),
        },
        differences,
        clip: ma.told,
        yours: mb.told,
        mirrored: shapes.laid.flip,
        turn_deg,
    }
}

/// "2.1 times", "a third".
fn ratio(k: f32) -> String {
    format!("{k:.1} times")
}

fn words(a: &Measured, b: &Measured, p: &Parts, loops: bool, turn: Option<f32>) -> Vec<String> {
    let (ta, tb) = (&a.told, &b.told);
    let mut out: Vec<(f32, String)> = Vec::new();
    let k = tb.seconds / ta.seconds.max(0.02);
    if !loops && !(0.8..1.25).contains(&k) && !ta.goes_on {
        let way = if k > 1.0 { "too long" } else { "too short" };
        out.push((
            p.timing,
            format!(
                "timing: the clip's effect lasts {:.2} s, yours {:.2} s: {way}; `pace={:.2}` on a `use` line, or lives {} as long",
                ta.seconds,
                tb.seconds,
                k,
                ratio(1.0 / k)
            ),
        ));
    }
    if ta.goes_on != tb.goes_on {
        out.push((
            p.timing,
            if ta.goes_on {
                "timing: the clip's effect goes on through the whole piece, yours ends: make it a `loop`, or cut the clip to one go with from and to".into()
            } else {
                format!("timing: the clip's effect ends after {:.2} s, yours goes on", ta.seconds)
            },
        ));
    }
    if !loops && (ta.biggest_at - tb.biggest_at).abs() > 0.06 + 0.12 * ta.seconds {
        out.push((
            p.timing + 5.0,
            format!(
                "timing: the clip's is biggest {:.2} s after its start, yours after {:.2} s",
                ta.biggest_at, tb.biggest_at
            ),
        ));
    }
    if !loops && !ta.goes_on && !tb.goes_on {
        let (x, y) = (ta.seconds - ta.half_at[1], tb.seconds - tb.half_at[1]);
        if (x - y).abs() > 0.08 + 0.15 * ta.seconds {
            out.push((
                p.timing + 8.0,
                format!(
                    "timing: the clip's takes {x:.2} s to go from half its size to nothing, yours {y:.2} s: {} at the end",
                    if x > y { "let it die away longer" } else { "end it more suddenly" }
                ),
            ));
        }
    }
    let half = |t: &Told| (t.half_at[0], t.seconds);
    if !loops && (half(ta).0 - half(tb).0).abs() > 0.05 + 0.1 * ta.seconds {
        out.push((
            p.timing + 6.0,
            format!(
                "timing: the clip's has half its size after {:.2} s, yours after {:.2} s: {}",
                ta.half_at[0],
                tb.half_at[0],
                if ta.half_at[0] < tb.half_at[0] {
                    "start bigger (`:out`, `:snap`)"
                } else {
                    "let it build up"
                }
            ),
        ));
    }

    if p.colour < 82.0 {
        let list = |t: &Told| {
            let l: Vec<String> = t.colours.iter().take(4).map(|(c, n)| format!("{c} {n:.0}%")).collect();
            l.join(", ")
        };
        let all = |m: &Measured| m.paints.iter().flatten().copied().collect::<Vec<_>>();
        let avg = |v: &[[f32; 3]], i: usize| v.iter().map(|c| c[i]).sum::<f32>() / v.len().max(1) as f32;
        let (x, y) = (all(a), all(b));
        let light = avg(&y, 0) - avg(&x, 0);
        let rich = |v: &[[f32; 3]]| v.iter().map(|c| c[1].hypot(c[2])).sum::<f32>() / v.len().max(1) as f32;
        let mut how = Vec::new();
        if light.abs() > 7.0 {
            how.push(if light > 0.0 { "too light" } else { "too dark" });
        }
        let r = rich(&y) - rich(&x);
        if r.abs() > 4.0 {
            how.push(if r > 0.0 { "too colourful" } else { "too pale" });
        }
        let hue = |v: &[[f32; 3]]| avg(v, 2).atan2(avg(v, 1)).to_degrees();
        let turned = (hue(&x) - hue(&y) + 540.0).rem_euclid(360.0) - 180.0;
        if turned.abs() > 25.0 && rich(&x) > 4.0 && rich(&y) > 4.0 {
            how.push("another hue");
        }
        let how = if how.is_empty() {
            String::new()
        } else {
            format!(" ({})", how.join(", "))
        };
        out.push((p.colour, format!("colour: the clip has {}; yours {}{how}", list(ta), list(tb))));
        // When in its life the colours part most.
        let gap: Vec<f32> = (0..K).map(|i| repaint(&a.paints[i], &b.paints[i])).collect();
        let third = |k: usize| mean(&gap[k * K / 3..(k + 1) * K / 3]);
        let g = [third(0), third(1), third(2)];
        let most = (0..3).max_by(|x, y| g[*x].total_cmp(&g[*y])).unwrap_or(0);
        if g[most] > 1.6 * g.iter().copied().fold(f32::MAX, f32::min) && g[most] > 9.0 {
            out.push((
                p.colour + 10.0,
                format!(
                    "colour: it is furthest off {} its life",
                    ["at the start of", "in the middle of", "at the end of"][most]
                ),
            ));
        }
    }

    if p.shape < 82.0 {
        if let Some(d) = turn {
            out.push((
                p.shape - 5.0,
                format!(
                    "shape: it would fit much better turned {:.0} degrees {} in the picture: aim it another way, or look `from` another side",
                    d.abs(),
                    if d > 0.0 { "counter-clockwise" } else { "clockwise" }
                ),
            ));
        }
        let mut say = |bad: bool, s: String| {
            if bad {
                out.push((p.shape, s));
            }
        };
        let w = tb.wide / ta.wide.max(0.05);
        say(
            !(0.75..1.33).contains(&w),
            format!(
                "shape: the clip's is {:.1} times as wide as high, yours {:.1}: make it {}",
                ta.wide,
                tb.wide,
                if w > 1.0 { "taller or narrower" } else { "wider or lower" }
            ),
        );
        let n = (tb.pieces + 0.5) / (ta.pieces + 0.5);
        say(
            !(0.6..1.7).contains(&n),
            format!(
                "shape: the clip's is in about {:.0} pieces at a time, yours in {:.0}: {}",
                ta.pieces.max(1.0),
                tb.pieces.max(1.0),
                if n > 1.0 {
                    "fewer and larger things"
                } else {
                    "more and smaller things (`count`, `rate`)"
                }
            ),
        );
        let ring = |m: &Measured| {
            let r: Vec<[f32; 10]> = m.rays.clone();
            let at = |k: std::ops::Range<usize>| mean(&r.iter().map(|v| mean(&v[k.clone()])).collect::<Vec<_>>());
            (at(0..2), at(3..6))
        };
        let ((ai, ao), (bi, bo)) = (ring(a), ring(b));
        say(
            ai < 0.6 * ao && bi > 0.9 * bo,
            "shape: the clip's is hollow in the middle, yours is full there: a `ring`, or eat the middle away".into(),
        );
        say(
            bi < 0.6 * bo && ai > 0.9 * ao,
            "shape: yours is hollow in the middle, the clip's is full there".into(),
        );
        let f = tb.full / ta.full.max(0.02);
        say(
            !(0.65..1.55).contains(&f),
            format!(
                "shape: the clip's fills {:.0}% of the space round it, yours {:.0}%: {}",
                ta.full * 100.0,
                tb.full * 100.0,
                if f > 1.0 {
                    "thinner or fewer things"
                } else {
                    "bigger or more things"
                }
            ),
        );
    }

    if p.motion < 85.0 {
        let l = tb.changes_in / ta.changes_in.max(0.01);
        if !(0.6..1.7).contains(&l) {
            out.push((
                p.motion,
                format!(
                    "motion: the clip's shape is half changed after {:.2} s, yours after {:.2} s: {}",
                    ta.changes_in,
                    tb.changes_in,
                    if l > 1.0 {
                        "more `speed`, `flow`, `boil`, shorter lives"
                    } else {
                        "slower `speed` and `flow`, longer lives"
                    }
                ),
            ));
        }
        let way = |d: [f32; 2]| {
            let s = d[0].hypot(d[1]);
            if s < 0.25 {
                return "stays in place".to_string();
            }
            let a = d[1].atan2(d[0]).to_degrees().rem_euclid(360.0);
            let names = [
                "right",
                "up and right",
                "up",
                "up and left",
                "left",
                "down and left",
                "down",
                "down and right",
            ];
            format!("moves {} at {s:.1} of its radii a second", names[((a + 22.5) / 45.0) as usize % 8])
        };
        let d = (ta.drift[0] - tb.drift[0]).hypot(ta.drift[1] - tb.drift[1]);
        if d > 0.35 + 0.35 * ta.drift[0].hypot(ta.drift[1]) {
            out.push((
                p.motion + 4.0,
                format!("motion: the clip's {}, yours {}", way(ta.drift), way(tb.drift)),
            ));
        }
        let g = (b.growth + 0.3) / (a.growth + 0.3);
        if !(0.55..1.8).contains(&g) {
            out.push((
                p.motion + 6.0,
                format!(
                    "motion: at its fastest yours grows {} as fast as the clip's",
                    ratio(b.growth.max(0.01) / a.growth.max(0.01))
                ),
            ));
        }
    }

    if p.look < 80.0 {
        let h = (tb.hard + 0.02) / (ta.hard + 0.02);
        if !(0.7..1.4).contains(&h) {
            out.push((
                p.look,
                if h > 1.0 {
                    "look: yours has harder edges than the clip's: `soft`, `fade`, or `look real`".into()
                } else {
                    "look: yours has softer edges than the clip's: less `soft` and `glow`, `look drawn`, `eaten` in place of `fade`".into()
                },
            ));
        }
        let f = (b.detail[1] + b.detail[2] + 0.3) / (a.detail[1] + a.detail[2] + 0.3);
        if !(0.65..1.5).contains(&f) {
            out.push((
                p.look + 2.0,
                if f > 1.0 {
                    "look: yours has more light and shade inside than the clip's: flatter colours, fewer things over each other".into()
                } else {
                    "look: the clip's has more light and shade inside: a brighter `core`, a darker `edge`, more `rough`, more layers".into()
                },
            ));
        }
    }
    if ta.flashes.len() != tb.flashes.len() {
        let l: Vec<String> = ta.flashes.iter().take(6).map(|t| format!("{t:.2} s")).collect();
        out.push((
            60.0,
            if ta.flashes.is_empty() {
                "flashes: yours flashes the whole picture, the clip does not".into()
            } else {
                format!(
                    "flashes: the clip's whole picture changes at {} ({} in yours): `flash` or `impact`",
                    l.join(", "),
                    tb.flashes.len()
                )
            },
        ));
    }
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    out.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{Behind, Clip, cutout};

    /// A disc that grows and goes, over a wall with stripes.
    struct Blast {
        colour: [u8; 3],
        seconds: f32,
        hollow: bool,
        /// Where its middle is, and how large it gets.
        at: [f32; 2],
        size: f32,
        /// How the camera moves, pixels a picture.
        pan: f32,
    }

    const BLAST: Blast = Blast {
        colour: [255, 160, 40],
        seconds: 0.5,
        hollow: false,
        at: [120.0, 80.0],
        size: 40.0,
        pan: 0.0,
    };

    fn film(b: &Blast) -> Cutout {
        let (w, h, fps) = (240usize, 160usize, 30.0f32);
        let frames = (0..36)
            .map(|i| {
                let t = (i as f32 / fps - 0.2) / b.seconds;
                let slid = (b.pan * i as f32) as i32;
                (0..w * h)
                    .flat_map(|p| {
                        let (x, y) = ((p % w) as i32 + slid, (p / w) as i32);
                        let d = ((x as f32 - b.at[0]).powi(2) + (y as f32 - b.at[1]).powi(2)).sqrt() / b.size;
                        let r = (t * 3.0).min(1.0);
                        let on = (0.0..1.0).contains(&t) && d < r && !(b.hollow && d < r * 0.7);
                        let wall = if (x / 17 + y / 23) % 2 == 0 { [40, 50, 60] } else { [70, 66, 50] };
                        if on { b.colour } else { wall }
                    })
                    .collect()
            })
            .collect();
        let clip = Clip {
            width: w,
            height: h,
            fps: fps as f64,
            frames,
        };
        cutout(&clip, &Behind::Find).unwrap()
    }

    #[test]
    fn place_size_and_camera_do_not_count() {
        let a = film(&BLAST);
        assert!(!a.open[0] && !a.open[1], "{:?}", a.open);
        assert!(alike(&a, &a).score > 99.0);
        let far = film(&Blast {
            at: [70.0, 60.0],
            size: 24.0,
            ..BLAST
        });
        let moved = film(&Blast { pan: 1.5, ..BLAST });
        assert!(moved.camera > 0.1, "{}", moved.camera);
        for b in [far, moved] {
            let r = alike(&a, &b);
            assert!(r.score > 88.0, "{r:?}");
        }
    }

    /// Flames that climb before black look like a camera that sinks, and
    /// fill the same places for so long that they could pass for a wall.
    #[test]
    fn rising_flames_are_not_a_moving_camera() {
        let (w, h) = (160usize, 96usize);
        let shown = |i: usize, p: usize| {
            let (x, y) = (p % w, p / w + 2 * i);
            (40..120).contains(&x) && (x / 9 + y / 13) % 3 != 0
        };
        let frames = (0..30)
            .map(|i| {
                let heat = |p: usize| ((p % w * 7 + (p / w + 2 * i) * 11 + i * 29) % 90) as u8;
                let colour = |p| {
                    if shown(i, p) {
                        [160 + heat(p), 50 + heat(p), 10]
                    } else {
                        [0, 0, 0]
                    }
                };
                (0..w * h).flat_map(colour).collect()
            })
            .collect();
        let c = cutout(
            &Clip {
                width: w,
                height: h,
                fps: 30.0,
                frames,
            },
            &Behind::Find,
        )
        .unwrap();
        assert_eq!(c.camera, 0.0);
        let black = crate::clip::lab([0, 0, 0]);
        assert!(c.behind.iter().all(|b| (b[0] - black[0]).abs() < 1.0), "the place is black");
    }

    #[test]
    fn each_part_sees_its_own_fault() {
        let a = film(&BLAST);
        let low = |b: Blast| {
            let r = alike(&a, &film(&b));
            let p = r.parts;
            (r.clone(), [p.colour, p.shape, p.timing], r.differences.join("\n"))
        };
        let (r, [colour, shape, timing], said) = low(Blast {
            colour: [40, 90, 255],
            ..BLAST
        });
        assert!(
            colour < 30.0 && shape > 90.0 && timing > 90.0 && said.contains("another hue"),
            "{r:?}"
        );
        let (r, [colour, shape, timing], said) = low(Blast { hollow: true, ..BLAST });
        assert!(shape < 75.0 && colour > 75.0 && timing > 75.0 && said.contains("hollow"), "{r:?}");
        let (r, [colour, shape, timing], said) = low(Blast { seconds: 0.9, ..BLAST });
        assert!(timing < 65.0 && colour > 85.0 && shape > 80.0 && said.contains("too long"), "{r:?}");
    }

    #[test]
    fn nothing_there_is_said() {
        let still = Clip {
            width: 64,
            height: 48,
            fps: 30.0,
            frames: vec![vec![90; 64 * 48 * 3]; 12],
        };
        assert!(cutout(&still, &Behind::Find).unwrap_err().contains("no effect"));
        assert!(cutout(&Clip::default(), &Behind::Find).is_err());
    }
}
