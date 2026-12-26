//! Characters and moving bodies: sitting in a vehicle, standing on a raft,
//! being run over, pushing a crate.

use std::collections::BTreeMap;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DT;
use crate::body::Body;
use crate::collide::{Aabb, VoxelWorld, move_box, overlaps_solid};
use crate::controller::{CharacterState, Input};
use crate::entity::{Entity, EntityId};
use crate::exact;
use crate::sim::{Sim, SimEvent, own_params};
use crate::vehicle::Controls;

/// A character's seat on something with a body (`game.sit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub on: EntityId,
    /// Where its feet are, metres from the foot of the thing, in its frame.
    pub at: DVec3,
    /// Which way it faces, degrees from the way the thing faces.
    pub yaw: f64,
    /// Its controls drive: forward and back, left and right, jump for the
    /// handbrake.
    pub drives: bool,
    /// The controls name a direction of the world to drive to, for cameras
    /// that do not turn with the vehicle.
    pub toward: bool,
    /// Metres from its feet to its eyes.
    pub eye: f64,
}

/// What the player's own machine knows of its seat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SeatPoint {
    /// The entity it sits on.
    pub on: u32,
    /// Metres from that entity's `pos`, in its frame.
    pub at: [f64; 3],
    /// Which way it faces, degrees from the way that entity faces.
    pub yaw: f64,
    /// Metres from its feet to its eyes.
    pub eye: f64,
    /// Forward, back, left and right are pedals and steering.
    pub drives: bool,
}

/// Eyes of one that sits, metres above its feet.
pub const SEATED_EYE: f64 = 1.2;

/// Slower bumps hurt nobody, m/s.
const BUMP: f64 = 3.0;

impl Controls {
    /// Drive along `wish` (world x and z, length up to 1) with a vehicle
    /// that faces `yaw` and goes `speed`; turns round in three goes when it
    /// lies behind.
    pub fn toward(wish: DVec3, yaw: f64, speed: f64) -> Self {
        let l = wish.with_y(0.0).length();
        if l < 1e-3 {
            return Self::default();
        }
        let ahead = exact::facing(yaw) * DVec3::X;
        let right = DVec3::new(-ahead.z, 0.0, ahead.x);
        let off = exact::atan2(wish.dot(right), wish.dot(ahead)).to_degrees();
        let l = l.min(1.0);
        if off.abs() > 100.0 {
            // Backwards the front swings the other way.
            let s = if speed > 0.5 { off.signum() } else { -off.signum() };
            return Self {
                throttle: -0.8 * l,
                steer: s,
                ..Default::default()
            };
        }
        Self {
            throttle: l * (1.0 - off.abs() / 130.0),
            steer: (off / 25.0).clamp(-1.0, 1.0),
            ..Default::default()
        }
    }

    /// What a player's keys say: `input` has the direction in the world and
    /// where they look.
    fn of(input: &Input, seat: &Seat, b: &Body) -> Self {
        let wish = input.wish();
        let mut c = if seat.toward {
            Self::toward(wish, exact::heading(b.rot).0, b.vel.dot(b.rot * DVec3::X))
        } else {
            let look = exact::facing(input.yaw_deg()) * DVec3::X;
            Self {
                throttle: (wish.dot(look) * 100.0).round() / 100.0,
                steer: (wish.dot(DVec3::new(-look.z, 0.0, look.x)) * 100.0).round() / 100.0,
                ..Default::default()
            }
        };
        c.throttle = c.throttle.clamp(-1.0, 1.0);
        c.steer = c.steer.clamp(-1.0, 1.0);
        c.handbrake = input.jump();
        c
    }
}

/// Where the foot of an entity with a body is from the middle of the body,
/// in body axes.
pub fn foot(e: &Entity, b: &Body) -> DVec3 {
    let up = if e.rig.is_some() { 0.0 } else { e.size.map_or(0.0, |s| s[1] * 0.5) };
    b.origin - DVec3::Y * up
}

