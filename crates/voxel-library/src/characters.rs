//! Characters: villagers, a knight, a wizard, a guard, a skeleton, and
//! animals, each a rig of voxel parts with idle, walk
//! and run clips that play by themselves, plus an action clip a script
//! can play (wave, attack, cast, eat).
//!
//! People use the engine's person body (1.75 m, facing +x, +z is their
//! right) so they move like players, and are drawn in its style: plain
//! boxes in 1.6 cm voxels. Animals have voxels of 3.1 cm.

use std::collections::BTreeMap;

use glam::IVec3;
use voxel_anim::builtin::{FINE, PERSON, cut_model, person as person_rig};
use voxel_anim::figure::{Cap, HEAD, Head, head as figure_head, inside};
use voxel_anim::{Clip, ClipEvent, Ease, Key, Part, Rig};

use crate::CharacterAsset;
use crate::c::*;
use crate::grid::{Grid, noise};

/// The unit characters are measured in, metres: a voxel of an animal, two of
/// a person.
const V: f64 = 0.03125;

/// Name, description, tags.
pub const LIST: &[(&str, &str, &[&str])] = &[
    (
        "villager_farmer",
        "A farmer in a straw hat and green shirt. Action clip: wave.",
        &["person", "villager", "farm"],
    ),
    (
        "villager_baker",
        "A baker in a white apron with blond hair. Action clip: wave.",
        &["person", "villager", "market"],
    ),
    (
        "villager_merchant",
        "A merchant in a purple coat with gold trim. Action clip: wave.",
        &["person", "villager", "market"],
    ),
    (
        "knight",
        "A knight in iron armour and a closed helmet. Action clip: attack.",
        &["person", "warrior", "castle"],
    ),
    (
        "guard",
        "A town guard: red tabard over mail, iron cap. Action clip: attack.",
        &["person", "warrior", "village"],
    ),
    (
        "wizard",
        "A wizard in a tall purple hat with a white beard. Action clip: cast.",
        &["person", "magic"],
    ),
    (
        "skeleton",
        "A walking skeleton, for enemies. Action clip: attack.",
        &["enemy", "spooky", "dungeon"],
    ),
    (
        "wolf",
        "A grey wolf, 0.75 m long. Action clip: attack (a bite).",
        &["animal", "enemy", "forest"],
    ),
    ("dog", "A brown dog. Action clip: attack (a bite).", &["animal", "pet", "village"]),
    ("pig", "A pink pig. Action clip: eat.", &["animal", "farm"]),
    ("sheep", "A woolly sheep. Action clip: eat.", &["animal", "farm"]),
    ("cow", "A black and white cow with horns. Action clip: eat.", &["animal", "farm"]),
    (
        "chicken",
        "A chicken that bobs its head. Action clip: eat (pecks).",
        &["animal", "farm", "bird"],
    ),
    (
        "slime",
        "A bouncing green slime, for enemies. Action clip: attack (a pounce).",
        &["enemy", "monster", "dungeon"],
    ),
];

