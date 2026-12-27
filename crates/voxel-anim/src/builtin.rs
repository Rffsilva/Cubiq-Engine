//! Rigs that come with the engine, so a character animates before anyone
//! has made one: a simple blocky person ("player").
//!
//! Their models are made here from boxes, at [`BUILTIN_DETAIL`] fine
//! voxels per world voxel, and named `@<rig>_<part>` so they never clash
//! with a project's prefabs.

use std::sync::OnceLock;

use glam::IVec3;

use crate::{Part, Rig};

/// The rig every player uses unless a project gives them another.
pub const PLAYER_RIG: &str = "player";

/// Fine voxels per 6.25 cm world voxel edge in built-in models
/// (4 gives 1.5625 cm voxels).
pub const BUILTIN_DETAIL: u8 = 4;

/// The unit people are measured in, metres.
pub(crate) const UNIT_M: f64 = 0.03125;
/// Model voxels along one [`UNIT_M`].
pub const FINE: i32 = 2;

/// Materials made for figures (voxel-core's built-in `FIGURE_*` ids; kept
/// as numbers so this crate needs no engine dependency). Never use the
/// world's: grass, leaves and roof tiles look like what they are.
pub(crate) mod mat {
    pub const SKIN: u16 = 21;
    pub const HAIR: u16 = 22;
    pub const HAIR_DARK: u16 = 23;
    pub const HAIR_WHITE: u16 = 24;
    pub const EYES: u16 = 25;
    pub const LEATHER: u16 = 26;
    pub const RED: u16 = 27;
    pub const GREY: u16 = 28;
    pub const GREEN: u16 = 29;
    pub const BROWN: u16 = 30;
    pub const BLACK: u16 = 31;
    pub const ORANGE: u16 = 32;
    pub const BLUE: u16 = 33;
    pub const SAND: u16 = 34;
    pub const FUR: u16 = 35;
    pub const FUR_DARK: u16 = 36;
    pub const WHITE: u16 = 38;
    pub const IRIS: u16 = 39;
    pub const LIP: u16 = 40;
}
use crate::figure::{Cap, Head, head, inside};
use mat::*;

/// What a built-in look wears.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub shirt: u16,
    pub trousers: u16,
    pub hair: u16,
    pub skin: u16,
    /// Belt and boots.
    pub leather: u16,
    /// `hair` is a cap.
    pub cap: bool,
}

const fn look(shirt: u16, trousers: u16, hair: u16) -> Look {
    Look {
        shirt,
        trousers,
        hair,
        skin: SKIN,
        leather: LEATHER,
        cap: false,
    }
}

/// Built-in people: the same body and clips as "player", dressed
/// differently, so a crowd is not all one person. Rig name, what they
/// look like, and what they are made of.
pub const LOOKS: &[(&str, &str, Look)] = &[
    (PLAYER_RIG, "red shirt, grey trousers, brown hair", look(RED, GREY, HAIR)),
    (
        "person_green",
        "dark green coat, brown trousers, white hair",
        look(GREEN, BROWN, HAIR_WHITE),
    ),
    (
        "person_dark",
        "black work shirt, brown trousers, dark hair",
        look(BLACK, BROWN, HAIR_DARK),
    ),
    (
        "person_orange",
        "orange coat, earth-brown trousers, green hat",
        Look {
            cap: true,
            ..look(ORANGE, BROWN, GREEN)
        },
    ),
    (
        "person_blue",
        "blue-grey shirt, sand trousers, dark hair",
        look(BLUE, SAND, HAIR_DARK),
    ),
    (
        "beast_grey",
        "grey fur all over, for animals and monsters",
        Look {
            shirt: FUR,
            trousers: FUR,
            hair: FUR_DARK,
            skin: FUR,
            leather: FUR_DARK,
            cap: false,
        },
    ),
];

