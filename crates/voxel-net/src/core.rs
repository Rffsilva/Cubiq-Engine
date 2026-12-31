//! The server without sockets or clocks: whoever owns it feeds it client
//! messages, calls [`ServerCore::tick`] at the fixed rate, and delivers the
//! messages it queues. The TCP server does that in real time; headless
//! tests and AI play-tests do it as fast as they like.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Instant;

use crossbeam_channel::Receiver;
use glam::DVec3;
use voxel_api::ops::{Record, StoredOp};
use voxel_api::session::entities::SimWorld;
use voxel_api::session::replica::check_author_name;
use voxel_api::{EditOp, Event, Session, SessionConfig};
use voxel_sim::{EntityId, PlayerId, Sim, SimEvent, TICK_HZ};

use crate::falling::{Falling, Fell, Place};
use crate::players::{self, PlayerData};
use crate::proto::{Action, ClientMsg, CutsceneCue, DialogueView, EffectCue, EntityView, FirstPerson, ServerMsg, SoundCue, State, UiState};
use crate::{AREA_RADIUS, MAX_PLAYERS, REACH, VERSION};
use crate::{files, players::SAVE_EVERY};

pub type ClientId = u64;

/// Most physics bodies (debris) in a game; the oldest resting ones are
/// removed beyond this.
pub const MAX_BODIES: usize = 200;

/// Ticks between two presses of one action button by one player.
pub const ACTION_TICKS: u64 = (TICK_HZ as u64).div_ceil(crate::ACTIONS_PER_SECOND);
/// Most holes explosive projectiles blow into the world in one tick (the
/// rest still hit, without a hole).
pub const MAX_EXPLOSIONS_PER_TICK: usize = 8;

/// A message for one client.
pub struct Outgoing {
    pub to: ClientId,
    pub msg: ServerMsg,
    pub blob: Vec<u8>,
}

pub struct ClientSlot {
    pub name: String,
    /// See [`ServerCore::at_home`].
    at_home: bool,
    pub player: PlayerId,
    pub entity: EntityId,
    /// Newest journal entry this client has.
    seq: u64,
    /// Model blobs it has.
    models: HashSet<String>,
    /// The assets it has, for a client elsewhere: snapshots name them
    /// instead of sending them again. None: they always get all.
    has: Option<HashMap<String, files::Hash>>,
    /// Text a script shows on this player's screen.
    pub hud: Option<String>,
    /// Entities this client knows, by id: look, last move, last turn.
    known: Vec<Known>,
    /// The motion of each platform as this client last heard it.
    tracks: std::collections::HashMap<u32, crate::platforms::Track>,
    /// Sounds for the next state.
    sounds: Vec<SoundCue>,
    /// Effects for the next state.
    effects: Vec<EffectCue>,
    /// Flare effects that started and stopped, for the next state.
    flares: crate::flares::News,
    /// This client was told of the Flare effects that ran when it came.
    flares_told: bool,
    /// The change of their sets (see [`ServerCore::flares`]) it has.
    flare_sets_seen: u64,
    /// The cutscene this player is watching.
    pub cutscene: Option<CutsceneCue>,
    /// The game screen this player is shown.
    pub ui: UiState,
    /// The screen or its values changed since the last state.
    ui_dirty: bool,
    /// Pictures scripts paint for this player (`game.canvas`).
    pub canvases: std::collections::BTreeMap<String, crate::canvas::Canvas>,
    /// Canvases removed since the last state.
    pub canvases_gone: Vec<String>,
    /// What the game remembers about this player between sessions.
    /// Change it through [`CoreAccess`] so it is saved and sent.
    pub data: PlayerData,
    /// `data` changed since it was last written to its file.
    unsaved: bool,
    /// The items changed since the last state.
    items_dirty: bool,
    /// Saved data changed since the quest log was last worked out.
    quests_dirty: bool,
    /// The quest log this client has.
    quests_sent: Vec<crate::proto::QuestView>,
    /// The conversation this player is in.
    pub talk: Option<Talk>,
    /// The conversation changed since the last state.
    talk_dirty: bool,
    /// When each action button was last pressed, in ticks run, paused
    /// ones too (0: never).
    acted: [u64; voxel_sim::ActionKind::ALL.len()],
    /// The game-made controls this player holds down.
    pub held: std::collections::BTreeSet<String>,
    /// What they play with: keyboard and mouse, or a controller.
    pub device: crate::pad::Device,
    /// What their free mouse pointer last did (games that ask for it).
    pub pointer: Option<voxel_sim::Pointer>,
    /// The light change (see [`ServerCore::light`]) this client has.
    light_seen: u64,
    /// Lighting for this player only (`game.set_lighting(fields, player)`),
    /// over the game's own.
    pub own_light: Option<crate::proto::LightCue>,
    /// Counts changes of `own_light`; and the count this client has.
    own_light_changes: u64,
    own_light_seen: u64,
    /// The marks change (see [`ServerCore::marks`]) this client has.
    marks_seen: u64,
    /// The busy-list change (see [`ServerCore::busy`]) this client has.
    busy_seen: u64,
    /// The sound-loop change (see [`ServerCore::loops`]) this client has.
    loops_seen: u64,
    /// The slow-motion change (see [`voxel_sim::Slows`]) this client has.
    time_seen: u64,
    /// The digging switch this client has.
    digging_sent: Option<bool>,
    /// The arm, held thing and block outline of this player.
    pub first_person: FirstPerson,
    first_person_dirty: bool,
    /// The movement settings this client has.
    params_sent: Option<voxel_sim::CharacterParams>,
}

/// A conversation a player is in: what they see, and which of the node's
/// choices each shown answer is.
#[derive(Clone, Debug, PartialEq)]
pub struct Talk {
    pub view: DialogueView,
    /// For each answer shown, its place in the node's choice list. Empty:
    /// the single answer is "Continue", which ends the conversation.
    shown: Vec<usize>,
}

/// The answer shown when a node offers none.
pub const CONTINUE: &str = "Continue";

/// What picking an answer did.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    /// The node the answer belongs to.
    pub node: String,
    /// The choice as written in the dialogue, counted from 1; 0: the
    /// "Continue" of a node without choices.
    pub choice: u32,
    /// Where the conversation is now; None: it ended.
    pub next: Option<Talk>,
    /// The player's data changed.
    pub changed: bool,
    /// Things that went wrong (the conversation ends when it cannot go on).
    pub problems: Vec<String>,
}

impl Talk {
    /// What a player sees at `node` of a dialogue: text filled in from
    /// their data, and only the choices their data allows.
    pub fn at(d: &voxel_api::session::dialogue::Dialogue, name: &str, node: &str, player: &str, data: &PlayerData) -> Option<Talk> {
        let n = d.node(node)?;
        let look = |k: &str| if k == "name" { Some(player.to_string()) } else { data.text_of(k) };
        let fill = |t: &str| voxel_api::session::dialogue::fill(t, look);
        let shown: Vec<usize> = n
            .choices
            .iter()
            .enumerate()
            .filter(|(_, c)| c.r#if.as_deref().is_none_or(|k| data.allows(k)))
            .map(|(i, _)| i)
            .collect();
        let choices = if shown.is_empty() {
            vec![CONTINUE.to_string()]
        } else {
            shown.iter().map(|i| fill(&n.choices[*i].text)).collect()
        };
        Some(Talk {
            view: DialogueView {
                name: name.into(),
                node: n.id.clone(),
                speaker: fill(&n.speaker),
                text: fill(&n.text),
                choices,
            },
            shown,
        })
    }

    /// Pick the answer `index` of those shown (from 0): save what the
    /// choice sets into `data` and move on. None: there is no such answer.
    /// `d` is None when the dialogue can no longer be read.
    pub fn pick(
        &self,
        d: Option<&voxel_api::session::dialogue::Dialogue>,
        index: usize,
        player: &str,
        data: &mut PlayerData,
    ) -> Option<Picked> {
        if index >= self.view.choices.len() {
            return None;
        }
        let (name, at) = (&self.view.name, &self.view.node);
        // The choice as written in the file (None: the lone "Continue").
        let picked = self.shown.get(index).copied();
        let choice = picked.and_then(|i| d?.node(at)?.choices.get(i));
        let mut out = Picked {
            node: at.clone(),
            choice: picked.map_or(0, |i| i as u32 + 1),
            next: None,
            changed: false,
            problems: Vec::new(),
        };
        if let Some(c) = choice {
            for (k, v) in &c.set {
                match data.set(k, Some(v.clone())) {
                    Ok(changed) => out.changed |= changed,
                    Err(e) => out.problems.push(format!("dialogue '{name}', node '{at}': could not set {k}: {e}")),
                }
            }
            if c.goto != voxel_api::session::dialogue::END {
                out.next = d.and_then(|d| Talk::at(d, name, &c.goto, player, data));
                if out.next.is_none() {
                    out.problems
                        .push(format!("dialogue '{name}': node '{}' is missing, the conversation ended", c.goto));
                }
            }
        } else if picked.is_some() {
            out.problems
                .push(format!("dialogue '{name}' changed while it was open, the conversation ended"));
        }
        Some(out)
    }
}

/// Most characters of a screen value.
pub const MAX_UI_TEXT: usize = 300;
/// Longest list or table a screen shows, in bytes of JSON.
pub const MAX_UI_TABLE: usize = 16 * 1024;

/// Most sounds sent in one state (the rest are dropped).
pub const MAX_SOUNDS_PER_STATE: usize = 24;
/// Sounds further than this from a player are not sent to them, metres.
pub const SOUND_RADIUS: f64 = 80.0;

/// Queue a sound for the players near it (or only the player of `only`).
fn queue_sound(clients: &mut BTreeMap<ClientId, ClientSlot>, sim: &Sim, cue: &SoundCue, only: Option<EntityId>) {
    for c in clients.values_mut() {
        if only.is_some_and(|o| o != c.entity) {
            continue;
        }
        if let Some(p) = cue.pos {
            let me = sim.entities.get(&c.entity).map(|e| e.pos()).unwrap_or_default();
            if DVec3::from_array(p).distance(me) > SOUND_RADIUS {
                continue;
            }
        }
        if c.sounds.len() < MAX_SOUNDS_PER_STATE {
            c.sounds.push(cue.clone());
        }
    }
}

/// Most effects sent in one state (the rest are dropped).
pub const MAX_EFFECTS_PER_STATE: usize = 16;
/// Effects further than this from a player are not sent, metres.
pub const EFFECT_RADIUS: f64 = 120.0;

/// Queue an effect for the players near it (or only the player of `only`).
fn queue_effect(clients: &mut BTreeMap<ClientId, ClientSlot>, sim: &Sim, cue: &EffectCue, only: Option<EntityId>) {
    for c in clients.values_mut() {
        if only.is_some_and(|o| o != c.entity) {
            continue;
        }
        let me = sim.entities.get(&c.entity).map(|e| e.pos()).unwrap_or_default();
        if DVec3::from_array(cue.pos).distance(me) > EFFECT_RADIUS {
            continue;
        }
        if c.effects.len() < MAX_EFFECTS_PER_STATE {
            c.effects.push(cue.clone());
        }
    }
}

/// Queue Flare effects that started or stopped for a player: short ones
/// near them, loops wherever they are.
fn queue_flares(c: &mut ClientSlot, sim: &Sim, news: &crate::flares::News) {
    // Who was told of nothing yet gets everything at once.
    if !c.flares_told {
        return;
    }
    let me = sim.entities.get(&c.entity).map(|e| e.pos()).unwrap_or_default();
    for (cue, loops) in &news.starts {
        let near = DVec3::from_array(cue.pos).distance(me) <= EFFECT_RADIUS && c.flares.starts.len() < crate::flares::MAX_PER_STATE;
        if cue.player.is_none_or(|p| p == c.entity.0) && (*loops || near) {
            c.flares.starts.push((cue.clone(), *loops));
        }
    }
    c.flares.stops.extend(&news.stops);
}

#[derive(Clone, Copy)]
struct Known {
    id: u32,
    /// Counts the changes of its rarely changing parts (see [`Looks`]).
    look: u64,
    moved: [f64; 6],
    turned: Option<[f64; 5]>,
}

/// An entity as clients are told of it this tick, worked out once for all
/// of them.
struct Shown {
    view: EntityView,
    /// Where it is (`view.pos` of a projectile is where it started).
    pos: DVec3,
    known: Known,
    /// A platform's step per tick.
    step: Option<DVec3>,
}

/// The rarely changing parts of every entity, and a number that is new
/// each time they change.
#[derive(Default)]
struct Looks {
    of: std::collections::HashMap<u32, (String, u64)>,
    changes: u64,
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