pub fn make(name: &str) -> Option<CharacterAsset> {
    let asset = match name {
        "villager_farmer" => person(
            name,
            Outfit {
                shirt: GREEN,
                trim: GREEN_D,
                pants: BROWN,
                hair: HAIR,
                hat: Hat::Straw,
                ..Outfit::default()
            },
            Action::Wave,
        ),
        "villager_baker" => person(
            name,
            Outfit {
                shirt: BLUE,
                trim: PAPER,
                pants: STONE_D,
                hair: HAIR_B,
                apron: true,
                ..Outfit::default()
            },
            Action::Wave,
        ),
        "villager_merchant" => person(
            name,
            Outfit {
                shirt: PURPLE,
                trim: GOLD,
                pants: BLACK,
                hair: HAIR,
                skin: SKIN_D,
                ..Outfit::default()
            },
            Action::Wave,
        ),
        "knight" => person(
            name,
            Outfit {
                shirt: IRON,
                trim: GOLD,
                pants: IRON,
                boots: IRON,
                hair: HAIR,
                hat: Hat::Helmet,
                armour: true,
                ..Outfit::default()
            },
            Action::Attack,
        ),
        "guard" => person(
            name,
            Outfit {
                shirt: IRON,
                trim: RED,
                pants: WOOD_D,
                hair: HAIR_B,
                hat: Hat::Cap,
                tabard: true,
                ..Outfit::default()
            },
            Action::Attack,
        ),
        "wizard" => person(
            name,
            Outfit {
                shirt: PURPLE,
                trim: MAGIC,
                pants: PURPLE,
                boots: WOOD_D,
                hair: WHITE,
                hat: Hat::Wizard,
                beard: true,
                ..Outfit::default()
            },
            Action::Cast,
        ),
        "skeleton" => person(
            name,
            Outfit {
                shirt: BONE,
                trim: BLACK,
                pants: BONE,
                boots: BONE,
                hair: BONE,
                skin: BONE,
                skeleton: true,
                ..Outfit::default()
            },
            Action::Attack,
        ),
        "wolf" => quad(
            name,
            &Quad {
                body: [24, 11, 10],
                head: [11, 9, 8],
                leg: [4, 11, 4],
                tail: Some([12, 3, 3]),
                fur: FUR_G,
                belly: FUR_W,
                accent: FUR_D,
                ears: Ears::Pointy,
                snout: 4,
                horns: false,
                wool: false,
                spots: false,
            },
            Action::Bite,
        ),
        "dog" => quad(
            name,
            &Quad {
                body: [20, 9, 8],
                head: [10, 8, 7],
                leg: [3, 9, 3],
                tail: Some([8, 2, 2]),
                fur: FUR_B,
                belly: FUR_W,
                accent: FUR_D,
                ears: Ears::Floppy,
                snout: 3,
                horns: false,
                wool: false,
                spots: false,
            },
            Action::Bite,
        ),
        "pig" => quad(
            name,
            &Quad {
                body: [20, 12, 12],
                head: [9, 9, 9],
                leg: [4, 6, 4],
                tail: Some([3, 3, 2]),
                fur: PINK,
                belly: PINK,
                accent: RED,
                ears: Ears::Floppy,
                snout: 2,
                horns: false,
                wool: false,
                spots: false,
            },
            Action::Eat,
        ),
        "sheep" => quad(
            name,
            &Quad {
                body: [22, 14, 14],
                head: [9, 9, 7],
                leg: [3, 9, 3],
                tail: Some([3, 3, 3]),
                fur: WHITE,
                belly: WHITE,
                accent: BLACK,
                ears: Ears::Floppy,
                snout: 2,
                horns: false,
                wool: true,
                spots: false,
            },
            Action::Eat,
        ),
        "cow" => quad(
            name,
            &Quad {
                body: [36, 18, 16],
                head: [13, 12, 11],
                leg: [5, 16, 5],
                tail: Some([3, 14, 3]),
                fur: WHITE,
                belly: PINK,
                accent: BLACK,
                ears: Ears::Floppy,
                snout: 4,
                horns: true,
                wool: false,
                spots: true,
            },
            Action::Eat,
        ),
        "chicken" => chicken(name),
        "slime" => slime(name),
        _ => return None,
    };
    Some(asset)
}

// ------------------------------------------------------------ helpers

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

/// Swing about z (forward and back): a at the start, b half way.
fn swing(length: f64, a: f64, b: f64) -> Vec<Key> {
    vec![
        key(0.0, [0.0, 0.0, a]),
        key(length / 2.0, [0.0, 0.0, b]),
        key(length, [0.0, 0.0, a]),
    ]
}

fn clip(length: f64, looping: bool, tracks: Vec<(&str, Vec<Key>)>, events: Vec<(f64, &str)>) -> Clip {
    Clip {
        length,
        looping,
        tracks: tracks.into_iter().map(|(n, k)| (n.to_string(), k)).collect(),
        events: events.into_iter().map(|(t, n)| ClipEvent::new(t, n)).collect(),
        speed: None,
    }
}

fn part(rig: &str, name: &str, parent: Option<&str>, pivot: [f64; 3], offset: [f64; 3]) -> Part {
    Part {
        name: name.into(),
        model: format!("{rig}_{name}"),
        parent: parent.map(Into::into),
        pivot,
        offset,
        carry: None,
    }
}

fn model(size: [i32; 3], f: impl Fn(i32, i32, i32) -> u8) -> Grid {
    let mut g = Grid::new(size[0], size[1], size[2]);
    g.each(|x, y, z, _| f(x, y, z));
    g
}

/// Metres of `n` voxels.
fn m(n: i32) -> f64 {
    n as f64 * V
}

// ------------------------------------------------------------ people

#[derive(Clone, Copy, PartialEq)]
enum Hat {
    None,
    Straw,
    Helmet,
    Cap,
    Wizard,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Wave,
    Attack,
    Cast,
    Bite,
    Eat,
}

#[derive(Clone, Copy)]
struct Outfit {
    shirt: u8,
    trim: u8,
    pants: u8,
    boots: u8,
    hair: u8,
    skin: u8,
    hat: Hat,
    beard: bool,
    apron: bool,
    armour: bool,
    tabard: bool,
    skeleton: bool,
}

impl Default for Outfit {
    fn default() -> Self {
        Self {
            shirt: RED,
            trim: WOOD_D,
            pants: STONE_D,
            boots: WOOD_D,
            hair: HAIR,
            skin: SKIN,
            hat: Hat::None,
            beard: false,
            apron: false,
            armour: false,
            tabard: false,
            skeleton: false,
        }
    }
}

