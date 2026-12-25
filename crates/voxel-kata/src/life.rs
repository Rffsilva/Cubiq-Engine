//! What a writer leaves out: a small net that learned, from recordings of
//! real people put down as a few key poses, what they really did between and
//! beside those poses. `life 1` in the language.

use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

use glam::{DQuat, DVec3};

use crate::body::{Body, numbers, signs, stem, turn};
use crate::held::unroll;
use crate::motion::{Motion, lowest, place};
use crate::norms::limits;
use crate::play::{face, limb, reach};
use crate::real::gelu;

/// Frames a second the net knows.
const RATE: f64 = 30.0;
/// Frames to either side that it looks at.
const NEAR: usize = 60;
/// The bones of the body it learned on, in its order.
const BONES: usize = 21;
const INS: usize = BONES * 3 + 6 + (BONES - 1) * 6 + 4 + 1;
const OUTS: usize = BONES * 3 + 3;
const GROUPS: usize = 8;

struct Layer {
    /// `out * ins`
    weights: Vec<f32>,
    bias: Vec<f32>,
}

struct Net {
    wide: usize,
    first: Layer,
    /// Across time in groups, then across channels.
    blocks: Vec<(Layer, Layer)>,
    last: Layer,
}

impl Net {
    fn read(mut b: &[u8]) -> Option<Self> {
        let mut take = |n: usize| {
            let (a, rest) = b.split_at_checked(n)?;
            b = rest;
            Some(a)
        };
        let size: Vec<usize> = take(8)?.as_chunks().0.iter().map(|c| u32::from_le_bytes(*c) as usize).collect();
        let mut layer = |outs: usize, ins: usize| -> Option<Layer> {
            let mut floats =
                |n: usize| -> Option<Vec<f32>> { Some(take(4 * n)?.as_chunks().0.iter().map(|c| f32::from_le_bytes(*c)).collect()) };
            let (scale, bias) = (floats(outs)?, floats(outs)?);
            let weights = take(outs * ins)?
                .iter()
                .enumerate()
                .map(|(i, x)| f32::from(x.cast_signed()) * scale[i / ins])
                .collect();
            Some(Layer { weights, bias })
        };
        let wide = size[0];
        let first = layer(wide, INS)?;
        let blocks = (0..size[1])
            .map(|_| Some((layer(wide, wide / GROUPS * 5)?, layer(wide, wide)?)))
            .collect::<Option<_>>()?;
        Some(Self {
            wide,
            first,
            blocks,
            last: layer(OUTS, wide)?,
        })
    }

    /// `x`: channel by channel, `n` frames each; so is the answer.
    fn ask(&self, x: &[f32], n: usize) -> Vec<f32> {
        let c = self.wide;
        let mut h = flat(&self.first, x, INS, n);
        for (i, (across, mix)) in self.blocks.iter().enumerate() {
            let step = [1isize, 2, 4, 8][i % 4];
            let g = c / GROUPS;
            let mut a = vec![0.0f32; c * n];
            for (o, a) in a.chunks_exact_mut(n).enumerate() {
                a.fill(across.bias[o]);
                let weights = &across.weights[o * g * 5..(o + 1) * g * 5];
                for j in 0..g {
                    let from = &h[(o / g * g + j) * n..][..n];
                    for d in 0..5 {
                        let off = (d as isize - 2) * step;
                        let (to, at) = ((-off).max(0) as usize, off.max(0) as usize);
                        if to.max(at) < n {
                            let w = weights[j * 5 + d];
                            a[to..].iter_mut().zip(&from[at..]).for_each(|(a, x)| *a += w * x);
                        }
                    }
                }
            }
            a.iter_mut().for_each(|x| *x = gelu(*x));
            h.iter_mut().zip(flat(mix, &a, c, n)).for_each(|(h, x)| *h += x);
        }
        h.iter_mut().for_each(|x| *x = gelu(*x));
        flat(&self.last, &h, c, n)
    }
}

