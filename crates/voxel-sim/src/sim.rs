//! The simulation: entities and players, stepped at a fixed rate.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DT;
use crate::body::Body;
use crate::collide::{Aabb, VoxelWorld, overlaps_solid};
use crate::limp::limb_of;
use crate::nav::{self, NavParams, NavPath, Walk, WalkNews};

/// Bodies that fall below this height are removed, metres.
pub const FALL_OUT_Y: f64 = -500.0;

/// The world plus bodies, as characters see it.
struct WithBodies<'a, 'w> {
    w: &'w mut dyn VoxelWorld,
    bodies: &'a [(EntityId, Box<Body>)],
    /// Boxes of "platform" entities: solid for characters.
    boxes: &'a [Aabb],
}

impl VoxelWorld for WithBodies<'_, '_> {
    fn voxel_size(&self) -> f64 {
        self.w.voxel_size()
    }

    fn solid(&mut self, v: glam::IVec3) -> bool {
        if self.w.solid(v) {
            return true;
        }
        if self.bodies.is_empty() && self.boxes.is_empty() {
            return false;
        }
        let c = (v.as_dvec3() + DVec3::splat(0.5)) * self.w.voxel_size();
        self.boxes.iter().any(|b| b.contains(c)) || self.bodies.iter().any(|b| b.1.contains(c))
    }

    fn liquid(&mut self, v: glam::IVec3) -> bool {
        self.w.liquid(v)
    }

    fn see_through(&mut self, v: glam::IVec3) -> bool {
        self.w.see_through(v)
    }

    fn any_solid(&mut self, lo: glam::IVec3, hi: glam::IVec3) -> bool {
        if self.w.any_solid(lo, hi) {
            return true;
        }
        if (self.bodies.is_empty() && self.boxes.is_empty()) || lo.cmpge(hi).any() {
            return false;
        }
        // Only platforms and bodies that reach the box of voxel centres
        // (with a little room for rounding) can hold one of them; with a
        // hundred bodies in a level that is nearly always none.
        let vs = self.w.voxel_size();
        let pad = 1e-6;
        let a = (lo.as_dvec3() + DVec3::splat(0.5)) * vs - DVec3::splat(pad);
        let b = (hi.as_dvec3() - DVec3::splat(0.5)) * vs + DVec3::splat(pad);
        let boxes: Vec<&Aabb> = self.boxes.iter().filter(|x| x.min.cmple(b).all() && x.max.cmpge(a).all()).collect();
        let bodies: Vec<&Body> = self
            .bodies
            .iter()
            .map(|x| &*x.1)
            .filter(|x| {
                let reach = x.radius + x.voxel_size + pad;
                (x.pos.clamp(a, b) - x.pos).length_squared() <= reach * reach
            })
            .collect();
        if boxes.is_empty() && bodies.is_empty() {
            return false;
        }
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    let c = (glam::IVec3::new(x, y, z).as_dvec3() + DVec3::splat(0.5)) * vs;
                    if boxes.iter().any(|b| b.contains(c)) || bodies.iter().any(|b| b.contains(c)) {
                        return true;
                    }
                }
            }
        }
        false
    }
}
use crate::controller::{self, CharacterParams, CharacterState, Input};
use crate::entity::{Entity, EntityId, LevelEntity, PLAYER_RIG, RUNTIME_IDS, kinds};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PlayerId(pub u32);

/// Inputs kept waiting per player. A client that falls further behind
/// loses its oldest inputs rather than lagging forever.
pub const MAX_QUEUED_INPUTS: usize = 8;

/// Ticks a player's input may come late: each tick run meanwhile, on
/// their last input, stands in for the next input (it is acknowledged), so
/// that one is not taken again when it comes, and the player's own
/// prediction, a step per input, stays right.
pub const MAX_LATE_INPUTS: u32 = 6;

#[derive(Clone, Debug)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub entity: EntityId,
    queue: VecDeque<Input>,
    pub(crate) last: Input,
    /// The newest input applied (what the client is told it can forget).
    pub acked: u32,
    inside: BTreeSet<EntityId>,
    /// The newest input that really came (`acked` also counts ticks that
    /// stood in for late ones).
    got: u32,
    /// Ticks in a row that stood in for an input.
    gap: u32,
    /// A jump among the inputs that came after a tick stood in for them.
    late_jump: bool,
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
    /// A blow broke an object: `pieces` came off, and with `gone` nothing
    /// of it is left standing.
    Broken {
        entity: EntityId,
        name: String,
        pos: [f64; 3],
        by: Option<EntityId>,
        pieces: usize,
        gone: bool,
    },
    /// A building gives way (`game.collapse`), or with `down` lies on the
    /// ground.
    Collapse {
        entity: EntityId,
        name: String,
        /// Its box, metres.
        min: [f64; 3],
        max: [f64; 3],
        by: Option<EntityId>,
        down: bool,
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
    /// A joint was pulled apart (its `strength`) and is gone.
    JointBroke {
        joint: u32,
        name: String,
        a: EntityId,
        b: Option<EntityId>,
        pos: [f64; 3],
    },
    /// A limp figure stands again.
    GotUp {
        entity: EntityId,
    },
    /// A moving body ran into a character, `speed` m/s faster than it.
    RunInto {
        entity: EntityId,
        by: EntityId,
        speed: f64,
    },
    /// A walking character reached where it was sent (or, following,
    /// came close enough).
    Arrived {
        entity: EntityId,
    },
    /// A walking character could not get further and stopped.
    Stuck {
        entity: EntityId,
    },
    /// No way leads all the way to where a character was sent: it walks
    /// to the nearest place it can reach (or stays, if asked to go only
    /// all the way).
    NoWay {
        entity: EntityId,
    },
    /// A game script marked a milestone with `game.track` (telemetry,
    /// tests): `entity` is the player it is about, if any.
    Track {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entity: Option<EntityId>,
        name: String,
        value: f64,
    },
    /// A player typed a chat line (also shown to everyone).
    Chat {
        entity: EntityId,
        text: String,
    },
    /// A player clicked a button of the screen they are shown.
    UiClick {
        entity: EntityId,
        screen: String,
        element: String,
        /// "left" or "right" mouse button.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        button: String,
        /// Shift was down.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shift: bool,
    },
    /// A player finished typing into an input of their screen.
    UiInput {
        entity: EntityId,
        screen: String,
        element: String,
        text: String,
    },
    /// A player picked an answer in a conversation.
    DialogueChoice {
        entity: EntityId,
        dialogue: String,
        /// The node the answer belongs to.
        node: String,
        /// Which of the node's choices, counted from 1 as written in the
        /// dialogue; 0: the "Continue" of a node without choices.
        choice: u32,
    },
    /// A player's conversation ended.
    DialogueEnd {
        entity: EntityId,
        dialogue: String,
    },
    /// A player pressed an action button (attack, use, interact).
    Action {
        entity: EntityId,
        which: crate::hit::ActionKind,
        /// Where they aim: a direction of length 1.
        aim: [f64; 3],
        /// Where the aim starts when it is not the character's eyes: the
        /// camera, for a click through a free mouse pointer.
        from: Option<[f64; 3]>,
    },
    /// A player's free mouse pointer moved, was pressed, dragged or let
    /// go (games that ask, `game.set_pointer{events = true}`).
    Pointer {
        entity: EntityId,
        pointer: Box<crate::hit::Pointer>,
    },
    /// A player pressed or let go of a control the game made.
    Control {
        entity: EntityId,
        name: String,
        down: bool,
    },
    /// A player took up a controller ("xbox", "playstation", "switch"), or
    /// went back to the keyboard and mouse ("keys").
    Device {
        entity: EntityId,
        device: String,
    },
    /// Going to another game did not work (`game.join`, the "Play together"
    /// screen): `trouble` is the kind ([`voxel_net::host::join_trouble`]),
    /// `reason` the words.
    JoinFailed {
        entity: EntityId,
        address: String,
        trouble: String,
        reason: String,
    },
    /// A projectile hit the voxels or an entity (or, for explosive ones,
    /// ran out of time) and is gone.
    ProjectileHit {
        projectile: EntityId,
        /// Who shot it.
        owner: Option<EntityId>,
        /// The entity it hit; None: the voxels.
        target: Option<EntityId>,
        pos: [f64; 3],
        /// Pointing away from the surface it hit.
        normal: [f64; 3],
        damage: f64,
        /// Radius of the hole it leaves, metres (0: none).
        explode: f64,
        effect: String,
        sound: String,
    },
    /// A character or physics body went into liquid (at least a quarter
    /// of it is under).
    EnterWater {
        entity: EntityId,
    },
    /// It came out again.
    LeaveWater {
        entity: EntityId,
    },
}