fn person(name: &str, o: Outfit, action: Action) -> CharacterAsset {
    let mut rig = person_rig(|part| format!("{name}_{part}"));
    let desc = LIST.iter().find(|l| l.0 == name).map_or("", |l| l.1);
    rig.description = format!("{desc} 1.75 m, facing +x. From the engine's starter library.");
    let mut parts = vec![(format!("{name}_head"), head(&o))];
    for c in &PERSON {
        let (whole, sides): (Grid, &[&str]) = match c.whole {
            "torso" => (torso(&o), &[""]),
            "arm" => (arm(&o), &["_l", "_r"]),
            _ => (leg(&o), &["_l", "_r"]),
        };
        let (size, voxels) = cut_model(c, whole.size, &whole.voxels);
        for side in sides {
            let mut g = Grid::new(size.x, size.y, size.z);
            g.voxels.clone_from(&voxels);
            parts.push((format!("{name}_{}{side}", c.part), g));
        }
    }
    // The head is 9 voxels, its centre 0.15 m above the neck.
    let head_top = 0.15 + m(9) / 2.0;
    // Grids of [`FINE`] voxels to the unit.
    let hat = match o.hat {
        Hat::None => None,
        Hat::Straw => {
            let mut g = Grid::new(30, 12, 30);
            g.cyl_y(15.0, 15.0, 14.8, 0, 2, THATCH);
            g.cyl_y(15.0, 15.0, 10.4, 2, 9, THATCH);
            g.cyl_y(15.0, 15.0, 9.0, 9, 11, THATCH);
            g.cyl_y(15.0, 15.0, 10.6, 2, 4, RED);
            g.paint(|x, _, z, c| {
                // Rings of plaited straw.
                let r = (x as f32 - 14.5).hypot(z as f32 - 14.5) as i32;
                if c == THATCH && r % 3 == 0 { ROPE } else { c }
            });
            Some((g, head_top - m(3) + m(6) / 2.0))
        }
        Hat::Wizard => {
            let mut g = Grid::new(30, 36, 30);
            g.cyl_y(15.0, 15.0, 14.8, 0, 2, PURPLE);
            g.cone_y(15.0, 15.0, 10.8, 1.0, 2, 36, PURPLE);
            g.cyl_y(15.0, 15.0, 10.9, 2, 5, GOLD);
            g.paint(|x, y, z, c| {
                if c == PURPLE && y > 6 && noise(x / 3, y / 3, z / 3, 5) < 0.06 {
                    SPARK
                } else {
                    c
                }
            });
            Some((g, head_top - m(3) + m(18) / 2.0))
        }
        Hat::Helmet => {
            let size = IVec3::new(22, 24, 22);
            let mut g = model(size.to_array(), |x, y, z| {
                let c = IVec3::new(x, y, z);
                let hollow = (2..20).contains(&x) && y < 20 && (2..20).contains(&z);
                if hollow || !inside(c + IVec3::Y * 3, IVec3::new(22, 25, 22), 2, 2) {
                    0
                } else {
                    IRON
                }
            });
            // Slits to see and breathe through, edged with gold, and a crest.
            g.fill([20, 10, 3], [22, 14, 19], 0);
            g.fill([20, 14, 2], [22, 15, 20], GOLD);
            for z in [6, 9, 12, 15] {
                g.fill([20, 4, z], [22, 8, z + 1], 0);
            }
            g.fill([5, 22, 10], [17, 24, 12], GOLD);
            Some((g, 0.15 + m(1)))
        }
        Hat::Cap => {
            let mut g = Grid::new(22, 10, 22);
            g.ball([11.0, 1.0, 11.0], [11.0, 9.0, 11.0], IRON);
            g.shape([0, 0, 0], [22, 2, 22], STONE_D, |p| {
                (p.x - 11.0).abs().max((p.z - 11.0).abs()) < 11.0 && (p.x - 11.0).abs() + (p.z - 11.0).abs() < 20.0
            });
            Some((g, head_top - m(2) + m(5) / 2.0))
        }
    };
    if let Some((g, y)) = hat {
        rig.parts.push(part(name, "hat", Some("head"), [0.0, 0.0, 0.0], [0.0, y, 0.0]));
        parts.push((format!("{name}_hat"), g));
    }
    if o.beard {
        // On the lower face, around the mouth, to a point on the chest.
        let mut g = model([4, 18, 18], |x, y, z| {
            let side = if z >= 9 { z - 9 } else { 8 - z };
            let mouth = y == 15 && side < 3;
            if side < 3 + y * 3 / 8 && x < 2 + (y < 14) as i32 + (y < 10) as i32 && !mouth {
                WHITE
            } else {
                0
            }
        });
        g.fill([2, 16, 5], [3, 17, 13], WHITE);
        rig.parts.push(part(
            name,
            "beard",
            Some("head"),
            [0.0, 0.0, 0.0],
            [m(9) / 2.0 + m(1), 0.009 - m(3) / 2.0, 0.0],
        ));
        parts.push((format!("{name}_beard"), g));
    }
    add_action(&mut rig, action);
    CharacterAsset { rig, parts, detail: 4 }
}