/// A layer that looks at one frame at a time.
fn flat(l: &Layer, x: &[f32], ins: usize, n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; l.bias.len() * n];
    for (o, out) in out.chunks_exact_mut(n).enumerate() {
        out.fill(l.bias[o]);
        for (w, x) in l.weights[o * ins..(o + 1) * ins].iter().zip(x.chunks_exact(n)) {
            out.iter_mut().zip(x).for_each(|(a, x)| *a += w * x);
        }
    }
    out
}

fn net() -> Option<&'static Net> {
    static NET: OnceLock<Option<Net>> = OnceLock::new();
    NET.get_or_init(|| Net::read(include_bytes!("life.net"))).as_ref()
}

fn learned_on() -> &'static Body {
    static BODY: OnceLock<Body> = OnceLock::new();
    BODY.get_or_init(|| Body::human(1.75))
}

/// Whether the net knows this kind of body: a person with the usual bones.
pub fn knows(body: &Body) -> bool {
    order(body).is_some()
}

/// Where the net's bones are in a body.
fn order(body: &Body) -> Option<Vec<usize>> {
    if body.kind != "human" {
        return None;
    }
    let bones = &learned_on().bones;
    bones.iter().map(|b| body.bones.iter().position(|x| x.name == b.name)).collect()
}

/// The way the hips face along the floor, as cosine and sine.
fn way(q: DQuat) -> (f64, f64) {
    let (x, z) = (1.0 - 2.0 * (q.y * q.y + q.z * q.z), 2.0 * (q.x * q.z - q.y * q.w));
    let k = x.hypot(z).max(1e-4);
    (x / k, z / k)
}

/// Hands and feet that keep to the written place: the bone and, for a
/// second of play, how much (0 to 1).
pub(crate) type Kept<'a> = &'a dyn Fn(usize, f64) -> f64;

