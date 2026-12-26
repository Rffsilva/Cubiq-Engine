//! Ways over the land: the cheapest path between two points on a grid,
//! and what turns it into a smooth line.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::{P2, Rect, dist, lerp};

struct Open {
    cost: f32,
    at: u32,
}

impl PartialEq for Open {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
/// Cheapest first; equal costs in a fixed order, so every machine picks
/// the same way.
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.at.cmp(&self.at))
    }
}

/// Steps to the 16 nearest directions, so ways do not run in staircases.
const STEPS: [(i32, i32); 16] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
    (2, 1),
    (1, 2),
    (-1, 2),
    (-2, 1),
    (-2, -1),
    (-1, -2),
    (1, -2),
    (2, -1),
];

/// The cheapest way from `a` to `b` inside `area`, over a world-aligned
/// grid of `step` metres. `ground` gives a grid point's height and the
/// price of a metre there (1 or more); `climb` turns a slope into a factor
/// on the price.
pub(super) fn route(a: P2, b: P2, area: Rect, step: f32, ground: impl Fn(P2) -> (f32, f32), climb: impl Fn(f32) -> f32) -> Vec<P2> {
    let cell = |v: f32| (v / step + 0.5).floor() as i32;
    let lo = area.0.map(cell);
    let hi = area.1.map(cell);
    let (nx, nz) = ((hi[0] - lo[0] + 1).max(1), (hi[1] - lo[1] + 1).max(1));
    let index = |p: P2| {
        let x = (cell(p[0]) - lo[0]).clamp(0, nx - 1);
        let z = (cell(p[1]) - lo[1]).clamp(0, nz - 1);
        (z * nx + x) as usize
    };
    let place = |i: usize| [(lo[0] + i as i32 % nx) as f32 * step, (lo[1] + i as i32 / nx) as f32 * step];
    let (from, to) = (index(a), index(b));
    let n = (nx * nz) as usize;
    let mut known: Vec<Option<(f32, f32)>> = vec![None; n];
    let mut best = vec![f32::MAX; n];
    let mut back = vec![u32::MAX; n];
    let mut done = vec![false; n];
    let goal = place(to);
    let mut open = BinaryHeap::new();
    best[from] = 0.0;
    open.push(Open {
        cost: 0.0,
        at: from as u32,
    });
    while let Some(o) = open.pop() {
        let i = o.at as usize;
        if std::mem::replace(&mut done[i], true) {
            continue;
        }
        if i == to {
            break;
        }
        let (x, z) = (i as i32 % nx, i as i32 / nx);
        let (h, price) = *known[i].get_or_insert_with(|| ground(place(i)));
        for (dx, dz) in STEPS {
            let (x, z) = (x + dx, z + dz);
            if x < 0 || z < 0 || x >= nx || z >= nz {
                continue;
            }
            let j = (z * nx + x) as usize;
            if done[j] {
                continue;
            }
            let (hj, pj) = *known[j].get_or_insert_with(|| ground(place(j)));
            let len = ((dx * dx + dz * dz) as f32).sqrt() * step;
            let c = best[i] + len * (price + pj) * 0.5 * climb((hj - h).abs() / len);
            if c < best[j] {
                best[j] = c;
                back[j] = i as u32;
                open.push(Open {
                    cost: c + dist(place(j), goal),
                    at: j as u32,
                });
            }
        }
    }
    let mut out = vec![b];
    let mut i = back[to];
    while i != u32::MAX && i as usize != from {
        out.push(place(i as usize));
        i = back[i as usize];
    }
    out.push(a);
    out.reverse();
    out
}

/// A smooth line near `points`, from the first to the last, with a point
/// about every `every` metres.
pub(super) fn smooth_line(points: &[P2], every: f32) -> Vec<P2> {
    // Averaged with its neighbours, then corners cut twice.
    let last = points.len() - 1;
    let mut line: Vec<P2> = points.to_vec();
    for _ in 0..2 {
        let old = line.clone();
        for i in 1..last {
            line[i] = [0, 1].map(|k| (old[i - 1][k] + 2.0 * old[i][k] + old[i + 1][k]) * 0.25);
        }
    }
    for _ in 0..2 {
        let mut cut = vec![line[0]];
        for w in line.windows(2) {
            cut.push([lerp(w[0][0], w[1][0], 0.25), lerp(w[0][1], w[1][1], 0.25)]);
            cut.push([lerp(w[0][0], w[1][0], 0.75), lerp(w[0][1], w[1][1], 0.75)]);
        }
        cut.push(line[line.len() - 1]);
        line = cut;
    }
    let total: f32 = line.windows(2).map(|w| dist(w[0], w[1])).sum();
    let n = (total / every).ceil().max(1.0) as usize;
    let gap = total / n as f32;
    let mut out = Vec::with_capacity(n + 1);
    out.push(line[0]);
    let mut gone = 0.0;
    for w in line.windows(2) {
        let len = dist(w[0], w[1]);
        while out.len() < n && out.len() as f32 * gap <= gone + len {
            let t = if len > 0.0 { (out.len() as f32 * gap - gone) / len } else { 0.0 };
            out.push([lerp(w[0][0], w[1][0], t), lerp(w[0][1], w[1][1], t)]);
        }
        gone += len;
    }
    out.push(line[line.len() - 1]);
    out
}
