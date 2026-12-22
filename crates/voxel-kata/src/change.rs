//! Movements changed as a whole: put on another body, turned into a loop.

use glam::{DQuat, DVec3};

use crate::body::{Body, exp, log, side, stem};
use crate::held::Held;
use crate::motion::Motion;
use crate::play::{face, reach};

/// The same movement on another body: every bone it shares by name is
/// turned the same way in the world, the path is scaled to the legs, and
/// the feet are put where they were.
pub fn onto(m: &Motion, body: &Body) -> Motion {
    let n = body.bones.len();
    let map: Vec<Option<usize>> = body
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| if i == 0 { Some(0) } else { m.body.index(&b.name) })
        .collect();
    let scale = body.bones[0].at.y / m.body.bones[0].at.y.max(1e-6);
    let feet: Vec<(usize, usize)> = (0..n)
        .filter(|&i| stem(&body.bones[i].name) == "foot" && side(&body.bones[i].name) != crate::body::Side::Middle)
        .filter_map(|i| Some((i, map[i]?)))
        .collect();
    let hands: Vec<(usize, usize)> = (0..n)
        .filter(|&i| m.body.kind == "human" && stem(&body.bones[i].name) == "hand")
        .filter_map(|i| Some((i, map[i]?)))
        .collect();
    let tall = m.body.height();
    let rest = (body.rest(), m.body.rest());
    let mut body = body.clone();
    if body.held.is_empty() {
        // What it holds goes along, in hands of the new size.
        body.held = held_by(m, &body);
    }
    let body = &body;
    let mut out = Motion {
        body: body.clone(),
        fps: m.fps,
        root: Vec::with_capacity(m.frames()),
        turns: Vec::with_capacity(m.frames() * n),
        looped: m.looped,
    };
    for f in 0..m.frames() {
        let p = m.placed(f);
        let root = p.at[0] * scale;
        let mut world: Vec<DQuat> = Vec::with_capacity(n);
        let mut turns: Vec<DQuat> = Vec::with_capacity(n);
        for (i, b) in body.bones.iter().enumerate() {
            let parent = b.parent.map_or(DQuat::IDENTITY, |j| world[j]);
            // A bone the recording lacks goes with its parent.
            let w = map[i].map_or(parent, |j| p.rot[j]);
            world.push(w);
            turns.push((parent.inverse() * w).normalize());
        }
        for &(i, j) in &feet {
            // The ankle where it was, scaled, over its own resting height.
            let at = p.at[j] * scale + DVec3::Y * (rest.0[i].y - rest.1[j].y * scale);
            reach(body, root, &mut turns, i, at);
            face(body, root, &mut turns, i, world[i]);
        }
        // Hands that come near the floor (a cartwheel, a crawl) meet it
        // where they did, though the arms may be longer.
        for &(i, j) in &hands {
            let was = (p.at[j].y.min(p.end(&m.body, j).y) / tall).max(0.0);
            let near = 1.0 - ((was - 0.08) / 0.17).clamp(0.0, 1.0);
            if near <= 0.0 {
                continue;
            }
            let now = crate::motion::place(body, root, &turns);
            let mut at = now.at[i].lerp(p.at[j] * scale, near * near * (3.0 - 2.0 * near));
            // The palm hangs from the wrist: keep its tip out of the floor.
            let hang = (now.at[i].y - now.end(body, i).y).max(0.0);
            at.y = at.y.max(hang);
            reach(body, root, &mut turns, i, at);
            face(body, root, &mut turns, i, world[i]);
        }
        out.root.push(root);
        out.turns.extend(turns);
    }
    // Other arms, another reach: both hands stay on what they hold.
    crate::held::other_hands(&mut out);
    out
}