/// Give a written movement what real people add to it; `much` 0 to 1.
pub(crate) fn enliven(m: &mut Motion, much: f64, kept: Kept) {
    let (Some(net), Some(order)) = (net(), order(&m.body)) else {
        return;
    };
    let count = m.frames();
    if count < 2 || much <= 0.0 {
        return;
    }
    let bones = m.body.bones.len();
    let size = learned_on().bones[0].at.y / m.body.bones[0].at.y;
    // What the net sees: 30 frames a second; a loop goes round before and after.
    let lap = if m.looped {
        let k = count as f64 / (count - 1) as f64;
        (m.root[count - 1] - m.root[0]) * k * DVec3::new(1.0, 0.0, 1.0)
    } else {
        DVec3::ZERO
    };
    let long = m.length();
    let once = if m.looped {
        ((long * RATE).round() as usize).max(1)
    } else {
        (long * RATE + 1e-6) as usize + 1
    };
    let every = if m.looped { long / once as f64 } else { 1.0 / RATE };
    let rounds = if m.looped { NEAR.div_ceil(once) } else { 0 };
    let n = once * (2 * rounds + 1);
    let mut x = vec![0.0f32; INS * n];
    let mut ways = Vec::with_capacity(n);
    let mut last: Option<(DVec3, (f64, f64))> = None;
    for f in 0..n {
        let (round, at) = ((f / once) as f64 - rounds as f64, f % once);
        let (root, turns) = sample(m, at as f64 * every, lap);
        let root = (root + lap * round) * size;
        let turns: Vec<DQuat> = order.iter().map(|&i| turns[i]).collect();
        let p = place(learned_on(), root, &turns);
        let (c, s) = way(turns[0]);
        let level = |v: DVec3| DVec3::new(v.x * c + v.z * s, v.y, v.z * c - v.x * s);
        let mut k = 0;
        let mut put = |v: f64| {
            x[k * n + f] = v as f32;
            k += 1;
        };
        for p in &p.at {
            level(*p - root * DVec3::new(1.0, 0.0, 1.0))
                .to_array()
                .into_iter()
                .for_each(&mut put);
        }
        for (i, q) in turns.iter().enumerate() {
            let (mut a, mut b) = (*q * DVec3::X, *q * DVec3::Y);
            if i == 0 {
                (a, b) = (level(a), level(b));
            }
            for (a, b) in a.to_array().into_iter().zip(b.to_array()) {
                put(a);
                put(b);
            }
        }
        let (go, spin) = last.map_or((DVec3::ZERO, 0.0), |(r, (c0, s0))| (level(root - r), s * c0 - c * s0));
        (go * RATE * 0.5).to_array().into_iter().for_each(&mut put);
        put(spin * RATE * 0.3);
        put(1.0);
        last = Some((root, (c, s)));
        ways.push((c, s));
    }
    let said = net.ask(&x, n);
    let from = rounds * once;
    // What it adds in each of its frames: to the hips' place and to every turn.
    let adds: Vec<(DVec3, Vec<DQuat>)> = (from..from + once)
        .map(|f| {
            let o = |k: usize| f64::from(said[k * n + f]);
            let v = |k: usize| DVec3::new(o(k), o(k + 1), o(k + 2));
            let (c, s) = ways[f];
            let r = v(BONES * 3) * 0.1 * much / size;
            let turns = (0..BONES).map(|b| {
                let v = v(b * 3) * 0.5;
                DQuat::IDENTITY.slerp(DQuat::from_xyzw(v.x, v.y, v.z, 1.0).normalize(), much)
            });
            (DVec3::new(r.x * c - r.z * s, r.y, r.x * s + r.z * c), turns.collect())
        })
        .collect();
    let written = m.all_placed();
    let was = m.turns.clone();
    let mut free = vec![1.0; bones];
    for h in &m.body.held {
        for hand in std::iter::once(h.hand).chain(h.also.iter().map(|o| o.hand)) {
            free[hand] = 0.0;
            if let Some((up, mid)) = limb(&m.body, hand) {
                (free[up], free[mid]) = (0.5, 0.0);
            }
        }
    }
    for f in 0..count {
        let u = f as f64 / m.fps / every;
        let (a, u) = (u.floor() as usize, u.fract());
        let next = if m.looped { (a + 1) % once } else { (a + 1).min(once - 1) };
        let (a, b) = (&adds[if m.looped { a % once } else { a.min(once - 1) }], &adds[next]);
        m.root[f] += a.0.lerp(b.0, u);
        for (k, &i) in order.iter().enumerate() {
            let q = &mut m.turns[f * bones + i];
            // An arm that swings a thing goes where the thing needs it.
            let add = a.1[k].slerp(b.1[k], u);
            let add = DQuat::IDENTITY.slerp(add, free[i]);
            *q = within(&m.body.bones[i].name, *q, (*q * add).normalize());
        }
    }
    let stands: Vec<Vec<f64>> = (0..bones).map(|end| standing(m, &written, end)).collect();
    // What lies, sits or kneels on the floor still does; standing feet see
    // to themselves.
    for f in 0..count {
        let low = lowest(&m.body, &written[f]);
        let w = (1.0 - (low - 0.02) / 0.04).clamp(0.0, 1.0) * (1.0 - stands.iter().map(|s| s[f]).fold(0.0, f64::max));
        if w > 0.0 {
            m.root[f].y += (low - lowest(&m.body, &m.placed(f))) * w;
        }
    }
    // Feet that stand and hands that touch stay where they were written.
    for end in 0..bones {
        let Some((up, mid)) = limb(&m.body, end) else { continue };
        for f in 0..count {
            let w = kept(end, f as f64 / m.fps).max(stands[end][f]);
            if w <= 0.001 {
                continue;
            }
            let now = m.placed(f);
            let root = m.root[f];
            let turns = &mut m.turns[f * bones..(f + 1) * bones];
            for i in [up, mid, end] {
                turns[i] = turns[i].slerp(was[f * bones + i], w);
            }
            // The hinge bends first, then the forearm rolls.
            let (bent, roll) = unroll(turns[mid]);
            turns[mid] = bent;
            reach(&m.body, root, turns, end, now.at[end].lerp(written[f].at[end], w));
            turns[mid] = (turns[mid] * DQuat::from_rotation_y(roll)).normalize();
            face(&m.body, root, turns, end, now.rot[end].slerp(written[f].rot[end], w));
        }
    }
}

