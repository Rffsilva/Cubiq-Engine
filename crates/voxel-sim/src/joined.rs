//! Joints and pushed bodies of a running game: making them, and the part
//! of a tick that moves them ([`crate::solver`]).

use std::collections::BTreeMap;

use glam::DVec3;

use crate::DT;
use crate::body::{Body, SLEEP_TICKS};
use crate::collide::VoxelWorld;
use crate::drawn::{Drawn, Extra, Limb, RopeView};
use crate::entity::EntityId;
use crate::exact;
use crate::joint::{Joint, JointKind, JointSpec, MAX_JOINTS, Motor};
use crate::limp::limb_of;
use crate::sim::{IMPACT_SPEED, Sim, SimEvent};
use crate::solver::{self, Group};
use crate::vehicle::Vehicle;

/// Sets of things that belong together.
struct Sets(Vec<usize>);

impl Sets {
    fn of(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        // The lower number leads, whatever the order they came in.
        self.0[a.max(b)] = a.min(b);
    }
}

impl Sim {
    /// Join two bodies, or one to the world. Both must have a body.
    pub fn add_joint(&mut self, spec: JointSpec) -> Result<u32, String> {
        spec.check()?;
        if self.joints.values().filter(|j| limb_of(EntityId(j.spec.a)).is_none()).count() >= MAX_JOINTS {
            return Err(format!("at most {MAX_JOINTS} joints at once; remove some first"));
        }
        let body = |id: u32| -> Result<&Body, String> {
            let e = self.entities.get(&EntityId(id)).ok_or_else(|| format!("there is no entity {id}"))?;
            e.body
                .as_deref()
                .ok_or_else(|| format!("entity {id} has no physics body; give it one first (game.set_body)"))
        };
        let a = body(spec.a)?;
        let b = spec.b.map(body).transpose()?;
        if a.fixed && b.is_none_or(|b| b.fixed) {
            return Err("neither side can move: a is held fast and b is the world or held fast too".into());
        }
        let ids = [Some(spec.a), spec.b];
        let j = Joint::new(spec, a, b)?;
        for id in ids.into_iter().flatten() {
            if let Some(b) = self.entities.get_mut(&EntityId(id)).and_then(|e| e.body.as_mut()) {
                b.make_exact();
                b.wake();
            }
        }
        let n = self.next_joint;
        self.next_joint += 1;
        self.joints.insert(n, j);
        Ok(n)
    }

    /// Take a joint off; what it held falls.
    pub fn remove_joint(&mut self, id: u32) -> bool {
        self.wake_joint(id);
        self.joints.remove(&id).is_some()
    }

    /// The middle of a body is now `by` less than it was, in the world's
    /// axes: its joints stay where they are.
    pub fn joints_moved(&mut self, id: EntityId, by: DVec3) {
        let Some(rot) = self.entities.get(&id).and_then(|e| e.body.as_ref()).map(|b| b.rot) else {
            return;
        };
        for j in self.joints.values_mut() {
            if j.spec.a == id.0 {
                j.on_a.0 += rot.inverse() * by;
            }
            if j.spec.b == Some(id.0) {
                j.on_b.0 += rot.inverse() * by;
            }
        }
    }

