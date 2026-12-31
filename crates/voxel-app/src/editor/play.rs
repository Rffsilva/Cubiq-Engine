//! Play mode: the editor becomes a game client. Single player runs a game
//! server inside the editor (the same server others can join), so there
//! is one code path for single player and multiplayer.

use std::path::{Path, PathBuf};
use std::time::Instant;
use voxel_egui::egui;

use glam::{DVec3, IVec3};
use voxel_anim::Passed;
use voxel_api::SessionHandle;
use voxel_api::flare_run::{Body, Cue, Eyes, Flares, Moment};
use voxel_api::query::RayHit;
use voxel_net::client::{Controls, GameClient};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::Action;
use voxel_net::server::{GameServer, ServerConfig};
use voxel_render::ObjectInstance;

use voxel_api::session::act::{Actor, CUBE, Cast, act, moving};

use super::figures::{Animators, ModelRef, RigCache, carried, figure_carrying};

/// Object model id of the built-in player figure.
pub const PLAYER_MODEL: u64 = 0xF1A7_0000_0000_0001;

/// How a game is started from the editor.
#[derive(Clone, Debug)]
pub enum Start {
    /// A server inside the editor that only this machine can reach.
    Single,
    /// A server inside the editor that others can join on `port`.
    Host { port: u16 },
    /// Someone else's server.
    Join { addr: String, key: String },
}

/// A click on a button or slot of the game screen.
#[derive(Clone, Debug, PartialEq)]
pub struct UiClick {
    pub id: String,
    pub right: bool,
    pub shift: bool,
}

/// What the UI shows and collects while playing.
#[derive(Clone, Debug, Default)]
pub struct PlayUi {
    pub title: String,
    pub controls: Controls,
    /// Left click: dig here. Shift+left: build here.
    pub dig: Option<RayHit>,
    pub build: Option<RayHit>,
    /// Action buttons pressed this frame (left click or F: primary, right
    /// click: secondary, E: interact), each with the direction aimed in.
    pub press: Vec<(voxel_sim::ActionKind, [f64; 3])>,
    /// Where this frame's presses are aimed from when they go through the
    /// free mouse pointer: the camera.
    pub press_from: Option<[f64; 3]>,
    /// What the free mouse pointer did, for games that hear it.
    pub pointer_out: Vec<voxel_sim::Pointer>,
    /// Where on the screen (0 to 1) the button held down went down.
    pub pointer_start: Option<[f64; 2]>,
    /// Game-made controls (`game.set_keys{controls = ...}`) held down now.
    pub held_controls: std::collections::BTreeSet<String>,
    /// The controller in the player's hands, as it is held now.
    pub pad_now: Option<(voxel_net::pad::Device, voxel_net::pad::PadState)>,
    pub pad_reader: voxel_net::pad::Reader,
    /// What it does this frame.
    pub pad: voxel_net::pad::PadFrame,
    /// What the player plays with: what they touched last.
    pub device: voxel_net::pad::Device,
    /// Where the controller stands: the button of a menu, the answer of a
    /// conversation.
    pub pad_at: voxel_net::padmenu::PadAt,
    /// A menu, a conversation or the inventory shows (last frame).
    pub menu: bool,
    /// Mouse wheel turned but not yet a whole step (in steps).
    pub wheel: f32,
    /// The game lets players dig and build with their clicks.
    pub digging: bool,
    pub hud: Option<String>,
    /// Long jobs the game says it is doing (`game.busy`, `game.job`).
    pub busy: Vec<voxel_net::proto::BusyLine>,
    /// The game screen the server shows this player, with its values.
    pub screen: Option<(
        std::sync::Arc<voxel_ui::Layout>,
        std::collections::BTreeMap<String, serde_json::Value>,
    )>,
    /// The inventory and quest log is open (the I key toggles it).
    pub inventory_open: bool,
    /// The inventory screen and its values, while it is open.
    pub inventory: Option<(
        std::sync::Arc<voxel_ui::Layout>,
        std::collections::BTreeMap<String, serde_json::Value>,
    )>,
    /// The conversation's screen and its values, while the player is in one.
    pub talk: Option<(
        std::sync::Arc<voxel_ui::Layout>,
        std::collections::BTreeMap<String, serde_json::Value>,
    )>,
    /// The three while they are written in the Glass language, in that order.
    pub glass: std::rc::Rc<std::cell::RefCell<[super::glass::Layer; 3]>>,
    /// Where the conversation was last drawn: its place in the dialogue.
    pub talk_node: String,
    /// A button of the game screen was clicked (its id).
    pub ui_click: Option<UiClick>,
    /// What is typed into the game screen's inputs.
    pub typing: super::screens::Typing,
    /// Inputs finished this frame: (id, text).
    pub ui_inputs: Vec<(String, String)>,
    /// Pictures of the items screens show.
    pub icons: super::screens::Icons,
    /// The arm, held thing and block outline scripts gave the player.
    pub first_person: voxel_net::proto::FirstPerson,
    /// Where the player's eyes are drawn: the block outline's reach is
    /// counted from them, also with the camera behind them.
    pub eye: [f64; 3],
    /// Labels, rising text, beams and rings to draw this frame.
    pub marks: Vec<ShownMark>,
    pub hand: std::rc::Rc<std::cell::RefCell<super::hands::HandState>>,
    /// The conversation the player is in.
    pub dialogue: Option<voxel_net::proto::DialogueView>,
    /// An answer of the conversation was picked (from 0).
    pub dialogue_choose: Option<u32>,
    /// The items the player holds.
    pub items: std::collections::BTreeMap<String, u32>,
    pub messages: Vec<String>,
    pub stats: String,
    pub ready: bool,
}

impl PlayUi {
    /// What was done on a Glass screen goes to the game.
    pub fn did(&mut self, done: super::glass::Done, shift: bool) {
        if let Some(id) = done.clicks.into_iter().next() {
            self.ui_click = Some(UiClick { id, right: false, shift });
        }
        self.ui_inputs.extend(done.changes);
    }

    /// Read the controller for this frame. `menu`: something on the screen
    /// has the controls.
    pub fn read_pad(&mut self, ui: &egui::Ui, menu: bool, dt: f64) {
        let f = &self.first_person;
        if f.pad.on
            && let Some((device, s)) = &self.pad_now
            && !s.idle()
        {
            self.device = *device;
        } else if ui.input(|i| i.pointer.delta().length() > 4.0 || i.events.iter().any(touched)) {
            self.device = Default::default();
        }
        // None in reach: all is let go.
        let none = Default::default();
        let s = self.pad_now.as_ref().map_or(&none, |p| &p.1);
        self.pad = self.pad_reader.read(s, &f.pad, &f.keys, menu, dt);
    }

