//! The simulation: entities and players, stepped at a fixed rate.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DT;
use crate::body::Body;
use crate::collide::{Aabb, VoxelWorld, overlaps_solid};

/// Bodies that fall below this height are removed, metres.
pub const FALL_OUT_Y: f64 = -500.0;

/// The world plus bodies, as characters see it.
struct WithBodies<'a, 'w> {
    w: &'w mut dyn VoxelWorld,
    bodies: &'a [(EntityId, Box<Body>)],
}

impl VoxelWorld for WithBodies<'_, '_> {
    fn voxel_size(&self) -> f64 {
        self.w.voxel_size()
    }

    fn solid(&mut self, v: glam::IVec3) -> bool {
        if self.w.solid(v) {
            return true;
        }
        if self.bodies.is_empty() {
            return false;
        }
        let c = (v.as_dvec3() + DVec3::splat(0.5)) * self.w.voxel_size();
        self.bodies.iter().any(|b| b.1.contains(c))
    }
}
use crate::controller::{self, CharacterParams, CharacterState, Input};
use crate::entity::{Entity, EntityId, LevelEntity, PLAYER_RIG, RUNTIME_IDS, kinds};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PlayerId(pub u32);

/// Inputs kept waiting per player. A client that falls further behind
/// loses its oldest inputs rather than lagging forever.
pub const MAX_QUEUED_INPUTS: usize = 8;

#[derive(Clone, Debug)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub entity: EntityId,
    queue: VecDeque<Input>,
    last: Input,
    /// The newest input applied (what the client is told it can forget).
    pub acked: u32,
    inside: BTreeSet<EntityId>,
}

/// Something that happened during a tick, for scripts and tools.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SimEvent {
    PlayerJoined {
        player: PlayerId,
        entity: EntityId,
        name: String,
    },
    PlayerLeft {
        player: PlayerId,
        entity: EntityId,
        name: String,
    },
    TriggerEnter {
        trigger: EntityId,
        trigger_name: String,
        entity: EntityId,
    },
    TriggerLeave {
        trigger: EntityId,
        trigger_name: String,
        entity: EntityId,
    },
    /// A piece of the world broke off and became a falling body.
    BrokeOff {
        entity: EntityId,
        voxels: usize,
    },
    /// A body fell out of the world and was removed.
    FellOut {
        entity: EntityId,
    },
    /// A body hit something hard (its speed changed by `speed` m/s).
    Impact {
        entity: EntityId,
        speed: f64,
    },
}

/// Speed change (m/s) that counts as a body hitting something.
pub const IMPACT_SPEED: f64 = 3.0;

pub struct Sim {
    pub tick: u64,
    pub entities: BTreeMap<EntityId, Entity>,
    pub players: BTreeMap<PlayerId, Player>,
    pub params: CharacterParams,
    next_entity: u32,
    next_player: u32,
    spawn_turn: usize,
    default_spawn: DVec3,
}

impl Sim {
    /// A simulation of a level: its entities, and where players appear if
    /// it has no spawn points.
    pub fn new(level: &[LevelEntity], default_spawn: DVec3) -> Self {
        let entities = level
            .iter()
            .filter(|e| e.id < RUNTIME_IDS)
            .map(|e| (EntityId(e.id), Entity::from_level(e)))
            .collect();
        Self {
            tick: 0,
            entities,
            players: BTreeMap::new(),
            params: CharacterParams::default(),
            next_entity: RUNTIME_IDS,
            next_player: 1,
            spawn_turn: 0,
            default_spawn,
        }
    }

    /// Add an entity made while the game runs; returns its new id.
    pub fn spawn(&mut self, mut e: Entity) -> EntityId {
        let id = EntityId(self.next_entity);
        self.next_entity += 1;
        e.id = id;
        self.entities.insert(id, e);
        id
    }

    pub fn remove(&mut self, id: EntityId) -> Option<Entity> {
        for p in self.players.values_mut() {
            p.inside.remove(&id);
        }
        self.entities.remove(&id)
    }

    /// Spawn points in id order.
    fn spawns(&self) -> Vec<(DVec3, f64)> {
        self.entities
            .values()
            .filter(|e| e.kind == kinds::SPAWN)
            .map(|e| (e.pos(), e.yaw))
            .collect()
    }

    /// A free spot at or above `p` for a character to stand in.
    fn free_spot(&self, w: &mut dyn VoxelWorld, p: DVec3) -> DVec3 {
        let vs = w.voxel_size();
        let mut at = p;
        for _ in 0..(64.0 / vs) as i32 {
            let b = Aabb::standing(at, self.params.half_width, self.params.height);
            if !overlaps_solid(w, &b) {
                return at;
            }
            at.y += vs;
        }
        p
    }

