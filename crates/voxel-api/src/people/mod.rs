//! Smooth people: a body from words (`voxel_human`), with skin, eyes, hair
//! and clothes, moved by Kata's turns and drawn as triangles. The simple
//! body of rods that goes with it is what the rest of the engine uses.

pub mod armour;
pub mod blocky;
pub mod folds;
pub mod gear;
pub mod hair;
pub mod locks;
pub mod mould;
pub mod paint;
pub mod print;
pub mod rigged;
pub mod shape;
pub mod solid;
pub mod tailor;
pub mod text;
pub mod wear;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use glam::{DAffine3, IVec3, Mat4, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::smooth::{Rod, SmoothLook, SmoothMesh, SmoothPart, SmoothVertex, Surface};
use voxel_human::Figure;
use voxel_human::bust::{Bust, Cut, mix, renumber};
use voxel_human::hand::{Fit, Hand, mirror};

use hair::{Beard, Hair, Skull};
use paint::{Picture, Tone};
use shape::{Corner, Rays, Shell};
use tailor::Dye;
use wear::{Kind, Map, Neck, Stuff, Wear};

/// A person in words and numbers.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Person {
    /// The body: "woman athletic height=1.68 nose_width=-0.3".
    pub body: String,
    /// Colours "#rrggbb".
    #[serde(default = "skin")]
    pub skin: String,
    #[serde(default = "eyes")]
    pub eyes: String,
    #[serde(default = "hair_colour")]
    pub hair_colour: String,
    #[serde(default)]
    pub lips: Option<String>,
    /// How full the brows are, 0 to 1. A soft face has thinner ones.
    #[serde(default = "half")]
    pub brows: f32,
    /// Without it a little lighter than the hair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brow_colour: Option<String>,
    /// How long the lashes are, 0 to 1. Without it by how soft the face is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lashes: Option<f32>,
    /// A dark line along the lids, 0 to 1.
    #[serde(default)]
    pub liner: f32,
    /// Colour on the upper lids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<String>,
    /// Red on the cheeks, 0 to 1.
    #[serde(default)]
    pub blush: f32,
    #[serde(default)]
    pub stubble: f32,
    #[serde(default)]
    pub freckles: f32,
    #[serde(default)]
    pub hair: Hair,
    /// Length of the hair that hangs, metres.
    #[serde(default)]
    pub hair_length: Option<f32>,
    /// Where it parts: -1 on the left, 0 in the middle, 1 on the right.
    #[serde(default)]
    pub parting: f32,
    /// Hair over the forehead, 0 none to 1 down to the brows.
    #[serde(default)]
    pub fringe: f32,
    /// 0 straight to 1 big waves.
    #[serde(default)]
    pub wave: f32,
    /// On the face, in the hair's colour unless `beard_colour` says more.
    #[serde(default)]
    pub beard: Beard,
    /// How long it is at the chin, metres.
    #[serde(default)]
    pub beard_length: Option<f32>,
    #[serde(default)]
    pub beard_colour: Option<String>,
    /// Clothes, from the skin outward.
    #[serde(default = "clothes")]
    pub wear: Vec<Wear>,
    /// Stiff things: swords, sheaths, hats, armour.
    #[serde(default)]
    pub things: Vec<Thing>,
    /// What the left and the right hand do: "fist", "point", "grip
    /// thick=0.04", as after `hand_l` and `hand_r` in Clay. Without it they
    /// hang, or close round what they hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_l: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_r: Option<String>,
    /// A smooth Clay model of the project whose parts are worn too, joint
    /// by joint: armour, hats. `model_write` sets it for a text that dresses
    /// a `person`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clay: Option<String>,
}

/// A stiff thing on a joint, from Clay text.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Thing {
    /// Clay text of the thing, its origin at the joint. Held in a hand:
    /// the grip at the origin, a blade up (+y), its edge forward (+x).
    pub clay: String,
    /// The joint, or part of the rig, it is on: "head", "blade_r".
    pub on: String,
    /// Finer shapes from more cells along its longest side.
    #[serde(default = "cells")]
    pub cells: f32,
}

fn cells() -> f32 {
    160.0
}

/// A joint that a rig has and a body has not: a skirt's panel, a sword.
#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub name: String,
    pub parent: String,
    /// From the parent's joint, as the body stands at rest.
    pub at: Vec3,
}

/// What someone wears when nothing is said.
fn clothes() -> Vec<Wear> {
    let of = |v: serde_json::Value| serde_json::from_value(v).expect("clothes");
    vec![
        of(serde_json::json!({"kind": "shoes", "colour": "#3a2c22", "stuff": "leather"})),
        of(serde_json::json!({"kind": "trousers", "colour": "#39424e"})),
        of(serde_json::json!({"kind": "top", "colour": "#b9b4a8", "arms": 0.42, "cut": 0.85})),
    ]
}

fn skin() -> String {
    "#d3a184".into()
}
fn eyes() -> String {
    "#5b3d22".into()
}
fn hair_colour() -> String {
    "#2a1c14".into()
}
fn half() -> f32 {
    0.5
}

/// A mesh with a name that says what is in it.
#[derive(Clone, Debug)]
pub struct Named<T> {
    pub key: u64,
    pub is: Arc<T>,
}

/// A person as a renderer draws one.
#[derive(Clone, Debug)]
pub struct ScenePerson {
    pub meshes: Vec<Named<SmoothMesh>>,
    pub pictures: Vec<Named<Picture>>,
    pub place: DAffine3,
    pub joints: Vec<Mat4>,
    pub rods: Vec<Rod>,
    pub ball: (Vec3, f32),
}