/// A turn kept to what the joint does, unless the written one went further.
fn within(name: &str, was: DQuat, now: DQuat) -> DQuat {
    let Some(l) = limits(stem(name)) else { return now };
    if matches!(stem(name), "elbow" | "knee") {
        // A hinge: it bends, and the shin or forearm rolls about itself.
        let parts = |q: DQuat| {
            let e = q * -DVec3::Y;
            let bend = e.x.atan2(-e.y);
            let r = DQuat::from_rotation_z(-bend) * q;
            (bend, 2.0 * r.y.atan2(r.w))
        };
        let round = |x: f64| (x + PI).rem_euclid(TAU) - PI;
        let ((a, ra), (b, rb)) = (parts(was), parts(now));
        let sign = signs(name)[0];
        let (w, more) = (a.to_degrees() * sign, round(b - a).to_degrees() * sign);
        let more = (w + more).clamp(l[0].0.min(w), l[0].1.max(w)) - w;
        return (DQuat::from_rotation_z((more * sign).to_radians()) * was * DQuat::from_rotation_y(round(rb - ra))).normalize();
    }
    let (a, b) = (numbers(name, was), numbers(name, now));
    let keep = |v: f64, w: f64, (lo, hi): (f64, f64)| v.clamp(lo.min(w), hi.max(w));
    let c = DVec3::new(keep(b.x, a.x, l[0]), keep(b.y, a.y, l[1]), keep(b.z, a.z, l[2]));
    if c == b { now } else { turn(name, c) }
}

/// A frame at a second of play; past the last frame of a loop comes the
/// first, one lap on.
fn sample(m: &Motion, t: f64, lap: DVec3) -> (DVec3, Vec<DQuat>) {
    let n = m.frames();
    let f = t * m.fps;
    let (a, u) = ((f + 1e-9).floor() as usize, (f - (f + 1e-9).floor()).max(0.0));
    let one = |f: usize| {
        if m.looped {
            (f % n, lap * (f / n) as f64)
        } else {
            (f.min(n - 1), DVec3::ZERO)
        }
    };
    let ((a, x), (b, y)) = (one(a), one(a + 1));
    let turns = m.turns_of(a).iter().zip(m.turns_of(b)).map(|(a, b)| a.slerp(*b, u)).collect();
    ((m.root[a] + x).lerp(m.root[b] + y, u), turns)
}

/// How much a foot stands on the floor in each frame of what was written.
fn standing(m: &Motion, written: &[crate::motion::Placed], end: usize) -> Vec<f64> {
    let n = written.len();
    if stem(&m.body.bones[end].name) != "foot" {
        return vec![0.0; n];
    }
    let rest = m.body.rest()[end].y;
    let slow = |f: usize| {
        let (a, b) = if f + 1 < n { (f, f + 1) } else { (n - 2, n - 1) };
        let speed = written[a].at[end].distance(written[b].at[end]) * m.fps;
        let high = written[f].at[end].y - rest;
        (1.0 - (speed - 0.2) / 0.3).clamp(0.0, 1.0) * (1.0 - (high - 0.03) / 0.05).clamp(0.0, 1.0)
    };
    let raw: Vec<f64> = (0..n).map(slow).collect();
    // Never at once.
    let w = (0.06 * m.fps).ceil() as isize;
    (0..n as isize)
        .map(|f| {
            let at = |k: isize| {
                if m.looped {
                    raw[k.rem_euclid(n as isize) as usize]
                } else {
                    raw[k.clamp(0, n as isize - 1) as usize]
                }
            };
            (f - w..=f + w).map(at).sum::<f64>() / (2 * w + 1) as f64
        })
        .collect()
}