    /// A player joins: their character appears at the next spawn point.
    pub fn join(&mut self, name: &str, w: &mut dyn VoxelWorld) -> (PlayerId, EntityId, Vec<SimEvent>) {
        let spawns = self.spawns();
        let (at, yaw) = if spawns.is_empty() {
            (self.default_spawn, 0.0)
        } else {
            let s = spawns[self.spawn_turn % spawns.len()];
            self.spawn_turn += 1;
            s
        };
        let at = self.free_spot(w, at);
        let pid = PlayerId(self.next_player);
        self.next_player += 1;
        let eid = self.spawn(Entity {
            id: EntityId(0),
            kind: kinds::PLAYER.into(),
            name: name.into(),
            pos: at.to_array(),
            yaw,
            pitch: 0.0,
            model: None,
            size: Some([self.params.half_width * 2.0, self.params.height, self.params.half_width * 2.0]),
            character: Some(CharacterState::at(at)),
            player: Some(pid),
            script: None,
            props: BTreeMap::new(),
            rot: None,
            rig: Some(PLAYER_RIG.into()),
            anim: None,
            body: None,
        });
        self.players.insert(
            pid,
            Player {
                id: pid,
                name: name.into(),
                entity: eid,
                queue: VecDeque::new(),
                last: Input::default(),
                acked: 0,
                inside: BTreeSet::new(),
            },
        );
        let ev = SimEvent::PlayerJoined {
            player: pid,
            entity: eid,
            name: name.into(),
        };
        (pid, eid, vec![ev])
    }

    pub fn leave(&mut self, pid: PlayerId) -> Vec<SimEvent> {
        let Some(p) = self.players.remove(&pid) else {
            return Vec::new();
        };
        self.remove(p.entity);
        vec![SimEvent::PlayerLeft {
            player: pid,
            entity: p.entity,
            name: p.name,
        }]
    }

    /// Queue a player's input for the coming ticks. Old or repeated
    /// sequence numbers are ignored.
    pub fn push_input(&mut self, pid: PlayerId, input: Input) {
        let Some(p) = self.players.get_mut(&pid) else {
            return;
        };
        let newest = p.queue.back().map_or(p.acked, |i| i.seq);
        if input.seq <= newest {
            return;
        }
        p.queue.push_back(input);
        while p.queue.len() > MAX_QUEUED_INPUTS {
            p.queue.pop_front();
        }
    }

    /// The input a player's character uses this tick: the next queued one,
    /// or the last one again (without a new jump) if none arrived.
    fn next_input(p: &mut Player) -> Input {
        match p.queue.pop_front() {
            Some(i) => {
                p.acked = i.seq;
                p.last = i;
                i
            }
            None => {
                let mut i = p.last;
                i.buttons &= !Input::JUMP;
                i
            }
        }
    }

    /// One fixed step.
    pub fn step(&mut self, w: &mut dyn VoxelWorld) -> Vec<SimEvent> {
        self.tick += 1;
        let mut events = Vec::new();
        let triggers: Vec<(EntityId, String, Aabb)> = self
            .entities
            .values()
            .filter(|e| e.kind == kinds::TRIGGER)
            .filter_map(|e| Some((e.id, e.name.clone(), e.zone()?)))
            .collect();
        // Bodies are taken out while characters move (they collide with
        // them) and while they step themselves.
        let mut bodies: Vec<(EntityId, Box<Body>)> = self.entities.values_mut().filter_map(|e| Some((e.id, e.body.take()?))).collect();
        let mut bw = WithBodies { w, bodies: &bodies };
        for p in self.players.values_mut() {
            let input = Self::next_input(p);
            let Some(e) = self.entities.get_mut(&p.entity) else {
                continue;
            };
            let Some(c) = e.character else {
                continue;
            };
            let c = controller::step(&mut bw, &self.params, &c, &input);
            e.character = Some(c);
            e.pos = c.pos;
            e.yaw = input.yaw_deg();
            e.pitch = input.pitch_deg();
            let body = c.aabb(&self.params);
            for (tid, tname, zone) in &triggers {
                let now = zone.overlaps(&body);
                let was = p.inside.contains(tid);
                if now && !was {
                    p.inside.insert(*tid);
                    events.push(SimEvent::TriggerEnter {
                        trigger: *tid,
                        trigger_name: tname.clone(),
                        entity: p.entity,
                    });
                } else if !now && was {
                    p.inside.remove(tid);
                    events.push(SimEvent::TriggerLeave {
                        trigger: *tid,
                        trigger_name: tname.clone(),
                        entity: p.entity,
                    });
                }
            }
        }
        let w = bw.w;
        // Awake bodies wake the sleeping ones they touch.
        for i in 0..bodies.len() {
            if bodies[i].1.sleeping {
                continue;
            }
            let (p, r) = (bodies[i].1.pos, bodies[i].1.radius);
            for (_, o) in bodies.iter_mut() {
                if o.sleeping && (o.pos - p).length() < o.radius + r + 0.1 {
                    o.wake();
                }
            }
        }
        for i in 0..bodies.len() {
            let (before, rest) = bodies.split_at_mut(i);
            let (cur, after) = rest.split_first_mut().unwrap();
            let me = &mut cur.1;
            if me.sleeping {
                continue;
            }
            let others: Vec<&Body> = before
                .iter()
                .chain(after.iter())
                .map(|b| &*b.1)
                .filter(|o| (o.pos - me.pos).length() < o.radius + me.radius + 0.1)
                .collect();
            let v0 = me.vel;
            me.step(w, &others, DT);
            let dv = (me.vel - v0).length();
            if dv > IMPACT_SPEED && v0.length() > IMPACT_SPEED {
                events.push(SimEvent::Impact { entity: cur.0, speed: dv });
            }
        }
        for (id, b) in bodies {
            if b.pos.y < FALL_OUT_Y {
                self.remove(id);
                events.push(SimEvent::FellOut { entity: id });
                continue;
            }
            if let Some(e) = self.entities.get_mut(&id) {
                e.pos = b.pos.to_array();
                e.rot = Some(b.rot.to_array());
                e.body = Some(b);
            }
        }
        events
    }

