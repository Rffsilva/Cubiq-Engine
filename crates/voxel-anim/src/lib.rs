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

use glam::{DMat3, DQuat, DVec3, EulerRot};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod aim;
pub mod builtin;
pub mod figure;
pub mod human;
pub mod kata;
pub mod own;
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
    /// False: it does not swim by itself (it falls in water, as in the
    /// air). Left out: in water its clips swim, tread_water, swim_under,
    /// swim_down and swim_up play, and a rig with the joints of "human"
    /// that has none of them borrows the built-in ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swims: Option<bool>,
    /// Parts drawn from other smooth models ([`Rig::drawn_as`]).
    #[serde(skip)]
    #[schemars(skip)]
    pub layers: Vec<Overlay>,
    /// Where its own parts had their centres: what they carry stays there
    /// when they are drawn as others.
    #[serde(skip)]
    #[schemars(skip)]
    pub grips: Vec<[f64; 3]>,
    /// Parents come before their children.
    pub parts: Vec<Part>,
    #[serde(default)]
    pub clips: BTreeMap<String, Clip>,
}

/// Some parts of a smooth model (named as in [`Rig::smooth`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub smooth: String,
    pub parts: Vec<String>,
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
    /// It lasts until this second of the clip (a trail, an aura).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    /// The part it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Two points on that part, metres from its pivot in the part's own
    /// turn: fist and tip of a sword, ankle and toes of a foot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<[[f64; 3]; 2]>,
}

impl ClipEvent {
    pub fn new(t: f64, name: impl Into<String>) -> Self {
        Self {
            t,
            name: name.into(),
            until: None,
            part: None,
            line: None,
        }
    }
}

/// An event an [`Animator`] went past.
#[derive(Clone, Debug, PartialEq)]
pub struct Passed {
    /// Seconds of game time.
    pub at: f64,
    /// Seconds of clip per second of game around then.
    pub speed: f64,
    pub event: ClipEvent,
}

impl Clip {
    /// The events after second `a` of the clip and up to `b`; a looping
    /// clip's seconds count on.
    pub fn passed(&self, a: f64, b: f64) -> Vec<&ClipEvent> {
        let on = |e: &&ClipEvent| {
            // Any repeat of the event time inside (a, b].
            let t = if self.looping && self.length > 0.0 {
                e.t + ((b - e.t) / self.length).floor() * self.length
            } else {
                e.t
            };
            t > a && t <= b
        };
        self.events.iter().filter(on).collect()
    }

    /// The events that last over second `t` of the clip.
    pub fn active(&self, t: f64) -> Vec<&ClipEvent> {
        let t = if self.looping && self.length > 0.0 {
            t.rem_euclid(self.length)
        } else {
            t
        };
        self.events.iter().filter(|e| e.until.is_some_and(|u| e.t <= t && t < u)).collect()
    }
}

/// One part placed: the centre of its model's box and its turn, in the
/// entity's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartPose {
    pub centre: DVec3,
    pub rot: DQuat,
    /// What stretches the turned part (identity: nothing).
    pub warp: DMat3,
}

impl PartPose {
    /// Where the joint of a part is that has its centre `offset` from it.
    pub fn joint(&self, offset: [f64; 3]) -> DVec3 {
        self.centre - self.warp * (self.rot * DVec3::from_array(offset))
    }
}

/// Local turn and shift of each part (before the hierarchy is applied),
/// and how the figure is out of shape, if it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalPose(pub Vec<(DQuat, DVec3)>, pub Option<Box<Warp>>);

