//! The "human" rig: a person with elbows, knees, wrists, ankles and a
//! back that bends, for movements written in Kata. Its parts have the
//! names of Kata's bones and the proportions of its 1.75 m body, so a
//! movement fits it exactly.

use std::sync::OnceLock;

use glam::{DVec3, IVec3};
use voxel_kata::Body;

use crate::builtin::mat::{BLUE as SHIRT, EYES, GREY as PANTS, HAIR, IRIS, LEATHER, LIP, SAND, SKIN, WHITE};
use crate::builtin::{FINE, UNIT_M, model};
use crate::figure::{Cap, HEAD, Head, head, inside};
use crate::{Part, Rig};

pub const HUMAN_RIG: &str = "human";
pub const HUMAN_HEIGHT: f64 = 1.75;

/// Part, size in units of 3.125 cm (the head without its hair), and the
/// centre of its box from the joint in units (forward, up, right).
const PARTS: &[(&str, [i32; 3], [f64; 3])] = &[
    ("hips", [6, 6, 10], [0.0, 0.5, 0.0]),
    ("spine", [6, 7, 9], [0.0, 2.8, 0.0]),
    ("chest", [7, 10, 11], [0.0, 4.4, 0.0]),
    ("neck", [4, 5, 4], [0.0, 1.0, 0.0]),
    ("head", [9, 9, 9], [0.5, 3.6, 0.0]),
    ("arm", [4, 11, 4], [0.0, -4.0, 0.0]),
    ("elbow", [4, 10, 4], [0.0, -3.6, 0.0]),
    ("hand", [4, 5, 3], [0.0, -2.2, 0.0]),
    ("leg", [5, 15, 5], [0.0, -5.9, 0.0]),
    ("knee", [4, 15, 5], [0.0, -6.2, 0.0]),
    ("foot", [8, 4, 4], [2.0, -0.2, 0.0]),
];

fn paint(part: &str, x: i32, y: i32, z: i32, s: IVec3) -> u16 {
    let side = if z >= s.z / 2 { z - s.z / 2 } else { s.z / 2 - 1 - z };
    let round = match part {
        "chest" | "spine" | "hips" | "neck" => 2,
        _ => 1,
    };
    // The trunk is round at the shoulders only.
    let c = if part == "chest" {
        IVec3::new(x, y + s.y, z)
    } else {
        IVec3::new(x, y, z)
    };
    let (whole, tip) = match part {
        "chest" => (IVec3::new(s.x, s.y * 2, s.z), 2),
        "hand" => (s, 1),
        _ => (s, 0),
    };
    if !inside(c, whole, round, tip) {
        return 0;
    }
    match part {
        "hips" if y >= s.y - 4 => {
            if x == s.x - 1 && side < 2 {
                SAND // buckle
            } else {
                LEATHER // belt
            }
        }
        "hips" | "leg" | "knee" => PANTS,
        "chest" if y >= s.y - 2 && side < 5 => SKIN, // neck line
        "chest" | "spine" | "arm" => SHIRT,
        // The toes lie lower than the ankle.
        "foot" if y > 5 && x >= s.x / 2 + 2 => 0,
        "foot" if y < 1 => EYES,
        "foot" => LEATHER,
        _ => SKIN,
    }
}

/// Part names with their kind ("arm_l", "arm").
fn names() -> Vec<(String, &'static str, usize)> {
    let mut out = Vec::new();
    for (k, (p, ..)) in PARTS.iter().enumerate() {
        if k < 5 {
            out.push((p.to_string(), *p, k));
        }
    }
    for s in ["_l", "_r"] {
        for (k, (p, ..)) in PARTS.iter().enumerate().skip(5) {
            out.push((format!("{p}{s}"), *p, k));
        }
    }
    out
}

pub(crate) fn models() -> Vec<(String, IVec3, Vec<u16>)> {
    names()
        .into_iter()
        .map(|(n, p, k)| {
            let name = format!("@human_{n}");
            if p == "head" {
                let colours = Head {
                    skin: SKIN,
                    hair: HAIR,
                    brow: HAIR,
                    white: WHITE,
                    iris: IRIS,
                    dark: EYES,
                    lip: LIP,
                    cap: Cap::Hair,
                };
                return (name, IVec3::splat(HEAD), head(&colours, 0));
            }
            model(&name, IVec3::from_array(PARTS[k].1) * FINE, |x, y, z, s| paint(p, x, y, z, s))
        })
        .collect()
}

/// The parts, without clips.
pub fn bare() -> Rig {
    let body = Body::human(HUMAN_HEIGHT);
    let rest = body.rest();
    let at = |n: &str| body.index(n).map_or(DVec3::ZERO, |i| rest[i]);
    let parts = names()
        .into_iter()
        .map(|(n, _, k)| {
            let side = if n.ends_with("_l") { "_l" } else { "_r" };
            let parent = match PARTS[k].0 {
                "hips" => None,
                "spine" => Some("hips".to_string()),
                "chest" => Some("spine".into()),
                "neck" => Some("chest".into()),
                "head" => Some("neck".into()),
                "arm" => Some("chest".into()),
                "leg" => Some("hips".into()),
                "elbow" => Some(format!("arm{side}")),
                "hand" => Some(format!("elbow{side}")),
                "knee" => Some(format!("leg{side}")),
                _ => Some(format!("knee{side}")),
            };
            let pivot = at(&n) - parent.as_deref().map_or(DVec3::ZERO, at);
            let r = |x: f64| (x * 1e5).round() / 1e5;
            Part {
                model: format!("@human_{n}"),
                carry: limb_carry(&n),
                name: n,
                parent,
                pivot: pivot.to_array().map(r),
                offset: PARTS[k].2.map(|v| r(v * UNIT_M)),
            }
        })
        .collect();
    Rig {
        description: "A person with elbows, knees, wrists, ankles and a bending back, 1.75 m, facing +x: for movements written in Kata. Built into the engine.".into(),
        smooth: None,
        swims: None,
layers: Vec::new(),
grips: Vec::new(),
        parts,
        clips: Default::default(),
    }
}