    /// Where a controller points on a screen that is not written in Glass:
    /// the middle of the button it stands on.
    pub fn pad_point(&mut self, rect: egui::Rect) -> Option<egui::Pos2> {
        let (l, v) = self.inventory.as_ref().or(self.screen.as_ref())?;
        if !self.menu || self.dialogue.is_some() || l.glass.is_some() {
            self.pad_at.focus = None;
            return None;
        }
        let placed = l.place(rect.width() as f64, rect.height() as f64, v);
        let way = self.pad.way;
        self.pad_at.focus = voxel_ui::steer(&placed, self.pad_at.focus.as_deref(), way);
        let at = placed.iter().find(|p| Some(&p.id) == self.pad_at.focus.as_ref())?;
        let r = at.rect.map(|x| x as f32);
        Some(rect.min + egui::vec2(r[0] + r[2] * 0.5, r[1] + r[3] * 0.5))
    }

    /// Lay out the Glass screens for this frame, and take the keys, typing
    /// and slider drags on them.
    pub fn glass_frame(&mut self, ui: &mut egui::Ui, rect: egui::Rect, ppp: f32, pointer: Option<egui::Pos2>, paused: bool, now: f64) {
        let layers = self.glass.clone();
        let mut done = super::glass::Done::default();
        let (pressed, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        for (i, l) in layers.borrow_mut().iter_mut().enumerate() {
            let shown = [&self.screen, &self.inventory, &self.talk][i];
            let Some((s, v)) = shown.as_ref().and_then(|(l, v)| Some((l.glass.as_ref()?, v))) else {
                l.clear();
                continue;
            };
            // The one on top has the mouse and the keys.
            let covered = [self.inventory.is_some() || self.dialogue.is_some(), self.dialogue.is_some(), false][i];
            let mine = !paused && !covered;
            // New answers: stand on the first again.
            if i == 2
                && let Some(d) = self.dialogue.as_ref().filter(|d| d.node != self.talk_node)
            {
                self.talk_node.clone_from(&d.node);
                l.clear_focus();
            }
            let at = pointer.filter(|_| mine);
            l.draw(s, v, rect, ppp, at, down, now, self.icons.time);
            if !mine {
                continue;
            }
            let p = at.map(|p| l.pixel(p, ppp));
            l.drag(s, v, p, pressed, down, now, &mut done);
            if !ui.ctx().egui_wants_keyboard_input() {
                ui.input(|k| l.keys(s, v, k, &super::ui::key_pressed, &mut done));
            }
            l.pad(s, v, &self.pad, &mut done);
            let inputs = l.inputs(ppp);
            match i {
                2 => {
                    let answer = done.clicks.drain(..).find_map(|id| id.strip_prefix("answer.")?.parse::<u32>().ok());
                    self.dialogue_choose = answer.filter(|n| *n > 0).map(|n| n - 1).or(self.dialogue_choose);
                }
                1 if done.clicks.iter().any(|id| id == "close") => {
                    self.inventory_open = false;
                    done.clicks.clear();
                }
                _ => {}
            }
            if let Some(stage) = &mut l.stage {
                self.ui_inputs
                    .extend(super::screens::type_in(ui, rect, inputs, &mut self.typing, Some(stage)));
            }
        }
        self.did(done, ui.input(|i| i.modifiers.shift));
    }
}

/// The player used the keyboard or a mouse button.
fn touched(e: &egui::Event) -> bool {
    matches!(
        e,
        egui::Event::Key { pressed: true, .. } | egui::Event::PointerButton { pressed: true, .. } | egui::Event::MouseWheel { .. }
    )
}

/// How a player sees their own body now.
struct Inside {
    body: voxel_anim::own::OwnBody,
    eye: f64,
    pitch: f64,
}

impl Inside {
    fn pose(&self, rig: &voxel_anim::Rig, local: &mut voxel_anim::LocalPose, scale: Option<f64>) {
        let own = voxel_api::session::figures::Own {
            body: &self.body,
            eye: self.eye,
            pitch: self.pitch,
        };
        own.pose(rig, local, scale.unwrap_or(1.0));
    }
}

/// A rig, how its player sees themselves, and the rig drawn for that.
type OwnRig = (
    std::sync::Arc<voxel_anim::Rig>,
    voxel_anim::own::OwnBody,
    std::sync::Arc<voxel_anim::Rig>,
);

pub struct Play {
    pub server: Option<GameServer>,
    pub client: GameClient,
    started: Instant,
    last_ping: f64,
    pub title: String,
    /// Requests of this game already done (`game.join`, `game.leave`,
    /// `game.play_together`).
    pub travels: u32,
    pub togethers: u32,
    /// The client's world is on screen.
    pub shown: bool,
    /// Reloads scripts into the server inside the editor when they change.
    scripts: Option<voxel_script::Watcher>,
    rigs: RigCache,
    /// Smooth people and models by the name in their rig, smooth things by
    /// the name of their model, and all of them to draw now.
    persons: std::collections::HashMap<String, Option<voxel_api::people::Source>>,
    /// The smooth body each entity was last drawn with.
    bodies: std::collections::HashMap<u32, voxel_api::people::Moved>,
    things: std::collections::HashMap<String, Option<voxel_api::people::mould::Saved>>,
    pub people: Vec<voxel_api::people::ScenePerson>,
    animators: Animators,
    /// Everyone in view as their clips pose them, this frame.
    stage: std::collections::HashMap<u32, Actor>,
    /// Clip events of figures since the sound last took them: (feet, name).
    pub clip_events: Vec<(DVec3, String, u32)>,
    /// Effects written in Flare, as this screen shows them.
    pub flares: Flares,
    /// The player's hand as it is drawn in first person.
    hand: super::hands::HandState,
    /// The own rig as its player sees it, and what it was made from.
    own_rig: Option<OwnRig>,
    /// A cutscene has the camera.
    watching: bool,
    /// Who is in the picture while a backdrop hides the world.
    pub alone: Option<voxel_api::flare_run::Alone>,
    /// Boxes of carried and plain models in metres, for the effects on them.
    sizes: std::collections::HashMap<String, Option<DVec3>>,
    /// What went wrong before the first frame, for the log.
    early: Vec<String>,
}

/// A game being started on a thread of its own: reading a large project
/// takes seconds, and a window that does not answer looks broken (dev team
/// issue #164).
pub struct Starting {
    pub how: Start,
    pub done: crossbeam_channel::Receiver<Result<Play, String>>,
    /// The thread it is started on. Without `done`, it ends the game
    /// again as soon as it is there.
    pub thread: std::thread::JoinHandle<()>,
}

impl Starting {
    /// `after`: a start given up earlier, which may still be writing to the
    /// same folders.
    pub fn begin(
        how: Start,
        editor: SessionHandle,
        root: PathBuf,
        name: String,
        after: Option<std::thread::JoinHandle<()>>,
    ) -> Result<Self, String> {
        let (tx, done) = crossbeam_channel::bounded(1);
        let how2 = how.clone();
        let thread = std::thread::Builder::new()
            .name("start-game".into())
            .spawn(move || {
                if let Some(a) = after {
                    let _ = a.join();
                }
                let _ = tx.send(Play::start(&how2, &editor, &root, &name));
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { how, done, thread })
    }
}

/// A script problem as one log line.
/// The camera (yaw, pitch in radians) a game starts with: level, along
/// the facing of the spawn point the player appeared at (`yaw_deg`,
/// 0 = +x, 90 = +z, the same angles the camera uses).
pub fn start_look(yaw_deg: f64) -> (f32, f32) {
    ((yaw_deg.rem_euclid(360.0) as f32).to_radians(), 0.0)
}

pub fn problem_line(p: &voxel_script::Problem) -> String {
    match p.line {
        Some(l) => format!("scripts/{}.luau:{l}: {}", p.script, p.message),
        None => format!("scripts/{}.luau: {}", p.script, p.message),
    }
}

fn play_dir(project_root: &Path, name: &str) -> PathBuf {
    project_root.join(".voxel").join("play").join(name)
}

/// Where games played from the editor keep their players' saved data.
pub fn saves_dir(project_root: &Path) -> PathBuf {
    play_dir(project_root, "server").join("saves")
}

/// The moment of the drawing an entity holds, if it is drawn that way.
fn held(e: &voxel_net::proto::EntityView, t: f64) -> Option<f64> {
    e.drawn.as_ref().filter(|d| d.rate.is_some()).map(|d| d.moment(t))
}

impl Play {
    /// Start a game from the editor's session (its open world).
    pub fn start(how: &Start, editor: &SessionHandle, project_root: &Path, name: &str) -> Result<Self, String> {
        let (server, addr, key, title) = match how {
            Start::Join { addr, key } => (None, addr.clone(), key.clone(), format!("joined {addr}")),
            Start::Single | Start::Host { .. } => {
                // The server and this player read the project's models and
                // prefabs in place: only what a game may change is copied.
                let (world, files) = editor.call(|s| s.snapshot_files_here()).map_err(|e| e.to_string())?;
                let dir = play_dir(project_root, "server");
                let mut core = ServerCore::with_library(&dir, &world, files, name, Some(project_root))?;
                core.at_home = Some(name.to_string());
                let scripts = voxel_script::load_dir(project_root)?;
                for p in voxel_script::check(&scripts) {
                    core.log.push(LogLine::Error(problem_line(&p)));
                }
                if !scripts.is_empty() {
                    core.log.push(LogLine::Info(format!("{} scripts loaded", scripts.len())));
                }
                core.rules = Some(Box::new(voxel_script::ScriptRules::new(scripts)?.with_project_root(project_root)));
                crate::npc_brain::install(project_root);
                let (bind, key) = match how {
                    Start::Host { port } => (format!("0.0.0.0:{port}"), Some(voxel_net::new_key())),
                    _ => ("127.0.0.1:0".to_string(), None),
                };
                let srv = GameServer::start(core, ServerConfig { bind, key: key.clone() })?;
                let local = format!("127.0.0.1:{}", srv.addr.port());
                let title = match &key {
                    Some(k) => format!("hosting on port {} (key {k})", srv.addr.port()),
                    None => "single player".to_string(),
                };
                (Some(srv), local, key.unwrap_or_default(), title)
            }
        };
        let copy = play_dir(project_root, &format!("client-{name}"));
        let mut client = GameClient::connect_with(&addr, name, &key, &copy, vec![project_root.to_path_buf()], Default::default())?;
        let started = Instant::now();
        let mut early = Vec::new();
        if server.is_some() {
            client.core.session.set_library(Some(project_root.to_path_buf()));
            // The world arrives here too, not in a frame of the window.
            while !client.core.ready && !client.lost() && started.elapsed() < super::together::PATIENCE {
                early.extend(client.poll(started.elapsed().as_secs_f64()));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        let scripts = matches!(how, Start::Single | Start::Host { .. }).then(|| voxel_script::Watcher::new(project_root));
        let mut play = Self::with(server, client, started, title, scripts);
        play.early = early;
        Ok(play)
    }

    /// In someone else's game, already fetched (see [`super::together`]).
    pub fn joined(client: GameClient, started: Instant) -> Self {
        let title = format!("joined {}", client.addr);
        Self::with(None, client, started, title, None)
    }

    /// Where the copy of a game joined from inside another one goes. Two
    /// places take turns: the game being left still uses the other.
    pub fn joined_dir(project_root: &Path, trip: u32) -> PathBuf {
        play_dir(project_root, &format!("joined-{}", trip % 2))
    }

    fn with(
        server: Option<GameServer>,
        client: GameClient,
        started: Instant,
        title: String,
        scripts: Option<voxel_script::Watcher>,
    ) -> Self {
        Self {
            server,
            client,
            started,
            last_ping: -10.0,
            title,
            travels: 0,
            togethers: 0,
            shown: false,
            scripts,
            rigs: RigCache::default(),
            persons: Default::default(),
            bodies: Default::default(),
            things: Default::default(),
            people: Vec::new(),
            animators: Animators::default(),
            stage: Default::default(),
            clip_events: Vec::new(),
            flares: Flares::default(),
            hand: Default::default(),
            own_rig: None,
            watching: false,
            alone: None,
            sizes: Default::default(),
            early: Vec::new(),
        }
    }

    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// One editor frame: controls in, messages both ways. Returns lines
    /// for the editor's log.
    pub fn update(&mut self, dt: f64, ui: &mut PlayUi) -> Vec<(bool, String)> {
        let now = self.now();
        let mut log: Vec<(bool, String)> = self.early.drain(..).map(|e| (true, e)).collect();
        let c = &mut self.client;
        c.core.update(dt, ui.controls);
        if let Some(hit) = ui.dig.take() {
            c.core.act(Action::Dig {
                at: hit.voxel_center,
                radius: 0.4,
            });
        }
        let from = ui.press_from.take().map(DVec3::from_array);
        for (which, aim) in ui.press.drain(..) {
            c.core.press_from(which, Some(DVec3::from_array(aim)), from);
        }
        for p in ui.pointer_out.drain(..) {
            c.core.pointer(p);
        }
        c.core.plays_with(ui.device);
        c.core.hold_controls(&ui.held_controls);
        if let Some(k) = ui.ui_click.take() {
            c.core.ui_click(&k.id, k.right, k.shift);
        }
        for (id, text) in ui.ui_inputs.drain(..) {
            c.core.ui_input(&id, &text);
        }
        if let Some(i) = ui.dialogue_choose.take() {
            c.core.dialogue_choose(i);
        }
        if let Some(hit) = ui.build.take() {
            let n = DVec3::from_array(hit.normal);
            let at = DVec3::from_array(hit.voxel_center) + n * 0.3;
            c.core.act(Action::Build {
                at: at.to_array(),
                radius: 0.3,
                material: "brick_red".into(),
            });
        }
        if now - self.last_ping > 1.0 {
            self.last_ping = now;
            c.core.ping(now);
        }
        for e in c.poll(now) {
            log.push((true, e));
        }
        if let (Some(w), Some(s)) = (&mut self.scripts, &self.server) {
            match w.poll() {
                Some(Ok((rules, problems))) => {
                    for p in &problems {
                        log.push((true, format!("server: {}", problem_line(p))));
                    }
                    let n = rules.scripts().len();
                    s.with_core(move |core| core.rules = Some(Box::new(rules)));
                    log.push((false, format!("server: scripts reloaded ({n})")));
                }
                Some(Err(e)) => log.push((true, format!("server: scripts not reloaded: {e}"))),
                None => {}
            }
        }
        if let Some(s) = &self.server {
            for l in s.log.try_iter() {
                match l {
                    LogLine::Info(t) => log.push((false, format!("server: {t}"))),
                    LogLine::Error(t) => log.push((true, format!("server: {t}"))),
                }
            }
        }
        let st = &c.core.stats;
        let mut stats = format!(
            "ping {:.0} ms  corrections {} (last {:.2} m)  in {:.1} KB  out {:.1} KB  seen {}",
            st.rtt_ms,
            st.corrections,
            st.last_correction_m,
            st.bytes_in as f64 / 1024.0,
            st.bytes_out as f64 / 1024.0,
            st.entities_seen
        );
        if let Some(s) = &self.server {
            let ss = s.stats.lock().unwrap();
            stats += &format!(
                "\nserver tick {:.2} ms  players {}  out {:.1} KB/s  in {:.1} KB/s",
                ss.tick_ms,
                ss.players.len(),
                ss.bytes_out_per_s / 1024.0,
                ss.bytes_in_per_s / 1024.0
            );
        }
        ui.stats = stats;
        ui.hud = c.core.hud.clone();
        ui.busy = c.core.busy.clone();
        ui.first_person = c.core.first_person.clone();
        ui.eye = c.core.drawn_eye().to_array();
        ui.marks = shown_marks(&c.core, now);
        let v = c.core.predicted.vel;
        let speed = if c.core.predicted.on_ground { v[0].hypot(v[2]) } else { 0.0 };
        ui.hand.borrow_mut().update(&ui.first_person, ui.controls.primary, speed, now);
        self.hand.clone_from(&ui.hand.borrow());
        ui.dialogue = c.core.dialogue.clone();
        ui.items = c.core.items.clone();
        ui.messages = c
            .core
            .messages
            .iter()
            .rev()
            .take(6)
            .rev()
            .map(|(f, t)| format!("{f}: {t}"))
            .collect();
        ui.ready = c.core.ready;
        ui.title = self.title.clone();
        if c.lost() {
            log.push((true, "the game connection closed".into()));
        }
        log
    }

    /// The rig of an entity, with the body and the face it is drawn with.
    fn rig(&mut self, e: &voxel_net::proto::EntityView) -> Option<std::sync::Arc<voxel_anim::Rig>> {
        let rig = self.usual_rig(e)?;
        let Some(body) = self.inside(e.id) else { return Some(rig) };
        // As its own player sees it: made again only when something changed.
        if let Some((from, how, made)) = &self.own_rig
            && std::sync::Arc::ptr_eq(from, &rig)
            && *how == body
        {
            return Some(made.clone());
        }
        let made = std::sync::Arc::new(body.rig(&rig));
        self.own_rig = Some((rig, body, made.clone()));
        Some(made)
    }

    /// How the player's own body is drawn in first person, when `id` is
    /// theirs and the game shows it (`game.set_camera{body = ...}`).
    fn inside(&self, id: u32) -> Option<voxel_anim::own::OwnBody> {
        let core = &self.client.core;
        let own = core.first_person.camera.own_body()?;
        (id == core.entity && !self.watching).then(|| own.clone())
    }

    /// That with the camera's height above the feet and its pitch, to set
    /// the pose up by.
    fn eyes_of(&self, id: u32) -> Option<Inside> {
        let core = &self.client.core;
        Some(Inside {
            body: self.inside(id)?,
            eye: core.drawn_eye().y - core.drawn_feet().y,
            pitch: core.look().1,
        })
    }

    fn usual_rig(&mut self, e: &voxel_net::proto::EntityView) -> Option<std::sync::Arc<voxel_anim::Rig>> {
        let name = e.rig.as_deref()?;
        let session = &self.client.core.session;
        let look = e.drawn.as_deref().filter(|d| d.model.is_some() || !d.parts.is_empty());
        let key = look.map_or_else(|| name.to_string(), |d| format!("{name}|{:?}|{:?}", d.model, d.parts));
        let made = self.rigs.get(&key, |_| {
            let r = session.rig_drawn(name, look);
            if let Err(e) = &r {
                log::warn!("{}", e.message);
            }
            r.ok()
        });
        // Better its own body than none.
        made.or_else(|| self.rigs.get(name, |n| session.rig_shared(n).ok()))
    }

    /// The smooth figure drawn for a rig: none while it is being made, or
    /// when it has none.
    fn person(&mut self, rig: &voxel_anim::Rig) -> Option<voxel_api::people::Moved> {
        let mut body = self.smooth(rig.smooth.as_ref()?, rig)?;
        if !rig.layers.is_empty() {
            let mut faces = Vec::new();
            for l in &rig.layers {
                faces.push((self.smooth(&l.smooth, rig)?, l.parts.as_slice()));
            }
            match body.wearing(&faces, rig) {
                Ok(b) => body = b,
                Err(e) => log::warn!("{e}"),
            }
        }
        Some(body)
    }

    fn smooth(&mut self, name: &String, rig: &voxel_anim::Rig) -> Option<voxel_api::people::Moved> {
        let session = &self.client.core.session;
        let source = self
            .persons
            .entry(name.clone())
            .or_insert_with(|| {
                session
                    .smooth_source(name)
                    .map_err(|e| log::warn!("smooth figure '{name}': {}", e.message))
                    .ok()
            })
            .clone()?;
        match source.soon(rig)? {
            Ok(r) => Some(r),
            Err(e) => {
                log::warn!("smooth figure '{name}': {e}");
                self.persons.insert(name.clone(), None);
                None
            }
        }
    }

    /// The smooth thing drawn for a model (`output smooth` in its Clay
    /// text): none while it is being read, or when there is none.
    fn thing(&mut self, name: &str) -> Option<std::sync::Arc<voxel_api::people::mould::Mould>> {
        let session = &self.client.core.session;
        let saved = self
            .things
            .entry(name.to_string())
            .or_insert_with(|| session.clay_smooth(name).ok())
            .clone()?;
        match voxel_api::people::mould::soon(&saved)? {
            Ok(m) => Some(m),
            Err(e) => {
                log::warn!("smooth model '{name}': {e}");
                self.things.insert(name.to_string(), None);
                None
            }
        }
    }

    /// Looks for smooth figures and things again: a model was saved.
    pub fn forget_smooth(&mut self) {
        self.persons.clear();
        self.things.clear();
    }

    /// Takes the things out of `out` that have a smooth model, to be drawn
    /// as that. `models`: name, id and voxel size of what is uploaded.
    pub fn smooth_things<'a>(&mut self, out: &mut Vec<ObjectInstance>, models: impl Iterator<Item = (&'a String, u64, f64)>) {
        let used: std::collections::HashSet<u64> = out.iter().map(|o| o.model).collect();
        let smooth: std::collections::HashMap<u64, _> = models
            .filter(|m| used.contains(&m.1))
            .filter_map(|(name, id, voxel)| Some((id, (self.thing(name)?, voxel))))
            .collect();
        if smooth.is_empty() {
            return;
        }
        out.retain(|o| {
            let Some((m, voxel)) = smooth.get(&o.model) else { return true };
            let place = glam::DAffine3::from_scale_rotation_translation(DVec3::splat(o.voxel_size / voxel), o.rotation, o.position);
            self.people.push(m.still(place));
            false
        });
    }