    /// Wake bodies near a changed box (their support may be gone).
    pub fn wake_bodies(&mut self, min: DVec3, max: DVec3) {
        for e in self.entities.values_mut() {
            if let Some(b) = e.body.as_mut() {
                let c = b.pos.clamp(min, max);
                if (c - b.pos).length() < b.radius + 0.5 {
                    b.wake();
                }
            }
        }
    }

    /// Bodies in the game.
    pub fn body_count(&self) -> usize {
        self.entities.values().filter(|e| e.body.is_some()).count()
    }

    pub fn player(&self, pid: PlayerId) -> Option<&Player> {
        self.players.get(&pid)
    }

    /// A player's character state and the newest input it includes.
    pub fn player_state(&self, pid: PlayerId) -> Option<(u32, CharacterState)> {
        let p = self.players.get(&pid)?;
        Some((p.acked, self.entities.get(&p.entity)?.character?))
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

    fn level() -> Vec<LevelEntity> {
        let e = |id: u32, kind: &str, name: &str, pos: [f64; 3], size: Option<[f64; 3]>| LevelEntity {
            id,
            kind: kind.into(),
            name: name.into(),
            pos,
            yaw: 0.0,
            model: None,
            size,
            script: None,
            rig: None,
            props: BTreeMap::new(),
        };
        vec![
            e(1, "spawn", "", [0.0, 0.0, 0.0], None),
            e(2, "spawn", "", [10.0, 0.0, 0.0], None),
            e(3, "trigger", "goal", [3.0, 0.0, 0.0], Some([1.0, 2.0, 4.0])),
        ]
    }

    #[test]
    fn players_spawn_in_turn_and_walk_into_a_trigger() {
        let mut w = flat();
        let mut sim = Sim::new(&level(), DVec3::ZERO);
        let (a, ea, ev) = sim.join("ana", &mut w);
        assert!(matches!(ev[0], SimEvent::PlayerJoined { .. }));
        let (_b, eb, _) = sim.join("ben", &mut w);
        assert_eq!(sim.entities[&ea].pos[0], 0.0);
        assert_eq!(sim.entities[&eb].pos[0], 10.0);
        assert!(ea.0 >= RUNTIME_IDS);

        let mut events = Vec::new();
        for i in 1..=60 {
            sim.push_input(a, Input::new(i, [1.0, 0.0], 0.0, 0.0, false, false));
            events.extend(sim.step(&mut w));
        }
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SimEvent::TriggerEnter { trigger_name, .. } if trigger_name == "goal"))
        );
        assert!(events.iter().any(|e| matches!(e, SimEvent::TriggerLeave { .. })));
        let (acked, st) = sim.player_state(a).unwrap();
        assert_eq!(acked, 60);
        assert!(st.pos[0] > 6.0);
        // Old inputs are ignored; a missing input repeats the last one.
        sim.push_input(a, Input::new(3, [-1.0, 0.0], 0.0, 0.0, false, false));
        let x = sim.player_state(a).unwrap().1.pos[0];
        sim.step(&mut w);
        assert!(sim.player_state(a).unwrap().1.pos[0] > x);

        let left = sim.leave(a);
        assert!(matches!(left[0], SimEvent::PlayerLeft { .. }));
        assert!(!sim.entities.contains_key(&ea));
    }

    #[test]
    fn spawning_inside_a_wall_moves_up() {
        let mut w = flat();
        for x in -8..8 {
            for z in -8..8 {
                for y in 0..16 {
                    w.solid.insert(glam::IVec3::new(x, y, z));
                }
            }
        }
        let mut sim = Sim::new(&[], DVec3::ZERO);
        let (_, e, _) = sim.join("ana", &mut w);
        assert!((sim.entities[&e].pos[1] - 1.0).abs() < 1e-9);
    }
}
