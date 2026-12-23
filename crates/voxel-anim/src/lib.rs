//! Animation with rigid voxel parts.
//!
//! A **rig** is a tree of parts. Each part is a voxel model (a prefab)
//! hanging from a pivot on its parent. A **clip** moves parts over time
//! with keyframes (a turn and an optional shift per key). A **pose** is
//! where every part is at one moment. The [`Animator`] picks clips for a
//! character (idle, walk, run, jump, fall) and blends between them.
//!
//! Coordinates are an entity's own: metres, y up, the entity faces +x,
//! the origin is at its feet.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3, EulerRot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod builtin;
pub mod human;
pub mod kata;
pub use builtin::{LOOKS, PLAYER_RIG, builtin_models, builtin_rig, builtin_rig_names, is_builtin};

/// A rig: parts and clips. Saved as `assets/rigs/<name>.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rig {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// A smooth figure drawn in place of the parts: "clay/NAME" is the Clay
    /// model NAME written with `output smooth` (model_write sets it), and
    /// "NAME" is a dressed person, assets/people/NAME.json (see person_save).
    /// Leave it out to draw the voxel parts. The parts still take hits,
    /// carry things and move it, joint by joint, by name ("arm_l", "knee_r").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth: Option<String>,
    /// Parents come before their children.
    pub parts: Vec<Part>,
    #[serde(default)]
    pub clips: BTreeMap<String, Clip>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    /// Unique in the rig: "torso", "arm_l".
    pub name: String,
    /// Prefab drawn for this part (its own finer voxels are fine).
    pub model: String,
    /// The part it hangs from (none: the entity itself).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Where it turns: the joint, metres, in its parent's frame (or the
    /// entity's frame, feet at the origin, facing +x).
    pub pivot: [f64; 3],
    /// Centre of the model's box relative to the pivot, at rest. A leg
    /// hanging from the hip has its centre below: [0, -0.4, 0].
    pub offset: [f64; 3],
    /// The point things carried on this part (`game.attach`) are measured
    /// from, relative to the pivot (none: the centre of its model). With
    /// it the part is a whole limb to what hangs on it: a sword held past
    /// the elbow of "arm_r" follows the forearm or the hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<[f64; 3]>,
}

/// A keyframed motion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Clip {
    /// Seconds.
    pub length: f64,
    /// Start again at the end (walk) or hold the last pose (a wave).
    #[serde(default = "yes")]
    pub looping: bool,
    /// Keys per part name, in time order.
    #[serde(default)]
    pub tracks: BTreeMap<String, Vec<Key>>,
    /// Named moments, for sounds and gameplay: {t = 0.25, name = "step"}.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<ClipEvent>,
    /// How fast the character goes when a walk or run plays at its own
    /// pace, m/s. With it the clip plays faster or slower with the
    /// character, so that the feet stay on the ground they step on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    /// Seconds from the clip start.
    pub t: f64,
    /// Turn at the pivot, degrees about x, y and z (applied in that order).
    /// For a part facing +x, z swings it forward and back (legs, arms),
    /// x tilts it sideways, y turns it left and right.
    #[serde(default)]
    pub rot: [f64; 3],
    /// Extra shift of the pivot, metres (a bounce, a crouch).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pos: [f64; 3],
    /// How it moves towards the next key.
    #[serde(default)]
    pub ease: Ease,
}

fn is_zero(v: &[f64; 3]) -> bool {
    *v == [0.0; 3]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    /// Slow in and out (the default; looks natural).
    #[default]
    Smooth,
    Linear,
    /// Jump to the next key when it comes.
    Step,
    /// Pass through without stopping: one smooth curve over the keys (what
    /// movements written in Kata use).
    Flow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClipEvent {
    pub t: f64,
    pub name: String,
}

/// One part placed: the centre of its model's box and its turn, in the
/// entity's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartPose {
    pub centre: DVec3,
    pub rot: DQuat,
}

/// Local turn and shift of each part (before the hierarchy is applied).
#[derive(Clone, Debug, PartialEq)]
pub struct LocalPose(pub Vec<(DQuat, DVec3)>);

pub fn euler(rot: [f64; 3]) -> DQuat {
    DQuat::from_euler(EulerRot::ZYX, rot[2].to_radians(), rot[1].to_radians(), rot[0].to_radians())
}

