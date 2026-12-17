//! Rigs that come with the engine, so a character animates before anyone
//! has made one: a simple blocky person ("player").
//!
//! Their models are made here from boxes, at [`BUILTIN_DETAIL`] fine
//! voxels per world voxel, and named `@<rig>_<part>` so they never clash
//! with a project's prefabs.

use std::collections::BTreeMap;

use glam::IVec3;

use crate::{Clip, ClipEvent, Ease, Key, Part, Rig};

/// The rig every player uses unless a project gives them another.
pub const PLAYER_RIG: &str = "player";

/// Fine voxels per 6.25 cm world voxel edge in built-in models
/// (2 gives 3.125 cm voxels).
pub const BUILTIN_DETAIL: u8 = 2;

/// Edge of one built-in model voxel, metres.
pub const BUILTIN_VOXEL_M: f64 = 0.0625 / BUILTIN_DETAIL as f64;

// Materials (voxel-core's built-in ids; kept as numbers so this crate
// needs no engine dependency).
const SKIN: u16 = 5; // sand
const DARK: u16 = 6; // bark
const PANTS: u16 = 10; // concrete
const SHIRT: u16 = 13; // brick_red

/// Is this a built-in rig or model name?
pub fn is_builtin(name: &str) -> bool {
    name == PLAYER_RIG || name.starts_with('@')
}

/// A built-in rig by name.
pub fn builtin_rig(name: &str) -> Option<Rig> {
    (name == PLAYER_RIG).then(player)
}

/// All built-in part models: name, size in fine voxels, voxels (x
/// fastest, then y, then z; 0 is air).
pub fn builtin_models() -> Vec<(String, IVec3, Vec<u16>)> {
    // Sizes in voxels of BUILTIN_VOXEL_M (3.125 cm).
    vec![
        model("@player_torso", IVec3::new(7, 19, 13), |x, y, _z, s| {
            if y < 2 {
                DARK // belt
            } else if y >= s.y - 2 && x > 0 && x < s.x - 1 {
                SKIN // neck line
            } else {
                SHIRT
            }
        }),
        model("@player_head", IVec3::new(9, 9, 9), |x, y, z, s| {
            // Eyes on the front (+x) face, hair on top and at the back.
            let eye = x == s.x - 1 && y == 5 && (z == 2 || z == 6);
            if eye || y >= s.y - 2 || (x == 0 && y >= 3) { DARK } else { SKIN }
        }),
        model("@player_arm_l", IVec3::new(4, 19, 4), arm),
        model("@player_arm_r", IVec3::new(4, 19, 4), arm),
        model("@player_leg_l", IVec3::new(5, 26, 5), leg),
        model("@player_leg_r", IVec3::new(5, 26, 5), leg),
    ]
}

fn arm(_x: i32, y: i32, _z: i32, _s: IVec3) -> u16 {
    if y < 4 { SKIN } else { SHIRT }
}

fn leg(x: i32, y: i32, _z: i32, s: IVec3) -> u16 {
    if y < 3 || (y < 5 && x == s.x - 1) { DARK } else { PANTS }
}

fn model(name: &str, size: IVec3, f: impl Fn(i32, i32, i32, IVec3) -> u16) -> (String, IVec3, Vec<u16>) {
    let mut v = Vec::with_capacity((size.x * size.y * size.z) as usize);
    for z in 0..size.z {
        for y in 0..size.y {
            for x in 0..size.x {
                v.push(f(x, y, z, size));
            }
        }
    }
    (name.to_string(), size, v)
}

fn part(name: &str, parent: Option<&str>, pivot: [f64; 3], offset: [f64; 3]) -> Part {
    Part {
        name: name.into(),
        model: format!("@player_{name}"),
        parent: parent.map(Into::into),
        pivot,
        offset,
    }
}

fn key(t: f64, rot: [f64; 3]) -> Key {
    Key {
        t,
        rot,
        pos: [0.0; 3],
        ease: Ease::Smooth,
    }
}

fn key_at(t: f64, rot: [f64; 3], pos: [f64; 3]) -> Key {
    Key {
        t,
        rot,
        pos,
        ease: Ease::Smooth,
    }
}

/// Swing about z (forward is +): a then b, half a cycle apart.
fn swing(length: f64, a: f64, b: f64) -> Vec<Key> {
    vec![key(0.0, [0.0, 0.0, a]), key(length / 2.0, [0.0, 0.0, b])]
}

fn clip(length: f64, looping: bool, tracks: Vec<(&str, Vec<Key>)>, events: Vec<(f64, &str)>) -> Clip {
    Clip {
        length,
        looping,
        tracks: tracks.into_iter().map(|(n, k)| (n.to_string(), k)).collect(),
        events: events.into_iter().map(|(t, n)| ClipEvent { t, name: n.into() }).collect(),
    }
}

