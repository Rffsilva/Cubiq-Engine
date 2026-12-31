//! Playing effects written in Flare in a moving world: what the server
//! tells ([`Cue`], [`Stop`], [`SetOn`]), and [`Flares`], which every
//! viewer (the game window, pictures of a running game, films) runs by
//! itself: it remembers where bodies and their parts were a moment ago and
//! turns the running effects into one [`Frame`] for a camera.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use glam::{DQuat, DVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_anim::{Clip, LocalPose, Rig};
use voxel_flare::{Flare, Frame, LOOK_BACK, Limb, Play, Screen, Set, Spot, Stage, View};
use voxel_sim::Attachment;

use crate::render::{CameraPose, Lamp};

/// Most effects one viewer runs at once (the oldest short ones go first).
pub const MAX_RUNNING: usize = 256;
/// Smallest and largest `scale` of an effect.
pub const SCALE: [f64; 2] = [0.05, 50.0];

/// Seconds of a server tick.
fn secs(tick: u64) -> f64 {
    tick as f64 * voxel_sim::DT
}

/// Where a beam or a dash goes: an entity (its middle), or a place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Entity(u32),
    Pos([f64; 3]),
}

/// An effect a game started (`game.flare`). It is sent once; every viewer
/// plays it by itself from the start tick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    pub id: u32,
    /// assets/flares/<name>.flare, or a built-in one.
    pub name: String,
    /// Server tick it started on.
    pub start: u64,
    /// Where it started (the entity's feet, when it is on one).
    pub pos: [f64; 3],
    /// It is on this entity and moves with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// It hangs on this part of the entity's rig, or thing it carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Beams and dashes go to this part of the target, or thing it carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_part: Option<String>,
    /// From the middle of `part` (or the feet), metres in its own frame:
    /// forward, up, right. It turns with the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
    /// It faces where `part` looks or points, now and as it moves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aims: bool,
    /// Entities that stay in the picture, besides `entity` and `target`,
    /// while a backdrop of it hides the world.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<u32>,
    /// The way it faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
    /// Every size times this (none: 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Colours in place of the effect's own: name to "#rrggbb".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    /// Server tick a looping effect stops on, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<u64>,
    /// Only this player sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<u32>,
}

impl Cue {
    /// `aura on 12`, `beam on 3 (hand_r) to 7`, `boom at [1.0, 0.0, 2.0]`.
    pub fn describe(&self) -> String {
        let mut s = match self.entity {
            Some(e) => format!("{} on {e}", self.name),
            None => format!("{} at [{:.1}, {:.1}, {:.1}]", self.name, self.pos[0], self.pos[1], self.pos[2]),
        };
        if let Some(p) = &self.part {
            s.push_str(&format!(" ({p})"));
        }
        match self.target {
            Some(Target::Entity(e)) => s.push_str(&format!(" to {e}")),
            Some(Target::Pos(p)) => s.push_str(&format!(" to [{:.1}, {:.1}, {:.1}]", p[0], p[1], p[2])),
            None => {}
        }
        if let Some(p) = &self.target_part {
            s.push_str(&format!(" ({p})"));
        }
        s
    }
}

/// An effect told to stop: a looping one then fades out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stop {
    pub id: u32,
    pub tick: u64,
}

/// The set of effects an entity's movements start (`game.flare_set`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetOn {
    pub entity: u32,
    /// assets/flares/<name>.set, or a built-in one.
    pub set: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
}

/// A named moment, or a stretch, of a movement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moment {
    pub name: String,
    /// Seconds of game time.
    pub t: f64,
    /// The end of a stretch.
    pub until: Option<f64>,
    /// The rig part it is about.
    pub part: Option<String>,
    /// A blade or a limb in that part's own frame, metres: root and tip.
    pub line: Option<[[f64; 3]; 2]>,
}

impl Moment {
    /// A clip's event that passes at `t` seconds of game time and, if it is
    /// a stretch, lasts until `until`.
    pub fn of(e: &voxel_anim::ClipEvent, t: f64, until: Option<f64>) -> Self {
        Self {
            name: e.name.clone(),
            t,
            until,
            part: e.part.clone(),
            line: e.line,
        }
    }
}

/// An event an animator went past (see [`voxel_anim::Animator::passed`]).
impl From<&voxel_anim::Passed> for Moment {
    fn from(p: &voxel_anim::Passed) -> Self {
        let long = p.event.until.map(|u| (u - p.event.t).max(0.0) / p.speed.max(1e-6));
        Self::of(&p.event, p.at, long.map(|l| p.at + l))
    }
}

/// The moments of `clip` between the clip seconds `from` (not counted) and
/// `to`, a looping clip going round. `at` tells the game time of a clip
/// second.
pub fn moments(clip: &Clip, from: f64, to: f64, at: impl Fn(f64) -> f64) -> Vec<Moment> {
    let mut out = Vec::new();
    if !(to > from && clip.length > 0.0) {
        return out;
    }
    let moment = |e: &voxel_anim::ClipEvent, t: f64| Moment::of(e, at(t), e.until.map(|u| at(t + (u - e.t).max(0.0))));
    // What happens on the first moment of all counts.
    let from = if from <= 0.0 { -1e-9 } else { from };
    for e in &clip.events {
        if !clip.looping {
            if e.t > from && e.t <= to {
                out.push(moment(e, e.t));
            }
            continue;
        }
        let round = ((to - e.t) / clip.length).floor();
        let t = e.t + round * clip.length;
        if t > from && t >= 0.0 {
            out.push(moment(e, t));
        }
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

/// One part of a body, or a thing it carries, in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct PartSpot {
    pub name: String,
    /// Where a hand holds, else the middle.
    pub at: DVec3,
    pub rot: DQuat,
    /// From its joint to its far end; a blade from grip to tip.
    pub line: [DVec3; 2],
    /// For a carried thing: the part that carries it.
    pub on: Option<String>,
    /// What it fills, as a rounded stick (none: nothing, or a thing it
    /// only carries).
    pub limb: Option<Limb>,
}

/// How thick the parts of a grown person are, metres, by how their names
/// begin: for bodies whose parts have no model of their own.
const THICK: &[(&str, f64)] = &[
    ("hips", 0.13),
    ("spine", 0.13),
    ("chest", 0.15),
    ("torso", 0.15),
    ("body", 0.15),
    ("neck", 0.05),
    ("head", 0.1),
    ("collar", 0.06),
    ("arm", 0.05),
    ("elbow", 0.042),
    ("hand", 0.045),
    ("leg", 0.08),
    ("knee", 0.055),
    ("foot", 0.045),
    ("toe", 0.035),
];

/// Parts shorter than this share of a body's height are left out of its
/// limbs.
const SMALL: f64 = 0.045;

/// How thick a part is on a body of this height, metres.
pub(crate) fn thick(part: &str, height: f64) -> f64 {
    THICK.iter().find(|t| part.starts_with(t.0)).map_or(0.05, |t| t.1) * height / 1.75
}

/// Where a body is at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub feet: DVec3,
    /// Where the figure itself stands: a movement may carry it away from
    /// its entity (a dash, a jump inside a clip).
    pub stands: DVec3,
    /// Degrees, 0 = +x, 90 = +z.
    pub yaw: f64,
    /// Metres; 0 not known.
    pub height: f64,
    pub breadth: f64,
    /// Times its made size (what metres of a clip are multiplied by).
    pub scale: f64,
    pub parts: Vec<PartSpot>,
}

/// Parts that look somewhere, by how their names begin: their front is the
/// way they face, not the way their bone runs.
const LOOKS: &[&str] = &[
    "head", "skull", "face", "jaw", "mouth", "muzzle", "snout", "nose", "eye", "neck", "chest", "torso", "spine", "body", "hips", "pelvis",
    "belly",
];

fn facing(yaw: f64) -> DVec3 {
    let (s, c) = yaw.to_radians().sin_cos();
    DVec3::new(c, 0.0, s)
}

/// How far a pose moves the figure from where it stands at rest, in the
/// entity's frame: sideways with the part all others hang from, up when its
/// lowest end leaves the ground.
fn carried_off(rig: &Rig, local: &LocalPose) -> DVec3 {
    let (now, rest) = (rig.pose(local), rig.pose(&rig.rest()));
    let Some(root) = rig.parts.iter().position(|p| p.parent.is_none()) else {
        return DVec3::ZERO;
    };
    let joint = |list: &[voxel_anim::PartPose], i: usize| list[i].joint(rig.parts[i].offset);
    let low = |list: &[voxel_anim::PartPose]| {
        let ends = (0..list.len()).map(|i| (list[i].centre * 2.0 - joint(list, i)).y.min(joint(list, i).y));
        ends.fold(f64::MAX, f64::min)
    };
    let step = joint(&now, root) - joint(&rest, root);
    // A step lifts a heel: that is not leaving the ground.
    let up = (low(&now) - low(&rest) - 0.06).max(0.0);
    DVec3::new(step.x, up, step.z)
}