impl Rig {
    pub fn part_index(&self, name: &str) -> Option<usize> {
        self.parts.iter().position(|p| p.name == name)
    }

    /// Problems that would stop the rig from working, as readable lines.
    pub fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.parts.is_empty() {
            out.push("a rig needs at least one part".into());
        }
        if self.parts.len() > MAX_PARTS {
            out.push(format!("a rig has at most {MAX_PARTS} parts"));
        }
        for (i, p) in self.parts.iter().enumerate() {
            if p.name.is_empty() || p.name.len() > 40 {
                out.push(format!("part {i}: names are 1 to 40 characters"));
            }
            if self.parts[..i].iter().any(|q| q.name == p.name) {
                out.push(format!("part '{}' appears twice", p.name));
            }
            if let Some(parent) = &p.parent
                && !self.parts[..i].iter().any(|q| &q.name == parent)
            {
                out.push(format!("part '{}': parent '{parent}' must be listed before it", p.name));
            }
            if p.pivot
                .iter()
                .chain(&p.offset)
                .chain(p.carry.iter().flatten())
                .any(|c| !c.is_finite() || c.abs() > 100.0)
            {
                out.push(format!("part '{}': pivot and offset must be finite, within 100 m", p.name));
            }
        }
        for (name, c) in &self.clips {
            if !(c.length.is_finite() && c.length > 0.0 && c.length <= 600.0) {
                out.push(format!("clip '{name}': length must be 0 to 600 seconds"));
            }
            if c.speed.is_some_and(|s| !(0.05..=100.0).contains(&s)) {
                out.push(format!("clip '{name}': speed must be 0.05 to 100 m/s, or left out"));
            }
            for (part, keys) in &c.tracks {
                if self.part_index(part).is_none() {
                    out.push(format!("clip '{name}': there is no part '{part}'"));
                }
                if keys.is_empty() {
                    out.push(format!("clip '{name}', part '{part}': no keys"));
                }
                for w in keys.windows(2) {
                    if w[1].t < w[0].t {
                        out.push(format!("clip '{name}', part '{part}': keys must be in time order"));
                        break;
                    }
                }
                for k in keys {
                    if !k.t.is_finite() || k.t < 0.0 || k.t > c.length + LATE {
                        out.push(format!("clip '{name}', part '{part}': key at {} s is outside the clip", k.t));
                    }
                    if k.rot.iter().chain(&k.pos).any(|v| !v.is_finite()) {
                        out.push(format!("clip '{name}', part '{part}': keys need finite numbers"));
                    }
                }
            }
        }
        out
    }

    /// The rest pose (no clip).
    pub fn rest(&self) -> LocalPose {
        LocalPose(vec![(DQuat::IDENTITY, DVec3::ZERO); self.parts.len()])
    }

    /// Local pose of `clip` at `t` seconds (looping clips wrap).
    pub fn sample(&self, clip: &Clip, t: f64) -> LocalPose {
        let t = if clip.looping {
            t.rem_euclid(clip.length)
        } else {
            t.clamp(0.0, clip.length)
        };
        let mut out = self.rest();
        for (part, keys) in &clip.tracks {
            let Some(i) = self.part_index(part) else { continue };
            out.0[i] = sample_track(keys, t, clip.length, clip.looping);
        }
        out
    }

    /// Where every part is for a local pose.
    pub fn pose(&self, local: &LocalPose) -> Vec<PartPose> {
        let mut world: Vec<(DQuat, DVec3)> = Vec::with_capacity(self.parts.len());
        let mut out = Vec::with_capacity(self.parts.len());
        for (i, p) in self.parts.iter().enumerate() {
            let (lr, lp) = local.0.get(i).copied().unwrap_or((DQuat::IDENTITY, DVec3::ZERO));
            let (pr, pp) = match p.parent.as_ref().and_then(|n| self.part_index(n)).filter(|j| *j < i) {
                Some(j) => world[j],
                None => (DQuat::IDENTITY, DVec3::ZERO),
            };
            // The joint: the parent's frame moved to the pivot.
            let joint = pp + pr * (DVec3::from_array(p.pivot) + lp);
            let rot = pr * lr;
            world.push((rot, joint));
            out.push(PartPose {
                centre: joint + rot * DVec3::from_array(p.offset),
                rot,
            });
        }
        out
    }
}

