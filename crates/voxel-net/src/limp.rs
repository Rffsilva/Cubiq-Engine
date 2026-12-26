//! Making a figure go limp (`game.limp`): which parts of its rig become
//! limbs with a weight of their own, and how far each joint bends.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::Session;
use voxel_api::session::act::{Cast, SimCast, act};
use voxel_sim::body::Body;
use voxel_sim::joint::Joint;
use voxel_sim::limp::{Follows, Limp, MAX_LIMBS, limb_id};
use voxel_sim::{DT, EntityId, JointKind, JointSpec, TICK_HZ, exact};

use crate::bodies::{Shape, raster};
use crate::core::CoreAccess;

/// A part with less than this share of the figure is no limb of its own:
/// an ear, a buckle.
const SMALL: f64 = 0.008;
/// Cells along the longest side of a limb, and the least size of one.
const LIMB_CELLS: f64 = 12.0;
const CELL: f64 = 0.03;
/// Kilograms per cubic metre: figures of voxels are stouter than people.
const FLESH: f64 = 600.0;

/// How a figure goes limp. All of it may be left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LimpSpec {
    /// Metres a second it is thrown with, on top of how it moves now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<[f64; 3]>,
    /// Where it was hit, in the world: the limb there takes more of `push`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// Get up by itself after so many seconds, once it lies still. Left
    /// out: it stays down until `game.limp(id, false)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Seconds getting up takes (default 0.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rise: Option<f64>,
    /// Kilograms. Left out: by its size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f64>,
    /// How hard its joints go: 0 like wet rope, 1 usual, 5 half awake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stiff: Option<f64>,
    /// How far joints go, by the name of the part (one name for both
    /// sides: "arm" is "arm_l" and "arm_r" too).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joints: BTreeMap<String, Bends>,
}

/// How far the joint of a part goes from how the rig stands at rest,
/// degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bends {
    /// Away from its rest, any way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<f64>,
    /// About its own length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<f64>,
    /// Forwards only, as elbows do (below 0: backwards, as knees do), in
    /// place of `swing` and `twist`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<f64>,
}

impl LimpSpec {
    pub fn check(&self) -> Result<(), String> {
        let number = |what: &str, v: Option<f64>, lo: f64, hi: f64| match v {
            Some(v) if !(lo..=hi).contains(&v) => Err(format!("{what} must be a number from {lo} to {hi}")),
            _ => Ok(()),
        };
        number("seconds", self.seconds, 0.0, 86400.0)?;
        number("rise", self.rise, 0.0, 10.0)?;
        number("mass", self.mass, 0.1, 1e6)?;
        number("stiff", self.stiff, 0.0, 100.0)?;
        if [self.push, self.at]
            .iter()
            .flatten()
            .flatten()
            .any(|c| !(c.is_finite() && c.abs() < 1e6))
        {
            return Err("push and at must be three finite numbers".into());
        }
        if self.push.is_some_and(|p| DVec3::from_array(p).length() > 100.0) {
            return Err("push is a speed: at most 100 metres a second".into());
        }
        for (part, b) in &self.joints {
            number(&format!("joints.{part}.swing"), b.swing, 0.0, 180.0)?;
            number(&format!("joints.{part}.twist"), b.twist, 0.0, 180.0)?;
            number(&format!("joints.{part}.bend"), b.bend, -175.0, 175.0)?;
        }
        Ok(())
    }

    fn bends(&self, part: &str) -> Bends {
        let own = self.joints.get(part).or_else(|| {
            let both = part.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
            let both = ["_l", "_r", "_fl", "_fr", "_bl", "_br", "_left", "_right"]
                .iter()
                .find_map(|s| both.strip_suffix(s))
                .unwrap_or(both);
            self.joints.get(both)
        });
        own.copied().unwrap_or_else(|| usual(part))
    }
}

