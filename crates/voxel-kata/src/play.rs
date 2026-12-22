//! From a [`Kata`] to movement: poses to joint turns, limbs put at places,
//! feet kept on the floor, jumps that fall as fast as things fall.

use std::collections::BTreeSet;

use glam::{DQuat, DVec3};

use crate::body::{Body, Side, numbers, side, stem, turn};
use crate::curve::{Ease, Key, Track};
use crate::lang::{Beat, Kata, Place, arc};
use crate::motion::{Motion, Weights, heading, lowest, place};

pub const GRAVITY: f64 = 9.81;
/// Seconds a planted foot takes to let go.
const LET_GO: f64 = 0.12;

/// The upper and middle bone of a hand or foot (arm and elbow, leg and
/// knee): what bends to put it somewhere.
pub fn limb(body: &Body, end: usize) -> Option<(usize, usize)> {
    let b = &body.bones[end];
    if side(&b.name) == Side::Middle || matches!(stem(&b.name), "toe" | "elbow" | "knee" | "arm" | "leg" | "collar") {
        return None;
    }
    let mid = b.parent?;
    let up = body.bones[mid].parent?;
    (side(&body.bones[mid].name) != Side::Middle && side(&body.bones[up].name) != Side::Middle).then_some((up, mid))
}

/// Feet are put by their soles: `at=0.3,0,0.1` stands on the floor.
fn sole(body: &Body, end: usize) -> DVec3 {
    if stem(&body.bones[end].name) == "foot" {
        let r = body.rest()[end].y;
        DVec3::Y * if r < 0.3 * body.height() { r } else { 0.0 }
    } else {
        DVec3::ZERO
    }
}

/// The ball of a person's foot, from the ankle, and its toe bone.
fn ball(body: &Body, foot: usize) -> Option<(DVec3, usize)> {
    let toe = body.children(foot).find(|&i| stem(&body.bones[i].name) == "toe")?;
    (body.kind == "human" && stem(&body.bones[foot].name) == "foot").then_some((body.bones[toe].at, toe))
}

