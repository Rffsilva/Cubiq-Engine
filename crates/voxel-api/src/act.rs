//! The pose of a figure among the others: its clip, then what its script
//! has it do about the place it is in (`game.reach`, `game.look_at`,
//! `game.feet`; [`voxel_sim::acting`]). The game window, pictures of a
//! running game, its effects and the server's checks all ask here, so they
//! agree to the millimetre on where a paw is.

use std::sync::Arc;

use glam::{DAffine3, DMat3, DQuat, DVec3, Vec3};
use voxel_anim::aim;
use voxel_anim::{LocalPose, Rig, Warp, euler};
use voxel_sim::acting::{Acting, Goal};
use voxel_sim::drawn::Drawn;
use voxel_sim::{EntityId, Sim, VoxelWorld};

use super::figures::{STILL, playing};
use crate::error::ApiResult;
use crate::people::ScenePerson;
use crate::session::Session;

/// A figure or a thing with its place, and the pose of its clip.
#[derive(Clone)]
pub struct Actor {
    pub id: u32,
    /// Feet (the box centre when `rot` is given).
    pub pos: DVec3,
    /// Degrees.
    pub yaw: f64,
    /// Full orientation of a tumbling thing.
    pub rot: Option<[f64; 4]>,
    pub scale: f64,
    /// None: a thing in one piece.
    pub figure: Option<(Arc<Rig>, LocalPose)>,
    pub acting: Option<Box<Acting>>,
    pub drawn: Option<Box<Drawn>>,
    /// In the air its feet hang as the clip has them.
    pub on_ground: bool,
}

impl Actor {
    /// There is more to its pose than its clip.
    pub fn acts(&self) -> bool {
        self.acting.is_some() || self.drawn.is_some()
    }

    pub(crate) fn turn(&self) -> DQuat {
        match self.rot {
            Some(q) => DQuat::from_array(q).normalize(),
            // Positive angles turn +x towards +z.
            None => DQuat::from_rotation_y(-self.yaw.to_radians()),
        }
    }

    /// From its own space, metres at its usual size, to the world.
    pub(crate) fn world(&self, p: DVec3) -> DVec3 {
        self.pos + self.turn() * p * self.scale
    }

    fn own(&self, p: DVec3) -> DVec3 {
        self.turn().inverse() * (p - self.pos) / self.scale.max(1e-6)
    }

    /// The centre and the turn of a part (of the whole without one).
    pub fn part(&self, part: Option<&str>) -> Option<(DVec3, DQuat)> {
        let Some(name) = part else { return Some((self.pos, self.turn())) };
        let (rig, local) = self.figure.as_ref()?;
        let p = rig.pose(local)[rig.part_index(name)?];
        Some((self.world(p.centre), self.turn() * p.rot))
    }

    /// Where the joint of a part of its rig is.
    pub fn joint(&self, part: usize) -> DVec3 {
        self.on_joint(part, DVec3::ZERO)
    }

    /// And a point of the part, metres from its joint.
    pub fn on_joint(&self, part: usize, point: DVec3) -> DVec3 {
        let own = self.figure.as_ref().map(|(rig, local)| rig.spot(local, part, point));
        self.world(own.unwrap_or(DVec3::ZERO))
    }

    /// Where a place on it is.
    pub fn spot(&self, part: Option<&str>, offset: DVec3) -> Option<DVec3> {
        let (at, turn) = self.part(part)?;
        Some(at + turn * offset * self.scale)
    }

    /// The offset of a point of the world from a part, in its turn.
    fn offset(&self, part: Option<&str>, p: DVec3) -> Option<DVec3> {
        let (at, turn) = self.part(part)?;
        Some(turn.inverse() * (p - at) / self.scale.max(1e-6))
    }
}

/// A model that physics moves on a thing: a wheel, a piece of a rope.
#[derive(Clone, Debug, PartialEq)]
pub struct Moving {
    pub model: String,
    pub position: DVec3,
    pub rotation: DQuat,
    /// Times the model's size.
    pub scale: f64,
    pub warp: DMat3,
}

