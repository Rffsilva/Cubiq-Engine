//! Figures that go limp (`game.limp`): their limbs become bodies on joints
//! that bend as far as limbs do, so they crumple, tumble downstairs and are
//! knocked over by cars. They never come apart: no joint of theirs breaks.
//!
//! The bodies are no entities of their own. In the solver they have ids that
//! tell whose they are ([`limb_id`]).

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};

use crate::DT;
use crate::body::Body;
use crate::collide::{Aabb, VoxelWorld, move_box, overlaps_solid};
use crate::controller::CharacterState;
use crate::drawn::{Limb, Limpness};
use crate::entity::{Entity, EntityId};
use crate::exact;
use crate::joint::Joint;
use crate::sim::{Sim, SimEvent, own_params};

/// Most limbs of one figure, and most figures that are limp at once.
pub const MAX_LIMBS: usize = 20;
pub const MAX_LIMP: usize = 64;

/// Set in the ids of limbs; no entity gets that far.
const LIMB: u32 = 0x8000_0000;
/// Bits of the id that count the limbs of one figure.
const BITS: u32 = 5;

/// The id the body of limb `n` of a figure has in the solver.
pub fn limb_id(of: EntityId, n: usize) -> EntityId {
    EntityId(LIMB | of.0 << BITS | n as u32)
}

/// Whose limb this is, and which.
pub fn limb_of(id: EntityId) -> Option<(EntityId, usize)> {
    (id.0 & LIMB != 0).then_some((EntityId((id.0 & !LIMB) >> BITS), (id.0 & ((1 << BITS) - 1)) as usize))
}

/// A part of the rig and the limb it goes with.
#[derive(Clone, Debug, PartialEq)]
pub struct Follows {
    pub part: String,
    pub limb: usize,
    /// Its joint from the middle of the limb's body, and its turn, both in
    /// the axes of that body.
    pub at: DVec3,
    pub turn: DQuat,
    /// The part it hangs from, by its place in this list; none: the figure.
    pub parent: Option<usize>,
    /// Its joint from its parent's, in metres of the rig.
    pub pivot: DVec3,
    /// It hangs otherwise than at rest, or is a limb itself: told to those
    /// who draw it.
    pub told: bool,
}

/// A figure that is limp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limp {
    /// The first is the trunk. (Taken out while they are moved.)
    pub limbs: Vec<Option<Box<Body>>>,
    pub parts: Vec<Follows>,
    pub scale: f64,
    /// The tick it went limp on.
    pub since: u64,
    /// The tick it gets up by itself, if it lies still by then or two
    /// seconds later whatever it does.
    pub until: Option<u64>,
    /// Seconds getting up takes.
    pub rise: f64,
    /// The box all of it is in.
    pub bounds: Option<Aabb>,
    /// The last blow that was told of: the tick and m/s.
    pub told: Option<(u64, f64)>,
}

/// Ticks in which only a blow half as hard again as the last is news.
const NEWS_TICKS: u64 = 15;

impl Limp {
    pub fn bodies(&self) -> impl Iterator<Item = &Body> {
        self.limbs.iter().flatten().map(|b| &**b)
    }

    pub fn bodies_mut(&mut self) -> impl Iterator<Item = &mut Body> {
        self.limbs.iter_mut().flatten().map(|b| &mut **b)
    }

    /// Whether a blow of `speed` is worth an event: a figure that tumbles
    /// or lies under a wheel bumps into something nearly every tick.
    pub fn is_news(&mut self, speed: f64, tick: u64) -> bool {
        let news = self.told.is_none_or(|(at, was)| tick >= at + NEWS_TICKS || speed > was * 1.5);
        if news {
            self.told = Some((tick, speed));
        }
        news
    }

    pub fn trunk(&self) -> Option<&Body> {
        self.limbs.first()?.as_deref()
    }

    pub fn mass(&self) -> f64 {
        self.bodies().map(Body::mass).sum()
    }

    pub fn resting(&self) -> bool {
        self.bodies().all(|b| b.sleeping)
    }

    /// Metres a second, of all of it.
    pub fn velocity(&self) -> DVec3 {
        self.bodies().map(|b| b.vel * b.mass()).sum::<DVec3>() / self.mass().max(1e-9)
    }