/// Squash and stretch, on top of a pose.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Warp {
    /// Size of a part along its own axes, with all that hangs from it.
    pub sizes: Vec<(usize, DVec3)>,
    /// Maps of the figure's space, one after the other: of a part (from
    /// its joint on) with all that hangs from it, or of the whole figure
    /// about a point.
    pub maps: Vec<(Result<usize, DVec3>, DMat3)>,
}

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
        LocalPose(vec![(DQuat::IDENTITY, DVec3::ZERO); self.parts.len()], None)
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
                warp: DMat3::IDENTITY,
            });
        }
        if let Some(w) = &local.1 {
            self.warp(local, w, &mut out);
        }
        out
    }

    /// The part `i` or something above it is `top`.
    fn within(&self, mut i: usize, top: usize) -> bool {
        while i != top {
            match self.parts[i].parent.as_ref().and_then(|n| self.part_index(n)).filter(|j| *j < i) {
                Some(j) => i = j,
                None => return false,
            }
        }
        true
    }

    fn warp(&self, local: &LocalPose, w: &Warp, out: &mut [PartPose]) {
        // From each part's own space to the figure's.
        let mut whole: Vec<(DMat3, DVec3)> = Vec::with_capacity(self.parts.len());
        for (i, p) in self.parts.iter().enumerate() {
            let (turn, shift) = local.0.get(i).copied().unwrap_or((DQuat::IDENTITY, DVec3::ZERO));
            let up = p.parent.as_ref().and_then(|n| self.part_index(n)).filter(|j| *j < i);
            let (l, at) = up.map_or((DMat3::IDENTITY, DVec3::ZERO), |j| whole[j]);
            let size = w.sizes.iter().filter(|s| s.0 == i).fold(DVec3::ONE, |a, s| a * s.1);
            whole.push((
                l * DMat3::from_quat(turn) * DMat3::from_diagonal(size),
                at + l * (DVec3::from_array(p.pivot) + shift),
            ));
        }
        for (what, m) in &w.maps {
            let about = match what {
                Ok(i) => whole.get(*i).map_or(DVec3::ZERO, |j| j.1),
                Err(p) => *p,
            };
            for (i, (l, at)) in whole.iter_mut().enumerate() {
                if what.is_err() || what.is_ok_and(|top| self.within(i, top)) {
                    *l = *m * *l;
                    *at = about + *m * (*at - about);
                }
            }
        }
        for ((o, (l, at)), p) in out.iter_mut().zip(whole).zip(&self.parts) {
            o.centre = at + l * DVec3::from_array(p.offset);
            o.warp = l * DMat3::from_quat(o.rot).transpose();
        }
    }

    /// How each part of [`Rig::place`] is stretched, in the world; empty
    /// when nothing is.
    pub fn warps(&self, local: &LocalPose, yaw_deg: f64) -> Vec<DMat3> {
        if local.1.is_none() {
            return Vec::new();
        }
        let turn = DMat3::from_rotation_y(-yaw_deg.to_radians());
        let pose = self.pose(local);
        pose.iter().map(|p| turn * p.warp * turn.transpose()).collect()
    }

    /// This rig, its joints and clips, drawn as others are, part by part by
    /// name: all as `body`, and some parts as those of further rigs. What a
    /// body has besides hangs along with it; what it lacks is not drawn.
    /// Says what is wrong when they do not go together: a body has at least
    /// half of the parts.
    pub fn drawn_as(&self, body: Option<&Rig>, parts: &[(String, &Rig)]) -> Result<Rig, String> {
        let mut out = self.clone();
        out.grips = self.parts.iter().map(|p| p.offset).collect();
        let swap = |out: &mut Rig, from: &Rig, name: &str| {
            let Some(p) = from.parts.iter().find(|p| p.name == name) else {
                return false;
            };
            match out.part_index(name) {
                Some(i) => {
                    out.parts[i].model = p.model.clone();
                    out.parts[i].offset = p.offset;
                }
                None if p.parent.as_ref().is_none_or(|u| out.part_index(u).is_some()) && out.parts.len() < MAX_PARTS => {
                    out.parts.push(p.clone());
                }
                None => return false,
            }
            true
        };
        if let Some(b) = body {
            for p in &mut out.parts {
                p.model.clear();
            }
            for p in &b.parts {
                swap(&mut out, b, &p.name);
            }
            let same = b.parts.iter().filter(|p| self.part_index(&p.name).is_some()).count();
            if same * 2 < self.parts.len() {
                return Err(format!(
                    "they share {same} of its {} parts by name (this one has {}; that one {})",
                    self.parts.len(),
                    self.names(),
                    b.names()
                ));
            }
            out.smooth = b.smooth.clone();
        }
        for (name, from) in parts {
            if !swap(&mut out, from, name) {
                return Err(format!("it has no part '{name}' (it has {})", from.names()));
            }
            match (&out.smooth, &from.smooth) {
                (None, None) => {}
                (Some(_), Some(s)) => match out.layers.iter_mut().find(|l| l.smooth == *s) {
                    Some(l) => l.parts.push(name.clone()),
                    None => out.layers.push(Overlay {
                        smooth: s.clone(),
                        parts: vec![name.clone()],
                    }),
                },
                (a, _) => {
                    let (this, that) = if a.is_some() { ("smooth", "voxels") } else { ("voxels", "smooth") };
                    return Err(format!("one is {this} and the other {that}: write both with the same output"));
                }
            }
        }
        Ok(out)
    }

    /// Its parts, for messages.
    pub fn names(&self) -> String {
        let names: Vec<&str> = self.parts.iter().map(|p| p.name.as_str()).collect();
        names.join(", ")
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
            let shift = self
                .grips
                .get(i)
                .map_or(DVec3::ZERO, |g| DVec3::from_array(*g) - DVec3::from_array(self.parts[i].offset));
            return (centre + rot * shift, rot);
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
        None,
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
    pub water: Water,
}

