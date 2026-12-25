//! Effects written in Flare in a film: hits, auras, trails, flashes. They
//! are worked out anew for every picture from the film's file, like the
//! rest of it, so any moment can be drawn by itself.

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::FRAC_PI_2;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_flare::{Flare, Frame, LOOK_BACK, Limb, Screen, Set as Effects};

use super::{Film, Player, Shape, placed};
use crate::Cancel;
use crate::error::{ApiError, ApiResult};
use crate::flare_run::{Alone, Body, Cue, Flares, Moment, PartSpot, SCALE, SetOn, Shelf, Target, colour, thick};
use crate::render::{CameraPose, Image, ViewRequest, WorldRenderer};

/// An effect in a film: one started at a moment (`name`), or the effects
/// the moments of an actor's movement start (`set`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilmFlare {
    /// assets/flares/NAME.flare of the project, NAME.flare beside the film,
    /// or a ready one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Or a set (NAME.set) for `actor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    /// Second of the film it starts at.
    #[serde(default)]
    pub at: f64,
    /// Second a looping effect stops at (default: the film's end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    /// Where: a place...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    /// ...or an actor (0: the first), which it moves with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<usize>,
    /// A bone of the actor ("hand_r") or the model it holds ("sword").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Where beams and dashes go: a place [x, y, z] or an actor's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<FilmTarget>,
    /// The bone of the target it goes to, or the model it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_part: Option<String>,
    /// From the middle of `part`, metres in its own frame: forward, up, right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
    /// Instead of `dir`: where `part` looks or points.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aims: bool,
    /// Actors that stay, besides `actor` and `target`, while a backdrop of
    /// it hides the world.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Colours in place of its own: {"main": "#40a0ff"}.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum FilmTarget {
    Actor(usize),
    Pos([f64; 3]),
}

/// The effects a film uses, read once.
#[derive(Default)]
pub(super) struct Book {
    /// Height of the film's ground.
    ground: f64,
    flares: HashMap<String, Arc<Flare>>,
    sets: HashMap<String, Arc<Effects>>,
}

impl Shelf for Book {
    fn flare(&self, name: &str) -> Result<Arc<Flare>, String> {
        self.flares.get(name).cloned().ok_or_else(|| format!("there is no effect '{name}'"))
    }
    fn set(&self, name: &str) -> Result<Arc<Effects>, String> {
        self.sets.get(name).cloned().ok_or_else(|| format!("there is no set '{name}'"))
    }
    fn floor(&self, _: DVec3) -> Option<f64> {
        Some(self.ground)
    }
}

/// The text of an effect or a set: beside the film, in the project the
/// film lies in, or a ready one.
fn text(folder: &Path, name: &str, set: bool) -> Option<String> {
    let file = format!("{name}.{}", if set { "set" } else { "flare" });
    // Names only: nothing outside is read.
    if voxel_project::validate_name("effect", name).is_err() {
        return None;
    }
    let mut places: Vec<PathBuf> = vec![folder.join(&file)];
    places.extend(folder.ancestors().map(|d| d.join("assets").join("flares").join(&file)));
    let ready = || {
        if set {
            crate::session::flares::builtin_set(name)
        } else {
            crate::session::flares::builtin(name)
        }
    };
    places
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .or_else(|| ready().map(str::to_string))
}

impl Book {
    fn flare(&mut self, folder: &Path, name: &str) -> ApiResult<()> {
        if self.flares.contains_key(name) {
            return Ok(());
        }
        let t = text(folder, name, false).ok_or_else(|| {
            ApiError::invalid("name", format!("there is no effect '{name}'"))
                .with_hint("write it with flare_write, or see flare_list for the ready ones")
        })?;
        let f = crate::session::flares::parse_with(&t, &|n| text(folder, n, false)).map_err(|e| ApiError {
            message: format!("{name}: {}", e.message),
            field: Some("name".into()),
            ..e
        })?;
        self.flares.insert(name.into(), Arc::new(f));
        Ok(())
    }

    fn set(&mut self, folder: &Path, name: &str) -> ApiResult<()> {
        let t = text(folder, name, true)
            .ok_or_else(|| ApiError::invalid("set", format!("there is no set of effects '{name}'")).with_hint("flare_list shows them"))?;
        let s = voxel_flare::parse_set(&t).map_err(|e| ApiError::invalid("set", format!("{name}: {e}")).with_hint(e.hint))?;
        for n in s.on.values().flatten() {
            self.flare(folder, n)?;
        }
        self.sets.insert(name.into(), Arc::new(s));
        Ok(())
    }