impl Body {
    /// A thing without parts.
    pub fn plain(feet: DVec3, yaw: f64, height: f64, breadth: f64) -> Self {
        Self {
            feet,
            stands: feet,
            yaw,
            height,
            breadth,
            scale: 1.0,
            parts: Vec::new(),
        }
    }

    /// A rigged figure in a pose, `scale` times its size, with what it
    /// carries; `size` tells the box of a carried model in metres.
    pub fn posed(
        rig: &Rig,
        local: &LocalPose,
        feet: DVec3,
        yaw: f64,
        scale: f64,
        attached: &[Attachment],
        mut size: impl FnMut(&str) -> Option<DVec3>,
    ) -> Self {
        let placed = rig.place(local, feet, yaw);
        // A bigger or smaller figure grows from its feet.
        let grown = |p: DVec3| feet + (p - feet) * scale;
        let mut parts = Vec::with_capacity(placed.len() + attached.len());
        // Fingers and eyes are no limbs of their own.
        let small = |l: &Limb, height: f64| l.ends[0].distance(l.ends[1]) + 2.0 * l.radius as f64 <= height * SMALL;
        let sizes: Vec<Option<DVec3>> = rig
            .parts
            .iter()
            .map(|p| if p.model.is_empty() { None } else { size(&p.model) })
            .collect();
        // Its top at rest: of the boxes, or a little over the middle of the
        // highest part.
        let top = |(p, s): (&voxel_anim::PartPose, &Option<DVec3>)| match s {
            Some(s) => p.centre.y + s.y * 0.5,
            None => p.centre.y * 1.08,
        };
        let height = rig.pose(&rig.rest()).iter().zip(&sizes).map(top).fold(0.0, f64::max);
        let height = if height > 0.0 { height * scale } else { scale };
        for &(i, centre, rot) in &placed {
            let p = &rig.parts[i];
            let half = rot * DVec3::from_array(p.offset);
            parts.push(PartSpot {
                name: p.name.clone(),
                at: grown(if p.carry.is_some() {
                    rig.hold(&placed, i, DVec3::ZERO).0
                } else {
                    centre
                }),
                rot,
                line: [grown(centre - half), grown(centre + half)],
                on: None,
                limb: Some(match sizes[i] {
                    // The stick in its box, along the longest side.
                    Some(s) => {
                        let s = s * scale;
                        let (long, a, b) = if s.y >= s.x && s.y >= s.z {
                            (DVec3::Y * s.y, s.x, s.z)
                        } else if s.x >= s.z {
                            (DVec3::X * s.x, s.y, s.z)
                        } else {
                            (DVec3::Z * s.z, s.x, s.y)
                        };
                        let radius = (a + b) * 0.25;
                        let reach = rot * (long * 0.5 - long.normalize_or_zero() * radius.min(long.length() * 0.5));
                        Limb {
                            ends: [grown(centre) - reach, grown(centre) + reach],
                            radius: radius as f32,
                        }
                    }
                    None => Limb {
                        ends: [grown(centre - half), grown(centre + half)],
                        radius: thick(&p.name, height) as f32,
                    },
                })
                .filter(|l| !small(l, height)),
            });
        }
        for a in attached {
            let Some(i) = rig.part_index(&a.part) else { continue };
            let (grip, turn) = rig.hold(&placed, i, DVec3::from_array(a.offset.unwrap_or([0.0; 3])));
            let (at, rot, k) = a.place(grip, turn, feet, scale);
            let half = size(&a.model).unwrap_or(DVec3::splat(0.1)) * 0.5 * k;
            // Its longest side is the blade; the end by the hand its root.
            let long = if half.y >= half.x && half.y >= half.z {
                DVec3::Y * half.y
            } else if half.x >= half.z {
                DVec3::X * half.x
            } else {
                DVec3::Z * half.z
            };
            let ends = [at - rot * long, at + rot * long];
            let hand = grown(rig.hold(&placed, i, DVec3::ZERO).0);
            let turned = ends[1].distance_squared(hand) < ends[0].distance_squared(hand);
            parts.push(PartSpot {
                name: a.model.clone(),
                at,
                rot,
                line: if turned { [ends[1], ends[0]] } else { ends },
                on: Some(a.part.clone()),
                limb: None,
            });
        }
        Self {
            feet,
            stands: feet + DQuat::from_rotation_y(-yaw.to_radians()) * carried_off(rig, local) * scale,
            yaw,
            height,
            breadth: height * 0.3,
            scale,
            parts,
        }
    }

    /// The own body seen through its eyes: the hands and what they carry
    /// go to where the view shows them, keeping how they move.
    pub fn first_person(&mut self, eye: DVec3, forward: DVec3, right: DVec3) {
        let ahead = facing(self.yaw);
        let aside = DVec3::new(-ahead.z, 0.0, ahead.x);
        for p in &mut self.parts {
            let part = p.on.as_deref().unwrap_or(&p.name);
            let side = match part {
                n if !["hand", "arm", "elbow", "wrist"].iter().any(|h| n.contains(h)) => continue,
                n if n.ends_with("_l") => -1.0,
                _ => 1.0,
            };
            let hangs = self.feet + DVec3::Y * self.height * 0.45 + aside * side * self.breadth * 0.5;
            let shown = eye - DVec3::Y * 0.35 + forward * 0.45 + right * 0.35 * side;
            let step = shown - hangs;
            p.at += step;
            p.line = p.line.map(|e| e + step);
            if let Some(l) = &mut p.limb {
                l.ends = l.ends.map(|e| e + step);
            }
        }
    }

    /// The hands' parts and what they carry go to where the view shows
    /// them: `seen` says where the hand it draws is, what it holds and the
    /// parts of a rig in front of the eyes ([`crate::hands`]).
    pub fn seen_in_hand(&mut self, seen: Vec<PartSpot>) {
        let Some(hand) = seen.iter().find(|p| p.name == crate::hands::HAND).cloned() else {
            return;
        };
        let held = seen.iter().find(|p| p.on.is_some()).cloned();
        let right = |n: &str| ["hand", "arm", "elbow", "wrist"].iter().any(|h| n.contains(h)) && !n.ends_with("_l");
        for p in &mut self.parts {
            let its = match &p.on {
                Some(on) if right(on) => held.as_ref().unwrap_or(&hand),
                None if right(&p.name) => &hand,
                _ => continue,
            };
            (p.at, p.rot, p.line, p.limb) = (its.at, its.rot, its.line, None);
        }
        for s in seen {
            match self.parts.iter_mut().find(|p| p.name == s.name) {
                Some(p) => *p = s,
                None => self.parts.push(s),
            }
        }
    }

    /// The part or carried thing called `name`; `far`: its far end is
    /// meant (the hand of an arm in one piece).
    fn find(&self, name: &str) -> Option<(&PartSpot, bool)> {
        let exact = self.parts.iter().find(|p| p.name == name);
        if let Some(p) = exact {
            return Some((p, false));
        }
        let held = || self.parts.iter().filter(|p| p.on.is_some());
        if let Some(p) = held().find(|p| p.name.contains(name)) {
            return Some((p, false));
        }
        if ["sword", "blade", "weapon", "held"].contains(&name) {
            let right = held().find(|p| p.on.as_deref().is_some_and(|o| o.ends_with("_r")));
            return right.or_else(|| held().next()).map(|p| (p, false));
        }
        let (limb, side) = match (name.strip_suffix("_l"), name.strip_suffix("_r")) {
            (Some(n), _) => (n, "_l"),
            (_, Some(n)) => (n, "_r"),
            _ => (name, ""),
        };
        let others: &[&str] = match limb {
            "hand" | "fist" | "wrist" => &["hand", "wrist", "forearm", "elbow", "lowerarm", "arm"],
            "foot" | "ankle" => &["foot", "ankle", "shin", "knee", "lowerleg", "leg"],
            "elbow" => &["forearm", "lowerarm", "arm"],
            "knee" => &["shin", "lowerleg", "leg"],
            "chest" | "torso" | "spine" | "neck" => &["chest", "torso", "spine", "body"],
            "hips" | "belly" | "waist" => &["hips", "pelvis", "torso", "spine", "body"],
            _ => &[],
        };
        others.iter().find_map(|n| {
            let p = self.parts.iter().find(|p| p.name == format!("{n}{side}"))?;
            Some((p, matches!(limb, "hand" | "fist" | "wrist" | "foot" | "ankle") && *n != limb))
        })
    }