/// How deep in water a character is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Water {
    /// Dry, or wading.
    #[default]
    Out,
    /// Swimming with the head out.
    Afloat,
    /// The eyes are under.
    Under,
}

impl Water {
    /// From how the game sees it: deep enough to swim, eyes under.
    pub fn of(swims: bool, under: bool) -> Self {
        match (swims, under) {
            (_, true) => Self::Under,
            (true, _) => Self::Afloat,
            _ => Self::Out,
        }
    }
}

/// A clip a script plays on an entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing<'a> {
    pub clip: &'a str,
    /// Seconds of game time it started at.
    pub start: f64,
    /// Only on this part and what hangs from it, over the automatic clips
    /// (see [`Rig::branch`]); "*" is the parts the clip has keys for.
    pub over: Option<&'a str>,
    /// Seconds to come in and to go.
    pub fade: Option<f64>,
    /// Which part of the clip shows when.
    pub pace: Pace,
    /// The second of the clip it ends at by itself.
    pub end: Option<f64>,
    /// The clip over part of the body it replaced.
    pub before: Option<Before<'a>>,
}

/// A clip over part of the body that another one replaced while it showed.
/// It stays under that one until that one is all there, so what is below
/// both never shows in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Before<'a> {
    pub clip: &'a str,
    pub over: &'a str,
    pub fade: Option<f64>,
    pub pace: Pace,
}

impl<'a> Playing<'a> {
    pub fn new(clip: &'a str, start: f64) -> Self {
        Self {
            clip,
            start,
            over: None,
            fade: None,
            pace: Pace::from(start),
            end: None,
            before: None,
        }
    }
}

/// Which second of a clip shows at which second of game time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Seconds of game time from which `speed` counts.
    pub since: f64,
    /// Second of the clip shown then.
    pub at: f64,
    /// Seconds of clip per second of game: 0 holds it.
    pub speed: f64,
}

impl Pace {
    /// From the beginning, as fast as it was made.
    pub fn from(start: f64) -> Self {
        Self {
            since: start,
            at: 0.0,
            speed: 1.0,
        }
    }

    /// The second of the clip shown at `now`.
    pub fn at(&self, now: f64) -> f64 {
        self.at + (now - self.since).max(0.0) * self.speed
    }
}

/// A clip on its way: held, slowed or sped up it stays the same one.
#[derive(Clone, Debug)]
struct Run {
    clip: String,
    /// When it was put on: with the name, which one it is.
    start: f64,
    pace: Pace,
    /// Its pace before the last change, and when that was.
    was: Option<(f64, Pace)>,
}

impl Run {
    fn new(clip: &str, start: f64, pace: Pace) -> Self {
        Self {
            clip: clip.into(),
            start,
            pace,
            was: None,
        }
    }

    fn set(&mut self, pace: Pace, now: f64) {
        if self.pace != pace {
            self.was = Some((now, self.pace));
            self.pace = pace;
        }
    }

    /// The events passed between `from` and `to`; automatic clips are
    /// moved on by hand at `rate`.
    fn events<'r>(&self, rig: &'r Rig, from: f64, to: f64, rate: f64, out: &mut Vec<&'r ClipEvent>) {
        let Some(clip) = rig.clips.get(&self.clip) else { return };
        let b = self.pace.at(to);
        let step = match &self.was {
            Some((when, p)) if *when > from => b - p.at(from),
            _ => (to - from) * self.pace.speed * rate,
        };
        passed(clip, b, step, to - from, out);
    }
}

/// Seconds a clip over part of the body takes to come in and to go.
pub const OVER_S: f64 = 0.1;

/// A clip over part of the body, kept while it plays and fades.
#[derive(Clone, Debug)]
struct Layer {
    run: Run,
    over: String,
    fade: f64,
    end: Option<f64>,
}