/// Points spread over a character's box.
fn spots(b: &Aabb) -> impl Iterator<Item = DVec3> {
    let (lo, d) = (b.min, b.max - b.min);
    (0..5).flat_map(move |y| {
        [(0.5, 0.5), (0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .into_iter()
            .map(move |(x, z)| lo + d * DVec3::new(x, 0.03 + 0.24 * y as f64, z))
    })
}

impl Sim {
    /// Seat a character (or a figure that is none) on something with a body.
    pub fn sit(&mut self, id: EntityId, seat: Seat) -> Result<(), String> {
        let on = self
            .entities
            .get(&seat.on)
            .ok_or_else(|| format!("there is no entity {}", seat.on.0))?;
        if on.body.is_none() {
            return Err(format!(
                "entity {} has no physics body to sit on; give it one first (game.set_vehicle, game.set_body)",
                seat.on.0
            ));
        }
        if seat.on == id {
            return Err("nothing can sit on itself".into());
        }
        if seat.drives {
            let other = self
                .entities
                .values()
                .find(|e| e.id != id && e.seat.as_ref().is_some_and(|s| s.on == seat.on && s.drives));
            if let Some(o) = other {
                return Err(format!("entity {} drives it already; seat this one with drive = false", o.id.0));
            }
        }
        let e = self.entities.get_mut(&id).ok_or_else(|| format!("there is no entity {}", id.0))?;
        if e.body.is_some() {
            return Err(format!("entity {} is a physics body itself; join it with game.joint instead", id.0));
        }
        e.walk = None;
        e.seat = Some(Box::new(seat));
        self.place_seated();
        Ok(())
    }

    /// Get up: beside the thing it sat on, where there is room. Where it
    /// stands then; none if it did not sit.
    pub fn stand(&mut self, w: &mut dyn VoxelWorld, id: EntityId, to: Option<DVec3>) -> Option<DVec3> {
        let e = self.entities.get(&id)?;
        let seat = *e.seat.as_deref()?;
        let p = own_params(e, &self.params).unwrap_or_else(|| self.params.clone());
        let mut feet = to.unwrap_or(e.pos());
        let mut vel = DVec3::ZERO;
        if let (None, Some(o)) = (to, self.entities.get(&seat.on))
            && let Some(b) = o.body.as_deref()
        {
            vel = b.speed_at(feet);
            let half = b.size.as_dvec3() * b.voxel_size * 0.5;
            let (side, long) = (half.z + p.half_width + 0.25, half.x + p.half_width + 0.25);
            let own = foot(o, b) + seat.at;
            let near = if own.z < 0.0 { -1.0 } else { 1.0 };
            let low = foot(o, b).y;
            let places = [
                DVec3::new(own.x, low, side * near),
                DVec3::new(own.x, low, -side * near),
                DVec3::new(-long, low, 0.0),
                DVec3::new(long, low, 0.0),
            ];
            let mut free = |at: DVec3| !overlaps_solid(w, &Aabb::standing(at, p.half_width, p.height)) && !b.contains(at + DVec3::Y);
            let up = |k: i32| DVec3::Y * (k as f64 * 0.25);
            let found = (0..8).find_map(|k| places.iter().map(|q| b.pos + b.rot * *q + up(k) + DVec3::Y * 0.05).find(|q| free(*q)));
            // Else on top of it.
            feet = found.unwrap_or(b.pos + DVec3::Y * (b.radius + 0.1));
        }
        if seat.drives
            && let Some(v) = self
                .entities
                .get_mut(&seat.on)
                .and_then(|e| e.body.as_mut())
                .and_then(|b| b.vehicle.as_mut())
        {
            v.controls = None;
        }
        let e = self.entities.get_mut(&id)?;
        e.seat = None;
        e.pos = feet.to_array();
        if let Some(d) = &mut e.drawn {
            d.lean = None;
        }
        if let Some(c) = &mut e.character {
            *c = CharacterState::at(feet);
            c.vel = vel.to_array();
        }
        Some(feet)
    }

    /// The controls of those who drive, for this tick.
    pub(crate) fn drive_seated(&mut self, bodies: &mut [(EntityId, Box<Body>)]) {
        for p in self.players.values() {
            let Some(seat) = self.entities.get(&p.entity).and_then(|e| e.seat.as_deref()) else {
                continue;
            };
            if !seat.drives {
                continue;
            }
            if let Some((_, b)) = bodies.iter_mut().find(|b| b.0 == seat.on) {
                let c = Controls::of(&p.last, seat, b);
                if let Some(v) = &mut b.vehicle {
                    if v.controls != Some(c) {
                        b.sleeping = false;
                        b.still = 0;
                    }
                    v.controls = Some(c);
                }
            }
        }
    }

    /// Everyone who sits goes where their seat is.
    pub(crate) fn place_seated(&mut self) {
        let mut to = Vec::new();
        for e in self.entities.values() {
            let Some(s) = e.seat.as_deref() else { continue };
            let on = self.entities.get(&s.on).and_then(|o| Some((o, o.body.as_deref()?)));
            to.push((
                e.id,
                on.map(|(o, b)| (b.pos + b.rot * (foot(o, b) + s.at), b.rot * exact::facing(s.yaw), b.vel)),
            ));
        }
        for (id, at) in to {
            let Some(e) = self.entities.get_mut(&id) else { continue };
            let Some((pos, rot, vel)) = at else {
                // What it sat on is gone.
                e.seat = None;
                if let Some(d) = &mut e.drawn {
                    d.lean = None;
                }
                continue;
            };
            e.pos = pos.to_array();
            e.yaw = exact::heading(rot).0;
            if let Some(c) = &mut e.character {
                *c = CharacterState {
                    on_ground: true,
                    ..CharacterState::at(pos)
                };
                c.vel = [0.0; 3];
            }
            let _ = vel;
            if e.rig.is_some() {
                let lean = (exact::facing(e.yaw).inverse() * rot).normalize();
                e.drawn.get_or_insert_default().lean = Some(lean.to_array());
            }
        }
    }

    /// The seat of a character as its own machine is told it.
    pub(crate) fn seat_point(&self, e: &Entity) -> Option<SeatPoint> {
        let s = e.seat.as_deref()?;
        let o = self.entities.get(&s.on)?;
        // The foot of a model whose `pos` is the middle of its box.
        let up = if o.rig.is_some() { 0.0 } else { o.size.map_or(0.0, |s| s[1] * 0.5) };
        Some(SeatPoint {
            on: s.on.0,
            at: (s.at - DVec3::Y * up).to_array(),
            yaw: s.yaw,
            eye: s.eye,
            drives: s.drives && !s.toward,
        })
    }

    /// Moving bodies carry who stands on them and shove who is in the way;
    /// who walks against a body pushes it.
    pub(crate) fn meet_people(&mut self, w: &mut dyn VoxelWorld, bodies: &mut [(EntityId, Box<Body>)], events: &mut Vec<SimEvent>) {
        if !bodies.iter().any(|b| b.1.exact && !b.1.fixed) {
            return;
        }
        let pushes: BTreeMap<EntityId, DVec3> = self.players.values().map(|p| (p.entity, p.last.wish())).collect();
        let (person, strength) = (self.physics.person, self.physics.push);
        for e in self.entities.values_mut() {
            if e.seat.is_some() || e.untouchable {
                continue;
            }
            let Some(c) = e.character else { continue };
            let p = own_params(e, &self.params).unwrap_or_else(|| self.params.clone());
            let mut feet = c.pos();
            let mut vel = DVec3::from_array(c.vel);
            let mut moved = false;
            for (id, b) in bodies.iter_mut() {
                let chest = feet + DVec3::Y * p.height * 0.5;
                if !b.exact || b.fixed || b.pos.distance(chest) > b.radius + p.height {
                    continue;
                }
                let me = Aabb::standing(feet, p.half_width * 0.95, p.height);
                // Standing on it.
                let under = spots(&me)
                    .take(5)
                    .map(|q| q.with_y(feet.y - 0.06))
                    .find(|q| b.contains(*q) || b.contains(*q - DVec3::Y * 0.06));
                if let Some(at) = under
                    && vel.y <= b.speed_at(at).y + 0.5
                {
                    if !b.sleeping {
                        let d = b.speed_at(at) * DT;
                        let (to, _) = move_box(w, &me, d.with_y(0.0));
                        feet += (to.min - me.min).with_y(0.0);
                        // Characters collide by voxels of the world: on the
                        // top one the body fills now, not a little in it.
                        let vs = w.voxel_size();
                        let now = Aabb::standing(feet, p.half_width * 0.95, p.height);
                        let row = ((feet.y + d.y + 0.3) / vs).floor() as i32;
                        let filled = |y: i32| {
                            let y = (y as f64 + 0.5) * vs;
                            spots(&now).take(5).any(|q| b.contains(q.with_y(y)))
                        };
                        if let Some(top) = (0..10).map(|k| row - k).find(|y| filled(*y)) {
                            let y = (top + 1) as f64 * vs + 1e-4;
                            let (to, _) = move_box(w, &now, DVec3::Y * (y - feet.y).max(0.0));
                            feet.y = if y < feet.y { y } else { feet.y + to.min.y - now.min.y };
                        }
                        moved = true;
                    }
                    let weight = -DVec3::Y * (person * self.physics.gravity * DT);
                    let asleep = b.sleeping;
                    b.impulse_at(weight, at);
                    // Somebody standing still on it does not keep it awake.
                    if asleep {
                        b.sleeping = true;
                        (b.vel, b.ang) = (DVec3::ZERO, DVec3::ZERO);
                    }
                    continue;
                }
                // In its way.
                let inside: Vec<DVec3> = spots(&me).filter(|q| b.contains(*q)).collect();
                if !inside.is_empty() && !b.sleeping {
                    let at = inside.iter().sum::<DVec3>() / inside.len() as f64;
                    let v = b.speed_at(at);
                    let away = (chest - b.pos).with_y(0.0).normalize_or(DVec3::X);
                    let flat = v.with_y(0.0);
                    let way = if flat.length() > 0.3 { flat.normalize() } else { away };
                    let speed = (flat - vel.with_y(0.0)).dot(way);
                    let out = |b: &Body, a: Aabb| spots(&a).any(|q| b.contains(q));
                    let mut box_ = me;
                    for _ in 0..8 {
                        let (to, _) = move_box(w, &box_, way * (flat.length() * DT * 0.25).max(0.04) + away * 0.02);
                        box_ = to;
                        if !out(b, box_) {
                            break;
                        }
                    }
                    feet += box_.min - me.min;
                    moved = true;
                    if speed > 0.5 {
                        vel += way * speed;
                        if speed > BUMP {
                            vel.y = vel.y.max((speed * 0.3).min(5.0));
                            events.push(SimEvent::RunInto {
                                entity: e.id,
                                by: *id,
                                speed,
                            });
                        }
                        b.impulse_at(-way * (person * speed), at);
                    }
                    continue;
                }
                // Walking against it.
                let Some(wish) = pushes.get(&e.id).filter(|w| w.length() > 0.1) else {
                    continue;
                };
                let way = wish.normalize();
                let ahead = [0.25, 0.5, 0.8]
                    .into_iter()
                    .map(|h| feet + DVec3::Y * (p.height * h) + way * (p.half_width * 1.3 + 0.12))
                    .find(|q| b.contains(*q));
                if let Some(at) = ahead
                    && b.speed_at(at).dot(way) < 2.0
                {
                    b.impulse_at(way * (strength * DT), at);
                }
            }
            if moved {
                let c = CharacterState {
                    pos: feet.to_array(),
                    vel: vel.to_array(),
                    ..c
                };
                e.character = Some(c);
                e.pos = c.pos;
            }
        }
    }
}
