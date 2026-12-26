//! Characters: villagers, a knight, a wizard, a guard, a skeleton, and
//! animals, each a rig of voxel parts with idle, walk
//! and run clips that play by themselves, plus an action clip a script
//! can play (wave, attack, cast, eat).
//!
//! People use the engine's person body (1.75 m, facing +x, +z is their
//! right) so they move like players, and are drawn in its style: plain
//! boxes in 1.6 cm voxels, as the animals are.

use std::collections::BTreeMap;

use glam::{IVec3, Vec3};
use voxel_anim::builtin::{FINE, PERSON, cut_model, person as person_rig};
use voxel_anim::figure::{Cap, HEAD, Head, head as figure_head, inside};
use voxel_anim::{Clip, ClipEvent, Ease, Key, Part, Rig};

use crate::CharacterAsset;
use crate::c::*;
use crate::grid::{Grid, noise, smooth};

/// The unit characters are measured in, metres: two voxels.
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
                nose: BLACK,
                feet: FUR_D,
                collar: false,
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
                nose: BLACK,
                feet: FUR_W,
                collar: true,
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
                nose: SKIN_D,
                feet: SKIN_D,
                collar: false,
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
                nose: BLACK,
                feet: BLACK,
                collar: false,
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
                nose: PINK,
                feet: BLACK,
                collar: false,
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

/// A four-legged animal: sizes in units of 3.125 cm [along x, up, across].
struct Quad {
    body: [i32; 3],
    head: [i32; 3],
    leg: [i32; 3],
    tail: Option<[i32; 3]>,
    fur: u8,
    belly: u8,
    accent: u8,
    ears: Ears,
    /// Snout length in units.
    snout: i32,
    /// The colour of its nose.
    nose: u8,
    /// The colour of its feet.
    feet: u8,
    collar: bool,
    horns: bool,
    wool: bool,
    spots: bool,
}

/// How far a voxel is from the middle of a row of `n`, to either side.
fn aside(z: i32, n: i32) -> i32 {
    if z >= n / 2 { z - n / 2 } else { n / 2 - 1 - z }
}

fn quad_body(q: &Quad) -> Grid {
    let s = IVec3::from_array(q.body) * FINE;
    model(s.to_array(), |x, y, z| {
        let c = IVec3::new(x, y, z);
        if !inside(c, s, 2, 3) || !inside(IVec3::new(y, x, z), IVec3::new(s.y, s.x, s.z), 3, 0) {
            return 0;
        }
        let side = aside(z, s.z);
        if q.wool {
            // Curls: the outermost cells stand in round puffs, set off like
            // bricks.
            let (u, v) = match () {
                _ if y == 0 || y == s.y - 1 => (x, z),
                _ if z == 0 || z == s.z - 1 => (x, y),
                _ => (z, y),
            };
            let (row, off) = (v / 7, v % 7 - 3);
            let along = (u + row % 2 * 4) % 8 - 4;
            let tuft = off * off + along * along <= 12;
            let skin = x == 0 || x == s.x - 1 || y == 0 || y == s.y - 1 || z == 0 || z == s.z - 1;
            return if skin && !tuft { 0 } else { WOOL };
        }
        // Belly and chest.
        if q.belly != q.fur && (y < 3 && side < s.z / 2 - 2 || !q.spots && x >= s.x - 2 && y < s.y * 2 / 3 && side < s.z / 4) {
            return q.belly;
        }
        if q.spots && smooth(Vec3::new(x as f32, y as f32, z as f32), 13.0, 23) > 0.56 {
            return BLACK;
        }
        // A wolf's dark back, in one line.
        if q.fur == FUR_G && y >= s.y - 5 {
            return q.accent;
        }
        q.fur
    })
}