fn held_by(m: &Motion, body: &Body) -> Vec<Held> {
    let to = |i: usize| body.index(&m.body.bones[i].name);
    let size = |i: usize, j: usize| body.bones[j].at.length() / m.body.bones[i].at.length().max(1e-6);
    m.body
        .held
        .iter()
        .filter_map(|h| {
            let hand = to(h.hand)?;
            let mut h = h.clone();
            h.grasp.palm *= size(h.hand, hand);
            h.hand = hand;
            h.also = h
                .also
                .iter()
                .filter_map(|o| {
                    let hand = to(o.hand)?;
                    let mut o = *o;
                    o.grasp.palm *= size(o.hand, hand);
                    o.hand = hand;
                    Some(o)
                })
                .collect();
            Some(h)
        })
        .collect()
}

/// The stretch of a repeating movement (a walk) that joins up best, closed
/// into a loop between `min` and `max` seconds long.
pub fn looped(m: &Motion, min: f64, max: f64) -> Option<Motion> {
    let n = m.frames();
    let k = m.body.bones.len();
    let (lo, hi) = ((min * m.fps) as usize, (max * m.fps) as usize);
    if n < lo + 6 {
        return None;
    }
    let reach = m.body.reach();
    let gap = |a: usize, b: usize| -> f64 {
        let (p, q) = (m.turns_of(a), m.turns_of(b));
        // The root only counts for its tilt and height: a walk goes places.
        let tilt = |q: DQuat| q * DVec3::Y;
        let mut e = tilt(p[0]).distance(tilt(q[0])) + (m.root[a].y - m.root[b].y).abs() * 2.0;
        for i in 1..k {
            e += log(p[i].inverse() * q[i]).length() * reach[i];
        }
        e
    };
    // How much the body moves up to each frame: a loop is taken where the
    // movement is, not where it stands and waits.
    let mut moved = vec![0.0; n];
    for f in 1..n {
        let (p, q) = (m.turns_of(f - 1), m.turns_of(f));
        moved[f] = moved[f - 1] + (1..k).map(|i| log(p[i].inverse() * q[i]).length() * reach[i]).sum::<f64>();
    }
    let usual = moved[n - 1] / (n - 1) as f64;
    // At the ends the poses and the speeds should agree.
    let mut best: Option<(f64, usize, usize)> = None;
    for a in (2..n.saturating_sub(lo + 3)).step_by(2) {
        for b in a + lo..=(a + hi).min(n - 3) {
            let e = gap(a, b) + 0.5 * (gap(a - 2, b - 2) + gap(a + 2, b + 2));
            let busy = (moved[b] - moved[a]) / (b - a) as f64 / usual.max(1e-9);
            let e = e + 0.2 * (0.8 - busy).max(0.0) * reach.iter().sum::<f64>();
            if best.is_none_or(|x| e < x.0) {
                best = Some((e, a, b));
            }
        }
    }
    let (_, a, b) = best?;
    let mut out = m.cut(a, b).from_origin();
    let len = b - a;
    let end = m.cut(a, b + 1).from_origin();
    // Spread what is left of the gap over the whole loop.
    for i in 1..k {
        let miss = log(end.turns[len * k + i].inverse() * end.turns[i]);
        for f in 0..len {
            let u = f as f64 / len as f64;
            let j = f * k + i;
            out.turns[j] = (out.turns[j] * exp(miss * u)).normalize();
        }
    }
    let dy = end.root[0].y - end.root[len].y;
    let miss = log(end.turns[len * k].inverse() * end.turns[0]);
    for f in 0..len {
        let u = f as f64 / len as f64;
        out.root[f].y += dy * u;
        out.turns[f * k] = (out.turns[f * k] * exp(miss * u)).normalize();
    }
    out.looped = true;
    Some(straight(out))
}

/// Turned so that it faces forward on average, not just in its first frame
/// (a walk's hips swing left and right).
fn straight(mut m: Motion) -> Motion {
    let n = m.body.bones.len();
    let (mut x, mut y) = (0.0, 0.0);
    for f in 0..m.frames() {
        let (s, c) = crate::motion::heading(m.turns[f * n]).sin_cos();
        x += c;
        y += s;
    }
    let back = DQuat::from_rotation_y(y.atan2(x));
    for f in 0..m.frames() {
        m.root[f] = back * m.root[f];
        m.turns[f * n] = (back * m.turns[f * n]).normalize();
    }
    m
}