/// Name of a model that is one voxel of a material: `@cube:rock`.
pub const CUBE: &str = "@cube:";

/// What is drawn on and from a thing at `pos`, turned `turn` and drawn
/// `scale` times its size, besides itself.
pub fn moving(d: &Drawn, pos: DVec3, turn: DQuat, scale: f64) -> Vec<Moving> {
    let mut out: Vec<Moving> = d
        .extras
        .iter()
        .map(|x| Moving {
            model: x.model.clone(),
            position: pos + turn * DVec3::from_array(x.at),
            rotation: (turn * DQuat::from_array(x.turn) * DQuat::from_rotation_z(x.roll.to_radians())).normalize(),
            scale: scale * x.scale,
            warp: DMat3::IDENTITY,
        })
        .collect();
    for r in d.ropes.iter().filter(|r| r.thick > 0.0) {
        for w in r.points().windows(2) {
            let (a, b) = (pos + w[0], pos + w[1]);
            let long = a.distance(b);
            if long < 1e-6 {
                continue;
            }
            // A cube stretched along +x; its corners fill the bends.
            let rotation = DQuat::from_rotation_arc(DVec3::X, (b - a) / long);
            let m = DMat3::from_quat(rotation);
            let size = DVec3::new(long + r.thick * 0.5, r.thick, r.thick) / crate::limits::VOXEL;
            out.push(Moving {
                model: format!("{CUBE}{}", r.made_of),
                position: (a + b) * 0.5,
                rotation,
                scale: 1.0,
                warp: m * DMat3::from_diagonal(size) * m.transpose(),
            });
        }
    }
    out
}

/// Who else is there, and what they stand on.
pub trait Cast {
    /// An entity with the pose of its clip only.
    fn actor(&self, id: u32) -> Option<Actor>;
    /// Metres the ground at `p` is above it (below: less than 0), looked
    /// for `most` up and down; none: there is none.
    fn ground(&self, p: DVec3, most: f64) -> Option<f64>;
}

/// Works the pose of `a` out at game time `t`. `lifts` may change how far
/// each foot is raised, to let it change gradually.
pub fn act(cast: &dyn Cast, a: &mut Actor, t: f64, lifts: impl FnOnce(&mut Vec<f64>)) {
    act_in(cast, a, t, &mut vec![a.id], &mut Some(lifts));
}

fn act_in(cast: &dyn Cast, a: &mut Actor, t: f64, asked: &mut Vec<u32>, lifts: &mut Option<impl FnOnce(&mut Vec<f64>)>) {
    if a.figure.is_none() {
        return;
    }
    let drawn = a.drawn.take();
    // It holds a drawing with all that is in it.
    let t = drawn.as_ref().map_or(t, |d| d.moment(t));
    if let (Some(d), Some((rig, local))) = (&drawn, a.figure.as_mut()) {
        bend(rig, local, d, t);
        physics(rig, local, d, t);
    }
    if let Some(acting) = a.acting.clone() {
        aim_in(cast, a, &acting, t, asked, lifts);
    }
    if let (Some(d), Some((rig, local))) = (&drawn, a.figure.as_mut()) {
        warp(rig, local, d, t, a.on_ground);
    }
    a.drawn = drawn;
}

/// Where physics has a figure: its limbs, then how the whole of it leans.
fn physics(rig: &Rig, local: &mut LocalPose, d: &Drawn, t: f64) {
    let clips = d.limp.map(|l| (l.clips(t), std::mem::replace(local, rig.rest())));
    for l in &d.limbs {
        if let Some(p) = rig.part_index(&l.part).and_then(|i| local.0.get_mut(i)) {
            let turn = DQuat::from_array(l.turn) * DQuat::from_rotation_z(l.roll.to_radians());
            *p = (turn.normalize(), DVec3::from_array(l.shift));
        }
    }
    if let Some((w, clip)) = clips.filter(|c| c.0 > 0.0) {
        for (l, c) in local.0.iter_mut().zip(&clip.0) {
            *l = (l.0.slerp(c.0, w), l.1.lerp(c.1, w));
        }
    }
    if let Some(lean) = d.lean {
        let lean = DQuat::from_array(lean).normalize();
        for (i, p) in rig.parts.iter().enumerate().filter(|p| p.1.parent.is_none()) {
            if let Some(l) = local.0.get_mut(i) {
                let pivot = DVec3::from_array(p.pivot);
                *l = ((lean * l.0).normalize(), lean * (pivot + l.1) - pivot);
            }
        }
    }
}

