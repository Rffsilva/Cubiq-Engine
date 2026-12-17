//! The server without sockets or clocks: whoever owns it feeds it client
//! messages, calls [`ServerCore::tick`] at the fixed rate, and delivers the
//! messages it queues. The TCP server does that in real time; headless
//! tests and AI play-tests do it as fast as they like.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Instant;

use crossbeam_channel::Receiver;
use glam::DVec3;
use voxel_api::ops::{Record, StoredOp};
use voxel_api::session::entities::SimWorld;
use voxel_api::session::replica::check_author_name;
use voxel_api::{EditOp, Event, Session, SessionConfig};
use voxel_sim::{EntityId, PlayerId, Sim, SimEvent, TICK_HZ};

use crate::files;
use crate::proto::{Action, ClientMsg, EntityView, ServerMsg, State};
use crate::{AREA_RADIUS, MAX_PLAYERS, REACH, VERSION};

pub type ClientId = u64;

/// A message for one client.
pub struct Outgoing {
    pub to: ClientId,
    pub msg: ServerMsg,
    pub blob: Vec<u8>,
}

pub struct ClientSlot {
    pub name: String,
    pub player: PlayerId,
    pub entity: EntityId,
    /// Newest journal entry this client has.
    seq: u64,
    /// Model blobs it has.
    models: HashSet<String>,
    /// Text a script shows on this player's screen.
    pub hud: Option<String>,
    /// Entities this client knows, with their signature.
    known: std::collections::HashMap<u32, String>,
}

/// Things the server did, for its console and for tests.
#[derive(Clone, Debug, PartialEq)]
pub enum LogLine {
    Info(String),
    Error(String),
}

/// Lets scripts (or tests) react to what happens each tick.
pub trait GameRules: Send {
    /// Called after each simulation step with its events.
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]);
}

/// What rules may touch: the simulation, the world session, the players.
pub struct CoreAccess<'a> {
    pub sim: &'a mut Sim,
    pub session: &'a mut Session,
    pub clients: &'a mut BTreeMap<ClientId, ClientSlot>,
    pub out: &'a mut Vec<Outgoing>,
    pub log: &'a mut Vec<LogLine>,
}

impl CoreAccess<'_> {
    /// Show a message to everyone.
    pub fn broadcast(&mut self, from: &str, text: &str) {
        for id in self.clients.keys() {
            self.out.push(Outgoing {
                to: *id,
                msg: ServerMsg::Message {
                    text: text.into(),
                    from: from.into(),
                },
                blob: Vec::new(),
            });
        }
    }

    /// Set the HUD text of the player who owns `entity`.
    pub fn set_hud(&mut self, entity: EntityId, text: Option<String>) {
        for c in self.clients.values_mut() {
            if c.entity == entity {
                c.hud = text.clone();
            }
        }
    }
}

pub struct ServerCore {
    pub session: Session,
    pub sim: Sim,
    pub clients: BTreeMap<ClientId, ClientSlot>,
    pub name: String,
    pub rules: Option<Box<dyn GameRules>>,
    /// Console lines since the owner last took them.
    pub log: Vec<LogLine>,
    /// Milliseconds the last tick took.
    pub tick_ms: f64,
    world: SimWorld,
    events: Receiver<Event>,
    out: Vec<Outgoing>,
}

fn msg(to: ClientId, msg: ServerMsg) -> Outgoing {
    Outgoing { to, msg, blob: Vec::new() }
}

impl ServerCore {
    /// A server playing `world` on a copy of a project written into `dir`
    /// (a new folder, or an earlier game copy).
    pub fn new(dir: &Path, world: &str, project_files: Vec<(String, Vec<u8>)>, name: &str) -> Result<Self, String> {
        let (list, blob) = files::pack(project_files);
        files::write_copy(dir, "server", &list, &blob)?;
        let parent = dir.parent().ok_or("the game folder needs a parent folder")?;
        let mut session = Session::new(SessionConfig {
            projects_root: Some(parent.to_path_buf()),
        });
        session.project_open(&dir.to_string_lossy()).map_err(|e| e.to_string())?;
        session.world_open(world).map_err(|e| e.to_string())?;
        let level = session.entity_list().map_err(|e| e.to_string())?;
        let spawn = DVec3::from_array(session.world_info("").map_err(|e| e.to_string())?.spawn_point);
        let (tx, events) = crossbeam_channel::unbounded();
        session.subscribe(tx);
        let world = session.sim_world().map_err(|e| e.to_string())?;
        Ok(Self {
            session,
            sim: Sim::new(&level, spawn),
            clients: BTreeMap::new(),
            name: name.into(),
            rules: None,
            log: Vec::new(),
            tick_ms: 0.0,
            world,
            events,
            out: Vec::new(),
        })
    }

    /// Messages to deliver, oldest first.
    pub fn take_outgoing(&mut self) -> Vec<Outgoing> {
        std::mem::take(&mut self.out)
    }

    fn info(&mut self, s: String) {
        log::info!("{s}");
        self.log.push(LogLine::Info(s));
    }