    /// Reads what the film names; mistakes name the entry of `flares`.
    pub(super) fn read(film: &Film, players: &[Player], folder: &Path) -> ApiResult<Self> {
        let mut b = Self {
            ground: film.ground,
            ..Self::default()
        };
        for (i, f) in film.flares.iter().enumerate() {
            b.entry(film, players, folder, f).map_err(|e| e.in_field(&format!("flares[{i}]")))?;
        }
        Ok(b)
    }

    fn entry(&mut self, film: &Film, players: &[Player], folder: &Path, f: &FilmFlare) -> ApiResult<()> {
        match (&f.name, &f.set) {
            (Some(n), None) => self.flare(folder, n)?,
            (None, Some(n)) if f.actor.is_some() => self.set(folder, n)?,
            (None, Some(_)) => {
                return Err(ApiError::invalid(
                    "actor",
                    "a set needs the actor whose movement starts its effects",
                ));
            }
            _ => {
                return Err(ApiError::invalid(
                    "name",
                    "give name (an effect) or set (a set of effects), one of them",
                ));
            }
        }
        if f.name.is_some() && f.actor.is_some() == f.pos.is_some() {
            return Err(ApiError::invalid("pos", "give pos (a place) or actor, one of them"));
        }
        let actor = |field: &str, n: usize| {
            players.get(n).ok_or_else(|| {
                ApiError::invalid(
                    field,
                    format!("there is no actor {n}: the film has {} (the first is 0)", players.len()),
                )
            })
        };
        let has = |field: &str, n: usize, part: &str| {
            let b = body(actor(field, n)?, &film.actors[n], &HashMap::new(), 0.0);
            let held = film.actors[n].held.iter().any(|h| h.model == *part);
            if held || b.has(part) {
                return Ok(());
            }
            Err(ApiError::invalid(field, format!("actor {n} has no part '{part}'"))
                .with_hint(format!("its bones: {}", b.names().join(", "))))
        };
        if let Some(n) = f.actor {
            actor("actor", n)?;
            if let Some(part) = &f.part {
                has("part", n, part)?;
            }
        } else if f.part.is_some() {
            return Err(ApiError::invalid("part", "a part needs the actor it belongs to"));
        }
        if let Some(FilmTarget::Actor(n)) = f.target {
            actor("target", n)?;
        }
        match (&f.target_part, f.target) {
            (Some(p), Some(FilmTarget::Actor(n))) => has("target_part", n, p)?,
            (Some(_), _) => return Err(ApiError::invalid("target_part", "it needs an actor as target")),
            _ => {}
        }
        if f.aims && (f.part.is_none() || f.dir.is_some()) {
            return Err(ApiError::invalid("aims", "it needs a part, and no dir"));
        }
        for &n in &f.with {
            actor("with", n)?;
        }
        if !(0.0..=film.seconds).contains(&f.at) {
            return Err(ApiError::invalid("at", format!("0 to {} s, the film's length", film.seconds)));
        }
        if f.scale.is_some_and(|s| !(SCALE[0]..=SCALE[1]).contains(&s)) {
            return Err(ApiError::invalid("scale", format!("{} to {}", SCALE[0], SCALE[1])));
        }
        for (n, c) in &f.colors {
            if colour(c).is_none() {
                return Err(ApiError::invalid(format!("colors.{n}"), format!("'{c}' is not \"#rrggbb\"")));
            }
        }
        Ok(())
    }
}

