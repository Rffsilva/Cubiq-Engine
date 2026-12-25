//! Projectiles: arrows, bullets, rockets. Small entities that fly on a
//! simple curve (speed and gravity), hit the voxels or an entity, and are
//! gone. The server moves them; clients are told once where and how one
//! was launched and draw the same curve themselves, so a projectile costs
//! one short message when it appears and a number when it goes.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entity::{Entity, EntityId, kinds};
use crate::hit::{hit_box, ray_box, ray_voxels};
use crate::sim::{Sim, SimEvent};
use crate::{DT, TICK_HZ, VoxelWorld};

/// Most projectiles flying at once in a game.
pub const MAX_PROJECTILES: usize = 256;
/// Fastest projectile, metres per second.
pub const MAX_SPEED: f64 = 300.0;
/// Longest flight, seconds.
pub const MAX_LIFE: f64 = 30.0;
/// Largest hole an explosive one leaves, metres.
pub const MAX_EXPLODE: f64 = 4.0;

/// How a projectile was launched. With gravity `g` it is, `n` ticks
/// later, at `origin + v0 * n * DT - up * g * DT * DT * n * (n + 1) / 2`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Projectile {
    /// Where it started, metres.
    pub origin: [f64; 3],
    /// Its velocity then, metres per second.
    pub v0: [f64; 3],
    /// Downward pull, m/s² (0: it flies straight).
    pub gravity: f64,
    /// The tick it was launched on.
    pub born: u64,
    /// The tick it ends on if it hits nothing.
    pub until: u64,
    /// Who shot it (never hit by it).
    pub owner: Option<EntityId>,
    /// How fat it is: it hits entities this close to its path, metres.
    pub radius: f64,
    /// Damage for what it hits (for scripts; see the "damage" event).
    pub damage: f64,
    /// Radius of the hole it leaves in the voxels, metres; 0: none.
    pub explode: f64,
    /// Effect shown where it hits ("" = none).
    pub effect: String,
    /// Sound played where it hits ("" = none).
    pub sound: String,
    /// Its velocity now.
    pub vel: [f64; 3],
    /// The time scale its launch (`origin`, `v0`, `born`) was made for:
    /// in slow motion it is launched again, slower, where it is
    /// (`game.time_scale`), so that clients draw it on the slower curve.
    #[serde(default = "one")]
    pub slowed: f64,
}

fn one() -> f64 {
    1.0
}

impl Projectile {
    /// The pull its launch is drawn with: `gravity` as slowed.
    pub fn drawn_gravity(&self) -> f64 {
        self.gravity * self.slowed * self.slowed
    }
}

/// What to launch (see [`Sim::shoot`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub from: DVec3,
    /// Velocity, metres per second.
    pub vel: DVec3,
    pub gravity: f64,
    /// Seconds it flies at most.
    pub life: f64,
    pub owner: Option<EntityId>,
    pub radius: f64,
    pub damage: f64,
    pub explode: f64,
    pub effect: String,
    pub sound: String,
    pub model: Option<String>,
    pub name: String,
}

impl Default for Shot {
    fn default() -> Self {
        Self {
            from: DVec3::ZERO,
            vel: DVec3::X,
            gravity: 0.0,
            life: 3.0,
            owner: None,
            radius: 0.1,
            damage: 0.0,
            explode: 0.0,
            effect: String::new(),
            sound: String::new(),
            model: None,
            name: String::new(),
        }
    }
}

impl Projectile {
    /// Where it is `t` seconds after launch (what clients draw).
    pub fn at(origin: [f64; 3], v0: [f64; 3], gravity: f64, t: f64) -> [f64; 3] {
        let t = t.max(0.0);
        [
            origin[0] + v0[0] * t,
            origin[1] + v0[1] * t - 0.5 * gravity * t * (t + DT),
            origin[2] + v0[2] * t,
        ]
    }
}

impl Sim {
    /// Projectiles in flight.
    pub fn projectile_count(&self) -> usize {
        self.entities.values().filter(|e| e.projectile.is_some()).count()
    }

