//! Effects written in Flare in a film: hits, auras, trails, flashes. They
//! are worked out anew for every picture from the film's file, like the
//! rest of it, so any moment can be drawn by itself.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_flare::{Flare, Frame, LOOK_BACK, Set as Effects};

use super::{Film, Player, Shape, placed};
use crate::error::{ApiError, ApiResult};
use crate::flare_run::{Body, Cue, Flares, Moment, PartSpot, SCALE, SetOn, Shelf, Target, colour};
use crate::render::{CameraPose, Image};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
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
        let f = crate::session::flares::parse(&t).map_err(|e| ApiError {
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
        let mut b = Self::default();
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
        if let Some(n) = f.actor {
            let p = actor("actor", n)?;
            if let Some(part) = &f.part {
                let b = body(p, &film.actors[n], &HashMap::new(), 0.0);
                let held = film.actors[n].held.iter().any(|h| h.model == *part);
                if !held && !b.has(part) {
                    return Err(ApiError::invalid("part", format!("actor {n} has no part '{part}'"))
                        .with_hint(format!("its bones: {}", b.names().join(", "))));
                }
            }
        } else if f.part.is_some() {
            return Err(ApiError::invalid("part", "a part needs the actor it belongs to"));
        }
        if let Some(FilmTarget::Actor(n)) = f.target {
            actor("target", n)?;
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
        });
    }
    for h in &a.held {
        let (Some(i), Some(s)) = (bones.iter().position(|b| b.name == h.bone), shapes.get(&h.model)) else {
            continue;
        };
        let grip = shift + now.at[i] + now.rot[i] * DVec3::from_array(h.at);
        let rot = super::aim(&h.aim, t).unwrap_or(now.rot[i]);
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
        });
    }
    Body {
        feet: DVec3::new(shift.x + root.x, shift.y + low(&now.at) - low(&p.rest.at), shift.z + root.z),
        yaw: ahead.z.atan2(ahead.x).to_degrees(),
        height,
        breadth: height * 0.3,
        parts,
    }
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
        let film = &self.film;
        if film.flares.is_empty() {
            return Frame::default();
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
                // FLARE-KATA: `until`, `part` and `line` of a movement's
                // events go into the moment here.
                for (at, name) in &p.events {
                    let mut at = *at;
                    while at <= end {
                        if at >= f.at {
                            let m = Moment {
                                name: name.clone(),
                                t: at,
                                ..Default::default()
                            };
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
        run.look(t, &Flares::view(camera, aspect))
    }
}

/// A picture with motion blur and sharp effects: `mean` is the blurred
/// picture without effects, `plain` the sharp one without them and `shown`
/// the sharp one with them. `whole`: the sharp one with only what happens
/// to the whole picture (a flash, darkness), when anything does.
pub fn crisp(mean: &Image, plain: &Image, shown: &Image, whole: Option<&Image>) -> Image {
    let mut out = shown.clone();
    let whole = whole.unwrap_or(plain);
    let px = |m: &Image, i: usize| [0, 1, 2].map(|k| m.rgba[i + k] as f32);
    for i in (0..out.rgba.len()).step_by(4) {
        let (m, p, s, w) = (px(mean, i), px(plain, i), px(shown, i), px(whole, i));
        // How much of the pixel an effect's own shape covers: there the
        // blur of what is behind must not show through.
        let own = (0..3).map(|k| (s[k] - w[k]).abs()).fold(0.0, f32::max);
        let clear = (1.0 - own / 24.0).max(0.0);
        // A darkened picture has a darker blur.
        let (a, b) = (w.iter().sum::<f32>(), p.iter().sum::<f32>());
        let dim = if b > 1.0 { (a / b).min(1.0) } else { 1.0 };
        for k in 0..3 {
            out.rgba[i + k] = (s[k] + (m[k] - p[k]) * clear * dim).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}