    /// A rig in front of the eyes (`game.hold` with `rig`): its voxel parts
    /// and what it holds; a smooth one is drawn with the people.
    pub fn hand_rig(&mut self, h: &voxel_api::hands::HandRig, mut model: impl FnMut(&str) -> Option<ModelRef>) -> Vec<ObjectInstance> {
        let smooth = self.person(&h.rig);
        if let Some(p) = &smooth {
            let carried = h.attached.iter().map(|a| a.part.as_str());
            self.people.push(p.posed(&h.rig, &h.local, h.place, carried));
        }
        let holds = |n: &str| h.attached.iter().any(|a| a.model == n);
        let mut out = figure_carrying(&h.rig, &h.local, DVec3::ZERO, 0.0, 1.0, &h.attached, None, |n| {
            if smooth.is_some() && !holds(n) { None } else { model(n) }
        });
        let (scale, turn, _) = h.place.to_scale_rotation_translation();
        let m = glam::DMat3::from_quat(turn);
        for o in &mut out {
            o.position = h.place.transform_point3(o.position);
            o.rotation = (turn * o.rotation).normalize();
            o.voxel_size *= scale.x;
            o.warp = m * o.warp * m.transpose();
        }
        out
    }

    /// The entities in view, and in third person the player's own figure.
    fn drawn(&mut self, now: f64) -> Vec<voxel_net::proto::EntityView> {
        self.watching = self.client.core.cutscene_time(now).is_some();
        let core = &mut self.client.core;
        let mut out = core.view(now);
        let own = core.first_person.camera.own_body().is_some() && !self.watching;
        if own || core.first_person.camera.third_person && core.own_figure_shown() {
            out.extend(core.own_view(now));
        }
        out
    }