    /// Where script time went since the start or the last reset: one line
    /// per script and handler (rules without scripts have none).
    fn profile(&self) -> Profile {
        Profile::default()
    }

    /// Start counting again.
    fn profile_reset(&mut self) {}

    /// Run code beside a script of the running game (tools and tests).
    fn eval(&mut self, _core: &mut CoreAccess<'_>, _ask: &EvalAsk) -> Result<Eval, String> {
        Err("this game has no scripts".into())
    }
}

/// Code to run in the running game (see [`GameRules::eval`]).
#[derive(Clone, Debug, Default)]
pub struct EvalAsk {
    /// Empty: list the script's variables.
    pub code: String,
    /// The script whose variables it sees ("main" or the first).
    pub script: Option<String>,
    /// An entity whose script it runs beside, as `self`.
    pub entity: Option<u32>,
}

/// What [`GameRules::eval`] found.
#[derive(Clone, Debug, Default, serde::Serialize, schemars::JsonSchema)]
pub struct Eval {
    /// The script whose variables the code saw.
    pub script: String,
    /// What the code returned, written out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    /// The script's variables and what they hold (without code).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub variables: std::collections::BTreeMap<String, String>,
}

/// Where script time went (see [`GameRules::profile`]).
#[derive(Clone, Debug, Default, serde::Serialize, schemars::JsonSchema)]
pub struct Profile {
    /// Ticks the rules ran.
    pub ticks: u64,
    /// All script time, milliseconds.
    pub total_ms: f64,
    /// The slowest tick's script time, milliseconds.
    pub worst_tick_ms: f64,
    /// Most time first.
    pub lines: Vec<ProfileLine>,
}

/// Time one script spent in one kind of call.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ProfileLine {
    /// "main", "kit/enemy"...
    pub script: String,
    /// What it handled: "'tick'", "tick(self, dt)", "'join'", "a timer"...
    pub what: String,
    pub calls: u64,
    pub total_ms: f64,
    /// Per call.
    pub average_ms: f64,
    /// The slowest call.
    pub max_ms: f64,
    /// Of all script time, 0 to 1.
    pub share: f64,
}

/// Real time as scripts see it: the computer's clock read once a tick, or
/// a time a play test set, which runs on with the ticks.
#[derive(Clone, Copy, Debug, Default)]
struct Clock {
    /// UTC seconds, and the beat it was set at.
    set: Option<(f64, u64)>,
    /// This tick's.
    now: f64,
}

/// What rules may touch: the simulation, the world session, the players.
pub struct CoreAccess<'a> {
    pub sim: &'a mut Sim,
    pub session: &'a mut Session,
    pub clients: &'a mut BTreeMap<ClientId, ClientSlot>,
    pub out: &'a mut Vec<Outgoing>,
    pub log: &'a mut Vec<LogLine>,
    /// The world as characters collide with it (for paths and sight).
    pub world: &'a mut SimWorld,
    /// Events for the next tick's rules (conversations ending).
    pub events: &'a mut Vec<SimEvent>,
    /// May players dig and build (see [`ServerCore::digging`])?
    pub digging: &'a mut bool,
    /// The light scripts set (see [`ServerCore::light`]).
    pub light: &'a mut Light,
    /// The biggest piece that falls when cut loose (see
    /// [`ServerCore::fall_limit`]).
    pub fall_limit: &'a mut usize,
    /// Labels, rising text, beams and rings (see [`ServerCore::marks`]).
    pub marks: &'a mut crate::marks::Marks,
    /// Long jobs shown to players (see [`ServerCore::busy`]).
    pub busy: &'a mut Busy,
    /// Looping sounds in named slots (see [`ServerCore::loops`]).
    pub loops: &'a mut crate::loops::Loops,
    /// Running Flare effects and their sets (see [`ServerCore::flares`]).
    pub flares: &'a mut crate::flares::Flares,
    /// How much each player may hold (see [`ServerCore::limits`]).
    pub limits: &'a mut Limits,
    /// What can break (see [`ServerCore::breaking`]).
    pub breaking: &'a mut crate::breaking::Rules,
    /// Buildings coming down (`game.collapse`).
    pub collapses: &'a mut crate::collapses::Collapses,
    /// The world stands still (see [`ServerCore::paused`]).
    pub paused: &'a mut bool,
    /// Lets others in (see [`ServerCore::host`]).
    pub host: &'a mut Option<Box<dyn crate::host::Host>>,
    /// See [`ServerCore::listing`].
    pub listing: &'a mut Listing,
    /// See [`ServerCore::game_id`].
    pub game_id: &'a str,
    /// See [`ServerCore::world_values`].
    pub world_values: &'a mut players::WorldValues,
    /// Real time this tick, UTC seconds (see [`ServerCore::now_utc`]).
    pub now: f64,
}

impl CoreAccess<'_> {
    /// See [`ServerCore::nearby`].
    pub fn nearby(&mut self) -> Result<Vec<crate::lan::Nearby>, String> {
        nearby_of(self.host, self.game_id)
    }
}

fn nearby_of(host: &mut Option<Box<dyn crate::host::Host>>, game: &str) -> Result<Vec<crate::lan::Nearby>, String> {
    let Some(h) = host.as_mut() else {
        return Err("this game has no network".into());
    };
    let mut v = h.nearby()?;
    v.retain(|n| n.game == game);
    Ok(v)
}

/// Long jobs scripts are doing (`game.busy`): what each is and how far.
#[derive(Clone, Debug, Default)]
pub struct Busy {
    pub list: Vec<crate::proto::BusyLine>,
    /// Counts changes, so clients are sent the list only when it changed.
    pub changes: u64,
}

impl Busy {
    /// Most jobs shown at once.
    pub const MAX: usize = 8;

    /// Say how far the job `text` is (None: not known); a new one is
    /// added at the end. False when 8 are already shown.
    pub fn set(&mut self, text: &str, done: Option<f32>) -> bool {
        let done = done.map(|d| d.clamp(0.0, 1.0));
        let full = self.list.len() >= Self::MAX;
        match self.list.iter_mut().find(|l| l.text == text) {
            Some(l) if l.done == done => return true,
            Some(l) => l.done = done,
            None if full => return false,
            None => self.list.push(crate::proto::BusyLine { text: text.into(), done }),
        }
        self.changes += 1;
        true
    }

    /// The job `text` is over (None: all of them).
    pub fn end(&mut self, text: Option<&str>) {
        let before = self.list.len();
        match text {
            Some(t) => self.list.retain(|l| l.text != t),
            None => self.list.clear(),
        }
        if self.list.len() != before {
            self.changes += 1;
        }
    }
}

/// How many players a game takes and how much each may hold
/// (`game.set_limits`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Saved values per player.
    pub saved_values: usize,
    /// Bytes of saved values per player.
    pub saved_bytes: usize,
    /// The world's saved values (`game.set_world_data`), and their bytes.
    pub world_values: usize,
    pub world_bytes: usize,
    /// Players in the game at once (up to
    /// [`crate::MAX_PLAYERS_CEILING`]); lowering it sends nobody away.
    pub players: usize,
    /// Screen values per player (`game.ui_set`).
    pub screen_values: usize,
    /// Marks everybody sees, and each player's own (`game.label`...).
    pub marks: usize,
    pub player_marks: usize,
}