/// Bend a limb so its end is at `target` (world), as near as it reaches.
pub(crate) fn reach(body: &Body, root: DVec3, turns: &mut [DQuat], end: usize, target: DVec3) {
    let Some((up, mid)) = limb(body, end) else { return };
    let p = place(body, root, turns);
    let (a, e) = (body.bones[mid].at, body.bones[end].at);
    let d = (target - p.at[up]).length().min((a.length() + e.length()) * 0.9995);
    // |a + mid * Rz(x) e| = d, solved for x.
    let a1 = turns[mid].inverse() * a;
    let want = (d * d - a.length_squared() - e.length_squared()) / 2.0 - a1.z * e.z;
    let (c, s) = (a1.x * e.x + a1.y * e.y, a1.y * e.x - a1.x * e.y);
    let m = (c * c + s * s).sqrt();
    if m > 1e-9 {
        let (mid0, phi, spread) = (turns[mid], s.atan2(c), (want / m).clamp(-1.0, 1.0).acos());
        let name = &body.bones[mid].name;
        let best = [phi + spread, phi - spread]
            .into_iter()
            .map(|x| (x + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI)
            .map(|x| (x, mid0 * DQuat::from_rotation_z(x)))
            .min_by(|x, y| {
                let cost = |(x, q): &(f64, DQuat)| {
                    x.abs()
                        + if body.kind == "human" && numbers(name, *q).x < -1.0 {
                            10.0
                        } else {
                            0.0
                        }
                };
                cost(x).total_cmp(&cost(y))
            });
        if let Some((_, q)) = best {
            turns[mid] = q;
        }
    }
    let p = place(body, root, turns);
    let fix = arc(p.at[end] - p.at[up], target - p.at[up], DVec3::Y);
    let parent = body.bones[up].parent.map_or(DQuat::IDENTITY, |i| p.rot[i]);
    turns[up] = (parent.inverse() * fix * p.rot[up]).normalize();
}

/// Turn `end` so it faces `rot` in the world.
pub(crate) fn face(body: &Body, root: DVec3, turns: &mut [DQuat], end: usize, rot: DQuat) {
    let p = place(body, root, turns);
    let parent = body.bones[end].parent.map_or(DQuat::IDENTITY, |i| p.rot[i]);
    turns[end] = (parent.inverse() * rot).normalize();
}

fn yaw(deg: f64) -> DQuat {
    DQuat::from_rotation_y(-deg.to_radians())
}

/// A beat worked out: numbers per bone, and the hips' height that puts
/// the lowest point on the floor (or the height it asks for).
struct Set {
    numbers: Vec<DVec3>,
    /// Came from a place or a direction, so any way round is as good.
    free: Vec<bool>,
    up: f64,
}

fn set(body: &Body, b: &Beat) -> Set {
    let n = body.bones.len();
    let mut num = vec![DVec3::ZERO; n];
    let mut free = vec![false; n];
    for (&i, v) in &b.pose.turns {
        num[i] = *v;
    }
    let facing = yaw(b.pose.facing.unwrap_or(0.0));
    let mut turns: Vec<DQuat> = (0..n).map(|i| turn(&body.bones[i].name, num[i])).collect();
    turns[0] = facing * turns[0];
    let stand = body.bones[0].at;
    // Where each hand and foot goes, and how a foot is turned: its numbers
    // are then counted from the floor, and `point` lifts the heel off the
    // ball of the foot.
    let under = DVec3::new(b.pose.fwd.unwrap_or(0.0), 0.0, b.pose.right.unwrap_or(0.0));
    let goal = |end: usize, p: &Place| -> (DVec3, Option<DQuat>) {
        let mut to = if p.world { p.at - under } else { facing * p.at };
        to += sole(body, end);
        if stem(&body.bones[end].name) != "foot" {
            return (to, None);
        }
        let Some(v) = b.pose.turns.get(&end) else {
            return (to, Some(facing));
        };
        let Some((ball, _)) = ball(body, end) else { return (to, None) };
        let r = facing * turn(&body.bones[end].name, *v);
        if v.x > 0.0 {
            to += facing * ball - r * ball;
        }
        (to, Some(r))
    };
    let put = |turns: &mut Vec<DQuat>, free: &mut Vec<bool>, up: f64| {
        let root = DVec3::new(0.0, stand.y + up, 0.0);
        for (&end, at) in &b.pose.reach {
            let Some((u, m)) = limb(body, end) else { continue };
            turns[m] = turn(&body.bones[m].name, num[m]);
            turns[u] = turn(&body.bones[u].name, num[u]);
            let (to, rot) = goal(end, at);
            reach(body, root, turns, end, to);
            if let Some(r) = rot {
                face(body, root, turns, end, r);
                // The toes stay flat under a lifted heel.
                if let Some((_, toe)) = ball(body, end).filter(|x| at.at.y < 0.03 && !b.pose.turns.contains_key(&x.1)) {
                    face(body, root, turns, toe, facing);
                    free[toe] = true;
                }
            }
            free[u] = true;
            free[m] = true;
            free[end] = true;
        }
    };
    let up = match b.pose.up {
        Some(u) => {
            put(&mut turns, &mut free, u);
            // Hips lower than the legs allow stand on the floor instead,
            // and the hands and feet still get where they are put.
            let low = lowest(body, &place(body, DVec3::new(0.0, stand.y + u, 0.0), &turns));
            let u = u - low.min(0.0);
            put(&mut turns, &mut free, u);
            u
        }
        None => {
            // Low enough that the feet reach the places they are put, with
            // the knees not quite locked.
            let mut up: f64 = 0.0;
            for (&end, at) in &b.pose.reach {
                let Some((u, m)) = limb(body, end) else { continue };
                if stem(&body.bones[end].name) != "foot" {
                    continue;
                }
                let root = DVec3::new(0.0, stand.y, 0.0);
                let from = place(body, root, &turns).at[u];
                let to = goal(end, at).0;
                let long = (body.bones[m].at.length() + body.bones[end].at.length()) * 0.985;
                let flat = DVec3::new(to.x - from.x, 0.0, to.z - from.z).length().min(long * 0.98);
                up = up.min(to.y + (long * long - flat * flat).sqrt() - from.y);
            }
            // Hands on the floor carry a body that is upside down, on
            // straight arms.
            let on_feet = b
                .pose
                .reach
                .iter()
                .any(|(&e, p)| stem(&body.bones[e].name) == "foot" && p.at.y < 0.1);
            let still = place(body, DVec3::new(0.0, stand.y, 0.0), &turns);
            let on_hands: Vec<f64> = b
                .pose
                .reach
                .iter()
                .filter(|(e, p)| stem(&body.bones[**e].name) == "hand" && p.at.y < 0.12)
                .filter_map(|(&end, p)| {
                    let (u, m) = limb(body, end)?;
                    let (from, to) = (still.at[u], goal(end, p).0);
                    let long = (body.bones[m].at.length() + body.bones[end].at.length()) * 0.985;
                    let flat = DVec3::new(to.x - from.x, 0.0, to.z - from.z).length().min(long * 0.98);
                    (from.y < still.at[0].y).then_some(to.y + (long * long - flat * flat).sqrt() - from.y)
                })
                .collect();
            if !on_feet && !on_hands.is_empty() {
                up = on_hands.iter().copied().fold(f64::MAX, f64::min);
            }
            // Then until something stands on the floor; limbs that reach
            // for places change with it, so go round.
            for _ in 0..3 {
                put(&mut turns, &mut free, up);
                let root = DVec3::new(0.0, stand.y + up, 0.0);
                let low = lowest(body, &place(body, root, &turns));
                let placed = !on_hands.is_empty() || b.pose.reach.keys().any(|&e| stem(&body.bones[e].name) == "foot");
                if placed && low >= -0.02 * stand.y {
                    break;
                }
                up -= low;
            }
            put(&mut turns, &mut free, up);
            up
        }
    };
    for i in 0..n {
        if free[i] {
            num[i] = numbers(&body.bones[i].name, turns[i]);
        }
    }
    Set { numbers: num, free, up }
}

fn keyed(t: f64, v: DVec3, ease: Ease) -> Key<DVec3> {
    Key { t, v, ease }
}

impl Kata {
    /// Seconds as played.
    pub fn play_seconds(&self) -> f64 {
        self.seconds() / self.speed
    }

    /// The movement at `fps` frames a second.
    pub fn motion(&self, fps: f64) -> Motion {
        let body = &self.body;
        let n = body.bones.len();
        let len = self.seconds();
        let count = if self.looped {
            ((len / self.speed * fps).round() as usize).max(1)
        } else {
            (len / self.speed * fps + 0.02).floor() as usize + 1
        };
        let base = self.base.as_ref().map(|b| (b.kata.motion(fps.max(60.0)), b.from));
        let sets: Vec<Set> = self.beats.iter().map(|b| set(body, b)).collect();
        let wrap = self.looped.then_some(len);

        // Bones the beats move: all of them, or on a base only the ones named.
        let named: BTreeSet<usize> = self
            .beats
            .iter()
            .flat_map(|b| {
                let limbs = b
                    .pose
                    .reach
                    .keys()
                    .flat_map(|&e| limb(body, e).map(|(u, m)| [u, m, e]).into_iter().flatten());
                b.pose.turns.keys().copied().chain(limbs).collect::<Vec<_>>()
            })
            .collect();
        let moves = |i: usize| !self.beats.is_empty() && (base.is_none() || named.contains(&i));
        let depth: Vec<f64> = (0..n)
            .map(|i| {
                let mut d = 0.0;
                let mut j = i;
                while let Some(p) = body.bones[j].parent {
                    d += 1.0;
                    j = p;
                }
                let leg = matches!(stem(&body.bones[i].name), "leg" | "knee" | "foot" | "toe");
                if leg { 0.0 } else { d }
            })
            .collect();
        let last = self.beats.len().saturating_sub(1);
        // The key times of a track over the beats, late by `late`.
        let beats = |late: f64, value: &dyn Fn(usize) -> Option<DVec3>, wrap: Option<f64>| -> Track<DVec3> {
            let mut keys: Vec<Key<DVec3>> = Vec::new();
            for (i, b) in self.beats.iter().enumerate() {
                if wrap.is_some() && i > 0 && b.t >= len - 1e-6 {
                    continue; // the same moment as the start
                }
                let Some(v) = value(i) else { continue };
                let shift = if wrap.is_some() || (i > 0 && i < last) { late } else { 0.0 };
                let mut t = b.t + shift;
                if let Some(k) = keys.last() {
                    t = t.max(k.t + 0.001);
                }
                keys.push(keyed(t, v, b.ease));
            }
            Track::new(keys, wrap)
        };
        let mut written: Vec<Option<Track<DVec3>>> = Vec::with_capacity(n);
        for i in 0..n {
            if !moves(i) {
                written.push(None);
                continue;
            }
            let mut vals: Vec<DVec3> = sets.iter().map(|s| s.numbers[i]).collect();
            // A turn read from a place may go the other way round, if that is
            // nearer to the beat before it. A loop goes round twice, so its
            // first beat also follows its last.
            let last = vals.len() - 1;
            let order = (1..=last).chain(0..if self.looped { last + 1 } else { 0 });
            for k in order {
                let before = vals[if k == 0 { last } else { k - 1 }];
                let v = vals[k];
                if sets[k].free[i] && v.length() > 1.0 {
                    let w = v * (1.0 - 360.0 / v.length());
                    if w.distance(before) < v.distance(before) {
                        vals[k] = w;
                    }
                }
            }
            written.push(Some(beats(self.lag * depth[i], &|k| Some(vals[k]), wrap)));
        }
        let closed = |f: &dyn Fn(&Beat) -> f64| match (self.beats.first(), self.beats.last()) {
            (Some(a), Some(b)) => (f(a) - f(b)).abs() < 1e-9,
            _ => true,
        };
        let place_track = |f: &dyn Fn(&Beat) -> Option<f64>| {
            let any = self.beats.iter().any(|b| f(b).is_some());
            let g = |b: &Beat| f(b).unwrap_or(0.0);
            any.then(|| beats(0.0, &|k| Some(DVec3::X * g(&self.beats[k])), wrap.filter(|_| closed(&g))))
        };
        let (fwd, right) = (place_track(&|b| b.pose.fwd), place_track(&|b| b.pose.right));
        // A loop whose last beat comes before its end turns back to the
        // way it faced at the start; spins say so with a beat at the end.
        let facing = if self.beats.last().is_some_and(|b| b.t < len - 1e-6) && self.beats.iter().any(|b| b.pose.facing.is_some()) {
            Some(beats(0.0, &|k| Some(DVec3::X * self.beats[k].pose.facing.unwrap_or(0.0)), wrap))
        } else {
            place_track(&|b| b.pose.facing)
        };
        // A climb: `up` asked for at both ends, and not the same.
        let climbs = match (
            self.beats.first().and_then(|b| b.pose.up),
            self.beats.last().and_then(|b| b.pose.up),
        ) {
            (Some(a), Some(b)) => (a - b).abs() > 0.02 && self.beats.last().is_some_and(|b| b.t >= len - 1e-6),
            _ => false,
        };
        let in_air = |t: f64| self.airs.iter().any(|(a, b)| t > a + 1e-6 && t < b - 1e-6);
        let up_named = self.beats.iter().any(|b| b.pose.up.is_some());
        let up = (!self.beats.is_empty() && (base.is_none() || up_named)).then(|| {
            beats(
                0.0,
                &|k| (!in_air(self.beats[k].t)).then_some(DVec3::X * sets[k].up),
                wrap.filter(|_| !climbs),
            )
        });

        // Exact layers.
        let exact: Vec<Option<Track<DQuat>>> = (0..n)
            .map(|i| {
                let keys = self.tracks.get(&i)?;
                let ks = keys
                    .iter()
                    .map(|k| {
                        let q = turn(&body.bones[i].name, k.v);
                        Key {
                            t: k.t,
                            v: if i == 0 { yaw(k.facing) * q } else { q },
                            ease: k.ease,
                        }
                    })
                    .collect();
                Some(Track::new(ks, wrap))
            })
            .collect();
        let path = (!self.path.is_empty()).then(|| {
            let same = self
                .path
                .first()
                .zip(self.path.last())
                .is_some_and(|(a, b)| a.v.distance(b.v) < 0.02);
            Track::new(self.path.iter().map(|k| keyed(k.t, k.v, k.ease)).collect(), wrap.filter(|_| same))
        });
        let one = |t: &Option<Track<DVec3>>, at: f64| t.as_ref().and_then(|t| t.at(at)).map(|v| v.x);

        let stand = body.bones[0].at;
        let mut out = Motion {
            body: body.clone(),
            fps,
            root: Vec::with_capacity(count),
            turns: Vec::with_capacity(count * n),
            looped: self.looped,
        };
        for f in 0..count {
            let t = f as f64 / fps * self.speed;
            let (mut root, mut turns) = match &base {
                Some((m, from)) => {
                    let (r, q) = m.at(t + from);
                    (r - stand, q)
                }
                None => (DVec3::ZERO, vec![DQuat::IDENTITY; n]),
            };
            for i in 0..n {
                if let Some(v) = written[i].as_ref().and_then(|w| w.at(t)) {
                    let q = turn(&body.bones[i].name, v);
                    turns[i] = if i == 0 {
                        yaw(if base.is_some() { heading(turns[0]).to_degrees() } else { 0.0 }) * q
                    } else {
                        q
                    };
                }
                if i == 0
                    && let Some(a) = one(&facing, t)
                {
                    turns[0] = yaw(a) * turns[0];
                }
                if let Some(q) = exact[i].as_ref().and_then(|e| e.at(t)) {
                    turns[i] = q;
                }
            }
            for w in &self.waves {
                if w.span.is_none_or(|(a, b)| t >= a && t <= b) {
                    let s = (std::f64::consts::TAU * (t / w.every + w.phase)).sin();
                    turns[w.bone] = (turns[w.bone] * turn(&body.bones[w.bone].name, w.size * s)).normalize();
                }
            }
            if let Some(p) = path.as_ref().and_then(|p| p.at(t)) {
                root = p;
            } else {
                // Forward and right are the way the body faced at the start.
                root += DVec3::new(one(&fwd, t).unwrap_or(0.0), 0.0, one(&right, t).unwrap_or(0.0));
                if let Some(u) = one(&up, t) {
                    root.y = u;
                }
            }
            out.root.push(root + stand);
            out.turns.extend(turns);
        }
        let to_play = 1.0 / self.speed;
        self.fly(&mut out, to_play);
        self.plant(&mut out, to_play);
        self.grip(&mut out, to_play);
        if self.in_place {
            stay(&mut out);
        }
        if self.mirror {
            out = mirrored(&out);
        }
        out
    }

    /// Jumps: between leaving and landing the body's weight (not the hips:
    /// a tuck pulls them up to it) follows gravity, at one even speed along.
    fn fly(&self, m: &mut Motion, k: f64) {
        let n = m.frames();
        let mut flying = vec![false; n];
        let weights = Weights::of(&m.body);
        for (a, b) in &self.airs {
            let (a, b) = (a * k, b * k);
            let fa = ((a * m.fps).round() as usize).min(n - 1);
            let fb = ((b * m.fps).round() as usize).min(n - 1);
            let over: Vec<DVec3> = (fa..=fb).map(|f| weights.middle(&m.body, &m.placed(f)) - m.root[f]).collect();
            let (pa, pb) = (m.root[fa] + over[0], m.root[fb] + over[fb - fa]);
            for f in fa..=fb {
                let t = f as f64 / m.fps;
                let u = if fb > fa { (f - fa) as f64 / (fb - fa) as f64 } else { 0.0 };
                m.root[f] = pa.lerp(pb, u) - over[f - fa];
                m.root[f].y += 0.5 * GRAVITY * ((t - a) * (b - t)).max(0.0);
                flying[f] = f > fa && f < fb;
            }
        }
        // Nothing sinks into the floor (recorded paths are left as they are).
        if self.path.is_empty() && !self.beats.is_empty() {
            for f in 0..n {
                let low = lowest(&m.body, &m.placed(f));
                if low < 0.0 && !flying[f] {
                    m.root[f].y -= low;
                }
            }
        }
    }

    /// Feet that two beats in a row put on the same spot of the floor stay
    /// there in between, and so do hands put `on` the same place.
    fn stays(&self) -> Vec<(usize, f64, f64)> {
        let spot = |b: &Beat, end: usize| -> Option<DVec3> {
            let p = b.pose.reach.get(&end)?;
            let foot = stem(&self.body.bones[end].name) == "foot";
            if foot && p.at.y > 0.01 || !foot && !p.world {
                return None;
            }
            let under = DVec3::new(b.pose.fwd.unwrap_or(0.0), 0.0, b.pose.right.unwrap_or(0.0));
            Some(if p.world {
                p.at
            } else {
                under + yaw(b.pose.facing.unwrap_or(0.0)) * p.at
            })
        };
        let mut out: Vec<(usize, f64, f64)> = Vec::new();
        let turned = |b: &Beat, end: usize| b.pose.turns.get(&end).copied().unwrap_or(DVec3::ZERO);
        let ends: BTreeSet<usize> = self.beats.iter().flat_map(|b| b.pose.reach.keys().copied()).collect();
        for end in ends {
            let foot = stem(&self.body.bones[end].name) == "foot";
            let mut hold = |a: &Beat, b: &Beat, until: f64| {
                let same = spot(a, end).zip(spot(b, end)).is_some_and(|(p, q)| p.distance(q) < 0.012);
                let level =
                    !foot || turned(a, end).distance(turned(b, end)) < 1.0 && a.pose.facing.unwrap_or(0.0) == b.pose.facing.unwrap_or(0.0);
                let flying = self.airs.iter().any(|(x, y)| a.t < y - 1e-6 && until > x + 1e-6);
                let asked = self.plants.iter().any(|&(e, x, y)| e == end && a.t < y && until > x);
                if !same || !level || flying || asked {
                    return;
                }
                match out.last_mut() {
                    Some(l) if l.0 == end && (l.2 - a.t).abs() < 1e-6 => l.2 = until,
                    _ => out.push((end, a.t, until)),
                }
            };
            for w in self.beats.windows(2) {
                hold(&w[0], &w[1], w[1].t);
            }
            if let (Some(a), Some(b)) = (self.beats.last(), self.beats.first())
                && self.looped
                && a.t < self.seconds() - 1e-6
            {
                hold(a, b, self.seconds());
            }
        }
        out
    }

    fn plant(&self, m: &mut Motion, k: f64) {
        let n = m.body.bones.len();
        let mut plants = self.plants.clone();
        plants.extend(self.stays());
        let whole = m.frames() as f64 / m.fps;
        for (end, a, b) in plants {
            let (a, mut b) = (a * k, b * k);
            // Let go before a loop starts over.
            if m.looped && b < whole - 1e-6 && b > whole - LET_GO {
                b = (whole - LET_GO).max(a);
            }
            let fa = ((a * m.fps).round() as usize).min(m.frames() - 1);
            let p = m.placed(fa);
            let (at, rot) = (p.at[end], p.rot[end]);
            for f in fa..m.frames() {
                let t = f as f64 / m.fps;
                if t > b + LET_GO {
                    break;
                }
                let w = if t <= b { 1.0 } else { 1.0 - (t - b) / LET_GO };
                let w = w * w * (3.0 - 2.0 * w);
                let free = m.placed(f);
                let mut to = free.at[end].lerp(at, w);
                let mut r = free.rot[end].slerp(rot, w);
                // A leg too short for its planted foot rolls it onto the
                // ball first, then takes the hips down.
                if let Some((u, k)) = limb(&m.body, end).filter(|_| stem(&m.body.bones[end].name) == "foot") {
                    let long = (m.body.bones[k].at.length() + m.body.bones[end].at.length()) * 0.999;
                    if let Some((ball, _)) = ball(&m.body, end) {
                        let tilt = |deg: f64| {
                            let q = r * DQuat::from_rotation_z(-deg.to_radians());
                            (to + r * ball - q * ball, q)
                        };
                        let far = |deg: f64| tilt(deg).0.distance(free.at[u]);
                        if far(0.0) > long {
                            // The heel comes up only as far as it helps.
                            let best = (1..=30)
                                .map(|i| i as f64 * 2.0)
                                .find(|&d| far(d) <= long || far(d + 2.0) >= far(d))
                                .unwrap_or(60.0);
                            let (mut lo, mut hi) = (best - 2.0, best);
                            for _ in 0..12 {
                                let mid = (lo + hi) / 2.0;
                                if far(mid) <= long { hi = mid } else { lo = mid }
                            }
                            (to, r) = tilt(hi);
                        }
                    }
                    let d = free.at[u] - to;
                    let high = (long * long - d.x * d.x - d.z * d.z).max(0.0).sqrt();
                    if d.y > high {
                        m.root[f].y -= d.y - high;
                    }
                }
                let root = m.root[f];
                let turns = &mut m.turns[f * n..(f + 1) * n];
                reach(&m.body, root, turns, end, to);
                face(&m.body, root, turns, end, r);
            }
        }
    }

    /// The second hand keeps the place on what the first holds that it had
    /// when the grip began.
    fn grip(&self, m: &mut Motion, k: f64) {
        let n = m.body.bones.len();
        for g in &self.grips {
            let (a, b) = g.span.map_or((0.0, f64::MAX), |(a, b)| (a * k, b * k));
            let fa = ((a * m.fps).round() as usize).min(m.frames() - 1);
            let p = m.placed(fa);
            let hold = p.rot[g.on].inverse();
            let (at, rot) = (hold * (p.at[g.hand] - p.at[g.on]), hold * p.rot[g.hand]);
            for f in fa..m.frames() {
                let t = f as f64 / m.fps;
                if t > b + LET_GO {
                    break;
                }
                let w = if t <= b { 1.0 } else { 1.0 - (t - b) / LET_GO };
                let free = m.placed(f);
                let to = free.at[g.hand].lerp(free.at[g.on] + free.rot[g.on] * at, w);
                let r = free.rot[g.hand].slerp(free.rot[g.on] * rot, w);
                let root = m.root[f];
                let turns = &mut m.turns[f * n..(f + 1) * n];
                reach(&m.body, root, turns, g.hand, to);
                face(&m.body, root, turns, g.hand, r);
            }
        }
    }
}

/// Take out the travel, keeping the sway: for walks and runs the game
/// moves itself. Says how far it went, along the floor.
pub fn stay(m: &mut Motion) -> f64 {
    let n = m.frames();
    if n < 2 {
        return 0.0;
    }
    let (a, b) = (m.root[0], m.root[n - 1]);
    let whole = if m.looped { n as f64 / (n - 1) as f64 } else { 1.0 };
    let d = DVec3::new(b.x - a.x, 0.0, b.z - a.z) * whole / n as f64 * if m.looped { 1.0 } else { n as f64 / (n - 1) as f64 };
    for (i, p) in m.root.iter_mut().enumerate() {
        *p -= d * i as f64;
    }
    d.length() * n as f64
}

/// Left and right swapped.
pub fn mirrored(m: &Motion) -> Motion {
    let n = m.body.bones.len();
    let map: Vec<usize> = m
        .body
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| m.body.index(&crate::body::other_side(&b.name)).unwrap_or(i))
        .collect();
    let mut out = m.clone();
    for p in &mut out.root {
        p.z = -p.z;
    }
    for f in 0..m.frames() {
        for i in 0..n {
            let q = m.turns[f * n + map[i]];
            // Reflected through the x-y plane.
            out.turns[f * n + i] = DQuat::from_xyzw(-q.x, -q.y, q.z, q.w);
        }
    }
    for (i, b) in out.body.bones.iter_mut().enumerate() {
        let o = &m.body.bones[map[i]];
        b.at = DVec3::new(o.at.x, o.at.y, -o.at.z);
        b.tip = o.tip.map(|t| DVec3::new(t.x, t.y, -t.z));
    }
    out
}