/// What a rig's `smooth` names, or a smooth thing: where to get it from.
#[derive(Clone, Debug)]
pub enum Source {
    /// And the Clay model whose parts it wears.
    Person(Arc<Person>, Option<mould::Saved>),
    Clay(mould::Saved),
}

/// The same made ready, to be moved by a rig.
#[derive(Clone)]
pub enum Moved {
    Person(Arc<rigged::Rigged>),
    Clay(Arc<mould::Mould>),
}

impl Source {
    /// Waits until it is ready: a second or two.
    pub fn get(&self, rig: &voxel_anim::Rig) -> Result<Moved, String> {
        match self {
            Source::Person(p, worn) => rigged::get(p, worn.as_ref(), rig).map(Moved::Person),
            Source::Clay(s) => mould::get(s).map(Moved::Clay),
        }
    }

    /// None while it is made ready in the background.
    pub fn soon(&self, rig: &voxel_anim::Rig) -> Option<Result<Moved, String>> {
        match self {
            Source::Person(p, worn) => rigged::soon(p, worn.as_ref(), rig).map(|r| r.map(Moved::Person)),
            Source::Clay(s) => mould::soon(s).map(|r| r.map(Moved::Clay)),
        }
    }
}

impl Moved {
    /// The name of each joint a mesh may hang on, and the one above it.
    pub fn joints(&self) -> Vec<(&str, Option<usize>)> {
        match self {
            Moved::Person(p) => p.made.figure.joints.iter().map(|j| (j.name.as_str(), j.parent)).collect(),
            Moved::Clay(m) => m.joint_names(),
        }
    }

    /// With some parts (of `rig`) of other models in place of its own.
    pub fn wearing(&self, faces: &[(Moved, &[String])], rig: &voxel_anim::Rig) -> Result<Moved, String> {
        const CLAY: &str = "single parts can only be changed between models written in Clay without `person`";
        let Moved::Clay(body) = self else { return Err(CLAY.into()) };
        let faces = faces.iter().map(|(f, parts)| match f {
            Moved::Clay(m) => Ok((m.clone(), *parts)),
            Moved::Person(_) => Err(CLAY.to_string()),
        });
        mould::mixed(body, &faces.collect::<Result<Vec<_>, _>>()?, rig).map(Moved::Clay)
    }

    /// Metres from the floor to the top.
    pub fn height(&self) -> f32 {
        match self {
            Moved::Person(p) => p.made.height(),
            Moved::Clay(m) => m.height(),
        }
    }

    /// `place`: from the figure's space (feet at the origin, facing +x) to
    /// the world. `carried`: the parts that something is attached to.
    pub fn posed<'a>(
        &self,
        rig: &voxel_anim::Rig,
        local: &voxel_anim::LocalPose,
        place: DAffine3,
        carried: impl IntoIterator<Item = &'a str>,
    ) -> ScenePerson {
        match self {
            // It only knows the stretches of the whole figure.
            Moved::Person(p) => {
                let maps = local.1.iter().flat_map(|w| &w.maps);
                let place = maps.fold(place, |place, m| match m {
                    (Err(at), m) => place * DAffine3::from_translation(*at) * DAffine3::from_mat3(*m) * DAffine3::from_translation(-*at),
                    _ => place,
                });
                p.posed(rig, local, place)
            }
            Moved::Clay(m) => {
                let mut full = [false; 2];
                for p in carried {
                    full[0] |= p == "hand_l";
                    full[1] |= p == "hand_r";
                }
                m.posed(rig, local, place, full)
            }
        }
    }
}

/// A person made ready once, to be posed many times.
pub struct Made {
    pub figure: Figure,
    pub meshes: Vec<Named<SmoothMesh>>,
    pub pictures: Vec<Named<Picture>>,
    /// How far what is worn reaches past the body.
    pub reach: f32,
    /// What the left and right hand do when nothing moves the fingers.
    hands: [Option<(Hand, Fit)>; 2],
}

pub fn colour(s: &str) -> Result<Vec3, String> {
    let h = s
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.is_ascii())
        .ok_or(format!("'{s}' is not a colour like \"#d3a184\""))?;
    let v = u32::from_str_radix(h, 16).map_err(|_| format!("'{s}' is not a colour like \"#d3a184\""))?;
    Ok(paint::linear([(v >> 16) as u8, (v >> 8) as u8, v as u8]))
}

pub fn key(parts: impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// All corners of a figure, and its triangles by part.
pub fn corners(f: &Figure) -> Vec<Corner> {
    (0..f.at.len())
        .map(|i| Corner {
            at: f.at[i],
            normal: f.normal[i],
            tangent: f.tangent[i],
            uv: f.uv[i],
            joint: f.joint[i],
            weight: f.weight[i],
            tint: Vec3::ONE,
            open: 1.0,
        })
        .collect()
}

impl Person {
    /// How long the lashes are when the face is that soft.
    pub fn lashes(&self, soft: f32) -> f32 {
        self.lashes.unwrap_or(0.15 + 0.30 * soft).clamp(0.0, 1.0)
    }

    /// The brows' colour: the hair's, with some skin between.
    pub fn brow_colour(&self, skin: Vec3) -> Result<Vec3, String> {
        match &self.brow_colour {
            Some(c) => colour(c),
            None => Ok(colour(&self.hair_colour)?.lerp(skin, 0.10)),
        }
    }

    /// Enough is worn for the skin to show everywhere else.
    pub fn covered(&self) -> bool {
        let on = |k: &[Kind]| self.wear.iter().any(|w| k.contains(&w.kind));
        let body = voxel_human::parse(&self.body).ok();
        let woman = body.as_ref().is_some_and(|b| b.female > 0.5);
        // A bust ends above the hips.
        let legs = body.is_some_and(|b| b.bust.is_some()) || self.wear.iter().any(|w| w.kind.legs()) || on(&[Kind::Skirt, Kind::Dress]);
        // An open front leaves the chest to what is under it.
        let chest = |w: &Wear| w.kind.top() && w.front() != wear::Front::Open;
        legs && (!woman || self.wear.iter().any(chest))
    }
}

pub fn make(p: &Person) -> Result<Made, String> {
    let (who, _) = who(p)?;
    make_with(p, Figure::new(&who), &[])
}

/// The body of a person, whole, and how high it stands when only its bust
/// is shown.
pub fn who(p: &Person) -> Result<(voxel_human::Person, Option<f32>), String> {
    let mut who = voxel_human::parse(&p.body)?;
    let stand = who.bust.take();
    who.heels = p.wear.iter().map(Wear::high).fold(who.heels, f32::max);
    Ok((who, stand))
}

/// A mesh for a game, cut to a bust.
struct Flat<'a>(&'a mut Vec<SmoothVertex>);