impl Rig {
    /// Keys a hair past the end of their clip, as rounded numbers leave
    /// them, put at the end.
    pub fn tidy(&mut self) {
        for c in self.clips.values_mut() {
            for k in c.tracks.values_mut().flatten() {
                if k.t > c.length && k.t <= c.length + LATE {
                    k.t = c.length;
                }
            }
        }
    }

    /// Every part placed for an entity standing at `feet`, facing
    /// `yaw_deg` (positive angles turn +x towards +z): (part index, centre
    /// of the part's model box, turn), in world space.
    pub fn place(&self, local: &LocalPose, feet: DVec3, yaw_deg: f64) -> Vec<(usize, DVec3, DQuat)> {
        let turn = DQuat::from_rotation_y(-yaw_deg.to_radians());
        self.pose(local)
            .into_iter()
            .enumerate()
            .map(|(i, p)| (i, feet + turn * p.centre, (turn * p.rot).normalize()))
            .collect()
    }

    /// Where something carried on part `i` hangs, `offset` metres from the
    /// part's [`Part::carry`] point: the point and the turn it is measured
    /// in, among parts already `placed` by [`Rig::place`]. On a limb it is
    /// the piece the offset reaches: a sword at the end of the arm moves
    /// with the hand.
    pub fn hold(&self, placed: &[(usize, DVec3, DQuat)], i: usize, offset: DVec3) -> (DVec3, DQuat) {
        let (_, centre, rot) = placed[i];
        let Some(carry) = self.parts[i].carry else {
            return (centre, rot);
        };
        // Down the limb while the point is past the next joint; `from` is
        // the carry point seen from the joint of the piece `at`.
        let (mut at, mut from) = (i, DVec3::from_array(carry));
        loop {
            let mut below = (at + 1..self.parts.len()).filter(|&c| self.parts[c].parent.as_deref() == Some(&self.parts[at].name));
            let (Some(c), None) = (below.next(), below.next()) else { break };
            let joint = DVec3::from_array(self.parts[c].pivot);
            if (from + offset).dot(joint) <= joint.length_squared() + 1e-9 {
                break;
            }
            from -= joint;
            at = c;
        }
        let (_, centre, rot) = placed[at];
        (centre + rot * (from - DVec3::from_array(self.parts[at].offset)), rot)
    }

    /// The pose at game time `t` with no history (no blending from an
    /// earlier clip): `clip` (name, start time in seconds) when the rig has
    /// it, else the rest pose. The same arguments always give the same
    /// pose, which pictures of a game rely on.
    pub fn pose_at(&self, clip: Option<(&str, f64)>, t: f64) -> LocalPose {
        match clip.and_then(|(n, start)| Some((self.clips.get(n)?, start))) {
            Some((c, start)) => self.sample(c, t - start),
            None => self.rest(),
        }
    }
}

/// Seconds a key may lie past the end of its clip: what rounding to
/// hundredths does to a time.
const LATE: f64 = 0.0051;

/// Most parts in a rig.
pub const MAX_PARTS: usize = 64;

fn sample_track(keys: &[Key], t: f64, length: f64, looping: bool) -> (DQuat, DVec3) {
    if keys.len() > 1 && keys[0].ease == Ease::Flow {
        return sample_flow(keys, t, length, looping);
    }
    let at = |k: &Key| (euler(k.rot), DVec3::from_array(k.pos));
    if keys.is_empty() {
        return (DQuat::IDENTITY, DVec3::ZERO);
    }
    let next = keys.iter().position(|k| k.t > t);
    let (a, b, span) = match next {
        Some(0) => {
            // Before the first key: from the last key (looping) or hold.
            if looping {
                let last = keys.last().unwrap();
                (last, &keys[0], keys[0].t + (length - last.t))
            } else {
                return at(&keys[0]);
            }
        }
        Some(n) => (&keys[n - 1], &keys[n], keys[n].t - keys[n - 1].t),
        None => {
            let last = keys.last().unwrap();
            if looping && keys.len() > 1 {
                (last, &keys[0], keys[0].t + (length - last.t))
            } else {
                return at(last);
            }
        }
    };
    let since = if t >= a.t { t - a.t } else { t + (length - a.t) };
    let f = if span > 1e-9 { (since / span).clamp(0.0, 1.0) } else { 1.0 };
    let f = match a.ease {
        Ease::Linear => f,
        Ease::Smooth => f * f * (3.0 - 2.0 * f),
        Ease::Step => 0.0,
        Ease::Flow => f,
    };
    let (ra, pa) = at(a);
    let (rb, pb) = at(b);
    (ra.slerp(rb, f), pa.lerp(pb, f))
}

