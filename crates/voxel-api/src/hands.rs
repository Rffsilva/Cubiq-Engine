//! The player's own arm and the thing it holds (`game.hold`), placed in
//! front of the camera as first person shows them. The game window and
//! the pictures agents take through a bot's eyes (`play_view`) use the
//! same rules, so both show the same sword at the same size.
//!
//! The arm is drawn as one small object just in front of the camera,
//! shrunk towards the eye (which looks the same) so it stays clear of a
//! wall the player stands against.

use std::sync::{Arc, OnceLock};

use glam::{DAffine3, DMat3, DQuat, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_anim::{LocalPose, Pace, Playing, Rig};
use voxel_gen::VoxelModel;
use voxel_sim::Attachment;

use crate::flare_run::{Body, PartSpot};
use crate::people::ScenePerson;
use crate::render::SceneObject;
use crate::session::Session;

/// The arm and held things are drawn this much smaller and nearer.
pub const SHRINK: f64 = 0.25;
/// Seconds of one swing, unless a script says otherwise.
pub const SWING: f64 = 0.28;
/// The part of a rig in the hand that holds the model, unless a script
/// says otherwise; effects find what is in the hand by this name too.
pub const HAND: &str = "hand_r";
/// Seconds of bringing a newly held thing up into view.
pub const DRAW: f64 = 0.22;
/// Edge of one voxel of the plain arm, metres.
pub const ARM_VOXEL: f64 = 0.0625;

/// How the thing in the hand moves when it is used (`game.swing`,
/// `game.hold{swing = ...}`): one of the ready ways, a way of the game's
/// own in `keys`, or a clip of the rig in the hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Swing {
    pub seconds: f64,
    /// One of [`KINDS`]; None: "chop".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Instead of a kind: where it is on the way.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<SwingKey>,
    /// Instead of both: this clip of the rig in the hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
}

impl Default for Swing {
    fn default() -> Self {
        Self {
            seconds: SWING,
            kind: None,
            keys: Vec::new(),
            clip: None,
        }
    }
}

/// A place on the way of a swing. It begins and ends at rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SwingKey {
    /// When, as a share of the swing: more than 0, less than 1.
    pub t: f64,
    /// Metres from rest: right, up, forward.
    pub offset: [f64; 3],
    /// Degrees round the grip: yaw (positive to the left), pitch (positive
    /// tips it up and back), roll (positive against the clock).
    pub turn: [f64; 3],
}

const fn key(t: f64, offset: [f64; 3], turn: [f64; 3]) -> SwingKey {
    SwingKey { t, offset, turn }
}

/// The ready ways to swing, by name. "chop" is the engine's usual one.
pub const KINDS: &[(&str, &[SwingKey])] = &[
    ("chop", &[]),
    (
        "slash",
        &[
            key(0.28, [0.12, 0.12, 0.0], [-45.0, -35.0, 0.0]),
            key(0.58, [-0.55, 0.05, 0.15], [70.0, -50.0, 0.0]),
            key(0.72, [-0.62, -0.02, 0.10], [85.0, -45.0, 0.0]),
        ],
    ),
    (
        "backhand",
        &[
            key(0.28, [-0.62, 0.08, 0.05], [75.0, -40.0, 0.0]),
            key(0.58, [0.05, 0.10, 0.15], [-45.0, -50.0, 0.0]),
            key(0.72, [0.12, 0.05, 0.10], [-60.0, -45.0, 0.0]),
        ],
    ),
    (
        "stab",
        &[
            key(0.30, [0.02, 0.05, -0.20], [0.0, -65.0, 0.0]),
            key(0.50, [-0.22, 0.14, 0.50], [8.0, -78.0, 0.0]),
            key(0.65, [-0.22, 0.14, 0.45], [8.0, -78.0, 0.0]),
        ],
    ),
    (
        "overhead",
        &[
            key(0.35, [-0.15, 0.30, -0.05], [0.0, 40.0, 0.0]),
            key(0.60, [-0.30, 0.00, 0.30], [10.0, -95.0, 0.0]),
            key(0.75, [-0.30, -0.08, 0.28], [10.0, -100.0, 0.0]),
        ],
    ),
    (
        "raise",
        &[
            key(0.30, [-0.18, 0.22, 0.10], [0.0, 12.0, 0.0]),
            key(0.75, [-0.18, 0.24, 0.12], [0.0, 14.0, 0.0]),
        ],
    ),
    (
        "block",
        &[
            key(0.20, [-0.20, 0.10, 0.0], [15.0, 0.0, 60.0]),
            key(0.80, [-0.20, 0.10, 0.0], [15.0, 0.0, 60.0]),
        ],
    ),
    (
        "recoil",
        &[
            key(0.12, [0.0, 0.03, -0.16], [0.0, 14.0, 0.0]),
            key(0.45, [0.0, 0.01, -0.04], [0.0, 3.0, 0.0]),
        ],
    ),
];