/// How far a limb goes, by what its part is called.
pub fn usual(part: &str) -> Bends {
    let n = part.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    let ball = |swing: f64, twist: f64| Bends {
        swing: Some(swing),
        twist: Some(twist),
        bend: None,
    };
    let hinge = |bend: f64| Bends {
        bend: Some(bend),
        ..Default::default()
    };
    if has(&["knee", "shin", "calf", "lower_leg", "lowerleg"]) {
        hinge(-140.0)
    } else if has(&["elbow", "forearm", "lower_arm", "lowerarm"]) {
        hinge(145.0)
    } else if has(&["head", "neck", "skull"]) {
        ball(35.0, 45.0)
    } else if has(&["hand", "wrist", "foot", "ankle", "paw", "hoof", "toe"]) {
        ball(40.0, 20.0)
    } else if has(&["collar", "shoulder"]) && !has(&["arm"]) {
        ball(15.0, 10.0)
    } else if has(&["arm", "wing"]) {
        ball(115.0, 60.0)
    } else if has(&["leg", "thigh"]) {
        ball(80.0, 30.0)
    } else if has(&["spine", "belly", "chest", "torso", "waist", "hips", "pelvis", "body", "abdomen"]) {
        ball(25.0, 20.0)
    } else {
        ball(45.0, 25.0)
    }
}

/// A limb before it is a body: the part that leads it, and all it is made
/// of.
struct Bone {
    lead: usize,
    /// The limb it hangs from.
    on: Option<usize>,
    shape: Shape,
}

