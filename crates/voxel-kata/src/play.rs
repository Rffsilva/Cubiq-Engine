//! From a [`Kata`] to movement: poses to joint turns, limbs put at places,
//! feet kept on the floor, jumps that fall as fast as things fall.

use std::collections::BTreeSet;

use glam::{DQuat, DVec3};

use crate::body::{Body, Side, numbers, side, signs, stem, turn};
use crate::change::onto;
use crate::curve::{Ease, Key, Track};
use crate::held::{Aim, Before, other_hands, rolls, unroll, wield};
use crate::lang::{Beat, Event, Kata, Place, Way, arc};
use crate::motion::{Motion, Weights, heading, lowest, place};

pub const GRAVITY: f64 = 9.81;
/// Seconds a planted foot takes to let go.
pub(crate) const LET_GO: f64 = 0.12;
/// A thing the arm points this many degrees off its line is thrown about.
const WILD: f64 = 140.0;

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
    let (u, m) = bend(body, mid, a, e, p.at[up], p.rot[up], turns[mid], target);
    turns[mid] = m;
    let parent = body.bones[up].parent.map_or(DQuat::IDENTITY, |i| p.rot[i]);
    turns[up] = (parent.inverse() * u).normalize();
}

/// The turn of a limb's upper bone (in the world) and the bend of its
/// middle joint that take the end from the joint `from` to `target`. The
/// middle joint is `a` from the upper one, the end `e` from the middle one.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bend(body: &Body, mid: usize, a: DVec3, e: DVec3, from: DVec3, up: DQuat, mut turn: DQuat, target: DVec3) -> (DQuat, DQuat) {
    let d = (target - from).length().min((a.length() + e.length()) * 0.9995);
    // |a + mid * Rz(x) e| = d, solved for x.
    let a1 = turn.inverse() * a;
    let want = (d * d - a.length_squared() - e.length_squared()) / 2.0 - a1.z * e.z;
    let (c, s) = (a1.x * e.x + a1.y * e.y, a1.y * e.x - a1.x * e.y);
    let m = (c * c + s * s).sqrt();
    if m > 1e-9 {
        let (mid0, phi, spread) = (turn, s.atan2(c), (want / m).clamp(-1.0, 1.0).acos());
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
            turn = q;
        }
    }
    let fix = arc(up * (a + turn * e), target - from, DVec3::Y);
    (fix * up, turn)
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
    /// Forearms: degrees rolled about their own length.
    rolls: Vec<f64>,
    /// Where held things point, in the world.
    ways: Vec<Option<DVec3>>,
    /// How the hands that hold them are turned then, in the world.
    held: Vec<DQuat>,
    up: f64,
    /// Hands and feet that end short of where they are put, metres.
    short: Vec<(usize, f64)>,
}

