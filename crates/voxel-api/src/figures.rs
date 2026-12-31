//! Entities as the moving voxel objects a renderer draws over the world:
//! props and debris as their models, rigged characters as their parts
//! posed by a clip, or as the smooth figure the rig names. The editor's viewport and the headless renderer draw
//! the same objects from the same rules, so an agent's picture matches
//! what a player sees.
//!
//! Poses here have no history: a figure's pose depends only on its clip
//! and the game time, so the same game state always gives the same
//! picture.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DAffine3, DMat3, DQuat, DVec3};
use voxel_anim::own::OwnBody;
use voxel_anim::{LocalPose, Motion, Pace, Playing, Rig, pick_clip};
use voxel_gen::VoxelModel;
use voxel_sim::acting::Acting;
use voxel_sim::drawn::Drawn;
use voxel_sim::entity::BODY_PART;
use voxel_sim::{Attachment, Collapse};

use super::act::{Actor, Cast, act, ground};
use super::collapse;
use crate::people::{Moved, ScenePerson, mould};
use crate::render::SceneObject;
use crate::session::Session;

/// Something to draw, as a game or a level knows it.
#[derive(Clone, Copy, Debug)]
pub struct Figure<'a> {
    /// The entity it is, for others that reach for it.
    pub id: u32,
    /// Feet (bottom centre) of an upright thing; the box centre when `rot`
    /// is given.
    pub pos: DVec3,
    /// Facing, degrees (0 = +x, 90 = +z).
    pub yaw: f64,
    /// Full orientation (x, y, z, w) of a tumbling thing (debris).
    pub rot: Option<[f64; 4]>,
    /// Drawn this many times its model's size.
    pub scale: f64,
    /// Prefab (or `#<hash>` model) drawn when there is no rig.
    pub model: Option<&'a str>,
    /// Rig drawn from its parts.
    pub rig: Option<&'a str>,
    /// A clip a script started (see [`playing`]).
    pub clip: Option<Playing<'a>>,
    /// How it moves, to pick idle, walk, run, jump or fall when no script
    /// chose a clip.
    pub motion: Motion,
    /// Models carried on its parts (`game.attach`).
    pub attached: &'a [Attachment],
    /// A building coming down: `model` as it stood, on `pos`.
    pub collapse: Option<&'a Collapse>,
    /// What its script has it reach for, look at and stand on.
    pub acting: Option<&'a Acting>,
    /// The body and the face it is drawn with, bent and held.
    pub drawn: Option<&'a Drawn>,
    /// Colours it is drawn in instead of its model's own, by name.
    pub colours: Option<&'a voxel_sim::entity::Colours>,
    /// The picture is taken through its eyes, and shows its own body.
    pub own: Option<Own<'a>>,
}

/// How a player sees their own body (`game.set_camera{body = ...}`).
#[derive(Clone, Copy, Debug)]
pub struct Own<'a> {
    pub body: &'a OwnBody,
    /// Metres of the camera above the feet.
    pub eye: f64,
    /// Degrees it looks up.
    pub pitch: f64,
}

impl Own<'_> {
    /// Sets up the pose of a figure drawn `scale` times its size.
    pub fn pose(&self, rig: &Rig, local: &mut LocalPose, scale: f64) {
        self.body.pose(rig, local, self.eye / scale.max(1e-6), self.pitch);
    }
}

/// What it carries but for what hangs on parts that are left out.
pub fn shown_on(own: &OwnBody, rig: &Rig, attached: &[Attachment]) -> Vec<Attachment> {
    let hidden = own.hidden(rig);
    let there = |a: &&Attachment| rig.part_index(&a.part).is_none_or(|i| !hidden[i]);
    attached.iter().filter(there).cloned().collect()
}