impl Layer {
    fn of(p: &Playing) -> Option<Self> {
        Some(Self {
            run: Run::new(p.clip, p.start, p.pace),
            over: p.over?.into(),
            fade: p.fade.unwrap_or(OVER_S).max(0.0),
            end: p.end,
        })
    }

    fn same(&self, o: &Layer) -> bool {
        self.run.clip == o.run.clip && self.run.start == o.run.start && self.over == o.over
    }

    /// How much of it shows at `now`. It goes by the clip's own time, so
    /// one that is held while it fades out stays as it is.
    fn weight(&self, now: f64) -> f64 {
        let come = now - self.run.start;
        let come = if self.fade > 1e-6 {
            (come / self.fade).clamp(0.0, 1.0)
        } else {
            f64::from(come >= 0.0)
        };
        come.min(self.left(now))
    }

    /// How much is left of it at `now` towards its own end: 1 until its last
    /// `fade` seconds.
    fn left(&self, now: f64) -> f64 {
        let Some(e) = self.end else { return 1.0 };
        let t = e - self.run.pace.at(now);
        if self.fade > 1e-6 {
            (t / self.fade).clamp(0.0, 1.0)
        } else {
            f64::from(t >= 0.0)
        }
    }

    /// Which parts of the rig it moves.
    fn covers(&self, rig: &Rig) -> Vec<bool> {
        let Some(clip) = rig.clips.get(&self.run.clip) else {
            return vec![false; rig.parts.len()];
        };
        match rig.branch(&self.over) {
            Some(b) if self.over != "*" => b,
            _ => rig.parts.iter().map(|p| clip.tracks.contains_key(&p.name)).collect(),
        }
    }

    /// Lay it over `pose`, as much on each part as `weight` says.
    fn put(&self, rig: &Rig, pose: &mut LocalPose, now: f64, weight: impl Fn(usize) -> f64) {
        let Some(clip) = rig.clips.get(&self.run.clip) else { return };
        let on: Vec<(usize, f64)> = self
            .covers(rig)
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .map(|(i, _)| (i, weight(i)))
            .collect();
        if on.iter().all(|(_, w)| *w <= 0.0) {
            return;
        }
        let theirs = rig.sample(clip, self.run.pace.at(now));
        for (i, w) in on.into_iter().filter(|(_, w)| *w > 0.0) {
            let ((ra, pa), (rb, pb)) = (pose.0[i], theirs.0[i]);
            pose.0[i] = (ra.slerp(rb, w), pa.lerp(pb, w));
        }
    }
}

impl Rig {
    /// Which parts are `part` or hang from it. "torso" is everything above
    /// the hips, for rigs that call it spine or chest. None: there is no
    /// such part. "*" (the parts a clip has keys for) is all of them.
    pub fn branch(&self, part: &str) -> Option<Vec<bool>> {
        if part == "*" {
            return Some(vec![true; self.parts.len()]);
        }
        let top = self.part_index(part).or_else(|| match part {
            "torso" | "body" | "upper" => ["torso", "body", "spine", "chest"].iter().find_map(|n| self.part_index(n)),
            _ => None,
        })?;
        let mut on = vec![false; self.parts.len()];
        for i in 0..self.parts.len() {
            let up = self.parts[i].parent.as_ref().and_then(|n| self.part_index(n));
            on[i] = i == top || up.is_some_and(|u| u < i && on[u]);
        }
        Some(on)
    }

    /// The events that last over game time `t` in what a script plays.
    pub fn active(&self, playing: Option<Playing>, t: f64) -> Vec<&ClipEvent> {
        let Some(p) = playing.filter(|p| p.start <= t && p.end.is_none_or(|e| p.pace.at(t) < e)) else {
            return Vec::new();
        };
        self.clips.get(p.clip).map_or_else(Vec::new, |c| c.active(p.pace.at(t)))
    }

    /// Lay a clip over part of `pose` ([`Playing::over`]) as it is at `t`.
    pub fn lay_over(&self, pose: &mut LocalPose, playing: &Playing, t: f64) {
        if let Some(l) = Layer::of(playing) {
            let w = l.weight(t);
            l.put(self, pose, t, |_| w);
        }
    }

