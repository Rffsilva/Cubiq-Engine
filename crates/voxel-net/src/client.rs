//! A game client: a replica of the server's world, its own player
//! predicted at once, everyone else shown slightly in the past and
//! interpolated between server updates.

use std::collections::{BTreeMap, VecDeque};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::Receiver;
use glam::DVec3;
use voxel_api::session::entities::SimWorld;
use voxel_api::{Event, Session, SessionConfig};
use voxel_sim::{CharacterParams, CharacterState, DT, Input, VoxelWorld, controller, platform};

use crate::fast::{self, Fast};
use crate::fetch::{self, Progress};
use crate::files;
use crate::platforms::Track;
use crate::proto::{Action, ClientMsg, EntityView, ServerMsg, State};
use crate::{VERSION, compact, quic, wire};

/// Others are drawn this far in the past, seconds, so there is nearly
/// always a server update on both sides of the moment shown.
/// On a connection that loses or delays packets it grows, up to
/// [`MAX_INTERP_DELAY`].
pub const INTERP_DELAY: f64 = 0.1;
pub const MAX_INTERP_DELAY: f64 = 0.35;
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
    /// Swim down.
    pub dive: bool,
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
    /// The longest wait for news from the server so far, milliseconds.
    pub longest_gap_ms: f64,
}

/// The entities as they were on a server tick, in order of id.
struct Snap {
    /// When it arrived, by the client's clock.
    at: f64,
    tick: u64,
    entities: Vec<EntityView>,
}

pub struct ClientCore {
    pub session: Session,
    dir: PathBuf,
    /// Other folders that hold files of the same game (see [`crate::fetch`]).
    others: Vec<PathBuf>,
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
    /// Where the prediction had the feet one tick before `predicted`: the
    /// window draws between the two, so moving is as smooth as the frames.
    prev_pos: DVec3,
    /// The camera as the window shows it this frame (see
    /// [`ClientCore::drawn_camera`]).
    shown: ShownCamera,
    /// The places a script put the camera (`game.set_camera{at}`), with the
    /// tick each was heard on: a camera the script moves every tick is
    /// drawn between them, as other entities are (dev team issue #279).
    cam_track: VecDeque<CamSample>,
    pending: VecDeque<Input>,
    next_seq: u32,
    /// Time the server already went on for, without this client's inputs
    /// (see `arrived`): left out of the next updates.
    used_time: f64,
    acc: f64,
    world: Option<SimWorld>,
    events: Receiver<Event>,
    world_dirty: bool,
    snaps: VecDeque<Snap>,
    /// How far in the past others are drawn, seconds.
    delay: f64,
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
    /// Pictures scripts paint for this player (`game.canvas`), by name.
    pub canvases: std::collections::BTreeMap<String, crate::canvas::Shown>,
    /// Long jobs the game says it is doing (`game.busy`, `game.job`).
    pub busy: Vec<crate::proto::BusyLine>,
    /// Looping sounds this player hears (`game.loop`).
    pub loops: Vec<crate::loops::LoopView>,
    /// Slow motion now (`game.time_scale`); see [`ClientCore::time_scale_for`].
    pub slows: voxel_sim::Slows,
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
    /// What this player's screen set itself (its page, tabs, switches), for
    /// clients without a window. Empty again when another screen shows.
    pub ui_own: (Option<String>, std::collections::BTreeMap<String, serde_json::Value>),
    /// What the player plays with.
    pub device: crate::pad::Device,
    /// Where a controller stands on such a screen, or in a conversation.
    pub pad_at: crate::padmenu::PadAt,
    /// The conversation the server has this player in.
    pub dialogue: Option<crate::proto::DialogueView>,
    /// The items this player holds (name: count).
    pub items: std::collections::BTreeMap<String, u32>,
    /// What slots show for the items ([`ClientCore::item_picture`]).
    pictures: std::sync::Mutex<std::collections::HashMap<String, String>>,
    /// The quests this player has started (active first).
    pub quests: Vec<crate::proto::QuestView>,
    /// Sounds the server asked for, oldest first (the game takes them).
    pub sounds: Vec<crate::proto::SoundCue>,
    /// Effects the server asked for, oldest first (the game takes them).
    pub effects: Vec<crate::proto::EffectCue>,
    /// Flare effects that started and stopped, oldest first (the game
    /// takes them).
    pub flares: Vec<voxel_api::flare_run::Cue>,
    pub flare_stops: Vec<voxel_api::flare_run::Stop>,
    /// The sets of effects entities' movements start, when they changed
    /// (the game takes them).
    pub flare_sets: Option<Vec<voxel_api::flare_run::SetOn>>,
    /// (from, text), newest last.
    pub messages: Vec<(String, String)>,
    /// How many messages ever came (old ones leave `messages`).
    pub messages_got: usize,
    pub stats: ClientStats,
    out: Vec<ClientMsg>,
    look: (f64, f64),
    /// Where the seat faced when [`ClientCore::seat_turn`] was last asked.
    seat_yaw: Option<f64>,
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