    fn broadcast(&mut self, from: &str, text: &str) {
        for id in self.clients.keys() {
            self.out.push(msg(
                *id,
                ServerMsg::Message {
                    text: text.into(),
                    from: from.into(),
                },
            ));
        }
    }

    fn send_snapshot(&mut self, id: ClientId) -> Result<(), String> {
        let (world, files) = self.session.snapshot_files().map_err(|e| e.to_string())?;
        let seq = self.session.journal_seq().map_err(|e| e.to_string())?;
        let slot = self.clients.get_mut(&id).ok_or("no such client")?;
        slot.models.clear();
        for (p, _) in &files {
            if let Some(h) = p.strip_prefix("assets/models/").and_then(|f| f.strip_suffix(".vxm")) {
                slot.models.insert(h.to_string());
            }
        }
        slot.seq = seq;
        let (list, blob) = files::pack(files);
        self.out.push(Outgoing {
            to: id,
            msg: ServerMsg::Snapshot { world, files: list, seq },
            blob,
        });
        Ok(())
    }

    /// A client said hello. On success its player is in the game.
    pub fn connect(&mut self, id: ClientId, version: u32, name: &str, key_ok: bool) -> Result<(), String> {
        let refuse = |s: String| Err(s);
        if version != VERSION {
            return refuse(format!("this server speaks protocol {VERSION}, the client {version}"));
        }
        if !key_ok {
            return refuse("wrong key".into());
        }
        if self.clients.len() >= MAX_PLAYERS {
            return refuse(format!("the server is full ({MAX_PLAYERS} players)"));
        }
        check_author_name(name).map_err(|e| e.message)?;
        if self.clients.values().any(|c| c.name == name) || ["server", "agent", "(compacted)"].contains(&name) {
            return refuse(format!("the name '{name}' is taken"));
        }
        let (player, entity, events) = self.sim.join(name, &mut self.world);
        self.clients.insert(
            id,
            ClientSlot {
                name: name.into(),
                player,
                entity,
                seq: 0,
                models: HashSet::new(),
                hud: None,
                known: Default::default(),
            },
        );
        self.out.push(msg(
            id,
            ServerMsg::Welcome {
                player: player.0,
                entity: entity.0,
                tick: self.sim.tick,
                tick_hz: TICK_HZ,
                params: self.sim.params.clone(),
                server_name: self.name.clone(),
            },
        ));
        self.send_snapshot(id)?;
        self.info(format!("{name} joined"));
        self.broadcast("server", &format!("{name} joined"));
        self.run_rules(&events);
        Ok(())
    }

    pub fn disconnect(&mut self, id: ClientId) {
        let Some(c) = self.clients.remove(&id) else {
            return;
        };
        let events = self.sim.leave(c.player);
        self.info(format!("{} left", c.name));
        self.broadcast("server", &format!("{} left", c.name));
        self.run_rules(&events);
    }