    /// The pose at game time `t` with no history: what a script `playing`
    /// shows, over or instead of the clip `auto` it plays by itself.
    pub fn pose_with(&self, auto: Option<&str>, playing: Option<Playing>, t: f64) -> LocalPose {
        let Some(p) = playing.filter(|p| p.end.is_none_or(|e| p.pace.at(t) < e)) else {
            return self.pose_at(auto.map(|c| (c, 0.0)), t);
        };
        let Some(l) = Layer::of(&p) else {
            return self.pose_at(Some((p.clip, 0.0)), p.pace.at(t));
        };
        let mut pose = self.pose_at(auto.map(|c| (c, 0.0)), t);
        if let Some(b) = &p.before {
            let old = Layer {
                run: Run::new(b.clip, 0.0, b.pace),
                over: b.over.into(),
                fade: b.fade.unwrap_or(OVER_S).max(0.0),
                end: None,
            };
            let own = if old.fade > 1e-6 {
                (1.0 - (t - p.start) / old.fade).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (on, left) = (l.covers(self), l.left(t));
            old.put(self, &mut pose, t, |i| if on[i] { own.max(left) } else { own });
        }
        let w = l.weight(t);
        l.put(self, &mut pose, t, |_| w);
        pose
    }
}

/// Plays clips on one entity: a clip asked for by a script, or one picked
/// from how the character moves; switches blend over [`BLEND_S`].
#[derive(Clone, Debug, Default)]
pub struct Animator {
    current: Option<Run>,
    /// And since when it is no longer the current one.
    previous: Option<(Run, f64)>,
    /// Seconds of clip per second of game (0 stands for 1: just made).
    rate: f64,
    /// When [`Animator::go`] was last called.
    moved: Option<f64>,
    /// Seconds the last switch takes (none: [`BLEND_S`]).
    blend: Option<f64>,
    over: Option<Layer>,
    /// Clips over part of the body that were taken off or replaced, the
    /// oldest first.
    going: Vec<Going>,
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
    // Swimming; one that wades with the feet on the ground walks.
    let swims = m.water == Water::Under || m.water == Water::Afloat && !m.on_ground;
    if swims && rig.swims != Some(false) {
        let (way, under) = (m.speed.hypot(m.rise), m.water == Water::Under);
        let steep = m.rise.atan2(m.speed).to_degrees();
        let want: &[&'static str] = if under && way > 1.0 {
            if steep < -25.0 {
                &["swim_down", "swim_under", "swim"]
            } else if steep > 25.0 {
                &["swim_up", "swim_under", "swim"]
            } else {
                &["swim_under", "swim"]
            }
        } else if under && m.on_ground {
            &["idle"]
        } else if !under && m.speed > 0.6 {
            &["swim"]
        } else {
            &["tread_water", "swim"]
        };
        if let Some(c) = want.iter().copied().find(|n| has(n)) {
            return Some(c);
        }
    }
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

/// A clip over part of the body on its way out.
#[derive(Clone, Debug)]
struct Going {
    layer: Layer,
    since: f64,
    /// How much of it showed then.
    from: f64,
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
        self.current.as_ref().map(|c| c.clip.as_str())
    }