    /// The names effects can hang on.
    pub fn names(&self) -> Vec<&str> {
        self.parts.iter().map(|p| p.name.as_str()).collect()
    }

    /// Whether `name` can be found on it.
    pub fn has(&self, name: &str) -> bool {
        name == "body" || self.find(name).is_some()
    }

    /// How far a point `by` (forward, up, right) of a part is from it.
    fn shift(&self, name: &str, by: DVec3) -> Option<DVec3> {
        let rot = match name {
            "body" => DQuat::from_rotation_y(-self.yaw.to_radians()),
            n => self.find(n)?.0.rot,
        };
        Some(rot * by * self.scale)
    }

    fn spot(&self, name: &str, line: Option<[[f64; 3]; 2]>) -> Option<Spot> {
        let size = (self.height as f32, self.breadth as f32);
        if name == "body" {
            return Some(Spot {
                dir: facing(self.yaw).as_vec3(),
                front: facing(self.yaw).as_vec3(),
                height: size.0,
                breadth: size.1,
                ..Spot::at(self.stands)
            });
        }
        let (p, far) = self.find(name)?;
        // A movement says which line of the part strikes, from its joint.
        let given = line.map(|l| l.map(|e| p.line[0] + p.rot * (DVec3::from_array(e) * self.scale)));
        let ends = given.unwrap_or(p.line);
        let along = (ends[1] - ends[0]).normalize_or(p.rot * DVec3::Y);
        let pos = match given {
            // Fists, feet and blades strike with their far end, elbows and
            // knees with the joint, a trunk with its middle.
            Some(e) => {
                let begins = |list: &[&str]| list.iter().any(|n| p.name.starts_with(n));
                let joint = line.is_some_and(|l| DVec3::from_array(l[0]).length() < 1e-3);
                if joint && begins(&["elbow", "knee", "forearm", "shin", "lower"]) {
                    e[0]
                } else if joint && begins(&["torso", "chest", "spine", "body", "hips", "head", "neck"]) {
                    (e[0] + e[1]) * 0.5
                } else {
                    e[1]
                }
            }
            None if far => ends[1],
            None => p.at,
        };
        // A face looks ahead of its bone, a hand along it.
        let looks = p.on.is_none() && LOOKS.iter().any(|n| p.name.starts_with(n));
        let front = if looks { p.rot * DVec3::X } else { along };
        Some(Spot {
            pos,
            front: front.as_vec3(),
            dir: along.as_vec3(),
            up: (p.rot * DVec3::Y).as_vec3(),
            line: Some(ends),
            height: size.0,
            breadth: size.1,
        })
    }
}

/// What somebody sees of themselves in first person.
#[derive(Clone, Copy)]
pub enum Eyes<'a> {
    /// Their hand: where it and what it holds are seen at a moment, as
    /// [`crate::hands::spots`] says; nothing when no hand is drawn.
    Hand(&'a dyn Fn(f64) -> Vec<PartSpot>),
    /// Their own body ([`voxel_anim::own`]).
    Body,
}

/// Where one body was lately, oldest first.
#[derive(Clone, Debug, Default)]
struct Past(VecDeque<(f64, Body)>);

impl Past {
    fn put(&mut self, t: f64, body: Body) {
        // The clock went back (a new game), or it was out of sight for a
        // while: what was known is no use.
        if self.0.back().is_some_and(|(l, _)| t < *l - 0.5 || t > *l + 1.0) {
            self.0.clear();
        }
        while self.0.back().is_some_and(|(l, _)| *l >= t) {
            self.0.pop_back();
        }
        self.0.push_back((t, body));
        while self.0.len() > 2 && self.0[1].0 < t - LOOK_BACK - 0.1 {
            self.0.pop_front();
        }
    }

    /// The bodies before and after `t`, and how far it is between them.
    /// Before the first known moment there is nothing; after the last one
    /// it stays where it was (it died, it left).
    fn around(&self, t: f64) -> Option<(&Body, Option<(&Body, f64)>)> {
        let n = self.0.partition_point(|(at, _)| *at <= t);
        if n == 0 {
            // One frame's slack for an effect that starts with the body.
            let (at, b) = self.0.front()?;
            return (at - t < 0.05).then_some((b, None));
        }
        let (ta, a) = &self.0[n - 1];
        Some((a, self.0.get(n).map(|(tb, b)| (b, ((t - ta) / (tb - ta)).clamp(0.0, 1.0)))))
    }

    fn spot(&self, name: &str, line: Option<[[f64; 3]; 2]>, t: f64) -> Option<Spot> {
        let (a, next) = self.around(t)?;
        let a = a.spot(name, line)?;
        let Some((b, w)) = next.and_then(|(b, w)| Some((b.spot(name, line)?, w))) else {
            return Some(a);
        };
        let turn = |p: Vec3, q: Vec3| p.lerp(q, w as f32).normalize_or(q);
        Some(Spot {
            pos: a.pos.lerp(b.pos, w),
            dir: turn(a.dir, b.dir),
            up: turn(a.up, b.up),
            front: turn(a.front, b.front),
            line: a.line.zip(b.line).map(|(p, q)| [p[0].lerp(q[0], w), p[1].lerp(q[1], w)]),
            ..b
        })
    }

    fn shift(&self, name: &str, by: [f64; 3], t: f64) -> Option<DVec3> {
        let by = DVec3::from_array(by);
        let (a, next) = self.around(t)?;
        let s = a.shift(name, by)?;
        Some(next.and_then(|(b, w)| Some(s.lerp(b.shift(name, by)?, w))).unwrap_or(s))
    }

    /// Everything it carries as sticks.
    fn carried(&self, t: f64) -> impl Iterator<Item = Limb> {
        let held = self.around(t).into_iter().flat_map(|(a, _)| &a.parts).filter(|p| p.on.is_some());
        held.filter_map(move |p| {
            Some(Limb {
                ends: self.spot(&p.name, None, t)?.line?,
                radius: 0.03,
            })
        })
    }

    /// The way a part flies as it strikes at `t` (none: it hardly moves).
    fn swing(&self, name: &str, line: Option<[[f64; 3]; 2]>, t: f64) -> Option<Vec3> {
        const BEFORE: f64 = 0.05;
        let way = self.spot(name, line, t)?.pos - self.spot(name, line, t - BEFORE)?.pos;
        (way.length() > 1.5 * BEFORE).then(|| way.normalize().as_vec3())
    }

    fn limbs(&self, t: f64) -> Vec<Limb> {
        let Some((a, next)) = self.around(t) else { return Vec::new() };
        let next = next.filter(|(b, _)| b.parts.len() == a.parts.len());
        let list = a.parts.iter().enumerate().filter_map(|(i, p)| {
            let l = p.limb?;
            let Some((m, w)) = next.and_then(|(b, w)| Some((b.parts[i].limb?, w))) else {
                return Some(l);
            };
            Some(Limb {
                ends: [0, 1].map(|k| l.ends[k].lerp(m.ends[k], w)),
                radius: m.radius,
            })
        });
        let mut out: Vec<Limb> = list.collect();
        if out.is_empty() {
            // A thing without parts: one stick through its box.
            let r = (a.breadth * 0.5).min(a.height * 0.5);
            let feet = next.map_or(a.feet, |(b, w)| a.stands.lerp(b.stands, w));
            if r > 0.0 {
                out.push(Limb {
                    ends: [r, a.height - r].map(|y| feet + DVec3::Y * y),
                    radius: r as f32,
                });
            }
        }
        out
    }
}

struct Running {
    cue: Cue,
    flare: Arc<Flare>,
    play: Play,
    /// Its own clock in slow motion (see [`Flares::slow`]).
    warp: Warp,
    /// `here` moves with the part; else it stays where it began.
    live: bool,
    here: Option<Spot>,
    line: Option<[[f64; 3]; 2]>,
    /// Height of what is under the place it started at.
    floor: Option<f64>,
    /// The stretch of a movement that keeps it going: its event's name and
    /// part.
    held: Option<(String, Option<String>)>,
    /// A blow that does not say with what: it lands before the chest, not
    /// at the feet.
    blow: bool,
    /// A moment of one part: it faces the way that part flies, not the way
    /// its bone points.
    strike: bool,
}