/// At least this share of a character or body in liquid counts as "in
/// water" for events and scripts (about knee deep for a person).
pub const IN_WATER: f64 = 0.25;

/// Speed change (m/s) that counts as a body hitting something.
pub const IMPACT_SPEED: f64 = 3.0;

pub struct Sim {
    pub tick: u64,
    pub entities: BTreeMap<EntityId, Entity>,
    pub players: BTreeMap<PlayerId, Player>,
    pub params: CharacterParams,
    /// How walking characters find their way.
    pub nav: NavParams,
    next_entity: u32,
    next_player: u32,
    spawn_turn: usize,
    default_spawn: DVec3,
    /// Where each platform's box was last tick, to carry what stands on it.
    pub(crate) platform_prev: BTreeMap<EntityId, Aabb>,
    /// Characters and bodies that were in liquid after the last tick.
    wet: BTreeSet<EntityId>,
    /// Characters with their eyes under it.
    under: BTreeSet<EntityId>,
    /// Characters deep enough in it to swim.
    swim: BTreeSet<EntityId>,
    /// Path searches going on over several ticks (`walk_to_later`).
    searches: BTreeMap<EntityId, Pending>,
    /// Events for the next tick's list (from calls between ticks).
    later_events: Vec<SimEvent>,
    /// Squares all background searches together may look at in one tick.
    pub nav_budget: usize,
    /// Slow motion for everything, a place or chosen entities
    /// (`game.time_scale`).
    pub slows: crate::time::Slows,
    /// What holds bodies together, by number.
    pub joints: BTreeMap<u32, crate::joint::Joint>,
    pub(crate) next_joint: u32,
    /// How bodies move (`game.set_physics`).
    pub physics: crate::solver::Physics,
    /// Boxes path searches treat apart, by name (`game.nav_area`).
    pub nav_areas: BTreeMap<String, NamedArea>,
    /// Which of them each walker heeds; one not listed heeds them all.
    pub area_picks: BTreeMap<EntityId, AreaPick>,
}

/// A [`nav::NavArea`] with the tag scripts choose areas by.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedArea {
    pub area: nav::NavArea,
    pub tag: String,
}

/// Which areas a walker heeds, by name or tag: only some, or all but some.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AreaPick {
    pub only: Option<Vec<String>>,
    pub ignore: Vec<String>,
}

impl AreaPick {
    fn heeds(&self, name: &str, a: &NamedArea) -> bool {
        let named = |l: &[String]| l.iter().any(|x| x == name || x == &a.tag);
        self.only.as_deref().is_none_or(named) && !named(&self.ignore)
    }
}

/// Most areas a game may name.
pub const MAX_NAV_AREAS: usize = 4096;

/// A walk waiting for its path search to finish.
struct Pending {
    search: Box<nav::Search>,
    to: DVec3,
    run: bool,
    follow: Option<(EntityId, f64)>,
    /// Walk only if the way goes all the way.
    whole: bool,
}