impl Swing {
    /// What is wrong with it, in words.
    pub fn check(&self) -> Result<(), String> {
        if !(0.03..=60.0).contains(&self.seconds) {
            return Err("seconds must be from 0.03 to 60".into());
        }
        if let Some(k) = &self.kind
            && !KINDS.iter().any(|n| n.0 == k)
        {
            let all: Vec<&str> = KINDS.iter().map(|k| k.0).collect();
            return Err(format!(
                "there is no kind '{k}' (kinds: {}; or give keys of your own)",
                all.join(", ")
            ));
        }
        if self.keys.len() > 32 {
            return Err("at most 32 keys".into());
        }
        if self.keys.iter().any(|k| !(k.t > 0.0 && k.t < 1.0)) || self.keys.windows(2).any(|w| w[0].t >= w[1].t) {
            return Err("the t of each key is a share of the swing: more than 0, less than 1, and later than the one before".into());
        }
        if self.keys.iter().flat_map(|k| k.offset).any(|v| v.is_nan() || v.abs() > 3.0) {
            return Err("offsets are at most 3 metres".into());
        }
        Ok(())
    }

    fn way(&self) -> &[SwingKey] {
        if !self.keys.is_empty() {
            return &self.keys;
        }
        let kind = self.kind.as_deref().unwrap_or("chop");
        KINDS.iter().find(|k| k.0 == kind).map_or(&[], |k| k.1)
    }

    /// The engine's usual swing.
    fn chops(&self) -> bool {
        self.clip.is_none() && self.way().is_empty()
    }

    /// Metres and degrees from rest at the share `s` of it.
    fn at(&self, s: f64) -> (DVec3, DVec3) {
        if self.clip.is_some() {
            return Default::default();
        }
        let way = self.way();
        let (first, last) = (key(0.0, [0.0; 3], [0.0; 3]), key(1.0, [0.0; 3], [0.0; 3]));
        let n = way.partition_point(|k| k.t <= s);
        let a = if n == 0 { &first } else { &way[n - 1] };
        let b = way.get(n).unwrap_or(&last);
        let w = ((s - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
        let w = w * w * (3.0 - 2.0 * w);
        let mix = |a: [f64; 3], b: [f64; 3]| DVec3::from_array(a).lerp(DVec3::from_array(b), w);
        (mix(a.offset, b.offset), mix(a.turn, b.turn))
    }
}

/// The swing that runs, if any. The game window and a bot's eyes both keep
/// one, so they swing alike.
#[derive(Clone, Debug, Default)]
pub struct Swinging {
    /// When it began, seconds.
    pub since: Option<f64>,
    /// How, if a script said.
    pub how: Option<Swing>,
    /// Swings scripts have asked for so far.
    asked: u32,
}

/// What the running swing goes by.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwingRules<'a> {
    /// Swings scripts have asked for (`game.swing`), and how the last one
    /// goes, if it said.
    pub asked: u32,
    pub how: Option<&'a Swing>,
    /// How the thing in the hand swings by itself.
    pub usual: Option<&'a Swing>,
    /// It does not swing by itself: clicks do nothing.
    pub still: bool,
}

impl Swinging {
    fn seconds(&self) -> f64 {
        self.how.as_ref().map_or(SWING, |h| h.seconds)
    }