impl CoreAccess<'_> {
    /// Let a figure go limp as it stands now.
    pub fn limp(&mut self, id: EntityId, spec: &LimpSpec) -> Result<(), String> {
        spec.check()?;
        if !self.sim.entities.contains_key(&id) {
            return Err(format!("there is no entity {}", id.0));
        }
        let until = spec.seconds.map(|s| self.sim.tick + (s * TICK_HZ as f64).round() as u64);
        if let Some(l) = self.sim.entities.get_mut(&id).and_then(|e| e.limp.as_mut()) {
            // It is limp already: thrown again.
            l.until = until;
            l.rise = spec.rise.unwrap_or(l.rise);
            if let Some(p) = spec.push {
                let j = DVec3::from_array(p) * l.mass();
                l.impulse(j, spec.at.map(DVec3::from_array));
            }
            return Ok(());
        }
        // It goes on as it moved, or as what it sits on moves.
        let e = &self.sim.entities[&id];
        let on = e.seat.as_deref().and_then(|s| self.sim.entities.get(&s.on)?.body.as_deref());
        let vel = match (on, e.character) {
            (Some(b), _) => b.vel,
            (None, Some(c)) => DVec3::from_array(c.vel),
            _ => DVec3::ZERO,
        };
        let t = self.sim.tick as f64 * DT;
        let cast = SimCast::new(self.session, self.sim, t);
        let mut a = cast.actor(id.0).ok_or("it is gone")?;
        act(&cast, &mut a, t, |_| ());
        let (rig, mut local) = a
            .figure
            .take()
            .ok_or("only a figure with a rig goes limp; a thing in one piece falls with game.set_body")?;
        local.1 = None;
        drop(cast);
        let bones = bones(self.session, &rig, &local)?;
        let scale = a.scale;
        let turn = exact::facing(a.yaw);
        let (now, rest) = (rig.pose(&local), rig.pose(&rig.rest()));
        let at = |p: &voxel_anim::PartPose, i: usize| p.centre - p.rot * DVec3::from_array(rig.parts[i].offset);
        let all: f64 = bones.iter().map(|b| b.shape.volume).sum();
        let mass = spec.mass.unwrap_or((all * scale.powi(3) * FLESH).max(0.5));
        // The limbs at rest, to know how far they are bent, and as they are.
        let mut still: Vec<Body> = Vec::new();
        let mut limbs = Vec::new();
        for b in &bones {
            let s = &b.shape;
            let i = b.lead;
            let make = |joint: DVec3, rot: DQuat, vs: f64| {
                Body::from_voxels(s.size, s.solid.clone(), s.cell * vs, joint * vs + rot * s.middle * vs)
            };
            let mut r = make(at(&rest[i], i), rest[i].rot, scale).ok_or("a part of it is empty")?;
            r.rot = rest[i].rot;
            r.set_mass((mass * s.volume / all.max(1e-12)).max(0.02));
            r.density = 950.0;
            (r.friction, r.bounce, r.drag) = (0.8, 0.0, 0.2);
            r.make_exact();
            let mut n = r.clone();
            n.rot = (turn * now[i].rot).normalize();
            n.pos = a.pos + turn * (at(&now[i], i) + now[i].rot * s.middle) * scale;
            n.vel = vel;
            still.push(r);
            limbs.push(Some(Box::new(n)));
        }
        let stiff = spec.stiff.unwrap_or(1.0);
        let mut joints = Vec::new();
        for (n, b) in bones.iter().enumerate() {
            let Some(on) = b.on else { continue };
            let i = b.lead;
            let bends = spec.bends(&rig.parts[i].name);
            let p = at(&rest[i], i) * scale;
            let along = (still[n].pos - p).normalize_or(DVec3::NEG_Y);
            // What bends forwards turns about the line across.
            let ahead = if bends.bend.is_some_and(|b| b < 0.0) {
                DVec3::NEG_X
            } else {
                DVec3::X
            };
            let across = along.cross(ahead);
            let hinge = bends.bend.filter(|_| across.length() > 0.5);
            let mut j = JointSpec::new(
                if hinge.is_some() { JointKind::Hinge } else { JointKind::Ball },
                limb_id(id, n).0,
                Some(limb_id(id, on).0),
            );
            j.at = Some(p.to_array());
            j.friction = stiff * 0.35 * still[n].mass();
            match hinge {
                Some(most) => {
                    j.axis = Some(across.normalize().to_array());
                    j.limits = Some([-3.0, most.abs()]);
                }
                None => {
                    j.axis = Some(along.to_array());
                    j.swing = Some(bends.swing.unwrap_or(bends.bend.map_or(45.0, |b| b.abs() * 0.5)));
                    j.twist = Some(bends.twist.unwrap_or(25.0));
                }
            }
            joints.push(Joint::new(j, &still[n], Some(&still[on]))?);
        }
        // Where every part of the rig is on its limb.
        let of = leaders(&rig, &bones);
        let back = turn.inverse();
        let parts = (0..rig.parts.len())
            .map(|i| {
                let b = limbs[of[i]].as_deref().expect("just made");
                let own = (back * b.rot).normalize();
                let joint = a.pos + turn * at(&now[i], i) * scale;
                let turned = local.0[i].0.w.abs() < 1.0 - 1e-6 || local.0[i].1.length() > 1e-6;
                Follows {
                    part: rig.parts[i].name.clone(),
                    limb: of[i],
                    at: b.rot.inverse() * (joint - b.pos),
                    turn: (own.inverse() * now[i].rot).normalize(),
                    parent: rig.parts[i].parent.as_ref().and_then(|p| rig.part_index(p)),
                    pivot: DVec3::from_array(rig.parts[i].pivot),
                    told: turned || rig.parts[i].parent.is_none() || bones.iter().any(|b| b.lead == i),
                }
            })
            .collect();
        let mut limp = Limp {
            told: None,
            limbs,
            parts,
            scale,
            since: self.sim.tick,
            until,
            rise: spec.rise.unwrap_or(0.6),
            bounds: None,
        };
        if let Some(p) = spec.push {
            let j = DVec3::from_array(p) * limp.mass();
            limp.impulse(j, spec.at.map(DVec3::from_array));
        }
        self.sim.go_limp(id, limp, joints)
    }

    /// Let a limp figure get up now. False when it is not limp or there is
    /// no room to stand.
    pub fn get_up(&mut self, id: EntityId) -> bool {
        self.sim.get_up(self.world, id)
    }
}

