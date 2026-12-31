//! The player's own arm and the thing it holds (`game.hold`), placed in
//! front of the camera as first person shows them. The game window and
//! the pictures agents take through a bot's eyes (`play_view`) use the
//! same rules, so both show the same sword at the same size.
//!
//! The arm is drawn as one small object just in front of the camera,
//! shrunk towards the eye (which looks the same) so it stays clear of a
//! wall the player stands against.

use std::sync::{Arc, OnceLock};

use glam::{DMat3, DQuat, DVec3, IVec3};
use voxel_gen::VoxelModel;

use crate::render::SceneObject;
use crate::session::Session;

/// The arm and held things are drawn this much smaller and nearer.
pub const SHRINK: f64 = 0.25;
/// Seconds of one swing.
pub const SWING: f64 = 0.28;
/// Seconds of bringing a newly held thing up into view.
pub const DRAW: f64 = 0.22;
/// Edge of one voxel of the plain arm, metres.
pub const ARM_VOXEL: f64 = 0.0625;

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
}

/// How the arm moves at this moment.
#[derive(Clone, Copy, Debug)]
pub struct HandMotion {
    /// Seconds since the running swing began; None: no swing.
    pub swing: Option<f64>,
    /// Seconds since the thing came into the hand.
    pub shown: f64,
    /// Walking: how far along the step (radians) and how much the arm
    /// sways (0 standing, about 1 walking).
    pub step: f64,
    pub sway: f64,
}

impl HandMotion {
    /// At rest, long held.
    pub const REST: HandMotion = HandMotion {
        swing: None,
        shown: 10.0,
        step: 0.0,
        sway: 0.0,
    };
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
}

fn turn(yaw: f64, pitch: f64, roll: f64) -> DQuat {
    DQuat::from_rotation_y(yaw.to_radians()) * DQuat::from_rotation_x(pitch.to_radians()) * DQuat::from_rotation_z(roll.to_radians())
}

/// Place `held` for this moment. `bounds` gives a prefab's box in metres
/// (None when it cannot be loaded: then nothing is drawn). A flat thing
/// (a tool, a sword) is seen from the side with its tip up and away; a
/// thick one (a block) is held turned to show three faces.
pub fn place<'a>(held: &Held<'a>, m: HandMotion, mut bounds: impl FnMut(&str) -> Option<DVec3>) -> Option<HandPlace<'a>> {
    let pi = std::f64::consts::PI;
    let s = m.swing.map_or(0.0, |t| (t / SWING).clamp(0.0, 1.0));
    let (hit, arc) = ((s.sqrt() * pi).sin(), (s * pi).sin());
    let mut at = DVec3::new(-0.32 * hit, 0.16 * (s.sqrt() * 2.0 * pi).sin(), 0.18 * arc);
    let drawn = (m.shown / DRAW).clamp(0.0, 1.0);
    at.y -= 0.55 * (1.0 - drawn).powi(2);
    at.x += m.step.sin() * 0.030 * m.sway;
    at.y -= (m.step.cos() * 0.035).abs() * m.sway;
    let (name, p, pose, size) = match held.model {
        None => (
            held.arm,
            DVec3::new(0.68, -0.58, 0.90),
            turn(196.0 + 34.0 * hit, -16.0 - 26.0 * arc, 8.0 - 18.0 * hit),
            0.85,
        ),
        Some(name) => {
            let b = bounds(name)?;
            if b.min_element() < b.max_element() * 0.3 {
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
    let pose = match held.turn {
        Some([y, p, r]) => pose * turn(y, p, r),
        None => pose,
    };
    Some(HandPlace {
        name,
        at,
        pose,
        size: size * held.scale.unwrap_or(1.0),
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

impl Session {
    /// The arm or the held thing as an object in front of a camera at
    /// `eye` (yaw and pitch in degrees), as first person draws it. Empty
    /// when the held prefab cannot be loaded.
    pub fn hand_objects(&self, held: &Held<'_>, m: HandMotion, eye: DVec3, yaw: f64, pitch: f64) -> Vec<SceneObject> {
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