/// Squares background path searches may look at per tick, by default.
pub const NAV_BUDGET: usize = 2000;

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
            nav: NavParams::default(),
            next_entity: RUNTIME_IDS,
            next_player: 1,
            spawn_turn: 0,
            default_spawn,
            platform_prev: BTreeMap::new(),
            wet: BTreeSet::new(),
            under: BTreeSet::new(),
            swim: BTreeSet::new(),
            searches: BTreeMap::new(),
            later_events: Vec::new(),
            nav_budget: NAV_BUDGET,
            nav_areas: BTreeMap::new(),
            area_picks: BTreeMap::new(),
            slows: Default::default(),
            joints: BTreeMap::new(),
            next_joint: 1,
            physics: Default::default(),
        }
    }

    /// How `id` searches for paths: the game's settings with its own
    /// body size, step and jump.
    pub fn nav_of(&self, id: EntityId) -> NavParams {
        self.nav.with_body(&self.params_of(id))
    }

    /// The areas walker `id` heeds (all, unless a pick says otherwise).
    pub fn areas_of(&self, id: EntityId) -> Vec<nav::NavArea> {
        let none = AreaPick::default();
        self.areas_for(self.area_picks.get(&id).unwrap_or(&none))
    }

    /// The areas a pick heeds.
    pub fn areas_for(&self, pick: &AreaPick) -> Vec<nav::NavArea> {
        self.nav_areas
            .iter()
            .filter(|(n, a)| pick.heeds(n, a))
            .map(|(_, a)| a.area)
            .collect()
    }

    /// True while a background path search for `id` is going on.
    pub fn searching(&self, id: EntityId) -> bool {
        self.searches.contains_key(&id)
    }

    /// True if the character or physics body was in liquid (at least
    /// [`IN_WATER`] of it) after the last tick.
    pub fn in_water(&self, id: EntityId) -> bool {
        self.wet.contains(&id)
    }

    /// Are a character's eyes under water (or another liquid) after the
    /// last tick?
    pub fn under_water(&self, id: EntityId) -> bool {
        self.under.contains(&id)
    }

    /// Is a character deep enough in water (or another liquid) to swim,
    /// after the last tick?
    pub fn swims(&self, id: EntityId) -> bool {
        self.swim.contains(&id)
    }

    /// Tell who went into or out of liquid this tick.
    fn water_events(&mut self, w: &mut dyn VoxelWorld, events: &mut Vec<SimEvent>) {
        let mut now = BTreeSet::new();
        self.under.clear();
        self.swim.clear();
        for e in self.entities.values() {
            let wet = match (&e.character, &e.body) {
                (Some(c), _) => {
                    let own = own_params(e, &self.params);
                    let p = own.as_ref().unwrap_or(&self.params);
                    let wet = controller::submerged(w, p, c.pos());
                    if wet >= controller::SWIM_DEPTH {
                        self.swim.insert(e.id);
                    }
                    if controller::head_under(p, wet) {
                        self.under.insert(e.id);
                    }
                    wet
                }
                (None, Some(b)) => b.wet,
                _ => continue,
            };
            if wet >= IN_WATER {
                now.insert(e.id);
            }
        }
        for id in now.difference(&self.wet) {
            events.push(SimEvent::EnterWater { entity: *id });
        }
        for id in self.wet.difference(&now) {
            if self.entities.contains_key(id) {
                events.push(SimEvent::LeaveWater { entity: *id });
            }
        }
        self.wet = now;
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
        self.slows.forget(id);
        self.area_picks.remove(&id);
        self.entities.remove(&id)
    }

    /// Spawn points in id order.
    fn spawns(&self) -> Vec<(DVec3, f64)> {
        self.entities
            .values()
            .filter(|e| e.kind == kinds::SPAWN)
            .map(|e| (e.pos(), spawn_facing(e)))
            .collect()
    }

    /// A free spot at or above `p` for a character to stand in. A spot
    /// close by at about the same height comes first (a spawn point under
    /// a tree or by a wall moves aside a little); only when there is none
    /// within 3 m does the character go straight up until it is free (on
    /// top of whatever buries the point).
    fn free_spot(&self, w: &mut dyn VoxelWorld, p: DVec3) -> DVec3 {
        let vs = w.voxel_size();
        let free = |w: &mut dyn VoxelWorld, at: DVec3| !overlaps_solid(w, &Aabb::standing(at, self.params.half_width, self.params.height));
        // Up to a knee-high step up, a voxel at a time, as walking would.
        let rises: Vec<f64> = (0..=((0.5 / vs) as i32)).map(|i| i as f64 * vs).collect();
        for ring in 0..=6 {
            let r = ring as f64 * 0.5;
            let n = if ring == 0 { 1 } else { 8 * ring };
            for k in 0..n {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                let base = p + DVec3::new(r * a.cos(), 0.0, r * a.sin());
                for &dy in &rises {
                    let at = base + DVec3::Y * dy;
                    // Stand on something: a spot over a drop is not "near".
                    let floor = Aabb::standing(at - DVec3::Y * 0.6, self.params.half_width, 0.6);
                    if free(w, at) && (ring == 0 || overlaps_solid(w, &floor)) {
                        return at;
                    }
                }
            }
        }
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
            scale: None,
            hover: false,
            character: Some(CharacterState::at(at)),
            player: Some(pid),
            script: None,
            props: BTreeMap::new(),
            rot: None,
            rig: Some(PLAYER_RIG.into()),
            anim: None,
            acting: None,
            drawn: None,
            body: None,
            walk: None,
            projectile: None,
            collapse: None,
            moves: None,
            effects: Vec::new(),
            slow: None,
            hidden_until: None,
            untouchable: false,
            attached: Vec::new(),
            colours: Default::default(),
            seat: None,
            limp: None,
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
                got: 0,
                gap: 0,
                late_jump: false,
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
            // One a tick already stood in for: what it held counts.
            if input.seq > p.got && p.queue.is_empty() {
                p.got = input.seq;
                p.late_jump |= input.buttons & Input::JUMP != 0;
                p.last = Input { seq: p.last.seq, ..input };
            }
            return;
        }
        p.queue.push_back(input);
        while p.queue.len() > MAX_QUEUED_INPUTS {
            p.queue.pop_front();
        }
    }

    /// The newest input of the player who owns `entity` (which buttons
    /// they hold down, where they look).
    pub fn input_of(&self, entity: EntityId) -> Option<Input> {
        self.players.values().find(|p| p.entity == entity).map(|p| p.last)
    }

    /// The input a player's character uses this tick: the next queued one,
    /// or the last one again (without a new jump) if none arrived.
    /// While the game is paused: take the inputs players sent (so they
    /// are answered and none pile up) without moving anyone, and stand
    /// them still for when it goes on.
    pub fn hold_inputs(&mut self) {
        for p in self.players.values_mut() {
            if let Some(i) = p.queue.drain(..).next_back() {
                p.acked = i.seq;
                p.last = i;
            }
            p.got = p.got.max(p.acked);
            p.gap = 0;
            p.last.move_x = 0;
            p.last.move_z = 0;
            p.last.buttons = 0;
        }
    }

    fn next_input(p: &mut Player) -> Input {
        match p.queue.pop_front() {
            Some(mut i) => {
                p.acked = i.seq;
                p.got = i.seq;
                p.last = i;
                p.gap = 0;
                if std::mem::take(&mut p.late_jump) {
                    i.buttons |= Input::JUMP;
                }
                i
            }
            None => {
                let mut i = p.last;
                i.buttons &= !Input::JUMP;
                if std::mem::take(&mut p.late_jump) {
                    i.buttons |= Input::JUMP;
                }
                // Late (not playing at all: not yet, or too long): this
                // tick is the next input's step.
                if p.got > 0 && p.gap < MAX_LATE_INPUTS {
                    p.gap += 1;
                    p.acked += 1;
                }
                i
            }
        }
    }

    /// The boxes of "platform" entities (solid for characters). Characters
    /// standing on a platform that moved since the last tick move with it,
    /// and ones it moved into are pushed along.
    fn carry_platforms(&mut self, vs: f64) -> Vec<Aabb> {
        let now: BTreeMap<EntityId, Aabb> = self
            .entities
            .values()
            .filter(|e| e.kind == kinds::PLATFORM)
            .filter_map(|e| Some((e.id, e.zone()?)))
            .collect();
        if now.is_empty() && self.platform_prev.is_empty() {
            return Vec::new();
        }
        // Moves of 4 m or more in a tick are teleports: nothing is carried.
        let moved: Vec<(Aabb, Aabb, DVec3)> = now
            .iter()
            .filter_map(|(id, b)| {
                let old = self.platform_prev.get(id)?;
                Some((*old, *b, crate::platform::carries(old, b)?))
            })
            .collect();
        if !moved.is_empty() {
            for e in self.entities.values_mut() {
                let Some(c) = e.character.as_mut() else {
                    continue;
                };
                if crate::platform::carry(c, &self.params, vs, &moved) {
                    e.pos = c.pos;
                }
            }
        }
        let boxes = now.values().copied().collect();
        self.platform_prev = now;
        boxes
    }

    /// One fixed step.
    pub fn step(&mut self, w: &mut dyn VoxelWorld) -> Vec<SimEvent> {
        self.tick += 1;
        let mut events = Vec::new();
        let tick = self.tick;
        self.slows.tidy(tick);
        for e in self.entities.values_mut() {
            // How fast time runs for it this tick; its clip goes with it.
            let slow = self.slows.scale_of(e, tick);
            e.slow = (slow != 1.0).then_some(slow);
            if let Some(a) = e.anim.as_mut() {
                a.slow(slow, tick);
            }
            if e.hidden_until.is_some_and(|u| tick >= u) {
                e.hidden_until = None;
                e.untouchable = false;
            }
            if e.anim.as_ref().and_then(|a| a.until).is_some_and(|u| tick >= u) {
                e.set_anim(None, tick);
            }
            if let Some(a) = &mut e.acting {
                a.tidy(tick);
                if a.is_empty() {
                    e.acting = None;
                }
            }
            if let Some(d) = &mut e.drawn {
                d.tidy(tick);
                if d.is_empty() {
                    e.drawn = None;
                }
            }
            if !e.effects.is_empty() {
                e.effects.retain(|m| m.until.is_none_or(|u| tick < u));
            }
        }
        let triggers: Vec<(EntityId, String, Aabb)> = self
            .entities
            .values()
            .filter(|e| e.kind == kinds::TRIGGER)
            .filter_map(|e| Some((e.id, e.name.clone(), e.zone()?)))
            .collect();
        // Bodies are taken out while characters move (they collide with
        // them) and while they step themselves.
        let mut bodies: Vec<(EntityId, Box<Body>)> = self.entities.values_mut().filter_map(|e| Some((e.id, e.body.take()?))).collect();
        let mut body_slow: BTreeMap<EntityId, f64> = bodies
            .iter()
            .filter_map(|(id, _)| Some((*id, self.entities.get(id)?.slow?)))
            .collect();
        let boxes = self.carry_platforms(w.voxel_size());
        let mut bw = WithBodies {
            w,
            bodies: &bodies,
            boxes: &boxes,
        };
        for p in self.players.values_mut() {
            let input = Self::next_input(p);
            let Some(e) = self.entities.get_mut(&p.entity) else {
                continue;
            };
            let Some(c) = e.character else {
                continue;
            };
            expire_motion(e, self.tick);
            let own = own_params(e, &self.params);
            let params = own.as_ref().unwrap_or(&self.params);
            // One that sits goes with its seat.
            let c = if e.seat.is_some() || e.limp.is_some() {
                c
            } else {
                controller::step(&mut bw, params, &c, &input)
            };
            e.character = Some(c);
            e.pos = c.pos;
            if e.seat.is_none() && e.limp.is_none() {
                e.yaw = input.yaw_deg();
            }
            e.pitch = input.pitch_deg();
            let body = c.aabb(params);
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
        events.append(&mut self.later_events);
        self.run_searches(&mut bw);
        self.step_walkers(&mut bw, &mut events);
        let w = bw.w;
        self.meet_people(w, &mut bodies, &mut events);
        self.drive_seated(&mut bodies);
        // People walk through limp ones; other things do not.
        self.take_limbs(&mut bodies, &mut body_slow);
        // Awake bodies wake the sleeping ones they touch.
        for i in 0..bodies.len() {
            if bodies[i].1.sleeping || bodies[i].1.fixed || bodies[i].1.exact {
                continue;
            }
            let (p, r) = (bodies[i].1.pos, bodies[i].1.radius);
            for (_, o) in bodies.iter_mut() {
                if o.sleeping && (o.pos - p).length() < o.radius + r + 0.1 {
                    o.wake();
                }
            }
        }
        let solved = self.solve_joined(w, &mut bodies, &body_slow, &mut events);
        for (i, solved) in solved.into_iter().enumerate() {
            if solved {
                continue;
            }
            let (before, rest) = bodies.split_at_mut(i);
            let (cur, after) = rest.split_first_mut().unwrap();
            let me = &mut cur.1;
            if me.sleeping || me.fixed {
                continue;
            }
            let others: Vec<&Body> = before
                .iter()
                .chain(after.iter())
                .map(|b| &*b.1)
                .filter(|o| (o.pos - me.pos).length() < o.radius + me.radius + 0.1)
                .collect();
            let v0 = me.vel;
            let slow = body_slow.get(&cur.0).copied().unwrap_or(1.0);
            if slow == 0.0 {
                continue;
            }
            me.step_with(w, &others, DT * slow, self.physics.gravity);
            let dv = (me.vel - v0).length();
            if dv > IMPACT_SPEED && v0.length() > IMPACT_SPEED {
                events.push(SimEvent::Impact { entity: cur.0, speed: dv });
            }
        }
        // A limp figure hits the ground once, not limb by limb.
        let mut hit: BTreeMap<EntityId, f64> = BTreeMap::new();
        events.retain(|ev| match ev {
            SimEvent::Impact { entity, speed } => limb_of(*entity).is_none_or(|(of, _)| {
                let most = hit.entry(of).or_default();
                *most = most.max(*speed);
                false
            }),
            _ => true,
        });
        let tick = self.tick;
        hit.retain(|id, speed| {
            let limp = self.entities.get_mut(id).and_then(|e| e.limp.as_mut());
            limp.is_none_or(|l| l.is_news(*speed, tick))
        });
        events.extend(hit.into_iter().map(|(entity, speed)| SimEvent::Impact { entity, speed }));
        for (id, b) in bodies {
            if let Some((of, n)) = limb_of(id) {
                if let Some(l) = self.entities.get_mut(&of).and_then(|e| e.limp.as_mut()) {
                    l.limbs[n] = Some(b);
                }
                continue;
            }
            if b.pos.y < FALL_OUT_Y {
                self.remove(id);
                events.push(SimEvent::FellOut { entity: id });
                continue;
            }
            if let Some(e) = self.entities.get_mut(&id) {
                if !b.fixed {
                    e.pos = b.entity_pos().to_array();
                    e.rot = Some(b.rot.to_array());
                }
                e.body = Some(b);
            }
        }
        self.rise(w, &mut events);
        self.show_bodies();
        self.show_limp();
        self.place_seated();
        self.step_projectiles(w, &mut events);
        self.water_events(w, &mut events);
        events
    }

    /// Send a non-player entity walking to `to` (feet position). It gets
    /// a character body if it has none. Returns the path it took on.
    pub fn walk_to(&mut self, w: &mut dyn VoxelWorld, id: EntityId, to: DVec3, run: bool) -> Result<NavPath, String> {
        self.walk_to_with(w, id, to, run, false)
    }

    /// [`Self::walk_to`]; with `whole`, only a way all the way counts: when
    /// there is none the character stays where it is. A way that does not
    /// reach the goal also gives a [`SimEvent::NoWay`] (next tick).
    pub fn walk_to_with(&mut self, w: &mut dyn VoxelWorld, id: EntityId, to: DVec3, run: bool, whole: bool) -> Result<NavPath, String> {
        let from = self.walker(id)?;
        self.searches.remove(&id);
        let nav = self.nav_of(id);
        let path = nav::find_path_in(w, &nav, &self.areas_of(id), from, to).map_err(|e| e.to_string())?;
        self.start_walk(id, path.clone(), to, run, None, whole, from);
        Ok(path)
    }

    /// Like [`Self::walk_to_with`], but the search goes on over the next
    /// ticks (sharing [`Self::nav_budget`] squares a tick with the others),
    /// so it never makes a tick slow. The character walks once it is
    /// found; until then [`Self::searching`] is true. Errors at once only
    /// when there is nowhere to stand at either end.
    pub fn walk_to_later(
        &mut self,
        w: &mut dyn VoxelWorld,
        id: EntityId,
        to: DVec3,
        run: bool,
        follow: Option<(EntityId, f64)>,
        whole: bool,
    ) -> Result<(), String> {
        let from = self.walker(id)?;
        let nav = self.nav_of(id);
        let search = nav::Search::new(w, &nav, from, to)
            .map_err(|e| e.to_string())?
            .with_areas(&self.areas_of(id));
        if let Some(e) = self.entities.get_mut(&id) {
            e.walk = None;
        }
        self.searches.insert(
            id,
            Pending {
                search: Box::new(search),
                to,
                run,
                follow,
                whole,
            },
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn start_walk(&mut self, id: EntityId, path: NavPath, to: DVec3, run: bool, follow: Option<(EntityId, f64)>, whole: bool, from: DVec3) {
        if !path.complete {
            self.later_events.push(SimEvent::NoWay { entity: id });
        }
        let Some(e) = self.entities.get_mut(&id) else { return };
        if whole && !path.complete {
            e.walk = None;
            return;
        }
        let mut walk = Walk::new(path, to, run, self.tick, from);
        walk.follow = follow;
        e.walk = Some(Box::new(walk));
    }

    /// Go on with the background path searches, a share of the budget
    /// each (starting with a different one every tick, so all get on).
    fn run_searches(&mut self, w: &mut dyn VoxelWorld) {
        self.searches.retain(|id, _| self.entities.contains_key(id));
        if self.searches.is_empty() {
            return;
        }
        let ids: Vec<EntityId> = self.searches.keys().copied().collect();
        let first = (self.tick as usize) % ids.len();
        let mut left = self.nav_budget.max(1);
        for n in 0..ids.len() {
            if left == 0 {
                break;
            }
            let id = ids[(first + n) % ids.len()];
            let Some(p) = self.searches.get_mut(&id) else { continue };
            let before = p.search.explored();
            let share = (left / (ids.len() - n)).max(64).min(left);
            let done = p.search.run(w, share);
            left = left.saturating_sub(p.search.explored() - before);
            if let Some(path) = done {
                let p = self.searches.remove(&id).expect("listed");
                let from = self.entities.get(&id).map_or(p.to, |e| e.pos());
                self.start_walk(id, path, p.to, p.run, p.follow, p.whole, from);
            }
        }
    }

    /// Make a non-player entity follow another, stopping `distance`
    /// metres from it. The path is found again as the other moves.
    pub fn follow(&mut self, w: &mut dyn VoxelWorld, id: EntityId, target: EntityId, distance: f64, run: bool) -> Result<NavPath, String> {
        if id == target {
            return Err("an entity cannot follow itself".into());
        }
        let to = self
            .entities
            .get(&target)
            .ok_or_else(|| format!("there is no entity {}", target.0))?
            .pos();
        let path = self.walk_to(w, id, to, run)?;
        let e = self.entities.get_mut(&id).expect("checked");
        if let Some(walk) = e.walk.as_mut() {
            walk.follow = Some((target, distance.max(0.5)));
        }
        Ok(path)
    }

    /// [`Self::follow`] with the first search going on over the next ticks.
    pub fn follow_later(&mut self, w: &mut dyn VoxelWorld, id: EntityId, target: EntityId, distance: f64, run: bool) -> Result<(), String> {
        if id == target {
            return Err("an entity cannot follow itself".into());
        }
        let to = self
            .entities
            .get(&target)
            .ok_or_else(|| format!("there is no entity {}", target.0))?
            .pos();
        self.walk_to_later(w, id, to, run, Some((target, distance.max(0.5))), false)
    }

    /// Stop walking or following. Returns whether it was.
    pub fn stop_walking(&mut self, id: EntityId) -> bool {
        let searching = self.searches.remove(&id).is_some();
        self.entities.get_mut(&id).is_some_and(|e| e.walk.take().is_some()) || searching
    }

    /// The feet position of an entity that may walk, giving it a
    /// character body if needed.
    pub fn walker(&mut self, id: EntityId) -> Result<DVec3, String> {
        let e = self.entities.get_mut(&id).ok_or_else(|| format!("there is no entity {}", id.0))?;
        if e.player.is_some() {
            return Err("players walk with their own controls".into());
        }
        if e.body.is_some() || e.rot.is_some() {
            return Err(format!("entity {} is a physics body and cannot walk", id.0));
        }
        if e.limp.is_some() {
            return Err(format!(
                "entity {} is limp and cannot walk; let it get up first with game.limp({}, false)",
                id.0, id.0
            ));
        }
        if e.character.is_none() {
            e.character = Some(CharacterState::at(e.pos()));
            if e.size.is_none() {
                e.size = Some([self.params.half_width * 2.0, self.params.height, self.params.half_width * 2.0]);
            }
        }
        Ok(e.pos())
    }

    /// Move the characters no player controls: walkers along their paths,
    /// and idle ones fall if the ground goes.
    fn step_walkers(&mut self, w: &mut dyn VoxelWorld, events: &mut Vec<SimEvent>) {
        let ids: Vec<EntityId> = self
            .entities
            .values()
            .filter(|e| e.player.is_none() && e.character.is_some() && e.seat.is_none() && e.limp.is_none())
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let tick = self.tick;
        let followed: BTreeMap<EntityId, DVec3> = self
            .entities
            .values()
            .filter_map(|e| e.walk.as_ref()?.follow)
            .filter_map(|(t, _)| Some((t, self.entities.get(&t)?.pos())))
            .collect();
        // Creatures their riders walk: the rider's keys of this tick.
        let ridden: BTreeMap<EntityId, Input> = self
            .players
            .values()
            .filter_map(|p| {
                let s = self.entities.get(&p.entity)?.seat.as_deref()?;
                s.drives.then_some((s.on, p.last))
            })
            .collect();
        // The areas followers heed, for their searches again.
        let areas: BTreeMap<EntityId, Vec<nav::NavArea>> = if self.nav_areas.is_empty() {
            BTreeMap::new()
        } else {
            ids.iter()
                .filter(|id| {
                    self.entities
                        .get(id)
                        .is_some_and(|e| e.walk.as_ref().is_some_and(|w| w.follow.is_some()))
                })
                .map(|&id| (id, self.areas_of(id)))
                .collect()
        };
        for id in ids {
            let e = self.entities.get_mut(&id).expect("listed");
            let c = e.character.expect("listed");
            // Time stands still for it: it stays as it is.
            if e.slow == Some(0.0) {
                continue;
            }
            let body = own_params(e, &self.params).unwrap_or_else(|| self.params.clone());
            if let Some(walk) = e.walk.as_mut() {
                walk.slow = e.slow.unwrap_or(1.0);
            }
            let mut input = Input::new(0, [0.0, 0.0], e.yaw, 0.0, false, false);
            let mut moving = !c.on_ground || c.vel != [0.0; 3] || (tick + id.0 as u64).is_multiple_of(nav::CHECK_TICKS);
            let mut done = false;
            if let Some(keys) = ridden.get(&id) {
                // Its rider walks it where their keys point, and it turns
                // that way.
                let wish = keys.wish();
                let yaw = if wish.length() > 0.05 {
                    crate::exact::atan2(wish.z, wish.x).to_degrees()
                } else {
                    e.yaw
                };
                input = Input::new(0, [wish.x, wish.z], yaw, 0.0, keys.jump(), keys.run());
                moving = true;
            } else if let Some(walk) = e.walk.as_mut() {
                moving = true;
                if let Some((t, dist)) = walk.follow {
                    match followed.get(&t) {
                        None => {
                            done = true;
                            events.push(SimEvent::Stuck { entity: id });
                        }
                        Some(&tp) => {
                            let near = (tp - c.pos()).length() <= dist;
                            if near {
                                if !walk.arrived {
                                    walk.arrived = true;
                                    events.push(SimEvent::Arrived { entity: id });
                                }
                            } else if (tick + id.0 as u64).is_multiple_of(nav::CHECK_TICKS)
                                && tick >= walk.search_after
                                && (walk.arrived || (tp - walk.goal).length() > 1.0 || walk.stuck_checks() >= 2)
                                && let Ok(path) = {
                                    let mut nav = self.nav.with_body(&body);
                                    if walk.no_way {
                                        nav.max_nodes = nav.max_nodes.min(nav::RETRY_NODES);
                                    }
                                    nav::find_path_in(w, &nav, areas.get(&id).map_or(&[][..], |a| a), c.pos(), tp)
                                }
                            {
                                let mut nw = Walk::new(path, tp, walk.run, tick, c.pos());
                                nw.follow = walk.follow;
                                **walk = nw;
                            }
                        }
                    }
                }
                if !done {
                    let following = walk.follow.is_some();
                    let (i, news) = walk.steer(&c, &body, tick, e.yaw);
                    input = i;
                    match news {
                        Some(WalkNews::Arrived) if !following => {
                            done = true;
                            events.push(SimEvent::Arrived { entity: id });
                        }
                        Some(WalkNews::Stuck) if !following => {
                            done = true;
                            events.push(SimEvent::Stuck { entity: id });
                        }
                        _ => {}
                    }
                }
            }
            if done {
                e.walk = None;
            }
            expire_motion(e, tick);
            if e.moves.is_some_and(|m| m.motion.is_some()) {
                moving = true;
            }
            if !moving {
                continue;
            }
            let own = own_params(e, &self.params);
            let c = controller::step(w, own.as_ref().unwrap_or(&self.params), &c, &input);
            e.character = Some(c);
            e.pos = c.pos;
            e.yaw = input.yaw_deg();
        }
    }

    /// Height of `id`'s eyes above its feet.
    pub fn eye_height_of(&self, id: EntityId) -> f64 {
        if let Some(s) = self.entities.get(&id).and_then(|e| e.seat.as_deref()) {
            return s.eye;
        }
        match self.entities.get(&id).and_then(|e| e.moves) {
            Some(m) if m.height.is_some() || m.eye.is_some() => m.apply(&self.params).eye_height,
            _ => self.params.eye_height,
        }
    }

    /// How `id` moves: everyone's settings with its own changes.
    pub fn params_of(&self, id: EntityId) -> CharacterParams {
        let e = self.entities.get(&id);
        let mut p = e.and_then(|e| own_params(e, &self.params)).unwrap_or_else(|| self.params.clone());
        p.seat = e.and_then(|e| self.seat_point(e));
        p
    }

    /// The box a character's body fills now, width x height x width
    /// metres (its own size when a script changed it).
    pub fn body_size_of(&self, id: EntityId) -> [f64; 3] {
        let p = self.params_of(id);
        [p.half_width * 2.0, p.height, p.half_width * 2.0]
    }

    /// Throw a player or anything that could walk with a velocity, m/s: it
    /// flies, slowed only by steering in the air, until it lands. False if
    /// `id` is gone, a projectile, a trigger or a physics body.
    pub fn launch(&mut self, id: EntityId, vel: DVec3) -> bool {
        let Some(e) = self.entities.get_mut(&id) else {
            return false;
        };
        if e.body.is_some() || e.projectile.is_some() || matches!(e.kind.as_str(), kinds::TRIGGER | kinds::SPAWN) {
            return false;
        }
        if let Some(l) = &mut e.limp {
            for b in l.bodies_mut() {
                b.wake();
                b.vel = vel;
            }
            return true;
        }
        // One that never walked is no character yet.
        let c = e.character.get_or_insert_with(|| CharacterState::at(DVec3::from_array(e.pos)));
        c.vel = vel.to_array();
        c.on_ground = false;
        true
    }

    /// Wake bodies near a changed box (their support may be gone).
    pub fn wake_bodies(&mut self, min: DVec3, max: DVec3) {
        for e in self.entities.values_mut() {
            let limbs = e.limp.iter_mut().flat_map(|l| l.bodies_mut());
            for b in e.body.as_deref_mut().into_iter().chain(limbs) {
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

    /// The buttons ([`Input::buttons`]) held in the newest input applied
    /// for the player whose character is `entity`.
    pub fn buttons_of(&self, entity: EntityId) -> Option<u8> {
        self.players.values().find(|p| p.entity == entity).map(|p| p.last.buttons)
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

/// The way a spawn point faces, degrees: toward its `look_at` prop (a
/// position, [x, y, z]) if it has one, else its `yaw`.
fn spawn_facing(e: &Entity) -> f64 {
    let at = e
        .props
        .get("look_at")
        .and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok());
    match at.map(|a| DVec3::from_array(a) - e.pos()) {
        Some(d) if d.x.hypot(d.z) > 1e-6 => d.z.atan2(d.x).to_degrees(),
        _ => e.yaw,
    }
}

/// How `e` moves when it differs from everyone (`base`): its own settings
/// ([`Entity::moves`]) with its effects ([`Entity::effects`]) on top.
pub fn own_params(e: &Entity, base: &CharacterParams) -> Option<CharacterParams> {
    if e.moves.is_none() && e.effects.is_empty() && e.slow.is_none() {
        return None;
    }
    let mut p = e.moves.map_or_else(|| base.clone(), |m| m.apply(base));
    controller::MoveEffect::apply_all(&e.effects, &mut p);
    if let Some(s) = e.slow {
        slow_params(&mut p, s);
    }
    Some(p)
}

/// How a character moves while time runs `s` times as fast for it: every
/// speed times `s`, every acceleration (gravity too) times `s` squared, so
/// it goes the same way, as high and as far, only slower.
pub fn slow_params(p: &mut CharacterParams, s: f64) {
    let s2 = s * s;
    p.walk_speed *= s;
    p.run_speed *= s;
    p.swim_speed *= s;
    p.swim_up_speed *= s;
    p.dive_speed *= s;
    p.rise_speed *= s;
    p.jump_speed *= s;
    p.max_fall_speed *= s;
    p.gravity *= s2;
    p.ground_accel *= s2;
    p.air_accel *= s2;
    p.water_accel *= s2;
    p.water_drag *= s;
    p.air_drag *= s;
}

/// Take away a game's steady motion once its time is up.
fn expire_motion(e: &mut Entity, tick: u64) {
    if let Some(m) = e.moves.as_mut()
        && m.motion.is_some_and(|mo| mo.until.is_some_and(|u| tick >= u))
    {
        m.motion = None;
        if m.is_empty() {
            e.moves = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::TestWorld;
    use glam::IVec3;

    #[test]
    fn a_player_faces_the_way_their_spawn_point_does() {
        let spawn = |id, yaw, props: serde_json::Value| LevelEntity {
            id,
            kind: kinds::SPAWN.into(),
            name: String::new(),
            pos: [0.0, 0.0, id as f64 * 2.0],
            yaw,
            model: None,
            size: None,
            script: None,
            rig: None,
            props: serde_json::from_value(props).unwrap(),
        };
        let level = [
            spawn(1, 135.0, serde_json::json!({})),
            // `look_at` wins over yaw: straight along -x from here.
            spawn(2, 0.0, serde_json::json!({"look_at": [-5, 3, 4]})),
        ];
        let mut sim = Sim::new(&level, DVec3::ZERO);
        let mut w = flat();
        let (_, a, _) = sim.join("a", &mut w);
        let (_, b, _) = sim.join("b", &mut w);
        assert_eq!(sim.entities[&a].yaw, 135.0);
        assert!((sim.entities[&b].yaw - 180.0).abs() < 1e-9, "{}", sim.entities[&b].yaw);
    }

    /// A spawn point inside a tree trunk (a pillar 8 m tall) puts the
    /// player on the ground beside it, not on top.
    #[test]
    fn a_blocked_spawn_moves_aside_before_up() {
        let mut w = flat();
        // A 0.75 m wide trunk, 8 m tall, round the spawn at the origin.
        for x in -6..6 {
            for z in -6..6 {
                for y in 0..128 {
                    w.solid.insert(IVec3::new(x, y, z));
                }
            }
        }
        let level = [LevelEntity {
            id: 1,
            kind: kinds::SPAWN.into(),
            name: String::new(),
            pos: [0.0, 0.0, 0.0],
            yaw: 0.0,
            model: None,
            size: None,
            script: None,
            rig: None,
            props: Default::default(),
        }];
        let mut sim = Sim::new(&level, DVec3::ZERO);
        let (_, e, _) = sim.join("ana", &mut w);
        let p = sim.entities[&e].pos();
        assert!(p.y < 0.6, "on the ground, not on the trunk: {p}");
        let d = (p.x * p.x + p.z * p.z).sqrt();
        assert!(d > 0.5 && d < 3.1, "beside it: {p}");
    }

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
    fn platforms_are_solid_and_carry_who_stands_on_them() {
        let mut w = flat();
        let lift = LevelEntity {
            id: 1,
            kind: kinds::PLATFORM.into(),
            name: "lift".into(),
            pos: [0.0, 2.0, 0.0],
            yaw: 0.0,
            model: None,
            size: Some([2.0, 0.5, 2.0]),
            script: None,
            rig: None,
            props: Default::default(),
        };
        let mut sim = Sim::new(&[lift], DVec3::new(0.0, 3.0, 0.0));
        let (_, e, _) = sim.join("ana", &mut w);
        for _ in 0..30 {
            sim.step(&mut w);
        }
        let c = sim.entities[&e].character.unwrap();
        assert!(c.on_ground && (c.pos[1] - 2.5).abs() < 0.04, "standing on the box: {c:?}");
        // Scripts move it (here: up and along x); the rider goes with it.
        for i in 1..=60 {
            let p = sim.entities.get_mut(&EntityId(1)).unwrap();
            p.pos = [i as f64 * 0.05, 2.0 + i as f64 * 0.03, 0.0];
            sim.step(&mut w);
        }
        let c = sim.entities[&e].character.unwrap();
        assert!(c.on_ground, "{c:?}");
        assert!((c.pos[0] - 3.0).abs() < 0.06 && (c.pos[1] - 4.3).abs() < 0.07, "rode along: {c:?}");
        // A teleport does not drag the rider along.
        sim.entities.get_mut(&EntityId(1)).unwrap().pos = [50.0, 2.0, 0.0];
        sim.step(&mut w);
        assert!(sim.entities[&e].pos[0] < 4.0);
    }

    #[test]
    fn spawning_inside_a_wall_moves_up() {
        // 8 m wide, so there is no free ground within 3 m: up on top.
        let mut w = flat();
        for x in -64..64 {
            for z in -64..64 {
                for y in 0..16 {
                    w.solid.insert(glam::IVec3::new(x, y, z));
                }
            }
        }
        let mut sim = Sim::new(&[], DVec3::ZERO);
        let (_, e, _) = sim.join("ana", &mut w);
        assert!((sim.entities[&e].pos[1] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_follower_with_no_way_searches_rarely() {
        let mut w = flat();
        // The player stands on a pillar no one can climb.
        for y in 0..80 {
            for z in -8..8 {
                for x in 64..80 {
                    w.solid.insert(glam::IVec3::new(x, y, z));
                }
            }
        }
        let mut sim = Sim::new(&[], DVec3::new(4.5, 5.0, 0.0));
        let (_, me, _) = sim.join("ana", &mut w);
        let foe = sim.spawn(Entity::new("foe", [0.0, 0.0, 0.0]));
        let first = sim.follow(&mut w, foe, me, 1.0, false).unwrap();
        assert!(!first.complete);
        let mut searches = 0;
        let mut last = sim.entities[&foe].walk.as_ref().unwrap().search_after;
        for _ in 0..600 {
            sim.step(&mut w);
            let now = sim.entities[&foe].walk.as_ref().unwrap().search_after;
            searches += usize::from(now != last);
            last = now;
        }
        // Once a second or less, not twice a second.
        assert!((1..=20).contains(&searches), "{searches} searches in 20 s");
        // It stays by the pillar and gets there once the player is down.
        sim.entities.get_mut(&me).unwrap().character = Some(crate::CharacterState::at(DVec3::new(0.0, 0.0, 6.0)));
        let came = (0..600).any(|_| sim.step(&mut w).contains(&SimEvent::Arrived { entity: foe }));
        assert!(came);
    }

    #[test]
    fn characters_walk_round_a_wall_and_follow_players() {
        let mut w = flat();
        // A wall across x = 2 m, from z = -4 to 3 m.
        for y in 0..40 {
            for z in -64..48 {
                for x in 32..36 {
                    w.solid.insert(glam::IVec3::new(x, y, z));
                }
            }
        }
        let mut sim = Sim::new(&[], DVec3::new(-3.0, 0.0, 0.0));
        let guard = sim.spawn(Entity::new("guard", [0.0, 0.0, 0.0]));
        let path = sim.walk_to(&mut w, guard, DVec3::new(4.0, 0.0, 0.0), false).unwrap();
        assert!(path.complete);
        let mut arrived = None;
        for t in 0..600 {
            if sim.step(&mut w).contains(&SimEvent::Arrived { entity: guard }) {
                arrived = Some(t);
                break;
            }
        }
        let t = arrived.expect("arrives");
        // About 9.5 m at 4.5 m/s: a little over 2 s.
        assert!((60..150).contains(&t), "{t} ticks");
        let p = sim.entities[&guard].pos();
        assert!((p - DVec3::new(4.0, 0.0, 0.0)).length() < 0.35, "{p}");
        assert!(sim.entities[&guard].walk.is_none());
        // Players cannot be sent walking.
        let (_, me, _) = sim.join("ana", &mut w);
        assert!(sim.walk_to(&mut w, me, DVec3::ZERO, false).is_err());
        // Following: the guard comes back round the wall to the player.
        sim.follow(&mut w, guard, me, 1.5, true).unwrap();
        let mut close = false;
        for _ in 0..600 {
            if sim.step(&mut w).contains(&SimEvent::Arrived { entity: guard }) {
                close = true;
                break;
            }
        }
        assert!(close);
        assert!((sim.entities[&guard].pos() - sim.entities[&me].pos()).length() <= 1.6);
        assert!(sim.entities[&guard].walk.is_some(), "still following");
        assert!(sim.stop_walking(guard));
    }

    /// A 1 m block from x = 2 m on: too high for the default jump.
    fn ledge() -> TestWorld {
        let mut w = flat();
        for y in 0..16 {
            for z in -64..64 {
                for x in 32..96 {
                    w.solid.insert(glam::IVec3::new(x, y, z));
                }
            }
        }
        w
    }

    #[test]
    fn searches_use_the_walkers_own_jump_and_say_when_there_is_no_way() {
        let mut w = ledge();
        let mut sim = Sim::new(&[], DVec3::new(-3.0, 0.0, 0.0));
        let low = sim.spawn(Entity::new("low", [0.0, 0.0, 0.0]));
        let high = sim.spawn(Entity::new("high", [0.0, 0.0, 2.0]));
        sim.entities.get_mut(&high).unwrap().moves = Some(crate::controller::Moves {
            jump: Some(1.5),
            ..Default::default()
        });
        let top = DVec3::new(4.0, 1.0, 0.0);
        // Only all the way: the low jumper stays and hears there is no way.
        assert!(!sim.walk_to_with(&mut w, low, top, false, true).unwrap().complete);
        assert!(sim.entities[&low].walk.is_none());
        let ev = sim.step(&mut w);
        assert!(ev.contains(&SimEvent::NoWay { entity: low }), "{ev:?}");
        // The high jumper's search goes on in the background and climbs.
        sim.nav_budget = 10;
        sim.walk_to_later(&mut w, high, top + DVec3::new(0.0, 0.0, 2.0), false, None, true)
            .unwrap();
        assert!(sim.searching(high));
        let mut ticks = 0;
        while sim.searching(high) {
            sim.step(&mut w);
            ticks += 1;
            assert!(ticks < 200, "the search ends");
        }
        assert!(ticks > 1, "spread over {ticks} ticks");
        let came = (0..600).any(|_| sim.step(&mut w).contains(&SimEvent::Arrived { entity: high }));
        assert!(came);
        assert!(sim.entities[&high].pos().y > 0.9, "on the block: {}", sim.entities[&high].pos());
    }
}