/// An effect's own clock while time runs slower or faster for it
/// (`game.time_scale`): pieces of (clock time a piece begins, the
/// effect's time then, seconds of effect per second of clock). Before
/// the first piece both are the same.
#[derive(Clone, Debug, Default, PartialEq)]
struct Warp(Vec<(f64, f64, f64)>);

/// Pieces a warp keeps: older ones go (a fade adds one every picture
/// that is far enough from the one before).
const WARP_PIECES: usize = 24;

impl Warp {
    /// The effect's time at clock time `t`.
    fn eff(&self, t: f64) -> f64 {
        match self.0.iter().rev().find(|p| t >= p.0) {
            Some(&(t0, e0, k)) => e0 + (t - t0) * k,
            None => match self.0.first() {
                Some(&(t0, e0, _)) => e0 - (t0 - t),
                None => t,
            },
        }
    }

    /// The clock time the effect showed effect time `e` at (the first,
    /// where it stood still).
    fn real(&self, e: f64) -> f64 {
        match self.0.iter().rev().find(|p| e >= p.1) {
            Some(&(t0, e0, k)) if k > 0.0 => t0 + (e - e0) / k,
            Some(&(t0, ..)) => t0,
            None => match self.0.first() {
                Some(&(t0, e0, _)) => t0 - (e0 - e),
                None => e,
            },
        }
    }

    fn pace(&self) -> f64 {
        self.0.last().map_or(1.0, |p| p.2)
    }

    /// Go on at `pace` from clock time `t`.
    fn set(&mut self, t: f64, pace: f64) {
        if pace == self.pace() {
            return;
        }
        let e = self.eff(t);
        match self.0.last_mut() {
            // A fade changes it every picture: pieces this short merge.
            Some(last) if t - last.0 < 0.05 && t >= last.0 => *last = (t, e, pace),
            _ => self.0.push((t, e, pace)),
        }
        if self.0.len() > WARP_PIECES {
            self.0.remove(0);
        }
    }
}

/// A set on an entity, with its colours worked out.
struct Worn {
    on: SetOn,
    set: Arc<Set>,
}

/// Finds effects and sets by name (a `Session`, a film's folder).
pub trait Shelf {
    fn flare(&self, name: &str) -> Result<Arc<Flare>, String>;
    fn set(&self, name: &str) -> Result<Arc<Set>, String>;
    /// Height of the ground under a place (none: not known).
    fn floor(&self, _at: DVec3) -> Option<f64> {
        None
    }
}

/// How far down [`Shelf::floor`] looks, metres.
const DEEP: f64 = 60.0;

impl Shelf for crate::Session {
    fn flare(&self, name: &str) -> Result<Arc<Flare>, String> {
        self.flare(name).map_err(|e| e.message)
    }
    fn set(&self, name: &str) -> Result<Arc<Set>, String> {
        self.flare_set(name).map_err(|e| e.message)
    }
    fn floor(&self, at: DVec3) -> Option<f64> {
        // From a little higher: feet may stand a hair inside the ground.
        let hit = self.raycast((at + DVec3::Y * 0.3).to_array(), [0.0, -1.0, 0.0], DEEP, &crate::Cancel::default());
        hit.ok()?.map(|h| h.point[1])
    }
}

/// Who is still in the picture while a backdrop stands in the world's place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alone(Vec<u32>);

impl Alone {
    /// `figure`: it has a rig. With nobody named, all figures stay.
    pub fn keeps(&self, entity: u32, figure: bool) -> bool {
        if self.0.is_empty() { figure } else { self.0.contains(&entity) }
    }
}

/// Those an effect is about; empty: it names nobody.
fn about(cue: &Cue) -> impl Iterator<Item = u32> + '_ {
    let foe = match cue.target {
        Some(Target::Entity(e)) => Some(e),
        _ => None,
    };
    cue.entity.into_iter().chain(foe).chain(cue.with.iter().copied())
}

/// Every running effect of one viewer.
#[derive(Default)]
pub struct Flares {
    running: Vec<Running>,
    worn: Vec<Worn>,
    past: HashMap<u32, Past>,
    /// Bodies as their own players see them in first person, where that is
    /// not how others do.
    inside: HashMap<u32, Past>,
    /// Counts effects this viewer started from sets.
    own: u32,
    /// What went wrong since [`Flares::take_problems`].
    problems: Vec<String>,
    /// The last view it was seen from.
    seen: Option<View>,
}

/// Effects started from sets have ids above this.
const OWN: u32 = 0x8000_0000;

/// "#rrggbb" as linear light.
pub fn colour(s: &str) -> Option<[f32; 3]> {
    let h = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let mut out = [0.0; 3];
    for (i, c) in out.iter_mut().enumerate() {
        let v = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()? as f32 / 255.0;
        *c = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    }
    Some(out)
}

fn colours(c: &BTreeMap<String, String>) -> Vec<(String, [f32; 3])> {
    c.iter().filter_map(|(n, v)| Some((n.clone(), colour(v)?))).collect()
}