/// Is this a built-in rig or model name?
pub fn is_builtin(name: &str) -> bool {
    name.starts_with('@') || name == crate::human::HUMAN_RIG || LOOKS.iter().any(|l| l.0 == name)
}

/// Names of the built-in rigs.
pub fn builtin_rig_names() -> impl Iterator<Item = &'static str> {
    LOOKS.iter().map(|l| l.0).chain([crate::human::HUMAN_RIG])
}

/// A built-in rig by name.
pub fn builtin_rig(name: &str) -> Option<Rig> {
    if name == crate::human::HUMAN_RIG {
        return Some(crate::human::rig());
    }
    let look = LOOKS.iter().find(|l| l.0 == name)?;
    let mut rig = person(|part| piece(name, part));
    if name != PLAYER_RIG {
        rig.description = format!("{} Dressed in: {}.", rig.description, look.1);
    }
    Some(rig)
}

/// All built-in part models: name, size in fine voxels, voxels (x
/// fastest, then y, then z; 0 is air).
pub fn builtin_models() -> Vec<(String, IVec3, Vec<u16>)> {
    LOOKS
        .iter()
        .flat_map(|(name, _, m)| person_models(name, *m))
        .chain(crate::human::models())
        .collect()
}

/// One piece of a person's body, cut from a model of a whole limb or trunk.
pub struct Cut {
    pub part: &'static str,
    /// The whole it is cut from: "torso", "arm" or "leg".
    pub whole: &'static str,
    /// Its layers of 3.125 cm, counted from the bottom of the whole.
    /// Neighbours share one, so that a bent joint shows no gap.
    pub layers: std::ops::Range<i32>,
    /// The same units added in front (a foot is longer than a leg is thick).
    pub front: i32,
    parent: Option<&'static str>,
    /// The joint, metres above the floor and to the right.
    joint: [f64; 2],
}

const fn cut(part: &'static str, whole: &'static str, layers: std::ops::Range<i32>, parent: Option<&'static str>, joint: [f64; 2]) -> Cut {
    Cut {
        part,
        whole,
        layers,
        front: 0,
        parent,
        joint,
    }
}

/// Where the whole trunk, arm and leg of a person sit: bottom, and middle to
/// the right. The arm and leg are the right ones.
const WHOLES: [(&str, f64, f64); 3] = [("torso", 0.823, 0.0), ("arm", 0.793, 0.28), ("leg", 0.004, 0.1)];

/// The body of the built-in people: a trunk of three pieces, and arms and
/// legs with elbows, wrists, knees and ankles. "arm", "leg" and what hangs
/// on them stand for both sides.
pub const PERSON: [Cut; 9] = [
    cut("hips", "torso", 0..6, None, [HIP, 0.0]),
    cut("belly", "torso", 5..11, Some("hips"), [0.98, 0.0]),
    cut("torso", "torso", 10..19, Some("belly"), [1.15, 0.0]),
    cut("arm", "arm", 10..19, Some("torso"), [1.37, 0.28]),
    cut("elbow", "arm", 3..11, Some("arm"), [1.12, 0.28]),
    cut("hand", "arm", 0..4, Some("elbow"), [0.918, 0.28]),
    cut("leg", "leg", 13..26, Some("hips"), [HIP, 0.1]),
    cut("knee", "leg", 3..14, Some("leg"), [0.426, 0.1]),
    Cut {
        front: 3,
        ..cut("foot", "leg", 0..4, Some("knee"), [0.1, 0.1])
    },
];

const HIP: f64 = 0.82;