    /// The player clicked: swing, unless a swing has just begun.
    pub fn click(&mut self, r: SwingRules<'_>, now: f64) {
        if !r.still {
            self.begin(r.usual, now);
        }
    }

    fn begin(&mut self, how: Option<&Swing>, now: f64) {
        if self.since.is_none_or(|t| now - t > self.seconds() * 0.5) {
            (self.since, self.how) = (Some(now), how.cloned());
        }
    }

    /// Move on to `now`. `held`: the button is down, it goes on swinging.
    pub fn follow(&mut self, r: SwingRules<'_>, held: bool, now: f64) {
        let held = held && !r.still;
        if self.since.is_none_or(|t| now - t >= self.seconds() - 1e-9) {
            (self.since, self.how) = (held.then_some(now), r.usual.cloned());
        }
        if r.asked != self.asked {
            self.asked = r.asked;
            // One a script described begins at once, whatever runs.
            if r.how.is_some() {
                self.since = None;
            }
            self.begin(r.how.or(r.usual), now);
        }
    }
}

/// What a script gave the player to hold (`game.hold`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Held<'a> {
    /// Prefab held; None: the bare arm.
    pub model: Option<&'a str>,
    /// Prefab of the arm, its long side along z; None: the plain one.
    pub arm: Option<&'a str>,
    /// Drawn this many times its usual size.
    pub scale: Option<f64>,
    /// Moved from its usual place, metres: right, up, forward.
    pub offset: Option<[f64; 3]>,
    /// Turned from its usual pose, degrees: yaw, pitch, roll.
    pub turn: Option<[f64; 3]>,
    /// A rig drawn in front of the eyes instead of one prefab: its origin
    /// is the eye, it faces ahead.
    pub rig: Option<&'a str>,
    /// The clip the rig plays while nothing else is on; None: "idle".
    pub clip: Option<&'a str>,
    /// The part of the rig that holds the model; None: [`HAND`].
    pub part: Option<&'a str>,
}

/// How the arm moves at this moment.
#[derive(Clone, Copy, Debug)]
pub struct HandMotion<'a> {
    /// Seconds since the running swing began; None: no swing.
    pub swing: Option<f64>,
    /// How it goes; None: the usual chop.
    pub how: Option<&'a Swing>,
    /// Seconds since the thing came into the hand.
    pub shown: f64,
    /// Walking: how far along the step (radians) and how much the arm
    /// sways (0 standing, about 1 walking).
    pub step: f64,
    pub sway: f64,
}

impl HandMotion<'_> {
    /// At rest, long held.
    pub const REST: HandMotion<'static> = HandMotion {
        swing: None,
        how: None,
        shown: 10.0,
        step: 0.0,
        sway: 0.0,
    };

    fn share(&self) -> f64 {
        let seconds = self.how.map_or(SWING, |h| h.seconds);
        self.swing.map_or(0.0, |t| (t / seconds).clamp(0.0, 1.0))
    }

    /// How far a thing is from its place while it comes up into view and
    /// while the player walks.
    fn carried(&self) -> DVec3 {
        let drawn = (self.shown / DRAW).clamp(0.0, 1.0);
        DVec3::new(
            self.step.sin() * 0.030 * self.sway,
            -0.55 * (1.0 - drawn).powi(2) - (self.step.cos() * 0.035).abs() * self.sway,
            0.0,
        )
    }

    /// The same some seconds earlier.
    pub fn before(self, seconds: f64) -> Self {
        Self {
            swing: self.swing.map(|t| t - seconds).filter(|t| *t >= 0.0),
            shown: (self.shown - seconds).max(0.0),
            ..self
        }
    }
}