/// An entity's clip in seconds of game time.
pub fn playing(a: &voxel_sim::entity::Anim) -> Playing<'_> {
    let s = |tick: u64| tick as f64 * voxel_sim::DT;
    let pace = |a: &voxel_sim::entity::Anim| Pace {
        since: s(a.since()),
        at: a.at.unwrap_or(0.0),
        speed: a.speed(),
    };
    Playing {
        clip: &a.clip,
        start: s(a.start),
        over: a.over.as_deref(),
        fade: a.fade,
        pace: pace(a),
        end: a.end,
        before: a.before.as_deref().map(|b| voxel_anim::Before {
            clip: &b.clip,
            over: b.over.as_deref().unwrap_or("*"),
            fade: b.fade,
            pace: pace(b),
        }),
    }
}

/// Standing still on the ground.
pub const STILL: Motion = Motion {
    speed: 0.0,
    on_ground: true,
    rise: 0.0,
    water: voxel_anim::Water::Out,
};

type Loaded = Option<(String, Arc<VoxelModel>, f64)>;

static NONE: voxel_sim::entity::Colours = voxel_sim::entity::Colours::new();

/// The colours a thing of `model` is drawn in, and the ones its model names.
fn paint(
    session: &Session,
    colours: &voxel_sim::entity::Colours,
    model: &str,
) -> (crate::render::SceneColours, Arc<[crate::models::PrefabColour]>) {
    match crate::render::scene_colours(colours) {
        None => (None, Default::default()),
        Some(c) => (Some(c), session.prefab_colours(model).into()),
    }
}

/// The models `f` carries on `part`; `at` gives the point and the turn an
/// offset is measured in.
fn carry(
    session: &Session,
    out: &mut Vec<SceneObject>,
    f: &Figure<'_>,
    part: &str,
    model: &mut impl FnMut(&str) -> Loaded,
    at: impl Fn(DVec3) -> (DVec3, DQuat),
) {
    for a in f.attached.iter().filter(|a| a.part == part) {
        let (centre, rot) = at(DVec3::from_array(a.offset.unwrap_or([0.0; 3])));
        if let Some((key, m, vs)) = model(&a.model) {
            let (position, rotation, scale) = a.place(centre, rot, f.pos, f.scale);
            let (colours, names) = paint(session, &a.colours, &a.model);
            out.push(SceneObject {
                key,
                model: m,
                position,
                rotation,
                voxel_size: vs * scale,
                warp: glam::DMat3::IDENTITY,
                colours,
                names,
            });
        }
    }
}

/// A rig with the body and the face it is drawn with.
type Seen<'a> = (
    &'a str,
    Option<(&'a Option<String>, &'a std::collections::BTreeMap<String, String>)>,
);

/// The figures of one picture, for those that reach for each other.
struct Stage<'a> {
    session: &'a Session,
    figures: &'a [Figure<'a>],
    world: Option<std::cell::RefCell<super::entities::SimWorld>>,
    t: f64,
}

impl<'a> Stage<'a> {
    fn new(session: &'a Session, figures: &'a [Figure<'a>], t: f64) -> Self {
        let feet = figures.iter().any(|f| f.acting.is_some_and(|a| a.feet.is_some()));
        Self {
            session,
            figures,
            world: feet.then(|| session.sim_world().ok().map(Into::into)).flatten(),
            t,
        }
    }
}

impl Cast for Stage<'_> {
    fn actor(&self, id: u32) -> Option<Actor> {
        let f = self.figures.iter().find(|f| f.id == id)?;
        let figure = f.rig.and_then(|r| {
            let mut rig = self.session.rig_drawn(r, f.drawn).ok()?;
            if let Some(o) = f.own {
                rig = Arc::new(o.body.rig(&rig));
            }
            let t = f.drawn.map_or(self.t, |d| d.moment(self.t));
            let mut local = rig.pose_with(pick_clip(&rig, f.motion), f.clip, t);
            if let Some(o) = f.own {
                o.pose(&rig, &mut local, f.scale);
            }
            Some((rig, local))
        });
        Some(Actor {
            id,
            pos: f.pos,
            yaw: f.yaw,
            rot: f.rot,
            scale: f.scale,
            figure,
            acting: f.acting.cloned().map(Box::new),
            drawn: f.drawn.cloned().map(Box::new),
            on_ground: f.motion.on_ground,
        })
    }