/// The smooth curve through the keys around `t`.
fn sample_flow(keys: &[Key], t: f64, length: f64, looping: bool) -> (DQuat, DVec3) {
    use voxel_kata::curve::{Ease as E, Key as K, Track};
    let n = keys.len() as isize;
    let i = keys.partition_point(|k| k.t <= t) as isize - 1;
    let (mut turns, mut shifts) = (Vec::with_capacity(4), Vec::with_capacity(4));
    for j in i - 1..=i + 2 {
        if !looping && !(0..n).contains(&j) {
            continue;
        }
        let k = &keys[j.rem_euclid(n) as usize];
        let t = k.t + length * j.div_euclid(n) as f64;
        let ease = E::Flow;
        turns.push(K { t, v: euler(k.rot), ease });
        shifts.push(K {
            t,
            v: DVec3::from_array(k.pos),
            ease,
        });
    }
    (
        Track::new(turns, None).at(t).unwrap_or(DQuat::IDENTITY),
        Track::new(shifts, None).at(t).unwrap_or(DVec3::ZERO),
    )
}

/// Mix two local poses: `w` = 0 gives `a`, 1 gives `b`.
pub fn blend(a: &LocalPose, b: &LocalPose, w: f64) -> LocalPose {
    LocalPose(
        a.0.iter()
            .zip(&b.0)
            .map(|((ra, pa), (rb, pb))| (ra.slerp(*rb, w), pa.lerp(*pb, w)))
            .collect(),
    )
}

/// What a character is doing, for picking a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// Horizontal speed, m/s.
    pub speed: f64,
    pub on_ground: bool,
    /// Vertical speed, m/s.
    pub rise: f64,
}

/// Plays clips on one entity: a clip asked for by a script, or one picked
/// from how the character moves; switches blend over [`BLEND_S`].
#[derive(Clone, Debug, Default)]
pub struct Animator {
    current: Option<(String, f64)>,
    previous: Option<(String, f64, f64)>,
    /// Seconds of clip per second of game (0 stands for 1: just made).
    rate: f64,
    /// When [`Animator::go`] was last called.
    moved: Option<f64>,
}

/// Seconds a switch between clips takes.
pub const BLEND_S: f64 = 0.2;

/// The clip a moving character should play, among those the rig has.
pub fn pick_clip(rig: &Rig, m: Motion) -> Option<&'static str> {
    let has = |n: &str| rig.clips.contains_key(n);
    let pace = |n: &str| rig.clips.get(n).and_then(|c| c.speed);
    // From which speed a clip is better than the one below it: people
    // break into a run at about twice an easy walk.
    let from = |below: &str, usual: f64| pace(below).map_or(usual, |s| s * 2.0);
    let want: &[&'static str] = if !m.on_ground {
        if m.rise > 0.5 {
            &["jump", "fall", "idle"]
        } else {
            &["fall", "jump", "idle"]
        }
    } else if pace("sprint").is_some() && m.speed > from("run", 8.0) {
        &["sprint", "run", "walk", "idle"]
    } else if m.speed > if has("run") { from("walk", 5.5) } else { 5.5 } {
        &["run", "walk", "idle"]
    } else if m.speed > 0.4 {
        &["walk", "idle"]
    } else {
        &["idle"]
    };
    want.iter().copied().find(|n| has(n))
}

/// How fast `clip` plays on a character going `speed` m/s: at the pace
/// that keeps its feet from sliding, though past a hurry the steps get
/// longer rather than ever quicker.
pub fn clip_rate(clip: &Clip, speed: f64) -> f64 {
    const HURRY: f64 = 1.3;
    let Some(own) = clip.speed else { return 1.0 };
    let r = speed / own;
    if r > HURRY {
        (HURRY * (r / HURRY).powf(0.6)).min(2.5)
    } else {
        r.max(0.3)
    }
}

impl Animator {
    /// The clip playing now, if any.
    pub fn clip(&self) -> Option<&str> {
        self.current.as_ref().map(|c| c.0.as_str())
    }