    /// Bodies as they are drawn: how figures lean, and ropes.
    pub(crate) fn show_bodies(&mut self) {
        for e in self.entities.values_mut() {
            let Some(b) = e.body.as_ref() else {
                if let Some(d) = &mut e.drawn {
                    d.ropes.clear();
                }
                continue;
            };
            if e.rig.is_some() {
                let (yaw, _) = exact::heading(b.rot);
                let lean = (exact::facing(yaw).inverse() * b.rot).normalize();
                (e.yaw, e.rot, e.pos) = (yaw, None, b.entity_pos().to_array());
                let level = lean.w.abs() > 1.0 - 1e-9;
                if !level || e.drawn.as_ref().is_some_and(|d| d.lean.is_some()) {
                    e.drawn.get_or_insert_default().lean = Some(lean.to_array());
                }
            }
            if let Some(v) = &b.vehicle {
                show_wheels(e.drawn.get_or_insert_default(), b, v);
            }
            if let Some(d) = &mut e.drawn {
                d.ropes.clear();
            }
        }
        let ropes = self
            .joints
            .iter()
            .filter(|j| matches!(j.1.spec.kind, JointKind::Rope | JointKind::Spring));
        let mut views = Vec::new();
        for (id, j) in ropes {
            let thick = j.spec.thick.unwrap_or(0.05);
            if thick <= 0.0 {
                continue;
            }
            let Some([a, b]) = self.joint_ends(*id) else { continue };
            let length = if j.spec.kind == JointKind::Spring { 0.0 } else { j.length };
            views.push((EntityId(j.spec.a), a, b, length, thick, j.spec.made_of.clone()));
        }
        for (id, a, b, length, thick, made_of) in views {
            let Some(e) = self.entities.get_mut(&id) else { continue };
            let at = e.pos();
            e.drawn.get_or_insert_default().ropes.push(RopeView {
                from: (a - at).to_array(),
                to: (b - at).to_array(),
                length,
                thick,
                made_of: made_of.unwrap_or_else(|| "figure_leather".into()),
            });
        }
    }

    fn wake_joint(&mut self, id: u32) {
        let Some(j) = self.joints.get(&id) else { return };
        for id in [Some(j.spec.a), j.spec.b].into_iter().flatten() {
            if let Some(b) = self.entities.get_mut(&EntityId(id)).and_then(|e| e.body.as_mut()) {
                b.wake();
            }
        }
    }

    /// Change the motor (none: it runs free), or the limits or the length of
    /// a joint.
    pub fn set_joint(&mut self, id: u32, change: impl FnOnce(&mut JointSpec)) -> Result<(), String> {
        let j = self.joints.get_mut(&id).ok_or_else(|| format!("there is no joint {id}"))?;
        let mut spec = j.spec.clone();
        change(&mut spec);
        spec.check()?;
        if let Some(l) = spec.length
            && spec.length != j.spec.length
        {
            j.length = l;
        }
        j.spec = spec;
        self.wake_joint(id);
        Ok(())
    }

    /// Where the ends of a joint are now.
    pub fn joint_ends(&self, id: u32) -> Option<[DVec3; 2]> {
        let j = self.joints.get(&id)?;
        let body = |id: u32| self.entities.get(&EntityId(id))?.body.as_deref();
        let b = match j.spec.b {
            Some(b) => Some(body(b)?),
            None => None,
        };
        Some(j.ends(body(j.spec.a)?, b))
    }