/// A 1.75 m person facing +x; +z is their right.
fn player() -> Rig {
    let hip = 0.82;
    let parts = vec![
        part("torso", None, [0.0, hip, 0.0], [0.0, 0.3, 0.0]),
        part("head", Some("torso"), [0.0, 0.6, 0.0], [0.0, 0.15, 0.0]),
        part("arm_l", Some("torso"), [0.0, 0.55, -0.28], [0.0, -0.28, 0.0]),
        part("arm_r", Some("torso"), [0.0, 0.55, 0.28], [0.0, -0.28, 0.0]),
        part("leg_l", None, [0.0, hip, -0.1], [0.0, -0.41, 0.0]),
        part("leg_r", None, [0.0, hip, 0.1], [0.0, -0.41, 0.0]),
    ];
    let mut clips = BTreeMap::new();

    // Breathing: a slow rise of the chest and a little arm sway.
    clips.insert(
        "idle".into(),
        clip(
            2.4,
            true,
            vec![
                ("torso", vec![key(0.0, [0.0; 3]), key_at(1.2, [0.0, 0.0, 0.0], [0.0, 0.012, 0.0])]),
                ("head", vec![key(0.0, [0.0, -3.0, 0.0]), key(1.2, [0.0, 3.0, 0.0])]),
                ("arm_l", vec![key(0.0, [4.0, 0.0, 2.0]), key(1.2, [6.0, 0.0, -2.0])]),
                ("arm_r", vec![key(0.0, [-4.0, 0.0, -2.0]), key(1.2, [-6.0, 0.0, 2.0])]),
            ],
            vec![],
        ),
    );

    // Walking (about 4 m/s): legs and opposite arms swing, the body bobs
    // twice per cycle.
    let w = 0.8;
    let bob = |l: f64, h: f64| {
        vec![
            key_at(0.0, [0.0; 3], [0.0, 0.0, 0.0]),
            key_at(l / 4.0, [0.0; 3], [0.0, h, 0.0]),
            key_at(l / 2.0, [0.0; 3], [0.0, 0.0, 0.0]),
            key_at(l * 0.75, [0.0; 3], [0.0, h, 0.0]),
        ]
    };
    clips.insert(
        "walk".into(),
        clip(
            w,
            true,
            vec![
                ("leg_l", swing(w, 28.0, -28.0)),
                ("leg_r", swing(w, -28.0, 28.0)),
                ("arm_l", swing(w, -22.0, 22.0)),
                ("arm_r", swing(w, 22.0, -22.0)),
                ("torso", bob(w, 0.03)),
            ],
            vec![(0.0, "step"), (w / 2.0, "step")],
        ),
    );

    // Running: wider swings, leaning forward, bent arms held higher.
    let r = 0.5;
    let mut lean = bob(r, 0.06);
    for k in &mut lean {
        k.rot = [0.0, 0.0, -12.0];
    }
    clips.insert(
        "run".into(),
        clip(
            r,
            true,
            vec![
                ("leg_l", swing(r, 45.0, -45.0)),
                ("leg_r", swing(r, -45.0, 45.0)),
                ("arm_l", swing(r, -50.0, 40.0)),
                ("arm_r", swing(r, 40.0, -50.0)),
                ("torso", lean),
            ],
            vec![(0.0, "step"), (r / 2.0, "step")],
        ),
    );

    // Take-off: one knee up, arms thrown up and out (held to the end).
    clips.insert(
        "jump".into(),
        clip(
            0.3,
            false,
            vec![
                ("leg_l", vec![key(0.0, [0.0; 3]), key(0.3, [0.0, 0.0, 35.0])]),
                ("leg_r", vec![key(0.0, [0.0; 3]), key(0.3, [0.0, 0.0, -10.0])]),
                ("arm_l", vec![key(0.0, [0.0; 3]), key(0.3, [40.0, 0.0, 30.0])]),
                ("arm_r", vec![key(0.0, [0.0; 3]), key(0.3, [-40.0, 0.0, 30.0])]),
            ],
            vec![(0.0, "jump")],
        ),
    );

    // Falling: arms out for balance, legs paddling a little.
    clips.insert(
        "fall".into(),
        clip(
            0.8,
            true,
            vec![
                ("arm_l", vec![key(0.0, [70.0, 0.0, 10.0]), key(0.4, [80.0, 0.0, -10.0])]),
                ("arm_r", vec![key(0.0, [-70.0, 0.0, -10.0]), key(0.4, [-80.0, 0.0, 10.0])]),
                ("leg_l", swing(0.8, 15.0, -5.0)),
                ("leg_r", swing(0.8, -5.0, 15.0)),
            ],
            vec![],
        ),
    );

    Rig {
        description: "A simple person, 1.75 m, facing +x. Built into the engine.".into(),
        parts,
        clips,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_match_parts() {
        let models = builtin_models();
        let rig = builtin_rig(PLAYER_RIG).unwrap();
        for p in &rig.parts {
            let (_, size, v) = models.iter().find(|m| m.0 == p.model).expect(&p.model);
            assert_eq!(v.len() as i32, size.x * size.y * size.z);
            assert!(v.iter().all(|&m| m != 0));
        }
        assert!(is_builtin("@player_head") && is_builtin(PLAYER_RIG) && !is_builtin("knight"));
    }
}