fn seed(id: u32, name: &str, start: f64) -> u32 {
    let ms = (start * 1000.0).round() as i64;
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes().chain(id.to_le_bytes()).chain(ms.to_le_bytes()) {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    h
}

impl Flares {
    /// Starts an effect the server told of. One that is already running is
    /// left alone (the server says all of them again to who joins).
    pub fn start(&mut self, shelf: &impl Shelf, cue: Cue) {
        let (start, stop) = (secs(cue.start), cue.stop.map(secs));
        self.start_at(shelf, cue, start, stop);
    }

    /// [`Flares::start`] at a time between two ticks (films).
    pub fn start_at(&mut self, shelf: &impl Shelf, cue: Cue, start: f64, stop: Option<f64>) {
        if self.running.iter().any(|r| r.cue.id == cue.id) {
            return;
        }
        let play = Play {
            start,
            stop,
            seed: seed(cue.id, &cue.name, start),
            scale: cue.scale.unwrap_or(1.0) as f32,
            colors: colours(&cue.colors),
        };
        self.run(shelf, cue, play, None);
    }

    /// `by`: the moment that starts it, when one does.
    fn run(&mut self, shelf: &impl Shelf, cue: Cue, mut play: Play, by: Option<&Moment>) {
        let flare = match shelf.flare(&cue.name) {
            Ok(f) => f,
            Err(e) => return self.problem(e),
        };
        // On a part it goes along, and so do loops on a whole body. What a
        // moment starts stays where it happened; a stretch goes along.
        let live = match by {
            Some(m) => m.until.is_some(),
            None => cue.part.is_some() || (flare.loops && cue.entity.is_some()),
        };
        let lands = flare.lines.iter().any(|l| l.lands || l.on == "ground");
        let floor = if lands { shelf.floor(DVec3::from_array(cue.pos)) } else { None };
        // A loop started by a moment has nothing that would end it.
        if cue.id >= OWN && play.stop.is_none() {
            play.stop = flare.loops.then_some(play.start + flare.seconds);
        }
        if self.running.len() >= MAX_RUNNING {
            let i = self.running.iter().position(|r| r.flare.length().is_some()).unwrap_or(0);
            self.running.remove(i);
        }
        self.running.push(Running {
            cue,
            flare,
            play,
            warp: Warp::default(),
            live,
            here: None,
            line: by.and_then(|m| m.line),
            floor,
            blow: by.is_some_and(|m| m.part.is_none() && ["hit", "clash", "block"].iter().any(|w| m.name.contains(w))),
            strike: by.is_some_and(|m| m.part.is_some() && m.until.is_none()),
            held: by.filter(|m| m.until.is_some()).map(|m| (m.name.clone(), m.part.clone())),
        });
    }

    fn problem(&mut self, e: String) {
        if !self.problems.contains(&e) && self.problems.len() < 32 {
            log::warn!("flare: {e}");
            self.problems.push(e);
        }
    }

    /// What went wrong (an effect that is not there), each once.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// Stops an effect; a looping one fades out.
    pub fn stop(&mut self, s: Stop) {
        for r in self.running.iter_mut().filter(|r| r.cue.id == s.id) {
            let at = r.warp.eff(secs(s.tick));
            r.play.stop = Some(r.play.stop.map_or(at, |t| t.min(at)));
        }
    }

    /// The sets entities have now, all of them. Effects of a set that was
    /// taken off end at `now`.
    pub fn sets(&mut self, shelf: &impl Shelf, list: &[SetOn], now: f64) {
        let gone: Vec<u32> = self
            .worn
            .iter()
            .map(|w| w.on.entity)
            .filter(|e| !list.iter().any(|l| l.entity == *e))
            .collect();
        for r in self.running.iter_mut().filter(|r| r.cue.id >= OWN) {
            if r.cue.entity.is_some_and(|e| gone.contains(&e)) {
                let now = r.warp.eff(now);
                r.play.stop = Some(r.play.stop.map_or(now, |t| t.min(now)));
            }
        }
        let mut worn = Vec::with_capacity(list.len());
        for on in list {
            if let Some(i) = self.worn.iter().position(|w| w.on == *on) {
                worn.push(self.worn.swap_remove(i));
                continue;
            }
            match shelf.set(&on.set) {
                Ok(set) => worn.push(Worn { on: on.clone(), set }),
                Err(e) => self.problem(e),
            }
        }
        self.worn = worn;
    }

    /// A moment of an entity's movement passed: its set's effects start.
    /// Returns them.
    pub fn moment(&mut self, shelf: &impl Shelf, entity: u32, m: &Moment) -> Vec<Cue> {
        let Some(w) = self.worn.iter().find(|w| w.on.entity == entity) else {
            return Vec::new();
        };
        let mut colors: BTreeMap<String, [f32; 3]> = w.set.colors.clone();
        colors.extend(colours(&w.on.colors));
        let colors: Vec<_> = colors.into_iter().collect();
        let names = w.set.on.get(&m.name).cloned().unwrap_or_default();
        let mut out = Vec::new();
        for name in names {
            self.own = (self.own + 1) % OWN;
            let cue = Cue {
                id: OWN + self.own,
                start: (m.t.max(0.0) / voxel_sim::DT).round() as u64,
                pos: self
                    .past
                    .get(&entity)
                    .and_then(|p| p.0.back())
                    .map_or([0.0; 3], |(_, b)| b.stands.to_array()),
                entity: Some(entity),
                part: m.part.clone(),
                colors: w_colours(&self.worn, entity),
                name,
                ..Default::default()
            };
            let play = Play {
                start: m.t,
                stop: m.until,
                // The same for every viewer.
                seed: seed(entity, &cue.name, m.t),
                scale: 1.0,
                colors: colors.clone(),
            };
            self.run(shelf, cue.clone(), play, Some(m));
            out.push(cue);
        }
        out
    }

    /// Which stretches of its movement an entity is in at `now` (name and
    /// part of their events). What a stretch started ends with it, also
    /// when the movement breaks off, and lasts longer when it is held.
    pub fn lasting<'a>(&mut self, entity: u32, now: f64, list: impl Iterator<Item = &'a voxel_anim::ClipEvent> + Clone) {
        for r in self.running.iter_mut().filter(|r| r.cue.entity == Some(entity)) {
            let now = r.warp.eff(now);
            let (Some((name, part)), Some(stop)) = (&r.held, &mut r.play.stop) else {
                continue;
            };
            let on = list.clone().any(|e| e.name == *name && e.part == *part);
            let broken = !on && *stop > now;
            // Once it has ended it does not begin again: that is another one.
            let longer = on && *stop < now && now - *stop < 0.2;
            if broken || longer {
                *stop = now;
            }
        }
    }

    /// Whether anything needs to know where this entity is.
    pub fn wants(&self, entity: u32) -> bool {
        self.running.iter().any(|r| r.flare.sees_bodies())
            || self.worn.iter().any(|w| w.on.entity == entity)
            || self
                .running
                .iter()
                .any(|r| about(&r.cue).any(|e| e == entity) || (r.flare.has_backdrop() && about(&r.cue).next().is_none()))
    }

    /// Slow motion (`game.time_scale`): from clock time `now` each running
    /// effect goes on at the pace `pace` gives it (1: as made, 0: it
    /// stands still). Call it before drawing, every picture while time
    /// is slowed, and once more when it is over.
    pub fn slow(&mut self, now: f64, pace: impl Fn(&Cue) -> f64) {
        for r in &mut self.running {
            let k = pace(&r.cue).max(0.0);
            r.warp.set(now, k);
        }
    }

    /// Whether anything runs or could start: else there is nothing to do.
    pub fn idle(&self) -> bool {
        self.running.is_empty() && self.worn.is_empty()
    }

    /// Whether the entity has a set of effects.
    pub fn dressed(&self, entity: u32) -> bool {
        self.worn.iter().any(|w| w.on.entity == entity)
    }

    /// Where an entity is at `t`. Call it every frame for those
    /// [`Flares::wants`] says; one that is gone stays where it was last, and
    /// loops on it no longer show.
    pub fn track(&mut self, entity: u32, t: f64, body: Body) {
        self.past.entry(entity).or_default().put(t, body);
    }

    /// Where it is for its own player, who sees their own body
    /// ([`Eyes::Body`]), besides [`Flares::track`].
    pub fn track_inside(&mut self, entity: u32, t: f64, body: Body) {
        self.inside.entry(entity).or_default().put(t, body);
    }

    /// When an entity was last tracked, where its feet were and which way
    /// it faced.
    pub fn last(&self, entity: u32) -> Option<(f64, DVec3, f64)> {
        self.past.get(&entity)?.0.back().map(|(t, b)| (*t, b.feet, b.yaw))
    }

    /// Where an entity was when it was last tracked.
    pub fn body(&self, entity: u32) -> Option<&Body> {
        self.past.get(&entity)?.0.back().map(|(_, b)| b)
    }

    /// Effects showing now.
    pub fn running(&self) -> impl Iterator<Item = &Cue> {
        self.running.iter().map(|r| &r.cue)
    }

    /// The camera an effect is seen from.
    pub fn view(c: &CameraPose, aspect: f32) -> View {
        let f = crate::render::forward(c);
        let r = f.cross(DVec3::Y).normalize_or(DVec3::Z);
        View {
            eye: DVec3::from_array(c.position),
            forward: f.as_vec3(),
            right: r.as_vec3(),
            up: r.cross(f).as_vec3(),
            hfov: c.fov_deg.to_radians(),
            aspect,
        }
    }

    /// Everything the running effects show at `now`; those that ended are
    /// forgotten.
    pub fn frame(&mut self, now: f64, view: &View) -> Frame {
        let out = self.look(now, view);
        self.tidy(now);
        out
    }

    /// Forgets what has ended by `now`.
    pub fn tidy(&mut self, now: f64) {
        self.running.retain(|r| !r.play.done(&r.flare, r.warp.eff(now)));
        let keep: Vec<u32> = self.past.keys().copied().filter(|e| !self.wants(*e)).collect();
        for e in keep {
            self.past.remove(&e);
            self.inside.remove(&e);
        }
    }

    /// Notes where the effects running at `now` began. Drawing does it too;
    /// who draws seldom calls it often, before the start is forgotten.
    pub fn settle(&mut self, now: f64) {
        for r in &mut self.running {
            if r.here.is_none() && r.warp.eff(now) >= r.play.start {
                let mut here = began(&r.cue, &self.past, r.line, r.warp.real(r.play.start));
                if r.blow {
                    let h = here.height as f64;
                    here.pos += DVec3::Y * h * 0.68 + here.dir.as_dvec3() * h * 0.4;
                }
                if r.strike
                    && let Some(p) = r.cue.entity.and_then(|e| self.past.get(&e))
                {
                    let t = r.warp.real(r.play.start);
                    let part = r.cue.part.as_deref().unwrap_or("body");
                    let way = p.swing(part, r.line, t).or_else(|| Some(p.spot("body", None, t)?.dir));
                    here.dir = way.unwrap_or(here.dir);
                    upright(&mut here);
                }
                r.here = Some(here);
            }
        }
    }

    /// A loop on an entity that is not in view (far away, hidden): it shows
    /// again when the entity does. One that was stopped fades where it was.
    fn away(&self, r: &Running, now: f64) -> bool {
        let Some(e) = r.cue.entity else { return false };
        let last = self.past.get(&e).and_then(|p| p.0.back()).map(|(t, _)| *t);
        r.flare.loops && r.play.stop.is_none_or(|s| s > r.warp.eff(now)) && last.is_none_or(|t| t < now - 0.3)
    }

    /// Notes where the viewer is, when nothing is drawn either.
    pub fn seen_from(&mut self, view: &View) {
        self.seen = Some(*view);
    }

    /// Whether a backdrop hides the world at `now`, and who stays: leave
    /// all others out of the picture. The renderer leaves out the world
    /// when the frame says so ([`voxel_flare::Painting::full`]).
    pub fn alone(&mut self, now: f64, sees: impl Fn(&Cue) -> bool) -> Option<Alone> {
        if !self.running.iter().any(|r| r.flare.has_backdrop()) {
            return None;
        }
        self.settle(now);
        let (mut out, mut nobody) = (None::<Vec<u32>>, false);
        for r in self.running.iter().filter(|r| r.flare.has_backdrop()) {
            if now < r.play.start || r.play.done(&r.flare, now) || !sees(&r.cue) || self.away(r, now) {
                continue;
            }
            let view = self.seen.unwrap_or(View {
                eye: DVec3::from_array(r.cue.pos),
                forward: Vec3::X,
                right: Vec3::Z,
                up: Vec3::Y,
                hfov: 1.2,
                aspect: 1.6,
            });
            let mut f = Frame::default();
            voxel_flare::play(&r.flare, &r.play, now, &view, &On { r, past: &self.past }, &mut f);
            if f.screen.backdrop.is_some_and(|b| b.full) {
                nobody |= about(&r.cue).next().is_none();
                out.get_or_insert_default().extend(about(&r.cue));
            }
        }
        out.map(|l| Alone(if nobody { Vec::new() } else { l }))
    }

    /// [`Flares::frame`] without forgetting anything: any moment of a film,
    /// any camera.
    pub fn look(&mut self, now: f64, view: &View) -> Frame {
        self.look_if(now, view, |_| true)
    }

    /// Only the effects `sees` lets through (one player's view).
    pub fn look_if(&mut self, now: f64, view: &View, sees: impl Fn(&Cue) -> bool) -> Frame {
        self.settle(now);
        self.seen = Some(*view);
        let mut out = Frame::default();
        for r in &self.running {
            let e = r.warp.eff(now);
            if e < r.play.start || r.play.done(&r.flare, e) || !sees(&r.cue) || self.away(r, now) {
                continue;
            }
            let stage = On { r, past: &self.past };
            voxel_flare::play(&r.flare, &r.play, e, view, &stage, &mut out);
        }
        out.finish();
        out
    }
}

