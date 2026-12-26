//! Ropes and plaits: the strands that run round, or over and under, each
//! other along a tube.

use glam::{Quat, Vec3};

use crate::shape::{Shape, Stop};

/// Most stops all strands of a rope have together: each costs time.
const MOST: usize = 12_000;

/// A place along the tube with the two ways across it, how wide and thick it
/// is there, and how far along.
struct At {
    p: Vec3,
    side: Vec3,
    up: Vec3,
    wide: f32,
    thin: f32,
    far: f32,
}

/// The tube cut into even steps, its sides turned no more than they must.
fn walk(stops: &[Stop], step: f32, closed: bool) -> Vec<At> {
    let mut far = vec![0.0f32];
    for w in stops.windows(2) {
        far.push(far[far.len() - 1] + w[0].at.distance(w[1].at));
    }
    let long = far[far.len() - 1];
    let n = (long / step).ceil().max(2.0) as usize;
    let mut out: Vec<At> = Vec::with_capacity(n + 1);
    let mut k = 0;
    for i in 0..=n {
        let f = long * i as f32 / n as f32;
        while k + 2 < far.len() && far[k + 1] < f {
            k += 1;
        }
        let (a, b) = (&stops[k], &stops[k + 1]);
        let t = ((f - far[k]) / (far[k + 1] - far[k]).max(1e-9)).clamp(0.0, 1.0);
        out.push(At {
            p: a.at.lerp(b.at, t),
            side: a.side,
            up: Vec3::Y,
            wide: a.wide + (b.wide - a.wide) * t,
            thin: a.thin + (b.thin - a.thin) * t,
            far: f,
        });
    }
    let way = |i: usize| {
        let last = out.len() - 1;
        let (a, b) = if closed && (i == 0 || i == last) {
            (last - 1, 1)
        } else {
            (i.saturating_sub(1), (i + 1).min(last))
        };
        (out[b].p - out[a].p).normalize_or(Vec3::Y)
    };
    let ways: Vec<Vec3> = (0..out.len()).map(way).collect();
    let across = |v: Vec3, w: Vec3| (v - w * v.dot(w)).normalize_or(w.any_orthonormal_vector());
    let mut side = across(stops[0].side, ways[0]);
    for i in 0..out.len() {
        if i > 0 {
            side = across(Quat::from_rotation_arc(ways[i - 1], ways[i]) * side, ways[i]);
        }
        (out[i].side, out[i].up) = (side, ways[i].cross(side));
    }
    if closed {
        // What the sides turned on the way round is spread over all of it.
        let last = out.len() - 1;
        let (a, b) = (out[0].side, out[last].side);
        let off = b.cross(a).dot(ways[0]).atan2(a.dot(b));
        for (i, o) in out.iter_mut().enumerate() {
            let q = Quat::from_axis_angle(ways[i], off * i as f32 / last as f32);
            (o.side, o.up) = (q * o.side, q * o.up);
        }
    }
    out
}

/// How many of `lay` fit along it: a whole number when it closes.
fn turns(long: f32, lay: f32, closed: bool) -> f32 {
    let n = long / lay.abs();
    if closed { n.round().max(1.0) } else { n }
}

/// The strands of a tube: `n` that turn round each other once every `lay`
/// metres (below 0: the other way), or, with `plait`, three that go over and
/// under. The thicker ropes have a strand in their middle.
pub fn strands(tube: &Shape, n: usize, lay: f32, plait: bool) -> Result<Vec<Shape>, String> {
    let Shape::Tube { stops, flat } = tube else {
        return Err("only a tube has strands".into());
    };
    if stops.len() < 2 {
        return Err("the tube is too short".into());
    }
    let long: f32 = stops.windows(2).map(|w| w[0].at.distance(w[1].at)).sum();
    let closed = stops.len() > 3 && stops[0].at.distance(stops[stops.len() - 1].at) < long * 1e-5;
    let each = if plait { 16.0 } else { 10.0 };
    let old = stops.windows(2).map(|w| w[0].at.distance(w[1].at)).fold(f32::MAX, f32::min);
    let step = (lay.abs() / each).min(old.max(lay.abs() / 40.0) * 1.5);
    if long / step * n as f32 > MOST as f32 {
        return Err(format!(
            "a rope {long:.2} long with a turn every {:.4} is too fine to work out: give it a longer lay= or fewer strands",
            lay.abs()
        ));
    }
    let line = walk(stops, step, closed);
    let turn = turns(long, lay, closed) * std::f32::consts::TAU / long * lay.signum();
    let stop = |at: Vec3, r: f32, side: Vec3| Stop {
        at,
        wide: r.max(1e-5),
        thin: r.max(1e-5),
        side,
    };
    let mut out = Vec::new();
    for k in 0..n {
        let from = k as f32 / n as f32 * std::f32::consts::TAU;
        let stops = line
            .iter()
            .map(|l| {
                let a = from + l.far * turn;
                if plait {
                    // Over and under: across once while up and down twice.
                    let (w, t) = (l.wide * 0.44, l.thin * 0.56);
                    let (x, y) = (a.sin() * (l.wide - w), (2.0 * a).sin() * (l.thin - t));
                    Stop {
                        thin: t.max(1e-5),
                        ..stop(l.p + l.side * x + l.up * y, w, l.side)
                    }
                } else {
                    // As thick as they are when each touches the next.
                    let s = (std::f32::consts::PI / n as f32).sin();
                    let s = s / (1.0 + s);
                    let (x, y) = (a.cos() * l.wide * (1.0 - s), a.sin() * l.thin * (1.0 - s));
                    // They press into each other a little.
                    stop(l.p + l.side * x + l.up * y, l.wide.min(l.thin) * s * 1.1, l.side)
                }
            })
            .collect();
        out.push(Shape::Tube { stops, flat: *flat });
    }
    if !plait && n > 4 {
        let s = (std::f32::consts::PI / n as f32).sin();
        let r = 1.0 - s / (1.0 + s);
        let stops = line.iter().map(|l| stop(l.p, l.wide.min(l.thin) * r, l.side)).collect();
        out.push(Shape::Tube { stops, flat: *flat });
    }
    Ok(out)
}