/// Twice as fine: a sketch in units, drawn in voxels.
fn fine(g: &Grid) -> Grid {
    let s = g.size * FINE;
    model(s.to_array(), |x, y, z| g.get(x / FINE, y / FINE, z / FINE))
}

fn torso(o: &Outfit) -> Grid {
    if o.skeleton {
        // Spine and ribs with gaps.
        return fine(&model([7, 19, 13], |x, y, z| {
            let spine = z == 6 && x <= 1;
            let rib = y >= 6 && y % 3 == 0;
            let pelvis = y < 4;
            if spine || rib || pelvis || y >= 17 { BONE } else { 0 }
        }));
    }
    let s = IVec3::new(7, 19, 13) * FINE;
    model(s.to_array(), |x, y, z| {
        let side = if z >= s.z / 2 { z - s.z / 2 } else { s.z / 2 - 1 - z };
        let front = x == s.x - 1;
        if !inside(IVec3::new(x, y + s.y, z), IVec3::new(s.x, s.y * 2, s.z), 2, 2) {
            return 0;
        }
        if y < 3 {
            return if front && side < 2 { GOLD } else { o.trim };
        }
        if y >= s.y - 2 && x > 1 && side < 6 {
            return o.skin;
        }
        if o.armour {
            // A breastplate with a ridge, over plates at the waist.
            let edge = y >= s.y - 3 || y == 14 || (front && side >= 10);
            let line = y < 14 && y % 4 == 2;
            return if edge {
                o.trim
            } else if line || (front && side == 0) {
                STONE
            } else {
                IRON
            };
        }
        if o.tabard && (x == 0 || front) && side < 7 {
            let badge = (18..24).contains(&y) && side < 3 - (y - 21).abs().min(2);
            return if badge { GOLD } else { RED };
        }
        if o.apron && front && y < 28 && side < if y < 18 { 10 } else { 6 } {
            return WHITE;
        }
        if o.apron && front && y >= 28 && (4..6).contains(&side) {
            return WHITE; // its straps
        }
        // Buttons in a row, and a collar.
        if front && side == 0 && y % 7 == 4 && !o.apron {
            return o.trim;
        }
        if y >= s.y - 3 && side < 8 {
            return o.trim;
        }
        o.shirt
    })
}

fn head(o: &Outfit) -> Grid {
    if o.skeleton {
        let s = HEAD - 2;
        let skull = model([s; 3], |x, y, z| {
            let side = if z >= s / 2 { z - s / 2 } else { s / 2 - 1 - z };
            let front = x >= s - 2;
            let socket = (7..12).contains(&y) && (2..6).contains(&side) && !(y == 11 && side == 5);
            let nose = (5..7).contains(&y) && side < 1;
            let teeth = y == 3 || ((2..5).contains(&y) && side % 2 == 1);
            if !inside(IVec3::new(x, y, z), IVec3::splat(s), 2, 2) || (y < 3 && x < 6) {
                0
            } else if front && (socket || nose || (teeth && side < 6)) {
                BLACK
            } else {
                BONE
            }
        });
        // The jaw is narrower.
        return model(
            [s; 3],
            |x, y, z| if y < 5 && !(2..s - 2).contains(&z) { 0 } else { skull.get(x, y, z) },
        );
    }
    let light = o.skin == SKIN;
    let colours = Head {
        skin: o.skin,
        hair: o.hair,
        brow: o.hair,
        white: WHITE,
        iris: if light { BLUE } else { WOOD_D },
        dark: BLACK,
        lip: if light { SKIN_D } else { WOOD_D },
        cap: match o.hat {
            Hat::None => Cap::Hair,
            Hat::Helmet => Cap::Bare,
            _ => Cap::UnderHat,
        },
    };
    let mut g = Grid::new(HEAD, HEAD, HEAD);
    g.voxels = figure_head(&colours, 0);
    g
}

fn arm(o: &Outfit) -> Grid {
    if o.skeleton {
        return fine(&model([4, 19, 4], |x, y, z| {
            if (1..3).contains(&x) && (1..3).contains(&z) || y < 3 {
                BONE
            } else {
                0
            }
        }));
    }
    let s = IVec3::new(4, 19, 4) * FINE;
    model(s.to_array(), |x, y, z| {
        if !inside(IVec3::new(x, y, z), s, 1, 1) {
            0
        } else if y < 8 {
            if o.armour { IRON } else { o.skin }
        } else if y < 10 || (o.armour && y > 31) {
            o.trim
        } else {
            o.shirt
        }
    })
}

fn leg(o: &Outfit) -> Grid {
    if o.skeleton {
        return fine(&model([5, 26, 5], |x, y, z| {
            if (1..4).contains(&x) && (1..4).contains(&z) || y < 3 || y == 13 {
                BONE
            } else {
                0
            }
        }));
    }
    let s = IVec3::new(5, 26, 5) * FINE;
    model(s.to_array(), |x, y, z| {
        if !inside(IVec3::new(x, y, z), s, 1, 0) {
            0
        } else if y < 1 && !o.armour {
            BLACK // sole
        } else if y < 10 {
            o.boots
        } else if o.armour && (24..28).contains(&y) {
            o.trim
        } else {
            o.pants
        }
    })
}