    /// Clip events passed between `from` and `to` (seconds of game time)
    /// in the clip playing now: "step" for footsteps.
    pub fn events<'r>(&self, rig: &'r Rig, from: f64, to: f64) -> Vec<&'r str> {
        let Some((name, start)) = &self.current else {
            return Vec::new();
        };
        let Some(clip) = rig.clips.get(name) else {
            return Vec::new();
        };
        if clip.events.is_empty() || to <= from || to - from > clip.length {
            return Vec::new();
        }
        let b = to - start;
        let a = b - (to - from) * if self.rate > 0.0 { self.rate } else { 1.0 };
        let mut out = Vec::new();
        for e in &clip.events {
            let hit = if clip.looping {
                // Any repeat of the event time inside (a, b].
                let k = ((b - e.t) / clip.length).floor();
                let t = e.t + k * clip.length;
                t > a && t <= b
            } else {
                e.t > a && e.t <= b
            };
            if hit {
                out.push(e.name.as_str());
            }
        }
        out
    }

    /// Play the clip that fits how the character moves, at the pace of its
    /// steps. Called every frame.
    pub fn go(&mut self, rig: &Rig, m: Motion, now: f64) {
        let since = self.moved.map_or(0.0, |t| (now - t).max(0.0));
        let clip = pick_clip(rig, m);
        let before = self.current.clone();
        self.play(clip, now);
        self.moved = Some(now);
        let Some((name, start)) = &mut self.current else { return };
        let Some(c) = rig.clips.get(name.as_str()) else { return };
        self.rate = clip_rate(c, m.speed);
        match before {
            // The same clip: it has gone on by `rate` for this frame.
            Some(b) if b.0 == *name => *start += since * (1.0 - self.rate),
            // From a walk into a run in mid-step.
            Some((was, s)) => {
                if let Some(w) = rig.clips.get(&was)
                    && w.speed.is_some()
                    && c.speed.is_some()
                {
                    *start = now - ((now - s) / w.length).rem_euclid(1.0) * c.length;
                }
            }
            None => {}
        }
    }

    /// Play `clip` from time `now` unless it is already playing.
    pub fn play(&mut self, clip: Option<&str>, now: f64) {
        if self.current.as_ref().map(|c| c.0.as_str()) == clip {
            return;
        }
        (self.rate, self.moved) = (1.0, None);
        if let Some((name, start)) = self.current.take() {
            self.previous = Some((name, start, now));
        }
        self.current = clip.map(|c| (c.to_string(), now));
    }

    /// Play `clip` starting at `start` (a script's command, the same on
    /// every machine).
    pub fn play_from(&mut self, clip: &str, start: f64, now: f64) {
        if self.current.as_ref().is_some_and(|c| c.0 == clip && c.1 == start) {
            return;
        }
        (self.rate, self.moved) = (1.0, None);
        if let Some((name, s)) = self.current.take() {
            self.previous = Some((name, s, now));
        }
        self.current = Some((clip.to_string(), start));
    }

    /// The local pose at `now`.
    pub fn local_pose(&mut self, rig: &Rig, now: f64) -> LocalPose {
        let sample = |c: &Option<(String, f64)>| -> LocalPose {
            match c.as_ref().and_then(|(n, s)| Some((rig.clips.get(n)?, *s))) {
                Some((clip, start)) => rig.sample(clip, now - start),
                None => rig.rest(),
            }
        };
        let cur = sample(&self.current);
        let Some((name, start, switched)) = self.previous.clone() else {
            return cur;
        };
        let w = ((now - switched) / BLEND_S).clamp(0.0, 1.0);
        if w >= 1.0 {
            self.previous = None;
            return cur;
        }
        let prev = sample(&Some((name, start)));
        blend(&prev, &cur, w)
    }
}