impl Flat<'_> {
    fn weights(&self, i: u32) -> ([u8; 4], [f32; 4]) {
        let v = &self.0[i as usize];
        (v.joint, v.weight.map(|w| w as f32 / 255.0))
    }
    fn push(&mut self, like: SmoothVertex, at: Vec3, normal: Vec3, (joint, weight): ([u8; 4], [f32; 4])) -> u32 {
        let mut w = weight.map(|w| (w * 255.0).round() as i32);
        w[0] += 255 - w.iter().sum::<i32>();
        self.0.push(SmoothVertex {
            at: at.into(),
            normal: normal.normalize_or(Vec3::Y).into(),
            joint,
            weight: w.map(|w| w.clamp(0, 255) as u8),
            ..like
        });
        self.0.len() as u32 - 1
    }
}

impl Cut for Flat<'_> {
    fn place(&self, i: u32, rest: &[Mat4]) -> Vec3 {
        let (j, w) = self.weights(i);
        mix(rest, &j, &w).transform_point3(self.0[i as usize].at.into())
    }
    fn between(&mut self, a: u32, b: u32, t: f32) -> u32 {
        let (p, q) = (self.0[a as usize], self.0[b as usize]);
        let w = voxel_human::bust::joints([(a, 1.0 - t), (b, t)].into_iter().map(|(i, k)| {
            let (j, w) = self.weights(i);
            (j, w, k)
        }));
        let like = SmoothVertex {
            uv: glam::Vec2::from(p.uv).lerp(q.uv.into(), t).into(),
            ..p
        };
        let normal = Vec3::from(p.normal).lerp(q.normal.into(), t);
        self.push(like, Vec3::from(p.at).lerp(q.at.into(), t), normal, w)
    }
    fn end(&mut self, of: &[u32], way: Vec3, out: f32, rest: &[Mat4]) -> u32 {
        let n = of.len() as f32;
        let w = voxel_human::bust::joints(of.iter().map(|i| {
            let (j, w) = self.weights(*i);
            (j, w, 1.0 / n)
        }));
        let back = mix(rest, &w.0, &w.1).inverse();
        let mid = of.iter().map(|i| self.place(*i, rest)).sum::<Vec3>() / n + way * out;
        self.push(self.0[of[0] as usize], back.transform_point3(mid), back.transform_vector3(way), w)
    }
}

/// A piece of clothing in four levels.
struct Piece {
    /// What it is of, by its place among what is worn.
    wear: usize,
    shell: [Shell; 4],
    look: SmoothLook,
    /// Another colour of the piece before it, not a thing over it.
    same: bool,
    /// The plate itself, by its place among what is worn.
    plate: Option<usize>,
    /// The edge of a plate or a helmet.
    trim: bool,
    /// Too thin for voxels.
    fine: bool,
    /// The sole of a shoe.
    sole: bool,
}