    /// Hit it: change of momentum, kg·m/s, at a point of the world (none:
    /// all of it alike).
    pub fn impulse(&mut self, j: DVec3, at: Option<DVec3>) {
        let mass = self.mass().max(1e-9);
        self.bodies_mut().for_each(Body::wake);
        let Some(at) = at else {
            self.bodies_mut().for_each(|b| b.vel += j / mass);
            return;
        };
        // Half goes into the limb that is hit, as far as such a light thing
        // can take it, the rest into all.
        let near = self.bodies_mut().min_by(|a, b| {
            let far = |b: &Body| (b.pos.distance(at) - b.radius).max(0.0);
            far(a).total_cmp(&far(b))
        });
        let mut rest = j;
        if let Some(b) = near {
            let own = (j * 0.5).clamp_length_max(b.mass() * 12.0);
            let p = at.clamp(b.pos - DVec3::splat(b.radius), b.pos + DVec3::splat(b.radius));
            b.impulse_at(own, p);
            rest -= own;
        }
        self.bodies_mut().for_each(|b| b.vel += rest / mass);
    }

    fn moved(&mut self, by: DVec3) {
        for b in self.bodies_mut() {
            b.pos += by;
            b.touches.clear();
            b.wake();
        }
    }

    fn measure(&mut self) {
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for b in self.bodies() {
            for p in &b.points {
                let p = b.pos + b.rot * *p;
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        self.bounds = (lo.x <= hi.x).then(|| Aabb::new(lo, hi));
    }

    /// How its parts are turned for a figure drawn at `pos`, facing `yaw`.
    fn drawn(&self, pos: DVec3, yaw: f64) -> Vec<Limb> {
        let mut world: Vec<(DVec3, DQuat)> = Vec::with_capacity(self.parts.len());
        let mut out = Vec::new();
        for p in &self.parts {
            let Some(b) = self.limbs.get(p.limb).and_then(|b| b.as_deref()) else {
                break;
            };
            let (at, turn) = (b.pos + b.rot * p.at, b.rot * p.turn);
            let (from, own) = p.parent.map_or((pos, exact::facing(yaw)), |i| world[i]);
            world.push((at, turn));
            if p.told {
                let back = own.inverse();
                out.push(Limb {
                    part: p.part.clone(),
                    turn: (back * turn).normalize().to_array(),
                    shift: (back * (at - from) / self.scale - p.pivot).to_array(),
                    roll: 0.0,
                });
            }
        }
        out
    }
}

impl Sim {
    /// Make a figure limp. The `joints` hold its limbs together, named by
    /// [`limb_id`].
    pub fn go_limp(&mut self, id: EntityId, limp: Limp, joints: Vec<Joint>) -> Result<(), String> {
        if self.entities.values().filter(|e| e.limp.is_some()).count() >= MAX_LIMP {
            return Err(format!(
                "at most {MAX_LIMP} figures may be limp at once; let some get up or remove them"
            ));
        }
        if id.0 >= LIMB >> BITS {
            return Err("this game made too many entities for limp ones".into());
        }
        let e = self.entities.get_mut(&id).ok_or_else(|| format!("there is no entity {}", id.0))?;
        if e.body.is_some() {
            return Err(format!(
                "entity {} has a physics body in one piece; take it away first with game.set_body({}, false)",
                id.0, id.0
            ));
        }
        e.walk = None;
        e.limp = Some(Box::new(limp));
        if let Some(s) = e.seat.take().filter(|s| s.drives)
            && let Some(v) = self
                .entities
                .get_mut(&s.on)
                .and_then(|o| o.body.as_mut())
                .and_then(|b| b.vehicle.as_mut())
        {
            v.controls = None;
        }
        for j in joints {
            self.joints.insert(self.next_joint, j);
            self.next_joint += 1;
        }
        self.show_limp();
        Ok(())
    }

    /// Let a limp figure get up: it stands where its trunk lies, or stays
    /// limp when there is no room. True if it stands.
    pub fn get_up(&mut self, w: &mut dyn VoxelWorld, id: EntityId) -> bool {
        let Some(e) = self.entities.get(&id) else { return false };
        let Some(trunk) = e.limp.as_ref().and_then(|l| l.trunk()) else {
            return false;
        };
        let p = own_params(e, &self.params).unwrap_or_else(|| self.params.clone());
        let (low, middle, vel) = (e.pos[1], trunk.pos, trunk.vel);
        let free = |w: &mut dyn VoxelWorld, at: DVec3| !overlaps_solid(w, &Aabb::standing(at, p.half_width, p.height));
        let step = p.half_width;
        let mut found = None;
        'look: for k in 0..12 {
            for (x, z) in [
                (0.0, 0.0),
                (1.0, 0.0),
                (-1.0, 0.0),
                (0.0, 1.0),
                (0.0, -1.0),
                (2.0, 0.0),
                (-2.0, 0.0),
                (0.0, 2.0),
                (0.0, -2.0),
            ] {
                let at = DVec3::new(middle.x + x * step, low + 0.01 + k as f64 * 0.1, middle.z + z * step);
                if free(w, at) {
                    found = Some(at);
                    break 'look;
                }
            }
        }
        let Some(at) = found else { return false };
        // Down onto its feet.
        let box_ = Aabb::standing(at, p.half_width, p.height);
        let at = at + (move_box(w, &box_, DVec3::NEG_Y * 0.4).0.min - box_.min).with_x(0.0).with_z(0.0);
        // On its belly it gets up the way its head lies, on its back the
        // way its feet do.
        let (head, face) = (trunk.rot * DVec3::Y, trunk.rot * DVec3::X);
        let lies = head.y.abs() < 0.8;
        let way = if !lies {
            face
        } else if face.y < 0.0 {
            head
        } else {
            -head
        };
        let tick = self.tick;
        let Some(e) = self.entities.get_mut(&id) else { return false };
        let Some(l) = e.limp.take() else { return false };
        if e.player.is_none() {
            e.yaw = exact::atan2(way.z, way.x).to_degrees();
        }
        e.pos = at.to_array();
        if let Some(c) = &mut e.character {
            *c = CharacterState::at(at);
            c.vel = vel.with_y(0.0).to_array();
        }
        let limbs = l.drawn(at, e.yaw);
        let d = e.drawn.get_or_insert_default();
        d.limbs = limbs;
        d.limp = Some(Limpness {
            up: Some([tick as f64 * DT, l.rise]),
        });
        true
    }

    /// Those whose time has come get up.
    pub(crate) fn rise(&mut self, w: &mut dyn VoxelWorld, events: &mut Vec<SimEvent>) {
        let tick = self.tick;
        let due: Vec<EntityId> = self
            .entities
            .values()
            .filter(|e| {
                e.limp.as_ref().is_some_and(|l| {
                    let calm = l.velocity().length() < 0.4;
                    l.until
                        .is_some_and(|t| tick >= t && (calm || tick >= t + 60) && (tick - t).is_multiple_of(5))
                })
            })
            .map(|e| e.id)
            .collect();
        for id in due {
            if self.get_up(w, id) {
                events.push(SimEvent::GotUp { entity: id });
            }
        }
    }

    /// Takes the limbs out for the solver.
    pub(crate) fn take_limbs(&mut self, bodies: &mut Vec<(EntityId, Box<Body>)>, slow: &mut BTreeMap<EntityId, f64>) {
        for e in self.entities.values_mut() {
            let Some(l) = &mut e.limp else { continue };
            for (n, b) in l.limbs.iter_mut().enumerate() {
                if let Some(b) = b.take() {
                    let id = limb_id(e.id, n);
                    if let Some(s) = e.slow {
                        slow.insert(id, s);
                    }
                    bodies.push((id, b));
                }
            }
        }
    }

    /// Places limp figures where their limbs are.
    pub(crate) fn show_limp(&mut self) {
        let now = self.tick as f64 * DT;
        for e in self.entities.values_mut() {
            let Some(l) = &mut e.limp else {
                // It has got up.
                if let Some(d) = &mut e.drawn
                    && let Some(Limpness { up: Some([from, takes]) }) = d.limp
                    && now > from + takes
                {
                    d.limp = None;
                    d.limbs.clear();
                }
                continue;
            };
            l.measure();
            let (Some(trunk), Some(all)) = (l.trunk(), l.bounds) else {
                continue;
            };
            let pos = trunk.pos.with_y(all.min.y);
            let vel = trunk.vel;
            e.pos = pos.to_array();
            if let Some(c) = &mut e.character {
                *c = CharacterState::at(pos);
                (c.vel, c.on_ground) = (vel.to_array(), true);
            }
            let limbs = l.drawn(pos, e.yaw);
            let d = e.drawn.get_or_insert_default();
            d.limbs = limbs;
            d.limp = Some(Limpness { up: None });
        }
    }

    /// Put a limp figure somewhere else as it lies.
    pub fn move_limp(&mut self, id: EntityId, to: DVec3) -> bool {
        let Some(e) = self.entities.get_mut(&id) else { return false };
        let at = e.pos();
        let Some(l) = &mut e.limp else { return false };
        l.moved(to - at);
        l.bodies_mut().for_each(|b| (b.vel, b.ang) = (DVec3::ZERO, DVec3::ZERO));
        self.show_limp();
        true
    }
}

/// The box a limp figure is hit in.
pub(crate) fn limp_box(e: &Entity) -> Option<Aabb> {
    e.limp.as_ref()?.bounds
}