/// Where to draw a held thing, in hand space (x right, y up, z forward
/// from the eye, metres at full size, before [`SHRINK`]).
#[derive(Clone, Copy, Debug)]
pub struct HandPlace<'a> {
    /// The model: a prefab, or None for the plain arm.
    pub name: Option<&'a str>,
    pub at: DVec3,
    /// Turn in hand space (x right, y up, z towards the player).
    pub pose: DQuat,
    /// Its longest side, metres at full size.
    pub size: f64,
    /// From the grip to the far end, in hand space: a blade, or the arm
    /// itself up to its hand.
    pub line: [DVec3; 2],
}

fn turn(yaw: f64, pitch: f64, roll: f64) -> DQuat {
    DQuat::from_rotation_y(yaw.to_radians()) * DQuat::from_rotation_x(pitch.to_radians()) * DQuat::from_rotation_z(roll.to_radians())
}

/// Place `held` for this moment. `bounds` gives a prefab's box in metres
/// (None when it cannot be loaded: then nothing is drawn). A flat thing
/// (a tool, a sword) is seen from the side with its tip up and away; a
/// thick one (a block) is held turned to show three faces.
pub fn place<'a>(held: &Held<'a>, m: HandMotion<'_>, mut bounds: impl FnMut(&str) -> Option<DVec3>) -> Option<HandPlace<'a>> {
    let pi = std::f64::consts::PI;
    let share = m.share();
    // The usual chop goes by its own curves.
    let own = m.how.filter(|h| !h.chops());
    let s = if own.is_some() { 0.0 } else { share };
    let (hit, arc) = ((s.sqrt() * pi).sin(), (s * pi).sin());
    let at = DVec3::new(-0.32 * hit, 0.16 * (s.sqrt() * 2.0 * pi).sin(), 0.18 * arc) + m.carried();
    let mut long = DVec3::Z;
    let (name, p, pose, size) = match held.model {
        None => (
            held.arm,
            DVec3::new(0.68, -0.58, 0.90),
            turn(196.0 + 34.0 * hit, -16.0 - 26.0 * arc, 8.0 - 18.0 * hit),
            0.85,
        ),
        Some(name) => {
            let b = bounds(name)?;
            // Blades run corner to corner in their picture, the grip below.
            let flat = b.min_element() < b.max_element() * 0.3;
            let most = b.max_element();
            long = if !flat {
                DVec3::ZERO
            } else {
                let side = |v: f64| if v > most * 0.5 { v / most } else { 0.0 };
                DVec3::new(side(b.x), side(b.y), side(b.z))
            };
            if flat {
                let q = turn(28.0 + 22.0 * hit, 0.0, 0.0) * turn(-30.0 * arc, 0.0, 12.0 + 52.0 * arc);
                (Some(name), DVec3::new(0.57, -0.35, 0.95), q, 0.58)
            } else {
                let q = turn(45.0 + 24.0 * hit, -34.0 * arc, 0.0);
                (Some(name), DVec3::new(0.64, -0.50, 1.05), q, 0.31)
            }
        }
    };
    // The game's own size, place and turn for this item (game.hold).
    let mut at = p + at;
    if let Some([r, u, f]) = held.offset {
        at += DVec3::new(r, u, f);
    }
    let mut pose = match held.turn {
        Some([y, p, r]) => pose * turn(y, p, r),
        None => pose,
    };
    let size = size * held.scale.unwrap_or(1.0);
    // In hand space: x right, y up, z ahead.
    let far = |pose: DQuat| pose * long * (size * 0.5) * DVec3::new(1.0, 1.0, -1.0);
    // The grip is the lower end of what is held, and the nearer of the arm.
    let up = far(pose);
    let turned = if held.model.is_some() { up.y < 0.0 } else { up.z < 0.0 };
    if let Some(h) = own {
        let grip = if turned { up } else { -up };
        let (by, deg) = h.at(share);
        let q = turn(deg.x, deg.y, deg.z);
        let flip = DVec3::new(1.0, 1.0, -1.0);
        at += grip + by - q * (grip * flip) * flip;
        pose = q * pose;
    }
    let end = far(pose);
    let line = if turned { [at + end, at - end] } else { [at - end, at + end] };
    Some(HandPlace {
        name,
        at,
        pose,
        size,
        line,
    })
}