/// Everything a person wears, each piece a little outside the last.
fn pieces(p: &Person, f: &Figure, all: &[Corner], map: &Map) -> Result<Vec<Piece>, String> {
    let mut pieces: Vec<Piece> = Vec::new();
    // What is worn already, for the plates over it.
    let mut laid: Vec<[Shell; 4]> = Vec::new();
    let wear: Vec<Wear> = p.wear.iter().map(|w| map.settled(w)).collect();
    for (i, w) in wear.iter().enumerate() {
        // Plates lie side by side, not each over the last.
        let gap = 0.002 + 0.0036 * p.wear[..i].iter().filter(|w| w.kind != Kind::Plate).count() as f32;
        let over = &wear[i + 1..];
        let look = |c: Vec3, stuff: Stuff| {
            let (surface, rough, depth) = match stuff {
                Stuff::Cloth => (Surface::Cloth, 0.85, 0.5),
                Stuff::Silk => (Surface::Cloth, 0.55, 0.2),
                Stuff::Leather => (Surface::Plain, 0.42, 0.35),
                Stuff::Metal => (Surface::Plain, 0.34, 0.0),
            };
            let hard = stuff == Stuff::Metal;
            SmoothLook {
                surface,
                colour: c.into(),
                rough: w.rough.unwrap_or(rough).clamp(0.05, 1.0),
                metal: w.metal.unwrap_or(if hard { 1.0 } else { 0.0 }).clamp(0.0, 1.0),
                relief: (!hard).then(|| if stuff == Stuff::Leather { key("pores") } else { key("weave") }),
                relief_repeat: if stuff == Stuff::Leather { 12.0 } else { 110.0 },
                relief_depth: depth,
                two_sided: true,
                ..Default::default()
            }
        };
        let main = colour(&w.colour)?;
        let bulky = w.kind.top() || matches!(w.kind, Kind::Vest | Kind::Plate | Kind::Overalls);
        let trim = match &w.trim {
            Some(t) => colour(t)?,
            None => main * 0.8,
        };
        let raw = [0, 1, 2, 3].map(|l| {
            let mut s = wear::sew(f, all, map, w, over, gap, l);
            if w.kind == Kind::Plate {
                let below: Vec<&Shell> = laid.iter().map(|b: &[Shell; 4]| &b[l]).collect();
                let on = w.on.unwrap_or(armour::Place::Chest);
                armour::clear(f, &mut s, on, &below, 0.005);
                s.even(3, 0.5);
                armour::clear(f, &mut s, on, &below, 0.004);
            }
            s
        });
        if bulky && w.on.is_none_or(|on| on == armour::Place::Chest) {
            // A plate is flat where the back is hollow.
            let stiff = if w.kind == Kind::Plate { 0.020 } else { 0.004 };
            map.bulk.set(map.bulk.get().max(w.loose().max(gap) + stiff));
        }
        if p.wear.iter().any(|w| w.kind == Kind::Plate) {
            laid.push(raw.clone());
        }
        let shell = [0, 1, 2, 3].map(|l| {
            let mut s = raw[l].clone();
            wear::hem(&mut s, w, l);
            s
        });
        // Cloth in its print, or in one colour; `dark`: a pocket, a collar.
        let printed = |shell: [Shell; 4], dark: f32, plate: Option<usize>, out: &mut Vec<Piece>| -> Result<(), String> {
            let piece = |shell: [Shell; 4], c: Vec3, same: bool| Piece {
                wear: i,
                shell,
                look: look(c * dark, w.stuff()),
                same,
                sole: false,
                plate,
                trim: false,
                fine: false,
            };
            let Some(q) = &w.print else {
                out.push(piece(shell, main, false));
                return Ok(());
            };
            let of = colour(&q.colour)?;
            let mut colours = match q.pattern {
                print::Pattern::Check => vec![main, main * 0.5 + of * 0.5, of],
                print::Pattern::Flowers => vec![main, of, of.lerp(Vec3::new(0.9, 0.75, 0.3), 0.7)],
                _ => vec![main, of],
            };
            for c in &q.more {
                colours.push(colour(c)?);
            }
            let mut parts: Vec<[Shell; 4]> = colours.iter().map(|_| Default::default()).collect();
            for (l, s) in shell.into_iter().enumerate() {
                // From far away lines run together; large patches do not.
                if l > if q.pattern == print::Pattern::Camo { 2 } else { 1 } {
                    parts[0][l] = s;
                    continue;
                }
                for (part, s) in parts.iter_mut().zip(print::split(map, w, q, &s)) {
                    part[l] = s;
                }
            }
            let mut first = true;
            for (shell, c) in parts.into_iter().zip(colours) {
                if !shell[0].faces.is_empty() {
                    out.push(piece(shell, c, !first));
                    first = false;
                }
            }
            Ok(())
        };
        printed(shell, 1.0, (w.kind == Kind::Plate).then_some(i), &mut pieces)?;
        if w.kind.top() && matches!(w.neck(), Neck::Vee | Neck::Crossed | Neck::High) {
            pieces.push(Piece {
                wear: i,
                shell: [0, 1, 2, 3].map(|l| {
                    if l < 3 {
                        wear::band(f, all, map, w, over, gap, l)
                    } else {
                        Shell::default()
                    }
                }),
                look: look(trim, w.stuff()),
                same: false,
                plate: None,
                trim: false,
                fine: false,
                sole: false,
            });
        }
        let sewn = tailor::Sewn { f, all, map, w, over, gap };
        for (dye, shell) in tailor::details(&sewn, &raw) {
            if dye == Dye::Cloth && w.print.is_some() && w.trim.is_none() {
                printed(shell, 0.90, None, &mut pieces)?;
                continue;
            }
            let look = match dye {
                Dye::Web => look(if w.trim.is_some() { trim } else { main * 0.62 }, w.stuff()),
                Dye::Lock => look(Vec3::splat(0.035), Stuff::Leather),
                Dye::Leather => look(main * 0.82, w.stuff()),
                Dye::Tongue => look(main * 0.50, w.stuff()),
                Dye::Roll => look(w.roll.as_deref().map_or(Ok(main), colour)?, Stuff::Cloth),
                Dye::Cloth => look(if w.trim.is_some() { trim } else { main * 0.86 }, w.stuff()),
                Dye::Seam => look(w.seams.as_deref().map_or(Ok(main), colour)?, w.stuff()),
                Dye::Panel => look(w.panels.as_deref().map_or(Ok(main), colour)?, w.stuff()),
                Dye::Button => {
                    let of = w.buttons.as_deref().map(colour).transpose()?;
                    // Seen on any cloth: pale on dark, dark on pale.
                    let light = main.dot(Vec3::new(0.3, 0.6, 0.1)) > 0.30;
                    let usual = if light { main * 0.25 } else { main * 2.2 + 0.06 };
                    look(of.unwrap_or(usual), Stuff::Leather)
                }
                Dye::Laces => {
                    let light = main.dot(Vec3::new(0.3, 0.6, 0.1));
                    let usual = match w.kind {
                        Kind::Trainers => Vec3::splat(if light > 0.30 { 0.25 } else { 0.75 }),
                        _ if light < 0.05 => main * 2.5 + 0.03,
                        _ => main * 0.28,
                    };
                    look(
                        if w.buttons.is_some() {
                            colour(w.buttons.as_deref().unwrap_or(""))?
                        } else {
                            usual
                        },
                        Stuff::Cloth,
                    )
                }
            };
            pieces.push(Piece {
                wear: i,
                shell,
                look,
                same: false,
                plate: None,
                trim: matches!(w.kind, Kind::Plate | Kind::Helmet),
                fine: matches!(dye, Dye::Seam | Dye::Laces)
                    || dye == Dye::Lock && w.kind.shoe()
                    || dye == Dye::Web && w.kind == Kind::Helmet,
                sole: false,
            });
        }
        // Last: where voxels are too large for both, the sole shows.
        if w.kind.shoe() {
            let sole = match w.kind {
                _ if w.trim.is_some() => trim,
                Kind::Trainers => Vec3::splat(0.75),
                _ => Vec3::splat(0.02),
            };
            pieces.push(Piece {
                wear: i,
                shell: [0, 1, 2, 3].map(|l| wear::sole(all, f.part("tights").map_or(&[][..], |p| &p.levels[0]), map, w, gap, l)),
                look: look(sole, Stuff::Leather),
                same: false,
                plate: None,
                trim: false,
                fine: false,
                sole: true,
            });
        }
    }
    Ok(pieces)
}