fn bend(rig: &Rig, local: &mut LocalPose, d: &Drawn, t: f64) {
    for b in &d.bends {
        if let Some(l) = rig.part_index(&b.part).and_then(|i| local.0.get_mut(i)) {
            let s = b.at(t);
            *l = ((l.0 * euler(s.turn)).normalize(), l.1 + DVec3::from_array(s.shift));
        }
    }
}

fn warp(rig: &Rig, local: &mut LocalPose, d: &Drawn, t: f64, ground: bool) {
    let mut w = Warp::default();
    for b in &d.bends {
        let size = DVec3::from_array(b.at(t).size);
        if size != DVec3::ONE
            && let Some(i) = rig.part_index(&b.part)
        {
            w.sizes.push((i, size));
        }
    }
    for s in d.smears.iter().filter(|s| s.shows(t, d.rate)) {
        let what = match &s.part {
            Some(p) => rig.part_index(p).map(Ok),
            // On the ground its feet stay there.
            None => rig
                .pose(local)
                .first()
                .map(|root| Err(if ground { root.centre.with_y(0.0) } else { root.centre })),
        };
        if let Some(what) = what {
            // As big as before: thinner across when it gets longer.
            let (n, across) = (DVec3::from_array(s.along), s.by.max(1e-3).sqrt().recip());
            let along = DMat3::from_cols(n * n.x, n * n.y, n * n.z);
            w.maps.push((what, DMat3::IDENTITY * across + along * (s.by - across)));
        }
    }
    if w != Warp::default() {
        // First person has left out its head already.
        let has = local.1.get_or_insert_with(Default::default);
        has.sizes.extend(w.sizes);
        has.maps.extend(w.maps);
    }
}

fn aim_in(cast: &dyn Cast, a: &mut Actor, acting: &Acting, t: f64, asked: &mut Vec<u32>, lifts: &mut Option<impl FnOnce(&mut Vec<f64>)>) {
    let mut find = |g: &Goal| -> Option<DVec3> {
        let offset = DVec3::from_array(g.offset);
        let Some(id) = g.entity else { return Some(offset) };
        let mut other = cast.actor(id)?;
        // A paw on a hand that reaches for something itself. Two that reach
        // for each other go by their clips.
        if g.part.is_some() && other.acts() && !asked.contains(&id) {
            asked.push(id);
            act_in(cast, &mut other, t, asked, &mut None::<fn(&mut Vec<f64>)>);
            asked.pop();
        }
        other.spot(g.part.as_deref(), offset)
    };
    let looks: Vec<_> = acting
        .look
        .iter()
        .filter_map(|l| Some((l, l.shows(t), find(&l.to)?)))
        .filter(|l| l.1 > 0.0)
        .collect();
    let reaches: Vec<_> = acting
        .reach
        .iter()
        .filter_map(|r| Some((r, r.shows(t), find(&r.to)?)))
        .filter(|r| r.1 > 0.0)
        .collect();
    let place = Actor { figure: None, ..a.clone() };
    let Some((rig, local)) = a.figure.as_mut() else { return };
    if let Some(most) = acting.feet
        && place.on_ground
    {
        // The floor of its clip is where its feet are said to be.
        let under = |p: DVec3| {
            let at = place.world(DVec3::new(p.x, 0.0, p.z));
            Some(cast.ground(at, most)? / place.scale.max(1e-6))
        };
        rig.stand(local, most / place.scale.max(1e-6), under, |l| {
            if let Some(f) = lifts.take() {
                f(l);
            }
        });
    }
    for (l, weight, to) in looks {
        rig.look(
            local,
            &aim::Look {
                part: &l.part,
                to: place.own(to),
                weight,
                turn: l.turn,
                tilt: l.tilt,
            },
        );
    }
    for (r, weight, to) in reaches {
        rig.reach(
            local,
            &aim::Reach {
                part: &r.part,
                top: r.top.as_deref(),
                point: DVec3::from_array(r.point),
                to: place.own(to),
                weight,
                level: false,
            },
        );
    }
}