/// One piece cut from the voxels of its whole (x fastest, then y, then z).
/// What is added in front is as high as a shoe, not as the ankle.
pub fn cut_model<T: Copy + Default>(c: &Cut, size: IVec3, whole: &[T]) -> (IVec3, Vec<T>) {
    let layers = c.layers.start * FINE..c.layers.end * FINE;
    let s = IVec3::new(size.x + c.front * FINE, layers.end - layers.start, size.z);
    let mut out = Vec::with_capacity((s.x * s.y * s.z) as usize);
    for z in 0..s.z {
        for y in layers.clone() {
            for x in 0..s.x {
                let shoe = y < 5 && (x < s.x - 1 || y < 4 && z > 0 && z < s.z - 1);
                out.push(if x < size.x - 1 {
                    whole[(x + size.x * (y + size.y * z)) as usize]
                } else if c.front == 0 {
                    whole[(size.x - 1 + size.x * (y + size.y * z)) as usize]
                } else if shoe {
                    // As it is behind the rounded edge.
                    whole[(size.x - 2 + size.x * (y + size.y * z)) as usize]
                } else {
                    T::default()
                });
            }
        }
    }
    (s, out)
}

/// The jointed person's rig, 1.75 m, facing +x (+z is their right), with
/// parts named by `model` and the clips characters play by themselves.
pub fn person(model: impl Fn(&str) -> String) -> Rig {
    static BODY: OnceLock<Rig> = OnceLock::new();
    let mut rig = BODY
        .get_or_init(|| {
            let round = |v: [f64; 3]| v.map(|x| (x * 1e4).round() / 1e4);
            let mut parts: Vec<Part> = Vec::new();
            let mut add = |c: &Cut, side: &str, z: f64| {
                let (_, bottom, middle) = *WHOLES.iter().find(|w| w.0 == c.whole).unwrap();
                let up = PERSON.iter().find(|p| Some(p.part) == c.parent);
                let joint = [0.0, c.joint[0], c.joint[1] * z];
                let from = up.map_or([0.0; 3], |p| [0.0, p.joint[0], p.joint[1] * z]);
                let centre = [
                    c.front as f64 / 2.0 * UNIT_M,
                    bottom + (c.layers.start + c.layers.end) as f64 / 2.0 * UNIT_M,
                    middle * z,
                ];
                let less = |a: [f64; 3], b: [f64; 3]| round([a[0] - b[0], a[1] - b[1], a[2] - b[2]]);
                let name = format!("{}{side}", c.part);
                let parent = c.parent.map(|p| {
                    let one = up.is_some_and(|u| u.whole == "torso");
                    if one { p.to_string() } else { format!("{p}{side}") }
                });
                parts.push(Part {
                    model: String::new(),
                    parent,
                    pivot: less(joint, from),
                    offset: less(centre, joint),
                    carry: match c.part {
                        // The middle of the whole trunk, as ever.
                        "torso" => Some([0.0, round([1.12 - c.joint[0]; 3])[0], 0.0]),
                        _ => crate::human::limb_carry(&name),
                    },
                    name,
                });
            };
            for c in PERSON.iter().filter(|c| c.whole == "torso") {
                add(c, "", 1.0);
            }
            for (side, z) in [("_l", -1.0), ("_r", 1.0)] {
                for c in PERSON.iter().filter(|c| c.whole != "torso") {
                    add(c, side, z);
                }
            }
            parts.insert(
                3,
                Part {
                    name: "head".into(),
                    model: String::new(),
                    parent: Some("torso".into()),
                    pivot: [0.0, 0.258, 0.0],
                    offset: [0.0, 0.15, 0.0],
                    carry: None,
                },
            );
            Rig {
                description: "A simple person with elbows, knees, wrists and ankles, 1.75 m, facing +x. Built into the engine.".into(),
                smooth: None,
                swims: None,
                layers: Vec::new(),
                grips: Vec::new(),
                parts,
                clips: crate::human::baked(include_str!("baked/person.toml")),
            }
        })
        .clone();
    for p in &mut rig.parts {
        p.model = model(&p.name);
    }
    rig
}