/// The turn as a key's three numbers (the inverse of [`euler`]).
pub fn to_euler(q: DQuat) -> [f64; 3] {
    let (z, y, x) = q.to_euler(EulerRot::ZYX);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

/// Parse a rig file.
pub fn parse(text: &str) -> Result<Rig, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

/// Write a rig file.
pub fn to_text(rig: &Rig) -> Result<String, String> {
    toml::to_string_pretty(rig).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placed_parts_turn_with_the_entity() {
        let rig = builtin_rig(PLAYER_RIG).unwrap();
        let walk = &rig.clips["walk"];
        // No history: the same clip and time give the same pose.
        let t = 0.3;
        assert_eq!(rig.pose_at(Some(("walk", 0.1)), t), rig.sample(walk, t - 0.1));
        assert_eq!(rig.pose_at(Some(("nope", 0.0)), t), rig.rest());
        assert_eq!(rig.pose_at(None, t), rig.rest());
        // Facing +z (yaw 90): the head's forward offset moves from +x to +z.
        let feet = DVec3::new(5.0, 1.0, -3.0);
        let head = rig.part_index("head").unwrap();
        let local = rig.pose(&rig.rest())[head].centre;
        let (i, at, rot) = rig.place(&rig.rest(), feet, 90.0)[head];
        assert_eq!(i, head);
        let want = feet + DVec3::new(-local.z, local.y, local.x);
        assert!(at.abs_diff_eq(want, 1e-9), "{at} {want}");
        assert!((rot * DVec3::X).abs_diff_eq(DVec3::Z, 1e-9));
    }

    #[test]
    fn walking_swings_the_legs() {
        let rig = builtin_rig(PLAYER_RIG).unwrap();
        assert!(rig.check().is_empty(), "{:?}", rig.check());
        let walk = &rig.clips["walk"];
        let leg = rig.part_index("leg_l").unwrap();
        let rest = rig.pose(&rig.rest());
        let a = rig.pose(&rig.sample(walk, 0.0));
        let b = rig.pose(&rig.sample(walk, walk.length / 2.0));
        // Foot ahead, then behind (+x is forward).
        let fwd = |p: &[PartPose]| p[leg].centre.x - rest[leg].centre.x;
        assert!(fwd(&a) * fwd(&b) < 0.0, "{} {}", fwd(&a), fwd(&b));
        // The head follows the torso.
        let head = rig.part_index("head").unwrap();
        assert!(rest[head].centre.y > 1.4);
    }

    #[test]
    fn loops_wrap_and_blends_mix() {
        let rig = builtin_rig(PLAYER_RIG).unwrap();
        let walk = &rig.clips["walk"];
        let close = |a: &LocalPose, b: &LocalPose| {
            a.0.iter()
                .zip(&b.0)
                .all(|((ra, pa), (rb, pb))| ra.abs_diff_eq(*rb, 1e-9) && pa.abs_diff_eq(*pb, 1e-9))
        };
        assert!(close(&rig.sample(walk, 0.1), &rig.sample(walk, 0.1 + walk.length)));
        let mut an = Animator::default();
        an.play(Some("idle"), 0.0);
        let idle = an.local_pose(&rig, 1.0);
        an.play(Some("walk"), 1.0);
        let mid = an.local_pose(&rig, 1.0 + BLEND_S / 2.0);
        let end = an.local_pose(&rig, 1.0 + BLEND_S * 2.0);
        assert_ne!(mid, idle);
        assert!(close(&end, &rig.sample(walk, BLEND_S * 2.0)));
        // Two steps per walk cycle.
        let steps: usize = (0..40)
            .map(|i| an.events(&rig, 1.0 + i as f64 * 0.05, 1.0 + (i + 1) as f64 * 0.05).len())
            .sum();
        assert!((steps as f64 - 2.0 / walk.length * 2.0).abs() <= 1.0, "{steps}");
    }

    #[test]
    fn checks_find_mistakes_and_files_round_trip() {
        let mut rig = builtin_rig(PLAYER_RIG).unwrap();
        let text = to_text(&rig).unwrap();
        assert_eq!(parse(&text).unwrap(), rig);
        rig.parts[1].parent = Some("nobody".into());
        rig.clips.get_mut("walk").unwrap().tracks.insert("tail".into(), vec![]);
        let p = rig.check();
        assert!(p.iter().any(|l| l.contains("nobody")), "{p:?}");
        assert!(p.iter().any(|l| l.contains("no part 'tail'")), "{p:?}");
        assert_eq!(
            pick_clip(
                &rig,
                Motion {
                    speed: 5.0,
                    on_ground: true,
                    rise: 0.0
                }
            ),
            Some("run")
        );
        assert_eq!(
            pick_clip(
                &rig,
                Motion {
                    speed: 0.0,
                    on_ground: false,
                    rise: -3.0
                }
            ),
            Some("fall")
        );
    }
}