impl Flares {
    /// [`Flares::look_if`] through the eyes of `entity`: its hands and what
    /// they carry are where the view shows them (see
    /// [`Body::first_person`]). `eyes`: what it sees of itself.
    pub fn look_through(&mut self, entity: u32, now: f64, view: &View, eyes: Eyes<'_>, sees: impl Fn(&Cue) -> bool) -> Frame {
        let own = self.inside.get(&entity).cloned();
        let Some(kept) = self.past.get(&entity).cloned() else {
            return self.look_if(now, view, sees);
        };
        if let Some(p) = self.past.get_mut(&entity) {
            match (eyes, own) {
                (Eyes::Body, own) => *p = own.unwrap_or_else(|| kept.clone()),
                (Eyes::Hand(seen), _) => {
                    for (t, b) in &mut p.0 {
                        b.first_person(view.eye, view.forward.as_dvec3(), view.right.as_dvec3());
                        b.seen_in_hand(seen(*t));
                    }
                }
            }
        }
        // Where its effects began is worked out anew for these eyes.
        let mine = |r: &&mut Running| r.cue.entity == Some(entity);
        let here: Vec<Option<Spot>> = self.running.iter_mut().filter(mine).map(|r| r.here.take()).collect();
        let out = self.look_if(now, view, sees);
        for (r, h) in self.running.iter_mut().filter(mine).zip(here) {
            r.here = h;
        }
        self.past.insert(entity, kept);
        out
    }
}

fn w_colours(worn: &[Worn], entity: u32) -> BTreeMap<String, String> {
    worn.iter()
        .find(|w| w.on.entity == entity)
        .map(|w| w.on.colors.clone())
        .unwrap_or_default()
}

/// Where an effect begins.
fn began(cue: &Cue, past: &HashMap<u32, Past>, line: Option<[[f64; 3]; 2]>, t: f64) -> Spot {
    let on = cue.entity.and_then(|e| {
        let p = past.get(&e)?;
        let name = cue.part.as_deref().unwrap_or("body");
        // Told a little late, or drawn first a little later: the earliest
        // place that is known.
        let t = p.0.front().map_or(t, |(first, _)| t.max(*first));
        let s = p.spot(name, line, t).or_else(|| p.spot("body", None, t));
        s.map(|s| set_off(s, cue, p, t))
    });
    let mut s = on.unwrap_or_else(|| Spot::at(DVec3::from_array(cue.pos)));
    turned(&mut s, cue);
    s
}

/// Off the middle of its part, as the cue says.
fn set_off(mut s: Spot, cue: &Cue, past: &Past, t: f64) -> Spot {
    if let Some(by) = cue.offset {
        s.pos += past.shift(cue.part.as_deref().unwrap_or("body"), by, t).unwrap_or_default();
    }
    s
}

fn turned(s: &mut Spot, cue: &Cue) {
    if cue.aims {
        s.dir = s.front;
        upright(s);
    }
    if let Some(d) = cue.dir.and_then(|d| DVec3::from_array(d).try_normalize()) {
        s.dir = d.as_vec3();
        upright(s);
    }
}

fn upright(s: &mut Spot) {
    if s.dir.dot(s.up).abs() > 0.95 {
        s.up = s.dir.any_orthonormal_vector();
    }
}

/// The places one effect may ask for.
struct On<'a> {
    r: &'a Running,
    past: &'a HashMap<u32, Past>,
}

impl Stage for On<'_> {
    fn spot(&self, name: &str, t: f64) -> Option<Spot> {
        // Bodies were seen by the clock; the effect asks in its own time.
        let t = self.r.warp.real(t);
        let cue = &self.r.cue;
        let past = cue.entity.and_then(|e| self.past.get(&e));
        match name {
            "here" => {
                if self.r.live
                    && let Some(mut s) = past.and_then(|p| p.spot(cue.part.as_deref().unwrap_or("body"), self.r.line, t))
                {
                    s = set_off(s, cue, past?, t);
                    turned(&mut s, cue);
                    return Some(s);
                }
                self.r.here
            }
            // An effect at a place has no body: it stands there itself.
            // So does one whose body was never seen.
            "body" => match past {
                Some(p) => p.spot("body", None, t),
                None => self.r.here,
            },
            "target" => match cue.target? {
                Target::Pos(p) => Some(Spot::at(DVec3::from_array(p))),
                // Its feet, as `body` is: beams go to the middle by themselves.
                Target::Entity(e) => {
                    let p = self.past.get(&e)?;
                    let part = cue.target_part.as_deref().and_then(|n| p.spot(n, None, t));
                    part.or_else(|| p.spot("body", None, t))
                }
            },
            // The floor under where it began; under a loop that goes along,
            // its feet.
            "ground" => {
                let feet = || past.and_then(|p| p.spot("body", None, t)).or(self.r.here);
                match self.r.floor.filter(|_| !(self.r.live && self.r.flare.loops)) {
                    Some(y) => {
                        let at = self.r.here.map_or(DVec3::from_array(cue.pos), |h| h.pos);
                        Some(Spot::at(DVec3::new(at.x, y, at.z)))
                    }
                    None => feet(),
                }
            }
            "ahead" => {
                let mut s = past.and_then(|p| p.spot("body", None, t)).or(self.r.here)?;
                if cue.aims
                    && let Some(look) = cue.part.as_deref().and_then(|n| past?.spot(n, None, t))
                {
                    s.front = look.front;
                }
                turned(&mut s, cue);
                Some(s)
            }
            n if n.starts_with("target.") => match cue.target? {
                Target::Entity(e) => self.past.get(&e)?.spot(&n["target.".len()..], None, t),
                Target::Pos(p) => Some(Spot::at(DVec3::from_array(p))),
            },
            // The part the movement named may have its own cutting line.
            n => past?.spot(n, self.r.line.filter(|_| cue.part.as_deref() == Some(n)), t),
        }
    }

    fn limbs(&self, name: &str, t: f64) -> Vec<Limb> {
        let t = self.r.warp.real(t);
        let who = match (name, self.r.cue.target) {
            ("target", Some(Target::Entity(e))) => Some(e),
            ("target", _) => None,
            _ => self.r.cue.entity,
        };
        who.and_then(|e| self.past.get(&e)).map(|p| p.limbs(t)).unwrap_or_default()
    }

    fn stay(&self, t: f64) -> Vec<Limb> {
        let who: Vec<u32> = about(&self.r.cue).collect();
        self.past
            .iter()
            .filter(|(e, p)| match who.is_empty() {
                // Nobody is named: every figure.
                true => p.0.back().is_some_and(|(_, b)| !b.parts.is_empty()),
                false => who.contains(e),
            })
            .flat_map(|(_, p)| p.limbs(t).into_iter().chain(p.carried(t)))
            .collect()
    }

    fn bodies(&self, t: f64) -> Vec<Limb> {
        let t = self.r.warp.real(t);
        self.past
            .values()
            .flat_map(|p| p.limbs(t).into_iter().chain(p.carried(t)))
            .collect()
    }
}