/// The models of one built-in look: the pieces of its body, and the whole
/// trunk, arms and legs that projects made before there were joints use.
fn person_models(rig: &str, look: Look) -> Vec<(String, IVec3, Vec<u16>)> {
    let mut out = whole_models(rig, look);
    for c in &PERSON {
        let sides: &[&str] = if c.whole == "torso" { &[""] } else { &["_l", "_r"] };
        for side in sides {
            let (_, size, v) = out.iter().find(|m| m.0 == format!("@{rig}_{}{side}", c.whole)).unwrap();
            let (size, v) = cut_model(c, *size, v);
            out.push((piece(rig, &format!("{}{side}", c.part)), size, v));
        }
    }
    out
}

/// The model of a part of a built-in look.
fn piece(rig: &str, part: &str) -> String {
    match part {
        "head" => format!("@{rig}_head"),
        _ => format!("@{rig}_{part}_piece"),
    }
}

fn whole_models(rig: &str, look: Look) -> Vec<(String, IVec3, Vec<u16>)> {
    let Look {
        shirt,
        trousers,
        hair,
        skin,
        leather,
        cap,
    } = look;
    let n = |part: &str| format!("@{rig}_{part}");
    let fur = shirt == FUR;
    let arm = move |x: i32, y: i32, z: i32, s: IVec3| match () {
        _ if !inside(IVec3::new(x, y, z), s, 1, 1) => 0,
        _ if y < 8 => skin,
        _ => shirt,
    };
    let leg = move |x: i32, y: i32, z: i32, s: IVec3| match () {
        _ if !inside(IVec3::new(x, y, z), s, 1, 0) => 0,
        _ if y < 1 && !fur => EYES, // sole
        _ if y < 8 => leather,
        _ => trousers,
    };
    // Sizes in voxels of 1.5625 cm.
    vec![
        model(&n("torso"), IVec3::new(14, 38, 26), |x, y, z, s| {
            let side = if z >= s.z / 2 { z - s.z / 2 } else { s.z / 2 - 1 - z };
            if !inside(IVec3::new(x, y + s.y, z), IVec3::new(s.x, s.y * 2, s.z), 2, 2) {
                0
            } else if y < 3 {
                if x == s.x - 1 && side < 2 && !fur { SAND } else { leather } // belt and buckle
            } else if y >= s.y - 2 && side < 6 && x > 1 {
                skin // neck line
            } else {
                shirt
            }
        }),
        (n("head"), IVec3::splat(crate::figure::HEAD), {
            let colours = Head {
                skin,
                hair,
                brow: if cap { HAIR_DARK } else { hair },
                white: WHITE,
                iris: if fur { ORANGE } else { IRIS },
                dark: EYES,
                lip: if fur { FUR_DARK } else { LIP },
                cap: if cap { Cap::Knitted } else { Cap::Hair },
            };
            head(&colours, 0)
        }),
        model(&n("arm_l"), IVec3::new(8, 38, 8), arm),
        model(&n("arm_r"), IVec3::new(8, 38, 8), arm),
        model(&n("leg_l"), IVec3::new(10, 52, 10), leg),
        model(&n("leg_r"), IVec3::new(10, 52, 10), leg),
    ]
}

pub(crate) fn model(name: &str, size: IVec3, f: impl Fn(i32, i32, i32, IVec3) -> u16) -> (String, IVec3, Vec<u16>) {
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
            assert!(v.iter().filter(|m| **m != 0).count() * 5 > v.len() * 4, "{}", p.model);
        }
        assert!(is_builtin("@player_head") && is_builtin(PLAYER_RIG) && !is_builtin("knight"));
        // Every look has all its parts, and they differ from the player's.
        for (name, ..) in LOOKS {
            let rig = builtin_rig(name).unwrap();
            for p in &rig.parts {
                assert!(models.iter().any(|m| m.0 == p.model), "{name}: {}", p.model);
            }
            if *name != PLAYER_RIG {
                let torso = |r: &str| models.iter().find(|m| m.0 == format!("@{r}_torso_piece")).unwrap().2.clone();
                assert_ne!(torso(name), torso(PLAYER_RIG), "{name}");
            }
        }
    }
}