    /// A message from a connected client.
    pub fn handle(&mut self, id: ClientId, m: ClientMsg) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let (player, entity, name) = (c.player, c.entity, c.name.clone());
        match m {
            ClientMsg::Hello { .. } => {}
            ClientMsg::Input(i) => self.sim.push_input(player, i),
            ClientMsg::Action(a) => {
                if let Err(e) = self.action(entity, &name, &a) {
                    self.out.push(msg(
                        id,
                        ServerMsg::Message {
                            text: e,
                            from: "server".into(),
                        },
                    ));
                }
            }
            ClientMsg::Chat { text } => {
                let text: String = text.chars().filter(|c| !c.is_control()).take(300).collect();
                if !text.is_empty() {
                    self.broadcast(&name, &text);
                }
            }
            ClientMsg::Ping { t } => self.out.push(msg(
                id,
                ServerMsg::Pong {
                    t,
                    server_tick_ms: self.tick_ms,
                },
            )),
            ClientMsg::Resync => {
                if let Err(e) = self.send_snapshot(id) {
                    self.log.push(LogLine::Error(format!("snapshot for {name}: {e}")));
                }
            }
        }
    }

    fn action(&mut self, entity: EntityId, name: &str, a: &Action) -> Result<(), String> {
        let e = self.sim.entities.get(&entity).ok_or("you have no character")?;
        let eye = e.pos() + DVec3::Y * self.sim.params.eye_height;
        let (at, radius) = match a {
            Action::Dig { at, radius } | Action::Build { at, radius, .. } => (DVec3::from_array(*at), *radius),
        };
        if !at.is_finite() || at.distance(eye) > REACH + radius {
            return Err("too far away".into());
        }
        if !(0.05..=1.5).contains(&radius) {
            return Err("radius must be 0.05 to 1.5 m".into());
        }
        let shape = voxel_api::ShapeSpec::Sphere {
            center: at.to_array(),
            radius,
        };
        let op = match a {
            Action::Dig { .. } => EditOp::Carve { shape },
            Action::Build { material, .. } => {
                // Never build inside a character.
                let body = voxel_sim::Aabb::new(at - DVec3::splat(radius), at + DVec3::splat(radius));
                let blocked = self
                    .sim
                    .entities
                    .values()
                    .any(|o| o.character.is_some_and(|c| c.aabb(&self.sim.params).overlaps(&body)));
                if blocked {
                    return Err("someone is standing there".into());
                }
                let m: voxel_api::MaterialRef = match material.parse::<u16>() {
                    Ok(n) => voxel_api::MaterialRef::Id(n),
                    Err(_) => voxel_api::MaterialRef::Name(material.clone()),
                };
                EditOp::Fill { shape, material: m }
            }
        };
        self.session.edit(name, &[op], None).map(|_| ()).map_err(|e| e.message)
    }

    fn run_rules(&mut self, events: &[SimEvent]) {
        if let Some(mut r) = self.rules.take() {
            let mut acc = CoreAccess {
                sim: &mut self.sim,
                session: &mut self.session,
                clients: &mut self.clients,
                out: &mut self.out,
                log: &mut self.log,
            };
            r.on_tick(&mut acc, events);
            self.rules = Some(r);
        }
    }

    /// One fixed step: world changes, simulation, rules, then each
    /// client's update.
    pub fn tick(&mut self) {
        let t0 = Instant::now();
        let mut world_changed = false;
        let mut entities_changed = false;
        for e in self.events.try_iter() {
            match e {
                Event::WorldChanged { .. } => world_changed = true,
                Event::EntitiesChanged { .. } => entities_changed = true,
                _ => {}
            }
        }
        if world_changed && let Ok(w) = self.session.sim_world() {
            self.world = w;
        }
        let events = self.sim.step(&mut self.world);
        self.run_rules(&events);
        // Scripts may have edited the world during the tick.
        for e in self.events.try_iter() {
            if matches!(e, Event::WorldChanged { .. })
                && let Ok(w) = self.session.sim_world()
            {
                self.world = w;
            }
        }
        let level = if entities_changed {
            self.session.entities_bytes().ok()
        } else {
            None
        };
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            if let Err(e) = self.update_client(id, level.as_deref()) {
                self.log.push(LogLine::Error(format!("update for client {id}: {e}")));
            }
        }
        self.tick_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    fn update_client(&mut self, id: ClientId, level: Option<&[u8]>) -> Result<(), String> {
        let last = self.session.journal_seq().map_err(|e| e.to_string())?;
        let slot = self.clients.get(&id).ok_or("gone")?;
        if last > slot.seq {
            let tail = self.session.journal_since(slot.seq).map_err(|e| e.to_string())?;
            if tail.reset {
                self.send_snapshot(id)?;
            } else if !tail.entries.is_empty() {
                let mut need = Vec::new();
                for e in &tail.entries {
                    if let Record::Edit { ops, .. } = &e.record {
                        for op in ops {
                            if let StoredOp::Stamp { model, .. } = op
                                && !slot.models.contains(model)
                                && !need.contains(model)
                            {
                                need.push(model.clone());
                            }
                        }
                    }
                }
                for h in need {
                    let bytes = self.session.model_blob(&h).map_err(|e| e.to_string())?;
                    self.out.push(Outgoing {
                        to: id,
                        msg: ServerMsg::Model { hash: h.clone() },
                        blob: bytes,
                    });
                    self.clients.get_mut(&id).unwrap().models.insert(h);
                }
                let seq = tail.entries.last().map(|e| e.seq).unwrap_or(last);
                self.out.push(msg(id, ServerMsg::Entries { entries: tail.entries }));
                self.clients.get_mut(&id).unwrap().seq = seq;
            }
        }
        if let Some(b) = level {
            self.out.push(Outgoing {
                to: id,
                msg: ServerMsg::LevelEntities,
                blob: b.to_vec(),
            });
        }
        // Entity updates go out at half the tick rate; clients interpolate.
        if !self.sim.tick.is_multiple_of(crate::STATE_EVERY) {
            return Ok(());
        }
        let slot = self.clients.get_mut(&id).ok_or("gone")?;
        let me = self.sim.entities.get(&slot.entity).map(|e| e.pos()).unwrap_or_default();
        let mut entities = Vec::new();
        let mut moves = Vec::new();
        let mut seen = std::collections::HashMap::new();
        for e in self.sim.entities.values() {
            if e.id != slot.entity && e.pos().distance(me) > AREA_RADIUS {
                continue;
            }
            let v = EntityView::of(e).rounded();
            let sig = v.signature();
            if slot.known.get(&v.id) == Some(&sig) {
                moves.push(v.moved());
            } else {
                entities.push(v.clone());
            }
            seen.insert(v.id, sig);
        }
        slot.known = seen;
        let slot = self.clients.get(&id).ok_or("gone")?;
        let (ack, you) = match self.sim.player_state(slot.player) {
            Some((a, s)) => (a, Some(s)),
            None => (0, None),
        };
        let state = State {
            tick: self.sim.tick,
            ack,
            you,
            entities,
            moves,
            hud: slot.hud.clone(),
        };
        self.out.push(msg(id, ServerMsg::State(state)));
        Ok(())
    }
}