    /// Model names the entities in view need (their own and their rigs'
    /// parts), to upload before [`Play::objects`].
    pub fn model_names(&mut self) -> Vec<String> {
        let now = self.now();
        let mut out = Vec::new();
        for e in self.drawn(now).into_iter().filter(|e| e.collapse.is_none()) {
            out.extend(e.attached.iter().map(|a| a.model.clone()));
            if let Some(d) = &e.drawn {
                out.extend(d.extras.iter().map(|x| x.model.clone()));
                out.extend(d.ropes.iter().map(|r| format!("{CUBE}{}", r.made_of)));
            }
            match self.rig(&e) {
                // A smooth person is drawn instead of these.
                Some(rig) if rig.smooth.is_some() => {}
                Some(rig) => out.extend(rig.parts.iter().filter(|p| !p.model.is_empty()).map(|p| p.model.clone())),
                None => out.extend(e.model),
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Objects to draw: rigged entities (players) as animated figures,
    /// other entities with a model. `model` returns an uploaded model's
    /// (id, voxel size, height).
    pub fn objects(&mut self, mut model: impl FnMut(&str) -> Option<ModelRef>) -> Vec<ObjectInstance> {
        let now = self.now();
        let t = self.client.core.view_time(now).unwrap_or(now);
        let mut out = Vec::new();
        self.people.clear();
        self.stage.clear();
        self.take_flares(t);
        let me = self.client.core.entity;
        self.alone = self.flares.alone(t, |c| c.player.is_none_or(|p| p == me));
        let mut seen = std::collections::HashSet::new();
        let mut drawn = self.drawn(now);
        for e in &mut drawn {
            if let Some(body) = self.inside(e.id)
                && let Some(rig) = self.usual_rig(e)
            {
                e.attached = voxel_api::session::figures::shown_on(&body, &rig, &e.attached);
            }
        }
        let mut moments = self.pose_all(&drawn, t);
        for e in drawn {
            // Hidden by a script (`game.hide`), or a building coming down
            // (see [`Play::buildings`]).
            if e.hidden || e.collapse.is_some() {
                continue;
            }
            // A backdrop in the world's place leaves few in the picture.
            let gone = self
                .alone
                .as_ref()
                .is_some_and(|a| !a.keeps(e.id, e.rig.is_some() || e.player.is_some()));
            let rot = glam::DQuat::from_rotation_y(-e.yaw.to_radians());
            let feet = DVec3::from_array(e.pos);
            if let Some(d) = e.drawn.as_ref().filter(|_| !gone) {
                let turn = e.rot.map_or(rot, |q| glam::DQuat::from_array(q).normalize());
                for x in moving(d, feet, turn, e.scale.unwrap_or(1.0)) {
                    if let Some((id, vs, _)) = model(&x.model) {
                        out.push(ObjectInstance {
                            model: id,
                            position: x.position,
                            rotation: x.rotation,
                            voxel_size: vs * x.scale,
                            warp: x.warp,
                            colours: None,
                        });
                    }
                }
            }
            if let Some(rig) = self.rig(&e) {
                seen.insert(e.id);
                let local = self.pose_of(&e, &rig, t);
                let events = moments.remove(&e.id).unwrap_or_default();
                self.follow(&e, Some((&rig, &local)), &events, t);
                for p in events {
                    self.clip_events.push((feet, p.event.name, e.id));
                }
                if gone {
                    continue;
                }
                let scale = e.scale.unwrap_or(1.0);
                let ready = self.person(&rig);
                match &ready {
                    Some(p) => drop(self.bodies.insert(e.id, p.clone())),
                    None if rig.smooth.is_none() => drop(self.bodies.remove(&e.id)),
                    None => {}
                }
                // A new body that is still being read: the one before it.
                if let Some(p) = ready.or_else(|| self.bodies.get(&e.id).cloned()) {
                    let place = glam::DAffine3::from_scale_rotation_translation(DVec3::splat(scale), rot, feet);
                    self.people
                        .push(p.posed(&rig, &local, place, e.attached.iter().map(|a| a.part.as_str())));
                    // Only what it carries comes from models.
                    out.extend(figure_carrying(&rig, &local, feet, e.yaw, scale, &e.attached, None, |n| {
                        if e.attached.iter().any(|a| a.model == n) { model(n) } else { None }
                    }));
                    continue;
                }
                let colours = voxel_api::render::scene_colours(&e.colours);
                out.extend(figure_carrying(&rig, &local, feet, e.yaw, scale, &e.attached, colours, &mut model));
                continue;
            }
            self.follow(&e, None, &[], t);
            if gone {
                continue;
            }
            // Without a rig, carried models hang from the feet ("body").
            let scale = e.scale.unwrap_or(1.0);
            let body = e.rot.map_or(rot, |q| glam::DQuat::from_array(q).normalize());
            carried(
                &mut out,
                &e.attached,
                voxel_sim::entity::BODY_PART,
                feet,
                body,
                feet,
                scale,
                &mut model,
            );
            if e.player.is_some() {
                out.push(ObjectInstance {
                    model: PLAYER_MODEL,
                    position: feet + DVec3::Y * (PLAYER_SIZE.y as f64 * PLAYER_VOXEL * 0.5 * scale),
                    rotation: rot,
                    voxel_size: PLAYER_VOXEL * scale,
                    warp: glam::DMat3::IDENTITY,
                    colours: None,
                });
            } else if let Some(name) = &e.model
                && let Some((id, vs, h)) = model(name)
            {
                // Tumbling things (debris) carry a full rotation and their
                // box centre; the rest stand upright on `pos`.
                // Projectiles carry their centre too, and point the way they fly.
                let scale = e.scale.unwrap_or(1.0);
                let (position, rotation) = match e.rot {
                    Some(q) => (feet, glam::DQuat::from_array(q).normalize()),
                    None if e.flight.is_some() => (feet, rot * glam::DQuat::from_rotation_z(e.pitch.to_radians())),
                    // Things to pick up bob and turn, each at its own moment.
                    None if e.hover => {
                        let t = t + e.id as f64 * 0.37;
                        (
                            feet + DVec3::Y * (h * scale * 0.5 + 0.08 + 0.06 * (t * 2.6).sin()),
                            glam::DQuat::from_rotation_y(t * 1.4),
                        )
                    }
                    None => (feet + DVec3::Y * (h * scale * 0.5), rot),
                };
                out.push(ObjectInstance {
                    model: id,
                    position,
                    rotation,
                    voxel_size: vs * scale,
                    warp: glam::DMat3::IDENTITY,
                    colours: voxel_api::render::scene_colours(&e.colours),
                });
            }
        }
        self.own_flares(now, t, &mut seen);
        self.animators.keep(&seen);
        self.bodies.retain(|id, _| seen.contains(id));
        out
    }

    /// The buildings coming down: their entities and models by name. The
    /// time they are shown at, seconds, comes with them.
    pub fn buildings(&mut self) -> (Vec<(u32, DVec3, String, voxel_sim::Collapse)>, f64) {
        let now = self.now();
        let core = &self.client.core;
        let t = core.view_time(now).unwrap_or(now);
        let of = |e: voxel_net::proto::EntityView| Some((e.id, DVec3::from_array(e.pos), e.model?, e.collapse?));
        (core.view(now).into_iter().filter(|e| !e.hidden).filter_map(of).collect(), t)
    }

    /// Poses every rigged figure by its clip and keeps them all, for those
    /// that reach for each other. Returns the events passed in each.
    fn pose_all(&mut self, drawn: &[voxel_net::proto::EntityView], t: f64) -> std::collections::HashMap<u32, Vec<Passed>> {
        let mut out = std::collections::HashMap::new();
        for e in drawn.iter().filter(|e| !e.hidden) {
            let pos = DVec3::from_array(e.pos);
            let figure = self.rig(e).map(|rig| {
                let scripted = e.anim.as_ref().map(voxel_api::session::figures::playing);
                // Only bodies that walk swim: players and characters.
                let walks = e.player.is_some() || e.size.is_some();
                let water = walks.then(|| self.client.core.water_at(pos, e.size.map(|s| s[1])));
                let water = water.map_or(Default::default(), |(wet, under, bed)| (voxel_anim::Water::of(wet, under), bed));
                let (local, events) = self.animators.pose(e.id, &rig, pos, t, scripted, water);
                let mut local = self.animators.hold(e.id, 0, held(e, t), local);
                if let Some(i) = self.eyes_of(e.id) {
                    i.pose(&rig, &mut local, e.scale);
                }
                out.insert(e.id, events);
                (rig, local)
            });
            self.stage.insert(
                e.id,
                Actor {
                    id: e.id,
                    pos,
                    yaw: e.yaw,
                    rot: e.rot,
                    scale: e.scale.unwrap_or(1.0),
                    figure,
                    acting: e.acting.clone(),
                    drawn: e.drawn.clone(),
                    on_ground: self.animators.on_ground(e.id),
                },
            );
        }
        out
    }

    /// The pose of a figure of [`Play::pose_all`], with what it reaches for.
    fn pose_of(&mut self, e: &voxel_net::proto::EntityView, rig: &voxel_anim::Rig, t: f64) -> voxel_anim::LocalPose {
        let Some(mut a) = self.stage.get(&e.id).cloned() else {
            return rig.rest();
        };
        if a.acts() {
            let on = OnStage {
                actors: &self.stage,
                core: Some(std::cell::RefCell::new(&mut self.client.core)),
            };
            self.animators.act(&on, &mut a, t);
        }
        let pose = a.figure.map_or_else(|| rig.rest(), |f| f.1);
        self.animators.hold(e.id, 1, held(e, t), pose)
    }

    /// Effects the server told of since the last frame.
    fn take_flares(&mut self, t: f64) {
        let core = &mut self.client.core;
        for c in std::mem::take(&mut core.flares) {
            self.flares.start(&core.session, c);
        }
        for s in std::mem::take(&mut core.flare_stops) {
            self.flares.stop(s);
        }
        if let Some(sets) = core.flare_sets.take() {
            self.flares.sets(&core.session, &sets, t);
        }
    }

    /// Notes where an entity is for the effects on it, and starts those the
    /// moments of its movement start.
    fn follow(
        &mut self,
        e: &voxel_net::proto::EntityView,
        figure: Option<(&voxel_anim::Rig, &voxel_anim::LocalPose)>,
        events: &[Passed],
        t: f64,
    ) {
        if !self.flares.wants(e.id) {
            return;
        }
        let inside = self.eyes_of(e.id);
        let session = &self.client.core.session;
        let sizes = &mut self.sizes;
        let mut size = |name: &str| {
            // Debris and the like may still be on its way: asked again.
            if let Some(s) = sizes.get(name) {
                return *s;
            }
            let s = session.prefab_object(name).ok().map(|(_, v, vs)| v.size().as_dvec3() * vs);
            if s.is_some() || !name.starts_with('#') {
                sizes.insert(name.to_string(), s);
            }
            s
        };
        let feet = DVec3::from_array(e.pos);
        let scale = e.scale.unwrap_or(1.0);
        let body = match figure {
            Some((rig, local)) => {
                // A sword crosses half the picture between two frames: what
                // trails follow is noted more often than that.
                if let Some((t0, was, yaw)) = self.flares.last(e.id)
                    && t - t0 < 0.5
                    && was.distance(feet) < 3.0
                {
                    let n = (((t - t0) * BETWEEN).ceil() as usize).min(24);
                    let turn = (e.yaw - yaw + 180.0).rem_euclid(360.0) - 180.0;
                    for k in 1..n {
                        let w = k as f64 / n as f64;
                        let at = t0 + (t - t0) * w;
                        let Some(mut pose) = self.animators.before(e.id, rig, at) else {
                            break;
                        };
                        if let Some(i) = &inside {
                            i.pose(rig, &mut pose, e.scale);
                        }
                        if let Some(mut a) = self.stage.get(&e.id).filter(|a| a.acts()).cloned() {
                            let on = OnStage {
                                actors: &self.stage,
                                core: None,
                            };
                            (a.pos, a.yaw) = (was.lerp(feet, w), yaw + turn * w);
                            a.figure = a.figure.map(|f| (f.0, pose.clone()));
                            act(&on, &mut a, at, |_| {});
                            pose = a.figure.map_or(pose, |f| f.1);
                        }
                        let b = Body::posed(rig, &pose, was.lerp(feet, w), yaw + turn * w, scale, &e.attached, &mut size);
                        self.flares.track(e.id, at, b);
                    }
                }
                Body::posed(rig, local, feet, e.yaw, scale, &e.attached, size)
            }
            None => {
                let s = e.size.map(DVec3::from_array);
                let s = s.or_else(|| size(e.model.as_deref()?)).unwrap_or(DVec3::ONE) * scale;
                Body::plain(feet, e.yaw, s.y, s.x.max(s.z))
            }
        };
        self.flares.track(e.id, t, body);
        if self.flares.dressed(e.id) {
            for p in events {
                self.flares.moment(&self.client.core.session, e.id, &Moment::from(p));
            }
            if let Some((rig, _)) = figure {
                self.flares.lasting(e.id, t, self.animators.lasting(e.id, rig, t).into_iter());
            }
        }
    }

    /// The own body when it is not drawn (first person): effects still hang
    /// on it, and its movements still start them.
    fn own_flares(&mut self, now: f64, t: f64, seen: &mut std::collections::HashSet<u32>) {
        let core = &self.client.core;
        if seen.contains(&core.entity) || !self.flares.wants(core.entity) {
            return;
        }
        let Some(e) = core.own_view(now).filter(|e| !e.hidden) else {
            return;
        };
        let Some(rig) = self.rig(&e) else {
            return self.follow(&e, None, &[], t);
        };
        seen.insert(e.id);
        let events = self.pose_all(std::slice::from_ref(&e), t).remove(&e.id).unwrap_or_default();
        let local = self.pose_of(&e, &rig, t);
        self.follow(&e, Some((&rig, &local)), &events, t);
    }

    /// What the running effects show to `camera` now. After
    /// [`Play::objects`]. In a cutscene the camera is nobody's eyes.
    pub fn flare_frame(&mut self, camera: &voxel_api::render::CameraPose, aspect: f32, cutscene: bool) -> voxel_flare::Frame {
        let view = Flares::view(camera, aspect);
        if self.flares.idle() {
            self.flares.seen_from(&view);
            return Default::default();
        }
        let now = self.now();
        let core = &self.client.core;
        let t = core.view_time(now).unwrap_or(now);
        let me = core.entity;
        let look = &core.first_person.camera;
        // Its own body is where it is seen already.
        let eyes = !cutscene && look.eyes() && look.own_body().is_none();
        // Slow motion: each effect at the pace of its entity or place.
        self.flares
            .slow(t, |c| core.time_scale_for(now, c.entity, DVec3::from_array(c.pos)));
        let sees = |c: &Cue| c.player.is_none_or(|p| p == me);
        let out = if eyes {
            let session = &core.session;
            let hand = &self.hand;
            let rig = hand.rig_name().and_then(|r| session.rig_shared(r).ok());
            let basis = (view.forward.as_dvec3(), view.right.as_dvec3(), view.up.as_dvec3());
            let size = |n: &str| session.prefab_object(n).ok().map(|(_, v, vs)| v.size().as_dvec3() * vs);
            // The arm goes by the window's clock, the effects by the game's.
            let seen = |at: f64| hand.spots(rig.as_ref(), view.eye, basis, now - (t - at), size);
            self.flares.look_through(me, t, &view, Eyes::Hand(&seen), sees)
        } else {
            self.flares.look_if(t, &view, sees)
        };
        self.flares.tidy(t);
        out
    }

    pub fn stop(&mut self) {
        self.client.close();
        if let Some(s) = &mut self.server {
            s.stop();
        }
    }
}

/// The figures in view, for those that reach for each other.
struct OnStage<'a> {
    actors: &'a std::collections::HashMap<u32, Actor>,
    core: Option<std::cell::RefCell<&'a mut voxel_net::client::ClientCore>>,
}

impl Cast for OnStage<'_> {
    fn actor(&self, id: u32) -> Option<Actor> {
        self.actors.get(&id).cloned()
    }

    fn ground(&self, p: DVec3, most: f64) -> Option<f64> {
        self.core.as_ref()?.borrow_mut().ground(p, most)
    }
}

/// Places a second of a body with effects that are noted.
const BETWEEN: f64 = 180.0;

impl Drop for Play {
    fn drop(&mut self) {
        self.stop();
    }
}

pub const PLAYER_VOXEL: f64 = 0.0625;
pub const PLAYER_SIZE: IVec3 = IVec3::new(6, 28, 10);

/// A simple blocky figure facing +x (x is depth, z is shoulder width):
/// legs, body, arms, head with hair and eyes. Built-in materials.
pub fn player_model() -> (IVec3, Vec<u16>) {
    let id = |n: &str| voxel_api::materials::resolve("m", &n.into()).unwrap_or(1);
    let (legs, body, skin, hair) = (
        id("figure_cloth_grey"),
        id("figure_cloth_red"),
        id("figure_skin"),
        id("figure_hair"),
    );
    let s = PLAYER_SIZE;
    let mut v = vec![0u16; (s.x * s.y * s.z) as usize];
    for y in 0..s.y {
        for z in 0..s.z {
            for x in 0..s.x {
                let m = match y {
                    0..=11 if (2..=3).contains(&x) && matches!(z, 2 | 3 | 6 | 7) => legs,
                    12..=20 if (1..=4).contains(&x) && (2..=7).contains(&z) => body,
                    12..=20 if (2..=3).contains(&x) && matches!(z, 0 | 1 | 8 | 9) => body,
                    21..=27 if (1..=4).contains(&x) && (3..=6).contains(&z) => {
                        if y >= 26 || (x == 1 && y >= 22) || (x == 4 && y == 24 && matches!(z, 4 | 5)) {
                            hair
                        } else {
                            skin
                        }
                    }
                    _ => 0,
                };
                v[(x + y * s.x + z * s.x * s.y) as usize] = m;
            }
        }
    }
    (s, v)
}

/// A mark scripts made (`game.label`, `game.float_text`, `game.beam`,
/// `game.ring`), where it is this frame.
#[derive(Clone, Debug)]
pub struct ShownMark {
    pub kind: voxel_net::marks::MarkKind,
    pub at: DVec3,
    pub to: Option<DVec3>,
    pub text: String,
    pub color: [u8; 4],
    pub size: f32,
    pub radius: f64,
    /// 0 to 1 through its life (fades near the end).
    pub age: f64,
}

/// The lights (`game.light`) shining for the player now.
pub fn shown_lamps(core: &voxel_net::client::ClientCore, now: f64) -> Vec<voxel_api::render::Lamp> {
    if !core.marks.iter().any(|m| m.kind == voxel_net::marks::MarkKind::Light) {
        return Vec::new();
    }
    let time = core.view_time(now).unwrap_or(0.0);
    let view = core.view(now);
    let (me, feet, my_yaw) = (core.entity, core.feet(), core.look().0);
    let pos = |id: u32| -> Option<(DVec3, f64)> {
        if id == me {
            return Some((feet, my_yaw));
        }
        view.iter().find(|e| e.id == id).map(|e| (DVec3::from_array(e.pos), e.yaw))
    };
    core.marks
        .iter()
        .filter_map(|m| m.lamp(time, pos))
        .map(|l| voxel_api::render::Lamp {
            at: l.at,
            radius: l.radius,
            colour: l.colour,
        })
        .collect()
}

/// Where each mark is now: on entities as they are drawn (the own player
/// where it is predicted).
fn shown_marks(core: &voxel_net::client::ClientCore, now: f64) -> Vec<ShownMark> {
    use voxel_net::marks::MarkKind;
    if core.marks.is_empty() {
        return Vec::new();
    }
    let time = core.view_time(now).unwrap_or(0.0);
    let view = core.view(now);
    let me = core.entity;
    let feet = core.feet();
    let my_yaw = core.look().0;
    let pos = |id: u32| -> Option<(DVec3, f64)> {
        if id == me {
            return Some((feet, my_yaw));
        }
        view.iter().find(|e| e.id == id).map(|e| (DVec3::from_array(e.pos), e.yaw))
    };
    core.marks
        .iter()
        .filter(|m| m.kind != MarkKind::Light)
        .filter_map(|m| {
            let age = m.age(time);
            let mut at = m.at.resolve(pos)?;
            let to = match &m.to {
                Some(t) => Some(t.resolve(pos)?),
                None => None,
            };
            if m.kind == MarkKind::Text {
                at.y += m.rise * age * m.seconds;
            }
            let radius = match m.to_radius {
                Some(r) => m.radius + (r - m.radius) * age,
                None => m.radius,
            };
            Some(ShownMark {
                kind: m.kind,
                at,
                to,
                text: m.text.clone(),
                color: voxel_net::marks::parse_color(&m.color).unwrap_or([255; 4]),
                size: m.size,
                radius,
                age,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In first person nothing draws the own body, but effects hang on it.
    #[test]
    fn effects_hang_on_the_own_body_in_first_person() {
        let tmp = tempfile::tempdir().unwrap();
        let thread = SessionHandle::spawn(voxel_api::Session::new(voxel_api::SessionConfig {
            projects_root: Some(tmp.path().to_path_buf()),
        }));
        let handle = thread.handle.clone();
        let effect = "flare boom\ncolor main #ffb020\nat 0 star size=2>3 life=0.3\nat 0 light size=8 life=0.3\n";
        let set = "set fighter\non step: boom\n";
        let root = handle
            .call(move |s| {
                s.project_create("g", None, "")?;
                s.world_create("lvl", "flat", &serde_json::json!({"height": 0}), 1, "", true)?;
                s.entity_place(&serde_json::from_value(serde_json::json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())?;
                s.flare_write("boom", effect, false)?;
                s.flare_set_write("fighter", set, false)?;
                s.project_root()
            })
            .unwrap();
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        let script = r#"
game.on("join", function(p)
    game.flare_set(p, "fighter")
    game.every(0.1, function() game.flare("boom", p, {part = "hand_r"}) end)
end)
"#;
        std::fs::write(root.join("scripts/main.luau"), script).unwrap();
        let mut p = Play::start(&Start::Single, &handle, &root, "ana").unwrap();
        let mut ui = PlayUi::default();
        let until = Instant::now() + std::time::Duration::from_secs(60);
        let (mut heard, mut shown) = (false, false);
        loop {
            assert!(Instant::now() < until, "ready {}, heard {heard}", ui.ready);
            for (bad, line) in p.update(1.0 / 60.0, &mut ui) {
                assert!(!bad, "{line}");
            }
            assert!(p.objects(|_| None).is_empty());
            heard |= p.flares.running().any(|c| c.name == "boom");
            let me = p.client.core.entity;
            if heard && shown && p.flares.body(me).is_some_and(|b| b.has("hand_r")) {
                break;
            }
            let camera = voxel_api::render::CameraPose {
                position: [0.0, 1.6, 0.0],
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                fov_deg: 70.0,
            };
            shown |= !p.flare_frame(&camera, 1.6, false).is_plain();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(p.flares.take_problems().is_empty());

        // Dev team issue #283: shown from its own eyes, all but the head is
        // drawn, and effects hang on what is drawn.
        p.client.core.first_person.camera.third_person = true;
        let all = p.objects(|_| Some((1, 0.0625, 0.5))).len();
        p.client.core.first_person.camera = voxel_net::proto::CameraView {
            body: Some(Default::default()),
            ..Default::default()
        };
        let mine = p.objects(|_| Some((1, 0.0625, 0.5)));
        assert!(!mine.is_empty() && mine.len() < all, "{} of {all}", mine.len());
        let names = p.model_names();
        assert!(!names.iter().any(|n| n.contains("head")) && !names.is_empty(), "{names:?}");
    }

    /// While a backdrop is in the world's place only those it is about are
    /// drawn, and then all come back.
    #[test]
    fn a_backdrop_leaves_only_those_it_is_about() {
        let tmp = tempfile::tempdir().unwrap();
        let thread = SessionHandle::spawn(voxel_api::Session::new(voxel_api::SessionConfig {
            projects_root: Some(tmp.path().to_path_buf()),
        }));
        let handle = thread.handle.clone();
        let root = handle
            .call(move |s| {
                s.project_create("g", None, "")?;
                s.world_create("lvl", "flat", &serde_json::json!({"height": 0}), 1, "", true)?;
                s.entity_place(&serde_json::from_value(serde_json::json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())?;
                s.flare_write("gone", "flare gone\nat 0 backdrop life=1\n", false)?;
                s.project_root()
            })
            .unwrap();
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        let script = r#"
game.on("join", function(p)
    local function put(n, z) return game.spawn{kind = "npc", name = n, pos = {x = 4, y = 0, z = z}, rig = "player"} end
    local foe = put("foe", 0)
    put("sofa", 2)
    game.after(1, function() game.flare("gone", p, {target = foe}) end)
end)
"#;
        std::fs::write(root.join("scripts/main.luau"), script).unwrap();
        let mut p = Play::start(&Start::Single, &handle, &root, "ana").unwrap();
        let mut ui = PlayUi::default();
        let until = Instant::now() + std::time::Duration::from_secs(60);
        // How many parts were drawn: both, one, both again.
        let mut seen: Vec<usize> = Vec::new();
        while seen.len() < 3 {
            assert!(Instant::now() < until, "{seen:?}");
            for (bad, line) in p.update(1.0 / 60.0, &mut ui) {
                assert!(!bad, "{line}");
            }
            let n = p.objects(|_| Some((1, 0.1, 1.0))).len();
            if (n > 0 || !seen.is_empty()) && seen.last() != Some(&n) {
                seen.push(n);
            }
            let camera = voxel_api::render::CameraPose {
                position: [0.0, 1.6, 0.0],
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                fov_deg: 70.0,
            };
            let _ = p.flare_frame(&camera, 1.6, false);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(seen[1] * 2 == seen[0] && seen[2] == seen[0], "{seen:?}");
    }
}