/// The ground of a world for [`Cast::ground`]: the highest place to stand
/// on within `most` of `p`, for a foot some centimetres wide.
pub fn ground(w: &mut dyn VoxelWorld, p: DVec3, most: f64) -> Option<f64> {
    let vs = w.voxel_size();
    let mut column = |dx: f64, dz: f64| {
        let v = ((p + DVec3::new(dx, 0.0, dz)) / vs).floor().as_ivec3();
        let (top, low) = (((p.y + most) / vs).floor() as i32, ((p.y - most) / vs).floor() as i32);
        let mut free = !w.solid(glam::IVec3::new(v.x, top + 1, v.z));
        for y in (low..=top).rev() {
            let solid = w.solid(glam::IVec3::new(v.x, y, v.z));
            if solid && free {
                return Some((y + 1) as f64 * vs - p.y);
            }
            free = !solid;
        }
        None
    };
    const HALF: f64 = 0.04;
    [(0.0, 0.0), (HALF, 0.0), (-HALF, 0.0), (0.0, HALF), (0.0, -HALF)]
        .into_iter()
        .filter_map(|(x, z)| column(x, z))
        .reduce(f64::max)
}

/// The entities of a running game as its server has them.
pub struct SimCast<'s> {
    pub session: &'s Session,
    pub sim: &'s Sim,
    pub world: Option<std::cell::RefCell<super::entities::SimWorld>>,
    /// Game time, seconds.
    pub t: f64,
}

impl<'s> SimCast<'s> {
    pub fn new(session: &'s Session, sim: &'s Sim, t: f64) -> Self {
        // Only feet ask for the ground.
        let feet = |a: &Acting| a.feet.is_some();
        let feet = sim.entities.values().any(|e| e.acting.as_deref().is_some_and(feet));
        Self {
            session,
            sim,
            world: feet.then(|| session.sim_world().ok().map(Into::into)).flatten(),
            t,
        }
    }
}

impl Cast for SimCast<'_> {
    fn actor(&self, id: u32) -> Option<Actor> {
        let e = self.sim.entities.get(&EntityId(id))?;
        let motion = e.character.as_ref().map_or(STILL, |c| voxel_anim::Motion {
            speed: DVec3::new(c.vel[0], 0.0, c.vel[2]).length(),
            on_ground: c.on_ground,
            rise: c.vel[1],
            water: voxel_anim::Water::of(self.sim.swims(e.id), self.sim.under_water(e.id)),
        });
        let name = e.rig.as_deref().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG));
        let figure = name.and_then(|r| {
            let rig = self.session.rig_drawn(r, e.drawn.as_deref()).ok()?;
            let t = e.drawn.as_ref().map_or(self.t, |d| d.moment(self.t));
            let local = rig.pose_with(voxel_anim::pick_clip(&rig, motion), e.anim.as_ref().map(playing), t);
            Some((rig, local))
        });
        Some(Actor {
            id,
            pos: e.pos(),
            yaw: e.yaw,
            rot: e.rot,
            scale: e.scale.unwrap_or(1.0),
            figure,
            acting: e.acting.clone(),
            drawn: e.drawn.clone(),
            on_ground: motion.on_ground,
        })
    }

    fn ground(&self, p: DVec3, most: f64) -> Option<f64> {
        ground(&mut *self.world.as_ref()?.borrow_mut(), p, most)
    }
}

