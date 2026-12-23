//! Entities as the moving voxel objects a renderer draws over the world:
//! props and debris as their models, rigged characters as their parts
//! posed by a clip. The editor's viewport and the headless renderer draw
//! the same objects from the same rules, so an agent's picture matches
//! what a player sees.
//!
//! Poses here have no history: a figure's pose depends only on its clip
//! and the game time, so the same game state always gives the same
//! picture.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DQuat, DVec3};
use voxel_anim::{Motion, Playing, Rig, pick_clip};
use voxel_gen::VoxelModel;
use voxel_sim::Attachment;
use voxel_sim::entity::BODY_PART;

use crate::render::SceneObject;
use crate::session::Session;

/// Something to draw, as a game or a level knows it.
#[derive(Clone, Copy, Debug)]
pub struct Figure<'a> {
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
}

/// An entity's clip in seconds of game time.
pub fn playing(a: &voxel_sim::entity::Anim) -> Playing<'_> {
    let s = |tick: u64| tick as f64 * voxel_sim::DT;
    Playing {
        clip: &a.clip,
        start: s(a.start),
        over: a.over.as_deref(),
        fade: a.fade,
        until: a.until.map(s),
    }
}

/// Standing still on the ground.
pub const STILL: Motion = Motion {
    speed: 0.0,
    on_ground: true,
    rise: 0.0,
};

type Loaded = Option<(String, Arc<VoxelModel>, f64)>;

/// The models `f` carries on `part`; `at` gives the point and the turn an
/// offset is measured in.
fn carry(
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
            out.push(SceneObject {
                key,
                model: m,
                position,
                rotation,
                voxel_size: vs * scale,
            });
        }
    }
}

impl Session {
    /// The objects that draw `figures` at game time `t` (seconds). Things
    /// whose model or rig cannot be loaded are left out (the level checks
    /// report them).
    pub fn scene_objects(&self, figures: &[Figure<'_>], t: f64) -> Vec<SceneObject> {
        let mut rigs: HashMap<&str, Option<Rig>> = HashMap::new();
        let mut models: HashMap<String, Loaded> = HashMap::new();
        let mut model = |name: &str| -> Loaded {
            models
                .entry(name.to_string())
                .or_insert_with(|| self.prefab_object(name).ok())
                .clone()
        };
        let mut out = Vec::new();
        for f in figures {
            if let Some(r) = f.rig {
                let Some(rig) = rigs.entry(r).or_insert_with(|| self.rig_get(r).ok()) else {
                    continue;
                };
                let local = rig.pose_with(pick_clip(rig, f.motion), f.clip, t);
                let placed = rig.place(&local, f.pos, f.yaw);
                for &(i, position, rotation) in &placed {
                    carry(&mut out, f, &rig.parts[i].name, &mut model, |o| rig.hold(&placed, i, o));
                    if let Some((key, m, vs)) = model(&rig.parts[i].model) {
                        // A bigger or smaller figure grows from its feet,
                        // as the game window draws it.
                        out.push(SceneObject {
                            key,
                            model: m,
                            position: f.pos + (position - f.pos) * f.scale,
                            rotation,
                            voxel_size: vs * f.scale,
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
                out.push(SceneObject {
                    key,
                    model: m,
                    position,
                    rotation,
                    voxel_size: vs * f.scale,
                });
                let turn = DQuat::from_rotation_y(-f.yaw.to_radians());
                let turn = f.rot.map_or(turn, |q| DQuat::from_array(q).normalize());
                carry(&mut out, f, BODY_PART, &mut model, |_| (f.pos, turn));
            }
        }
        out
    }

    /// The open world's level entities as objects: props as their models,
    /// rigged entities standing in their idle clip at its start.
    pub fn level_objects(&self) -> Vec<SceneObject> {
        let Ok(list) = self.entity_list() else {
            return Vec::new();
        };
        let figs: Vec<Figure<'_>> = list
            .iter()
            .filter(|e| e.rig.is_some() || e.model.is_some())
            .map(|e| Figure {
                scale: 1.0,
                pos: DVec3::from_array(e.pos),
                yaw: e.yaw,
                rot: None,
                model: e.model.as_deref(),
                rig: e.rig.as_deref(),
                clip: None,
                motion: STILL,
                attached: &[],
            })
            .collect();
        self.scene_objects(&figs, 0.0)
    }
}