/// Most screen values a game may let a player have.
pub const MAX_SCREEN_VALUES_CEILING: usize = 16384;

impl Default for Limits {
    fn default() -> Self {
        Self {
            saved_values: players::MAX_KEYS,
            saved_bytes: players::MAX_BYTES,
            world_values: players::WORLD_MAX_KEYS,
            world_bytes: players::WORLD_MAX_BYTES,
            players: MAX_PLAYERS,
            screen_values: voxel_ui::MAX_VALUES,
            marks: crate::marks::MAX_MARKS,
            player_marks: crate::marks::MAX_MARKS,
        }
    }
}

/// The light scripts set, and a count of its changes (clients are sent
/// the change they have not seen).
#[derive(Clone, Debug, Default)]
pub struct Light {
    pub cue: Option<crate::proto::LightCue>,
    pub changes: u64,
}

impl Light {
    pub fn set(&mut self, cue: crate::proto::LightCue) {
        self.cue = Some(cue);
        self.changes += 1;
    }
}

/// The line through the middle of a player's screen ([`CoreAccess::screen_aim`]).
#[derive(Clone, Copy, Debug)]
pub struct ScreenAim {
    /// Where the player's eyes are.
    pub eye: DVec3,
    /// Where their camera is: the eyes in first person, behind and above
    /// them in third person (pulled in before walls).
    pub camera: DVec3,
    /// Which way the camera looks (length 1): through the crosshair.
    pub dir: DVec3,
    /// Which way the player looks (length 1), the eyes' own direction.
    pub look: DVec3,
}