fn add_action(rig: &mut Rig, action: Action) {
    let (name, source) = match action {
        Action::Wave => ("wave", include_str!("moves/wave.kata")),
        Action::Attack => ("attack", include_str!("moves/attack.kata")),
        Action::Cast => ("cast", include_str!("moves/cast.kata")),
        Action::Bite | Action::Eat => unreachable!("people do not bite"),
    };
    let c = voxel_anim::kata::from_source(rig, source).expect("a library movement");
    rig.clips.insert(name.into(), c);
}

// ------------------------------------------------------------ animals

#[derive(Clone, Copy, PartialEq)]
enum Ears {
    Pointy,
    Floppy,
}

/// A four-legged animal: sizes in voxels [along x, up, across].
struct Quad {
    body: [i32; 3],
    head: [i32; 3],
    leg: [i32; 3],
    tail: Option<[i32; 3]>,
    fur: u8,
    belly: u8,
    accent: u8,
    ears: Ears,
    /// Snout length in voxels.
    snout: i32,
    horns: bool,
    wool: bool,
    spots: bool,
}

fn quad(name: &str, q: &Quad, action: Action) -> CharacterAsset {
    let [bl, bh, bw] = q.body;
    let [hl, hh, hw] = q.head;
    let [lw, lh, ld] = q.leg;
    let body_y = m(lh) + m(bh) / 2.0 - m(1);
    let mut parts_list = vec![
        part(name, "body", None, [0.0, body_y, 0.0], [0.0, 0.0, 0.0]),
        part(
            name,
            "head",
            Some("body"),
            [m(bl) / 2.0, m(bh) * 0.25, 0.0],
            [m(hl) / 2.0 - m(2), m(hh) * 0.3, 0.0],
        ),
    ];
    let lx = m(bl) / 2.0 - m(lw);
    let lz = m(bw) / 2.0 - m(ld) / 2.0;
    for (leg, x, z) in [("leg_fl", lx, -lz), ("leg_fr", lx, lz), ("leg_bl", -lx, -lz), ("leg_br", -lx, lz)] {
        parts_list.push(part(name, leg, None, [x, m(lh), z], [0.0, -m(lh) / 2.0, 0.0]));
    }
    if let Some([tl, th, _]) = q.tail {
        let off = if th > tl {
            [-m(1), -m(th) / 2.0, 0.0]
        } else {
            [-m(tl) / 2.0, 0.0, 0.0]
        };
        parts_list.push(part(name, "tail", Some("body"), [-m(bl) / 2.0, m(bh) * 0.3, 0.0], off));
    }

    let body = model(q.body, |x, y, z| {
        if q.wool {
            return WOOL;
        }
        if y == 0 && (2..bw - 2).contains(&z) {
            return q.belly;
        }
        if q.spots && noise(x / 5, y / 4, z / 5, 17) < 0.35 {
            return BLACK;
        }
        if y == bh - 1 && q.fur == FUR_G {
            return q.accent;
        }
        q.fur
    });
    let mut head = model(q.head, |x, y, z| {
        let skull = x < hl - q.snout || (y < hh * 2 / 3 && (z >= hw / 4 && z < hw - hw / 4));
        if !skull {
            return 0;
        }
        let tip = x == hl - 1;
        if tip && y >= hh / 3 && y < hh * 2 / 3 && (z == hw / 2 - 1 || z == hw / 2) {
            return if q.fur == PINK { RED } else { BLACK };
        }
        let eye_x = hl - q.snout - 2;
        if (z == 0 || z == hw - 1) && (x == eye_x || x == eye_x - 1) && y == hh * 2 / 3 {
            return BLACK;
        }
        if q.wool && x < hl - q.snout && y >= hh - 2 {
            return WOOL;
        }
        if q.wool {
            q.accent
        } else if y == 0 && x >= hl - q.snout {
            q.belly
        } else {
            q.fur
        }
    });
    // Ears, and horns for cows.
    let mut head_big = Grid::new(hl, hh + 4, hw + 2);
    head_big.each(|x, y, z, _| {
        if y < hh && (1..=hw).contains(&z) {
            head.get(x, y, z - 1)
        } else {
            0
        }
    });
    let ear_x = (hl - q.snout - 4).max(0);
    for z in [1, hw] {
        match q.ears {
            Ears::Pointy => {
                head_big.fill([ear_x, hh, z], [ear_x + 2, hh + 3, z + 1], q.fur);
                head_big.set(ear_x, hh + 3, z, q.accent);
            }
            Ears::Floppy => {
                let side = if z == 1 { 0 } else { hw + 1 };
                head_big.fill(
                    [ear_x, hh - 4, side],
                    [ear_x + 3, hh, side + 1],
                    if q.wool { q.accent } else { q.fur },
                );
            }
        }
        if q.horns {
            let side = if z == 1 { 0 } else { hw + 1 };
            head_big.fill([ear_x + 3, hh, side], [ear_x + 4, hh + 4, side + 1], BONE);
        }
    }
    head = head_big;
    let leg = model(q.leg, |_, y, _| {
        if y < 2 {
            if q.wool { BLACK } else { q.accent }
        } else if q.wool {
            q.accent
        } else {
            q.fur
        }
    });
    let mut parts = vec![(format!("{name}_body"), body), (format!("{name}_head"), head)];
    // The head grid grew 4 up and 2 across: keep its face where it was.
    parts_list[1].offset[1] += m(2);
    for l in ["leg_fl", "leg_fr", "leg_bl", "leg_br"] {
        parts.push((format!("{name}_{l}"), leg.clone()));
    }
    if let Some(t) = q.tail {
        let g = model(t, |x, _, _| if x == 0 && t[0] > 4 { q.belly } else { q.fur });
        parts.push((format!("{name}_tail"), g));
    }

    let mut clips = BTreeMap::new();
    let has_tail = q.tail.is_some();
    let wag = |len: f64, deg: f64| {
        vec![
            key(0.0, [0.0, -deg, 0.0]),
            key(len / 2.0, [0.0, deg, 0.0]),
            key(len, [0.0, -deg, 0.0]),
        ]
    };
    let mut idle = vec![
        (
            "head",
            vec![
                key(0.0, [0.0, 0.0, 0.0]),
                key(1.0, [0.0, 8.0, -4.0]),
                key(2.0, [0.0, -6.0, 0.0]),
                key(3.0, [0.0; 3]),
            ],
        ),
        (
            "body",
            vec![
                key_at(0.0, [0.0; 3], [0.0; 3]),
                key_at(1.5, [0.0; 3], [0.0, 0.006, 0.0]),
                key_at(3.0, [0.0; 3], [0.0; 3]),
            ],
        ),
    ];
    if has_tail {
        idle.push(("tail", wag(1.0, 20.0)));
    }
    clips.insert("idle".to_string(), clip(3.0, true, idle, vec![]));
    for (clip_name, len, deg, bob) in [("walk", 0.7, 25.0, 0.015), ("run", 0.42, 40.0, 0.04)] {
        let mut tracks = if clip_name == "walk" {
            // Diagonal pairs move together.
            vec![
                ("leg_fl", swing(len, deg, -deg)),
                ("leg_br", swing(len, deg, -deg)),
                ("leg_fr", swing(len, -deg, deg)),
                ("leg_bl", swing(len, -deg, deg)),
            ]
        } else {
            // A gallop: front legs together, back legs together.
            vec![
                ("leg_fl", swing(len, deg, -deg)),
                ("leg_fr", swing(len, deg * 0.8, -deg * 0.8)),
                ("leg_bl", swing(len, -deg, deg)),
                ("leg_br", swing(len, -deg * 0.8, deg * 0.8)),
            ]
        };
        tracks.push((
            "body",
            vec![
                key_at(0.0, [0.0; 3], [0.0; 3]),
                key_at(len / 4.0, [0.0, 0.0, if clip_name == "run" { 6.0 } else { 0.0 }], [0.0, bob, 0.0]),
                key_at(len / 2.0, [0.0; 3], [0.0; 3]),
                key_at(len * 0.75, [0.0, 0.0, if clip_name == "run" { -6.0 } else { 0.0 }], [0.0, bob, 0.0]),
                key_at(len, [0.0; 3], [0.0; 3]),
            ],
        ));
        tracks.push((
            "head",
            vec![
                key(0.0, [0.0, 0.0, -3.0]),
                key(len / 2.0, [0.0, 0.0, 3.0]),
                key(len, [0.0, 0.0, -3.0]),
            ],
        ));
        if has_tail {
            tracks.push(("tail", wag(len, 15.0)));
        }
        clips.insert(
            clip_name.to_string(),
            clip(len, true, tracks, vec![(0.0, "step"), (len / 2.0, "step")]),
        );
    }
    let (aname, a) = match action {
        Action::Bite => (
            "attack",
            clip(
                0.5,
                false,
                vec![
                    (
                        "head",
                        vec![
                            key(0.0, [0.0; 3]),
                            key(0.15, [0.0, 0.0, 20.0]),
                            key_at(0.3, [0.0, 0.0, -15.0], [m(4), 0.0, 0.0]),
                            key(0.5, [0.0; 3]),
                        ],
                    ),
                    (
                        "body",
                        vec![
                            key_at(0.0, [0.0; 3], [0.0; 3]),
                            key_at(0.15, [0.0, 0.0, 5.0], [-m(2), 0.0, 0.0]),
                            key_at(0.3, [0.0, 0.0, -5.0], [m(3), 0.0, 0.0]),
                            key_at(0.5, [0.0; 3], [0.0; 3]),
                        ],
                    ),
                ],
                vec![(0.3, "hit")],
            ),
        ),
        _ => (
            "eat",
            clip(
                2.0,
                false,
                vec![(
                    "head",
                    vec![
                        key(0.0, [0.0; 3]),
                        key(0.4, [0.0, 0.0, -55.0]),
                        key(0.8, [0.0, 0.0, -48.0]),
                        key(1.2, [0.0, 0.0, -55.0]),
                        key(1.6, [0.0, 0.0, -48.0]),
                        key(2.0, [0.0; 3]),
                    ],
                )],
                vec![],
            ),
        ),
    };
    clips.insert(aname.to_string(), a);
    let desc = LIST.iter().find(|l| l.0 == name).map_or("", |l| l.1);
    let rig = Rig {
        description: format!("{desc} Facing +x. From the engine's starter library."),
        smooth: None,
        swims: None,
        layers: Vec::new(),
        grips: Vec::new(),
        parts: parts_list,
        clips,
    };
    CharacterAsset { rig, parts, detail: 2 }
}