/// A forearm's roll as a turn: on both sides + brings the palm down.
fn rolled(body: &Body, i: usize, deg: f64) -> DQuat {
    DQuat::from_rotation_y((deg * signs(&body.bones[i].name)[2]).to_radians())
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
            let (mut to, rot) = goal(end, at);
            if at.hips {
                to.y += root.y;
            }
            reach(body, root, turns, end, to);
            if let Some(r) = rot {
                face(body, root, turns, end, r);
                // The toes stay flat under a lifted heel.
                if let Some((_, toe)) = ball(body, end).filter(|x| at.at.y < 0.03 && !at.hips && !b.pose.turns.contains_key(&x.1)) {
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
                if stem(&body.bones[end].name) != "foot" || at.hips {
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
                .any(|(&e, p)| stem(&body.bones[e].name) == "foot" && p.at.y < 0.1 && !p.hips);
            let still = place(body, DVec3::new(0.0, stand.y, 0.0), &turns);
            let on_hands: Vec<f64> = b
                .pose
                .reach
                .iter()
                .filter(|(e, p)| stem(&body.bones[**e].name) == "hand" && p.at.y < 0.12 && !p.hips)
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
                let placed = !on_hands.is_empty() || b.pose.reach.iter().any(|(&e, p)| stem(&body.bones[e].name) == "foot" && !p.hips);
                if placed && low >= -0.02 * stand.y {
                    break;
                }
                up -= low;
            }
            put(&mut turns, &mut free, up);
            up
        }
    };
    let mut rolled: Vec<f64> = (0..n).map(|i| b.pose.rolls.get(&i).copied().unwrap_or(0.0)).collect();
    let root = DVec3::new(0.0, stand.y + up, 0.0);
    let stands = place(body, root, &turns);
    let short = (b.pose.reach.iter())
        .filter(|(end, _)| limb(body, **end).is_some())
        .map(|(&end, at)| {
            let to = goal(end, at).0 + DVec3::Y * if at.hips { root.y } else { 0.0 };
            (end, stands.at[end].distance(to))
        })
        .collect();
    let mut ways = vec![None; body.held.len()];
    let mut held = vec![DQuat::IDENTITY; body.held.len()];
    for (&k, point) in &b.pose.points {
        let Some(h) = body.held.get(k) else { continue };
        let mid = limb(body, h.hand);
        // An elbow whose arm is not told how to twist may swing out.
        let swivel = b.pose.reach.contains_key(&h.hand) && mid.is_some_and(|(u, _)| num[u].z == 0.0);
        let before = turns.clone();
        let mut roll = 0.0;
        // Aiming at a place turns the hand, which moves the fist: go round.
        for _ in 0..if matches!(point.way, Way::At(..)) { 3 } else { 1 } {
            let way = match point.way {
                Way::To(d) => facing * d,
                Way::On(d) => d,
                Way::At(p) => {
                    let to = if p.world { p.at - under } else { facing * p.at };
                    to - h.fist(&place(body, root, &turns))
                }
            };
            turns = before.clone();
            let aim = Aim {
                hand: h.hand,
                grasp: &h.grasp,
                way,
                edge: point.edge.map(|e| if matches!(point.way, Way::On(_)) { e } else { facing * e }),
                fist: None,
                swivel,
            };
            roll = wield(body, root, &mut turns, &aim, None).0;
            ways[k] = Some(way.normalize_or(DVec3::X));
        }
        held[k] = place(body, root, &turns).rot[h.hand];
        free[h.hand] = true;
        if let Some((u, m)) = mid {
            free[u] |= swivel;
            if rolls(body, m) {
                turns[m] = (turns[m] * DQuat::from_rotation_y(-roll)).normalize();
                rolled[m] = roll.to_degrees() * signs(&body.bones[m].name)[2];
            }
            free[m] = true;
        }
    }
    for i in 0..n {
        if free[i] {
            num[i] = numbers(&body.bones[i].name, turns[i]);
        }
    }
    Set {
        numbers: num,
        free,
        rolls: rolled,
        ways,
        held,
        up,
        short,
    }
}

fn keyed(t: f64, v: DVec3, ease: Ease) -> Key<DVec3> {
    Key { t, v, ease }
}

impl Kata {
    /// Seconds as played.
    pub fn play_seconds(&self) -> f64 {
        self.played(self.seconds())
    }

    /// When the second `t` of the text is played: later by what `freeze`
    /// holds before it, and by the `tempo` and `speed` it goes at.
    pub fn played(&self, t: f64) -> f64 {
        let more: f64 = self.tempo.iter().map(|(a, b, f)| (t.clamp(*a, *b) - a) * (1.0 / f - 1.0)).sum();
        let held: f64 = self.freezes.iter().filter(|f| f.0 < t - 1e-9).map(|f| f.1).sum();
        (t + more + held) / self.speed
    }

    /// The second of the text that shows at `p` seconds of play.
    fn written(&self, p: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, self.seconds());
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if self.played(mid) < p {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }

    /// The bone or thing an event is on, with left and right swapped if
    /// the movement is mirrored.
    pub fn side_of(&self, e: &Event) -> Option<String> {
        let on = e.on.clone()?;
        if !self.mirror {
            return Some(on);
        }
        Some(match (on.strip_suffix("_l"), on.strip_suffix("_r")) {
            (Some(b), _) => format!("{b}_r"),
            (_, Some(b)) => format!("{b}_l"),
            _ => on,
        })
    }