/// A camera's forward, right and up for yaw and pitch in degrees (yaw 0
/// looks along +x, 90 along +z), as the renderer builds it.
pub fn camera_basis(yaw: f64, pitch: f64) -> (DVec3, DVec3, DVec3) {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let fwd = DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos()).normalize();
    let right = fwd.cross(DVec3::Y).normalize();
    (fwd, right, right.cross(fwd))
}

impl HandPlace<'_> {
    /// Centre, turn and voxel edge in the world for a camera at `eye`
    /// with this basis, for a model of `voxel` m voxels and `bounds` m box.
    pub fn in_world(&self, eye: DVec3, (fwd, right, up): (DVec3, DVec3, DVec3), voxel: f64, bounds: DVec3) -> (DVec3, DQuat, f64) {
        let p = self.at;
        let to_world = DQuat::from_mat3(&DMat3::from_cols(right, up, -fwd));
        (
            eye + (right * p.x + up * p.y + fwd * p.z) * SHRINK,
            (to_world * self.pose).normalize(),
            voxel * self.size / bounds.max_element() * SHRINK,
        )
    }
}

/// A plain arm, its long side along z: a sleeve and a hand.
pub fn arm_model() -> (IVec3, Vec<u16>) {
    let id = |n: &str| crate::materials::resolve("m", &n.into()).unwrap_or(1);
    let (sleeve, skin) = (id("figure_cloth_red"), id("figure_skin"));
    let s = IVec3::new(4, 4, 12);
    let mut v = Vec::with_capacity((s.x * s.y * s.z) as usize);
    for z in 0..s.z {
        v.extend(std::iter::repeat_n(if z < 6 { sleeve } else { skin }, (s.x * s.y) as usize));
    }
    (s, v)
}

/// The plain arm as a model, with its key.
fn arm_object() -> Option<(String, Arc<VoxelModel>)> {
    static A: OnceLock<Option<(String, Arc<VoxelModel>)>> = OnceLock::new();
    A.get_or_init(|| {
        let (size, voxels) = arm_model();
        let m = VoxelModel::new(size, voxels)?;
        Some((crate::models::hash(&m), Arc::new(m)))
    })
    .clone()
}

/// Where something in the hand is seen in the world by effects: at its
/// full size, so a flame on a torch is as big as a flame.
struct View {
    eye: DVec3,
    /// Hand space (x right, y up, z towards the player) to the world.
    turn: DQuat,
}

impl View {
    fn new(eye: DVec3, (fwd, right, up): (DVec3, DVec3, DVec3)) -> Self {
        Self {
            eye,
            turn: DQuat::from_mat3(&DMat3::from_cols(right, up, -fwd)).normalize(),
        }
    }

    fn at(&self, p: DVec3) -> DVec3 {
        self.eye + self.turn * DVec3::new(p.x, p.y, -p.z)
    }
}

/// Where effects on the player's hand and on what it holds are, for a
/// camera at `eye` with this basis: they sit on what the view shows.
/// `holds` is what the hand holds, if anything.
pub fn spots(p: &HandPlace<'_>, holds: Option<&str>, eye: DVec3, basis: (DVec3, DVec3, DVec3)) -> Vec<PartSpot> {
    let v = View::new(eye, basis);
    let line = p.line.map(|e| v.at(e));
    let rot = (v.turn * p.pose).normalize();
    let along = (line[1] - line[0]).normalize_or(rot * DVec3::Y);
    match holds {
        // The hand is at the grip, its line a hand long.
        Some(name) => vec![
            PartSpot {
                name: HAND.into(),
                at: line[0],
                rot,
                line: [line[0], line[0] + along * 0.1],
                on: None,
                limb: None,
            },
            PartSpot {
                name: name.into(),
                at: v.at(p.at),
                rot,
                line,
                on: Some(HAND.into()),
                limb: None,
            },
        ],
        // The bare arm: its far end is the hand.
        None => vec![PartSpot {
            name: HAND.into(),
            at: line[1],
            rot,
            line: [line[1] - along * 0.1, line[1]],
            on: None,
            limb: None,
        }],
    }
}