    /// What the renderer draws for [`Self::light_at`], part of the way
    /// there while a look fades in.
    pub fn light_params_at(&self, now: f64) -> Option<voxel_api::ApiResult<voxel_api::lighting::LightParams>> {
        let c = self.light.as_ref()?;
        Some(c.params_at(now + self.clock.unwrap_or(c.tick as f64 * DT)))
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
            others: Vec::new(),
            name: name.into(),
            server_name: String::new(),
            player: 0,
            entity: 0,
            params: CharacterParams::default(),
            ready: false,
            world_name: String::new(),
            predicted: CharacterState::default(),
            error: DVec3::ZERO,
            prev_pos: DVec3::ZERO,
            shown: ShownCamera::default(),
            cam_track: VecDeque::new(),
            pending: VecDeque::new(),
            next_seq: 1,
            used_time: 0.0,
            acc: 0.0,
            world: None,
            events,
            world_dirty: false,
            snaps: VecDeque::new(),
            delay: INTERP_DELAY,
            placed: false,
            known: Default::default(),
            clock: None,
            tracks: BTreeMap::new(),
            base: (0, 0),
            predicted_tick: 0,
            spawn_yaw: None,
            sounds: Vec::new(),
            effects: Vec::new(),
            flares: Vec::new(),
            flare_stops: Vec::new(),
            flare_sets: None,
            hud: None,
            light: None,
            marks: Vec::new(),
            canvases: Default::default(),
            busy: Vec::new(),
            loops: Vec::new(),
            slows: Default::default(),
            digging: true,
            first_person: Default::default(),
            held_sent: Default::default(),
            pointer_last: None,
            pointer_wait: None,
            cutscene: None,
            ui: Default::default(),
            ui_own: Default::default(),
            device: Default::default(),
            pad_at: Default::default(),
            dialogue: None,
            items: Default::default(),
            quests: Vec::new(),
            pictures: Default::default(),
            messages: Vec::new(),
            messages_got: 0,
            stats: ClientStats::default(),
            out: Vec::new(),
            look: (0.0, 0.0),
            seat_yaw: None,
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
    /// the project's screen "inventory" when it has one, else the engine's
    /// own in the game's look.
    pub fn inventory_layout(&self) -> voxel_ui::Layout {
        self.session.engine_screen(crate::quests::INVENTORY_SCREEN)
    }

    /// The conversation the player is in as the screen "dialogue" shows it:
    /// `who`, `line` and `answers`, on top of the game's own values.
    pub fn dialogue_values(&self) -> Option<std::collections::BTreeMap<String, serde_json::Value>> {
        let d = self.dialogue.as_ref()?;
        let mut v = self.ui.values.clone();
        v.insert("who".into(), d.speaker.clone().into());
        v.insert("line".into(), d.text.clone().into());
        v.insert("answers".into(), d.choices.clone().into());
        Some(v)
    }

    /// The picture a slot shows for an item: its prefab or library thing,
    /// else the icon of that name, else a parcel.
    fn item_picture(&self, name: &str) -> String {
        let mut known = self.pictures.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = known.get(name) {
            return p.clone();
        }
        let has = self.session.item_icon(name, 16).is_ok() || voxel_ui::glass::lang::font::icon(name).is_some();
        let p = if has { name } else { "package" }.to_string();
        known.insert(name.to_string(), p.clone());
        p
    }

    /// The values the inventory screen shows now (see
    /// [`crate::quests::inventory_values`]).
    pub fn inventory_values(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        let f = &self.first_person;
        // In a menu a controller's buttons do other things: "back" closes it.
        let closes = if self.device.is_pad() { "menu_back" } else { "inventory" };
        let key = crate::pad::prompt(closes, self.device, &f.keys, &f.pad);
        crate::quests::inventory_values(&self.items, &self.quests, &self.ui.values, &key, &|n| self.item_picture(n))
    }

    /// The values the player's screen shows: the game's and its own.
    pub fn ui_values(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        let mut v = self.ui.values.clone();
        if self.ui_own.0 == self.ui.screen {
            v.extend(self.ui_own.1.clone());
        }
        v
    }

    /// Click something on a screen no window shows: pages turn, switches
    /// switch, and the game is told.
    pub fn ui_press(&mut self, element: &str, right: bool, shift: bool) {
        let screen = self.ui.screen.clone();
        let layout = screen.as_ref().and_then(|n| self.session.ui_get(n).ok());
        let Some(g) = layout.and_then(|l| l.glass) else {
            return self.ui_click(element, right, shift);
        };
        if self.ui_own.0 != screen {
            self.ui_own = (screen, Default::default());
        }
        for d in g.click(&self.ui.values, &mut self.ui_own.1, element) {
            match d {
                voxel_ui::glass::lang::Deed::Click(id) => self.ui_click(&id, right, shift),
                voxel_ui::glass::lang::Deed::Change(id, v) => self.ui_input(&id, &voxel_ui::glass::told(&v)),
            }
        }
    }

    /// Type into an input of such a screen, or set a slider or switch.
    pub fn ui_type(&mut self, element: &str, text: &str) {
        let screen = self.ui.screen.clone();
        if let Some(g) = screen.as_ref().and_then(|n| self.session.ui_get(n).ok()?.glass) {
            if self.ui_own.0 != screen {
                self.ui_own = (screen, Default::default());
            }
            g.set(&mut self.ui_own.1, element, text);
        }
        self.ui_input(element, text);
    }

    /// Click a button or slot of the game screen.
    pub fn ui_click(&mut self, element: &str, right: bool, shift: bool) {
        self.out.push(ClientMsg::UiClick {
            element: element.into(),
            right,
            shift,
        });
    }

    /// Send what was typed into an input of the game screen.
    pub fn ui_input(&mut self, element: &str, text: &str) {
        self.out.push(ClientMsg::UiInput {
            element: element.into(),
            text: text.into(),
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
            ServerMsg::Snapshot { world, files, held, .. } => {
                self.session.close();
                let named = held
                    .iter()
                    .map(|(i, h)| Some((files.get(*i as usize)?.0.clone(), files::unhex(h)?)));
                let held = named.collect::<Option<_>>().ok_or("the snapshot names files it does not have")?;
                if let Err(e) = files::write_copy_held(&self.dir, &self.server_name, &files, &blob, &held, &self.others) {
                    if e.starts_with(files::NOT_HELD) {
                        self.out.push(ClientMsg::ResyncAll);
                        return Err(format!("{e}; asking for all of them"));
                    }
                    return Err(e);
                }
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

    /// A whole state, as the server's core makes it.
    fn on_state(&mut self, mut s: State, now: f64) {
        let places = std::mem::take(&mut s.moves);
        let turns = std::mem::take(&mut s.turns);
        let (tick, you) = (s.tick, s.you.take().map(|y| (s.ack, y)));
        self.on_world(s);
        for m in places {
            if let Some(k) = self.known.get_mut(&(m[0] as u32)) {
                k.pos = [m[1], m[2], m[3]];
                k.yaw = m[4];
                k.pitch = m[5];
            }
        }
        for t in turns {
            if let Some(k) = self.known.get_mut(&(t[0] as u32)) {
                k.rot = Some([t[1], t[2], t[3], t[4]]);
            }
        }
        self.arrived(tick, you, now);
    }

    /// Where things are, from a datagram. They may come late and in any
    /// order; the places in them are the newest known.
    pub fn on_fast(&mut self, f: Fast, now: f64) {
        for (id, p) in &f.places {
            if let Some(k) = self.known.get_mut(id) {
                fast::set_place(k, p);
            }
        }
        self.arrived(f.tick, f.you, now);
    }

    /// The parts of a state that come over the reliable stream: what there
    /// is, texts, screens, sounds.
    pub fn on_world(&mut self, mut s: State) {
        self.refresh_world();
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
        self.hud = s.hud.clone();
        if let Some(m) = &s.marks {
            self.marks = m.clone();
        }
        crate::canvas::apply(&mut self.canvases, &s.canvases);
        if let Some(b) = &s.busy {
            self.busy = b.clone();
        }
        if let Some(l) = &s.loops {
            self.loops = l.clone();
        }
        if let Some(t) = &s.time {
            self.slows.list = t.clone();
            self.slows.changes += 1;
        }
        if let Some(l) = &s.light {
            self.light = Some(l.clone());
        }
        if let Some(d) = s.digging {
            self.digging = d;
        }
        if let Some(f) = &s.first_person {
            self.first_person = f.clone();
            self.track_camera(s.tick);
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
        // A window that never takes them (a bot without eyes) forgets the
        // oldest.
        self.flares.append(&mut s.flares);
        self.flare_stops.append(&mut s.flare_stops);
        let over = self.flares.len().saturating_sub(2048);
        self.flares.drain(..over);
        let over = self.flare_stops.len().saturating_sub(2048);
        self.flare_stops.drain(..over);
        if let Some(sets) = s.flare_sets.take() {
            self.flare_sets = Some(sets);
        }
    }

    /// The state of `tick` is known now, with this client's character
    /// after input `you.0`: set the clock, correct the prediction, keep it
    /// for drawing.
    fn arrived(&mut self, tick: u64, you: Option<(u32, CharacterState)>, now: f64) {
        self.refresh_world();
        let mut went_on = false;
        if let Some((ack, _)) = you {
            while self.pending.front().is_some_and(|i| i.seq <= ack) {
                self.pending.pop_front();
            }
            // The server went on without inputs this client had not made
            // yet (its window stood still): those numbers, and the time
            // they stand for, are used up.
            if ack >= self.next_seq {
                self.used_time += f64::from(ack + 1 - self.next_seq) * DT;
                self.next_seq = ack + 1;
                went_on = true;
            }
        }
        if let (Some((ack, you)), Some(w)) = (you, self.world.as_mut())
            && (tick > self.base.0 || !self.placed)
        {
            self.base = (tick, ack);
            let mut st = you;
            for (k, i) in self.pending.iter().enumerate() {
                st = predict(w, &self.params, &self.known, &self.tracks, &st, i, tick + 1 + k as u64);
            }
            self.predicted_tick = tick + self.pending.len() as u64;
            let diff = self.predicted.pos() - st.pos();
            let d = diff.length();
            // The tick before moves with the correction; the first state
            // has no tick before.
            self.prev_pos = if self.placed { self.prev_pos - diff } else { st.pos() };
            // The first state places the character: not a correction. Nor
            // is it one when what the player sits on carries it along (the
            // seat is drawn, not the prediction), or when the server went
            // on for this client while its window stood still: that is
            // where it is now.
            if went_on {
                self.prev_pos = self.predicted.pos();
            } else if d > 1e-6 && self.placed {
                if self.params.seat.is_none() {
                    self.stats.corrections += 1;
                    self.stats.last_correction_m = d;
                }
                self.error = if d < SNAP_ERROR { self.error + diff } else { DVec3::ZERO };
            }
            self.predicted = st;
            self.placed = true;
        }
        self.stats.pending_inputs = self.pending.len();
        let last = self.snaps.back().map(|s| (s.at, s.tick));
        if last.is_some_and(|(_, t)| tick < t) {
            return; // late: a newer one is shown already
        }
        // A list in order of id.
        let mut entities: Vec<EntityView> = self.known.values().cloned().collect();
        entities.sort_by_key(|e| e.id);
        self.stats.entities_seen = entities.len();
        if let Some(s) = self.snaps.back_mut()
            && s.tick == tick
        {
            // Another part of the same state.
            s.entities = entities;
            return;
        }
        // Server clock: tick time minus arrival, smoothed.
        let est = tick as f64 * DT - now;
        let clock = match self.clock {
            None => est,
            Some(c) if est > c => c + (est - c) * 0.2,
            Some(c) => c + (est - c) * 0.05,
        };
        self.clock = Some(clock);
        if let Some((at, t)) = last {
            self.stats.longest_gap_ms = self.stats.longest_gap_ms.max((now - at) * 1000.0);
            // Until now others could only be drawn as they were on tick
            // `t`: that far in the past they must be shown to keep moving.
            // Falls back slowly when the connection gets better.
            let need = (now + clock - t as f64 * DT + 0.005).clamp(INTERP_DELAY, MAX_INTERP_DELAY);
            self.delay = need.max(self.delay - (now - at).max(0.0) * 0.01);
        }
        self.snaps.push_back(Snap { at: now, tick, entities });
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
        let used = self.used_time.min(dt);
        self.used_time -= used;
        self.acc = (self.acc + dt - used).min(0.25);
        // Paused by the game: inputs still go out (the server answers
        // them) but nobody walks, and the server's place stands.
        let paused = self.first_person.paused;
        let c = if paused {
            Controls {
                dir_xz: [0.0, 0.0],
                jump: false,
                run: false,
                dive: false,
                ..c
            }
        } else {
            c
        };
        let mut jump = c.jump;
        // A swimmer goes where the player looks, unless the game holds the
        // camera at an angle of its own.
        let cam = &self.first_person.camera;
        let look_swims = cam.pitch.is_none() && cam.look_at.is_none();
        // A small slack so frames of exactly one tick never round down to none.
        while self.acc >= DT - 1e-9 {
            self.acc = (self.acc - DT).max(0.0);
            let input = Input::new(self.next_seq, c.dir_xz, c.yaw_deg, c.pitch_deg, jump, c.run)
                .holding(c.primary, c.secondary)
                .diving(c.dive, look_swims);
            jump = false;
            self.next_seq += 1;
            // The tick the server will apply it on, if inputs keep
            // arriving one a tick.
            self.predicted_tick = self.base.0 + input.seq.saturating_sub(self.base.1) as u64;
            self.prev_pos = self.predicted.pos();
            if let Some(w) = self.world.as_mut().filter(|_| !paused) {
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

    /// A character standing at `feet` (`height` metres tall, else the
    /// player's): is it deep enough in water to swim, are its eyes under,
    /// and is there ground right under its feet?
    pub fn water_at(&mut self, feet: DVec3, height: Option<f64>) -> (bool, bool, bool) {
        let mut p = self.params.clone();
        if let Some(h) = height.filter(|h| *h > 0.0) {
            p.eye_height *= h / p.height.max(1e-6);
            p.height = h;
        }
        let Some(w) = self.world.as_mut() else {
            return Default::default();
        };
        let wet = controller::submerged(w, &p, feet);
        if wet < controller::SWIM_DEPTH {
            return Default::default();
        }
        let below = (feet - DVec3::Y * 0.05) / w.voxel_size();
        (true, controller::head_under(&p, wet), w.solid(below.floor().as_ivec3()))
    }

    /// Where the player's feet are (prediction plus blended error), at the
    /// last predicted tick.
    pub fn feet(&self) -> DVec3 {
        self.predicted.pos() + self.error
    }

    /// Where the window draws the feet this frame: between the last two
    /// predicted ticks by the time since the last one, so a character
    /// moving at 6 m/s moves a little every frame instead of 20 cm every
    /// other frame (dev team issue #136). One tick behind [`Self::feet`].
    pub fn drawn_feet(&self) -> DVec3 {
        let a = (self.acc / DT).clamp(0.0, 1.0);
        self.prev_pos.lerp(self.predicted.pos(), a) + self.error
    }

    /// The eyes where the window draws them (see [`Self::drawn_feet`]).
    pub fn drawn_eye(&self) -> DVec3 {
        self.drawn_feet() + DVec3::Y * self.params.eye_height
    }

    /// The camera as the window shows it this frame: from the drawn eyes;
    /// a change of the game's camera settings eases in over
    /// `CameraView::ease` (one tick by default); a camera a wall pulled in
    /// lets out again gradually. `now`: the frame's time, seconds.
    pub fn drawn_camera(&mut self, now: f64) -> DrawnCamera {
        let dt = self.shown.at.map_or(0.0, |t| (now - t).clamp(0.0, 0.25));
        self.shown.at = Some(now);
        let mut cam = self.first_person.camera.clone();
        // A camera the script moves every tick: drawn between the places
        // heard, and those moves are not eased one by one.
        let tracked = cam.ease.is_none_or(|e| e <= 0.0).then(|| self.tracked_camera(now)).flatten();
        let mut key = cam.clone();
        if let Some((at, look_at)) = tracked {
            cam.at = Some(at.to_array());
            cam.look_at = look_at.map(|l| l.to_array());
            (key.at, key.look_at) = (None, None);
        }
        let seated = self.seat(now).zip(self.params.seat);
        let eye = seated.map_or_else(|| self.drawn_eye(), |((at, _), s)| at + DVec3::Y * s.eye);
        let mut pos = match cam.at {
            Some(at) => DVec3::from_array(at),
            None => eye,
        };
        if cam.at.is_none() && cam.third_person {
            let (yaw, pitch) = cam.fixed_look(self.look, eye).unwrap_or(self.look);
            let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
            let fwd = DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
            let want = cam.wanted(eye, fwd);
            let clear = match self.world.as_mut().filter(|_| !cam.through_walls) {
                Some(w) => camera_clear(w, eye, want),
                None => want,
            };
            // In at once before a wall; out again gradually.
            let free = clear.distance(eye);
            let out = match self.shown.out {
                Some(o) if o < free => o + (free - o) * (1.0 - (-dt * CAMERA_OUT_RATE).exp()),
                _ => free,
            };
            self.shown.out = Some(out);
            pos = eye + (clear - eye).try_normalize().unwrap_or(DVec3::ZERO) * out;
        } else {
            self.shown.out = None;
        }
        let target = DrawnCamera {
            pos,
            look: cam.fixed_look(self.look, pos),
            fov: cam.fov,
            tilt: cam.tilt,
        };
        // The game changed the camera: ease from what was shown.
        if self.shown.view.as_ref() != Some(&key) {
            let had = self.shown.view.is_some();
            self.shown.view = Some(key.clone());
            self.shown.from = had.then(|| self.shown.last.clone()).flatten();
            self.shown.t = 0.0;
        }
        self.shown.t += dt;
        let ease = cam.ease.unwrap_or(DT).max(1e-6);
        let out = match &self.shown.from {
            Some(from) if self.shown.t < ease => {
                let s = self.shown.t / ease;
                from.toward(&target, s * s * (3.0 - 2.0 * s), self.look)
            }
            _ => target,
        };
        self.shown.last = Some(out.clone());
        self.shake(out, now)
    }

    /// Remember where the game put the camera, heard on server tick `tick`.
    fn track_camera(&mut self, tick: u64) {
        let cam = &self.first_person.camera;
        let Some(at) = cam.at else {
            self.cam_track.clear();
            return;
        };
        let look_at = cam.look_at.map(DVec3::from_array);
        // A pause between moves (or a cut): start again from here.
        if self
            .cam_track
            .back()
            .is_some_and(|b| tick < b.tick || tick - b.tick > CAM_TRACK_GAP)
        {
            self.cam_track.clear();
        }
        if self.cam_track.back().is_some_and(|b| b.tick == tick) {
            self.cam_track.pop_back();
        }
        self.cam_track.push_back(CamSample {
            tick,
            at: DVec3::from_array(at),
            look_at,
        });
        while self.cam_track.len() > 16 {
            self.cam_track.pop_front();
        }
    }

    /// Where a camera the script keeps moving is drawn at `now`: between
    /// the two places heard round the time other entities are drawn at
    /// ([`INTERP_DELAY`] in the past), so it moves as smoothly as they do.
    /// None: it is not moving (fewer than two places heard lately).
    fn tracked_camera(&self, now: f64) -> Option<(DVec3, Option<DVec3>)> {
        let clock = self.clock?;
        let n = self.cam_track.len();
        if n < 2 {
            return None;
        }
        let t = now + clock - self.delay;
        let tick_t = |s: &CamSample| s.tick as f64 * DT;
        let newest = &self.cam_track[n - 1];
        // Heard nothing new for a while: it stands where it was put.
        if t - tick_t(newest) > CAM_TRACK_GAP as f64 * DT {
            return None;
        }
        for i in (1..n).rev() {
            let (a, b) = (&self.cam_track[i - 1], &self.cam_track[i]);
            if tick_t(a) <= t && t <= tick_t(b) {
                let span = tick_t(b) - tick_t(a);
                let f = if span > 0.0 { (t - tick_t(a)) / span } else { 1.0 };
                let look_at = match (a.look_at, b.look_at) {
                    (Some(x), Some(y)) => Some(x.lerp(y, f)),
                    (_, y) => y,
                };
                return Some((a.at.lerp(b.at, f), look_at));
            }
        }
        let s = if t < tick_t(&self.cam_track[0]) {
            &self.cam_track[0]
        } else {
            newest
        };
        Some((s.at, s.look_at))
    }

    /// The camera with the game's shakes (`game.shake`) on it.
    fn shake(&mut self, mut cam: DrawnCamera, now: f64) -> DrawnCamera {
        let s = &mut self.shown;
        if s.shake != self.first_person.shake {
            s.shake = self.first_person.shake;
            match s.shake {
                Some(k) if k.strength > 0.0 => s.shakes.push((now, k)),
                _ => s.shakes.clear(),
            }
        }
        s.shakes.retain(|(began, k)| now - began < k.seconds);
        if s.shakes.is_empty() {
            return cam;
        }
        let mut sum = DVec3::ZERO;
        for (began, k) in &s.shakes {
            sum += DVec3::from_array(k.offset(now - began));
        }
        let (yaw, pitch) = cam.look.unwrap_or(self.look);
        let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
        let fwd = DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
        let right = DVec3::new(-yaw.sin(), 0.0, yaw.cos());
        let to = cam.pos + right * sum.x + right.cross(fwd) * sum.y;
        // Not through a wall.
        cam.pos = match self.world.as_mut() {
            Some(w) => camera_clear(w, cam.pos, to),
            None => to,
        };
        cam.tilt += sum.z;
        cam
    }

    pub fn eye(&self) -> DVec3 {
        self.feet() + DVec3::Y * self.params.eye_height
    }

    /// Where the camera is: the eyes, or behind them in third person
    /// (`game.set_camera`), pulled in before a wall comes between.
    pub fn camera_pos(&mut self) -> DVec3 {
        let eye = self.eye();
        let world = self.world.as_mut().map(|w| w as &mut dyn VoxelWorld);
        camera_place(&self.first_person.camera, eye, self.look, world)
    }

    /// Whether the player's own figure is drawn: the camera is outside it
    /// (third person, or a place the game chose) and walls have not pulled
    /// it into the figure's head ([`CameraView::hide_within`]).
    ///
    /// [`CameraView::hide_within`]: crate::proto::CameraView::hide_within
    pub fn own_figure_shown(&mut self) -> bool {
        let cam = &self.first_person.camera;
        if !cam.third_person && cam.at.is_none() {
            return false;
        }
        let near = cam.hide_within.unwrap_or(self.params.eye_height * 0.4);
        near <= 0.0 || self.camera_pos().distance(self.eye()) >= near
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

    /// Tell the game what the player plays with, when that changed.
    pub fn plays_with(&mut self, device: crate::pad::Device) {
        if self.device != device {
            self.device = device;
            self.out.push(ClientMsg::Device { device });
        }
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
    /// drawing it in third person). `now`: as for [`Self::view`].
    pub fn own_view(&self, now: f64) -> Option<crate::proto::EntityView> {
        let mut v = self.snaps.back()?.entities.iter().find(|e| e.id == self.entity)?.clone();
        // Its clip as it was at the time the clips are drawn at.
        if let Some(t) = self.view_time(now) {
            let mine = |s: &Snap| s.entities.iter().find(|e| e.id == self.entity).and_then(|e| e.anim.clone());
            v.anim = self.snaps.iter().rev().map(mine).find(|a| began(a, t)).flatten();
        }
        v.pos = self.drawn_feet().to_array();
        v.yaw = self.look.0;
        if self.params.seat.as_ref().is_some_and(|s| s.on == self.entity)
            && let Some(limp) = self.view_of(now, |id| id == self.entity).pop()
        {
            return Some(limp);
        }
        if let Some((at, turn)) = self.seat(now) {
            v.pos = at.to_array();
            v.yaw = voxel_sim::exact::heading(turn).0;
            v.pitch = self.look.1;
            return Some(v);
        }
        v.pitch = self.look.1;
        Some(v)
    }

    /// Where the seat of the own player is drawn and how it is turned, when
    /// it sits on something (`game.sit`). `now`: as for [`Self::view`].
    pub fn seat(&self, now: f64) -> Option<(DVec3, glam::DQuat)> {
        let s = self.params.seat.as_ref()?;
        let on = self.view_of(now, |id| id == s.on).pop()?;
        let turn = turn_of(&on);
        let at = DVec3::from_array(on.pos) + turn * DVec3::from_array(s.at);
        Some((at, turn * voxel_sim::exact::facing(s.yaw)))
    }

    /// Degrees the seat turned since this was asked last: the view turns
    /// with a vehicle.
    pub fn seat_turn(&mut self, now: f64) -> f64 {
        let turns = self.params.seat.as_ref().is_some_and(|s| s.turns);
        let yaw = self.seat(now).filter(|_| turns).map(|s| voxel_sim::exact::heading(s.1).0);
        let Some(is) = yaw else {
            self.seat_yaw = None;
            return 0.0;
        };
        // Getting in turns the view the way the seat faces.
        let was = self.seat_yaw.replace(is).unwrap_or(self.look.0);
        (is - was + 540.0).rem_euclid(360.0) - 180.0
    }

    /// What it sits on: how it faces, degrees, and how fast it goes that
    /// way, m/s, as last heard.
    pub fn driving(&self) -> Option<(f64, f64)> {
        let s = self.params.seat.as_ref().filter(|s| s.drives)?;
        let find = |n: &Snap| n.entities.iter().find(|e| e.id == s.on).cloned();
        let last = self.snaps.back()?;
        let now = find(last)?;
        let turn = turn_of(&now);
        let speed = self
            .snaps
            .iter()
            .rev()
            .nth(1)
            .and_then(|n| Some((n.tick, find(n)?)))
            .map_or(0.0, |(t, was)| {
                let far = DVec3::from_array(now.pos) - DVec3::from_array(was.pos);
                far.dot(turn * DVec3::X) / ((last.tick - t).max(1) as f64 * DT)
            });
        Some((voxel_sim::exact::heading(turn).0, speed))
    }

    /// Everyone else, interpolated a little in the past ([`INTERP_DELAY`], more on a
    /// bad connection) on the server's
    /// clock. Own player excluded.
    pub fn view(&self, now: f64) -> Vec<EntityView> {
        self.view_of(now, |id| id != self.entity)
    }

    fn view_of(&self, now: f64, whom: impl Fn(u32) -> bool) -> Vec<EntityView> {
        let Some(clock) = self.clock else {
            return Vec::new();
        };
        let t = now + clock - self.delay;
        let n = self.snaps.len();
        if n == 0 {
            return Vec::new();
        }
        let tick_t = |s: &Snap| s.tick as f64 * DT;
        // The pair around t, or the newest one.
        let mut pair = None;
        for i in (1..n).rev() {
            let (a, b) = (&self.snaps[i - 1], &self.snaps[i]);
            if tick_t(a) <= t && t <= tick_t(b) {
                pair = Some((a, b));
                break;
            }
        }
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
                let newest = &self.snaps[n - 1];
                let oldest = &self.snaps[0];
                let s = if t < tick_t(oldest) { oldest } else { newest };
                s.entities.iter().filter(|e| whom(e.id)).cloned().map(fly).map(ride).collect()
            }
            Some((a, b)) => {
                let span = tick_t(b) - tick_t(a);
                let f = if span > 0.0 { (t - tick_t(a)) / span } else { 1.0 };
                b.entities
                    .iter()
                    .filter(|e| whom(e.id))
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
                                if let (Some(b), Some(a)) = (&mut v.rot, ea.rot) {
                                    *b = voxel_sim::drawn::turn_between(a, *b, f);
                                }
                                if let (Some(b), Some(a)) = (&mut v.drawn, &ea.drawn) {
                                    b.between(a, f);
                                }
                                // A clip put on, held or let go in between.
                                if !began(&eb.anim, t) {
                                    v.anim = ea.anim.clone();
                                }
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

    /// How fast time runs, at local time `now`, for entity `id` (none: a
    /// sound or effect of no entity) at `pos`: 1 without slow motion
    /// (`game.time_scale`). Sounds play at this pitch and effects at this
    /// pace.
    pub fn time_scale_for(&self, now: f64, id: Option<u32>, pos: DVec3) -> f64 {
        if self.slows.is_empty() {
            return 1.0;
        }
        let tick = self.view_time(now).map_or(self.predicted_tick as f64, |t| t / DT);
        self.slows.scale_for_time(id, pos, tick)
    }

    /// Server game time (seconds) that `view(now)` shows.
    pub fn view_time(&self, now: f64) -> Option<f64> {
        Some(now + self.clock? - self.delay)
    }

    /// How far the ground is above `p` (below: less than 0), looked for
    /// `most` metres up and down: for the feet of figures.
    pub fn ground(&mut self, p: DVec3, most: f64) -> Option<f64> {
        voxel_api::session::act::ground(self.world.as_mut()?, p, most)
    }

    /// The last direction the player looked (degrees).
    pub fn look(&self) -> (f64, f64) {
        self.look
    }
}

/// How a thing is turned, leaning and all.
fn turn_of(e: &EntityView) -> glam::DQuat {
    let q = glam::DQuat::from_array;
    match (e.rot, e.drawn.as_ref().and_then(|d| d.lean)) {
        (Some(r), _) => q(r).normalize(),
        (None, Some(l)) => voxel_sim::exact::facing(e.yaw) * q(l).normalize(),
        _ => voxel_sim::exact::facing(e.yaw),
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

/// What the network thread got from the server.
enum Got {
    Msg(Box<ServerMsg>, Vec<u8>),
    Fast(Fast),
    /// The game's files did not get here: why.
    Broke(String),
}

/// A client connected to a server (see [`crate::quic`]).
pub struct GameClient {
    pub core: ClientCore,
    conn: quinn::Connection,
    /// Frames for the reliable stream.
    stream: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    fast: Arc<Mutex<fast::Receiver>>,
    /// Inputs the server has not confirmed, newest last.
    inputs: VecDeque<Input>,
    rx: Receiver<Got>,
    lost: Arc<AtomicBool>,
    bytes_in: Arc<AtomicU64>,
    pub addr: String,
}

impl GameClient {
    /// Connect and say hello; the world arrives with the first messages
    /// (call [`GameClient::poll`] until `core.ready`).
    pub fn connect(addr: &str, name: &str, key: &str, dir: &Path) -> Result<Self, String> {
        Self::connect_with(addr, name, key, dir, Vec::new(), Arc::default())
    }

    /// [`Self::connect`] for somebody who may have files of the game
    /// already: `others` are folders of the game (the installed one, an
    /// earlier copy) to take them from. `progress` follows the rest.
    pub fn connect_with(
        addr: &str,
        name: &str,
        key: &str,
        dir: &Path,
        others: Vec<PathBuf>,
        progress: Arc<Progress>,
    ) -> Result<Self, String> {
        let sa = addr
            .to_socket_addrs()
            .map_err(|e| format!("{addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("{addr}: no address"))?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let (stream, frames) = tokio::sync::mpsc::unbounded_channel();
        let (up, connected) = crossbeam_channel::bounded(1);
        let line = Line {
            tx,
            lost: Arc::default(),
            bytes_in: Arc::default(),
            fast: Arc::default(),
            dir: dir.to_path_buf(),
            others: others.clone(),
            progress,
        };
        let (lost, bytes_in, fast) = (line.lost.clone(), line.bytes_in.clone(), line.fast.clone());
        let (name2, key) = (name.to_string(), key.to_string());
        std::thread::Builder::new()
            .name("game-client-net".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = up.send(Err(e.to_string()));
                        return;
                    }
                };
                rt.block_on(async {
                    match dial(sa).await {
                        Ok((endpoint, conn)) => {
                            let _ = up.send(Ok(conn.clone()));
                            line.run(&conn, &name2, &key, frames).await;
                            conn.close(0u8.into(), b"left");
                            // Tell the server, but do not wait long.
                            let _ = tokio::time::timeout(Duration::from_millis(300), endpoint.wait_idle()).await;
                        }
                        Err(e) => {
                            let _ = up.send(Err(e));
                        }
                    }
                });
            })
            .map_err(|e| e.to_string())?;
        let conn = connected
            .recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("cannot reach {addr}: {e}"))?;
        let mut core = ClientCore::new(dir, name);
        core.others = others;
        Ok(Self {
            core,
            conn,
            stream,
            fast,
            inputs: VecDeque::new(),
            rx,
            lost,
            bytes_in,
            addr: addr.into(),
        })
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Handle what arrived, then send what the core queued. Errors are
    /// for the log; a refusal or a lost connection also sets `lost`.
    pub fn poll(&mut self, now: f64) -> Vec<String> {
        let mut errors = Vec::new();
        for g in self.rx.try_iter().collect::<Vec<_>>() {
            let (m, b) = match g {
                Got::Fast(f) => {
                    self.core.on_fast(f, now);
                    continue;
                }
                Got::Broke(why) => {
                    errors.push(why);
                    self.lost.store(true, Ordering::Relaxed);
                    continue;
                }
                Got::Msg(m, b) => match *m {
                    ServerMsg::State(s) => {
                        self.core.on_world(s);
                        continue;
                    }
                    m => (m, b),
                },
            };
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
        let mut buf = Vec::new();
        let mut moved = false;
        for m in self.core.take_out() {
            if let ClientMsg::Input(i) = m {
                self.inputs.push_back(i);
                moved = true;
            } else {
                buf.extend(wire::encode(&m, &[]).map_err(|e| e.to_string())?);
            }
        }
        self.core.stats.bytes_out += buf.len() as u64;
        if !buf.is_empty() && self.stream.send(buf).is_err() {
            self.lost.store(true, Ordering::Relaxed);
            return Err("lost the connection".into());
        }
        let done = self.core.base.1;
        while self.inputs.front().is_some_and(|i| i.seq <= done) || self.inputs.len() > fast::INPUTS_AGAIN {
            self.inputs.pop_front();
        }
        if moved {
            let acks = self.fast.lock().unwrap().acks();
            let b = fast::encode_inputs(acks, self.inputs.make_contiguous());
            self.core.stats.bytes_out += b.len() as u64;
            // A connection that broke is noticed by its stream.
            let _ = self.conn.send_datagram(b.into());
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.conn.close(0u8.into(), b"left");
    }
}

impl Drop for GameClient {
    fn drop(&mut self) {
        self.close();
    }
}

async fn dial(sa: SocketAddr) -> Result<(quinn::Endpoint, quinn::Connection), String> {
    let local = if sa.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let mut endpoint = quinn::Endpoint::client(local.parse().map_err(|_| "no local address")?).map_err(|e| e.to_string())?;
    endpoint.set_default_client_config(quic::client_config().map_err(|e| e.to_string())?);
    let connecting = endpoint.connect(sa, "cubiq").map_err(|e| e.to_string())?;
    match tokio::time::timeout(Duration::from_secs(5), connecting).await {
        Ok(Ok(c)) => Ok((endpoint, c)),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("no answer (is the server running, and is its UDP port open?)".into()),
    }
}

/// The network thread's end of a client.
struct Line {
    tx: crossbeam_channel::Sender<Got>,
    lost: Arc<AtomicBool>,
    bytes_in: Arc<AtomicU64>,
    fast: Arc<Mutex<fast::Receiver>>,
    /// Where the game's copy goes, and where files of it may be already.
    dir: PathBuf,
    others: Vec<PathBuf>,
    progress: Arc<Progress>,
}

impl Line {
    async fn run(&self, conn: &quinn::Connection, name: &str, key: &str, frames: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>) {
        let e = tokio::select! {
            e = self.stream(conn, name, key, frames) => e,
            e = self.datagrams(conn) => e,
        };
        if let Err(e) = e {
            log::info!("connection ended: {e}");
        }
        self.lost.store(true, Ordering::Relaxed);
    }

    async fn stream(
        &self,
        conn: &quinn::Connection,
        name: &str,
        key: &str,
        mut frames: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let (mut w, mut r) = conn.open_bi().await?;
        let hello = ClientMsg::Hello {
            version: VERSION,
            name: name.into(),
            key: quic::proof(conn, key, quic::End::Player)?,
        };
        w.write_all(&wire::encode(&hello, &[])?).await?;
        // The server proves that it knows the key too, or says why not.
        let (h, _) = quic::read_frame(&mut r, 1 << 16, 0).await?;
        let first: serde_json::Value = serde_json::from_slice(&h)?;
        if !first["proof"]
            .as_str()
            .is_some_and(|p| quic::proves(conn, key, quic::End::Server, p))
        {
            let refused = match serde_json::from_value(first) {
                Ok(m @ ServerMsg::Refused { .. }) => m,
                _ => ServerMsg::Refused {
                    reason: "it does not know the join key: this is not the server the key is for".into(),
                },
            };
            let _ = self.tx.send(Got::Msg(Box::new(refused), Vec::new()));
            return Ok(());
        }
        // First the files this computer lacks, unless there is nothing to
        // fetch: then the game begins at once.
        let mut first = quic::read_frame(&mut r, wire::MAX_HEADER, wire::MAX_BLOB).await?;
        if fetch::is_offer(&first.0) {
            self.bytes_in.fetch_add(8 + first.0.len() as u64, Ordering::Relaxed);
            if let Err(e) = fetch::take(&first.0, &mut w, &mut r, &self.dir, &self.others, &self.progress, &self.bytes_in).await {
                let _ = self.tx.send(Got::Broke(format!(
                    "the game's files did not all arrive ({e}); join again to go on from there"
                )));
                return Ok(());
            }
            first = quic::read_frame(&mut r, wire::MAX_HEADER, wire::MAX_BLOB).await?;
        }
        let write = async {
            while let Some(b) = frames.recv().await {
                w.write_all(&b).await?;
            }
            Ok(())
        };
        let read = async {
            let mut decoder = compact::Decoder::default();
            let mut first = Some(first);
            loop {
                let (h, b) = match first.take() {
                    Some(f) => f,
                    None => quic::read_frame(&mut r, wire::MAX_HEADER, wire::MAX_BLOB).await?,
                };
                self.bytes_in.fetch_add((8 + h.len() + b.len()) as u64, Ordering::Relaxed);
                let mut m = decoder.decode(&h)?;
                // Held while sending: datagrams read against this state
                // must reach the game after it.
                let mut fast = self.fast.lock().unwrap();
                if let ServerMsg::State(s) = &mut m {
                    fast.state(s);
                }
                self.tx.send(Got::Msg(Box::new(m), b))?;
            }
        };
        tokio::select! { e = write => e, e = read => e }
    }

    async fn datagrams(&self, conn: &quinn::Connection) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        loop {
            let b = match conn.read_datagram().await {
                Ok(b) => b,
                // The stream may still hold why it ended.
                Err(_) => return std::future::pending().await,
            };
            self.bytes_in.fetch_add(b.len() as u64, Ordering::Relaxed);
            let mut fast = self.fast.lock().unwrap();
            if let Some(f) = fast.datagram(&b)? {
                self.tx.send(Got::Fast(f))?;
            }
        }
    }
}

/// How fast a third-person camera that a wall pulled in lets out again
/// (per second; about 0.4 s to get most of the way).
const CAMERA_OUT_RATE: f64 = 6.0;

/// What the window's camera shows this frame (see
/// [`ClientCore::drawn_camera`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnCamera {
    pub pos: DVec3,
    /// Yaw and pitch, degrees, when the game fixes the look; None: the
    /// player's own.
    pub look: Option<(f64, f64)>,
    /// Field of view, degrees; None: the player's own.
    pub fov: Option<f64>,
    /// Tilt round the view, degrees.
    pub tilt: f64,
}

impl DrawnCamera {
    /// Part of the way (`s`, 0 to 1) from this to `to`. A look or field of
    /// view only one side sets eases from (or to) the player's own `look`.
    fn toward(&self, to: &DrawnCamera, s: f64, look: (f64, f64)) -> DrawnCamera {
        let lerp = |a: f64, b: f64| a + (b - a) * s;
        let look = match (self.look, to.look) {
            (None, None) => None,
            (a, b) => {
                let (a, b) = (a.unwrap_or(look), b.unwrap_or(look));
                // The short way round.
                let dy = (b.0 - a.0 + 540.0).rem_euclid(360.0) - 180.0;
                Some((a.0 + dy * s, lerp(a.1, b.1)))
            }
        };
        DrawnCamera {
            pos: self.pos.lerp(to.pos, s),
            look,
            fov: match (self.fov, to.fov) {
                (Some(a), Some(b)) => Some(lerp(a, b)),
                (_, b) => b,
            },
            tilt: lerp(self.tilt, to.tilt),
        }
    }
}

/// Ticks without a new camera place after which a script's camera counts
/// as standing still (and a new place as a cut, not a move).
const CAM_TRACK_GAP: u64 = 8;

/// A place the game put the camera, heard on a server tick.
#[derive(Clone, Copy, Debug)]
struct CamSample {
    tick: u64,
    at: DVec3,
    look_at: Option<DVec3>,
}

/// The window's camera between frames.
#[derive(Clone, Debug, Default)]
struct ShownCamera {
    /// The game's settings last seen.
    view: Option<crate::proto::CameraView>,
    /// What was shown when they changed, and seconds since.
    from: Option<DrawnCamera>,
    t: f64,
    last: Option<DrawnCamera>,
    /// Third person: metres from the eyes it is let out to now.
    out: Option<f64>,
    /// When the last frame was shown, seconds.
    at: Option<f64>,
    /// The last shake the game asked for, and those still going with when
    /// each began, seconds.
    shake: Option<crate::proto::Shake>,
    shakes: Vec<(f64, crate::proto::Shake)>,
}

/// Whether a clip is on, as it is here, at `t` seconds of game time (no
/// clip: yes).
fn began(a: &Option<voxel_sim::entity::Anim>, t: f64) -> bool {
    a.as_ref().is_none_or(|a| a.since() as f64 * DT <= t)
}

/// The furthest point from `eye` towards `want` a small camera box gets
/// before a solid voxel (a little short of it).
/// Where the camera is for eyes at `eye` and a player looking `look`
/// (yaw, pitch, degrees): the eyes, the game's fixed place, or behind the
/// eyes in third person, pulled in before a wall of `world` (none: not
/// pulled in). The window ([`ClientCore::camera_pos`]) and the server
/// (`game.aim` with `screen`) both work it out here, so the line through
/// the middle of the screen is the same on both.
pub fn camera_place(cam: &crate::proto::CameraView, eye: DVec3, look: (f64, f64), world: Option<&mut dyn VoxelWorld>) -> DVec3 {
    if let Some(at) = cam.at {
        return DVec3::from_array(at);
    }
    if !cam.third_person {
        return eye;
    }
    let want = cam.wanted(eye, look_dir(cam.fixed_look(look, eye).unwrap_or(look)));
    match world.filter(|_| !cam.through_walls) {
        Some(w) => camera_clear(w, eye, want),
        None => want,
    }
}

/// The direction (length 1) of a look, (yaw, pitch) in degrees: yaw 0 is
/// +x and 90 is +z, pitch up is positive.
pub fn look_dir((yaw, pitch): (f64, f64)) -> DVec3 {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos())
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// A shake moves the view every frame, never far, dies down and leaves
    /// the camera where it was; two add up; strength 0 ends them.
    #[test]
    fn the_view_shakes_and_settles() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = ClientCore::new(&dir.path().join("game"), "A");
        c.first_person.camera.at = Some([5.0, 5.0, 5.0]);
        let rest = c.drawn_camera(0.0);
        let shake = |tick, strength| crate::proto::Shake {
            tick,
            strength,
            seconds: 0.5,
            rate: crate::proto::Shake::RATE,
        };
        c.first_person.shake = Some(shake(1, 1.0));
        let (mut last, mut early, mut late) = (rest.clone(), 0.0f64, 0.0f64);
        for f in 0..60 {
            let d = c.drawn_camera(1.0 + f as f64 / 120.0);
            assert_ne!(d, last, "frame {f}");
            let off = d.pos.distance(rest.pos);
            assert!(off < 0.15 && d.tilt.abs() <= 1.5, "{off} {}", d.tilt);
            if f < 15 {
                early = early.max(off)
            } else if f >= 45 {
                late = late.max(off)
            }
            last = d;
        }
        assert!(early > 0.04 && late < early / 4.0, "{early} {late}");
        assert_eq!(c.drawn_camera(1.6), rest);
        c.first_person.shake = Some(shake(2, 1.0));
        c.drawn_camera(2.0);
        c.first_person.shake = Some(shake(3, 1.0));
        c.drawn_camera(2.1);
        assert_eq!(c.shown.shakes.len(), 2);
        c.first_person.shake = Some(shake(4, 0.0));
        assert_eq!(c.drawn_camera(2.2), rest);
    }

    /// The own figure is drawn from outside only, and not while the camera
    /// is pulled into its head, unless the game wants that.
    #[test]
    fn a_camera_in_the_head_hides_the_figure() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = ClientCore::new(&dir.path().join("game"), "A");
        assert!(!c.own_figure_shown(), "first person");
        c.first_person.camera.third_person = true;
        assert!(c.own_figure_shown(), "four metres behind");
        c.first_person.camera.height = Some(0.0);
        c.first_person.camera.distance = Some(0.2);
        assert!(!c.own_figure_shown(), "inside the head");
        c.first_person.camera.hide_within = Some(0.0);
        assert!(c.own_figure_shown(), "the game asked for it");
    }

    /// Dev team issue #136: the window draws the character between the
    /// last two ticks, so every frame moves; camera changes ease in; a
    /// camera a wall pulled in lets out gradually.
    #[test]
    fn the_camera_moves_every_frame() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = ClientCore::new(&dir.path().join("game"), "A");
        // Walking along x at 6 m/s: 0.2 m a tick.
        c.prev_pos = DVec3::ZERO;
        c.predicted.pos = [0.2, 0.0, 0.0];
        let mut last: Option<f64> = None;
        for f in 0..4 {
            c.acc = DT * f as f64 / 4.0;
            let x = c.drawn_feet().x;
            if let Some(l) = last {
                assert!((x - l - 0.05).abs() < 1e-9, "frame {f}: {l} -> {x}");
            }
            last = Some(x);
        }
        // The logic still has the tick's place.
        assert_eq!(c.feet().x, 0.2);

        // The game moves the camera half a second: it eases there.
        c.acc = 0.0;
        let start = c.drawn_camera(0.0).pos;
        c.first_person.camera.at = Some([10.0, 0.0, 0.0]);
        c.first_person.camera.ease = Some(0.5);
        let mid = c.drawn_camera(0.25).pos;
        assert!(mid.x > start.x + 1.0 && mid.x < 9.0, "{start} {mid}");
        assert_eq!(c.drawn_camera(0.6).pos, DVec3::new(10.0, 0.0, 0.0));
        // Without `ease`, over one tick.
        c.first_person.camera.at = Some([0.0, 0.0, 0.0]);
        c.first_person.camera.ease = None;
        let p = c.drawn_camera(0.6 + DT * 0.5).pos;
        assert!(p.x > 1.0 && p.x < 9.0, "{p}");
        assert_eq!(c.drawn_camera(0.6 + DT * 1.5).pos, DVec3::ZERO);

        // Third person, just after a wall pulled the camera to 1 m: it lets
        // out over a few frames, not at once.
        c.first_person.camera = crate::proto::CameraView {
            third_person: true,
            ..Default::default()
        };
        let eye = c.drawn_eye();
        c.drawn_camera(1.0);
        c.shown.out = Some(1.0);
        let d1 = c.drawn_camera(1.0 + 1.0 / 60.0).pos.distance(eye);
        let d2 = c.drawn_camera(1.0 + 2.0 / 60.0).pos.distance(eye);
        assert!(d1 > 1.0 && d2 > d1 && d2 < 2.0, "{d1} {d2}");
        // Most of the way out in about half a second.
        let mut far = 0.0;
        for f in 3..60 {
            far = c.drawn_camera(1.0 + f as f64 / 60.0).pos.distance(eye);
        }
        assert!(far > 4.0, "{far}");
    }
}