    /// Hands and feet put further away than the limb is long: the played
    /// second, the bone and how much is missing, metres.
    pub(crate) fn short(&self) -> Vec<(f64, usize, f64)> {
        let of = |b: &Beat| {
            let t = self.played(b.t);
            set(&self.body, b).short.into_iter().map(move |(i, d)| (t, i, d))
        };
        self.beats.iter().flat_map(of).filter(|x| x.2 > 0.12).collect()
    }

    /// The movement at `fps` frames a second.
    pub fn motion(&self, fps: f64) -> Motion {
        if self.freezes.is_empty() && self.tempo.is_empty() {
            return self.even(fps);
        }
        let mut plain = self.clone();
        (plain.freezes, plain.tempo, plain.speed) = (Vec::new(), Vec::new(), 1.0);
        // Slowed stretches need more of it.
        let m = plain.even(fps.max(240.0));
        let long = self.play_seconds();
        let count = if self.looped {
            ((long * fps).round() as usize).max(1)
        } else {
            (long * fps + 0.02).floor() as usize + 1
        };
        let mut out = Motion {
            body: m.body.clone(),
            fps,
            root: Vec::with_capacity(count),
            turns: Vec::with_capacity(count * m.body.bones.len()),
            looped: self.looped,
        };
        // What is held when goes by the time it plays.
        for o in out.body.held.iter_mut().flat_map(|h| &mut h.also) {
            o.span = o.span.map(|(a, b)| (self.played(a), self.played(b)));
        }
        for f in 0..count {
            let (root, turns) = m.at(self.written(f as f64 / fps));
            out.root.push(root);
            out.turns.extend(turns);
        }
        out
    }