fn quad_head(q: &Quad) -> Grid {
    let s = IVec3::from_array(q.head) * FINE;
    // Room above and at the sides for ears and horns.
    let wide = 2;
    let front = s.x - q.snout * FINE;
    let (muzzle_up, muzzle) = (s.y / 2, s.z / 4 + 1);
    let mut g = Grid::new(s.x, s.y + 8, s.z + 2 * wide);
    let mid = g.size.z;
    g.each(|x, y, z, _| {
        let side = aside(z, mid);
        let c = IVec3::new(x, y, z - wide);
        let skin = if q.wool { q.accent } else { q.fur };
        if inside(c, IVec3::new(front, s.y, s.z), 2, 2) {
            if x == front - 1 {
                // Eyes look ahead, over the muzzle and beside it.
                let at = (side - (s.z / 2 - 6), y - (muzzle_up + 1));
                match at {
                    (0..3, 0..3) if q.wool || q.fur == WHITE || at.0 > 0 || at.1 > 0 => {
                        return if at.0 == 2 || at == (1, 2) { WHITE } else { BLACK };
                    }
                    _ => {}
                }
            }
            if q.collar && (3..6).contains(&x) {
                return RED;
            }
            if q.wool && (y >= s.y - 3 || x < 4) {
                return WOOL;
            }
            // A blaze from the brow to the muzzle.
            if q.spots {
                return if side < 3 { WHITE } else { BLACK };
            }
            if q.fur == FUR_G && y >= s.y - 3 {
                return q.accent;
            }
            return skin;
        }
        // The muzzle.
        let long = IVec3::new(s.x, muzzle_up, muzzle * 2);
        if x >= front && inside(IVec3::new(x, y, side + muzzle), long, 1, 1) {
            if q.fur == PINK {
                // A flat disc with two nostrils.
                let hole = x == s.x - 1 && side == 2 && (muzzle_up / 2..muzzle_up / 2 + 2).contains(&y);
                return if hole { q.nose } else { PINK };
            }
            if q.spots {
                let hole = x == s.x - 1 && (3..5).contains(&side) && (muzzle_up - 4..muzzle_up - 2).contains(&y);
                return if hole { BLACK } else { q.nose };
            }
            if x >= s.x - 2 && y >= muzzle_up - 3 && side < 2 {
                return q.nose;
            }
            // The mouth is one line round the muzzle.
            if y == 2 && x > front {
                return BLACK;
            }
            return if q.belly != q.fur && y < muzzle_up - 2 { q.belly } else { skin };
        }
        0
    });
    let ear = front - 6;
    let ear_colour = if q.wool || q.fur == FUR_B { q.accent } else { q.fur };
    for right in [false, true] {
        // From the middle outwards.
        let mut put = |lo: [i32; 3], hi: [i32; 3], c: u8| {
            let (a, b) = if right {
                (mid / 2 + lo[2], mid / 2 + hi[2])
            } else {
                (mid / 2 - hi[2], mid / 2 - lo[2])
            };
            g.fill([lo[0], lo[1], a], [hi[0], hi[1], b], c);
        };
        let edge = s.z / 2;
        match q.ears {
            Ears::Pointy => {
                for (k, (a, b)) in [(6, 0), (6, 1), (5, 1), (4, 2)].into_iter().enumerate() {
                    let up = s.y - 1 + k as i32 * 2;
                    put(
                        [ear, up, edge - a],
                        [ear + 3, up + 2, edge - b],
                        if k == 3 { q.accent } else { q.fur },
                    );
                }
                put([ear + 2, s.y, edge - 5], [ear + 3, s.y + 4, edge - 2], PINK);
            }
            // A pig's ears tip forward over its brow.
            Ears::Floppy if q.fur == PINK => {
                put([front - 6, s.y - 1, edge - 6], [front, s.y + 1, edge], PINK);
                put([front, s.y - 4, edge - 5], [front + 1, s.y + 1, edge - 1], PINK);
            }
            // Out to the side, a little down.
            Ears::Floppy if q.wool || q.spots => {
                put([ear, s.y - 8, edge], [ear + 3, s.y - 3, edge + 2], ear_colour);
            }
            Ears::Floppy => {
                put([ear - 1, s.y - 10, edge], [ear + 4, s.y, edge + 2], ear_colour);
                put([ear, s.y - 11, edge], [ear + 3, s.y - 10, edge + 2], ear_colour);
            }
        }
        if q.horns {
            put([ear, s.y - 1, edge - 4], [ear + 3, s.y + 3, edge - 1], BONE);
            put([ear, s.y + 2, edge - 2], [ear + 3, s.y + 6, edge + 1], BONE);
            put([ear, s.y + 6, edge - 1], [ear + 2, s.y + 7, edge + 1], STONE_D);
        }
    }
    g
}

fn quad_tail(q: &Quad) -> Grid {
    let t = q.tail.unwrap_or([1, 1, 1]);
    let s = IVec3::from_array(t) * FINE;
    let colour = if q.wool { WOOL } else { q.fur };
    model(s.to_array(), |x, y, z| {
        let c = IVec3::new(x, y, z);
        if q.fur == PINK {
            // One curl.
            let (u, v) = (x as f32 - 2.5, y as f32 - 2.5);
            let ring = (1.6..=3.1).contains(&u.hypot(v)) && !(x > 3 && y < 2);
            return if ring && (1..3).contains(&z) { PINK } else { 0 };
        }
        if t[1] > t[0] {
            // A cow's: thin, with a tuft.
            let tuft = y < 9;
            return if tuft && inside(c, IVec3::new(s.x, 9, s.z), 2, 1) {
                BLACK
            } else if !tuft && (2..4).contains(&x) && (2..4).contains(&z) {
                colour
            } else {
                0
            };
        }
        if !inside(c, s, 1, 1) {
            0
        } else if x < 5 && q.belly != q.fur && !q.wool {
            q.belly
        } else {
            colour
        }
    })
}