/// The triangles of a smooth figure as it stands in the world, finest ones.
fn triangles(p: &ScenePerson) -> Vec<[DVec3; 3]> {
    let mut out = Vec::new();
    for m in &p.meshes {
        let at = corners(p, m);
        for part in &m.is.parts {
            out.extend(part.levels[0].iter().map(|t| t.map(|i| at[i as usize])));
        }
    }
    out
}

fn corners(p: &ScenePerson, m: &crate::people::Named<voxel_core::smooth::SmoothMesh>) -> Vec<DVec3> {
    let vertex = |v: &voxel_core::smooth::SmoothVertex| {
        let at = Vec3::from(v.at);
        let moved: Vec3 = (0..4)
            .filter(|k| v.weight[*k] > 0)
            .filter_map(|k| Some(p.joints.get(v.joint[k] as usize)?.transform_point3(at) * (v.weight[k] as f32 / 255.0)))
            .sum();
        p.place.transform_point3(moved.as_dvec3())
    };
    m.is.vertices.iter().map(vertex).collect()
}

/// Where a line from `a` first meets a triangle, as a share of the way to
/// `b` (on from there too).
fn meets(t: &[DVec3; 3], a: DVec3, b: DVec3) -> Option<f64> {
    let (d, e1, e2) = (b - a, t[1] - t[0], t[2] - t[0]);
    let h = d.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-15 {
        return None;
    }
    let s = a - t[0];
    let u = s.dot(h) / det;
    let q = s.cross(e1);
    let v = d.dot(q) / det;
    let k = e2.dot(q) / det;
    (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9 && k > 1e-9).then_some(k)
}