    /// The movement at the times its text says, but for `speed`.
    fn even(&self, fps: f64) -> Motion {
        let pack = crate::takes::builtin();
        if let Some(t) = self.take.as_ref().and_then(|id| pack.get(id)) {
            return pack.motion(t).resampled(fps);
        }
        let body = &self.body;
        let n = body.bones.len();
        let len = self.seconds();
        let count = if self.looped {
            ((len / self.speed * fps).round() as usize).max(1)
        } else {
            (len / self.speed * fps + 0.02).floor() as usize + 1
        };
        let base = self.base.as_ref().map(|b| {
            let m = b.kata.motion(fps.max(60.0));
            let same = |a: &Body, b: &Body| {
                a.bones.len() == b.bones.len() && a.bones.iter().zip(&b.bones).all(|(a, b)| a.name == b.name && a.at == b.at)
            };
            (if same(&m.body, body) { m } else { onto(&m, body) }, b.from)
        });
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
                b.pose
                    .turns
                    .keys()
                    .chain(b.pose.rolls.keys())
                    .copied()
                    .chain(limbs)
                    .collect::<Vec<_>>()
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
        let roll: Vec<Option<Track<DVec3>>> = (0..n)
            .map(|i| {
                let any = moves(i) && sets.iter().any(|s| s.rolls[i] != 0.0);
                any.then(|| beats(self.lag * depth[i], &|k| Some(DVec3::X * sets[k].rolls[i]), wrap))
            })
            .collect();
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
                            v: match i {
                                0 => yaw(k.facing) * q,
                                _ if k.facing != 0.0 => q * rolled(body, i, k.facing),
                                _ => q,
                            },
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
        // A loop is a whole number of frames: its time is stretched by less
        // than half a frame, so that it starts over exactly.
        let step = if self.looped { len / count as f64 } else { self.speed / fps };
        for f in 0..count {
            let t = f as f64 * step;
            let (mut root, mut turns) = match &base {
                Some((m, from)) => {
                    let (r, q) = m.at(t + from);
                    (r - stand, q)
                }
                None => (DVec3::ZERO, vec![DQuat::IDENTITY; n]),
            };
            for i in 0..n {
                if let Some(v) = written[i].as_ref().and_then(|w| w.at(t)) {
                    let mut q = turn(&body.bones[i].name, v);
                    if let Some(r) = one(&roll[i], t) {
                        q *= rolled(body, i, r);
                    }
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
                    // Through a loop it swings a whole number of times.
                    let every = match w.span {
                        None if self.looped => len / (len / w.every).round().max(1.0),
                        _ => w.every,
                    };
                    let s = (std::f64::consts::TAU * (t / every + w.phase)).sin();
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
        let to_play = 1.0 / (step * fps);
        if self.life > 0.0 {
            crate::life::enliven(&mut out, self.life, &|end, t| self.touches(end, t / to_play));
        }
        self.fly(&mut out, to_play);
        self.plant(&mut out, to_play);
        self.grip(&mut out, to_play);
        self.steady(&mut out, &sets, &depth);
        self.point(&mut out);
        for o in out.body.held.iter_mut().flat_map(|h| &mut h.also) {
            o.span = o.span.map(|(a, b)| (a * to_play, b * to_play));
        }
        other_hands(&mut out);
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

    /// How much a hand or foot has to be where a beat puts it at the second
    /// `t` of the text: at the beat and, if the next one puts it on the same
    /// place, until then.
    fn touches(&self, end: usize, t: f64) -> f64 {
        const NEAR: f64 = 0.15;
        let at = |b: &Beat| b.pose.reach.get(&end).map(|p| p.at);
        let i = self.beats.partition_point(|b| b.t <= t);
        let before = i.checked_sub(1).map(|i| &self.beats[i]);
        let after = self.beats.get(i);
        if let (Some(a), Some(b)) = (before.and_then(at), after.and_then(at))
            && a.distance(b) < 0.02
        {
            return 1.0;
        }
        let near = |b: Option<&Beat>| {
            b.filter(|b| at(b).is_some()).map_or(0.0, |b| {
                let u = (1.0 - (b.t - t).abs() / NEAR).clamp(0.0, 1.0);
                u * u * (3.0 - 2.0 * u)
            })
        };
        near(before).max(near(after))
    }

    /// Feet that two beats in a row put on the same spot of the floor stay
    /// there in between, and so do hands put `on` the same place.
    fn stays(&self) -> Vec<(usize, f64, f64)> {
        let spot = |b: &Beat, end: usize| -> Option<DVec3> {
            let p = b.pose.reach.get(&end)?;
            let foot = stem(&self.body.bones[end].name) == "foot";
            if p.hips || foot && p.at.y > 0.01 || !foot && !p.world {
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

    /// How long a hand or foot takes to come off a place it kept until
    /// `t`: a drawn fight snaps, so there it is free halfway to the next
    /// beat.
    fn letting_go(&self, t: f64) -> f64 {
        if !self.anime {
            return LET_GO;
        }
        let next = self.beats.iter().map(|b| b.t - t).filter(|d| *d > 1e-6);
        (next.fold(f64::MAX, f64::min) * 0.5).clamp(0.01, LET_GO)
    }

    fn plant(&self, m: &mut Motion, k: f64) {
        let n = m.body.bones.len();
        let mut plants = self.plants.clone();
        plants.extend(self.stays());
        let whole = m.frames() as f64 / m.fps;
        for (end, a, b) in plants {
            let go = self.letting_go(b) * k;
            let (a, mut b) = (a * k, b * k);
            // Let go before a loop starts over.
            if m.looped && b < whole - 1e-6 && b > whole - go {
                b = (whole - go).max(a);
            }
            let fa = ((a * m.fps).round() as usize).min(m.frames() - 1);
            let p = m.placed(fa);
            let (at, rot) = (p.at[end], p.rot[end]);
            for f in fa..m.frames() {
                let t = f as f64 / m.fps;
                if t > b + go {
                    break;
                }
                let w = if t <= b { 1.0 } else { 1.0 - (t - b) / go };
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

    /// Between two beats that point a thing nearly the same way it stays on
    /// the line between them (a thrust keeps its point on the target); a
    /// swing from one side to another goes the way the arm takes it.
    fn steady(&self, m: &mut Motion, sets: &[Set], depth: &[f64]) {
        if self.base.is_some() {
            return;
        }
        let n = m.body.bones.len();
        let count = self.beats.len();
        for (k, h) in self.body.held.iter().enumerate() {
            if self.aims.contains_key(&k) {
                continue;
            }
            let late = self.lag * depth[h.hand];
            let keys: Vec<Key<DVec3>> = (0..count)
                .filter_map(|i| Some(keyed(self.beats[i].t, sets[i].ways[k]?, self.beats[i].ease)))
                .collect();
            if keys.windows(2).any(|w| w[1].t <= w[0].t) {
                continue;
            }
            let track = Track::new(keys, None);
            // How far along the beats: 2.5 is halfway from the third to the fourth.
            let far = (0..count).filter(|&i| sets[i].ways[k].is_some());
            let far = far.map(|i| keyed(self.beats[i].t, DVec3::X * i as f64, self.beats[i].ease));
            let far = Track::new(far.collect(), None);
            // The frames between two such beats, and where the thing goes in each.
            let mut spans: Vec<Vec<(usize, f64, DVec3)>> = vec![Vec::new(); count];
            for f in 0..m.frames() {
                let t = f as f64 / m.fps * self.speed - late;
                let i = self.beats.partition_point(|b| b.t <= t);
                if (1..count).contains(&i)
                    && sets[i - 1].ways[k].is_some()
                    && sets[i].ways[k].is_some()
                    && let (Some(to), Some(u)) = (track.at(t), far.at(t))
                {
                    spans[i].push((f, (u.x - (i - 1) as f64).clamp(0.0, 1.0), to));
                }
            }
            // How the hand was turned by the arm, and which frames are done.
            let plain: Vec<DQuat> = (0..m.frames()).map(|f| m.placed(f).rot[h.hand]).collect();
            let mut held = vec![false; m.frames()];
            for (i, span) in spans.iter().enumerate().filter(|x| !x.1.is_empty()) {
                let (a, b) = (&sets[i - 1], &sets[i]);
                let apart = a.ways[k].zip(b.ways[k]).map_or(180.0, |(a, b)| a.angle_between(b).to_degrees());
                let w = ((80.0 - apart) / 40.0).clamp(0.0, 1.0);
                if w <= 0.0 {
                    continue;
                }
                // Turned from the one beat to the next by itself, not by the arm.
                let alone = |u: f64, to: DVec3| {
                    let r = a.held[k].slerp(b.held[k], u);
                    arc(r * h.grasp.along, to, r * h.grasp.edge) * r
                };
                let mut thrown = false;
                let mut before: Option<Vec<DQuat>> = None;
                let mut done = Vec::with_capacity(span.len());
                for &(f, _, to) in span {
                    let p = m.placed(f);
                    let mut turns = m.turns[f * n..(f + 1) * n].to_vec();
                    let was = turns.clone();
                    thrown |= h.way(&p).angle_between(to).to_degrees() > WILD;
                    let fix = DQuat::IDENTITY.slerp(arc(h.way(&p), to, h.edge(&p)), w * w * (3.0 - 2.0 * w));
                    let aim = Aim {
                        hand: h.hand,
                        grasp: &h.grasp,
                        way: fix * h.way(&p),
                        edge: None,
                        fist: None,
                        swivel: false,
                    };
                    // Near how the hand is turned already, shared out between
                    // forearm and wrist.
                    wield(&m.body, m.root[f], &mut turns, &aim, Some(Before::new(fix * p.rot[h.hand])));
                    let full = turns.clone();
                    let off = |o: &[DQuat], most: f64| o.iter().zip(&full).any(|(a, b)| a.angle_between(*b).to_degrees() > most);
                    thrown |= (w < 1.0 && off(&was, 100.0)) || before.as_ref().is_some_and(|b| off(b, 90.0));
                    for (now, was) in turns.iter_mut().zip(was) {
                        *now = was.slerp(*now, w);
                    }
                    before = Some(full);
                    done.push(turns);
                }
                for (&(f, u, to), now) in span.iter().zip(done) {
                    let turns = &mut m.turns[f * n..(f + 1) * n];
                    if !thrown {
                        turns.copy_from_slice(&now);
                        continue;
                    }
                    // Joints that go the long way round throw it about: the
                    // hand turns by itself and the arm only carries it.
                    if let Some((_, mid)) = limb(&m.body, h.hand).filter(|x| rolls(&m.body, x.1)) {
                        let roll = a.rolls[mid] + (b.rolls[mid] - a.rolls[mid]) * u;
                        turns[mid] = (unroll(turns[mid]).0 * rolled(&m.body, mid, roll)).normalize();
                    }
                    face(&m.body, m.root[f], turns, h.hand, alone(u, to));
                }
                for &(f, ..) in span {
                    held[f] = true;
                }
            }
            // Where the arm takes over it does so bit by bit: joints that
            // come late (`lag`) are not yet where the beat puts them.
            let over = ((0.1 * m.fps) as usize).max(1);
            let edges: Vec<(usize, isize)> = (1..held.len())
                .filter(|&f| self.lag > 0.0 && held[f] != held[f - 1])
                .map(|f| if held[f] { (f, -1) } else { (f - 1, 1) })
                .collect();
            for (from, way) in edges {
                let off = m.placed(from).rot[h.hand] * plain[from].inverse();
                for step in 1..over {
                    let Some(f) = from.checked_add_signed(way * step as isize).filter(|&f| f < held.len() && !held[f]) else {
                        break;
                    };
                    let left = 1.0 - step as f64 / over as f64;
                    let now = m.placed(f).rot[h.hand];
                    let world = DQuat::IDENTITY.slerp(off, left * left * (3.0 - 2.0 * left)) * now;
                    face(&m.body, m.root[f], &mut m.turns[f * n..(f + 1) * n], h.hand, world);
                }
            }
        }
    }

    /// Things pointed frame by frame: by a track, or on a movement that
    /// moves the arm by itself (`base`).
    fn point(&self, m: &mut Motion) {
        let n = m.body.bones.len();
        let wrap = self.looped.then(|| self.seconds());
        for (k, h) in self.body.held.iter().enumerate() {
            let exact = self.aims.get(&k);
            let way = if let Some(keys) = exact {
                Track::new(keys.iter().map(|k| keyed(k.t, k.v, k.ease)).collect(), wrap)
            } else if self.base.is_some() {
                let mut keys: Vec<Key<DVec3>> = Vec::new();
                for b in &self.beats {
                    let d = match b.pose.points.get(&k).map(|p| p.way) {
                        Some(Way::To(d)) => d,
                        Some(Way::On(d)) => {
                            let f = ((b.t / self.speed * m.fps).round() as usize).min(m.frames() - 1);
                            yaw(heading(m.turns[f * n]).to_degrees()).inverse() * d
                        }
                        Some(Way::At(to)) => {
                            let f = ((b.t / self.speed * m.fps).round() as usize).min(m.frames() - 1);
                            let p = m.placed(f);
                            let face = yaw(heading(m.turns[f * n]).to_degrees());
                            let under = DVec3::new(m.root[f].x, 0.0, m.root[f].z);
                            let to = if to.world { to.at } else { under + face * to.at };
                            (face.inverse() * (to - h.fist(&p))).normalize_or(DVec3::X)
                        }
                        None => continue,
                    };
                    if keys.last().is_none_or(|l| l.t < b.t) && wrap.is_none_or(|w| b.t < w - 1e-6) {
                        keys.push(keyed(b.t, d, b.ease));
                    }
                }
                Track::new(keys, wrap)
            } else {
                continue;
            };
            let edge = self
                .beats
                .iter()
                .find_map(|b| b.pose.points.get(&k)?.edge)
                .filter(|_| exact.is_none());
            let mut before = None;
            for f in 0..m.frames() {
                let Some(d) = way.at(f as f64 / m.fps * self.speed) else { break };
                let r = if exact.is_some() {
                    DQuat::IDENTITY
                } else {
                    yaw(heading(m.turns[f * n]).to_degrees())
                };
                let aim = Aim {
                    hand: h.hand,
                    grasp: &h.grasp,
                    way: r * d,
                    edge: edge.map(|e| r * e),
                    fist: None,
                    swivel: false,
                };
                let root = m.root[f];
                before = Some(wield(&m.body, root, &mut m.turns[f * n..(f + 1) * n], &aim, before).1);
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

/// A walk that drifts a little to the side, as recorded ones do, turned to
/// go straight ahead: that is the way a game moves it. One that means to go
/// sideways or back is left as it is.
pub fn ahead(m: &mut Motion) {
    let n = m.frames();
    if !m.looped || n < 6 {
        return;
    }
    let way = m.root[n - 1] - m.root[0];
    let off = way.z.atan2(way.x);
    if way.x.hypot(way.z) / m.length() < 0.1 || off.abs() > 30f64.to_radians() {
        return;
    }
    let q = DQuat::from_rotation_y(off);
    let bones = m.body.bones.len();
    for f in 0..n {
        m.root[f] = q * m.root[f];
        m.turns[f * bones] = q * m.turns[f * bones];
    }
}

/// Standing feet held where they are, in a loop that goes somewhere: a
/// written or recorded walk lets a foot creep a little while it stands,
/// which shows at a slow pace. What a foot slides while it is down is taken
/// back, and the swing after it takes up the difference.
pub fn settle(m: &mut Motion) {
    let n = m.frames();
    if !m.looped || n < 6 {
        return;
    }
    let mut on_spot = m.clone();
    let way = stay(&mut on_spot);
    if way / m.length() < 0.1 {
        return;
    }
    // From the last frame to the first the body goes one step further.
    let lap = (m.root[n - 1] - m.root[0]) * n as f64 / (n - 1) as f64 * DVec3::new(1.0, 0.0, 1.0);
    let placed = m.all_placed();
    let bones = m.body.bones.len();
    let leg = m.body.bones[0].at.y;
    for end in 0..bones {
        let name = stem(&m.body.bones[end].name);
        let paw = name == "hand" && m.body.kind != "human";
        if name != "foot" && !paw || limb(&m.body, end).is_none() {
            continue;
        }
        let toe = m.body.children(end).find(|&i| stem(&m.body.bones[i].name) == "toe");
        // Heel and ball, or the paw and its tip.
        let under = |f: usize| {
            let p = &placed[f % n];
            let far = lap * (f / n) as f64;
            [p.at[end] + far, toe.map_or_else(|| p.end(&m.body, end), |t| p.at[t]) + far]
        };
        let floor = [0, 1].map(|i| (0..n).map(|f| under(f)[i].y).fold(f64::MAX, f64::min));
        // How far whatever carries the foot slides from one frame to the
        // next, while it is on the floor.
        let slide: Vec<Option<DVec3>> = (0..n)
            .map(|f| {
                let (a, b) = (under(f), under(f + 1));
                (0..2)
                    .filter(|&i| a[i].y.max(b[i].y) < floor[i] + 0.012 * leg)
                    .map(|i| (b[i] - a[i]) * DVec3::new(1.0, 0.0, 1.0))
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
                    .filter(|d| d.length() * m.fps < 0.45 * leg)
            })
            .collect();
        let Some(start) = (0..n).find(|&f| slide[f].is_none()) else {
            continue;
        };
        let mut off: Vec<Option<DVec3>> = vec![None; n];
        let mut f = 0;
        while f < n {
            let from = f;
            while f < n && slide[(start + f) % n].is_some() {
                f += 1;
            }
            if (f - from) as f64 >= 0.08 * m.fps {
                let mut at = DVec3::ZERO;
                let mut run = vec![at];
                for k in from..f {
                    at -= slide[(start + k) % n].unwrap_or_default();
                    run.push(at);
                }
                // Around where it stood on the whole.
                let mid = run.iter().copied().sum::<DVec3>() / run.len() as f64;
                for (k, v) in run.iter().enumerate() {
                    off[(start + from + k) % n] = Some((*v - mid).clamp_length_max(0.1 * leg));
                }
            }
            f += 1;
        }
        let Some(first) = (0..n).find(|&f| off[f].is_some()) else {
            continue;
        };
        let mut last = (0, off[first].unwrap_or_default());
        let mut all = vec![DVec3::ZERO; n];
        for k in 0..=n {
            let Some(v) = off[(first + k) % n] else { continue };
            for j in last.0..k {
                let u = (j - last.0) as f64 / (k - last.0) as f64;
                all[(first + j) % n] = last.1.lerp(v, u * u * (3.0 - 2.0 * u));
            }
            last = (k, v);
        }
        for f in 0..n {
            let root = m.root[f];
            let turns = &mut m.turns[f * bones..(f + 1) * bones];
            reach(&m.body, root, turns, end, placed[f].at[end] + all[f]);
            face(&m.body, root, turns, end, placed[f].rot[end]);
        }
    }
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
    for h in &mut out.body.held {
        h.hand = map[h.hand];
        h.grasp = h.grasp.mirrored();
        for o in &mut h.also {
            o.hand = map[o.hand];
            o.grasp = o.grasp.mirrored();
        }
    }
    out
}