/// The limb every part goes with.
fn leaders(rig: &voxel_anim::Rig, bones: &[Bone]) -> Vec<usize> {
    let mut of = vec![0; rig.parts.len()];
    for (i, p) in rig.parts.iter().enumerate() {
        of[i] = match bones.iter().position(|b| b.lead == i) {
            Some(n) => n,
            None => p
                .parent
                .as_ref()
                .and_then(|p| rig.part_index(p))
                .filter(|k| *k < i)
                .map_or(0, |k| of[k]),
        };
    }
    of
}

/// Choose the limbs of a figure and make their shapes, each in the frame of
/// the part that leads it.
fn bones(session: &Session, rig: &Arc<voxel_anim::Rig>, local: &voxel_anim::LocalPose) -> Result<Vec<Bone>, String> {
    let mut models = Vec::new();
    for p in &rig.parts {
        if p.model.is_empty() {
            models.push(None);
            continue;
        }
        let (_, m, vs) = session.prefab_object(&p.model).map_err(|e| e.message)?;
        let n = m.voxels().iter().filter(|v| **v != 0).count();
        models.push((n > 0).then_some((m, vs, n as f64 * vs.powi(3))));
    }
    let volume = |i: usize| models[i].as_ref().map_or(0.0, |m| m.2);
    let all: f64 = (0..models.len()).map(volume).sum();
    let depth = |i: usize| {
        let (mut n, mut at) = (0, i);
        while let Some(p) = rig.parts[at].parent.as_ref().and_then(|p| rig.part_index(p)).filter(|p| *p < at) {
            (n, at) = (n + 1, p);
        }
        n
    };
    let most: Vec<usize> = (0..models.len()).filter(|i| volume(*i) > 0.0).collect();
    let top = most
        .iter()
        .map(|i| depth(*i))
        .min()
        .ok_or("no part of its rig has a model, so it has no limbs")?;
    // The trunk: the biggest of those the others hang from.
    let trunk = *most
        .iter()
        .filter(|i| depth(**i) == top)
        .max_by(|a, b| volume(**a).total_cmp(&volume(**b)).then(b.cmp(a)))
        .ok_or("it has no trunk")?;
    let mut lead: Vec<usize> = most.iter().copied().filter(|i| *i != trunk && volume(*i) >= SMALL * all).collect();
    lead.sort_by(|a, b| volume(*b).total_cmp(&volume(*a)).then(a.cmp(b)));
    lead.truncate(MAX_LIMBS - 1);
    lead.sort();
    lead.insert(0, trunk);
    let mut out: Vec<Bone> = lead
        .iter()
        .map(|i| Bone {
            lead: *i,
            on: None,
            shape: Shape::default(),
        })
        .collect();
    let of = leaders(rig, &out);
    let pose = rig.pose(local);
    for (n, b) in out.iter_mut().enumerate() {
        let i = b.lead;
        if n > 0 {
            let up = rig.parts[i].parent.as_ref().and_then(|p| rig.part_index(p)).filter(|k| *k < i);
            b.on = Some(up.map_or(0, |k| of[k]));
        }
        let joint = pose[i].centre - pose[i].rot * DVec3::from_array(rig.parts[i].offset);
        let back = pose[i].rot.inverse();
        let parts: Vec<_> = (0..models.len())
            .filter(|k| of[*k] == n)
            .filter_map(|k| {
                let (m, vs, _) = models[k].as_ref()?;
                Some((m.clone(), *vs, back * (pose[k].centre - joint), (back * pose[k].rot).normalize()))
            })
            .collect();
        b.shape = raster(session, &parts, LIMB_CELLS, CELL).ok_or("a part of it is empty")?;
    }
    Ok(out)
}