/// Hair where a helmet is does not show through it.
fn under_helmet(p: &Person, s: &Skull, mut hair: Shell) -> Shell {
    for w in &p.wear {
        match w.kind {
            Kind::Helmet => hair.cut(|c| {
                // What would hang out over the brow is tucked in.
                let v = c.at - s.mid;
                let brow = v.x > 0.0 && v.z.abs() < 1.2 * v.x && v.y > 0.02 * s.size;
                (if brow { -20.0 } else { 2.0 }) - armour::within(s, w, c.at)
            }),
            Kind::Hood => hair.cut(|c| 3.0 - armour::hooded(s, c.at)),
            _ => {}
        }
    }
    hair
}

/// Hair that is a shape and not ribbons, with its colour: an afro, plaits, a
/// beard.
fn bulk(p: &Person, f: &Figure, all: &[Corner], bare: bool) -> Result<Vec<(Vec3, [Shell; 4])>, String> {
    let skull = Skull::new(f);
    let of = colour(&p.hair_colour)?;
    let mut out = Vec::new();
    if matches!(p.hair, Hair::Afro | Hair::Braids | Hair::Dreads) {
        let long = p.hair_length.unwrap_or(p.hair.length());
        out.push((
            of,
            [0, 1, 2, 3].map(|l| under_helmet(p, &skull, hair::solid(f, &skull, p.hair, long, l))),
        ));
    }
    if locks::made_of(p.hair) {
        let way = locks::Way {
            long: p.hair_length.unwrap_or(p.hair.length()),
            parting: p.parting,
            fringe: p.fringe,
            wave: p.wave,
            bare,
        };
        out.push((
            of,
            [0, 1, 2, 3].map(|l| under_helmet(p, &skull, locks::grow(f, &skull, p.hair, way, l))),
        ));
    }
    if p.beard != Beard::None {
        let c = p.beard_colour.as_deref().map(colour).transpose()?.unwrap_or(of);
        let long = p.beard_length.unwrap_or(0.012);
        out.push((c, [0, 1, 2, 3].map(|l| hair::beard(f, &skull, all, p.beard, long, l))));
    }
    Ok(out)
}