fn chicken(name: &str) -> CharacterAsset {
    let leg_h = 6;
    let mut body = Grid::new(12, 10, 9);
    body.ball([6.0, 5.0, 4.5], [6.0, 4.8, 4.4], WHITE);
    body.line2([1.5, 5.0, 4.5], [0.0, 9.5, 4.5], 2.6, 1.2, WHITE);
    let mut head = Grid::new(7, 9, 5);
    head.fill([0, 0, 0], [5, 7, 5], WHITE);
    head.fill([5, 3, 1], [7, 5, 4], ORANGE);
    head.fill([1, 7, 1], [4, 9, 4], BRIGHT_RED);
    head.fill([4, 1, 2], [6, 3, 3], BRIGHT_RED);
    head.set(3, 5, 0, BLACK);
    head.set(3, 5, 4, BLACK);
    let leg = model([2, leg_h, 2], |_, _, _| ORANGE);
    let wing = model([8, 5, 1], |x, _, _| if x < 2 { PAPER } else { WHITE });
    let body_y = m(leg_h) + m(10) / 2.0 - m(1);
    let parts_list = vec![
        part(name, "body", None, [0.0, body_y, 0.0], [0.0, 0.0, 0.0]),
        part(name, "head", Some("body"), [m(4), m(3), 0.0], [m(1), m(9) / 2.0, 0.0]),
        part(name, "wing_l", Some("body"), [m(1), m(2), -m(5)], [0.0, 0.0, 0.0]),
        part(name, "wing_r", Some("body"), [m(1), m(2), m(5)], [0.0, 0.0, 0.0]),
        part(name, "leg_l", None, [0.0, m(leg_h), -m(2)], [0.0, -m(leg_h) / 2.0, 0.0]),
        part(name, "leg_r", None, [0.0, m(leg_h), m(2)], [0.0, -m(leg_h) / 2.0, 0.0]),
    ];
    let mut clips = BTreeMap::new();
    let peck = |len: f64| {
        vec![
            key_at(0.0, [0.0; 3], [0.0; 3]),
            key_at(len / 2.0, [0.0, 0.0, 0.0], [m(2), 0.0, 0.0]),
            key_at(len, [0.0; 3], [0.0; 3]),
        ]
    };
    clips.insert(
        "idle".to_string(),
        clip(
            2.0,
            true,
            vec![
                (
                    "head",
                    vec![
                        key(0.0, [0.0; 3]),
                        key(0.5, [0.0, 25.0, 0.0]),
                        key(1.2, [0.0, -25.0, 0.0]),
                        key(2.0, [0.0; 3]),
                    ],
                ),
                ("wing_l", vec![key(0.0, [0.0; 3]), key(1.0, [8.0, 0.0, 0.0]), key(2.0, [0.0; 3])]),
                ("wing_r", vec![key(0.0, [0.0; 3]), key(1.0, [-8.0, 0.0, 0.0]), key(2.0, [0.0; 3])]),
            ],
            vec![],
        ),
    );
    for (n, len, deg) in [("walk", 0.4, 35.0), ("run", 0.26, 50.0)] {
        clips.insert(
            n.to_string(),
            clip(
                len,
                true,
                vec![
                    ("leg_l", swing(len, deg, -deg)),
                    ("leg_r", swing(len, -deg, deg)),
                    ("head", peck(len)),
                    (
                        "wing_l",
                        vec![
                            key(0.0, [0.0; 3]),
                            key(len / 2.0, [if n == "run" { 40.0 } else { 5.0 }, 0.0, 0.0]),
                            key(len, [0.0; 3]),
                        ],
                    ),
                    (
                        "wing_r",
                        vec![
                            key(0.0, [0.0; 3]),
                            key(len / 2.0, [if n == "run" { -40.0 } else { -5.0 }, 0.0, 0.0]),
                            key(len, [0.0; 3]),
                        ],
                    ),
                ],
                vec![],
            ),
        );
    }
    clips.insert(
        "eat".to_string(),
        clip(
            1.2,
            false,
            vec![
                (
                    "body",
                    vec![
                        key(0.0, [0.0; 3]),
                        key(0.2, [0.0, 0.0, -35.0]),
                        key(1.0, [0.0, 0.0, -35.0]),
                        key(1.2, [0.0; 3]),
                    ],
                ),
                (
                    "head",
                    vec![
                        key(0.0, [0.0; 3]),
                        key(0.3, [0.0, 0.0, -30.0]),
                        key(0.45, [0.0, 0.0, 0.0]),
                        key(0.6, [0.0, 0.0, -30.0]),
                        key(0.75, [0.0, 0.0, 0.0]),
                        key(1.2, [0.0; 3]),
                    ],
                ),
            ],
            vec![],
        ),
    );
    let parts = vec![
        (format!("{name}_body"), body),
        (format!("{name}_head"), head),
        (format!("{name}_wing_l"), wing.clone()),
        (format!("{name}_wing_r"), wing),
        (format!("{name}_leg_l"), leg.clone()),
        (format!("{name}_leg_r"), leg),
    ];
    let rig = Rig {
        description: "A chicken that bobs its head. Facing +x. From the engine's starter library.".into(),
        smooth: None,
        swims: None,
        layers: Vec::new(),
        grips: Vec::new(),
        parts: parts_list,
        clips,
    };
    CharacterAsset { rig, parts, detail: 2 }
}