/// An actor's bones, and what it holds, at one moment.
fn body(p: &Player, a: &super::Actor, shapes: &HashMap<String, Shape>, t: f64) -> Body {
    let now = placed(p, t);
    let shift = DVec3::from_array(a.pos);
    let bones = &p.motion.body.bones;
    let low = |at: &[DVec3]| at.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    let high = p.rest.at.iter().map(|p| p.y).fold(0.0, f64::max);
    let ahead = now.rot.first().map_or(DVec3::X, |q| *q * DVec3::X);
    let root = now.at.first().copied().unwrap_or_default();
    let height = high * 1.08;
    let mut parts = Vec::with_capacity(bones.len() + a.held.len());
    for (i, b) in bones.iter().enumerate() {
        let next = bones.iter().position(|c| c.parent == Some(i));
        let end = match (next, b.tip) {
            (Some(c), _) => now.at[c],
            (None, Some(tip)) => now.at[i] + now.rot[i] * tip,
            (None, None) => now.at[i] + now.rot[i] * b.at.normalize_or(DVec3::NEG_Y) * 0.1,
        };
        parts.push(PartSpot {
            name: b.name.clone(),
            at: shift + (now.at[i] + end) * 0.5,
            rot: now.rot[i],
            line: [shift + now.at[i], shift + end],
            on: None,
            limb: Some(Limb {
                ends: [shift + now.at[i], shift + end],
                radius: thick(&b.name, height) as f32,
            }),
        });
    }
    for h in &a.held {
        let (Some(i), Some(s)) = (bones.iter().position(|b| b.name == h.bone), shapes.get(&h.model)) else {
            continue;
        };
        let grip = shift + now.at[i] + now.rot[i] * DVec3::from_array(h.at);
        // A smooth person's fist holds things in its palm, their up side
        // forward (as `film::person` draws them).
        let rests = |q: DQuat| {
            if p.person.is_some() {
                q * DQuat::from_rotation_z(-FRAC_PI_2)
            } else {
                q
            }
        };
        let rot = super::aim(&h.aim, t).unwrap_or(rests(now.rot[i]));
        let grip = if p.person.is_some() {
            shift + now.at[i] + now.rot[i] * (DVec3::NEG_Y * height * 0.045) + rot * DVec3::from_array(h.at)
        } else {
            grip
        };
        let half = s.model.size().as_dvec3() * s.voxel * 0.5;
        let long = half.max_element();
        let along = [DVec3::X, DVec3::Y, DVec3::Z]
            .into_iter()
            .find(|v| half.dot(*v) >= long)
            .unwrap_or(DVec3::Y);
        let mut line = [-1.0, 1.0].map(|k| grip + rot * (s.middle + along * long * k));
        if line[1].distance_squared(grip) < line[0].distance_squared(grip) {
            line.swap(0, 1);
        }
        parts.push(PartSpot {
            name: h.model.clone(),
            at: grip + rot * s.middle,
            rot,
            line,
            on: Some(h.bone.clone()),
            limb: None,
        });
    }
    let feet = DVec3::new(shift.x + root.x, shift.y + low(&now.at) - low(&p.rest.at), shift.z + root.z);
    Body {
        feet,
        stands: feet,
        yaw: ahead.z.atan2(ahead.x).to_degrees(),
        height,
        breadth: height * 0.3,
        scale: 1.0,
        parts,
    }
}

/// The moments of a movement at the seconds they play, on its bones. One on
/// a thing the movement holds has that thing's line, from the fist to its
/// tip, on the hand's bone.
pub(super) fn events(kata: &voxel_kata::Kata, body: &voxel_kata::Body) -> Vec<Moment> {
    let one = |e: &voxel_kata::lang::Event| {
        let on = kata.side_of(e);
        let held = body.held.iter().find(|h| Some(&h.name) == on.as_ref());
        Moment {
            name: e.name.clone(),
            t: kata.played(e.t),
            until: e.until.map(|u| kata.played(u)),
            part: held.map(|h| body.bones[h.hand].name.clone()).or(on),
            line: held.map(|h| {
                let fist = h.grasp.palm;
                [fist, fist + h.grasp.along * h.length].map(|v| v.to_array())
            }),
        }
    };
    kata.events.iter().map(one).collect()
}

/// An actor's number for the runner.
fn id(actor: usize) -> u32 {
    actor as u32 + 1
}

enum Begins<'a> {
    Cue(u32, &'a FilmFlare, &'a str),
    Moment(u32, Moment),
}

impl super::Set {
    /// What the film's effects show at `t` seconds to a camera; put it
    /// into the scene with [`crate::flare_run::put`].
    pub fn flares(&self, t: f64, camera: &CameraPose, aspect: f32) -> Frame {
        self.flares_alone(t, camera, aspect).0
    }