    /// Clip events passed between `from` and `to` (seconds of game time)
    /// in the clip playing now: "step" for footsteps.
    pub fn events<'r>(&self, rig: &'r Rig, from: f64, to: f64) -> Vec<&'r ClipEvent> {
        let mut out = Vec::new();
        if let Some(c) = &self.current {
            let rate = if self.rate > 0.0 { self.rate } else { 1.0 };
            c.events(rig, from, to, rate, &mut out);
        }
        if let Some(l) = &self.over {
            l.run.events(rig, from, to, 1.0, &mut out);
        }
        out
    }

    /// [`Animator::events`] with the exact time each passed at. `froms`: the
    /// second to look from for the body and for a clip over a part of it
    /// (one that was heard of late is looked at from its start).
    pub fn passed(&self, rig: &Rig, froms: [f64; 2], to: f64) -> Vec<Passed> {
        let rate = if self.rate > 0.0 { self.rate } else { 1.0 };
        let runs = [
            self.current.as_ref().map(|r| (r, froms[0], rate)),
            self.over.as_ref().map(|l| (&l.run, froms[1], 1.0)),
        ];
        let mut out = Vec::new();
        for (run, from, rate) in runs.into_iter().flatten() {
            let Some(clip) = rig.clips.get(&run.clip) else { continue };
            let mut events = Vec::new();
            run.events(rig, from, to, rate, &mut events);
            let end = run.pace.at(to);
            let speed = run.pace.speed * rate;
            out.extend(events.into_iter().map(|e| {
                let round = if clip.looping {
                    ((end - e.t) / clip.length).floor().max(0.0)
                } else {
                    0.0
                };
                let ago = if speed > 1e-6 {
                    (end - e.t - round * clip.length) / speed
                } else {
                    0.0
                };
                Passed {
                    at: (to - ago).clamp(from, to),
                    speed,
                    event: e.clone(),
                }
            }));
        }
        out.sort_by(|a, b| a.at.total_cmp(&b.at));
        out
    }

    /// The events that last over `now`, of what plays now, on the body and
    /// over a part of it.
    pub fn active<'r>(&self, rig: &'r Rig, now: f64) -> Vec<&'r ClipEvent> {
        let runs = self.current.iter().chain(self.over.iter().map(|l| &l.run));
        runs.filter_map(|r| Some(rig.clips.get(&r.clip)?.active(r.pace.at(now))))
            .flatten()
            .collect()
    }

    /// Put a clip over part of the body, or take it off (None).
    pub fn play_over(&mut self, p: Option<Playing>, now: f64) {
        let new = p.as_ref().and_then(Layer::of);
        match (&mut self.over, &new) {
            (None, None) => return,
            // The same one, perhaps held or at another speed.
            (Some(l), Some(n)) if l.same(n) => {
                l.run.set(n.run.pace, now);
                (l.fade, l.end) = (n.fade, n.end);
                return;
            }
            _ => {}
        }
        if let Some(l) = self.over.take() {
            let w = l.weight(now);
            if w > 0.0 {
                self.going.push(Going {
                    layer: l,
                    since: now,
                    from: w,
                });
            }
        }
        self.over = new;
    }

    /// Play the clip that fits how the character moves, at the pace of its
    /// steps. Called every frame.
    pub fn go(&mut self, rig: &Rig, m: Motion, now: f64) {
        let since = self.moved.map_or(0.0, |t| (now - t).max(0.0));
        let clip = pick_clip(rig, m);
        let before = self.current.clone();
        self.play(clip, now);
        self.moved = Some(now);
        let Some(run) = &mut self.current else { return };
        let Some(c) = rig.clips.get(run.clip.as_str()) else { return };
        // Swimming goes up and down too.
        let speed = if m.water == Water::Out { m.speed } else { m.speed.hypot(m.rise) };
        self.rate = clip_rate(c, speed);
        match before {
            // The same clip: it has gone on by `rate` for this frame.
            Some(b) if b.clip == run.clip => run.pace.since += since * (1.0 - self.rate),
            // From a walk into a run in mid-step.
            Some(b) => {
                if let Some(w) = rig.clips.get(&b.clip)
                    && w.speed.is_some()
                    && c.speed.is_some()
                {
                    run.pace = Pace::from(now - (b.pace.at(now) / w.length).rem_euclid(1.0) * c.length);
                }
            }
            None => {}
        }
    }

    /// Play `clip` from time `now` unless it is already playing.
    pub fn play(&mut self, clip: Option<&str>, now: f64) {
        if self.clip() == clip {
            // One that a script held or slowed goes on by itself.
            if let Some(c) = &mut self.current
                && c.pace.speed != 1.0
            {
                let on = Pace::from(now - c.pace.at(now));
                c.set(on, now);
            }
            return;
        }
        (self.rate, self.moved) = (1.0, None);
        if let Some(c) = self.current.take() {
            self.previous = Some((c, now));
        }
        self.current = clip.map(|c| Run::new(c, now, Pace::from(now)));
    }

    /// How long the next switches take, seconds (none: [`BLEND_S`]).
    pub fn fade(&mut self, s: Option<f64>) {
        self.blend = s;
    }

    /// Play a script's clip on the whole body (the same on every machine).
    /// Called every frame: one that is held or changes its speed goes on
    /// from where it is.
    pub fn play_whole(&mut self, p: &Playing, now: f64) {
        if let Some(c) = &mut self.current
            && c.clip == p.clip
            && c.start == p.start
        {
            c.set(p.pace, now);
            return;
        }
        (self.rate, self.moved) = (1.0, None);
        if let Some(c) = self.current.take() {
            self.previous = Some((c, now));
        }
        self.current = Some(Run::new(p.clip, p.start, p.pace));
    }

    /// The local pose at `now`.
    pub fn local_pose(&mut self, rig: &Rig, now: f64) -> LocalPose {
        let mut pose = self.whole(rig, now);
        if self.over.is_none() && self.going.is_empty() {
            return pose;
        }
        // How much each part still has of the clip that was replaced: under
        // the one that comes in over it, it stays until that one is all
        // there, so what is below both never shows. Newest first.
        let n = rig.parts.len();
        let mut under = vec![0.0; n];
        let mut seen = vec![1.0; n];
        if let Some(l) = &self.over {
            let (w, left) = (l.weight(now), l.left(now));
            for (i, _) in l.covers(rig).iter().enumerate().filter(|(_, on)| **on) {
                (under[i], seen[i]) = (left, 1.0 - w);
            }
        }
        let mut weights = vec![Vec::new(); self.going.len()];
        for (g, out) in self.going.iter().zip(&mut weights).rev() {
            let l = &g.layer;
            let own = if l.fade > 1e-6 {
                (1.0 - (now - g.since) / (l.fade * g.from)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let on = l.covers(rig);
            let part: Vec<f64> = (0..n).map(|i| if on[i] { own.max(under[i]) } else { 0.0 }).collect();
            // Gone for good once nothing of it can be seen.
            if own > 0.0 || (0..n).any(|i| part[i] * seen[i] > 1e-6) {
                *out = part.iter().map(|p| p * g.from).collect();
            }
            for i in (0..n).filter(|i| on[*i]) {
                // What it had wholly covered does not come back.
                let below = if g.from < 1.0 { part[i] } else { 0.0 };
                (under[i], seen[i]) = (below, seen[i] * (1.0 - part[i] * g.from));
            }
        }
        for (g, w) in self.going.iter().zip(&weights).filter(|(_, w)| !w.is_empty()) {
            g.layer.put(rig, &mut pose, now, |i| w[i]);
        }
        let mut keep = weights.iter().map(|w| !w.is_empty());
        self.going.retain(|_| keep.next().unwrap_or(false));
        if let Some(l) = &self.over {
            let w = l.weight(now);
            l.put(rig, &mut pose, now, |_| w);
        }
        pose
    }

    /// Without what plays over part of it.
    fn whole(&mut self, rig: &Rig, now: f64) -> LocalPose {
        let sample = |c: Option<&Run>| -> LocalPose {
            match c.and_then(|c| Some((rig.clips.get(&c.clip)?, c.pace.at(now)))) {
                Some((clip, t)) => rig.sample(clip, t),
                None => rig.rest(),
            }
        };
        let cur = sample(self.current.as_ref());
        let Some((before, switched)) = &self.previous else {
            return cur;
        };
        let blend_s = self.blend.unwrap_or(BLEND_S).max(1e-6);
        let w = ((now - switched) / blend_s).clamp(0.0, 1.0);
        if w >= 1.0 {
            (self.previous, self.blend) = (None, None);
            return cur;
        }
        let prev = sample(Some(before));
        blend(&prev, &cur, w)
    }
}

/// The events of `clip` in the last `step` seconds of its time before `b`.
fn passed<'r>(clip: &'r Clip, b: f64, step: f64, real: f64, out: &mut Vec<&'r ClipEvent>) {
    if clip.events.is_empty() || real <= 0.0 || real > clip.length {
        return;
    }
    out.extend(clip.passed(b - step, b));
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
    let long = toml::to_string_pretty(rig).map_err(|e| e.to_string())?;
    // Each three numbers on one line, not five: a rig with thirty clips has
    // thousands of keys.
    let mut out = String::with_capacity(long.len());
    let mut lines = long.lines();
    while let Some(l) = lines.next() {
        out.push_str(l);
        if l.ends_with(" = [") {
            let mut ahead = lines.clone();
            let mut numbers: Vec<&str> = Vec::new();
            let end = loop {
                let n = ahead.next().unwrap_or_default().trim();
                match n.strip_suffix(',').filter(|n| n.parse::<f64>().is_ok()) {
                    Some(n) => numbers.push(n),
                    None => break n,
                }
            };
            if end == "]" && !numbers.is_empty() {
                out.push_str(&numbers.join(", "));
                out.push(']');
                lines = ahead;
            }
        }
        out.push('\n');
    }
    // Words that happen to look like that stay as they were written.
    Ok(if parse(&out).as_ref() == Ok(rig) { out } else { long })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dev team issue #300: from one clip over a part to the next, the clip
    /// below shows only as far as both let it.
    #[test]
    fn a_fade_between_two_clips_over_a_part_leaves_out_what_is_below() {
        let rig = parse(
            r#"
            [[parts]]
            name = "hips"
            model = ""
            pivot = [0, 1, 0]
            offset = [0, 0, 0]
            [[parts]]
            name = "belly"
            model = ""
            pivot = [0, 1, 0]
            offset = [0, 0, 0]
            parent = "hips"
            [[parts]]
            name = "arm"
            model = ""
            pivot = [0, 1, 0]
            offset = [0, 0, 0]
            parent = "belly"
            [clips.idle]
            length = 1.0
            [[clips.idle.tracks.belly]]
            t = 0.0
            rot = [0, 0, -40]
            [[clips.idle.tracks.arm]]
            t = 0.0
            rot = [0, 0, -40]
            [clips.a]
            length = 9.0
            [[clips.a.tracks.belly]]
            t = 0.0
            rot = [0, 0, 0]
            [clips.b]
            length = 9.0
            [[clips.b.tracks.belly]]
            t = 0.0
            rot = [0, 0, 20]
            "#,
        )
        .unwrap();
        let clip = |clip, start, over, fade| Playing {
            clip,
            start,
            pace: Pace::from(start),
            end: None,
            over: Some(over),
            fade: Some(fade),
            before: None,
        };
        let lean = |a: &mut Animator, part: usize, t: f64| to_euler(a.local_pose(&rig, t).0[part].0)[2];
        let mut a = Animator::default();
        a.play(Some("idle"), 0.0);
        a.play_over(Some(clip("a", 0.0, "belly", 0.05)), 0.0);
        assert!(lean(&mut a, 1, 1.0).abs() < 1e-6);
        // The new one comes in slower than the old one goes out.
        a.play_over(Some(clip("b", 1.0, "belly", 0.2)), 1.0);
        let mut last = 0.0;
        for k in 0..=12 {
            let x = lean(&mut a, 1, 1.0 + k as f64 / 40.0);
            assert!(x > last - 1e-6 && x < 20.0 + 1e-6, "{k}: {last} {x}");
            last = x;
        }
        assert!((last - 20.0).abs() < 1e-6 && a.going.is_empty());
        // The same without a history, as in a picture.
        let old = clip("a", 0.0, "belly", 0.05);
        let new = Playing {
            before: Some(Before {
                clip: "a",
                over: "belly",
                fade: old.fade,
                pace: old.pace,
            }),
            ..clip("b", 1.0, "belly", 0.2)
        };
        let lean_at = |t: f64| to_euler(rig.pose_with(Some("idle"), Some(new), t).0[1].0)[2];
        assert!(lean_at(1.0).abs() < 1e-6 && (lean_at(1.1) - 10.0).abs() < 0.1 && (lean_at(1.3) - 20.0).abs() < 1e-6);
        // Three quick ones: nothing jumps.
        for (n, t) in [("a", 2.0), ("b", 2.1), ("a", 2.15)] {
            let before = lean(&mut a, 1, t);
            a.play_over(Some(clip(n, t, "belly", 0.2)), t);
            assert!((lean(&mut a, 1, t) - before).abs() < 1e-6);
            for k in 0..5 {
                assert!(lean(&mut a, 1, t + k as f64 / 100.0) > -1e-6);
            }
        }
        // One over less of the body: the rest goes back to what is below.
        a.play_over(Some(clip("b", 4.0, "arm", 0.2)), 4.0);
        assert!((lean(&mut a, 1, 4.1) + 20.0).abs() < 1.0);
        assert!((lean(&mut a, 1, 4.3) + 40.0).abs() < 1e-6);
        // Taken off, it all does.
        a.play_over(None, 5.0);
        assert!((lean(&mut a, 2, 5.3) + 40.0).abs() < 1e-6 && a.going.is_empty());
    }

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
    fn events_say_when_exactly_they_passed() {
        let mut rig = builtin_rig(PLAYER_RIG).unwrap();
        let walk = rig.clips.get_mut("walk").unwrap();
        walk.length = 1.0;
        walk.events = vec![ClipEvent::new(0.25, "step")];
        let mut an = Animator::default();
        an.play(Some("walk"), 10.0);
        let at = |a: f64, b: f64| -> Vec<f64> { an.passed(&rig, [a, a], b).iter().map(|p| p.at).collect() };
        let near = |got: Vec<f64>, want: f64| assert!(got.len() == 1 && (got[0] - want).abs() < 1e-9, "{got:?} {want}");
        near(at(10.2, 10.3), 10.25);
        near(at(12.2, 12.9), 12.25);
        assert!(at(10.3, 11.2).is_empty());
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
                    rise: 0.0,
                    water: Water::Out,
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
                    rise: -3.0,
                    water: Water::Out,
                }
            ),
            Some("fall")
        );
    }
}