fn slime(name: &str) -> CharacterAsset {
    let mut body = Grid::new(20, 16, 20);
    body.ball([10.0, 6.0, 10.0], [9.8, 10.0, 9.8], SLIME);
    body.fill([0, 0, 0], [20, 1, 20], 0);
    body.ball([10.0, 5.0, 10.0], [9.6, 5.0, 9.6], SLIME);
    body.paint(|x, y, z, c| {
        let eye = x >= 18 && y == 9 && (z == 6 || z == 7 || z == 12 || z == 13);
        let mouth = x >= 18 && y == 5 && (8..12).contains(&z);
        if eye || mouth {
            BLACK
        } else if y > 11 && noise(x, y, z, 2) < 0.2 {
            SLIME_L
        } else {
            c
        }
    });
    let body = body.trimmed();
    let h = m(body.size.y);
    let parts_list = vec![part(name, "body", None, [0.0, h / 2.0, 0.0], [0.0, 0.0, 0.0])];
    let hop = |len: f64, up: f64| {
        vec![
            key_at(0.0, [0.0; 3], [0.0; 3]),
            key_at(len * 0.25, [0.0, 0.0, -6.0], [0.0, up, 0.0]),
            key_at(len * 0.5, [0.0; 3], [0.0, up * 1.2, 0.0]),
            key_at(len * 0.8, [0.0, 0.0, 4.0], [0.0, up * 0.3, 0.0]),
            key_at(len, [0.0; 3], [0.0; 3]),
        ]
    };
    let mut clips = BTreeMap::new();
    clips.insert(
        "idle".to_string(),
        clip(
            1.6,
            true,
            vec![(
                "body",
                vec![
                    key_at(0.0, [0.0; 3], [0.0; 3]),
                    key_at(0.8, [3.0, 0.0, 0.0], [0.0, 0.02, 0.0]),
                    key_at(1.6, [0.0; 3], [0.0; 3]),
                ],
            )],
            vec![],
        ),
    );
    clips.insert(
        "walk".to_string(),
        clip(0.7, true, vec![("body", hop(0.7, 0.15))], vec![(0.65, "land")]),
    );
    clips.insert(
        "run".to_string(),
        clip(0.5, true, vec![("body", hop(0.5, 0.3))], vec![(0.45, "land")]),
    );
    clips.insert(
        "attack".to_string(),
        clip(
            0.6,
            false,
            vec![(
                "body",
                vec![
                    key_at(0.0, [0.0; 3], [0.0; 3]),
                    key_at(0.15, [0.0, 0.0, 10.0], [-0.05, -0.02, 0.0]),
                    key_at(0.35, [0.0, 0.0, -15.0], [0.3, 0.25, 0.0]),
                    key_at(0.6, [0.0; 3], [0.0; 3]),
                ],
            )],
            vec![(0.35, "hit")],
        ),
    );
    let rig = Rig {
        description: "A bouncing green slime. Facing +x. From the engine's starter library.".into(),
        smooth: None,
        swims: None,
        layers: Vec::new(),
        grips: Vec::new(),
        parts: parts_list,
        clips,
    };
    CharacterAsset {
        rig,
        parts: vec![(format!("{name}_body"), body)],
        detail: 2,
    }
}