impl Session {
    /// The surface of a model drawn with its middle at `centre`: where a
    /// line from `from` to the middle first meets it. A model that is open
    /// there (a bowl from above) is met farther on; one that is missed
    /// altogether at the voxel nearest its middle.
    fn model_surface(&self, name: &str, centre: DVec3, turn: DQuat, scale: f64, from: DVec3) -> Option<DVec3> {
        let (_, model, vs) = self.prefab_object(name).ok()?;
        if let Ok(saved) = self.clay_smooth(name)
            && let Ok(m) = crate::people::mould::get(&saved)
        {
            let place = DAffine3::from_scale_rotation_translation(DVec3::splat(scale), turn, centre);
            let near = triangles(&m.still(place))
                .iter()
                .filter_map(|t| meets(t, from, centre))
                .filter(|k| *k < 2.0)
                .reduce(f64::min);
            if let Some(k) = near {
                return Some(from.lerp(centre, k));
            }
        }
        let (size, vs) = (model.size(), vs * scale);
        let half = size.as_dvec3() * 0.5;
        let own = |p: DVec3| turn.inverse() * (p - centre) / vs + half;
        let world = |p: DVec3| centre + turn * (p - half) * vs;
        let solid = |v: glam::IVec3| v.cmpge(glam::IVec3::ZERO).all() && v.cmplt(size).all() && model.get(v).is_some_and(|m| m != 0);
        let (a, b) = (own(from), half);
        let steps = ((b - a).length() * 8.0).ceil().clamp(1.0, 20_000.0);
        for i in 0..(steps * 2.0) as i32 {
            let p = a.lerp(b, i as f64 / steps);
            if solid(p.floor().as_ivec3()) {
                return Some(world(p));
            }
        }
        let mut near: Option<(f64, DVec3)> = None;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let v = glam::IVec3::new(x, y, z);
                    if solid(v) {
                        let p = v.as_dvec3() + 0.5;
                        let d = p.distance_squared(half);
                        if near.is_none_or(|n| d < n.0) {
                            near = Some((d, p));
                        }
                    }
                }
            }
        }
        near.map(|n| world(n.1))
    }

    /// The place on an entity that something coming from `from` touches: on
    /// the surface of its model, or of the part (the nearest one when none
    /// is named) of its rig. In the terms of a [`Goal`].
    pub fn surface_of(&self, a: &Actor, model: Option<&str>, part: Option<&str>, from: DVec3) -> Option<Goal> {
        let (part, name, centre, turn) = match &a.figure {
            Some((rig, local)) => {
                let placed = rig.pose(local);
                let i = match part {
                    Some(p) => rig.part_index(p)?,
                    None => {
                        let far = |i: &usize| a.world(placed[*i].centre).distance(from);
                        (0..rig.parts.len()).min_by(|x, y| far(x).total_cmp(&far(y)))?
                    }
                };
                let p = &rig.parts[i];
                let centre = a.world(placed[i].centre);
                if let Ok(Some(body)) = self.rig_person(rig) {
                    let place = DAffine3::from_scale_rotation_translation(DVec3::splat(a.scale), a.turn(), a.pos);
                    let near = triangles(&body.posed(rig, local, place, []))
                        .iter()
                        .filter_map(|t| meets(t, from, centre))
                        .filter(|k| *k < 1.5)
                        .reduce(f64::min);
                    if let Some(k) = near {
                        return Some(Goal {
                            entity: Some(a.id),
                            offset: a.offset(Some(&p.name), from.lerp(centre, k))?.to_array(),
                            part: Some(p.name.clone()),
                        });
                    }
                }
                (Some(p.name.clone()), p.model.clone(), centre, a.turn() * placed[i].rot)
            }
            None => {
                let name = model?;
                let (_, m, vs) = self.prefab_object(name).ok()?;
                let up = if a.rot.is_some() { 0.0 } else { m.size().y as f64 * vs * 0.5 };
                (None, name.to_string(), a.world(DVec3::Y * up), a.turn())
            }
        };
        let at = self.model_surface(&name, centre, turn, a.scale, from).unwrap_or(centre);
        Some(Goal {
            entity: Some(a.id),
            offset: a.offset(part.as_deref(), at)?.to_array(),
            part,
        })
    }

    /// The very end of a part, metres from its joint in its own turn: the
    /// tips of the fingers, the sole of a paw. Of the smooth figure when
    /// the rig has one, else of the part's model.
    pub fn part_end(&self, rig: &Rig, part: usize) -> ApiResult<DVec3> {
        let p = &rig.parts[part];
        let offset = DVec3::from_array(p.offset);
        // Along the limb: on from the joint above, for a paw that lies flat.
        let way = offset.try_normalize().unwrap_or(DVec3::NEG_Y);
        if let Some(body) = self.rig_person(rig)? {
            let rest = rig.rest();
            let joint = rig.spot(&rest, part, DVec3::ZERO);
            let person = body.posed(rig, &rest, DAffine3::IDENTITY, []);
            let joints = body.joints();
            let under = |mut i: usize| loop {
                match joints[i] {
                    (n, _) if n == p.name => return true,
                    (_, Some(u)) => i = u,
                    _ => return false,
                }
            };
            let ours: Vec<bool> = (0..joints.len()).map(under).collect();
            let mut far = 0.0f64;
            for m in &person.meshes {
                for (v, at) in m.is.vertices.iter().zip(corners(&person, m)) {
                    let k = (0..4).max_by_key(|k| v.weight[*k]).unwrap_or(0);
                    if ours.get(v.joint[k] as usize) == Some(&true) {
                        far = far.max((at - joint).dot(way));
                    }
                }
            }
            if far > 0.0 {
                return Ok(way * far);
            }
        }
        let (_, m, vs) = self.prefab_object(&p.model)?;
        let half = m.size().as_dvec3() * 0.5;
        let mut far = 0.0f64;
        for z in 0..m.size().z {
            for y in 0..m.size().y {
                for x in 0..m.size().x {
                    let v = glam::IVec3::new(x, y, z);
                    if m.get(v).is_some_and(|m| m != 0) {
                        // The corner that is farthest along.
                        let c = offset + (v.as_dvec3() + 0.5 - half + way.signum() * 0.5) * vs;
                        far = far.max(c.dot(way));
                    }
                }
            }
        }
        Ok(way * far)
    }
}