/// An effect's lamps as the world's.
pub fn lamps(f: &Frame) -> impl Iterator<Item = Lamp> + '_ {
    f.lamps.iter().map(|l| Lamp {
        at: l.pos,
        radius: l.radius,
        colour: l.color.map(|c| c * l.strength),
    })
}

/// Puts what effects show into a world to be drawn, their lamps with its
/// other lamps.
pub fn put(w: &mut crate::render::WorldRef, f: Frame) {
    if !f.lamps.is_empty() {
        Arc::make_mut(&mut w.lamps).extend(lamps(&f));
    }
    w.flares = Arc::new(f);
}

/// The screen's shake as a turn of the camera: (yaw, pitch, roll) in
/// radians to add.
pub fn shake(s: &Screen, hfov: f32, aspect: f32) -> [f32; 3] {
    // The picture is this many radians high near its middle.
    let high = 2.0 * (hfov * 0.5).tan() / aspect.max(0.01);
    [s.shake[0] * high, s.shake[1] * high, s.shake[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warp_slows_and_maps_back() {
        let mut w = Warp::default();
        assert_eq!(w.eff(3.0), 3.0);
        w.set(10.0, 0.25);
        assert_eq!(w.eff(9.0), 9.0);
        assert_eq!(w.eff(14.0), 11.0);
        assert_eq!(w.real(11.0), 14.0);
        w.set(14.0, 0.0);
        assert_eq!(w.eff(20.0), 11.0);
        w.set(20.0, 1.0);
        assert_eq!(w.eff(21.0), 12.0);
        assert_eq!(w.real(12.0), 21.0);
        assert_eq!(w.real(10.5), 12.0);
    }

    /// Effects by name: `loop*` goes round every second, others last one.
    struct Fake;
    impl Shelf for Fake {
        fn flare(&self, name: &str) -> Result<Arc<Flare>, String> {
            if name == "missing" {
                return Err("there is no effect 'missing'".into());
            }
            let round = if name.starts_with("loop") { "loop 1" } else { "" };
            let text = format!("flare {name}\n{round}\nat 0 star size=1 life=1\n");
            Ok(Arc::new(voxel_flare::parse_with(&text, &|_| None).unwrap()))
        }
        fn set(&self, name: &str) -> Result<Arc<Set>, String> {
            Ok(Arc::new(Set {
                name: name.into(),
                on: [("hit".to_string(), vec!["boom".to_string(), "loop_glow".into()])].into(),
                colors: [("main".to_string(), [1.0, 0.0, 0.0]), ("rim".to_string(), [0.0; 3])].into(),
                ..Default::default()
            }))
        }
    }

    fn cue(id: u32, name: &str) -> Cue {
        Cue {
            id,
            name: name.into(),
            start: 30,
            pos: [1.0, 2.0, 3.0],
            ..Default::default()
        }
    }

    fn view() -> View {
        let c = CameraPose {
            position: [0.0; 3],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            fov_deg: 70.0,
        };
        Flares::view(&c, 1.6)
    }

    fn body(x: f64) -> Body {
        let part = |name: &str, at: DVec3, on: Option<&str>| PartSpot {
            name: name.into(),
            at,
            rot: DQuat::IDENTITY,
            line: [at, at + DVec3::Y],
            on: on.map(str::to_string),
            limb: on.is_none().then_some(Limb {
                ends: [at, at - DVec3::Y * 0.5],
                radius: 0.05,
            }),
        };
        let mut b = Body::plain(DVec3::new(x, 0.0, 0.0), 90.0, 1.8, 0.5);
        b.parts = vec![
            part("arm_r", DVec3::new(x, 1.2, 0.4), None),
            part("iron_sword", DVec3::new(x, 1.0, 0.6), Some("arm_r")),
        ];
        b
    }

    #[test]
    fn a_loop_runs_until_it_is_stopped_and_a_short_one_ends() {
        let mut f = Flares::default();
        f.start(&Fake, cue(1, "loop_aura"));
        f.start(&Fake, cue(2, "boom"));
        f.start(&Fake, cue(1, "loop_aura"));
        assert_eq!(f.running().count(), 2, "said twice, started once");
        f.frame(2.5, &view());
        assert_eq!(f.running().map(|c| c.id).collect::<Vec<_>>(), [1]);
        f.stop(Stop { id: 1, tick: 90 });
        f.frame(3.9, &view());
        assert_eq!(f.running().count(), 1, "it fades out");
        f.frame(4.1, &view());
        assert!(f.idle());
        f.start(&Fake, cue(3, "missing"));
        f.start(&Fake, cue(4, "missing"));
        assert_eq!(f.take_problems().len(), 1);
    }

    #[test]
    fn places_now_and_a_moment_ago() {
        let mut f = Flares::default();
        let on = Cue {
            entity: Some(7),
            target: Some(Target::Entity(8)),
            ..cue(1, "loop_aura")
        };
        f.start(&Fake, on);
        assert!(f.wants(7) && f.wants(8) && !f.wants(9));
        for i in 0..=60 {
            let t = 1.0 + i as f64 / 60.0;
            f.track(7, t, body(t));
            f.track(8, t, body(10.0));
        }
        f.look(2.0, &view());
        let s = On {
            r: &f.running[0],
            past: &f.past,
        };
        assert!((s.spot("body", 1.505).unwrap().pos.x - 1.505).abs() < 1e-6);
        assert!(
            (s.spot("here", 1.9).unwrap().pos.x - 1.9).abs() < 1e-6,
            "a loop on a whole body goes along"
        );
        assert_eq!(s.spot("target", 2.0).unwrap().pos, DVec3::new(10.0, 0.0, 0.0), "its feet");
        let blade = s.spot("sword", 2.0).unwrap();
        assert_eq!(blade.line.unwrap()[1].y, 2.0);
        // An arm in one piece ends in the hand.
        assert_eq!(s.spot("hand_r", 2.0).unwrap().pos.y, 2.2);
        assert_eq!(s.spot("body", 0.5), None);
        assert!(s.spot("tail", 2.0).is_none());
        assert!(
            (s.spot("body", 9.0).unwrap().pos.x - 2.0).abs() < 1e-6,
            "it stays where it was last"
        );
        assert!(!f.away(&f.running[0], 2.1));
        assert!(f.away(&f.running[0], 2.5), "a loop on what is out of view does not show");
        f.stop(Stop { id: 1, tick: 75 });
        assert!(!f.away(&f.running[0], 2.5), "a stopped one fades where it was");
    }

    #[test]
    fn a_part_carries_its_effect() {
        let mut f = Flares::default();
        f.start(
            &Fake,
            Cue {
                entity: Some(7),
                part: Some("arm_r".into()),
                dir: Some([0.0, 0.0, 2.0]),
                ..cue(1, "loop_fire")
            },
        );
        f.track(7, 1.0, body(0.0));
        f.track(7, 2.0, body(4.0));
        f.look(2.0, &view());
        let s = On {
            r: &f.running[0],
            past: &f.past,
        };
        let h = s.spot("here", 1.5).unwrap();
        assert_eq!((h.pos.x, h.dir), (2.0, Vec3::Z));
    }

    #[test]
    fn a_beam_ties_a_part_to_another_bodys_part() {
        let mut f = Flares::default();
        f.start(
            &Fake,
            Cue {
                entity: Some(7),
                part: Some("arm_r".into()),
                offset: Some([0.5, 0.0, 0.0]),
                target: Some(Target::Entity(8)),
                target_part: Some("iron_sword".into()),
                aims: true,
                ..cue(1, "loop_beam")
            },
        );
        // Both move, and the part turns while the body does not.
        for i in 0..=30 {
            let t = 1.0 + i as f64 / 30.0;
            let mut b = body(t);
            b.parts[0].rot = DQuat::from_rotation_y((t - 1.0) * std::f64::consts::FRAC_PI_2);
            f.track(7, t, b);
            f.track(8, t, body(10.0 - t));
        }
        f.look(2.0, &view());
        let s = On {
            r: &f.running[0],
            past: &f.past,
        };
        for t in [1.5, 2.0] {
            let bare = f.past[&7].spot("arm_r", None, t).unwrap();
            let here = s.spot("here", t).unwrap();
            let turn = DQuat::from_rotation_y((t - 1.0) * std::f64::consts::FRAC_PI_2);
            assert!(
                (here.pos - bare.pos - turn * DVec3::X * 0.5).length() < 1e-3,
                "{t} {here:?} {bare:?}"
            );
            assert_eq!(here.dir, bare.front);
            let there = s.spot("target", t).unwrap();
            assert_eq!(Some(there), f.past[&8].spot("iron_sword", None, t));
            assert_eq!(s.spot("target.iron_sword", t), Some(there));
            assert!((there.pos.x - (10.0 - t)).abs() < 1e-6);
        }
    }

    #[test]
    fn a_backdrop_leaves_those_it_is_about() {
        struct Painted;
        impl Shelf for Painted {
            fn flare(&self, _: &str) -> Result<Arc<Flare>, String> {
                let text = "flare b\nat 0.5 backdrop life=1";
                Ok(Arc::new(voxel_flare::parse_with(text, &|_| None).unwrap()))
            }
            fn set(&self, n: &str) -> Result<Arc<Set>, String> {
                Err(n.into())
            }
        }
        let mut f = Flares::default();
        let two = Cue {
            entity: Some(7),
            target: Some(Target::Entity(8)),
            with: vec![9],
            ..cue(1, "b")
        };
        f.start(&Painted, two);
        for e in 7..=10 {
            f.track(e, 1.0, body(5.0));
        }
        f.seen_from(&view());
        assert!(f.alone(1.2, |_| true).is_none(), "not yet");
        let a = f.alone(1.7, |_| true).expect("it covers everything");
        assert!([7, 8, 9].iter().all(|e| a.keeps(*e, false)) && !a.keeps(10, true));
        assert!(f.alone(1.7, |_| false).is_none(), "somebody else's");
        assert!(f.alone(2.7, |_| true).is_none(), "over");
        // Nobody named: every figure stays, no furniture.
        let mut f = Flares::default();
        f.start(&Painted, cue(1, "b"));
        f.seen_from(&view());
        let a = f.alone(1.7, |_| true).unwrap();
        assert!(a.keeps(3, true) && !a.keeps(3, false));
    }

    #[test]
    fn a_set_answers_the_moments_of_a_movement() {
        let mut f = Flares::default();
        let on = SetOn {
            entity: 7,
            set: "ninja".into(),
            colors: [("main".to_string(), "#0000ff".to_string())].into(),
        };
        f.sets(&Fake, std::slice::from_ref(&on), 0.0);
        assert!(f.wants(7));
        f.track(7, 1.0, body(0.0));
        let hit = Moment {
            name: "hit".into(),
            t: 1.0,
            ..Default::default()
        };
        assert!(f.moment(&Fake, 9, &hit).is_empty());
        let step = Moment {
            name: "step".into(),
            ..hit.clone()
        };
        assert!(f.moment(&Fake, 7, &step).is_empty());
        assert_eq!(f.moment(&Fake, 7, &hit).len(), 2);
        assert_eq!(f.running[0].play.colors[0], ("main".to_string(), [0.0, 0.0, 1.0]));
        assert_eq!(f.running[0].play.colors[1].0, "rim");
        // A loop started by a moment ends by itself, a stretch at its end.
        assert_eq!(f.running[1].play.stop, Some(2.0));
        let held = Moment {
            until: Some(5.0),
            part: Some("sword".into()),
            line: Some([[0.0; 3], [0.0, 0.7, 0.0]]),
            ..hit
        };
        f.moment(&Fake, 7, &held);
        assert!(f.running[3].live && f.running[3].play.stop == Some(5.0));
        f.look(1.0, &view());
        let s = On {
            r: &f.running[3],
            past: &f.past,
        };
        assert_eq!(s.spot("sword", 1.0).unwrap().line.unwrap()[1].y, 1.7);
        f.sets(&Fake, &[], 1.5);
        assert!(f.running.iter().all(|r| r.play.stop.is_none_or(|s| s <= 1.5)));
    }

    #[test]
    fn clip_moments_go_round() {
        let e = |t, n: &str| voxel_anim::ClipEvent::new(t, n);
        let mut c = Clip {
            length: 1.0,
            looping: true,
            tracks: Default::default(),
            events: vec![e(0.25, "step"), e(0.75, "step")],
            speed: None,
        };
        let at = |t: f64| 10.0 + t;
        let got: Vec<f64> = moments(&c, 1.7, 2.3, at).iter().map(|m| m.t).collect();
        assert_eq!(got, [11.75, 12.25]);
        c.looping = false;
        assert!(moments(&c, 1.7, 2.3, at).is_empty());
        assert_eq!(moments(&c, 0.2, 0.8, at).len(), 2);
    }

    #[test]
    fn own_hands_come_into_view() {
        let mut b = body(0.0);
        b.yaw = 0.0;
        b.parts[0].at = DVec3::new(0.0, 0.81, 0.25);
        b.first_person(DVec3::Y * 1.6, DVec3::X, DVec3::Z);
        assert!((b.parts[0].at - DVec3::new(0.45, 1.25, 0.35)).length() < 1e-6, "{}", b.parts[0].at);
        assert_eq!(colour("#ffffff"), Some([1.0; 3]));
        assert_eq!(colour("red"), None);
    }

    #[test]
    fn limbs_move_with_the_body_and_things_without_parts_have_one() {
        let mut f = Flares::default();
        let on = Cue {
            entity: Some(7),
            target: Some(Target::Entity(8)),
            ..cue(1, "loop_aura")
        };
        f.start(&Fake, on);
        f.track(7, 1.0, body(0.0));
        f.track(7, 2.0, body(4.0));
        f.track(8, 1.0, Body::plain(DVec3::X * 9.0, 0.0, 2.0, 1.0));
        f.track(8, 2.0, Body::plain(DVec3::X * 9.0, 0.0, 2.0, 1.0));
        f.look(2.0, &view());
        let s = On {
            r: &f.running[0],
            past: &f.past,
        };
        let mine = s.limbs("body", 1.5);
        assert_eq!(mine.len(), 1, "the arm, not the sword it carries");
        assert_eq!(mine[0].ends[0], DVec3::new(2.0, 1.2, 0.4));
        let its = s.limbs("target", 2.0);
        assert_eq!(
            (its.len(), its[0].ends[0], its[0].ends[1]),
            (1, DVec3::new(9.0, 0.5, 0.0), DVec3::new(9.0, 1.5, 0.0))
        );
        // Its feet are the ground of a loop that goes along.
        assert_eq!(s.spot("ground", 1.5).unwrap().pos, DVec3::X * 2.0);
    }

    #[test]
    fn a_stretch_ends_with_the_movement_that_holds_it() {
        let mut f = Flares::default();
        f.sets(
            &Fake,
            &[SetOn {
                entity: 7,
                set: "ninja".into(),
                colors: BTreeMap::new(),
            }],
            0.0,
        );
        f.track(7, 1.0, body(0.0));
        let mut e = voxel_anim::ClipEvent::new(0.2, "hit");
        (e.until, e.part) = (Some(0.8), Some("sword".into()));
        // A clip at half speed: the stretch takes twice as long.
        let m = Moment::from(&voxel_anim::Passed {
            at: 1.0,
            speed: 0.5,
            event: e.clone(),
        });
        assert!((m.until.unwrap() - 2.2).abs() < 1e-9);
        f.moment(&Fake, 7, &m);
        let stop = |f: &Flares| f.running[1].play.stop.unwrap();
        f.lasting(7, 1.5, std::iter::once(&e));
        assert!((stop(&f) - 2.2).abs() < 1e-9);
        // Held at its end it goes on; broken off it stops at once.
        f.lasting(7, 2.3, std::iter::once(&e));
        assert_eq!(stop(&f), 2.3);
        f.moment(
            &Fake,
            7,
            &Moment {
                t: 3.0,
                until: Some(4.0),
                ..m
            },
        );
        let last = f.running.len() - 1;
        f.lasting(7, 3.4, std::iter::empty());
        assert_eq!(f.running[last].play.stop, Some(3.4));
    }

    #[test]
    fn a_hit_without_a_part_lands_before_the_chest() {
        let mut f = Flares::default();
        let on = SetOn {
            entity: 7,
            set: "ninja".into(),
            colors: BTreeMap::new(),
        };
        f.sets(&Fake, &[on], 0.0);
        f.track(7, 1.0, body(0.0));
        let hit = Moment {
            name: "hit".into(),
            t: 1.0,
            ..Default::default()
        };
        f.moment(&Fake, 7, &hit);
        f.look(1.0, &view());
        let s = On {
            r: &f.running[0],
            past: &f.past,
        };
        let at = s.spot("here", 1.0).unwrap().pos;
        // It faces +z.
        assert!((at.y - 1.22).abs() < 0.02 && (at.z - 0.72).abs() < 0.02, "{at}");
    }
}