/// A rig in front of the eyes (`game.hold` with `rig`) at one moment.
#[derive(Clone, Debug)]
pub struct HandRig {
    pub rig: Arc<Rig>,
    pub local: LocalPose,
    pub attached: Vec<Attachment>,
    /// From the rig's space to the world, shrunk towards the eye as it is
    /// drawn.
    pub place: DAffine3,
    /// And at its full size, where effects are.
    full: DAffine3,
}

/// Seconds a clip of the rig in the hand takes to come in and go.
const CLIP_FADE: f64 = 0.08;

impl HandRig {
    /// `t`: game time, seconds.
    pub fn new(rig: Arc<Rig>, held: &Held<'_>, m: HandMotion<'_>, eye: DVec3, (fwd, right, up): (DVec3, DVec3, DVec3), t: f64) -> Self {
        let clip = held.clip.or(Some("idle")).filter(|c| rig.clips.contains_key(*c));
        // It begins when it comes into the hand.
        let base = clip.map(|clip| (clip, m.shown.min(t.max(0.0))));
        let mut local = rig.pose_at(base.map(|b| (b.0, 0.0)), base.map_or(0.0, |b| b.1));
        if let (Some(since), Some(how)) = (m.swing, m.how)
            && let Some((name, c)) = how.clip.as_ref().and_then(|n| rig.clips.get_key_value(n))
        {
            let over = Playing {
                clip: name,
                start: 0.0,
                over: Some("*"),
                fade: Some(CLIP_FADE.min(how.seconds * 0.25)),
                pace: Pace {
                    since: 0.0,
                    at: 0.0,
                    speed: c.length / how.seconds,
                },
                end: Some(c.length),
                before: None,
            };
            rig.lay_over(&mut local, &over, since);
        }
        let mut at = m.carried() + DVec3::from_array(held.offset.unwrap_or([0.0; 3]));
        let [y, p, r] = held.turn.unwrap_or([0.0; 3]);
        let mut pose = turn(y, p, r);
        if let Some(h) = m.how.filter(|h| m.swing.is_some() && h.clip.is_none()) {
            // Round where the hands of such a rig usually are.
            let chop = Swing {
                kind: Some("overhead".into()),
                ..h.clone()
            };
            let (by, deg) = if h.chops() { chop.at(m.share()) } else { h.at(m.share()) };
            let q = turn(deg.x, deg.y, deg.z);
            let grip = DVec3::new(0.25, -0.3, 0.55);
            let flip = DVec3::new(1.0, 1.0, -1.0);
            at += grip + by - q * (grip * flip) * flip;
            pose = q * pose;
        }
        let v = View::new(eye, (fwd, right, up));
        // The rig's +x is ahead, its +z to the right.
        let ahead = DQuat::from_mat3(&DMat3::from_cols(DVec3::NEG_Z, DVec3::Y, DVec3::X));
        let rot = (v.turn * pose * ahead).normalize();
        let scale = held.scale.unwrap_or(1.0);
        let place = |k: f64| DAffine3::from_scale_rotation_translation(DVec3::splat(scale * k), rot, eye + (v.at(at) - eye) * k);
        let attached = held.model.map(|model| Attachment {
            part: held.part.unwrap_or(HAND).into(),
            model: model.into(),
            offset: None,
            turn: None,
            scale: None,
            colours: Default::default(),
        });
        Self {
            rig,
            local,
            attached: attached.into_iter().collect(),
            place: place(SHRINK),
            full: place(1.0),
        }
    }