    /// The same, and who is in the picture while a backdrop hides the world.
    fn flares_alone(&self, t: f64, camera: &CameraPose, aspect: f32) -> (Frame, Option<Alone>) {
        let film = &self.film;
        if film.flares.is_empty() {
            return Default::default();
        }
        let mut run = Flares::default();
        let mut list: Vec<(f64, Begins<'_>)> = Vec::new();
        let mut sets = Vec::new();
        let mut watched: Vec<usize> = Vec::new();
        for (i, f) in film.flares.iter().enumerate() {
            watched.extend(f.actor);
            if let Some(FilmTarget::Actor(n)) = f.target {
                watched.push(n);
            }
            watched.extend(&f.with);
            let named = f.actor.is_some() || matches!(f.target, Some(FilmTarget::Actor(_))) || !f.with.is_empty();
            // A backdrop that names nobody is about them all.
            if !named {
                watched.extend(0..self.players.len());
            }
            if let Some(n) = &f.name {
                list.push((f.at, Begins::Cue(1000 + i as u32, f, n)));
            }
            if let (Some(set), Some(n)) = (&f.set, f.actor) {
                sets.push(SetOn {
                    entity: id(n),
                    set: set.clone(),
                    colors: f.colors.clone(),
                });
                let end = f.until.unwrap_or(film.seconds);
                let p = &self.players[n];
                let round = p.motion.length();
                for e in &p.events {
                    let mut at = e.t;
                    while at <= end {
                        if at >= f.at {
                            let mut m = e.clone();
                            // What it holds in the film goes before what the
                            // movement was made for.
                            if let Some(h) = film.actors[n].held.iter().find(|h| Some(&h.bone) == m.part.as_ref())
                                && m.line.is_some()
                            {
                                (m.part, m.line) = (Some(h.model.clone()), None);
                            }
                            m.until = m.until.map(|u| at + u - e.t);
                            m.t = at;
                            list.push((at, Begins::Moment(id(n), m)));
                        }
                        if !p.motion.looped || round <= 0.0 {
                            break;
                        }
                        at += round;
                    }
                }
            }
        }
        list.retain(|(at, _)| *at <= t);
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        watched.sort_unstable();
        watched.dedup();
        let track = |run: &mut Flares, at: f64| {
            for &n in &watched {
                run.track(id(n), at, body(&self.players[n], &film.actors[n], &self.shapes, at));
            }
        };
        run.sets(&self.book, &sets, 0.0);
        for (at, b) in &list {
            // Where it begins is noted before the look back below.
            track(&mut run, *at);
            match b {
                Begins::Moment(who, m) => {
                    run.moment(&self.book, *who, m);
                }
                Begins::Cue(n, f, name) => {
                    let cue = Cue {
                        id: *n,
                        name: name.to_string(),
                        start: 0,
                        pos: f.pos.unwrap_or_default(),
                        entity: f.actor.map(id),
                        part: f.part.clone(),
                        target: f.target.map(|t| match t {
                            FilmTarget::Actor(n) => Target::Entity(id(n)),
                            FilmTarget::Pos(p) => Target::Pos(p),
                        }),
                        target_part: f.target_part.clone(),
                        offset: f.offset,
                        aims: f.aims,
                        with: f.with.iter().map(|n| id(*n)).collect(),
                        dir: f.dir,
                        scale: f.scale,
                        colors: f.colors.clone(),
                        stop: None,
                        player: None,
                    };
                    run.start_at(&self.book, cue, *at, f.until);
                }
            }
            run.settle(*at);
        }
        let step = 1.0 / 120.0;
        for i in (0..=((LOOK_BACK + 0.05) / step) as usize).rev() {
            let at = t - i as f64 * step;
            if at >= 0.0 {
                track(&mut run, at);
            }
        }
        let out = run.look(t, &Flares::view(camera, aspect));
        (out, run.alone(t, |_| true))
    }
}

/// Several pictures laid over each other in linear light: motion blur.
fn mean(list: &[Image]) -> Image {
    let n = list.len() as f32;
    let mut out = list[0].clone();
    if list.len() > 1 {
        let up: Vec<f32> = (0..256).map(|v| (v as f32 / 255.0).powf(2.2)).collect();
        for i in 0..out.rgba.len() {
            let s: f32 = list.iter().map(|m| up[m.rgba[i] as usize]).sum::<f32>() / n;
            out.rgba[i] = (s.powf(1.0 / 2.2) * 255.0).round() as u8;
        }
    }
    out
}

impl super::Set {
    /// The film at `t` seconds as it is drawn for the video: with motion
    /// blur where it has some, and effects sharp over it.
    pub fn picture(&mut self, gpu: &dyn WorldRenderer, t: f64, (width, height): (u32, u32), cancel: &Cancel) -> ApiResult<Image> {
        let view = |camera: CameraPose| ViewRequest {
            camera,
            width,
            height,
            view: Default::default(),
            frames: None,
        };
        let camera = self.camera(t);
        let (mut shown, alone) = self.flares_alone(t, &camera, width as f32 / height.max(1) as f32);
        let moments = self.moments(t);
        // Lamps belong to the world and are blurred with it; so does the
        // shake, or the parts would not fit together.
        let bare = Frame {
            lamps: shown.lamps.clone(),
            stay: shown.stay.clone(),
            screen: Screen {
                shake: shown.screen.shake,
                backdrop: shown.screen.backdrop,
                ..Default::default()
            },
            ..Default::default()
        };
        let sharp = moments.len() == 1;
        let mut shots = Vec::with_capacity(moments.len());
        for m in moments {
            let mut world = self.scene_of(m, alone.as_ref())?;
            crate::flare_run::put(&mut world, if sharp { shown.clone() } else { bare.clone() });
            shots.push(gpu.render(&world, &[view(self.camera(m))], cancel)?.remove(0));
        }
        let under = mean(&shots);
        // It is painted already, behind the blur.
        shown.screen.backdrop = None;
        if sharp || shown.is_plain() {
            return Ok(under);
        }
        // Bodies hide effects where they are in the middle of the blur,
        // which is the moment the effects are worked out for.
        let mut world = self.scene_of(t, alone.as_ref())?;
        crate::flare_run::put(&mut world, shown);
        gpu.render_over(&world, &view(camera), under, cancel)
    }
}
