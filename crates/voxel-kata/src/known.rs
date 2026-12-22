//! What a movement looks like: the nearest of many real, named movements.

use schemars::JsonSchema;
use serde::Serialize;

use crate::body::stem;
use crate::eyes::{Facts, Sight};

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Likeness {
    pub what: String,
    /// Share of the nearest real movements that are this, 0 to 1.
    pub sure: f64,
}

pub const SIZE: usize = 64;

/// A movement as 64 numbers that do not depend on the body's size, where
/// it is or which way it faces.
pub fn describe(s: &Sight, f: &Facts) -> [f32; SIZE] {
    let mut d: Vec<f64> = Vec::with_capacity(SIZE);
    let n = s.frames();
    let h = s.height;
    let fps = 60.0;
    // Left and right by which moves more, so handedness does not matter.
    let find = |name: &str| s.m.body.index(name);
    let travel = |i: usize| {
        (1..n)
            .map(|k| (s.placed[k].at[i] - s.placed[k].at[0]).distance(s.placed[k - 1].at[i] - s.placed[k - 1].at[0]))
            .sum::<f64>()
    };
    for st in ["hand", "foot"] {
        let mut two: Vec<usize> = [format!("{st}_l"), format!("{st}_r")].iter().filter_map(|x| find(x)).collect();
        two.sort_by(|&a, &b| travel(b).total_cmp(&travel(a)));
        for i in two {
            let out = if s.m.body.bones[i].name.ends_with("_l") { -1.0 } else { 1.0 };
            let p: Vec<[f64; 3]> = (0..n)
                .map(|k| {
                    let v = s.local(k, s.placed[k].at[i] - s.placed[k].at[0]) / h;
                    [v.x, s.placed[k].at[i].y / h, v.z * out]
                })
                .collect();
            for ax in 0..3 {
                let x: Vec<f64> = p.iter().map(|v| v[ax]).collect();
                let m = x.iter().sum::<f64>() / n as f64;
                d.push(m);
                d.push((x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / n as f64).sqrt());
            }
            d.push(p.iter().map(|v| v[1]).fold(0.0, f64::max));
            let v: Vec<f64> = (4..n)
                .map(|k| (s.placed[k].at[i] - s.placed[k].at[0]).distance(s.placed[k - 4].at[i] - s.placed[k - 4].at[0]) * fps / 4.0 / h)
                .collect();
            d.push((v.iter().copied().fold(0.0, f64::max) + 0.1).ln());
            d.push((v.iter().sum::<f64>() / v.len().max(1) as f64 + 0.05).ln());
        }
    }
    let bones = s.m.body.bones.len();
    for st in ["elbow", "knee"] {
        let mut all: Vec<f64> = Vec::new();
        for (i, b) in s.m.body.bones.iter().enumerate() {
            if stem(&b.name) == st {
                all.extend((0..n).map(|k| crate::body::numbers(&b.name, s.m.turns[k * bones + i]).x / 90.0));
            }
        }
        let m = all.iter().sum::<f64>() / all.len().max(1) as f64;
        d.push(m);
        d.push((all.iter().map(|v| (v - m).powi(2)).sum::<f64>() / all.len().max(1) as f64).sqrt());
    }
    let up: Vec<f64> = s.placed.iter().map(|p| (p.rot[0] * glam::DVec3::Y).y).collect();
    let sec = f.seconds.max(0.3);
    d.push(up.iter().sum::<f64>() / n as f64);
    d.push(up.iter().copied().fold(1.0, f64::min));
    d.push((f.top_speed / h + 0.1).ln());
    let far = (f.travel[0].powi(2) + f.travel[1].powi(2)).sqrt();
    d.push((far / sec / h + 0.05).ln());
    d.push(f.travel[0] / far.max(0.3 * h));
    d.push((f.turned.abs() / sec / 90.0).min(4.0));
    d.push((f.turned.abs() / 180.0).min(3.0));
    d.push(f.somersaults.clamp(-2.0, 2.0));
    d.push(f.somersaults.abs().min(2.0));
    d.push(f.cartwheels.abs().min(2.0));
    d.push(f.airtime / sec * 2.0);
    d.push(f.jump_height / h * 3.0);
    d.push((f.steps as f64 / sec).min(6.0) / 2.0);
    d.push(f.hips_low);
    d.push(f.hips_high);
    d.push(f.both_feet);
    d.push(f.one_foot);
    d.push(f.on_hands);
    d.push(f.repeats.map_or(0.0, |r| 0.5 + r.min(4.0) / 2.0));
    d.push((sec + 0.5).ln());
    let mut out = [0f32; SIZE];
    for (o, v) in out.iter_mut().zip(&d) {
        *o = *v as f32;
    }
    out
}