/// Things carried on "arm_r" or "leg_l" are measured from the middle of
/// the whole limb, on every built-in person.
pub(crate) fn limb_carry(part: &str) -> Option<[f64; 3]> {
    match part {
        "arm_l" | "arm_r" => Some([0.0, -0.28, 0.0]),
        "leg_l" | "leg_r" => Some([0.0, -0.41, 0.0]),
        _ => None,
    }
}

/// The clips characters play by themselves, for a rig with a person's
/// joints: recorded walks and runs that come with Kata, a calm way to stand, and
/// two short ones for the time in the air, where the game does the moving.
pub fn everyday(rig: &mut Rig) {
    for name in ["idle", "walk", "run", "sprint", "jump", "fall"] {
        let source = match name {
            "idle" => Some(include_str!("idle.kata")),
            "jump" => Some(include_str!("jump.kata")),
            _ => voxel_kata::moves::source(name),
        };
        let Some(kata) = source.and_then(|s| voxel_kata::parse(s).ok()) else {
            continue;
        };
        let clip = match name {
            "walk" | "run" | "sprint" => crate::kata::gait(rig, &kata),
            "jump" | "fall" => crate::kata::airborne(rig, &kata),
            _ => {
                let mut m = kata.motion(60.0);
                voxel_kata::play::stay(&mut m);
                crate::kata::eyes_ahead(&mut m);
                crate::kata::motion_clip(rig, &m, Vec::new()).0
            }
        };
        rig.clips.insert(name.into(), clip);
    }
    swimming(rig);
}

/// The clips a character swims with, by itself.
pub const SWIM_CLIPS: [&str; 5] = ["swim", "tread_water", "swim_under", "swim_down", "swim_up"];

/// How steeply swim_down and swim_up head down and up, degrees.
const DIVE_TILT: f64 = 45.0;

/// Swimming for a rig with a person's joints. The hips stay about where
/// they are on one who stands: the game moves the body.
fn swimming(rig: &mut Rig) {
    for name in SWIM_CLIPS {
        let (source, tilt) = match name {
            "swim" => (include_str!("swim.kata"), 0.0),
            "tread_water" => (include_str!("tread_water.kata"), 0.0),
            "swim_down" => (include_str!("swim_under.kata"), -DIVE_TILT),
            "swim_up" => (include_str!("swim_under.kata"), DIVE_TILT),
            _ => (include_str!("swim_under.kata"), 0.0),
        };
        let Ok(kata) = voxel_kata::parse(source) else { continue };
        let mut m = kata.motion(60.0);
        voxel_kata::play::stay(&mut m);
        let turn = glam::DQuat::from_rotation_z(f64::to_radians(tilt));
        let bones = m.body.bones.len();
        for t in m.turns.iter_mut().step_by(bones) {
            *t = turn * *t;
        }
        let mut clip = crate::kata::motion_clip(rig, &m, Vec::new()).0;
        if name != "tread_water" {
            clip.speed = Some(SWIM_PACE);
        }
        rig.clips.insert(name.into(), clip);
    }
}

/// The speed the strokes are made for, m/s: a swimmer's usual one.
const SWIM_PACE: f64 = 2.6;

/// Gives a rig that has a person's joints but no swimming of its own the
/// built-in person's: characters made before there was any swim too. False
/// if it swims already, was told not to ([`Rig::swims`]) or is no person.
pub fn lend_swimming(to: &mut Rig) -> bool {
    if to.swims == Some(false) || SWIM_CLIPS.iter().any(|c| to.clips.contains_key(*c)) {
        return false;
    }
    let same = |from: &Rig| {
        from.parts.iter().all(|p| {
            let up = |r: &Rig, n: &str| r.part_index(n).and_then(|i| r.parts[i].parent.clone());
            to.part_index(&p.name).is_some() && up(to, &p.name) == p.parent
        })
    };
    // A back that bends, or one piece from hips to neck.
    let Some(from) = [Some(rig()), crate::builtin_rig(crate::PLAYER_RIG)]
        .into_iter()
        .flatten()
        .find(same)
    else {
        return false;
    };
    let hip = |r: &Rig| r.part_index("hips").map_or(1.0, |i| r.parts[i].pivot[1]);
    let size = hip(to) / hip(&from).max(1e-6);
    for name in SWIM_CLIPS {
        let Some(mut clip) = from.clips.get(name).cloned() else { continue };
        for k in clip.tracks.values_mut().flatten() {
            k.pos = k.pos.map(|v| v * size);
        }
        to.clips.insert(name.into(), clip);
    }
    true
}

/// [`everyday`] clips made beforehand: making them takes a tenth of a
/// second, too long for the first moment of a game. The test
/// `baked_clips_are_up_to_date` checks them and writes them anew.
pub(crate) fn baked(text: &str) -> std::collections::BTreeMap<String, crate::Clip> {
    toml::from_str(text).unwrap_or_default()
}

/// The rig with its [`everyday`] clips.
pub fn rig() -> Rig {
    static R: OnceLock<Rig> = OnceLock::new();
    R.get_or_init(|| {
        let mut rig = bare();
        rig.clips = baked(include_str!("baked/human.toml"));
        rig
    })
    .clone()
}