/// A person on a body of its own, with more joints than a body has.
pub fn make_with(p: &Person, mut f: Figure, extras: &[Extra]) -> Result<Made, String> {
    for e in extras {
        let Some(up) = f.find(&e.parent) else { continue };
        if f.joints.len() >= 250 {
            return Err("a person has at most 250 joints".into());
        }
        let frame = f.joints[up].undo.inverse() * Mat4::from_translation(e.at);
        f.joints.push(voxel_human::figure::Joint {
            name: e.name.clone(),
            parent: Some(up),
            at: e.at,
            undo: frame.inverse(),
            bound: frame.w_axis.truncate(),
            end: None,
        });
    }
    let (skin, iris, hair) = (colour(&p.skin)?, colour(&p.eyes)?, colour(&p.hair_colour)?);
    let lips = match &p.lips {
        Some(l) => colour(l)?,
        None => skin * Vec3::new(0.80, 0.46, 0.46),
    };
    let soft = who(p)?.0.soft();
    let brow = p.brow_colour(skin)?;
    let lengths: Vec<Vec3> = f.joints.iter().map(|j| j.at).collect();
    let id = format!("{}{extras:?}{lengths:?}", serde_json::to_string(p).unwrap_or_default());
    let named = |what: &str, is: Picture| Named {
        key: key((&id, what)),
        is: Arc::new(is),
    };
    let tone = Tone {
        skin,
        lips,
        hair,
        stubble: p.stubble,
        freckles: p.freckles,
        brows: p.brows * (1.0 - 0.30 * soft),
        shadow: p.shadow.as_deref().map(colour).transpose()?,
        blush: p.blush,
        liner: p.liner,
        scalp: Box::new({
            let s = Skull::new(&f);
            let on = p.hair != Hair::None;
            move |q| {
                if !on || (q - s.mid).length() > 0.16 {
                    return 0.0;
                }
                let v = q - s.mid;
                let ear = ((v.length() - s.far(v.normalize_or(Vec3::Y)) - 0.002) / 0.003).clamp(0.0, 1.0);
                (s.grows(q) / 5.0 + 0.1).clamp(0.0, 1.0) * (1.0 - ear)
            }
        }),
    };
    let pictures = vec![
        named("skin", paint::skin(&f, 2048, &tone)),
        named("eye", paint::eye(iris)),
        named("brow", paint::brow(brow, p.brows * (1.0 - 0.30 * soft))),
        named("lash", paint::lash(hair, p.lashes(soft))),
        named("strands", paint::strands(hair)),
        Named {
            key: key("pores"),
            is: Arc::new(paint::pores()),
        },
        Named {
            key: key("weave"),
            is: Arc::new(paint::weave()),
        },
    ];
    let mut all = corners(&f);
    // Eyes: their own picture, straight on.
    for side in ["eye_l", "eye_r"] {
        let j = f.find(side).ok_or("no eyes")?;
        let c = f.joints[j].bound;
        let idx: Vec<usize> = f.part("eye").ok_or("no eyes")?.levels[0]
            .iter()
            .flatten()
            .map(|i| *i as usize)
            .filter(|i| f.joint[*i][0] as usize == j)
            .collect();
        let r = idx.iter().map(|i| (all[*i].at - c).length()).fold(0.0, f32::max).max(1e-4);
        for i in idx {
            let d = (all[i].at - c) / r;
            all[i].uv = glam::Vec2::new(d.z * 0.5 + 0.5, 0.5 - d.y * 0.5);
            if d.x < 0.0 {
                all[i].uv = glam::Vec2::new(d.z, -d.y).normalize_or_zero() * 0.5 + 0.5;
            }
        }
    }
    lashes(&f, &mut all);
    let map = Map::new(&f);
    let pieces = pieces(p, &f, &all, &map)?;
    // Skin that is well under cloth is not drawn.
    let under = |t: &[u32; 3]| p.wear.iter().any(|w| t.iter().all(|i| map.inside(w, &all[*i as usize]) > 0.02));
    let skin_levels = [0, 1, 2, 3].map(|l| {
        f.part("skin")
            .map(|s| s.levels[l].iter().filter(|t| !under(t)).copied().collect::<Vec<_>>())
            .unwrap_or_default()
    });
    let mut solid: Vec<[Vec3; 3]> = ["skin", "eye", "teeth"]
        .iter()
        .filter_map(|n| f.part(n))
        .flat_map(|p| &p.levels[0])
        .map(|t| t.map(|i| f.at[i as usize]))
        .collect();
    for q in &pieces {
        let s = &q.shell[0];
        solid.extend(s.faces.iter().map(|t| t.map(|i| s.corners[i as usize].at)));
    }
    let rays = Rays::new(solid);
    rays.open(&mut all, 0.0012, 0.14, 48);
    let mut parts = Vec::new();
    let bare = f.part("tights").filter(|_| !p.covered()).map(|t| t.levels.clone());
    let mut part = |name: &str, look: SmoothLook| {
        if let Some(p) = f.part(name) {
            parts.push(SmoothPart {
                look,
                levels: if name == "skin" { skin_levels.clone() } else { p.levels.clone() },
            });
        }
    };
    let of = |n: &str| Some(key((&id, n)));
    part(
        "skin",
        SmoothLook {
            surface: Surface::Skin,
            colour: [1.0; 3],
            // Times what the picture says of each place.
            rough: 0.58,
            picture: of("skin"),
            relief: Some(key("pores")),
            relief_repeat: 26.0,
            relief_depth: 0.8,
            ..Default::default()
        },
    );
    part(
        "eye",
        SmoothLook {
            surface: Surface::Eye,
            colour: [1.0; 3],
            rough: 0.1,
            picture: of("eye"),
            ..Default::default()
        },
    );
    part(
        "teeth",
        SmoothLook {
            colour: [0.75, 0.70, 0.60],
            rough: 0.25,
            ..Default::default()
        },
    );
    part(
        "tongue",
        SmoothLook {
            colour: [0.45, 0.16, 0.15],
            rough: 0.35,
            ..Default::default()
        },
    );
    part(
        "lashes",
        SmoothLook {
            surface: Surface::Hair,
            colour: [1.0; 3],
            picture: of("lash"),
            cut: true,
            two_sided: true,
            ..Default::default()
        },
    );
    part(
        "brows",
        SmoothLook {
            surface: Surface::Cloth,
            rough: 1.0,
            colour: [1.0; 3],
            picture: of("brow"),
            cut: true,
            two_sided: true,
            ..Default::default()
        },
    );
    // A body whose hips, or a woman whose chest, nothing covers wears a
    // plain grey suit.
    if let Some(levels) = bare {
        parts.push(SmoothPart {
            look: SmoothLook {
                surface: Surface::Cloth,
                colour: [0.16; 3],
                rough: 0.8,
                ..Default::default()
            },
            levels,
        });
    }
    for mut q in pieces {
        rays.open(&mut q.shell[0].corners, 0.0012, 0.14, 32);
        // Coarser ones lie partly inside the finest: they take its light.
        let (fine, rest) = q.shell.split_at_mut(1);
        open_like(&fine[0].corners, rest);
        parts.push(SmoothPart {
            look: q.look,
            levels: q.shell.map(|s| add(&mut all, s)),
        });
    }
    for (c, shell) in bulk(p, &f, &all, false)? {
        parts.push(SmoothPart {
            look: SmoothLook {
                surface: Surface::Cloth,
                colour: c.into(),
                rough: 0.75,
                two_sided: true,
                ..Default::default()
            },
            levels: shell.map(|s| add(&mut all, s)),
        });
    }
    if p.hair != Hair::None && !locks::made_of(p.hair) {
        let skull = Skull::new(&f);
        let long = p.hair_length.unwrap_or(p.hair.length());
        parts.push(SmoothPart {
            look: SmoothLook {
                surface: Surface::Hair,
                colour: [1.0; 3],
                rough: 0.4,
                picture: of("strands"),
                cut: true,
                two_sided: true,
                ..Default::default()
            },
            levels: [0, 1, 2, 3].map(|l| add(&mut all, under_helmet(p, &skull, hair::grow(&f, &skull, p.hair, long, l)))),
        });
    }
    let mut mesh = SmoothMesh {
        vertices: all.iter().map(Corner::packed).collect(),
        parts,
    };
    if let Some(stand) = who(p)?.1 {
        let bust = Bust::new(&f, stand);
        for (i, part) in mesh.parts.iter_mut().enumerate() {
            // Hair and what has holes in its picture stays open.
            let close = (!part.look.cut).then_some(0.0004 * i as f32);
            for l in &mut part.levels {
                bust.cut(&mut Flat(&mut mesh.vertices), l, close);
            }
        }
        let old = renumber(mesh.parts.iter_mut().flat_map(|p| &mut p.levels).flatten());
        mesh.vertices = old.iter().map(|i| mesh.vertices[*i]).collect();
        for v in &mut mesh.vertices {
            v.at[1] += bust.up;
        }
        bust.lift(&mut f);
    }
    for t in &p.things {
        let j = f.find(&t.on).ok_or(format!("things: there is no joint '{}'", t.on))?;
        let model = voxel_clay::parse(&t.clay)
            .map_err(|e| format!("things on '{}': {e}", t.on))?
            .posed();
        let own = solid::solid(&model, t.cells.clamp(20.0, 400.0));
        let frame = f.joints[j].undo.inverse();
        let from = mesh.vertices.len() as u32;
        mesh.vertices.extend(own.vertices.iter().map(|v| {
            let mut v = *v;
            v.at = frame.transform_point3(v.at.into()).into();
            v.normal = frame.transform_vector3(v.normal.into()).into();
            v.joint = [j as u8, 0, 0, 0];
            v
        }));
        mesh.parts.extend(own.parts.into_iter().map(|mut q| {
            q.levels.iter_mut().flatten().flatten().for_each(|i| *i += from);
            q
        }));
    }
    let mut hands = [None, None];
    for (k, said) in [&p.hand_l, &p.hand_r].into_iter().enumerate() {
        if let Some(t) = said {
            let hand = Hand::parse(t)?;
            let fit = f.closes(k == 1, hand.thick.unwrap_or(0.03));
            hands[k] = Some((hand, fit));
        }
    }
    Ok(Made {
        hands,
        figure: f,
        meshes: vec![Named {
            key: key((&id, "body")),
            is: Arc::new(mesh),
        }],
        pictures,
        reach: 0.0,
    })
}