/// About 1,500 named recordings from the CMU motion capture database, each
/// as its description: names joined by `|` and a newline, then the mean and
/// the spread of every number (f32), then a name's index and 64 bytes each.
static INDEX: &[u8] = include_bytes!("known.bin");

struct Index {
    names: Vec<&'static str>,
    mean: Vec<f32>,
    spread: Vec<f32>,
    rows: &'static [u8],
    count: Vec<f32>,
}

fn index() -> &'static Index {
    static ONCE: std::sync::OnceLock<Index> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let cut = INDEX.iter().position(|b| *b == b'\n').unwrap_or(0);
        let names: Vec<&str> = std::str::from_utf8(&INDEX[..cut]).unwrap_or_default().split('|').collect();
        let floats = |from: usize| -> Vec<f32> {
            let (four, _) = INDEX[from..from + SIZE * 4].as_chunks::<4>();
            four.iter().map(|c| f32::from_le_bytes(*c)).collect()
        };
        let rows = &INDEX[cut + 1 + SIZE * 8..];
        let mut count = vec![0.0; names.len()];
        for r in rows.chunks(SIZE + 1) {
            count[r[0] as usize] += 1.0;
        }
        Index {
            mean: floats(cut + 1),
            spread: floats(cut + 1 + SIZE * 4),
            names,
            rows,
            count,
        }
    })
}

/// The names a movement can be told as.
pub fn names() -> Vec<&'static str> {
    let mut v = index().names.clone();
    v.extend(["cartwheel", "handstand"]);
    v
}

/// The likeliest names of a person's movement, at most `k`. On people it
/// had not seen, the first name was right for 72% of 2,690 recordings and
/// one of the first three for 89%.
pub fn likeness(s: &Sight, f: &Facts, k: usize) -> Vec<Likeness> {
    let say = |what: &str, sure: f64| Likeness {
        what: what.into(),
        sure: (sure * 100.0).round() / 100.0,
    };
    // Too rare in the recordings to learn, but plain to count.
    if f.cartwheels.abs() >= 0.7 {
        return vec![say("cartwheel", 1.0)];
    }
    let turned = |g: usize| (s.placed[g].rot[0] * glam::DVec3::Y).y < -0.5 && s.hands.iter().any(|(_, on)| on[g]);
    if f.somersaults.abs() < 0.5 && (0..s.frames()).filter(|&g| turned(g)).count() * 5 >= s.frames() * 2 {
        return vec![say("handstand", 1.0)];
    }
    let x = index();
    let d: Vec<f32> = describe(s, f)
        .iter()
        .zip(x.mean.iter().zip(&x.spread))
        .map(|(v, (m, s))| ((v - m) / s * 32.0).round().clamp(-127.0, 127.0))
        .collect();
    let mut near: Vec<(f32, usize)> = x
        .rows
        .chunks(SIZE + 1)
        .map(|r| {
            let e: f32 = r[1..].iter().zip(&d).map(|(a, b)| (f32::from(a.cast_signed()) - b).powi(2)).sum();
            (e / 1024.0, r[0] as usize)
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut votes = vec![0.0f32; x.names.len()];
    for (e, c) in near.iter().take(9) {
        votes[*c] += 1.0 / (e + 3.0) / x.count[*c].sqrt();
    }
    let all: f32 = votes.iter().sum();
    let mut order: Vec<usize> = (0..votes.len()).filter(|&c| votes[c] > 0.05 * all).collect();
    order.sort_by(|&a, &b| votes[b].total_cmp(&votes[a]));
    order
        .into_iter()
        .take(k)
        .map(|c| say(x.names[c], f64::from(votes[c] / all)))
        .collect()
}
