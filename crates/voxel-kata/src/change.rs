//! Movements changed as a whole: put on another body, turned into a loop.

use glam::{DQuat, DVec3};

use crate::body::{Body, exp, log, side, stem};
use crate::held::Held;
use crate::motion::{Motion, Placed};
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
        .filter(|_| m.body.kind == "human")
        .collect();
    let hands: Vec<(usize, usize)> = (0..n)
        .filter(|&i| m.body.kind == "human" && stem(&body.bones[i].name) == "hand")
        .filter_map(|i| Some((i, map[i]?)))
        .collect();
    let tall = m.body.height();
    // A badly measured knee folds the wrong way, which reads as a thigh
    // turned half round with the foot turned back. Such a leg is turned
    // about, and reaches for the same places with its knee in front.
    let about: Vec<usize> = feet
        .iter()
        .filter_map(|&(i, j)| {
            let ours = body.bones[body.bones[i].parent?].parent?;
            let theirs = m.body.bones[m.body.bones[j].parent?].parent?;
            let name = &m.body.bones[theirs].name;
            let wrong = (0..m.frames())
                .filter(|&f| crate::body::numbers(name, m.turns_of(f)[theirs]).z.abs() > 110.0)
                .count();
            (stem(name) == "leg" && 2 * wrong > m.frames()).then_some(ours)
        })
        .collect();
    let rest = (body.rest(), m.body.rest());
    let paws = if m.body.kind == "human" { Vec::new() } else { paws(m, body) };
    // Animals' hips are not over the middle, and not equally far from it.
    let aside = (rest.0[0] - rest.1[0] * scale) * DVec3::new(1.0, 0.0, 1.0);
    let mut body = body.clone();
    if body.held.is_empty() {
        // What it holds goes along, in hands of the new size.
        body.held = held_by(&m.body, &body);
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
        let root = p.at[0] * scale + aside;
        let mut world: Vec<DQuat> = Vec::with_capacity(n);
        let mut turns: Vec<DQuat> = Vec::with_capacity(n);
        for (i, b) in body.bones.iter().enumerate() {
            let parent = b.parent.map_or(DQuat::IDENTITY, |j| world[j]);
            // A bone the recording lacks goes with its parent.
            let w = map[i].map_or(parent, |j| p.rot[j]);
            let w = paws.iter().find(|x| x.0 == i).map_or(w, |x| p.rot[x.1]);
            let w = if about.contains(&i) || b.parent.is_some_and(|j| about.contains(&j)) {
                w * DQuat::from_rotation_y(std::f64::consts::PI)
            } else {
                w
            };
            world.push(w);
            turns.push((parent.inverse() * w).normalize());
        }
        for &(i, j) in &paws {
            // As far from where it rests as in the movement.
            reach(body, root, &mut turns, i, rest.0[i] + (p.at[j] - rest.1[j]) * scale);
            face(body, root, &mut turns, i, world[i]);
        }
        for &(i, j) in &feet {
            // The ankle where it was, scaled, over its own resting height.
            let at = p.at[j] * scale + aside + DVec3::Y * (rest.0[i].y - rest.1[j].y * scale);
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
            let mut at = now.at[i].lerp(p.at[j] * scale + aside, near * near * (3.0 - 2.0 * near));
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

/// The ends an animal stands on, front and back, with the joint of `m` each
/// goes by: a foot in one piece goes by the toes of one that has them.
fn paws(m: &Motion, body: &Body) -> Vec<(usize, usize)> {
    let toe = |b: &Body, i: usize| b.children(i).find(|&c| stem(&b.bones[c].name) == "toe");
    let (rest, tall) = (m.body.rest(), m.body.height());
    (0..body.bones.len())
        .filter(|&i| side(&body.bones[i].name) != crate::body::Side::Middle && matches!(stem(&body.bones[i].name), "foot" | "hand"))
        .filter_map(|i| {
            let j = m.body.index(&body.bones[i].name)?;
            let j = toe(&m.body, j).filter(|_| toe(body, i).is_none()).unwrap_or(j);
            (rest[j].y < 0.3 * tall).then_some((i, j))
        })
        .collect()
}

/// How big the parts of a body are around its bones: the middle of each
/// from its joint, and half its size, for those that are known.
pub type Bulk = Vec<Option<(DVec3, DVec3)>>;

/// An animal's trunk and tail kept over the floor on a body of flesh: a
/// thick one comes to rest higher than its bones say. The paws stay where
/// they are.
pub fn clear_floor(m: &mut Motion, bulk: &Bulk) {
    let n = m.body.bones.len();
    let rest = m.body.rest();
    // The lowest point of a rounded part.
    let low = |p: &Placed, i: usize| -> Option<f64> {
        let (mid, half) = (*bulk.get(i)?)?;
        let up = p.rot[i].inverse() * DVec3::Y;
        Some((p.at[i] + p.rot[i] * mid).y - (up * half).length())
    };
    let trunk: Vec<usize> = (0..n)
        .filter(|&i| matches!(stem(&m.body.bones[i].name), "hips" | "spine" | "chest"))
        .collect();
    let paws: Vec<usize> = (0..n)
        .filter(|&i| matches!(stem(&m.body.bones[i].name), "foot" | "hand") && rest[i].y < 0.3 * m.body.height())
        .collect();
    let tails: Vec<usize> = (0..n).filter(|&i| stem(&m.body.bones[i].name).starts_with("tail")).collect();
    for f in 0..m.frames() {
        let p = m.placed(f);
        let deep = trunk.iter().filter_map(|&i| low(&p, i)).fold(0.0, f64::min);
        if deep < 0.0 {
            m.root[f].y -= deep;
            let (root, turns) = (m.root[f], &mut m.turns[f * n..(f + 1) * n]);
            for &i in &paws {
                reach(&m.body, root, turns, i, p.at[i]);
                face(&m.body, root, turns, i, p.rot[i]);
            }
        }
        // A tail that would go through the floor lies on it.
        for &i in &tails {
            let p = m.placed(f);
            let (mid, half) = bulk.get(i).copied().flatten().unwrap_or_default();
            let end = m
                .body
                .children(i)
                .next()
                .map_or(m.body.bones[i].tip.unwrap_or(mid * 2.0), |c| m.body.bones[c].at);
            let thick = half.min_element();
            let (from, to) = (p.at[i], p.at[i] + p.rot[i] * end);
            if to.y >= thick || end.length() < 1e-6 {
                continue;
            }
            let flat = (to - from) * DVec3::new(1.0, 0.0, 1.0);
            let drop = (from.y - thick).clamp(-end.length(), end.length());
            let along = flat.normalize_or(p.rot[0] * -DVec3::X * DVec3::new(1.0, 0.0, 1.0));
            let aim = along * (end.length_squared() - drop * drop).max(0.0).sqrt() - DVec3::Y * drop;
            let turn = DQuat::from_rotation_arc((to - from).normalize(), aim.normalize_or(DVec3::X)) * p.rot[i];
            face(&m.body, m.root[f], &mut m.turns[f * n..(f + 1) * n], i, turn);
        }
    }
}

/// A person's hands kept out of a head too broad for them, as a
/// stylised figure has: what a slim head has room for beside it (arms straight up, a
/// salute, a guard) goes around a big one. A head no broader than most of
/// the way between the shoulders is left alone.
pub fn clear_head(m: &mut Motion, bulk: &Bulk) {
    let n = m.body.bones.len();
    let rest = m.body.rest();
    let Some(head) = m.body.index("head") else { return };
    let Some((_, half)) = bulk.get(head).copied().flatten() else {
        return;
    };
    let shoulder = m.body.index("arm_r").map_or(0.0, |i| (rest[i].z - rest[head].z).abs());
    if half.z < 0.7 * shoulder {
        return;
    }
    // The head and what sits on it.
    let on_head = |mut i: usize| {
        loop {
            if i == head {
                return true;
            }
            match m.body.bones[i].parent {
                Some(p) => i = p,
                None => return false,
            }
        }
    };
    let sized = |i: usize| Some((i, bulk.get(i).copied().flatten()?));
    let boxes: Vec<_> = (0..n).filter(|&i| on_head(i)).filter_map(sized).collect();
    let hands: Vec<_> = (0..n)
        .filter(|&i| stem(&m.body.bones[i].name) == "hand")
        .filter_map(sized)
        .collect();
    let mut any = false;
    for f in 0..m.frames() {
        let p = m.placed(f);
        for &(hand, (mid, size)) in &hands {
            let own = (rest[hand].z - rest[head].z).signum();
            let was = p.at[hand] + p.rot[hand] * mid;
            let mut at = was;
            for &(b, (centre, half)) in &boxes {
                let room = half + DVec3::splat(size.min_element());
                let q = (p.rot[b].inverse() * (at - p.at[b]) - centre) / room;
                // A box with rounded edges.
                let inside = |q: DVec3| (q * q).length_squared() < 1.0;
                if !inside(q) {
                    continue;
                }
                // Out to the side or the front, not over the top: an arm
                // does not reach that far.
                let way = DVec3::new(q.x, 0.0, q.z + 0.5 * own).normalize_or(DVec3::Z * own);
                let (mut lo, mut hi) = (0.0, 3.0);
                for _ in 0..24 {
                    let s = (lo + hi) / 2.0;
                    if inside(q + way * s) { lo = s } else { hi = s }
                }
                at = p.at[b] + p.rot[b] * ((q + way * hi) * room + centre);
            }
            if at != was {
                any = true;
                let (root, turns) = (m.root[f], &mut m.turns[f * n..(f + 1) * n]);
                reach(&m.body, root, turns, hand, p.at[hand] + (at - was));
                face(&m.body, root, turns, hand, p.rot[hand]);
            }
        }
    }
    if any {
        crate::held::other_hands(m);
    }
}

pub(crate) fn held_by(from: &Body, body: &Body) -> Vec<Held> {
    let to = |i: usize| body.index(&from.bones[i].name);
    let size = |i: usize, j: usize| body.bones[j].at.length() / from.bones[i].at.length().max(1e-6);
    from.held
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