    /// The part of a tick for bodies of the solver and what is near them.
    /// Returns which bodies it moved.
    pub(crate) fn solve_joined(
        &mut self,
        w: &mut dyn VoxelWorld,
        bodies: &mut [(EntityId, Box<Body>)],
        slow: &BTreeMap<EntityId, f64>,
        events: &mut Vec<SimEvent>,
    ) -> Vec<bool> {
        let n = bodies.len();
        let mut mine = vec![false; n];
        if !bodies.iter().any(|b| b.1.exact) {
            self.joints.clear();
            return mine;
        }
        let index: BTreeMap<EntityId, usize> = bodies.iter().enumerate().map(|(i, b)| (b.0, i)).collect();
        // Joints of things that are gone go too.
        self.joints.retain(|_, j| {
            let there = |id: u32| index.contains_key(&EntityId(id));
            there(j.spec.a) && j.spec.b.is_none_or(there)
        });
        let ends = |j: &Joint| (index[&EntityId(j.spec.a)], j.spec.b.map(|b| index[&EntityId(b)]));
        let mut sets = Sets((0..n).collect());
        for j in self.joints.values() {
            let (a, b) = ends(j);
            for i in [Some(a), b].into_iter().flatten() {
                if !bodies[i].1.exact {
                    bodies[i].1.make_exact();
                }
            }
            if let Some(b) = b
                && !bodies[a].1.fixed
                && !bodies[b].1.fixed
            {
                sets.join(a, b);
            }
            if j.driven() {
                bodies[a].1.wake();
                if let Some(b) = b {
                    bodies[b].1.wake();
                }
            }
        }
        for (_, b) in bodies.iter_mut() {
            if b.vehicle.as_ref().is_some_and(|v| v.driven()) {
                b.wake();
            }
        }
        // What moves wakes what it comes near, and what is joined wakes
        // together.
        let moves = |b: &Body| b.exact && !b.sleeping && !b.fixed && b.still == 0;
        let near = |a: &Body, b: &Body| (a.pos - b.pos).length() < a.radius + b.radius + 0.1 + (a.vel.length() + b.vel.length()) * DT;
        loop {
            let mut more = false;
            for i in 0..n {
                if !moves(&bodies[i].1) {
                    continue;
                }
                for k in 0..n {
                    if bodies[k].1.sleeping && (near(&bodies[i].1, &bodies[k].1) || sets.of(i) == sets.of(k)) {
                        bodies[k].1.wake();
                        more = bodies[k].1.exact;
                    }
                }
            }
            if !more {
                break;
            }
        }
        // The solver takes what is awake of its own, and what is near that.
        for i in 0..n {
            mine[i] = bodies[i].1.exact && !bodies[i].1.sleeping && !bodies[i].1.fixed;
        }
        if !mine.contains(&true) {
            return mine;
        }
        let mut list: Vec<usize> = (0..n).filter(|i| mine[*i]).collect();
        let mut at = 0;
        while at < list.len() {
            let i = list[at];
            at += 1;
            // Still things stop others, and do not pass a push on.
            if bodies[i].1.fixed || bodies[i].1.sleeping {
                continue;
            }
            for k in 0..n {
                if !mine[k] && near(&bodies[i].1, &bodies[k].1) {
                    mine[k] = true;
                    list.push(k);
                }
            }
        }
        for j in self.joints.values() {
            let (a, b) = ends(j);
            for (x, y) in [(Some(a), b), (b, Some(a))] {
                if let (Some(x), Some(y)) = (x, y)
                    && mine[x]
                    && !mine[y]
                {
                    mine[y] = true;
                    list.push(y);
                }
            }
        }
        // Groups that have nothing to do with each other are worked out by
        // themselves, each at its own pace in slow motion.
        let mut groups = Sets((0..n).collect());
        for (x, i) in list.iter().enumerate() {
            for k in &list[x + 1..] {
                let (a, b) = (&bodies[*i].1, &bodies[*k].1);
                let still = |b: &Body| b.fixed || b.sleeping;
                if !still(a) && !still(b) && near(a, b) {
                    groups.join(*i, *k);
                }
            }
        }
        for i in (0..n).filter(|i| mine[*i]) {
            let s = sets.of(i);
            groups.join(i, s);
        }
        let mut heads: Vec<usize> = list
            .iter()
            .filter(|i| !bodies[**i].1.fixed && !bodies[**i].1.sleeping)
            .map(|i| groups.of(*i))
            .collect();
        heads.sort();
        heads.dedup();
        let tick = self.tick;
        let set = self.physics;
        for head in heads {
            // Still things take part in every group.
            let who: Vec<usize> = (0..n)
                .filter(|i| mine[*i] && (bodies[*i].1.fixed || bodies[*i].1.sleeping || groups.of(*i) == head))
                .collect();
            let pace = who
                .iter()
                .filter(|i| !bodies[**i].1.fixed && !bodies[**i].1.sleeping)
                .filter_map(|i| slow.get(&bodies[*i].0))
                .fold(1.0f64, |a, b| a.min(*b));
            if pace <= 0.0 {
                continue;
            }
            let place = |i: usize| who.iter().position(|x| *x == i);
            let ids: Vec<EntityId> = who.iter().map(|i| bodies[*i].0).collect();
            let world = who.len();
            let mut joints = Vec::new();
            let mut apart = Vec::new();
            for j in self.joints.values_mut() {
                let (a, b) = ends(j);
                let Some(a) = place(a) else { continue };
                let b = match b {
                    Some(b) => match place(b) {
                        Some(b) => b,
                        None => continue,
                    },
                    None => world,
                };
                if b != world && !j.spec.collide && !matches!(j.spec.kind, JointKind::Rope | JointKind::Spring) {
                    apart.push((a.min(b), a.max(b)));
                }
                joints.push((a, b, j));
            }
            // The limbs of one figure lie in each other's way at rest.
            let whose: Vec<_> = ids.iter().map(|id| limb_of(*id).map(|l| l.0)).collect();
            for (i, a) in whose.iter().enumerate().filter(|w| w.1.is_some()) {
                apart.extend((i + 1..whose.len()).filter(|k| whose[*k] == *a).map(|k| (i, k)));
            }
            let mut members: Vec<&mut Body> = Vec::new();
            let mut rest = &mut *bodies;
            let mut from = 0;
            for i in &who {
                let (_, tail) = rest.split_at_mut(i - from);
                let (one, tail) = tail.split_first_mut().expect("in range");
                members.push(&mut one.1);
                (rest, from) = (tail, i + 1);
            }
            let mut g = Group {
                bodies: members,
                ids,
                joints,
                apart,
            };
            let hits = solver::tick(&mut g, w, &set, DT * pace, tick);
            for (id, hit) in g.ids.iter().zip(hits) {
                if hit > IMPACT_SPEED {
                    events.push(SimEvent::Impact { entity: *id, speed: hit });
                }
            }
        }
        let broke: Vec<u32> = self.joints.iter().filter(|j| j.1.broke).map(|j| *j.0).collect();
        for id in broke {
            let Some(j) = self.joints.remove(&id) else { continue };
            let (a, b) = ends(&j);
            let at = j.ends(&bodies[a].1, b.map(|b| &*bodies[b].1))[0];
            events.push(SimEvent::JointBroke {
                joint: id,
                name: j.spec.name.clone(),
                a: EntityId(j.spec.a),
                b: j.spec.b.map(EntityId),
                pos: at.to_array(),
            });
        }
        // Things that are joined fall asleep together.
        let mut tired: BTreeMap<usize, bool> = BTreeMap::new();
        for (i, (_, b)) in bodies.iter().enumerate() {
            if b.exact && !b.fixed {
                let t = b.sleeping || (b.still >= SLEEP_TICKS && b.pushes.is_empty() && !b.vehicle.as_ref().is_some_and(|v| v.driven()));
                let all = tired.entry(sets.of(i)).or_insert(true);
                *all &= t;
            }
        }
        for j in self.joints.values().filter(|j| j.driven()) {
            tired.insert(sets.of(ends(j).0), false);
            if let Some(b) = ends(j).1 {
                tired.insert(sets.of(b), false);
            }
        }
        for i in 0..n {
            let b = &mut bodies[i].1;
            let sleeps = if b.exact {
                tired.get(&sets.of(i)) == Some(&true)
            } else {
                b.still >= SLEEP_TICKS
            };
            if mine[i] && !b.fixed && !b.sleeping && sleeps {
                b.sleeping = true;
                (b.vel, b.ang) = (DVec3::ZERO, DVec3::ZERO);
            }
        }
        mine
    }
}

/// A motor in words: "to 90", "at 30 a second".
pub fn motor_words(m: &Motor) -> String {
    match m.to {
        Some(t) => format!("to {t}"),
        None => format!("at {} a second", m.speed),
    }
}

/// The wheels as parts of its rig or as models on it.
fn show_wheels(d: &mut Drawn, b: &Body, v: &Vehicle) {
    d.limbs.clear();
    d.extras.clear();
    for (i, w) in v.spec.wheels.iter().enumerate() {
        let (at, turned) = v.wheel(i);
        let turn = exact::facing(turned).to_array();
        // A wheel turns against its own z when it rolls forward.
        let roll = -v.wheels[i].rolled;
        if let Some(part) = &w.part {
            d.limbs.push(Limb {
                part: part.clone(),
                turn,
                shift: [0.0, v.wheels[i].up, 0.0],
                roll,
            });
        } else if let Some(model) = &w.model {
            d.extras.push(Extra {
                model: model.clone(),
                at: (at - b.origin).to_array(),
                turn,
                roll,
                scale: 1.0,
            });
        }
    }
}
