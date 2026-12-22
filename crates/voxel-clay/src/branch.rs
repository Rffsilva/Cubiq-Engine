//! Trees and other branching things: branches grow toward the free space of
//! a crown, as real ones grow toward light, and thicken by what they carry.

use glam::Vec3;

use crate::noise::hash3;

#[derive(Clone, Copy, Debug)]
pub struct Tree {
    /// To the top of the crown.
    pub height: f32,
    /// Full sizes of the crown, an egg under the top.
    pub crown: Vec3,
    /// Where the crown stands beside the foot.
    pub lean: Vec3,
    /// Half thickness of the trunk at its foot.
    pub r: f32,
    /// How many twigs there are, about.
    pub twigs: usize,
    /// How crooked: 0 straight, 1 an old olive.
    pub gnarl: f32,
    /// How far branches hang: 0 to 1, less than 0 reaches up.
    pub droop: f32,
    pub seed: u32,
}

/// One branch from its fork to its tip.
#[derive(Clone, Debug)]
pub struct Bough {
    pub at: Vec<Vec3>,
    pub r: Vec<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Grown {
    /// Thickest first.
    pub boughs: Vec<Bough>,
    /// Places on the thin ends, and which way they grow: for leaves.
    pub twigs: Vec<(Vec3, Vec3)>,
}

struct Node {
    at: Vec3,
    from: usize,
    way: Vec3,
}

pub fn grow(t: &Tree) -> Grown {
    let rnd = |i: usize, k: i32| hash3(i as i32, k, 71, t.seed);
    let ball = |i: usize, k: i32| Vec3::new(rnd(i, k) - 0.5, rnd(i, k + 1) - 0.5, rnd(i, k + 2) - 0.5) * 2.0;
    let half = t.crown * 0.5;
    let mid = Vec3::Y * (t.height - half.y) + t.lean;
    // Free places in the crown, more of them near its skin.
    let want = (t.twigs as f32 * 2.6) as usize;
    let want = want.clamp(4, 3000);
    let mut free: Vec<Vec3> = (0..want * 12)
        .map(|i| ball(i, 0))
        .filter(|p| (0.12..1.0).contains(&p.length_squared()))
        .take(want * 2)
        .map(|p| mid + p * half)
        .filter(|p| p.y > t.height * 0.04)
        .collect();
    let room = (half.x * half.y * half.z * 4.2 / want as f32).cbrt();
    let step = (room * 0.42).max(t.height * 0.004);
    let (see, near) = (room * 6.0, step * 1.9);
    // The trunk, up into the crown.
    let mut nodes = vec![Node {
        at: Vec3::ZERO,
        from: usize::MAX,
        way: Vec3::Y,
    }];
    let top = (mid.y - half.y * 0.75).max(t.height * 0.08);
    let goal = Vec3::new(t.lean.x * 0.6, top, t.lean.z * 0.6);
    let wind = |s: f32, k: u32| crate::noise::smooth(Vec3::new(s * 2.2, k as f32 * 7.3, 0.5), t.seed);
    let n = (goal.length() / step).ceil() as usize;
    for i in 1..=n {
        let s = i as f32 / n as f32;
        let off = Vec3::new(wind(s, 1), 0.0, wind(s, 2)) * goal.length() * 0.14 * t.gnarl * s;
        let at = goal * s + off;
        let from = nodes.len() - 1;
        let way = (at - nodes[from].at).normalize_or(Vec3::Y);
        nodes.push(Node { at, from, way });
    }
    // Each free place pulls the nearest branch; reached ones are used up.
    let mut nearest: Vec<(usize, f32)> = vec![(0, f32::MAX); free.len()];
    let mut seen = 0;
    for round in 0..400 {
        for (p, n) in free.iter().zip(&mut nearest) {
            for (i, q) in nodes.iter().enumerate().skip(seen) {
                let d = (q.at - *p).length();
                if d < n.1 {
                    *n = (i, d);
                }
            }
        }
        seen = nodes.len();
        let mut keep = nearest.iter().map(|n| n.1 > near);
        free.retain(|_| keep.next().unwrap_or(false));
        nearest.retain(|n| n.1 > near);
        if free.is_empty() {
            break;
        }
        let mut pull: std::collections::BTreeMap<usize, Vec3> = Default::default();
        // Before anything is near, reach for the crown's middle.
        let far = nearest.iter().all(|n| n.1 > see);
        for (p, n) in free.iter().zip(&nearest) {
            if far || n.1 < see {
                *pull.entry(n.0).or_default() += (*p - nodes[n.0].at).normalize_or_zero();
            }
        }
        for (i, v) in pull {
            let q = &nodes[i];
            let crooked = ball(i * 7 + round, 9) * t.gnarl * 0.75;
            let thin = ((q.at - mid) / half).length().min(1.3);
            let sag = Vec3::NEG_Y * t.droop * 0.9 * thin;
            let way = (v.normalize_or_zero() + q.way * 0.45 + crooked + sag).normalize_or(q.way);
            let at = q.at + way * step;
            // Never the same way twice, or it would grow on the spot.
            if !nodes[i + 1..].iter().any(|o| (o.at - at).length() < step * 0.3) {
                nodes.push(Node { at, from: i, way });
            }
        }
        if nodes.len() == seen || nodes.len() > 24_000 {
            break;
        }
    }
    // What a branch carries makes it thick.
    let mut load = vec![0.0f32; nodes.len()];
    let mut main = vec![usize::MAX; nodes.len()];
    for i in (1..nodes.len()).rev() {
        if load[i] == 0.0 {
            load[i] = 1.0;
        }
        let f = nodes[i].from;
        load[f] += load[i];
        if main[f] == usize::MAX || load[main[f]] < load[i] {
            main[f] = i;
        }
    }
    let foot = load[0].max(1.0);
    let tip = (t.r * 0.045).max(t.height * 0.0011);
    let thick = |i: usize| -> f32 {
        let r = t.r * (load[i].max(1.0) / foot).powf(0.46);
        // A foot that widens toward the ground.
        let low = 1.0 - (nodes[i].at.y / (t.r * 4.0)).clamp(0.0, 1.0);
        r.max(tip) * if i <= n { 1.0 + 0.25 * low * low } else { 1.0 }
    };
    let mut out = Grown::default();
    for start in 0..nodes.len() {
        let f = nodes[start].from;
        // A branch starts where it leaves the thicker one.
        if start > 0 && main[f] == start {
            continue;
        }
        let mut line: Vec<usize> = if start > 0 { vec![f] } else { vec![] };
        let mut i = start;
        loop {
            line.push(i);
            if main[i] == usize::MAX {
                break;
            }
            i = main[i];
        }
        if line.len() < 2 {
            continue;
        }
        let r0 = if start > 0 { thick(start) } else { thick(0) };
        let mut b = Bough { at: vec![], r: vec![] };
        let last = line.len() - 1;
        for (k, &i) in line.iter().enumerate() {
            // Every other place is enough for a smooth line.
            if k != 0 && k != last && k % 2 == 1 && line.len() > 4 {
                continue;
            }
            b.at.push(nodes[i].at);
            b.r.push(if k == last { tip * 0.7 } else { thick(i).min(r0) });
        }
        out.boughs.push(b);
    }
    // Roots, running out of the foot into the ground.
    for k in 0..6 {
        let a = (k as f32 + rnd(k, 31) * 0.7) * std::f32::consts::TAU / 6.0;
        let far = t.r * (2.0 + 0.9 * rnd(k, 32));
        let way = |f: f32, y: f32, b: f32| Vec3::new((a + b).cos() * f, y, (a + b).sin() * f);
        let bend = (rnd(k, 33) - 0.5) * 0.7;
        out.boughs.push(Bough {
            at: vec![
                way(t.r * 0.55, t.r * 1.5, 0.0),
                way(t.r * 1.0, t.r * 0.45, 0.0),
                way(far * 0.75, t.r * 0.06, bend * 0.5),
                way(far, -t.r * 0.12, bend),
            ],
            r: vec![t.r * 0.34, t.r * 0.36, t.r * 0.22, t.r * 0.08],
        });
    }
    out.boughs.sort_by(|a, b| b.r[0].total_cmp(&a.r[0]));
    for (i, q) in nodes.iter().enumerate().skip(n + 1) {
        if load[i] <= 4.0 {
            out.twigs.push((q.at, q.way * step));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_fills_its_crown_and_hangs_together() {
        let t = Tree {
            height: 5.0,
            crown: Vec3::new(4.0, 3.0, 4.0),
            lean: Vec3::ZERO,
            r: 0.2,
            twigs: 100,
            gnarl: 0.3,
            droop: 0.0,
            seed: 1,
        };
        let g = grow(&t);
        assert!((60..160).contains(&g.boughs.len()), "{}", g.boughs.len());
        assert!(g.twigs.len() > 200, "{}", g.twigs.len());
        let all = || g.boughs.iter().flat_map(|b| &b.at);
        let hi = all().fold(Vec3::MIN, |a, p| a.max(*p));
        let lo = all().fold(Vec3::MAX, |a, p| a.min(*p));
        assert!((4.4..5.4).contains(&hi.y) && hi.x > 1.4 && lo.x < -1.4, "{lo} {hi}");
        // Every branch but the trunk starts on another one.
        for (i, b) in g.boughs.iter().enumerate().skip(1) {
            let held = g.boughs.iter().enumerate().any(|(j, o)| {
                j != i
                    && o.at.windows(2).any(|w| {
                        let d = w[1] - w[0];
                        let t = ((b.at[0] - w[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
                        (w[0] + d * t - b.at[0]).length() < 0.2
                    })
            });
            assert!(held, "branch {i} hangs in the air");
        }
    }
}