fn quad(name: &str, q: &Quad, action: Action) -> CharacterAsset {
    let [bl, bh, bw] = q.body;
    let [hl, hh, _] = q.head;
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

    let mut parts = vec![(format!("{name}_body"), quad_body(q)), (format!("{name}_head"), quad_head(q))];
    // The head's grid has room for ears: 4 more up and 1 to each side.
    parts_list[1].offset[1] += m(2);
    let leg = model(q.leg.map(|n| n * FINE), |x, y, z| {
        if !inside(IVec3::new(x, y, z), IVec3::from_array(q.leg) * FINE, 1, 0) {
            0
        } else if y < 4 {
            q.feet
        } else if q.wool {
            q.accent
        } else {
            q.fur
        }
    });
    for l in ["leg_fl", "leg_fr", "leg_bl", "leg_br"] {
        parts.push((format!("{name}_{l}"), leg.clone()));
    }
    if q.tail.is_some() {
        parts.push((format!("{name}_tail"), quad_tail(q)));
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
        layers: Vec::new(),
        grips: Vec::new(),
        parts: parts_list,
        clips,
    };
    CharacterAsset { rig, parts, detail: 4 }
}

fn chicken(name: &str) -> CharacterAsset {
    let leg_h = 6;
    // Grids of [`FINE`] voxels to the unit.
    let size = IVec3::new(24, 20, 18);
    let body = model(size.to_array(), |x, y, z| {
        let c = IVec3::new(x, y, z);
        let trunk = x >= 4 && inside(c - IVec3::X * 4, IVec3::new(18, 14, 18), 3, 3);
        // The tail stands up in three steps.
        let tail = aside(z, 18) < 4 && x < 9 && y >= 7 && y < 20 - x.max(2) && x + y > 9;
        if trunk {
            WHITE
        } else if tail {
            if x < 2 { PAPER } else { WHITE }
        } else {
            0
        }
    });
    let head = model([14, 18, 10], |x, y, z| {
        let c = IVec3::new(x, y, z);
        let side = aside(z, 10);
        if inside(c, IVec3::new(10, 14, 10), 2, 1) {
            let eye = (8..11).contains(&y) && (side == 4 && (5..8).contains(&x) || x == 9 && side == 3);
            return match () {
                _ if eye && y == 10 && x == 5 => WHITE,
                _ if eye => BLACK,
                _ => WHITE,
            };
        }
        // Beak, wattle and comb.
        if (10..14).contains(&x) && (5..9).contains(&y) && side < 3 - (x - 10) / 2 && y - 5 <= 13 - x + 1 {
            return if y == 6 { WOOD_L } else { ORANGE };
        }
        if (9..12).contains(&x) && (1..5).contains(&y) && side < 1 + (y < 4) as i32 {
            return BRIGHT_RED;
        }
        let comb = [2, 3, 1, 4, 3, 1, 3, 2];
        if side < 1 && (1..9).contains(&x) && y >= 14 && y < 14 + comb[x as usize - 1] {
            return BRIGHT_RED;
        }
        0
    });
    let leg = model([4, leg_h * FINE, 4], |x, y, z| {
        let shin = (1..3).contains(&x) && (1..3).contains(&z);
        let toes = y < 2 && (x > 0 && z != 1 || shin);
        if shin || toes { ORANGE } else { 0 }
    });
    let wing = model([16, 10, 2], |x, y, z| {
        // Shorter below and behind, with a darker edge of feathers.
        let low = (12 - x).max(0) / 3 + (x > 12) as i32;
        if y < low || !inside(IVec3::new(x, y, 1), IVec3::new(16, 10, 3), 0, 1) || z > 1 {
            0
        } else if y < low + 2 {
            PAPER
        } else {
            WHITE
        }
    });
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
        layers: Vec::new(),
        grips: Vec::new(),
        parts: parts_list,
        clips,
    };
    CharacterAsset { rig, parts, detail: 4 }
}

fn slime(name: &str) -> CharacterAsset {
    // A soft block, a little narrower at the top.
    let size = IVec3::new(40, 30, 40);
    let body = model(size.to_array(), |x, y, z| {
        let less = (y - 18).max(0) / 3 + (y < 2) as i32;
        let c = IVec3::new(x - less, y, z - less);
        if !inside(c, IVec3::new(size.x - 2 * less, size.y, size.z - 2 * less), 6, 3) {
            return 0;
        }
        let side = aside(z, size.z);
        if x >= size.x - 2 {
            let eye = (6..11).contains(&side) && (14..20).contains(&y);
            if eye {
                return if side >= 9 && y >= 17 { WHITE } else { BLACK };
            }
            if (8..10).contains(&y) && side < 5 || y == 10 && side == 5 {
                return BLACK;
            }
        }
        // Light on its upper edge, and bubbles.
        let bubble = |a: i32, b: i32, r: i32| (y - a).pow(2) + (x - b).pow(2) <= r * r;
        if y >= size.y - 2 || (side >= 18 && (bubble(20, 12, 3) || bubble(9, 24, 2))) {
            SLIME_L
        } else {
            SLIME
        }
    });
    let body = body.trimmed();
    let h = m(body.size.y) / FINE as f64;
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
        layers: Vec::new(),
        grips: Vec::new(),
        parts: parts_list,
        clips,
    };
    CharacterAsset {
        rig,
        parts: vec![(format!("{name}_body"), body)],
        detail: 4,
    }
}