/// Hanging cloth as a part of a mesh, the same at every distance.
pub fn cloth_part(colour: Vec3, faces: Vec<[u32; 3]>) -> SmoothPart {
    SmoothPart {
        look: SmoothLook {
            surface: Surface::Cloth,
            colour: colour.into(),
            rough: 0.8,
            relief: Some(key("weave")),
            relief_repeat: 110.0,
            relief_depth: 0.4,
            two_sided: true,
            ..Default::default()
        },
        levels: [faces.clone(), faces.clone(), faces.clone(), faces],
    }
}

/// Puts a shell's corners after the others; its triangles with new numbers.
pub fn add(all: &mut Vec<Corner>, s: Shell) -> Vec<[u32; 3]> {
    let n = all.len() as u32;
    all.extend(s.corners);
    s.faces.into_iter().map(|f| f.map(|i| i + n)).collect()
}

/// Lashes: along the lid, and from the root to the tip.
fn lashes(f: &Figure, all: &mut [Corner]) {
    let Some(part) = f.part("lashes") else { return };
    let eyes = ["eye_l", "eye_r"].map(|n| f.find(n).map_or(Vec3::ZERO, |i| f.joints[i].bound));
    let used: std::collections::BTreeSet<u32> = part.levels.iter().flatten().flatten().copied().collect();
    // How far out the tips and roots are, by the turn round the eye.
    let place = |p: Vec3| {
        let e = eyes[(p.z > 0.0) as usize];
        let d = p - e;
        let lower = (d.y < -0.0005) as usize;
        let side = if p.z > 0.0 { d.z } else { -d.z };
        let u = (side / 0.034 + 0.5).clamp(0.0, 0.999);
        ((p.z > 0.0) as usize * 2 + lower, u, d.length())
    };
    const N: usize = 14;
    let mut span = vec![(f32::MAX, 0.0f32); 4 * N];
    for i in &used {
        let (k, u, r) = place(all[*i as usize].at);
        let s = &mut span[k * N + (u * N as f32) as usize];
        *s = (s.0.min(r), s.1.max(r));
    }
    for i in &used {
        let c = &mut all[*i as usize];
        let (k, u, r) = place(c.at);
        let s = span[k * N + (u * N as f32) as usize];
        let v = ((r - s.0) / (s.1 - s.0).max(1e-4)).clamp(0.0, 1.0);
        c.uv = glam::Vec2::new(u, v * 0.98 + 0.01);
        c.tangent = (c.at - eyes[(c.at.z > 0.0) as usize]).normalize_or(Vec3::X).extend(1.0);
    }
}

impl Made {
    /// Puts the parts of a Clay model on, joint by joint.
    pub fn wear(&mut self, m: &mould::Mould) {
        let (meshes, reach) = m.worn(&self.figure);
        self.meshes.extend(meshes);
        self.pictures.extend(m.pictures().iter().cloned());
        self.reach = reach;
    }

    /// From the floor to the crown, metres.
    pub fn height(&self) -> f32 {
        self.figure.at.iter().map(|p| p.y).fold(0.0, f32::max)
    }

