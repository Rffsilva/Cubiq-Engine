//! A game client: a replica of the server's world, its own player
//! predicted at once, everyone else shown slightly in the past and
//! interpolated between server updates.

use std::collections::{BTreeMap, VecDeque};
use std::io::{BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crossbeam_channel::Receiver;
use glam::DVec3;
use voxel_api::session::entities::SimWorld;
use voxel_api::{Event, Session, SessionConfig};
use voxel_sim::{CharacterParams, CharacterState, DT, Input, VoxelWorld, controller, platform};

use crate::files;
use crate::platforms::Track;
use crate::proto::{Action, ClientMsg, EntityView, ServerMsg, State};
use crate::{VERSION, compact};

/// Others are drawn this far in the past, seconds, so there is nearly
/// always a server update on both sides of the moment shown.
pub const INTERP_DELAY: f64 = 0.1;
/// Larger prediction errors snap instead of blending, metres.
const SNAP_ERROR: f64 = 2.0;

/// What the player is doing this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Controls {
    /// Wanted walking direction in world x and z (length up to 1).
    pub dir_xz: [f64; 2],
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub jump: bool,
    pub run: bool,
    /// The primary action button (left mouse) is held down.
    pub primary: bool,
    /// The secondary action button (right mouse) is held down.
    pub secondary: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ClientStats {
    /// Times the server disagreed with the prediction.
    pub corrections: u64,
    /// Size of the last disagreement, metres.
    pub last_correction_m: f64,
    pub rtt_ms: f64,
    pub server_tick_ms: f64,
    pub pending_inputs: usize,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub entities_seen: usize,
}

pub struct ClientCore {
    pub session: Session,
    dir: PathBuf,
    pub name: String,
    pub server_name: String,
    pub player: u32,
    pub entity: u32,
    pub params: CharacterParams,
    /// True once the world copy is open.
    pub ready: bool,
    pub world_name: String,
    pub predicted: CharacterState,
    /// Recent prediction errors still being blended away.
    error: DVec3,
    pending: VecDeque<Input>,
    next_seq: u32,
    acc: f64,
    world: Option<SimWorld>,
    events: Receiver<Event>,
    world_dirty: bool,
    snaps: VecDeque<(f64, State)>,
    /// The server has told us where our character is.
    placed: bool,
    /// Everything known about entities, from full updates.
    known: std::collections::HashMap<u32, EntityView>,
    clock: Option<f64>,
    /// How each platform moves (see [`crate::platforms`]), by entity id.
    tracks: BTreeMap<u32, Track>,
    /// The newest state's tick and the input it had applied: input
    /// `seq` is applied on server tick `base.0 + (seq - base.1)`.
    base: (u64, u32),
    /// The server tick the newest predicted input is applied on.
    predicted_tick: u64,
    /// Which way the server says the player faces at the start, degrees
    /// (the spawn point's facing). The game takes it to aim its camera.
    pub spawn_yaw: Option<f64>,
    pub hud: Option<String>,
    /// The time of day and lighting a script set (none: the world's own).
    pub light: Option<crate::proto::LightCue>,
    /// Labels, rising text, beams and rings scripts show (`game.label`...).
    pub marks: Vec<crate::marks::Mark>,
    /// Long jobs the game says it is doing (`game.busy`, `game.job`).
    pub busy: Vec<crate::proto::BusyLine>,
    /// May this player dig and build with their clicks?
    pub digging: bool,
    /// The arm, held thing and block outline scripts gave this player.
    pub first_person: crate::proto::FirstPerson,
    /// Game-made controls last told to the server as held.
    held_sent: std::collections::BTreeSet<String>,
    /// The pointer last sent, and a move waiting for the next tick.
    pointer_last: Option<voxel_sim::Pointer>,
    pointer_wait: Option<voxel_sim::Pointer>,
    /// The cutscene the server has this player watching.
    pub cutscene: Option<crate::proto::CutsceneCue>,
    /// The game screen this player is shown, with its values.
    pub ui: crate::proto::UiState,
    /// The conversation the server has this player in.
    pub dialogue: Option<crate::proto::DialogueView>,
    /// The items this player holds (name: count).
    pub items: std::collections::BTreeMap<String, u32>,
    /// The quests this player has started (active first).
    pub quests: Vec<crate::proto::QuestView>,
    /// Sounds the server asked for, oldest first (the game takes them).
    pub sounds: Vec<crate::proto::SoundCue>,
    /// Effects the server asked for, oldest first (the game takes them).
    pub effects: Vec<crate::proto::EffectCue>,
    /// (from, text), newest last.
    pub messages: Vec<(String, String)>,
    /// How many messages ever came (old ones leave `messages`).
    pub messages_got: usize,
    pub stats: ClientStats,
    out: Vec<ClientMsg>,
    look: (f64, f64),
}

impl ClientCore {
    /// A client keeping its world copy in `dir`.
    /// Seconds into the cutscene being watched at local time `now`, by
    /// the server's clock (the same moment for every player).
    pub fn cutscene_time(&self, now: f64) -> Option<(&str, f64)> {
        let c = self.cutscene.as_ref()?;
        let server_now = now + self.clock?;
        let t = server_now - c.start as f64 * DT;
        (t <= c.seconds + 0.5).then_some((c.name.as_str(), t.max(0.0)))
    }

    /// The lighting a script set, as it is at local time `now` by the
    /// server's clock (a day-night cycle moves on by itself); none: the
    /// world's own lighting.
    pub fn light_at(&self, now: f64) -> Option<voxel_api::lighting::Lighting> {
        let c = self.light.as_ref()?;
        Some(c.at(now + self.clock.unwrap_or(c.tick as f64 * DT)))
    }

    pub fn new(dir: &Path, name: &str) -> Self {
        let mut session = Session::new(SessionConfig {
            projects_root: dir.parent().map(Path::to_path_buf),
        });
        session.set_durable(false);
        let (tx, events) = crossbeam_channel::unbounded();
        session.subscribe(tx);
        Self {
            session,
            dir: dir.to_path_buf(),
            name: name.into(),
            server_name: String::new(),
            player: 0,
            entity: 0,
            params: CharacterParams::default(),
            ready: false,
            world_name: String::new(),
            predicted: CharacterState::default(),
            error: DVec3::ZERO,
            pending: VecDeque::new(),
            next_seq: 1,
            acc: 0.0,
            world: None,
            events,
            world_dirty: false,
            snaps: VecDeque::new(),
            placed: false,
            known: Default::default(),
            clock: None,
            tracks: BTreeMap::new(),
            base: (0, 0),
            predicted_tick: 0,
            spawn_yaw: None,
            sounds: Vec::new(),
            effects: Vec::new(),
            hud: None,
            light: None,
            marks: Vec::new(),
            busy: Vec::new(),
            digging: true,
            first_person: Default::default(),
            held_sent: Default::default(),
            pointer_last: None,
            pointer_wait: None,
            cutscene: None,
            ui: Default::default(),
            dialogue: None,
            items: Default::default(),
            quests: Vec::new(),
            messages: Vec::new(),
            messages_got: 0,
            stats: ClientStats::default(),
            out: Vec::new(),
            look: (0.0, 0.0),
        }
    }

    pub fn hello(&mut self, key: &str) {
        self.out.push(ClientMsg::Hello {
            version: VERSION,
            name: self.name.clone(),
            key: key.into(),
        });
    }

    /// Messages to send, oldest first.
    pub fn take_out(&mut self) -> Vec<ClientMsg> {
        std::mem::take(&mut self.out)
    }

    pub fn act(&mut self, a: Action) {
        self.out.push(ClientMsg::Action(a));
    }

    /// Press an action button (attack or use, the other mouse button,
    /// interact). `aim` is the direction aimed along; None: where the
    /// player looks.
    pub fn press(&mut self, which: voxel_sim::ActionKind, aim: Option<DVec3>) {
        self.press_from(which, aim, None);
    }

    /// [`Self::press`] aimed from `from` (the camera, for a click through
    /// a free mouse pointer) instead of the character's eyes.
    pub fn press_from(&mut self, which: voxel_sim::ActionKind, aim: Option<DVec3>, from: Option<DVec3>) {
        let a = aim.and_then(|a| a.try_normalize()).unwrap_or(DVec3::ZERO).as_vec3();
        // Three decimals are plenty for a direction and keep it short.
        let q = |v: f32| (v * 1000.0).round() / 1000.0;
        let mm = |v: f64| (v * 1000.0).round() / 1000.0;
        self.out.push(ClientMsg::Act {
            which,
            aim: [q(a.x), q(a.y), q(a.z)],
            from: from.map(|f| [mm(f.x), mm(f.y), mm(f.z)]),
        });
    }

    /// Tell the game what the free mouse pointer did, if it asked
    /// (`game.set_pointer{events = true}`). Moves and drags go at most
    /// once a tick (the newest), presses and releases at once.
    pub fn pointer(&mut self, mut p: voxel_sim::Pointer) {
        if !self.first_person.pointer.events {
            return;
        }
        p.held = self.held_sent.iter().cloned().collect();
        match p.phase {
            voxel_sim::PointerPhase::Move | voxel_sim::PointerPhase::Drag => {
                if self.pointer_last.as_ref() != Some(&p) {
                    self.pointer_wait = Some(p);
                } else {
                    self.pointer_wait = None;
                }
            }
            _ => {
                if let Some(w) = self.pointer_wait.take() {
                    self.out.push(ClientMsg::Pointer(w));
                }
                self.pointer_last = Some(p.clone());
                self.out.push(ClientMsg::Pointer(p));
            }
        }
    }

    /// The layout of the inventory and quest log screen (opened with I):
    /// the project's `assets/ui/inventory.toml` when it has one, else the
    /// built-in screen.
    pub fn inventory_layout(&self) -> voxel_ui::Layout {
        let name = crate::quests::INVENTORY_SCREEN;
        self.session
            .ui_get(name)
            .ok()
            .or_else(|| voxel_ui::builtin(name))
            .unwrap_or_default()
    }

    /// The values the inventory screen shows now (see
    /// [`crate::quests::inventory_values`]).
    pub fn inventory_values(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        crate::quests::inventory_values(&self.items, &self.quests, &self.ui.values)
    }

    /// Click a button or slot of the game screen.
    pub fn ui_click(&mut self, element: &str, right: bool, shift: bool) {
        self.out.push(ClientMsg::UiClick {
            element: element.into(),
            right,
            shift,
        });
    }

    /// Pick an answer (counted from 0) in the conversation being shown.
    pub fn dialogue_choose(&mut self, index: u32) {
        if let Some(d) = &self.dialogue {
            self.out.push(ClientMsg::DialogueChoose {
                node: d.node.clone(),
                index,
            });
        }
    }

    pub fn chat(&mut self, text: &str) {
        self.out.push(ClientMsg::Chat { text: text.into() });
    }

    pub fn ping(&mut self, now: f64) {
        self.out.push(ClientMsg::Ping { t: now });
    }

    /// Handle one message from the server. `now` is the client's clock,
    /// seconds.
    pub fn receive(&mut self, m: ServerMsg, blob: Vec<u8>, now: f64) -> Result<(), String> {
        match m {
            ServerMsg::Welcome {
                player,
                entity,
                params,
                server_name,
                yaw,
                ..
            } => {
                self.spawn_yaw = Some(yaw);
                self.look.0 = yaw;
                self.player = player;
                self.entity = entity;
                self.params = params;
                self.server_name = server_name;
            }
            ServerMsg::Refused { reason } => return Err(format!("the server refused: {reason}")),
            ServerMsg::Snapshot { world, files, .. } => {
                self.session.close();
                files::write_copy(&self.dir, &self.server_name, &files, &blob)?;
                self.session.project_open(&self.dir.to_string_lossy()).map_err(|e| e.to_string())?;
                self.session.world_open(&world).map_err(|e| e.to_string())?;
                self.session.set_replica(Some(self.server_name.clone()));
                self.world = Some(self.session.sim_world().map_err(|e| e.to_string())?);
                self.world_name = world;
                self.ready = true;
            }
            ServerMsg::Model { hash } => {
                self.session.store_model_blob(&hash, &blob).map_err(|e| e.to_string())?;
            }
            ServerMsg::Entries { entries } => {
                if let Err(e) = self.session.apply_remote(&entries) {
                    self.out.push(ClientMsg::Resync);
                    return Err(format!("world update failed ({}); asking for a fresh copy", e.message));
                }
            }
            ServerMsg::LevelEntities => {
                self.session.entities_receive(&blob).map_err(|e| e.to_string())?;
            }
            ServerMsg::State(s) => self.on_state(s, now),
            ServerMsg::Message { text, from } => {
                self.messages.push((from, text));
                self.messages_got += 1;
                if self.messages.len() > 100 {
                    self.messages.drain(..20);
                }
            }
            ServerMsg::Pong { t, server_tick_ms } => {
                self.stats.rtt_ms = (now - t) * 1000.0;
                self.stats.server_tick_ms = server_tick_ms;
            }
        }
        Ok(())
    }

    fn refresh_world(&mut self) {
        let mut boxes = Vec::new();
        for e in self.events.try_iter() {
            match e {
                // A change: forget just that part (the rest stays cached).
                Event::WorldChanged { min, max, .. } if !self.world_dirty => boxes.push((min, max)),
                Event::WorldChanged { .. } | Event::WorldOpened { .. } => self.world_dirty = true,
                _ => {}
            }
        }
        if let Some(w) = self.world.as_mut() {
            for (lo, hi) in boxes {
                w.forget(glam::DVec3::from_array(lo), glam::DVec3::from_array(hi));
            }
        }
        if self.world_dirty && self.ready {
            self.world_dirty = false;
            self.world = self.session.sim_world().ok();
        }
    }

    fn on_state(&mut self, mut s: State, now: f64) {
        self.refresh_world();
        // Rebuild the full list: known entities, updated by what changed.
        for id in s.gone.drain(..) {
            self.known.remove(&id);
            self.tracks.remove(&id);
        }
        for m in &s.platforms {
            let (id, t) = Track::from_wire(m, s.tick);
            self.tracks.insert(id, t);
        }
        for e in s.entities.drain(..) {
            self.known.insert(e.id, e);
        }
        for m in s.moves.drain(..) {
            if let Some(k) = self.known.get_mut(&(m[0] as u32)) {
                k.pos = [m[1], m[2], m[3]];
                k.yaw = m[4];
                k.pitch = m[5];
            }
        }
        for t in s.turns.drain(..) {
            if let Some(k) = self.known.get_mut(&(t[0] as u32)) {
                k.rot = Some([t[1], t[2], t[3], t[4]]);
            }
        }
        let mut all: Vec<EntityView> = self.known.values().cloned().collect();
        all.sort_by_key(|e| e.id);
        s.entities = all;
        self.hud = s.hud.clone();
        if let Some(m) = &s.marks {
            self.marks = m.clone();
        }
        if let Some(b) = &s.busy {
            self.busy = b.clone();
        }
        if let Some(l) = &s.light {
            self.light = Some(l.clone());
        }
        if let Some(d) = s.digging {
            self.digging = d;
        }
        if let Some(f) = &s.first_person {
            self.first_person = f.clone();
        }
        if let Some(p) = &s.params {
            self.params = p.clone();
        }
        self.cutscene = s.cutscene.clone();
        if let Some(u) = &s.ui {
            self.ui = u.clone();
        }
        if let Some(d) = &s.dialogue {
            self.dialogue = (!d.name.is_empty()).then(|| d.clone());
        }
        if let Some(i) = &s.items {
            self.items = i.clone();
        }
        if let Some(q) = &s.quests {
            self.quests = q.clone();
        }
        if self.sounds.len() < 256 {
            self.sounds.extend(s.sounds.iter().cloned());
        }
        if self.effects.len() < 128 {
            self.effects.extend(s.effects.iter().cloned());
        }
        self.stats.entities_seen = s.entities.len();
        // Server clock: tick time minus arrival, smoothed.
        let est = s.tick as f64 * DT - now;
        self.clock = Some(match self.clock {
            None => est,
            Some(c) if est > c => c + (est - c) * 0.2,
            Some(c) => c + (est - c) * 0.05,
        });
        while self.pending.front().is_some_and(|i| i.seq <= s.ack) {
            self.pending.pop_front();
        }
        if let (Some(you), Some(w)) = (s.you, self.world.as_mut()) {
            self.base = (s.tick, s.ack);
            let mut st = you;
            for (k, i) in self.pending.iter().enumerate() {
                let tick = s.tick + 1 + k as u64;
                st = predict(w, &self.params, &self.known, &self.tracks, &st, i, tick);
            }
            self.predicted_tick = s.tick + self.pending.len() as u64;
            let diff = self.predicted.pos() - st.pos();
            let d = diff.length();
            // The first state places the character: not a correction.
            if d > 1e-6 && self.placed {
                self.stats.corrections += 1;
                self.stats.last_correction_m = d;
                self.error = if d < SNAP_ERROR { self.error + diff } else { DVec3::ZERO };
            }
            self.predicted = st;
            self.placed = true;
        }
        self.stats.pending_inputs = self.pending.len();
        self.snaps.push_back((now, s));
        while self.snaps.len() > 32 {
            self.snaps.pop_front();
        }
    }

    /// Advance the client clock by `dt`: one input per tick (30 a second)
    /// is sent and predicted.
    pub fn update(&mut self, dt: f64, c: Controls) {
        self.refresh_world();
        self.look = (c.yaw_deg, c.pitch_deg);
        self.error *= (-dt * 12.0).exp();
        if !self.ready {
            return;
        }
        self.acc = (self.acc + dt).min(0.25);
        let mut jump = c.jump;
        // A small slack so frames of exactly one tick never round down to none.
        while self.acc >= DT - 1e-9 {
            self.acc = (self.acc - DT).max(0.0);
            let input = Input::new(self.next_seq, c.dir_xz, c.yaw_deg, c.pitch_deg, jump, c.run).holding(c.primary, c.secondary);
            jump = false;
            self.next_seq += 1;
            // The tick the server will apply it on, if inputs keep
            // arriving one a tick.
            self.predicted_tick = self.base.0 + input.seq.saturating_sub(self.base.1) as u64;
            if let Some(w) = self.world.as_mut() {
                self.predicted = predict(
                    w,
                    &self.params,
                    &self.known,
                    &self.tracks,
                    &self.predicted,
                    &input,
                    self.predicted_tick,
                );
            }
            self.pending.push_back(input);
            while self.pending.len() > 90 {
                self.pending.pop_front();
            }
            self.out.push(ClientMsg::Input(input));
            if let Some(p) = self.pointer_wait.take() {
                self.pointer_last = Some(p.clone());
                self.out.push(ClientMsg::Pointer(p));
            }
        }
    }

    /// Where the player's feet are drawn (prediction plus blended error).
    pub fn feet(&self) -> DVec3 {
        self.predicted.pos() + self.error
    }

    pub fn eye(&self) -> DVec3 {
        self.feet() + DVec3::Y * self.params.eye_height
    }

    /// Where the camera is: the eyes, or behind them in third person
    /// (`game.set_camera`), pulled in before a wall comes between.
    pub fn camera_pos(&mut self) -> DVec3 {
        let cam = &self.first_person.camera;
        if let Some(at) = cam.at {
            return DVec3::from_array(at);
        }
        let eye = self.eye();
        if !cam.third_person {
            return eye;
        }
        let (yaw, pitch) = cam.fixed_look(self.look, eye).unwrap_or(self.look);
        let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
        let fwd = DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
        let want = cam.wanted(eye, fwd);
        let Some(w) = self.world.as_mut() else { return want };
        camera_clear(w, eye, want)
    }

    /// Which way the camera looks when the game fixes it (`game.set_camera`
    /// pitch, yaw or look_at), degrees (yaw, pitch); None: where the
    /// player looks.
    pub fn camera_look(&mut self) -> Option<(f64, f64)> {
        let pos = self.camera_pos();
        self.first_person.camera.fixed_look(self.look, pos)
    }

    /// Changes to the game-made controls held: each control that went
    /// down or up is sent once.
    pub fn hold_controls(&mut self, held: &std::collections::BTreeSet<String>) {
        for n in held.difference(&self.held_sent) {
            self.out.push(ClientMsg::Control {
                name: n.clone(),
                down: true,
            });
        }
        for n in self.held_sent.difference(held) {
            self.out.push(ClientMsg::Control {
                name: n.clone(),
                down: false,
            });
        }
        self.held_sent = held.clone();
    }

    /// Press (true) or let go of (false) one game-made control.
    pub fn control(&mut self, name: &str, down: bool) {
        let mut held = self.held_sent.clone();
        if down {
            held.insert(name.to_string());
        } else {
            held.remove(name);
        }
        self.hold_controls(&held);
    }

    /// The own player as others see it, where the prediction has it (for
    /// drawing it in third person).
    pub fn own_view(&self) -> Option<crate::proto::EntityView> {
        let mut v = self.snaps.back()?.1.entities.iter().find(|e| e.id == self.entity)?.clone();
        v.pos = self.feet().to_array();
        v.yaw = self.look.0;
        v.pitch = self.look.1;
        Some(v)
    }

    /// Everyone else, interpolated at `now - INTERP_DELAY` on the server's
    /// clock. Own player excluded.
    pub fn view(&self, now: f64) -> Vec<EntityView> {
        let Some(clock) = self.clock else {
            return Vec::new();
        };
        let t = now + clock - INTERP_DELAY;
        let n = self.snaps.len();
        if n == 0 {
            return Vec::new();
        }
        let tick_t = |s: &State| s.tick as f64 * DT;
        // The pair around t, or the newest one.
        let mut pair = None;
        for i in (1..n).rev() {
            let (a, b) = (&self.snaps[i - 1].1, &self.snaps[i].1);
            if tick_t(a) <= t && t <= tick_t(b) {
                pair = Some((a, b));
                break;
            }
        }
        let own = self.entity;
        // Platforms are drawn where the own player's prediction has
        // them (ahead of the updates, not behind), so the player stands
        // still on one that carries them.
        let ride = |mut v: EntityView| {
            if let Some(tr) = self.tracks.get(&v.id) {
                v.pos = tr.at(self.predicted_tick as f64 - 1.0).to_array();
            }
            v
        };
        // Projectiles are not sent as they move: they are drawn on the
        // curve their launch gives.
        let fly = |mut v: EntityView| {
            if let Some(f) = &v.flight {
                (v.pos, v.yaw, v.pitch) = f.at(v.pos, t);
            }
            v
        };
        match pair {
            None => {
                let newest = &self.snaps[n - 1].1;
                let oldest = &self.snaps[0].1;
                let s = if t < tick_t(oldest) { oldest } else { newest };
                s.entities.iter().filter(|e| e.id != own).cloned().map(fly).map(ride).collect()
            }
            Some((a, b)) => {
                let span = tick_t(b) - tick_t(a);
                let f = if span > 0.0 { (t - tick_t(a)) / span } else { 1.0 };
                b.entities
                    .iter()
                    .filter(|e| e.id != own)
                    .map(
                        |eb| match a.entities.binary_search_by_key(&eb.id, |x| x.id).ok().map(|i| &a.entities[i]) {
                            Some(ea) if eb.flight.is_none() => {
                                let mut v = eb.clone();
                                for k in 0..3 {
                                    v.pos[k] = ea.pos[k] + (eb.pos[k] - ea.pos[k]) * f;
                                }
                                let dy = (eb.yaw - ea.yaw + 540.0).rem_euclid(360.0) - 180.0;
                                v.yaw = ea.yaw + dy * f;
                                v.pitch = ea.pitch + (eb.pitch - ea.pitch) * f;
                                v
                            }
                            _ => fly(eb.clone()),
                        },
                    )
                    .map(ride)
                    .collect()
            }
        }
    }

    /// Server game time (seconds) that `view(now)` shows.
    pub fn view_time(&self, now: f64) -> Option<f64> {
        Some(now + self.clock? - INTERP_DELAY)
    }

    /// The last direction the player looked (degrees).
    pub fn look(&self) -> (f64, f64) {
        self.look
    }
}

/// One predicted step of the own character on server tick `tick`: as
/// the server does it, platforms first carry the character, then the
/// input moves it in a world where their boxes are solid.
fn predict(
    w: &mut SimWorld,
    params: &CharacterParams,
    known: &std::collections::HashMap<u32, EntityView>,
    tracks: &BTreeMap<u32, Track>,
    st: &CharacterState,
    input: &Input,
    tick: u64,
) -> CharacterState {
    if tracks.is_empty() {
        return controller::step(w, params, st, input);
    }
    // The server steps with the boxes as they were after the tick
    // before, and carries by their move during it.
    let (mut moved, mut boxes) = (Vec::new(), Vec::new());
    for (id, t) in tracks {
        let Some(size) = known.get(id).and_then(|e| e.size) else {
            continue;
        };
        let (old, new) = (t.zone(size, tick as f64 - 2.0), t.zone(size, tick as f64 - 1.0));
        if let Some(d) = platform::carries(&old, &new) {
            moved.push((old, new, d));
        }
        boxes.push(new);
    }
    let mut st = *st;
    platform::carry(&mut st, params, w.voxel_size(), &moved);
    let mut w = platform::WithBoxes { w, boxes: &boxes };
    controller::step(&mut w, params, &st, input)
}

/// A client connected over TCP.
pub struct GameClient {
    pub core: ClientCore,
    stream: TcpStream,
    rx: Receiver<(ServerMsg, Vec<u8>, usize)>,
    lost: Arc<AtomicBool>,
    bytes_in: Arc<AtomicU64>,
    pub addr: String,
}

impl GameClient {
    /// Connect and say hello; the world arrives with the first messages
    /// (call [`GameClient::poll`] until `core.ready`).
    pub fn connect(addr: &str, name: &str, key: &str, dir: &Path) -> Result<Self, String> {
        let sa = addr
            .to_socket_addrs()
            .map_err(|e| format!("{addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("{addr}: no address"))?;
        let stream = TcpStream::connect_timeout(&sa, Duration::from_secs(5)).map_err(|e| format!("cannot reach {addr}: {e}"))?;
        stream.set_nodelay(true).ok();
        let mut core = ClientCore::new(dir, name);
        core.hello(key);
        let (tx, rx) = crossbeam_channel::unbounded();
        let lost = Arc::new(AtomicBool::new(false));
        let bytes_in = Arc::new(AtomicU64::new(0));
        {
            let read = stream.try_clone().map_err(|e| e.to_string())?;
            let (lost, bytes_in) = (lost.clone(), bytes_in.clone());
            std::thread::Builder::new()
                .name("game-client-read".into())
                .spawn(move || {
                    let mut r = BufReader::new(read);
                    let mut decoder = compact::Decoder::default();
                    loop {
                        match decoder.read(&mut r) {
                            Ok((m, b, n)) => {
                                bytes_in.fetch_add(n as u64, Ordering::Relaxed);
                                if tx.send((m, b, n)).is_err() {
                                    break;
                                }
                            }
                            Err(_) => {
                                lost.store(true, Ordering::Relaxed);
                                break;
                            }
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        let mut c = Self {
            core,
            stream,
            rx,
            lost,
            bytes_in,
            addr: addr.into(),
        };
        c.flush()?;
        Ok(c)
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Handle what arrived, then send what the core queued. Errors are
    /// for the log; a refusal or a lost connection also sets `lost`.
    pub fn poll(&mut self, now: f64) -> Vec<String> {
        let mut errors = Vec::new();
        for (m, b, _) in self.rx.try_iter().collect::<Vec<_>>() {
            let refused = matches!(m, ServerMsg::Refused { .. });
            if let Err(e) = self.core.receive(m, b, now) {
                errors.push(e);
                if refused {
                    self.lost.store(true, Ordering::Relaxed);
                }
            }
        }
        self.core.stats.bytes_in = self.bytes_in.load(Ordering::Relaxed);
        if let Err(e) = self.flush() {
            errors.push(e);
        }
        errors
    }

    fn flush(&mut self) -> Result<(), String> {
        // One write for all that is waiting: fewer packets.
        let mut buf = Vec::new();
        for m in self.core.take_out() {
            buf.extend(compact::encode_client(&m).map_err(|e| e.to_string())?);
        }
        if buf.is_empty() {
            return Ok(());
        }
        if let Err(e) = self.stream.write_all(&buf).and_then(|_| self.stream.flush()) {
            self.lost.store(true, Ordering::Relaxed);
            return Err(format!("lost the connection: {e}"));
        }
        self.core.stats.bytes_out += buf.len() as u64;
        Ok(())
    }

    pub fn close(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl Drop for GameClient {
    fn drop(&mut self) {
        self.close();
    }
}

/// The furthest point from `eye` towards `want` a small camera box gets
/// before a solid voxel (a little short of it).
pub fn camera_clear(w: &mut dyn VoxelWorld, eye: DVec3, want: DVec3) -> DVec3 {
    let d = want - eye;
    let len = d.length();
    if len < 1e-6 {
        return eye;
    }
    let dir = d / len;
    let r = 0.15;
    let steps = (len / 0.05).ceil() as usize;
    let mut last = eye;
    for i in 1..=steps {
        let p = eye + dir * (len * i as f64 / steps as f64);
        if voxel_sim::collide::overlaps_solid(w, &voxel_sim::collide::Aabb::new(p - DVec3::splat(r), p + DVec3::splat(r))) {
            return last;
        }
        last = p;
    }
    want
}