    /// Where effects on its parts are. `size` tells a model's box, metres.
    pub fn spots(&self, size: impl FnMut(&str) -> Option<DVec3>) -> Vec<PartSpot> {
        let b = Body::posed(&self.rig, &self.local, DVec3::ZERO, 0.0, 1.0, &self.attached, size);
        let rot = self.full.to_scale_rotation_translation().1;
        let to = |p: DVec3| self.full.transform_point3(p);
        b.parts
            .into_iter()
            .map(|p| PartSpot {
                at: to(p.at),
                rot: (rot * p.rot).normalize(),
                line: p.line.map(to),
                limb: None,
                ..p
            })
            .collect()
    }
}

impl Session {
    /// The arm, the held thing or the rig in the hand in front of a camera
    /// at `eye` (yaw and pitch in degrees), as first person draws it.
    /// Empty when what is held cannot be loaded. `t`: game time, seconds.
    pub fn hand_scene(
        &self,
        held: &Held<'_>,
        m: HandMotion<'_>,
        eye: DVec3,
        yaw: f64,
        pitch: f64,
        t: f64,
    ) -> (Vec<SceneObject>, Vec<ScenePerson>) {
        if let Some(r) = held.rig {
            let Ok(rig) = self.rig_shared(r) else { return Default::default() };
            let h = HandRig::new(rig, held, m, eye, camera_basis(yaw, pitch), t);
            return self.posed_scene(&h.rig, &h.local, &h.attached, h.place);
        }
        (self.hand_objects(held, m, eye, yaw, pitch), Vec::new())
    }

    /// Where effects on the hand are in that view.
    pub fn hand_spots(&self, held: &Held<'_>, m: HandMotion<'_>, eye: DVec3, basis: (DVec3, DVec3, DVec3), t: f64) -> Vec<PartSpot> {
        let size = |n: &str| self.prefab_object(n).ok().map(|(_, v, vs)| v.size().as_dvec3() * vs);
        if let Some(r) = held.rig {
            let Ok(rig) = self.rig_shared(r) else { return Vec::new() };
            return HandRig::new(rig, held, m, eye, basis, t).spots(size);
        }
        place(held, m, size).map_or_else(Vec::new, |p| spots(&p, held.model, eye, basis))
    }