impl CoreAccess<'_> {
    /// Where a player's eyes and camera are and which way the camera
    /// looks, as their window works it out (`game.set_camera`: third
    /// person, a fixed place or look, walls that pull the camera in). None:
    /// not a player's entity, or no input from them yet.
    pub fn screen_aim(&mut self, id: EntityId) -> Option<ScreenAim> {
        let e = self.sim.entities.get(&id)?;
        let i = self.sim.input_of(id)?;
        let look = (i.yaw as f64 / 100.0, i.pitch as f64 / 100.0);
        let eye = e.pos() + DVec3::Y * self.sim.eye_height_of(id);
        let cam = self
            .clients
            .values()
            .find(|c| c.entity == id)
            .map(|c| c.first_person.camera.clone())
            .unwrap_or_default();
        let camera = crate::client::camera_place(&cam, eye, look, Some(&mut *self.world as &mut dyn voxel_sim::VoxelWorld));
        let dir = crate::client::look_dir(cam.fixed_look(look, camera).unwrap_or(look));
        Some(ScreenAim {
            eye,
            camera,
            dir,
            look: crate::client::look_dir(look),
        })
    }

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

    /// Play a sound for the players near it, or only for the player of
    /// `only`.
    pub fn sound(&mut self, cue: SoundCue, only: Option<EntityId>) {
        queue_sound(self.clients, self.sim, &cue, only);
    }

    /// Show a particle effect to the players near it (or one player).
    pub fn effect(&mut self, cue: EffectCue, only: Option<EntityId>) {
        queue_effect(self.clients, self.sim, &cue, only);
    }

    /// Start a cutscene for the player who owns `entity`, or everyone.
    /// Returns its length in seconds.
    pub fn play_cutscene(&mut self, entity: Option<EntityId>, name: &str) -> Result<f64, String> {
        let c = self.session.cutscene_get(name).map_err(|e| e.message)?;
        let cue = CutsceneCue {
            name: name.into(),
            start: self.sim.tick,
            seconds: c.length(),
        };
        for s in self.clients.values_mut() {
            if entity.is_none_or(|e| s.entity == e) {
                s.cutscene = Some(cue.clone());
            }
        }
        Ok(cue.seconds)
    }

    /// Show a game screen to the player who owns `entity`, or everyone
    /// (None hides it). Values stay.
    pub fn ui_show(&mut self, entity: Option<EntityId>, screen: Option<&str>) -> Result<(), String> {
        if let Some(n) = screen {
            self.session.ui_get(n).map_err(|e| e.message)?;
        }
        for s in self.clients.values_mut() {
            if entity.is_none_or(|e| s.entity == e) {
                s.ui.screen = screen.map(str::to_string);
                s.ui_dirty = true;
            }
        }
        Ok(())
    }

    /// Set a value screens show (None removes it) for one player or all.
    pub fn ui_set(&mut self, entity: Option<EntityId>, key: &str, value: Option<serde_json::Value>) -> Result<(), String> {
        if key.is_empty() || key.len() > 64 {
            return Err("value names are 1 to 64 characters".into());
        }
        if let Some(serde_json::Value::String(s)) = &value
            && s.chars().count() > MAX_UI_TEXT
        {
            return Err(format!("text values are at most {MAX_UI_TEXT} characters"));
        }
        if let Some(v @ (serde_json::Value::Array(_) | serde_json::Value::Object(_))) = &value {
            let bytes = v.to_string().len();
            if bytes > MAX_UI_TABLE {
                return Err(format!(
                    "a table is at most {MAX_UI_TABLE} bytes, this one is {bytes}: send only the entries the screen shows"
                ));
            }
        }
        for s in self.clients.values_mut() {
            if entity.is_none_or(|e| s.entity == e) {
                match &value {
                    None => {
                        s.ui.values.remove(key);
                    }
                    Some(v) => {
                        let max = self.limits.screen_values;
                        if !s.ui.values.contains_key(key) && s.ui.values.len() >= max {
                            return Err(format!(
                                "at most {max} values per player (game.set_limits{{screen_values = n}} allows up to {MAX_SCREEN_VALUES_CEILING})"
                            ));
                        }
                        if s.ui.values.get(key) == Some(v) {
                            continue;
                        }
                        s.ui.values.insert(key.to_string(), v.clone());
                    }
                }
                s.ui_dirty = true;
            }
        }
        Ok(())
    }

    fn slot_of(&mut self, entity: EntityId) -> Result<&mut ClientSlot, String> {
        self.clients
            .values_mut()
            .find(|c| c.entity == entity)
            .ok_or_else(|| format!("{} is not a player in the game", entity.0))
    }

    /// The saved data of the player who owns `entity`.
    pub fn player_data(&self, entity: EntityId) -> Option<&PlayerData> {
        self.clients.values().find(|c| c.entity == entity).map(|c| &c.data)
    }

    /// Set a saved value of a player (None removes it).
    pub fn data_set(&mut self, entity: EntityId, key: &str, value: Option<serde_json::Value>) -> Result<(), String> {
        let s = self.slot_of(entity)?;
        if s.data.set(key, value)? {
            s.unsaved = true;
            s.quests_dirty = true;
        }
        Ok(())
    }

    /// A quest of the game (assets/quests/<name>.toml), or None when
    /// there is none or it has problems.
    pub fn quest(&self, name: &str) -> Option<voxel_api::session::quests::Quest> {
        self.session.quest_get(name).ok().filter(|q| q.problems().is_empty())
    }

    /// Give a player `count` of an item; returns how many they have now.
    pub fn give(&mut self, entity: EntityId, item: &str, count: u32) -> Result<u32, String> {
        let s = self.slot_of(entity)?;
        let before = s.data.count(item);
        let now = s.data.give(item, count)?;
        if now != before {
            s.unsaved = true;
            s.items_dirty = true;
        }
        Ok(now)
    }

    /// Take `count` of an item from a player; false (and nothing taken)
    /// when they have fewer.
    pub fn take(&mut self, entity: EntityId, item: &str, count: u32) -> Result<bool, String> {
        let s = self.slot_of(entity)?;
        let ok = s.data.take(item, count);
        if ok && count > 0 {
            s.unsaved = true;
            s.items_dirty = true;
        }
        Ok(ok)
    }

    /// Start a conversation for the player who owns `entity`, at its
    /// start or at the node `start`. It replaces one they are in.
    pub fn talk(&mut self, entity: EntityId, name: &str, start: Option<&str>) -> Result<(), String> {
        let d = self.session.dialogue_get(name).map_err(|e| e.message)?;
        if let Some((f, m)) = d.problems().into_iter().next() {
            return Err(format!("dialogue '{name}' has a problem at {f}: {m}"));
        }
        let node = start.unwrap_or(d.start_id()).to_string();
        let s = self.slot_of(entity)?;
        let t = Talk::at(&d, name, &node, &s.name, &s.data).ok_or_else(|| format!("dialogue '{name}' has no node '{node}'"))?;
        s.talk = Some(t);
        s.talk_dirty = true;
        Ok(())
    }

    /// End the conversation of the player who owns `entity`. Returns
    /// whether they were in one.
    pub fn end_talk(&mut self, entity: EntityId) -> bool {
        let Ok(s) = self.slot_of(entity) else { return false };
        let Some(t) = s.talk.take() else { return false };
        s.talk_dirty = true;
        self.events.push(SimEvent::DialogueEnd {
            entity,
            dialogue: t.view.name,
        });
        true
    }

    /// Stop the cutscene of the player who owns `entity`, or everyone's.
    pub fn stop_cutscene(&mut self, entity: Option<EntityId>) {
        for s in self.clients.values_mut() {
            if entity.is_none_or(|e| s.entity == e) {
                s.cutscene = None;
            }
        }
    }

    /// Change what the player who owns `entity` sees of themselves and
    /// points at (None: every player).
    pub fn first_person(&mut self, entity: Option<EntityId>, change: impl Fn(&mut FirstPerson)) {
        for c in self.clients.values_mut() {
            if entity.is_none_or(|e| c.entity == e) {
                let before = c.first_person.clone();
                change(&mut c.first_person);
                c.first_person_dirty |= before != c.first_person;
            }
        }
    }

    /// Lighting for one player only (None: the game's lighting again).
    pub fn set_player_light(&mut self, entity: EntityId, cue: Option<crate::proto::LightCue>) {
        for c in self.clients.values_mut() {
            if c.entity == entity {
                c.own_light = cue.clone();
                c.own_light_changes += 1;
            }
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

/// Seconds after which a player's file is written again even if nothing in
/// it changed, so it knows about when they were last here (`game.away`).
const STAMP_EVERY: u64 = 60;

/// How a hosted game shows on the local network (`game.host`).
#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    /// Others on the network see it (`game.nearby`); false: only those
    /// given the address find it.
    pub listed: bool,
    /// What lists call it; None: the host player's name.
    pub name: Option<String>,
}

impl Default for Listing {
    fn default() -> Self {
        Self { listed: true, name: None }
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
    /// Seconds every joining player was away (`game.away`), instead of what
    /// their saved file says: play tests and replays set it so they play
    /// the same every time. Negative: as a new player (nil).
    pub away: Option<f64>,
    /// Ticks run, paused ones too (the game's tick stands still while
    /// paused): presses are counted and states sent by it.
    beats: u64,
    /// Real time as scripts see it (`game.now`).
    clock: Clock,
    /// Players may dig and build with their clicks. Games with weapons
    /// usually turn it off (scripts: `game.set_digging(false)`).
    pub digging: bool,
    /// The time of day and lighting scripts set (`game.set_time_of_day`,
    /// `game.set_lighting`); none: the world's own lighting.
    pub light: Light,
    /// What scripts mark over the world (`game.label`, `game.float_text`,
    /// `game.beam`, `game.ring`, effects that follow an entity).
    pub marks: crate::marks::Marks,
    /// Long jobs the scripts say they are doing (`game.busy`), shown to
    /// every player.
    pub busy: Busy,
    /// Looping sounds scripts keep playing (`game.loop`): rain, birds,
    /// music, each in a named slot.
    pub loops: crate::loops::Loops,
    /// Effects written in Flare that scripts started (`game.flare`) and the
    /// sets characters' movements start them from (`game.flare_set`).
    pub flares: crate::flares::Flares,
    /// A script paused the game (`game.pause`, a game's own menu): no
    /// simulation, physics, timers or clock, but players' clicks, chat and
    /// actions still reach the scripts so the menu can end it.
    pub paused: bool,
    /// Opens the game to others while it runs (`game.host`): set by the
    /// server that carries it. None: this game has no network.
    pub host: Option<Box<dyn crate::host::Host>>,
    /// Whether and how a hosted game shows in others' lists of games on
    /// the network (`game.host{listed, name}`).
    pub listing: Listing,
    /// Which game this is (the project's name): lists of games on the
    /// network show only the same game.
    pub game_id: String,
    /// What scripts keep for the world itself (`game.world_data`).
    pub world_values: players::WorldValues,
    /// The biggest piece of the world, voxels, that falls when a dig cuts
    /// it loose; bigger ones stay where they are (and the log says so).
    /// Scripts: `game.set_fall_limit`.
    pub fall_limit: usize,
    /// Strengths of materials and places that never break: the world's
    /// `breaking.toml`, or what scripts set (`game.set_breaking`).
    pub breaking: crate::breaking::Rules,
    /// How much each player may hold (`game.set_limits`).
    pub limits: Limits,
    /// Set when the world's `save_world` setting is on: the changes made
    /// since the game started are kept in the game folder.
    world_save: Option<WorldSave>,
    pub(crate) world: SimWorld,
    /// The game folder (player files are kept under it).
    dir: PathBuf,
    events: Receiver<Event>,
    /// Events from after the rules ran, for the next tick's rules.
    pending_events: Vec<SimEvent>,
    out: Vec<Outgoing>,
    looks: Looks,
    falling: Falling,
    pub(crate) collapses: crate::collapses::Collapses,
    /// Quest files read so far (the game's copy does not change).
    quest_defs: crate::quests::QuestCache,
    /// The name of the player on this computer, who reads models and
    /// prefabs from the same library ([`Self::with_library`]) and is not
    /// sent them. Set before they join; the first to join under it is them.
    pub at_home: Option<String>,
    /// The game's assets while somebody fetches them, for the next who joins.
    assets: Weak<crate::fetch::Assets>,
}

/// What a game that saves its world keeps track of.
struct WorldSave {
    world: String,
    /// The world's journal entry the game started from: everything after
    /// it was done while playing (or put back from the save).
    base: u64,
    /// The journal entry last written to the save file.
    saved: u64,
}

fn msg(to: ClientId, msg: ServerMsg) -> Outgoing {
    Outgoing { to, msg, blob: Vec::new() }
}

impl ServerCore {
    /// The world the game collides with. It remembers what was looked at,
    /// and is told about every change.
    pub fn world_mut(&mut self) -> &mut SimWorld {
        &mut self.world
    }

    /// A server playing `world` on a copy of a project written into `dir`
    /// (a new folder, or an earlier game copy).
    pub fn new(dir: &Path, world: &str, project_files: Vec<(String, Vec<u8>)>, name: &str) -> Result<Self, String> {
        Self::with_library(dir, world, project_files, name, None)
    }

    /// [`Self::new`] for a game on the computer that holds its project:
    /// `project_files` come from
    /// [`snapshot_files_here`](voxel_api::Session::snapshot_files_here), and
    /// models and prefabs are read from `library`, the project's folder.
    pub fn with_library(
        dir: &Path,
        world: &str,
        project_files: Vec<(String, Vec<u8>)>,
        name: &str,
        library: Option<&Path>,
    ) -> Result<Self, String> {
        let (list, blob) = files::pack(project_files);
        files::write_copy(dir, "server", &list, &blob)?;
        let parent = dir.parent().ok_or("the game folder needs a parent folder")?;
        let mut session = Session::new(SessionConfig {
            projects_root: Some(parent.to_path_buf()),
        });
        // The copy is thrown away at the next start: no need to wait for
        // the disk on every change (what must last is in saves/).
        session.set_durable(false);
        session.set_library(library.map(Path::to_path_buf));
        session.project_open(&dir.to_string_lossy()).map_err(|e| e.to_string())?;
        session.world_open(world).map_err(|e| e.to_string())?;
        let mut log = Vec::new();
        let world_save = if session.saves_world() {
            let base = session.last_seq().map_err(|e| e.to_string())?;
            match crate::worldsave::load(dir, world) {
                Ok(Some(saved)) => match session.restore_edits(saved) {
                    Ok(n) => log.push(LogLine::Info(format!(
                        "the saved world: put back {n} changes made in earlier games"
                    ))),
                    Err(e) => log.push(LogLine::Error(format!("the saved world could not be put back: {}", e.message))),
                },
                Ok(None) => {}
                Err(e) => log.push(LogLine::Error(e)),
            }
            let saved = session.last_seq().map_err(|e| e.to_string())?;
            Some(WorldSave {
                world: world.to_string(),
                base,
                saved,
            })
        } else {
            None
        };
        let game_id = session.project_info().map(|p| p.name).unwrap_or_default();
        let (world_values, problem) = players::WorldValues::load(dir);
        if let Some(p) = problem {
            log.push(LogLine::Error(p));
        }
        let level = session.entity_list().map_err(|e| e.to_string())?;
        let spawn = DVec3::from_array(session.world_info("").map_err(|e| e.to_string())?.spawn_point);
        let (tx, events) = crossbeam_channel::unbounded();
        session.subscribe(tx);
        let world = session.sim_world().map_err(|e| e.to_string())?;
        // Rules that cannot be read break nothing else: the usual ones hold.
        let breaking = match session.breaking().and_then(|b| Ok((session.strengths(&b)?, b))) {
            Ok((ready, now)) => crate::breaking::Rules::new(now, ready),
            Err(e) => {
                log.push(LogLine::Error(format!("breaking rules: {e}")));
                let usual = Default::default();
                crate::breaking::Rules::new(Default::default(), session.strengths(&usual).unwrap_or_default())
            }
        };
        Ok(Self {
            session,
            sim: Sim::new(&level, spawn),
            clients: BTreeMap::new(),
            name: name.into(),
            rules: None,
            log,
            tick_ms: 0.0,
            away: None,
            beats: 0,
            clock: Clock::default(),
            digging: true,
            light: Light::default(),
            marks: Default::default(),
            busy: Busy::default(),
            loops: Default::default(),
            flares: Default::default(),
            paused: false,
            host: None,
            listing: Listing::default(),
            world_values,
            game_id,
            fall_limit: voxel_api::session::destruction::DEFAULT_MAX_PIECE,
            limits: Limits::default(),
            breaking,
            world_save,
            world,
            dir: dir.to_path_buf(),
            events,
            pending_events: Vec::new(),
            out: Vec::new(),
            looks: Looks::default(),
            falling: Falling::default(),
            collapses: Default::default(),
            quest_defs: Default::default(),
            at_home: None,
            assets: Weak::new(),
        })
    }

    /// The first thing a line from `from` along `dir` meets (see
    /// [`Sim::hit_scan`]); for tools.
    pub fn hit_scan(&mut self, from: DVec3, dir: DVec3, range: f64, ignore: &[EntityId]) -> Option<voxel_sim::Hit> {
        self.sim.hit_scan(&mut self.world, from, dir, range, ignore)
    }

    /// The entities an attack reaching `radius` metres around `center`
    /// touches, nearest first, walls considered (see [`Sim::hit_sphere`]).
    pub fn hit_sphere(&mut self, center: DVec3, radius: f64, ignore: &[EntityId]) -> Vec<(EntityId, f64)> {
        self.sim.hit_sphere(Some(&mut self.world), center, radius, ignore)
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
        let here = self.clients.get(&id).is_some_and(|c| c.at_home);
        let files = if here {
            self.session.snapshot_files_here()
        } else {
            self.session.snapshot_files()
        };
        let (world, files) = files.map_err(|e| e.to_string())?;
        // What the library holds, the player at home has already.
        let library = if here {
            self.session.model_hashes()
        } else {
            Ok(Default::default())
        };
        let library = library.map_err(|e| e.to_string())?;
        let seq = self.session.journal_seq().map_err(|e| e.to_string())?;
        let slot = self.clients.get_mut(&id).ok_or("no such client")?;
        slot.models.clear();
        slot.models.extend(library);
        for (p, _) in &files {
            if let Some(h) = p.strip_prefix("assets/models/").and_then(|f| f.strip_suffix(".vxm")) {
                slot.models.insert(h.to_string());
            }
        }
        slot.seq = seq;
        let mut held = Vec::new();
        if let Some(has) = &mut slot.has {
            let hashes = voxel_api::par::map(files.len(), |i| files::is_asset(&files[i].0).then(|| files::hash(&files[i].1)));
            let mut now = HashMap::new();
            for (i, h) in hashes.into_iter().enumerate() {
                let (Some(h), path) = (h, &files[i].0) else { continue };
                if has.get(path) == Some(&h) {
                    held.push((i as u32, files::hex(&h)));
                }
                now.insert(path.clone(), h);
            }
            *has = now;
        }
        let list = files.iter().map(|(p, b)| (p.clone(), b.len() as u64)).collect();
        let mut blob = Vec::new();
        let mut skip = held.iter().map(|h| h.0 as usize).peekable();
        for (i, (_, b)) in files.iter().enumerate() {
            if skip.next_if_eq(&i).is_none() {
                blob.extend_from_slice(b);
            }
        }
        self.out.push(Outgoing {
            to: id,
            msg: ServerMsg::Snapshot {
                world,
                files: list,
                held,
                seq,
            },
            blob,
        });
        Ok(())
    }

    /// The assets somebody on another computer should have before they
    /// join. None: nothing to fetch, or they will not be let in.
    pub fn assets_for(&mut self, version: u32, name: &str) -> Option<Arc<crate::fetch::Assets>> {
        if self.at_home.as_deref() == Some(name) || self.admit(version, name, true).is_err() {
            return None;
        }
        if let Some(a) = self.assets.upgrade() {
            return Some(a);
        }
        // What goes wrong here is told when they join.
        let (_, files) = self.session.snapshot_files().ok()?;
        let a = Arc::new(crate::fetch::Assets::of(files));
        self.assets = Arc::downgrade(&a);
        Some(a)
    }

    /// Tell the local network about the game while it is hosted and
    /// listed, and stop when it is not.
    fn announce(&mut self) {
        let Some(h) = self.host.as_ref() else { return };
        let beacon = h.invite().filter(|_| self.listing.listed).map(|i| {
            let host = self
                .clients
                .values()
                .find(|c| c.at_home)
                .or_else(|| self.clients.values().next())
                .map_or_else(|| self.name.clone(), |c| c.name.clone());
            crate::lan::Beacon {
                cubiq: "cubiq".into(),
                game: self.game_id.clone(),
                name: self.listing.name.clone().unwrap_or_else(|| host.clone()),
                host,
                players: self.clients.len() as u32,
                locked: !i.key.is_empty(),
                version: VERSION,
                port: i.port,
                id: 0,
            }
        });
        if let Some(h) = self.host.as_mut() {
            h.announce(beacon);
        }
    }

    /// Open games of this same game on the local network (`game.nearby`),
    /// without this one. The first call starts looking: the list fills
    /// within about a second.
    pub fn nearby(&mut self) -> Result<Vec<crate::lan::Nearby>, String> {
        nearby_of(&mut self.host, &self.game_id)
    }

    /// Going to another game did not work: the player on this computer's
    /// scripts hear it (`join_failed`).
    pub fn join_failed(&mut self, address: &str, why: &str) {
        let Some(entity) = self
            .clients
            .values()
            .find(|c| c.at_home)
            .or_else(|| self.clients.values().next())
            .map(|c| c.entity)
        else {
            return;
        };
        self.pending_events.push(SimEvent::JoinFailed {
            entity,
            address: address.into(),
            trouble: crate::host::join_trouble(why).into(),
            reason: why.into(),
        });
    }

    /// May somebody of this name join now?
    fn admit(&self, version: u32, name: &str, key_ok: bool) -> Result<(), String> {
        let refuse = |s: String| Err(s);
        if version != VERSION {
            return refuse(format!(
                "this server speaks protocol {VERSION}, the client {version}: install the same engine version on both"
            ));
        }
        if !key_ok {
            return refuse("wrong key".into());
        }
        let max = self.limits.players;
        if self.clients.len() >= max {
            return refuse(format!("the server is full ({max} players)"));
        }
        check_author_name(name).map_err(|e| e.message)?;
        if self.clients.values().any(|c| c.name == name) || ["server", "agent", "(compacted)"].contains(&name) {
            return refuse(format!("the name '{name}' is taken"));
        }
        Ok(())
    }

    /// A client said hello. On success its player is in the game.
    pub fn connect(&mut self, id: ClientId, version: u32, name: &str, key_ok: bool) -> Result<(), String> {
        self.connect_with(id, version, name, key_ok, None)
    }

    /// [`Self::connect`] for somebody who has fetched these assets
    /// ([`Self::assets_for`]).
    pub fn connect_with(
        &mut self,
        id: ClientId,
        version: u32,
        name: &str,
        key_ok: bool,
        has: Option<HashMap<String, files::Hash>>,
    ) -> Result<(), String> {
        self.admit(version, name, key_ok)?;
        let (mut data, problem) = players::load(&self.dir, name);
        data.max_values = self.limits.saved_values;
        data.max_bytes = self.limits.saved_bytes;
        // Tests and replays say how long the player was away, so they play
        // the same every time (`play_start` `away`).
        if let Some(a) = self.away {
            data.away = (a >= 0.0).then_some(a);
        }
        if let Some(p) = problem {
            log::error!("{p}");
            self.log.push(LogLine::Error(p));
        }
        let (player, entity, events) = self.sim.join(name, &mut self.world);
        let yaw = self.sim.entities.get(&entity).map_or(0.0, |e| e.yaw);
        self.clients.insert(
            id,
            ClientSlot {
                name: name.into(),
                at_home: self.at_home.take_if(|n| n == name).is_some(),
                player,
                entity,
                seq: 0,
                models: HashSet::new(),
                has,
                hud: None,
                known: Default::default(),
                tracks: Default::default(),
                sounds: Vec::new(),
                effects: Vec::new(),
                cutscene: None,
                ui: UiState::default(),
                ui_dirty: false,
                canvases: Default::default(),
                canvases_gone: Vec::new(),
                data,
                unsaved: false,
                items_dirty: true,
                quests_dirty: true,
                quests_sent: Vec::new(),
                talk: None,
                talk_dirty: false,
                acted: [0; voxel_sim::ActionKind::ALL.len()],
                held: Default::default(),
                device: Default::default(),
                pointer: None,
                light_seen: 0,
                own_light: None,
                own_light_changes: 0,
                own_light_seen: 0,
                marks_seen: 0,
                busy_seen: 0,
                loops_seen: 0,
                time_seen: 0,
                flares: Default::default(),
                flares_told: false,
                flare_sets_seen: 0,
                digging_sent: None,
                first_person: Default::default(),
                first_person_dirty: false,
                params_sent: Some(self.sim.params.clone()),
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
                yaw,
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
        // Always written as they leave: the time they left is what
        // `game.away` counts from when they come back.
        let mut c = c;
        if let Err(e) = players::save(&self.dir, &c.name, &mut c.data) {
            self.log.push(LogLine::Error(format!("saving {}: {e}", c.name)));
        }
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
            ClientMsg::Action(_) if !self.digging => {}
            ClientMsg::Act { which, aim, from } => self.act(id, which, aim, from),
            ClientMsg::Pointer(p) => self.pointer(id, p),
            ClientMsg::Control { name, down } => self.control(id, name, down),
            ClientMsg::Device { device } => {
                let Some(slot) = self.clients.get_mut(&id) else { return };
                if slot.device != device && self.pending_events.len() < 256 {
                    slot.device = device;
                    self.pending_events.push(SimEvent::Device {
                        entity,
                        device: device.name().into(),
                    });
                }
            }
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
                    if self.pending_events.len() < 256 {
                        self.pending_events.push(SimEvent::Chat { entity, text });
                    }
                }
            }
            ClientMsg::Ping { t } => self.out.push(msg(
                id,
                ServerMsg::Pong {
                    t,
                    server_tick_ms: self.tick_ms,
                },
            )),
            ClientMsg::UiClick { element, right, shift } => {
                let Some(screen) = self.clients.get(&id).and_then(|c| c.ui.screen.clone()) else {
                    return;
                };
                let ok = self.session.ui_get(&screen).is_ok_and(|l| l.takes_click(&element));
                if ok && self.pending_events.len() < 256 {
                    self.pending_events.push(SimEvent::UiClick {
                        entity,
                        screen,
                        element,
                        button: if right { "right" } else { "left" }.into(),
                        shift,
                    });
                }
            }
            ClientMsg::UiInput { element, text } => {
                let Some(screen) = self.clients.get(&id).and_then(|c| c.ui.screen.clone()) else {
                    return;
                };
                let letters = self.session.ui_get(&screen).ok().and_then(|l| l.takes_text(&element));
                if let Some(n) = letters
                    && self.pending_events.len() < 256
                {
                    // No line breaks or control letters; at most its letters.
                    let text: String = text.chars().filter(|c| !c.is_control()).take(n).collect();
                    self.pending_events.push(SimEvent::UiInput {
                        entity,
                        screen,
                        element,
                        text,
                    });
                }
            }
            ClientMsg::DialogueChoose { node, index } => self.dialogue_choose(id, &node, index as usize),
            ClientMsg::Resync | ClientMsg::ResyncAll => {
                if let (ClientMsg::ResyncAll, Some(slot)) = (&m, self.clients.get_mut(&id))
                    && let Some(has) = &mut slot.has
                {
                    has.clear();
                }
                if let Err(e) = self.send_snapshot(id) {
                    self.log.push(LogLine::Error(format!("snapshot for {name}: {e}")));
                }
            }
        }
    }

    /// A player pressed an action button. Presses that come too fast are
    /// dropped; the rest reach the rules as an event next tick.
    /// A game-made control went down or up: only ones the game made for
    /// this player count, and only changes.
    pub fn control(&mut self, id: ClientId, name: String, down: bool) {
        let Some(slot) = self.clients.get_mut(&id) else { return };
        if !slot.first_person.made_control(&name) {
            return;
        }
        let changed = if down {
            slot.held.insert(name.clone())
        } else {
            slot.held.remove(&name)
        };
        if changed && self.pending_events.len() < 256 {
            self.pending_events.push(SimEvent::Control {
                entity: slot.entity,
                name,
                down,
            });
        }
    }

    fn pointer(&mut self, id: ClientId, p: voxel_sim::Pointer) {
        let Some(slot) = self.clients.get_mut(&id) else { return };
        if !slot.first_person.pointer.events {
            return;
        }
        let Some(p) = p.checked() else { return };
        // Only the newest move of a tick is worth hearing.
        let moved = matches!(p.phase, voxel_sim::PointerPhase::Move | voxel_sim::PointerPhase::Drag);
        let entity = slot.entity;
        slot.pointer = Some(p.clone());
        if moved
            && let Some(SimEvent::Pointer { pointer, .. }) = self
                .pending_events
                .iter_mut()
                .rev()
                .find(|e| matches!(e, SimEvent::Pointer { entity: e, .. } if *e == entity))
            && pointer.phase == p.phase
        {
            **pointer = p;
            return;
        }
        if self.pending_events.len() < 256 {
            self.pending_events.push(SimEvent::Pointer {
                entity,
                pointer: Box::new(p),
            });
        }
    }

    fn act(&mut self, id: ClientId, which: voxel_sim::ActionKind, aim: [f32; 3], from: Option<[f64; 3]>) {
        // Counted in ticks run, so that presses still get through while
        // the game is paused and its tick stands still.
        let tick = self.beats;
        let Some(slot) = self.clients.get_mut(&id) else { return };
        let last = &mut slot.acted[which.index()];
        if *last != 0 && tick < *last + ACTION_TICKS {
            return;
        }
        *last = tick.max(1);
        let entity = slot.entity;
        let Some(e) = self.sim.entities.get(&entity) else { return };
        // No aim given (or nonsense): where the character looks.
        let aim = DVec3::new(aim[0] as f64, aim[1] as f64, aim[2] as f64);
        let aim = aim.is_finite().then(|| aim.try_normalize()).flatten().unwrap_or_else(|| {
            let (yaw, pitch) = (e.yaw.to_radians(), e.pitch.to_radians());
            DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos())
        });
        // A camera away from the eyes (a free pointer, a view from above)
        // aims from where it is; only games that set one up allow it.
        let fp = &slot.first_person;
        let away = fp.pointer.free || fp.pointer.world_clicks || fp.camera.third_person || fp.camera.at.is_some();
        let from = from.filter(|f| away && f.iter().all(|c| c.is_finite() && c.abs() < 1e7));
        if self.pending_events.len() < 256 {
            self.pending_events.push(SimEvent::Action {
                entity,
                which,
                aim: aim.to_array(),
                from,
            });
        }
    }

    /// What projectiles that hit something this tick do to the world:
    /// their effect and sound, and the hole explosive ones leave (the
    /// pieces that lose their support then fall, like after any dig).
    fn projectile_hits(&mut self, events: &[SimEvent]) {
        let mut holes = 0;
        for ev in events {
            let SimEvent::ProjectileHit {
                pos,
                normal,
                explode,
                effect,
                sound,
                owner,
                ..
            } = ev
            else {
                continue;
            };
            let mut material = None;
            if *explode > 0.0 {
                let at = DVec3::from_array(*pos);
                // What it blew up, for the dust: just under the surface.
                let inside = at - DVec3::from_array(*normal) * (voxel_sim::VoxelWorld::voxel_size(&self.world) * 0.5);
                material = self
                    .session
                    .voxel_get(&[inside.to_array()])
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .filter(|v| v.solid)
                    .map(|v| v.material_name);
                if holes < MAX_EXPLOSIONS_PER_TICK {
                    holes += 1;
                    let strike = crate::breaking::Strike {
                        at,
                        reach: explode.max(0.05),
                        power: voxel_api::breaking::USUAL_POWER,
                        dir: None,
                        push: 6.0,
                        chunks: 10,
                        world: true,
                        objects: true,
                        by: *owner,
                    };
                    if let Err(e) = self.access(|a| a.strike(&strike)) {
                        self.log.push(LogLine::Error(format!("explosion: {e}")));
                    }
                }
                let fx = EffectCue {
                    name: "debris".into(),
                    pos: *pos,
                    dir: Some(*normal),
                    material: material.clone(),
                };
                queue_effect(&mut self.clients, &self.sim, &fx, None);
            }
            if !effect.is_empty() {
                let fx = EffectCue {
                    name: effect.clone(),
                    pos: *pos,
                    dir: Some(*normal),
                    material: material.clone(),
                };
                queue_effect(&mut self.clients, &self.sim, &fx, None);
            }
            if !sound.is_empty() {
                let cue = SoundCue {
                    group: None,
                    name: sound.clone(),
                    pos: Some(*pos),
                    volume: 1.0,
                    material,
                    by: None,
                };
                queue_sound(&mut self.clients, &self.sim, &cue, None);
            }
        }
    }

    /// A player picked the answer `index` (of those shown) at `node`.
    fn dialogue_choose(&mut self, id: ClientId, node: &str, index: usize) {
        let Some(slot) = self.clients.get_mut(&id) else { return };
        let Some(talk) = &slot.talk else { return };
        if !node.is_empty() && node != talk.view.node {
            return;
        }
        let name = talk.view.name.clone();
        let dialogue = self.session.dialogue_get(&name).ok();
        let Some(p) = talk.pick(dialogue.as_ref(), index, &slot.name, &mut slot.data) else {
            return;
        };
        let entity = slot.entity;
        let ended = p.next.is_none();
        slot.unsaved |= p.changed;
        slot.quests_dirty |= p.changed;
        slot.talk = p.next;
        slot.talk_dirty = true;
        self.log.extend(p.problems.into_iter().map(LogLine::Error));
        if self.pending_events.len() < 256 {
            self.pending_events.push(SimEvent::DialogueChoice {
                entity,
                dialogue: name.clone(),
                node: p.node,
                choice: p.choice,
            });
            if ended {
                self.pending_events.push(SimEvent::DialogueEnd { entity, dialogue: name });
            }
        }
    }

    /// Write everything the game keeps between sessions that changed:
    /// players' data and, when the world saves, its changes.
    pub fn save_all(&mut self) {
        self.save_players();
        self.save_world();
    }

    /// Whether the game keeps changes to its world between sessions.
    pub fn saves_world(&self) -> bool {
        self.world_save.is_some()
    }

    /// Write the world's changes since the game started, when the world
    /// saves and something changed since the last write.
    pub fn save_world(&mut self) {
        let Some(ws) = &self.world_save else { return };
        let Ok(last) = self.session.last_seq() else { return };
        if last == ws.saved {
            return;
        }
        let r = self
            .session
            .edits_after(ws.base)
            .map_err(|e| e.message)
            .and_then(|edits| crate::worldsave::save(&self.dir, &ws.world, &edits));
        match r {
            Ok(()) => {
                if let Some(ws) = self.world_save.as_mut() {
                    ws.saved = last;
                }
            }
            Err(e) => self.log.push(LogLine::Error(format!("saving the world: {e}"))),
        }
    }

    /// Write the data of every player whose data changed since it was
    /// last written.
    pub fn save_players(&mut self) {
        let now = players::unix_now();
        for c in self.clients.values_mut() {
            // Also unchanged data now and then, so a game that is closed
            // without a goodbye still knows about when they were last here.
            let stale = c.data.saved_at.is_none_or(|t| now.saturating_sub(t) >= STAMP_EVERY);
            if c.unsaved || stale {
                match players::save(&self.dir, &c.name, &mut c.data) {
                    Ok(()) => c.unsaved = false,
                    Err(e) => self.log.push(LogLine::Error(format!("saving {}: {e}", c.name))),
                }
            }
        }
        if let Err(e) = self.world_values.save(&self.dir) {
            self.log.push(LogLine::Error(format!("saving the world's values: {e}")));
        }
    }

    fn action(&mut self, entity: EntityId, name: &str, a: &Action) -> Result<(), String> {
        let e = self.sim.entities.get(&entity).ok_or("you have no character")?;
        let eye = e.pos() + DVec3::Y * self.sim.eye_height_of(entity);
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
                    .any(|o| voxel_sim::hit::hit_box(o, &self.sim.params).is_some_and(|b| o.character.is_some() && b.overlaps(&body)));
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
        let (sound, material) = match a {
            Action::Dig { .. } => (
                "dig",
                self.session
                    .voxel_get(&[at.to_array()])
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .filter(|v| v.solid)
                    .map(|v| v.material_name),
            ),
            Action::Build { material, .. } => ("build", Some(material.clone())),
        };
        if matches!(a, Action::Dig { .. }) && self.breaking.now != Default::default() {
            // Some things hold.
            let strike = crate::breaking::Strike {
                at,
                reach: radius,
                power: voxel_api::breaking::USUAL_POWER,
                dir: None,
                push: 0.0,
                chunks: 0,
                world: true,
                objects: false,
                by: Some(entity),
            };
            if self.access(|acc| acc.strike(&strike))?.broken.is_empty() {
                return Err("that does not break".into());
            }
        } else {
            self.session.edit(name, &[op], None).map_err(|e| e.message)?;
        }
        let fx = EffectCue {
            name: "dust".into(),
            pos: at.to_array(),
            dir: None,
            material: material.clone(),
        };
        queue_effect(&mut self.clients, &self.sim, &fx, None);
        let cue = SoundCue {
            group: None,
            name: sound.into(),
            pos: Some(at.to_array()),
            volume: 1.0,
            material,
            by: Some(entity.0),
        };
        queue_sound(&mut self.clients, &self.sim, &cue, None);
        Ok(())
    }

    /// Sounds for what happened this tick: pieces breaking off, bodies
    /// landing, things falling into water.
    fn event_sounds(&mut self, events: &[SimEvent]) {
        for ev in events {
            if let SimEvent::EnterWater { entity } = ev {
                let Some(e) = self.sim.entities.get(entity) else { continue };
                let fx = EffectCue {
                    name: "splash".into(),
                    pos: e.pos,
                    dir: None,
                    material: Some("water".into()),
                };
                queue_effect(&mut self.clients, &self.sim, &fx, None);
                let cue = SoundCue {
                    group: None,
                    name: "impact".into(),
                    pos: Some(e.pos),
                    volume: 0.6,
                    material: Some("water".into()),
                    by: None,
                };
                queue_sound(&mut self.clients, &self.sim, &cue, None);
                continue;
            }
            let (id, name, volume) = match ev {
                SimEvent::BrokeOff { entity, voxels } => (*entity, "break", (*voxels as f32 / 2000.0).clamp(0.4, 1.0)),
                SimEvent::Impact { entity, speed } => (*entity, "impact", ((*speed as f32 - 2.0) / 8.0).clamp(0.2, 1.0)),
                _ => continue,
            };
            let Some(e) = self.sim.entities.get(&id) else { continue };
            let material = e.props.get("material").and_then(|m| m.as_str()).map(str::to_string);
            let fx = EffectCue {
                name: if name == "break" { "debris" } else { "dust" }.into(),
                pos: e.pos,
                dir: None,
                material: material.clone(),
            };
            queue_effect(&mut self.clients, &self.sim, &fx, None);
            let cue = SoundCue {
                group: None,
                name: name.into(),
                pos: Some(e.pos),
                volume,
                material,
                by: None,
            };
            queue_sound(&mut self.clients, &self.sim, &cue, None);
        }
    }

    fn run_rules(&mut self, events: &[SimEvent]) {
        if let Some(mut r) = self.rules.take() {
            self.access(|acc| r.on_tick(acc, events));
            self.rules = Some(r);
        }
    }

    /// Run code beside a script of the game (see [`GameRules::eval`]).
    pub fn eval(&mut self, ask: &EvalAsk) -> Result<Eval, String> {
        let Some(mut r) = self.rules.take() else {
            return Err("this game has no scripts".into());
        };
        let done = self.access(|acc| r.eval(acc, ask));
        self.rules = Some(r);
        done
    }

    /// Change the game the way its rules do (give items, set saved data,
    /// light): for tools and tests.
    pub fn access<R>(&mut self, f: impl FnOnce(&mut CoreAccess<'_>) -> R) -> R {
        let mut acc = CoreAccess {
            sim: &mut self.sim,
            session: &mut self.session,
            clients: &mut self.clients,
            out: &mut self.out,
            log: &mut self.log,
            world: &mut self.world,
            events: &mut self.pending_events,
            digging: &mut self.digging,
            light: &mut self.light,
            fall_limit: &mut self.fall_limit,
            marks: &mut self.marks,
            busy: &mut self.busy,
            loops: &mut self.loops,
            flares: &mut self.flares,
            limits: &mut self.limits,
            breaking: &mut self.breaking,
            collapses: &mut self.collapses,
            paused: &mut self.paused,
            host: &mut self.host,
            listing: &mut self.listing,
            game_id: &self.game_id,
            world_values: &mut self.world_values,
            now: if self.clock.now > 0.0 {
                self.clock.now
            } else {
                players::unix_now_exact()
            },
        };
        f(&mut acc)
    }

    /// One fixed step: world changes, simulation, rules, then each
    /// client's update.
    /// Real time, UTC seconds, as scripts see it this tick (`game.now`).
    pub fn now_utc(&self) -> f64 {
        self.clock.now
    }

    /// From now on scripts see this time, UTC seconds, and it runs on with
    /// the ticks (paused ones too), not with the computer's clock: play
    /// tests and replays set it so they play the same every time.
    pub fn set_clock(&mut self, utc: f64) {
        self.clock.set = Some((utc, self.beats));
        self.clock.now = utc;
    }

    /// Whether a time was set ([`Self::set_clock`]).
    pub fn clock_is_set(&self) -> bool {
        self.clock.set.is_some()
    }

    /// Back to the computer's clock.
    pub fn real_clock(&mut self) {
        self.clock.set = None;
        self.clock.now = players::unix_now_exact();
    }

    pub fn tick(&mut self) {
        self.beats += 1;
        self.clock.now = match self.clock.set {
            Some((utc, from)) => utc + (self.beats - from) as f64 * voxel_sim::DT,
            None => players::unix_now_exact(),
        };
        if self.beats % u64::from(voxel_sim::TICK_HZ) == 1 {
            self.announce();
        }
        if self.paused {
            return self.paused_tick();
        }
        let t0 = Instant::now();
        let mut entities_changed = false;
        let mut boxes = Vec::new();
        for e in self.events.try_iter() {
            match e {
                Event::WorldChanged { min, max, adds_only, .. } => boxes.push((DVec3::from_array(min), DVec3::from_array(max), adds_only)),
                Event::EntitiesChanged { .. } => entities_changed = true,
                _ => {}
            }
        }
        // Nothing hangs where a building stood, only beside it.
        let mut cuts = Vec::new();
        let fallen = self.tend_collapses(&mut cuts);
        for e in self.events.try_iter() {
            if let Event::WorldChanged { min, max, .. } = e {
                boxes.push((DVec3::from_array(min), DVec3::from_array(max), true));
            }
        }
        boxes.extend(cuts.into_iter().map(|(lo, hi)| (lo, hi, false)));
        let mut events = std::mem::take(&mut self.pending_events);
        events.extend(fallen);
        events.extend(self.break_loose(&mut boxes, true));
        for (lo, hi, _) in &boxes {
            self.world.forget(*lo, *hi);
        }
        events.extend(self.sim.step(&mut self.world));
        self.event_sounds(&events);
        self.projectile_hits(&events);
        self.access(|a| {
            a.tend_bodies();
            a.tend_breakables(&events);
        });
        self.run_rules(&events);
        // Scripts may have edited the world during the tick.
        let mut boxes: Vec<(DVec3, DVec3, bool)> = self
            .events
            .try_iter()
            .filter_map(|e| match e {
                Event::WorldChanged { min, max, adds_only, .. } => Some((DVec3::from_array(min), DVec3::from_array(max), adds_only)),
                _ => None,
            })
            .collect();
        if !boxes.is_empty() {
            let broke = self.break_loose(&mut boxes, false);
            self.event_sounds(&broke);
            self.pending_events.extend(broke);
            for (lo, hi, _) in &boxes {
                self.world.forget(*lo, *hi);
            }
        }
        if self.sim.tick.is_multiple_of(SAVE_EVERY) {
            self.save_all();
        }
        let level = if entities_changed {
            self.session.entities_bytes().ok()
        } else {
            None
        };
        // Loops on entities that are gone stop, and so do the own slots of
        // players who left.
        let gone: Vec<u32> = self
            .loops
            .list
            .iter()
            .flat_map(|l| l.entity.into_iter().chain(l.player))
            .filter(|e| !self.sim.entities.contains_key(&EntityId(*e)))
            .collect();
        for e in gone {
            self.loops.forget_entity(e);
        }
        for (cue, only) in self.marks.step(&self.sim) {
            queue_effect(&mut self.clients, &self.sim, &cue, only);
        }
        let news = self.flares.step(&self.sim);
        for c in self.clients.values_mut() {
            queue_flares(c, &self.sim, &news);
        }
        self.tell_paused();
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        // Entity updates go out at half the tick rate; clients interpolate.
        let shown = (!ids.is_empty() && self.sim.tick.is_multiple_of(crate::STATE_EVERY)).then(|| self.shown());
        for id in ids {
            if let Err(e) = self.update_client(id, level.as_deref(), shown.as_deref()) {
                self.log.push(LogLine::Error(format!("update for client {id}: {e}")));
            }
        }
        self.tick_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    /// A tick while paused: the clock and the world stand still; what
    /// players did (clicks, chat, actions) still reaches the scripts, and
    /// clients still hear about screens and menus.
    fn paused_tick(&mut self) {
        let t0 = Instant::now();
        self.sim.hold_inputs();
        let events = std::mem::take(&mut self.pending_events);
        self.run_rules(&events);
        for e in self.events.try_iter() {
            if let Event::WorldChanged { min, max, .. } = e {
                self.world.forget(DVec3::from_array(min), DVec3::from_array(max));
            }
        }
        self.tell_paused();
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        // States still go out at half the tick rate (nothing moves, so they
        // are small): screens, menus, texts and sounds scripts change while
        // paused reach the players. The game's tick stands still, so this
        // counts ticks run.
        let shown = (!ids.is_empty() && self.beats.is_multiple_of(crate::STATE_EVERY)).then(|| self.shown());
        for id in ids {
            if let Err(e) = self.update_client(id, None, shown.as_deref()) {
                self.log.push(LogLine::Error(format!("update for client {id}: {e}")));
            }
        }
        self.tick_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    /// Players see whether the game is paused (their client stops
    /// predicting movement).
    fn tell_paused(&mut self) {
        let paused = self.paused;
        for c in self.clients.values_mut() {
            if c.first_person.paused != paused {
                c.first_person.paused = paused;
                c.first_person_dirty = true;
            }
        }
    }

    /// After voxels changed in `boxes` (min, max, only added material):
    /// wake bodies there, and let pieces that lost their support fall as
    /// debris. Boxes the pieces left empty are added to `boxes`.
    fn break_loose(&mut self, boxes: &mut Vec<(DVec3, DVec3, bool)>, start_of_tick: bool) -> Vec<SimEvent> {
        let mut out = Fell::default();
        let mut at = Place {
            session: &mut self.session,
            sim: &mut self.sim,
            log: &mut self.log,
            limit: self.fall_limit,
        };
        for (lo, hi, adds_only) in boxes.iter() {
            at.sim.wake_bodies(*lo - DVec3::ONE, *hi + DVec3::ONE);
            // Adding material never cuts anything loose: building is cheap.
            if !adds_only {
                self.falling.cut(&mut at, *lo, *hi, &mut out);
            }
        }
        if start_of_tick {
            self.falling.tick(&mut at, &mut out);
        }
        // What rested on a piece moves too.
        for (lo, hi) in &out.left {
            at.sim.wake_bodies(*lo - DVec3::ONE, *hi + DVec3::ONE);
        }
        boxes.extend(out.left.iter().map(|(lo, hi)| (*lo, *hi, true)));
        if !boxes.is_empty() {
            at.bound_bodies();
        }
        if !out.left.is_empty() {
            // The changes that lifted the pieces out do not start another
            // search.
            for _ in self.events.try_iter() {}
        }
        out.events
    }

    /// Every entity as clients see it now, in order of id.
    fn shown(&mut self) -> Vec<Shown> {
        let mut out = Vec::with_capacity(self.sim.entities.len());
        for e in self.sim.entities.values() {
            let view = EntityView::of(e).rounded();
            let sig = view.signature();
            let looks = &mut self.looks;
            let look = match looks.of.get(&view.id) {
                Some((s, n)) if *s == sig => *n,
                _ => {
                    looks.changes += 1;
                    looks.of.insert(view.id, (sig, looks.changes));
                    looks.changes
                }
            };
            out.push(Shown {
                pos: e.pos(),
                known: Known {
                    id: view.id,
                    look,
                    moved: view.moved(),
                    turned: view.turned(),
                },
                step: (e.kind == voxel_sim::entity::kinds::PLATFORM && e.size.is_some()).then(|| self.sim.platform_step(e.id)),
                view,
            });
        }
        if self.looks.of.len() > out.len() {
            let sim = &self.sim;
            self.looks.of.retain(|id, _| sim.entities.contains_key(&EntityId(*id)));
        }
        out
    }

    /// `shown`: the entities, on ticks that send a state.
    fn update_client(&mut self, id: ClientId, level: Option<&[u8]>, shown: Option<&[Shown]>) -> Result<(), String> {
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
        let Some(shown) = shown else { return Ok(()) };
        let slot = self.clients.get_mut(&id).ok_or("gone")?;
        let me = self.sim.entities.get(&slot.entity).map(|e| e.pos()).unwrap_or_default();
        let mut entities = Vec::new();
        let mut moves = Vec::new();
        let mut turns = Vec::new();
        let mut seen = Vec::with_capacity(slot.known.len() + 8);
        let mut platforms = Vec::new();
        let mut gone = Vec::new();
        // Both lists are in order of id: walk them side by side.
        let mut before = slot.known.iter().peekable();
        for s in shown {
            let now = s.known;
            // A building that comes down is seen from anywhere: the world is
            // drawn that far too.
            if now.id != slot.entity.0 && s.view.collapse.is_none() && s.pos.distance(me) > AREA_RADIUS {
                continue;
            }
            if let Some(step) = s.step {
                // Sent only when it stops going where the client thinks.
                if !slot.tracks.get(&now.id).is_some_and(|t| t.predicts(s.pos, step, self.sim.tick)) {
                    let t = crate::platforms::Track {
                        pos: s.pos,
                        step,
                        tick: self.sim.tick,
                    };
                    platforms.push(t.to_wire(now.id));
                    slot.tracks.insert(now.id, t);
                }
            }
            while let Some(k) = before.next_if(|k| k.id < now.id) {
                gone.push(k.id);
            }
            match before.next_if(|k| k.id == now.id) {
                Some(k) if k.look == now.look => {
                    if k.moved != now.moved {
                        moves.push(now.moved);
                    }
                    if k.turned != now.turned
                        && let Some(t) = now.turned
                    {
                        turns.push(t);
                    }
                }
                _ => entities.push(s.view.clone()),
            }
            seen.push(now);
        }
        gone.extend(before.map(|k| k.id));
        for id in &gone {
            slot.tracks.remove(id);
        }
        slot.known = seen;
        // Runtime models (debris) go before the state that shows them.
        let need: Vec<String> = entities
            .iter()
            .filter_map(|e| e.model.as_deref()?.strip_prefix('#')?.split(voxel_api::fracture::CUT).next())
            .filter(|h| !slot.models.contains(*h))
            .map(str::to_string)
            .collect();
        for h in need {
            let bytes = self.session.model_blob(&h).map_err(|e| e.to_string())?;
            self.out.push(Outgoing {
                to: id,
                msg: ServerMsg::Model { hash: h.clone() },
                blob: bytes,
            });
            self.clients.get_mut(&id).ok_or("gone")?.models.insert(h);
        }
        let params = self.sim.params_of(self.clients.get(&id).ok_or("gone")?.entity);
        let slot = self.clients.get_mut(&id).ok_or("gone")?;
        let sounds = std::mem::take(&mut slot.sounds);
        let effects = std::mem::take(&mut slot.effects);
        let mut news = std::mem::take(&mut slot.flares);
        let flares = if std::mem::replace(&mut slot.flares_told, true) {
            news.starts.drain(..).map(|(c, _)| c).collect()
        } else {
            self.flares.for_new(slot.entity)
        };
        // A cutscene ends by itself after its length.
        if slot
            .cutscene
            .as_ref()
            .is_some_and(|c| self.sim.tick as f64 > c.start as f64 + c.seconds * voxel_sim::TICK_HZ as f64)
        {
            slot.cutscene = None;
        }
        // The quest log, when the player's saved data changed it.
        let mut quests = None;
        if let Some(slot) = self.clients.get_mut(&id)
            && std::mem::take(&mut slot.quests_dirty)
        {
            let log = crate::quests::log(&self.session, &slot.data, &mut self.quest_defs);
            if log != slot.quests_sent {
                slot.quests_sent = log.clone();
                quests = Some(log);
            }
        }
        let mut canvases = Vec::new();
        if let Some(slot) = self.clients.get_mut(&id) {
            for name in std::mem::take(&mut slot.canvases_gone) {
                canvases.push(crate::canvas::CanvasNews {
                    name,
                    gone: true,
                    ..Default::default()
                });
            }
            for (name, c) in slot.canvases.iter_mut().filter(|(_, c)| c.dirty()) {
                canvases.push(c.news(name));
            }
        }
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
            turns,
            gone,
            platforms,
            sounds,
            effects,
            flares,
            flare_stops: news.stops,
            flare_sets: (slot.flare_sets_seen != self.flares.set_changes).then(|| self.flares.sets.clone()),
            hud: slot.hud.clone(),
            cutscene: slot.cutscene.clone(),
            ui: slot.ui_dirty.then(|| slot.ui.clone()),
            dialogue: slot
                .talk_dirty
                .then(|| slot.talk.as_ref().map(|t| t.view.clone()).unwrap_or_default()),
            items: slot.items_dirty.then(|| slot.data.items.clone()),
            quests,
            light: (slot.light_seen != self.light.changes || slot.own_light_seen != slot.own_light_changes)
                .then(|| slot.own_light.clone().or_else(|| self.light.cue.clone()))
                .flatten(),
            digging: (slot.digging_sent != Some(self.digging)).then_some(self.digging),
            first_person: slot.first_person_dirty.then(|| slot.first_person.clone()),
            params: (slot.params_sent.as_ref() != Some(&params)).then(|| params.clone()),
            marks: (slot.marks_seen != self.marks.changes).then(|| self.marks.for_player(slot.entity)),
            busy: (slot.busy_seen != self.busy.changes).then(|| self.busy.list.clone()),
            loops: (slot.loops_seen != self.loops.changes).then(|| self.loops.for_player(slot.entity)),
            time: (slot.time_seen != self.sim.slows.changes).then(|| self.sim.slows.list.clone()),
            canvases,
        };
        if let Some(s) = self.clients.get_mut(&id) {
            s.ui_dirty = false;
            s.talk_dirty = false;
            s.items_dirty = false;
            s.light_seen = self.light.changes;
            s.own_light_seen = s.own_light_changes;
            s.marks_seen = self.marks.changes;
            s.busy_seen = self.busy.changes;
            s.loops_seen = self.loops.changes;
            s.time_seen = self.sim.slows.changes;
            s.flare_sets_seen = self.flares.set_changes;
            s.digging_sent = Some(self.digging);
            s.first_person_dirty = false;
            s.params_sent = Some(params);
        }
        self.out.push(msg(id, ServerMsg::State(state)));
        Ok(())
    }
}

impl Drop for ServerCore {
    /// A server that stops keeps what its players earned.
    fn drop(&mut self) {
        self.save_all();
    }
}
