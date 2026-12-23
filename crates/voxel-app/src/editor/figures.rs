//! Figures: entities drawn from a rig's parts, posed by animation. Used
//! while playing (players, script-animated entities) and while editing
//! (level entities with a rig stand in their idle clip).

use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec3;
use voxel_anim::{Animator, LocalPose, Motion, Playing, Rig};
use voxel_render::ObjectInstance;

/// A drawable model: (renderer id, voxel size, height in metres).
pub type ModelRef = (u64, f64, f64);

/// The parts of `rig` posed by `local`, for an entity standing at `feet`
/// facing `yaw_deg`.
pub fn figure(
    rig: &Rig,
    local: &LocalPose,
    feet: DVec3,
    yaw_deg: f64,
    scale: f64,
    model: impl FnMut(&str) -> Option<ModelRef>,
) -> Vec<ObjectInstance> {
    figure_carrying(rig, local, feet, yaw_deg, scale, &[], model)
}

/// [`figure`] with the models it carries on its parts (`game.attach`).
pub fn figure_carrying(
    rig: &Rig,
    local: &LocalPose,
    feet: DVec3,
    yaw_deg: f64,
    scale: f64,
    attached: &[voxel_sim::Attachment],
    mut model: impl FnMut(&str) -> Option<ModelRef>,
) -> Vec<ObjectInstance> {
    let mut out = Vec::with_capacity(rig.parts.len());
    let placed = rig.place(local, feet, yaw_deg);
    for a in attached {
        if let Some(i) = rig.part_index(&a.part) {
            let (at, turn) = rig.hold(&placed, i, DVec3::from_array(a.offset.unwrap_or([0.0; 3])));
            carried(&mut out, std::slice::from_ref(a), &a.part, at, turn, feet, scale, &mut model);
        }
    }
    for (i, position, rotation) in placed {
        let Some((id, vs, _)) = model(&rig.parts[i].model) else {
            continue;
        };
        // A bigger or smaller figure grows from its feet.
        out.push(ObjectInstance {
            model: id,
            position: feet + (position - feet) * scale,
            rotation,
            voxel_size: vs * scale,
        });
    }
    out
}

/// The models carried on `part` (placed at `centre`, turned `rot`) of a
/// figure standing at `feet`, drawn `scale` times its size.
#[allow(clippy::too_many_arguments)]
pub fn carried(
    out: &mut Vec<ObjectInstance>,
    attached: &[voxel_sim::Attachment],
    part: &str,
    centre: DVec3,
    rot: glam::DQuat,
    feet: DVec3,
    scale: f64,
    model: &mut impl FnMut(&str) -> Option<ModelRef>,
) {
    for a in attached.iter().filter(|a| a.part == part) {
        if let Some((id, vs, _)) = model(&a.model) {
            let (position, rotation, s) = a.place(centre, rot, feet, scale);
            out.push(ObjectInstance {
                model: id,
                position,
                rotation,
                voxel_size: vs * s,
            });
        }
    }
}

/// Rigs by name, loaded once (None: no such rig, or it is broken).
#[derive(Default)]
pub struct RigCache {
    rigs: HashMap<String, Option<Arc<Rig>>>,
}

impl RigCache {
    pub fn get(&mut self, name: &str, load: impl FnOnce(&str) -> Option<Rig>) -> Option<Arc<Rig>> {
        self.rigs
            .entry(name.to_string())
            .or_insert_with(|| load(name).map(Arc::new))
            .clone()
    }

    pub fn clear(&mut self) {
        self.rigs.clear();
    }
}

/// Animation state of one entity on this machine.
#[derive(Default)]
struct Track {
    animator: Animator,
    last: Option<(f64, DVec3)>,
    speed: f64,
    rise: f64,
}

/// Animators for the entities in view.
#[derive(Default)]
pub struct Animators {
    tracks: HashMap<u32, Track>,
}

impl Animators {
    /// The pose of entity `id` at game time `t`: the clip a script started
    /// (`scripted`), else one picked from how
    /// it moves. Also the clip events passed since the last call
    /// ("step").
    pub fn pose(&mut self, id: u32, rig: &Rig, pos: DVec3, t: f64, scripted: Option<Playing>) -> (LocalPose, Vec<String>) {
        let tr = self.tracks.entry(id).or_default();
        let since = tr.last.map(|l| l.0);
        if let Some((t0, p0)) = tr.last {
            let dt = t - t0;
            if dt > 1e-4 {
                let v = (pos - p0) / dt;
                let flat = DVec3::new(v.x, 0.0, v.z).length();
                // Teleports are not running.
                let (flat, rise) = if flat > 40.0 || v.y.abs() > 60.0 { (0.0, 0.0) } else { (flat, v.y) };
                let k = (dt * 10.0).min(1.0);
                tr.speed += (flat - tr.speed) * k;
                tr.rise += (rise - tr.rise) * k;
            }
        }
        tr.last = Some((t, pos));
        tr.animator.play_over(scripted, t);
        let whole = scripted.filter(|p| p.over.is_none());
        if let Some(p) = whole {
            tr.animator.fade(p.fade);
        }
        match whole {
            Some(p) => tr.animator.play_from(p.clip, p.start, t),
            None => {
                let m = Motion {
                    speed: tr.speed,
                    on_ground: tr.rise.abs() < 1.0,
                    rise: tr.rise,
                };
                tr.animator.go(rig, m, t);
            }
        }
        let events = match since {
            Some(t0) => tr.animator.events(rig, t0, t).into_iter().map(str::to_string).collect(),
            None => Vec::new(),
        };
        (tr.animator.local_pose(rig, t), events)
    }

    /// Forget entities that are no longer in view.
    pub fn keep(&mut self, ids: &std::collections::HashSet<u32>) {
        self.tracks.retain(|id, _| ids.contains(id));
    }
}