    /// The arm or the held thing as an object in front of a camera at
    /// `eye` (yaw and pitch in degrees), as first person draws it. Empty
    /// when the held prefab cannot be loaded.
    pub fn hand_objects(&self, held: &Held<'_>, m: HandMotion<'_>, eye: DVec3, yaw: f64, pitch: f64) -> Vec<SceneObject> {
        let load = |name: Option<&str>| match name {
            None => arm_object().map(|(k, m)| (k, m, ARM_VOXEL)),
            Some(n) => self.prefab_object(n).ok(),
        };
        let size = |(_, m, vs): &(String, Arc<VoxelModel>, f64)| m.size().as_dvec3() * *vs;
        let Some(p) = place(held, m, |n| load(Some(n)).as_ref().map(size)) else {
            return Vec::new();
        };
        let Some(obj) = load(p.name) else { return Vec::new() };
        let (position, rotation, voxel_size) = p.in_world(eye, camera_basis(yaw, pitch), obj.2, size(&obj));
        vec![SceneObject {
            key: obj.0,
            model: obj.1,
            position,
            rotation,
            voxel_size,
            warp: glam::DMat3::IDENTITY,
            colours: None,
            names: Default::default(),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: (DVec3, DVec3, DVec3) = (DVec3::X, DVec3::Z, DVec3::Y);

    fn sword(how: Option<&Swing>, swing: Option<f64>) -> HandPlace<'static> {
        let held = Held {
            model: Some("sword"),
            ..Default::default()
        };
        let m = HandMotion {
            swing,
            how,
            ..HandMotion::REST
        };
        place(&held, m, |_| Some(DVec3::new(1.0, 1.0, 0.0625))).unwrap()
    }

    /// Dev team issue #283: each weapon its own swing.
    #[test]
    fn swings_differ_begin_and_end_at_rest() {
        let rest = sword(None, None);
        assert!(rest.line[0].y < rest.line[1].y, "the tip is up: {:?}", rest.line);
        let mut mid = Vec::new();
        for (kind, _) in KINDS {
            let how = Swing {
                seconds: 0.8,
                kind: Some(kind.to_string()),
                ..Default::default()
            };
            how.check().unwrap();
            for t in [0.0, 0.8] {
                let p = sword(Some(&how), Some(t));
                assert!(
                    p.at.distance(rest.at) < 1e-6 && p.pose.angle_between(rest.pose) < 1e-6,
                    "{kind} {t}"
                );
            }
            // It stays in one piece and never jumps.
            let mut last = rest;
            for k in 0..=80 {
                let p = sword(Some(&how), Some(k as f64 * 0.01));
                assert!((p.line[0].distance(p.line[1]) - rest.line[0].distance(rest.line[1])).abs() < 1e-9);
                assert!(p.at.distance(last.at) < 0.2, "{kind} {k}");
                last = p;
            }
            mid.push(sword(Some(&how), Some(0.45)).line[1]);
        }
        for (i, a) in mid.iter().enumerate() {
            assert!(mid[..i].iter().all(|b| a.distance(*b) > 0.05), "{} is like another", KINDS[i].0);
        }
        let bad = Swing {
            kind: Some("whirl".into()),
            ..Default::default()
        };
        assert!(bad.check().unwrap_err().contains("slash"));
    }

    #[test]
    fn clicks_repeat_the_usual_swing_and_scripts_ask_for_others() {
        let usual = Swing {
            seconds: 0.5,
            kind: Some("slash".into()),
            ..Default::default()
        };
        let special = Swing {
            seconds: 1.0,
            kind: Some("raise".into()),
            ..Default::default()
        };
        let mut rules = SwingRules {
            usual: Some(&usual),
            ..Default::default()
        };
        let mut s = Swinging::default();
        s.click(rules, 1.0);
        s.follow(rules, true, 1.4);
        assert_eq!(s.since, Some(1.0));
        // Held down it goes on.
        s.follow(rules, true, 1.5);
        assert_eq!(s.since, Some(1.5));
        // The script's own begins at once.
        (rules.asked, rules.how) = (1, Some(&special));
        s.follow(rules, true, 1.6);
        assert_eq!((s.since, s.how.as_ref()), (Some(1.6), Some(&special)));
        s.follow(rules, false, 2.5);
        assert_eq!(s.since, Some(1.6));
        s.follow(rules, false, 2.6);
        assert_eq!(s.since, None);
        // Told to keep still, clicks do nothing.
        rules.still = true;
        s.click(rules, 3.0);
        s.follow(rules, true, 3.0);
        assert_eq!(s.since, None);
    }

    /// Dev team issue #283: effects sit on the seen sword and go with it.
    #[test]
    fn effects_are_where_the_thing_is_seen() {
        let eye = DVec3::new(5.0, 2.0, 1.0);
        let rest = spots(&sword(None, None), Some("sword"), eye, LOOK);
        let mid = spots(&sword(None, Some(0.12)), Some("sword"), eye, LOOK);
        let find = |l: &[PartSpot], n: &str| l.iter().find(|p| p.name == n).unwrap().clone();
        let (hand, blade) = (find(&rest, HAND), find(&rest, "sword"));
        // On the screen right on the drawn sword: the same way from the eye.
        let p = sword(None, None);
        let (drawn, ..) = p.in_world(eye, LOOK, 0.0625, DVec3::new(1.0, 1.0, 0.0625));
        assert!((drawn - eye).normalize().dot((blade.at - eye).normalize()) > 1.0 - 1e-9);
        assert!(blade.line[0].distance(hand.at) < 1e-9 && blade.line[1].y > hand.at.y);
        assert!(find(&mid, "sword").line[1].distance(blade.line[1]) > 0.2);
        assert!(find(&mid, HAND).at.distance(hand.at) > 0.05);
    }
}