    /// Launch a projectile; returns its entity id. Numbers out of range
    /// are clamped; the caller checks [`MAX_PROJECTILES`].
    pub fn shoot(&mut self, s: Shot) -> EntityId {
        let speed = s.vel.length();
        let vel = if speed > MAX_SPEED { s.vel * (MAX_SPEED / speed) } else { s.vel };
        let life = (s.life.clamp(DT, MAX_LIFE) * TICK_HZ as f64).round() as u64;
        let mut e = Entity::new(kinds::PROJECTILE, s.from.to_array());
        e.name = s.name;
        e.model = s.model;
        e.projectile = Some(Box::new(Projectile {
            origin: e.pos,
            v0: vel.to_array(),
            gravity: s.gravity.clamp(-100.0, 100.0),
            born: self.tick,
            until: self.tick + life.max(1),
            owner: s.owner,
            radius: s.radius.clamp(0.0, 2.0),
            damage: s.damage,
            explode: s.explode.clamp(0.0, MAX_EXPLODE),
            effect: s.effect,
            sound: s.sound,
            vel: vel.to_array(),
            slowed: 1.0,
        }));
        self.spawn(e)
    }

    /// Move every projectile one tick along its curve; the ones that hit
    /// something (or run out of time) are removed.
    pub(crate) fn step_projectiles(&mut self, w: &mut dyn VoxelWorld, events: &mut Vec<SimEvent>) {
        let ids: Vec<EntityId> = self.entities.values().filter(|e| e.projectile.is_some()).map(|e| e.id).collect();
        if ids.is_empty() {
            return;
        }
        let boxes: Vec<(EntityId, crate::Aabb)> = self
            .entities
            .values()
            .filter_map(|e| Some((e.id, hit_box(e, &self.params)?)))
            .collect();
        let tick = self.tick;
        for id in ids {
            let e = self.entities.get_mut(&id).expect("listed");
            let slow = e.slow.unwrap_or(1.0);
            let p = e.projectile.as_mut().expect("listed");
            if slow != p.slowed {
                // Launched again from here, at the new pace, with the
                // time it has left stretched or shrunk to match.
                if slow > 0.0 && p.slowed > 0.0 {
                    let left = p.until.saturating_sub(tick) as f64 * p.slowed / slow;
                    p.until = tick + left.ceil().max(1.0) as u64;
                }
                p.origin = e.pos;
                p.v0 = (DVec3::from_array(p.vel) * slow).to_array();
                p.born = tick - 1;
                p.slowed = slow;
            }
            if slow == 0.0 {
                // Stands still in the air, its time with it.
                p.until += 1;
                continue;
            }
            let from = DVec3::from_array(e.pos);
            let mut vel = DVec3::from_array(p.vel);
            vel.y -= p.gravity * DT * slow;
            let step = vel * DT * slow;
            let len = step.length();
            let mut hit: Option<(f64, Option<EntityId>, DVec3)> = None;
            if len > 1e-9 {
                let dir = step / len;
                if let Some((t, n)) = ray_voxels(w, from, dir, len) {
                    hit = Some((t, None, n));
                }
                for (bid, b) in &boxes {
                    if Some(*bid) == p.owner {
                        continue;
                    }
                    let fat = crate::Aabb::new(b.min - DVec3::splat(p.radius), b.max + DVec3::splat(p.radius));
                    let reach = hit.map_or(len, |h| h.0);
                    if let Some((t, n)) = ray_box(from, dir, reach, &fat)
                        && hit.is_none_or(|h| t < h.0)
                    {
                        hit = Some((t, Some(*bid), n));
                    }
                }
            }
            let ended = match hit {
                Some((t, target, normal)) => Some((from + step * (t / len), target, normal)),
                None => {
                    p.vel = vel.to_array();
                    e.pos = (from + step).to_array();
                    // Out of time: explosive ones go off where they are.
                    (tick >= p.until).then_some((from + step, None, DVec3::Y))
                }
            };
            if let Some((pos, target, normal)) = ended {
                let e = self.remove(id).expect("listed");
                let p = e.projectile.expect("listed");
                if hit.is_some() || p.explode > 0.0 {
                    events.push(SimEvent::ProjectileHit {
                        projectile: id,
                        owner: p.owner,
                        target,
                        pos: pos.to_array(),
                        normal: normal.to_array(),
                        damage: p.damage,
                        explode: p.explode,
                        effect: p.effect,
                        sound: p.sound,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::TestWorld;

    fn flat() -> TestWorld {
        TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        }
    }

    fn fly(sim: &mut Sim, w: &mut TestWorld, ticks: u32) -> Vec<SimEvent> {
        let mut out = Vec::new();
        for _ in 0..ticks {
            out.extend(sim.step(w));
        }
        out
    }

    #[test]
    fn projectiles_fly_fall_hit_and_expire() {
        let mut w = flat();
        let mut sim = Sim::new(&[], DVec3::ZERO);
        let (_, me, _) = sim.join("ana", &mut w);
        let mut target = Entity::new("enemy", [10.0, 0.0, 0.0]);
        target.rig = Some("player".into());
        let target = sim.spawn(target);
        // Straight at the target: the shooter is never hit, the target is.
        let a = sim.shoot(Shot {
            from: DVec3::new(0.0, 1.5, 0.0),
            vel: DVec3::X * 30.0,
            owner: Some(me),
            damage: 7.0,
            ..Default::default()
        });
        assert_eq!(sim.projectile_count(), 1);
        let ev = fly(&mut sim, &mut w, 30);
        let hits: Vec<_> = ev.iter().filter(|e| matches!(e, SimEvent::ProjectileHit { .. })).collect();
        match hits.as_slice() {
            [
                SimEvent::ProjectileHit {
                    projectile,
                    owner,
                    target: t,
                    pos,
                    damage,
                    ..
                },
            ] => {
                assert_eq!((*projectile, *owner, *t, *damage), (a, Some(me), Some(target), 7.0));
                assert!((pos[0] - 9.6).abs() < 1e-6, "its fat nose met the box: {pos:?}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(sim.projectile_count(), 0);
        // A lobbed one follows the curve clients draw, and lands.
        let b = sim.shoot(Shot {
            from: DVec3::new(0.0, 1.5, 5.0),
            vel: DVec3::new(6.0, 6.0, 0.0),
            gravity: 20.0,
            life: 10.0,
            ..Default::default()
        });
        let born = sim.tick;
        fly(&mut sim, &mut w, 10);
        let pr = sim.entities[&b].projectile.clone().unwrap();
        let want = Projectile::at(pr.origin, pr.v0, pr.gravity, (sim.tick - born) as f64 * DT);
        let got = sim.entities[&b].pos;
        assert!(
            (DVec3::from_array(want) - DVec3::from_array(got)).length() < 1e-9,
            "{want:?} {got:?}"
        );
        let ev = fly(&mut sim, &mut w, 60);
        assert!(
            ev.iter()
                .any(|e| matches!(e, SimEvent::ProjectileHit { target: None, pos, normal, .. } if pos[1].abs() < 1e-6 && normal[1] == 1.0)),
            "{ev:?}"
        );
        // One that hits nothing just ends; an explosive one goes off.
        sim.shoot(Shot {
            from: DVec3::new(0.0, 50.0, 0.0),
            vel: DVec3::Z,
            life: 0.2,
            ..Default::default()
        });
        sim.shoot(Shot {
            from: DVec3::new(0.0, 60.0, 0.0),
            vel: DVec3::Z,
            life: 0.2,
            explode: 1.0,
            ..Default::default()
        });
        let ev = fly(&mut sim, &mut w, 10);
        assert_eq!(sim.projectile_count(), 0);
        let n = ev.iter().filter(|e| matches!(e, SimEvent::ProjectileHit { .. })).count();
        assert_eq!(n, 1, "{ev:?}");
    }
}