    /// The person with Kata's turns, its hips moved by `step` from where
    /// they rest.
    /// `grips`: the left and the right hand hold something.
    pub fn posed(&self, turn: impl Fn(&str) -> Option<Quat>, step: Vec3, place: DAffine3, grips: [bool; 2]) -> ScenePerson {
        let turn = |n: &str| {
            turn(n).unwrap_or_else(|| {
                let k = n.ends_with("_r") as usize;
                match &self.hands[k] {
                    Some((hand, fit)) => bent(hand, fit, n),
                    None => finger(n, grips[k]),
                }
            })
        };
        let joints = self.figure.pose(turn, step);
        let rods = rods(&self.figure, &joints);
        let (lo, hi) = rods.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), r| {
            (l.min(r.a.min(r.b) - r.r), h.max(r.a.max(r.b) + r.r))
        });
        ScenePerson {
            meshes: self.meshes.clone(),
            pictures: self.pictures.clone(),
            place,
            joints,
            rods,
            ball: ((lo + hi) * 0.5, (hi - lo).length() * 0.5 + 0.12 + self.reach),
        }
    }
}

impl Made {
    /// The middle of a closed hand and how the hand is turned, in the
    /// person's own space.
    pub fn grip(&self, joints: &[Mat4], bone: &str) -> Option<(Vec3, Quat)> {
        let h = self.figure.find(bone)?;
        let to = joints[h] * self.figure.joints[h].undo.inverse();
        Some((to.transform_point3(palm(&self.figure, bone)?), to.to_scale_rotation_translation().1))
    }
}

/// The middle of a closed hand, in the hand's own frame.
pub fn palm(f: &Figure, bone: &str) -> Option<Vec3> {
    f.palm(bone, 0.03)
}

/// How a finger's joint is turned when nothing says so: closed round what
/// the hand holds, or hanging. Everything else stays as it is.
pub fn finger(name: &str, full: bool) -> Quat {
    bent(&Hand::new(if full { "grip" } else { "rest" }), &Fit::default(), name)
}

/// The turn of a finger's joint in a hand of either side.
fn bent(hand: &Hand, fit: &Fit, name: &str) -> Quat {
    let q = hand.turn(name, fit).unwrap_or(Quat::IDENTITY);
    if name.ends_with("_r") { q } else { mirror(q) }
}

/// Gives coarser shells the openness of the nearest corner of the finest.
fn open_like(fine: &[Corner], coarse: &mut [Shell]) {
    const CELL: f32 = 0.025;
    let cell = |p: Vec3| (p / CELL).floor().as_ivec3();
    let mut grid: std::collections::HashMap<IVec3, Vec<u32>> = Default::default();
    for (i, c) in fine.iter().enumerate() {
        grid.entry(cell(c.at)).or_default().push(i as u32);
    }
    for c in coarse.iter_mut().flat_map(|s| &mut s.corners) {
        let at = cell(c.at);
        let near = (0..27)
            .filter_map(|k| grid.get(&(at + IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1))))
            .flatten()
            .map(|i| &fine[*i as usize])
            // The same side of the cloth.
            .filter(|f| f.normal.dot(c.normal) > 0.2)
            .min_by(|a, b| (a.at - c.at).length_squared().total_cmp(&(b.at - c.at).length_squared()));
        c.open = near.map_or(1.0, |f| f.open);
    }
}

/// The simple body: one rod for each bone, as thick as the skin there.
pub fn rods(f: &Figure, joints: &[Mat4]) -> Vec<Rod> {
    let place = |i: usize, p: Vec3| joints[i].transform_point3(p);
    let tall = f.at.iter().map(|p| p.y).fold(0.0, f32::max);
    let mut out = Vec::new();
    let find = |n: &str| f.find(n);
    let mut add = |a: &str, b: &str, r: f32| {
        if let (Some(i), Some(j)) = (find(a), find(b)) {
            out.push(Rod {
                a: place(i, f.joints[i].bound),
                b: place(j, f.joints[j].bound),
                r: r * tall,
            });
        }
    };
    add("hips", "spine", 0.075);
    add("spine", "chest", 0.072);
    add("chest", "neck", 0.075);
    add("neck", "head", 0.034);
    for s in ["_l", "_r"] {
        let n = |x: &str| format!("{x}{s}");
        add("hips", &n("leg"), 0.062);
        add(&n("collar"), &n("arm"), 0.036);
        add(&n("arm"), &n("elbow"), 0.028);
        add(&n("elbow"), &n("hand"), 0.020);
        add(&n("hand"), &n("middle2"), 0.021);
        add(&n("leg"), &n("knee"), 0.044);
        add(&n("knee"), &n("foot"), 0.030);
        add(&n("foot"), &n("toe"), 0.022);
    }
    if let Some(i) = f.find("head") {
        let b = f.joints[i].bound;
        let up = f.joints[i].end.unwrap_or(b + Vec3::Y * 0.1 * tall);
        out.push(Rod {
            a: place(i, b + Vec3::new(0.01, 0.035, 0.0) * tall),
            b: place(i, b.lerp(up, 0.55) + Vec3::new(0.008, 0.0, 0.0) * tall),
            r: 0.050 * tall,
        });
    }
    out
}

/// People made before, by their words.
#[derive(Default)]
pub struct Crowd(HashMap<String, Arc<Made>>);

impl Crowd {
    pub fn get(&mut self, p: &Person) -> Result<Arc<Made>, String> {
        let id = serde_json::to_string(p).unwrap_or_default();
        if let Some(m) = self.0.get(&id) {
            return Ok(m.clone());
        }
        let m = Arc::new(make(p)?);
        self.0.insert(id, m.clone());
        Ok(m)
    }
}

/// The part of a body's shape that clothes are cut from, by itself.
pub fn shell(f: &Figure, all: &[Corner], part: &str) -> Shell {
    let mut s = Shell {
        corners: all.to_vec(),
        faces: f.part(part).map(|p| p.levels[0].clone()).unwrap_or_default(),
    };
    s.tidy();
    s
}