    fn ground(&self, p: DVec3, most: f64) -> Option<f64> {
        ground(&mut *self.world.as_ref()?.borrow_mut(), p, most)
    }
}

impl Session {
    /// What draws `figures` at game time `t` (seconds): voxel objects, and
    /// smooth figures and things. Things whose model or rig cannot be
    /// loaded are left out (the level checks report them).
    pub fn scene(&self, figures: &[Figure<'_>], t: f64) -> (Vec<SceneObject>, Vec<ScenePerson>) {
        let mut people = Vec::new();
        let mut smooth: HashMap<Seen, Option<Moved>> = HashMap::new();
        let mut rigs: HashMap<Seen, Option<Arc<Rig>>> = HashMap::new();
        let mut models: HashMap<String, Loaded> = HashMap::new();
        let mut model = |name: &str| -> Loaded {
            models
                .entry(name.to_string())
                .or_insert_with(|| self.prefab_object(name).ok())
                .clone()
        };
        let mut out = Vec::new();
        // Many at once are drawn with fewer pieces.
        let detail = u8::from(figures.iter().filter(|f| f.collapse.is_some()).count() > 6);
        let stage = Stage::new(self, figures, t);
        for f in figures {
            if let Some(c) = f.collapse {
                if let Some((key, m, _)) = f.model.and_then(&mut model) {
                    self.falling(&mut out, f.pos, (&key, &m), c, detail, t);
                }
                continue;
            }
            if let Some(d) = f.drawn {
                let turn = DQuat::from_rotation_y(-f.yaw.to_radians());
                let turn = f.rot.map_or(turn, |q| DQuat::from_array(q).normalize());
                for x in super::act::moving(d, f.pos, turn, f.scale) {
                    if let Some((key, m, vs)) = model(&x.model) {
                        out.push(SceneObject {
                            key,
                            model: m,
                            position: x.position,
                            rotation: x.rotation,
                            voxel_size: vs * x.scale,
                            warp: x.warp,
                            colours: None,
                            names: Default::default(),
                        });
                    }
                }
            }
            if let Some(r) = f.rig {
                let look = f.drawn.map(|d| (&d.model, &d.parts));
                let Some(rig) = rigs.entry((r, look)).or_insert_with(|| self.rig_drawn(r, f.drawn).ok()) else {
                    continue;
                };
                let (kept, own): (Vec<Attachment>, Rig);
                let (mut f, mut rig) = (*f, &**rig);
                if let Some(o) = f.own {
                    (kept, own) = (shown_on(o.body, rig, f.attached), o.body.rig(rig));
                    (f.attached, rig) = (&kept, &own);
                }
                let mut local = rig.pose_with(pick_clip(rig, f.motion), f.clip, f.drawn.map_or(t, |d| d.moment(t)));
                if let Some(o) = f.own {
                    o.pose(rig, &mut local, f.scale);
                }
                if (f.acting.is_some() || f.drawn.is_some())
                    && let Some(mut a) = stage.actor(f.id)
                {
                    act(&stage, &mut a, t, |_| {});
                    local = a.figure.map_or(local, |a| a.1);
                }
                let placed = rig.place(&local, f.pos, f.yaw);
                let warps = rig.warps(&local, f.yaw);
                let warp = |i: usize| warps.get(i).copied().unwrap_or(DMat3::IDENTITY);
                let body = smooth.entry((r, look)).or_insert_with(|| {
                    self.rig_person(rig).unwrap_or_else(|e| {
                        log::warn!("rig '{r}': {}; its voxel parts are drawn", e.message);
                        None
                    })
                });
                if let Some(body) = body {
                    let turn = DQuat::from_rotation_y(-f.yaw.to_radians());
                    let place = DAffine3::from_scale_rotation_translation(DVec3::splat(f.scale), turn, f.pos);
                    people.push(body.posed(rig, &local, place, f.attached.iter().map(|a| a.part.as_str())));
                }
                for &(i, position, rotation) in &placed {
                    carry(self, &mut out, &f, &rig.parts[i].name, &mut model, |o| rig.hold(&placed, i, o));
                    if body.is_none()
                        && !rig.parts[i].model.is_empty()
                        && let Some((key, m, vs)) = model(&rig.parts[i].model)
                    {
                        // A bigger or smaller figure grows from its feet,
                        // as the game window draws it.
                        let (colours, names) = paint(self, f.colours.unwrap_or(&NONE), &rig.parts[i].model);
                        out.push(SceneObject {
                            key,
                            model: m,
                            position: f.pos + (position - f.pos) * f.scale,
                            rotation,
                            voxel_size: vs * f.scale,
                            warp: warp(i),
                            colours,
                            names,
                        });
                    }
                }
            } else if let Some(name) = f.model
                && let Some((key, m, vs)) = model(name)
            {
                let (position, rotation) = match f.rot {
                    Some(q) => (f.pos, DQuat::from_array(q).normalize()),
                    None => (
                        f.pos + DVec3::Y * (m.size().y as f64 * vs * f.scale * 0.5),
                        // Positive angles turn +x towards +z.
                        DQuat::from_rotation_y(-f.yaw.to_radians()),
                    ),
                };
                let (colours, names) = paint(self, f.colours.unwrap_or(&NONE), name);
                out.push(SceneObject {
                    key,
                    model: m,
                    position,
                    rotation,
                    voxel_size: vs * f.scale,
                    warp: glam::DMat3::IDENTITY,
                    colours,
                    names,
                });
                let turn = DQuat::from_rotation_y(-f.yaw.to_radians());
                let turn = f.rot.map_or(turn, |q| DQuat::from_array(q).normalize());
                carry(self, &mut out, f, BODY_PART, &mut model, |_| (f.pos, turn));
            }
        }
        self.smooth_things(&mut out, &mut people, &models);
        (out, people)
    }

    /// A building coming down at game time `t`: its pieces and dust.
    fn falling(&self, out: &mut Vec<SceneObject>, foot: DVec3, (key, model): (&str, &VoxelModel), c: &Collapse, detail: u8, t: f64) {
        let age = t - c.start as f64 * voxel_sim::DT;
        if age < 0.0 {
            return;
        }
        for (i, (m, voxel, middle)) in collapse::models(key, model, c, detail).iter().enumerate() {
            if let Some((at, rotation)) = collapse::piece_at(c, i, *middle, m.size().as_dvec3() * *voxel, age) {
                out.push(SceneObject {
                    // Renderers tell models apart by what a key starts with.
                    key: format!("piece-{i}-{detail}-{:x}-{key}", c.seed),
                    model: m.clone(),
                    position: foot + at,
                    rotation,
                    voxel_size: *voxel,
                    warp: glam::DMat3::IDENTITY,
                    colours: None,
                    names: Default::default(),
                });
            }
        }
        let mut puffs = Vec::new();
        collapse::dust_at(c, detail, age, &mut puffs);
        let Ok(id) = self.materials().resolve("material", &c.dust_material.as_str().into()) else {
            return;
        };
        let Some(cube) = VoxelModel::new(glam::IVec3::ONE, vec![id]).map(Arc::new) else {
            return;
        };
        out.extend(puffs.iter().map(|p| SceneObject {
            key: format!("particle:{id}"),
            model: cube.clone(),
            position: foot + p.pos,
            rotation: p.turn,
            voxel_size: p.size,
            warp: glam::DMat3::IDENTITY,
            colours: None,
            names: Default::default(),
        }));
    }

    /// Things with a smooth model of their own go from `out` to `people`.
    fn smooth_things(&self, out: &mut Vec<SceneObject>, people: &mut Vec<ScenePerson>, models: &HashMap<String, Loaded>) {
        let mut things = HashMap::new();
        for (name, m) in models {
            if let Some((key, _, vs)) = m
                && let Ok(saved) = self.clay_smooth(name)
            {
                match mould::get(&saved) {
                    Ok(m) => drop(things.insert(key.clone(), (m, *vs))),
                    Err(e) => log::warn!("smooth model '{name}': {e}"),
                }
            }
        }
        out.retain(|o| {
            let Some((m, vs)) = things.get(&o.key) else { return true };
            let place = DAffine3::from_scale_rotation_translation(DVec3::splat(o.voxel_size / vs), o.rotation, o.position);
            people.push(m.still(place));
            false
        });
    }

    /// A figure in a pose with what it carries, `place` from its space
    /// (feet at the origin, facing +x) to the world.
    pub(crate) fn posed_scene(
        &self,
        rig: &Rig,
        local: &LocalPose,
        attached: &[Attachment],
        place: DAffine3,
    ) -> (Vec<SceneObject>, Vec<ScenePerson>) {
        let (mut out, mut people) = self.carried(rig, local, DVec3::ZERO, attached);
        match self.rig_person(rig) {
            Ok(Some(body)) => people.push(body.posed(rig, local, DAffine3::IDENTITY, attached.iter().map(|a| a.part.as_str()))),
            _ => {
                let warps = rig.warps(local, 0.0);
                for (i, position, rotation) in rig.place(local, DVec3::ZERO, 0.0) {
                    if !rig.parts[i].model.is_empty()
                        && let Ok((key, model, voxel_size)) = self.prefab_object(&rig.parts[i].model)
                    {
                        out.push(SceneObject {
                            key,
                            model,
                            position,
                            rotation,
                            voxel_size,
                            warp: warps.get(i).copied().unwrap_or(DMat3::IDENTITY),
                            colours: None,
                            names: Default::default(),
                        });
                    }
                }
            }
        }
        let (scale, turn, _) = place.to_scale_rotation_translation();
        let m = DMat3::from_quat(turn);
        for o in &mut out {
            o.position = place.transform_point3(o.position);
            o.rotation = (turn * o.rotation).normalize();
            o.voxel_size *= scale.x;
            o.warp = m * o.warp * m.transpose();
        }
        for p in &mut people {
            p.place = place * p.place;
        }
        (out, people)
    }

    /// What a figure at `pos`, facing +x, carries in this pose.
    pub fn carried(&self, rig: &Rig, local: &LocalPose, pos: DVec3, attached: &[Attachment]) -> (Vec<SceneObject>, Vec<ScenePerson>) {
        let f = Figure {
            id: 0,
            pos,
            yaw: 0.0,
            rot: None,
            scale: 1.0,
            model: None,
            rig: None,
            clip: None,
            motion: STILL,
            attached,
            collapse: None,
            acting: None,
            drawn: None,
            colours: None,
            own: None,
        };
        let models: HashMap<String, Loaded> = attached
            .iter()
            .map(|a| (a.model.clone(), self.prefab_object(&a.model).ok()))
            .collect();
        let (mut out, mut people) = (Vec::new(), Vec::new());
        let placed = rig.place(local, pos, 0.0);
        for &(i, ..) in &placed {
            let mut model = |n: &str| models.get(n).cloned().flatten();
            carry(self, &mut out, &f, &rig.parts[i].name, &mut model, |o| rig.hold(&placed, i, o));
        }
        self.smooth_things(&mut out, &mut people, &models);
        (out, people)
    }

    /// The open world's level entities to draw: props as their models,
    /// rigged entities standing in their idle clip at its start.
    pub fn level_scene(&self) -> (Vec<SceneObject>, Vec<ScenePerson>) {
        let Ok(list) = self.entity_list() else {
            return Default::default();
        };
        let figs: Vec<Figure<'_>> = list
            .iter()
            .filter(|e| e.rig.is_some() || e.model.is_some())
            .map(|e| Figure {
                id: e.id,
                scale: 1.0,
                pos: DVec3::from_array(e.pos),
                yaw: e.yaw,
                rot: None,
                model: e.model.as_deref(),
                rig: e.rig.as_deref(),
                clip: None,
                motion: STILL,
                attached: &[],
                collapse: None,
                acting: None,
                drawn: None,
                colours: None,
                own: None,
            })
            .collect();
        self.scene(&figs, 0.0)
    }
}
