//! `cubiq edit`: the editor app.
//!
//! One window: the ray-traced world fills it, egui panels sit on top. The
//! world belongs to a `voxel_api` session running on its own thread; the
//! editor is one client of it, and an AI agent connected over MCP
//! (`--mcp-port`) is another, editing the same world at the same time.
//! Every change goes through session commands, never straight to voxels,
//! so undo, saving and (later) network replication all see it.

mod animation;
mod cutscenes;
mod dialogue;
mod effects;
mod entities;
mod figures;
mod glass;
mod graphs;
mod hands;
mod library;
mod live;
mod look;
mod paths;
mod pins;
pub mod play;
mod profiler;
pub mod record;
pub mod replay;
pub mod screens;
mod scripts;
mod share;
mod sound;
mod splines;
mod together;
mod tools;
mod ui;
pub mod view;
mod workshop;
mod worlds;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use clap::Args;
use crossbeam_channel::{Receiver, unbounded};
use glam::DVec3;
use voxel_api::handle::SessionThread;
use voxel_api::query::Sampler;
use voxel_api::render::CameraPose;
use voxel_api::session::{Event, ProjectInfo, WorldInfo};
use voxel_api::{ApiResult, Cancel, EditOp, Session, SessionConfig, SessionHandle};
use voxel_core::{Settings, WorldPos};
use voxel_egui::{Painter, ScreenDesc, egui, egui_winit};
use voxel_gen::ChunkSource;
use voxel_render::GpuContext;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

pub use together::own_name;

use crate::Common;
use crate::engine::Engine;
use live::{EditorLiveView, LiveRequest, LiveShared};
use profiler::Profiler;
use tools::ToolState;

#[derive(Args, Debug, Clone)]
pub struct EditArgs {
    /// Project folder. Created (with one world) if it does not exist.
    pub project: PathBuf,
    /// World to open (default: the project's default world).
    #[arg(long)]
    pub world: Option<String>,
    /// Generator for the first world of a new project: flat, terrain,
    /// forest, city, empty or lattice.
    #[arg(long, default_value = "terrain")]
    pub generator: String,
    /// Name recorded in the journal for edits made in the editor.
    #[arg(long, default_value = "editor")]
    pub author: String,
    /// Also serve MCP on http://127.0.0.1:PORT/mcp, sharing this editor's
    /// world, so an AI agent can build alongside you.
    #[arg(long)]
    pub mcp_port: Option<u16>,
    /// Save a picture of the whole editor window to this PNG and quit
    /// (testing and docs). See --capture-after.
    #[arg(long)]
    pub capture: Option<PathBuf>,
    /// Seconds to wait before --capture, so the world can stream in.
    #[arg(long, default_value_t = 8.0)]
    pub capture_after: f64,
    /// Play a timed list of controls (JSON, see editor/replay.rs) into the
    /// game window and quit at its end. Only with `cubiq play`.
    #[arg(skip)]
    pub replay: Option<PathBuf>,
    /// Pictures, muting, recording and a background window (`cubiq play`).
    #[arg(skip)]
    pub test: crate::player::TestRun,
    /// Start on the Worlds tab previewing this generator (with its
    /// defaults), for screenshots and tests.
    #[arg(long)]
    pub preview: Option<String>,
    /// Let other editors join this world over the network, e.g.
    /// `--share 0.0.0.0:7790`. The log shows the join key. Use on a
    /// trusted network: traffic is not encrypted.
    #[arg(long)]
    pub share: Option<String>,
    /// Join an editor that shares its world (`--join 192.168.1.20:7790
    /// --key KEY --author sam`). The project folder receives a copy.
    #[arg(long, requires = "key", conflicts_with = "share")]
    pub join: Option<String>,
    /// The join key the host's log shows.
    #[arg(long)]
    pub key: Option<String>,
    /// Player mode (`cubiq play`, packaged games): the game only, no editor.
    #[arg(skip)]
    pub player: bool,
    /// Player mode: play alone, open to friends, or in a friend's game.
    #[arg(skip)]
    pub together: crate::player::Together,
}

pub fn run(common: Common, mut args: EditArgs) -> i32 {
    // A replay that cannot be read stops the run before a window opens.
    if let Some(p) = &args.replay
        && let Err(e) = std::fs::read_to_string(p)
            .map_err(|e| e.to_string())
            .and_then(|t| replay::Replay::parse(&t))
    {
        eprintln!("--replay {}: {e}", p.display());
        return 2;
    }
    if args.test.record.is_some()
        && let Some(line) = record::Recorder::ffmpeg_missing()
    {
        eprintln!("{line}");
    }
    // Joining: fetch the host's world into the project folder first, then
    // open that copy like any project.
    let joining = match &args.join {
        Some(addr) => {
            if args.author == "editor" {
                args.author = "guest".into();
            }
            let dir = match absolute(&args.project) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("cubiq edit: {e}");
                    return 2;
                }
            };
            match share::join(addr, args.key.as_deref().unwrap_or(""), &args.author, &dir) {
                Ok(j) => {
                    args.world = Some(j.world.clone());
                    Some(j)
                }
                Err(e) => {
                    eprintln!("cubiq edit: cannot join {addr}: {e}");
                    return 2;
                }
            }
        }
        None => None,
    };
    let opened = match open_session(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("voxel {}: {e}", if args.player { "play" } else { "edit" });
            return 2;
        }
    };
    let event_loop = match EventLoop::new() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("cannot open a window: {e}");
            return 2;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = EditorApp::new(common, args, opened, joining);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("event loop error: {e}");
        return 1;
    }
    app.shutdown();
    app.exit_code
}

struct Opened {
    thread: SessionThread,
    events: Receiver<Event>,
    project: ProjectInfo,
    world: WorldInfo,
    source: Arc<dyn ChunkSource>,
    edits: Arc<voxel_gen::EditList>,
}

fn absolute(p: &Path) -> std::io::Result<PathBuf> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}

fn open_session(args: &EditArgs) -> Result<Opened, String> {
    let path = absolute(&args.project).map_err(|e| e.to_string())?;
    let manifest = voxel_project::project::MANIFEST_FILE;
    if args.player && !path.join(manifest).is_file() {
        return Err(format!("{} is not a game project (no {manifest})", path.display()));
    }
    let thread = SessionHandle::spawn(Session::new(SessionConfig::default()));
    let h = thread.handle.clone();
    let (tx, events) = unbounded();
    h.call(move |s| {
        s.subscribe(tx);
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    let p = path.to_string_lossy().to_string();
    let exists = path.join("project.toml").exists() || path.exists() && path.read_dir().map(|mut d| d.next().is_some()).unwrap_or(false);
    let project = if exists {
        h.call(move |s| s.project_open(&p))
    } else {
        h.call(move |s| s.project_create(&p, None, "Created by cubiq edit"))
    }
    .map_err(|e| e.to_string())?;
    let wanted = args
        .world
        .clone()
        .or(project.default_world.clone())
        .or(project.worlds.first().cloned());
    let world = match wanted {
        Some(name) => h.call(move |s| s.world_open(&name)),
        None if args.player => return Err(format!("{} has no worlds to play", path.display())),
        None => {
            let generator = args.generator.clone();
            h.call(move |s| s.world_create("main", &generator, &serde_json::Value::Null, 1, "", true))
        }
    }
    .map_err(|e| e.to_string())?;
    let (_, source, edits) = h.call(|s| s.world_source()).map_err(|e| e.to_string())?;
    let project = h.call(|s| s.project_info()).map_err(|e| e.to_string())?;
    Ok(Opened {
        thread,
        events,
        project,
        world,
        source,
        edits,
    })
}

/// A line in the editor's log panel.
pub struct LogLine {
    pub at: f64,
    pub error: bool,
    pub text: String,
}

/// Things the UI asks for; applied after the UI pass.
pub enum Action {
    Edit(Vec<EditOp>, String),
    Undo,
    Redo,
    Checkpoint(String),
    RefreshHistory,
    Teleport(DVec3),
    OpenWorld(String),
    CreateWorld {
        name: String,
        generator: String,
        params: serde_json::Value,
        seed: u32,
    },
    /// Show the Worlds workspace's generator settings (true) or go back to
    /// the open world (false).
    Preview(bool),
    RefreshLibrary,
    PrefabFromRegion {
        name: String,
        min: [f64; 3],
        max: [f64; 3],
        trim: bool,
    },
    ImportVox {
        name: String,
        path: String,
        overwrite: bool,
    },
    ImportMesh(voxel_api::mesh_import::MeshImport),
    PrefabDelete(String),
    /// Copy a starter-library item into the game (`library_add`).
    LibraryAdd(String),
    BookmarkSave(String),
    SetCamera(CameraPose),
    WorkshopOpen(voxel_api::session::workshop::WorkshopOpen),
    WorkshopSave,
    WorkshopMirror(voxel_api::session::workshop::WorkshopMirror),
    EntityPlace(voxel_api::session::entities::EntityPlace),
    EntityUpdate(voxel_api::session::entities::EntityUpdate),
    EntityDelete(u32),
    PlayStart(play::Start),
    PlayStop,
    /// The "Play together" screen, or a script, asked for this.
    Together(together::Ask),
    ScriptsRefresh,
    ScriptOpen(String),
    ScriptSave {
        name: String,
        source: String,
    },
    ScriptDelete(String),
    AnimRefresh,
    AnimOpen(String),
    AnimSave(String, voxel_anim::Rig),
    /// Stand the Animation tab's figure in front of the camera.
    AnimStage,
    /// Save the world's light settings.
    LightingSet(voxel_api::lighting::Lighting),
    /// Create or change a project material.
    MaterialSave(voxel_api::materials::MaterialSpec),
    EffectsRefresh,
    EffectOpen(String),
    EffectSave(String, voxel_fx::Effect),
    EffectDelete(String),
    /// Set a Paths tab point where the camera looks.
    NavPick(paths::NavPoint),
    /// Find the path between the Paths tab's start and goal.
    NavFind,
    /// Add a Splines tab point where the camera looks.
    SplinePick,
    CutscenesRefresh,
    CutsceneOpen(String),
    /// A new cutscene from the camera.
    CutsceneNew(String),
    /// A key where the camera is.
    CutsceneAddKey,
    CutsceneSave(String, voxel_cutscene::Cutscene),
    CutsceneDelete(String),
    DialoguesRefresh,
    DialogueOpen(String),
    DialogueSave(String, voxel_api::session::dialogue::Dialogue),
    DialogueDelete(String),
    /// Forget the saved player data of games played from the editor.
    PlayForgetPlayers,
    ScreensRefresh,
    ScreenOpen(String),
    ScreenSave(String, voxel_ui::Layout),
    ScreenDelete(String),
    /// Save a feedback pin written in the viewport.
    PinAdd(voxel_api::session::pins::PinAdd),
    /// Mark a pin done (true) or open again.
    PinDone(u32, bool),
    PinDelete(u32),
    GraphsRefresh,
    GraphOpen(String),
    GraphSave(String, voxel_api::graph::Graph),
    GraphDelete(String),
}

/// The Play menu's fields.
#[derive(Clone, Debug)]
pub struct PlayForm {
    pub port: u16,
    pub addr: String,
    pub key: String,
}

impl Default for PlayForm {
    fn default() -> Self {
        Self {
            port: voxel_net::DEFAULT_PORT,
            addr: format!("127.0.0.1:{}", voxel_net::DEFAULT_PORT),
            key: String::new(),
        }
    }
}

/// Player mode (`cubiq play`, packaged games): the game without the editor.
#[derive(Debug, Default)]
pub struct PlayerUi {
    /// Esc released the mouse; click to resume, Esc again to quit.
    pub paused: bool,
    /// The game screen has buttons: the mouse points instead of looking.
    pub pointer: bool,
    /// A conversation, the inventory or a game screen with buttons holds
    /// the character still (and its controls). A free pointer alone does
    /// not, nor a screen in a game whose world takes clicks
    /// (`game.set_pointer{world_clicks = true}`): strategy views keep
    /// their keys.
    pub holds: bool,
    /// The mouse is captured and turns the camera.
    pub grabbed: bool,
    /// When the game became ready (seconds since start), for the hint.
    pub ready_at: Option<f64>,
    pub had_focus: bool,
    pub quit: bool,
}

/// Editor state the UI reads and writes, apart from the engine.
pub struct EditorState {
    pub author: String,
    pub project: ProjectInfo,
    pub world: WorldInfo,
    pub tools: ToolState,
    pub profiler: Profiler,
    pub log: Vec<LogLine>,
    pub history: Option<voxel_api::session::HistoryPage>,
    pub history_dirty: bool,
    pub actions: Vec<Action>,
    pub mcp_url: Option<String>,
    /// "Sharing on ..." or "Joined to ...", for the menu bar.
    pub share_status: Option<String>,
    pub show_left: bool,
    pub show_right: bool,
    pub show_bottom: bool,
    pub bottom_tab: ui::BottomTab,
    pub checkpoint_name: String,
    pub started: Instant,
    pub worlds_ui: worlds::WorldsState,
    pub left_tab: ui::LeftTab,
    pub library: library::LibraryState,
    pub workshop: workshop::WorkshopUi,
    /// The open world's level entities.
    pub entities: Vec<voxel_api::session::entities::LevelEntity>,
    pub entity_tool: entities::EntityTool,
    /// Set while playing.
    pub play: Option<play::PlayUi>,
    pub play_form: PlayForm,
    pub scripts: scripts::ScriptsUi,
    pub look: look::LookUi,
    pub graphs: graphs::GraphsUi,
    pub effects: effects::EffectsUi,
    pub paths: paths::PathsUi,
    pub splines: splines::SplinesUi,
    pub cutscenes: cutscenes::CutscenesUi,
    /// Bars and captions over the viewport while a cutscene plays.
    pub cutscene_view: Option<cutscenes::Overlay>,
    pub screens: screens::ScreensUi,
    pub dialogue: dialogue::DialogueUi,
    /// Feedback pins: notes for the agent stuck to places in the world.
    pub pins: pins::PinsUi,
    pub anim: animation::AnimUi,
    pub sound_volume: f32,
    pub sound_muted: bool,
    /// Built-in and project materials, for pickers and swatches.
    pub materials: Vec<voxel_api::materials::MaterialInfo>,
    /// Set in player mode: no editor, just the game.
    pub player: Option<PlayerUi>,
    /// The "Play together" screen of games.
    pub together: together::TogetherUi,
    /// Where the world view is on the window (points), last frame.
    pub view_rect: Option<egui::Rect>,
    /// The mouse pointer a replay moves (`--replay` steps `pointer`,
    /// `click`): drawn over the game, since it is not the real cursor.
    pub replay_pointer: Option<egui::Pos2>,
}

impl EditorState {
    pub fn log(&mut self, error: bool, text: impl Into<String>) {
        let text = text.into();
        if self.player.is_some() {
            // No log panel in `cubiq play`: the terminal is the log.
            if error {
                eprintln!("error: {text}");
            } else {
                println!("{text}");
            }
        } else if error {
            log::warn!("{text}");
        }
        self.log.push(LogLine {
            at: self.started.elapsed().as_secs_f64(),
            error,
            text,
        });
        if self.log.len() > 500 {
            self.log.drain(..100);
        }
    }
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// One for each Glass screen shown at once.
    glass: Vec<voxel_egui::glass::GlassPainter>,
    can_capture: bool,
    eng: Engine,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    painter: Painter,
    sampler: Sampler,
    /// Texture changes egui asked for that are not on the GPU yet (kept
    /// across frames that are skipped).
    textures: egui::TexturesDelta,
}

/// A prefab uploaded as an object model.
#[derive(Clone)]
struct ObjModel {
    id: u64,
    voxel_size: f64,
    height: f64,
}

/// Time a frame may spend reading and uploading object models it has not
/// drawn before (the first is always read).
const MODELS_PER_FRAME: std::time::Duration = std::time::Duration::from_millis(12);

/// The most a single frame counts in a test run's time (see
/// `EditorApp::test_time`).
const LONGEST_TEST_FRAME: f64 = 0.25;

struct EditorApp {
    common: Common,
    settings: Settings,
    handle: SessionHandle,
    thread: Option<SessionThread>,
    events: Receiver<Event>,
    source: Arc<dyn ChunkSource>,
    edits: Arc<voxel_gen::EditList>,
    live: Arc<LiveShared>,
    gfx: Option<Gfx>,
    st: EditorState,
    last_frame: Option<Instant>,
    mcp: Option<(tokio::runtime::Runtime, tokio_util::sync::CancellationToken)>,
    mcp_port: Option<u16>,
    capture: Option<(PathBuf, f64)>,
    replay: Option<replay::Replay>,
    pads: crate::pads::Pads,
    /// Pictures, muting, recording and a background window.
    test: crate::player::TestRun,
    shots_taken: usize,
    /// Seconds of the test run since the game was ready (replays,
    /// `--shots`, `--record`), counting a frame of more than
    /// [`LONGEST_TEST_FRAME`] as that much: a window that stood still
    /// loses no part of the replay or the recording.
    test_time: f64,
    /// Seconds the last frame took beyond what counts in `test_time`: the
    /// sound heard meanwhile is left out of the recording, so it stays
    /// with the pictures.
    frame_excess: f64,
    recorder: Option<record::Recorder>,
    share_host: Option<share::Host>,
    joined: Option<share::Joined>,
    share_log: Receiver<(bool, String)>,
    /// Prefabs uploaded as object models, by name.
    object_models: std::collections::HashMap<String, ObjModel>,
    /// Meshes of smooth people on the GPU, oldest first.
    people_meshes: Vec<u64>,
    /// Running particle effects, and the particle models uploaded.
    fx: effects::Fx,
    fx_models: std::collections::HashSet<u64>,
    /// Prefabs that could not be loaded (until the list reloads).
    object_missing: std::collections::HashSet<String>,
    /// Until when this frame may read and upload new object models: a
    /// game with thousands of models brings them in over several frames
    /// instead of standing still (None: no limit).
    models_due: Option<std::time::Instant>,
    /// The prefab list was reloaded: models may have changed.
    objects_stale: bool,
    /// Rigs of the editor's project (level entities, the Animation tab).
    rigs: figures::RigCache,
    /// Buildings coming down in the game.
    ruins: crate::ruins::Ruins,
    edit_animators: figures::Animators,
    sound: sound::GameSound,
    started: std::time::Instant,
    /// Play mode: a game client (and maybe the server) inside the editor.
    game: Option<play::Play>,
    /// The game on its way (see [`play::Starting`]), and one given up
    /// before it was there.
    starting: Option<play::Starting>,
    given_up: Option<std::thread::JoinHandle<()>>,
    /// The game being started is the player's own, come back to from a
    /// friend's: with why, if it was not their wish.
    back_home: Option<Option<String>>,
    /// Whose fonts are installed: the running game's project folder
    /// (its own fonts, `assets/fonts`), or none (the engine's).
    fonts_game: Option<PathBuf>,
    /// How the game was started: where `game.leave` goes back to.
    home: Option<play::Start>,
    /// On the way to a friend's game, and how many trips so far.
    trip: Option<together::Trip>,
    trips: u32,
    /// Open the game to others as soon as it starts (`cubiq play --host`).
    open_at_start: Option<(Option<u16>, Option<String>)>,
    /// World changes of the game client's copy, for the renderer.
    play_events: Option<Receiver<Event>>,
    play_source: Option<Arc<dyn ChunkSource>>,
    /// Editor camera to return to after playing.
    editor_camera: Option<(WorldPos, f32, f32)>,
    /// The camera from before a cutscene took it over.
    cutscene_camera: Option<(WorldPos, f32, f32, f32)>,
    /// The player's own field of view while a game sets its own.
    own_fov: Option<f32>,
    /// Cutscenes a game played, by name.
    cutscene_cache: std::collections::HashMap<String, Option<voxel_cutscene::Cutscene>>,
    /// Game screens a game showed, by name.
    screen_cache: std::collections::HashMap<String, Option<std::sync::Arc<voxel_ui::Layout>>>,
    quit: bool,
    exit_code: i32,
}

impl EditorApp {
    fn new(common: Common, args: EditArgs, o: Opened, joining: Option<share::Joining>) -> Self {
        let settings = Settings::preset(common.preset);
        let handle = o.thread.handle.clone();
        let mut st = EditorState {
            author: args.author.clone(),
            project: o.project,
            world: o.world,
            tools: ToolState::default(),
            profiler: Profiler::new(),
            log: Vec::new(),
            history: None,
            history_dirty: true,
            actions: Vec::new(),
            mcp_url: None,
            share_status: None,
            show_left: true,
            show_right: true,
            show_bottom: true,
            bottom_tab: ui::BottomTab::Profiler,
            checkpoint_name: String::new(),
            started: Instant::now(),
            worlds_ui: worlds::WorldsState::default(),
            left_tab: ui::LeftTab::Build,
            library: library::LibraryState::default(),
            workshop: workshop::WorkshopUi::default(),
            entities: Vec::new(),
            entity_tool: entities::EntityTool::default(),
            play: None,
            play_form: PlayForm::default(),
            scripts: Default::default(),
            look: Default::default(),
            graphs: Default::default(),
            effects: Default::default(),
            paths: Default::default(),
            splines: Default::default(),
            cutscenes: Default::default(),
            cutscene_view: None,
            screens: Default::default(),
            dialogue: Default::default(),
            pins: Default::default(),
            anim: Default::default(),
            sound_volume: 0.8,
            sound_muted: false,
            materials: voxel_api::materials::list(),
            player: None,
            together: Default::default(),
            view_rect: None,
            replay_pointer: None,
        };
        if args.player {
            st.player = Some(PlayerUi::default());
            st.show_left = false;
            st.show_right = false;
            st.show_bottom = false;
            st.actions.push(Action::PlayStart(match &args.together.join {
                Some(addr) => play::Start::Join {
                    addr: voxel_net::host::read_address(addr).0,
                    key: args.together.key.clone().unwrap_or_default(),
                },
                None => play::Start::Single,
            }));
        }
        if let Ok(w) = o.thread.handle.call(|s| s.world_list()) {
            st.worlds_ui.worlds = w;
        }
        if let Some(g) = &args.preview {
            st.left_tab = ui::LeftTab::Worlds;
            st.worlds_ui.generator = g.clone();
            st.worlds_ui.reset_params();
            st.actions.push(Action::Preview(true));
        }
        st.log(false, format!("opened {} / world {}", st.project.root, st.world.name));
        if !st.project.writable {
            st.log(
                true,
                "read-only: another program has this project open (close `cubiq mcp` and reopen, or use --mcp-port to share one world)",
            );
        }
        let (log_tx, share_log) = share::log_channel();
        let mut share_host = None;
        let mut joined = None;
        if let Some(addr) = &args.share {
            match share::host(addr, handle.clone(), st.author.clone(), log_tx.clone()) {
                Ok(h) => {
                    println!(
                        "Sharing this world on {}. Others join with: cubiq edit <folder> --join <this computer's address>:{} --key {} --author <name>",
                        h.addr,
                        h.addr.port(),
                        h.key
                    );
                    st.log(
                        false,
                        format!(
                            "sharing on {}: others join with --join <this computer's address>:{} --key {}",
                            h.addr,
                            h.addr.port(),
                            h.key
                        ),
                    );
                    st.share_status = Some(format!("sharing on {} (key {})", h.addr, h.key));
                    share_host = Some(h);
                }
                Err(e) => st.log(true, e),
            }
        }
        if let Some(j) = joining {
            let host_author = j.host_author.clone();
            match share::follow(j, handle.clone(), absolute(&args.project).unwrap_or_default(), log_tx) {
                Ok(l) => {
                    st.log(false, format!("joined {} (hosted by {host_author}) as {}", l.host, st.author));
                    st.share_status = Some(format!("joined {}", l.host));
                    joined = Some(l);
                }
                Err(e) => st.log(true, e),
            }
        }
        Self {
            object_models: Default::default(),
            people_meshes: Vec::new(),
            fx: Default::default(),
            fx_models: Default::default(),
            objects_stale: false,
            object_missing: Default::default(),
            models_due: None,
            rigs: Default::default(),
            ruins: Default::default(),
            edit_animators: Default::default(),
            sound: sound::GameSound::for_test(args.test.mute, args.test.record.is_some()),
            started: std::time::Instant::now(),
            game: None,
            fonts_game: None,
            home: None,
            trip: None,
            trips: 0,
            starting: None,
            given_up: None,
            back_home: None,
            open_at_start: args.together.host.then(|| (args.together.port, args.together.key.clone())),
            play_events: None,
            play_source: None,
            editor_camera: None,
            cutscene_camera: None,
            own_fov: None,
            cutscene_cache: Default::default(),
            screen_cache: Default::default(),
            share_host,
            joined,
            share_log,
            common,
            settings,
            handle,
            thread: Some(o.thread),
            events: o.events,
            source: o.source,
            edits: o.edits,
            live: Arc::new(LiveShared::default()),
            gfx: None,
            st,
            last_frame: None,
            mcp: None,
            mcp_port: args.mcp_port,
            capture: args.capture.clone().map(|p| (p, args.capture_after)),
            test: {
                let mut t = args.test.clone();
                t.shots.retain(|s| s.is_finite() && *s >= 0.0);
                t.shots.sort_by(f64::total_cmp);
                t
            },
            shots_taken: 0,
            test_time: 0.0,
            frame_excess: 0.0,
            recorder: args.test.record.as_ref().and_then(|dir| {
                record::Recorder::start(dir, args.test.record_fps)
                    .map_err(|e| eprintln!("--record {}: {e}", dir.display()))
                    .ok()
            }),
            pads: Default::default(),
            replay: args.replay.as_ref().and_then(|p| {
                let r = std::fs::read_to_string(p)
                    .map_err(|e| e.to_string())
                    .and_then(|t| replay::Replay::parse(&t));
                r.map_err(|e| eprintln!("--replay {}: {e}", p.display())).ok()
            }),
            quit: false,
            exit_code: 0,
        }
    }

    fn start_mcp(&mut self, port: u16) {
        let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                self.st.log(true, format!("MCP: cannot start: {e}"));
                return;
            }
        };
        // Agents get two kinds of pictures: the live viewport (exactly what
        // the person sees) and free renders from any camera. The second
        // needs its own engine; it is created on the first render request,
        // with half-size pools so the editor and it fit an 8 GB Mac.
        let renderer = crate::mcp_render::GpuRenderer::start(self.common.settings(), self.common.pool_scale * 0.5, 2);
        let opts = voxel_mcp::ServerOptions {
            author: "agent".into(),
            renderer: Some(renderer),
            live_view: Some(Arc::new(EditorLiveView { shared: self.live.clone() })),
            // Benchmarks and self-tests run as child processes of this binary.
            engine_exe: std::env::current_exe().ok(),
            projects_root: std::path::Path::new(&self.st.project.root).parent().map(Path::to_path_buf),
            ..Default::default()
        };
        let server = voxel_mcp::VoxelServer::with_handle(self.handle.clone(), &opts);
        let stop = tokio_util::sync::CancellationToken::new();
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        match rt.block_on(voxel_mcp::serve_http(server, addr, stop.clone())) {
            Ok((bound, _join)) => {
                let url = format!("http://{bound}/mcp");
                self.st.log(false, format!("MCP server for agents at {url}"));
                println!("MCP server for agents at {url}");
                self.st.mcp_url = Some(url);
                self.mcp = Some((rt, stop));
            }
            Err(e) => self.st.log(true, format!("MCP: cannot listen on {addr}: {e}")),
        }
    }

    fn shutdown(&mut self) {
        if let Some(h) = self.share_host.take() {
            h.stop();
        }
        if let Some((rt, stop)) = self.mcp.take() {
            stop.cancel();
            rt.shutdown_timeout(std::time::Duration::from_secs(1));
        }
        self.gfx = None;
        // Release the project (lock, journal) before the process exits.
        let _ = self.handle.call(|s| {
            s.close();
            Ok(())
        });
        self.thread = None;
    }

    fn init(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let mut attrs = Window::default_attributes()
            .with_title(format!("Cubiq editor: {} / {}", self.st.project.name, self.st.world.name))
            .with_window_icon(crate::icon::window_icon())
            .with_inner_size(winit::dpi::LogicalSize::new(1600.0, 1000.0));
        if let Some((w, h)) = self.test.record_size {
            // Pictures of exactly this size: in pixels, and not resized.
            attrs = attrs.with_inner_size(winit::dpi::PhysicalSize::new(w, h)).with_resizable(false);
        }
        if self.test.background {
            // Behind other work: no focus taken, never fullscreen.
            attrs = attrs.with_active(false);
        }
        if self.st.player.is_some() {
            attrs = attrs.with_title(self.st.project.name.clone());
            if !self.common.windowed && !self.test.background && self.test.record_size.is_none() {
                attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            }
        }
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = GpuContext::instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let ctx = pollster::block_on(GpuContext::new(&instance, Some(&surface)))?;
        let caps = surface.get_capabilities(&ctx.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.remove_srgb_suffix() != *f)
            .unwrap_or(caps.formats[0]);
        let can_capture = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if can_capture {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: if self.settings.vsync {
                wgpu::PresentMode::Fifo
            } else {
                wgpu::PresentMode::AutoNoVsync
            },
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&ctx.device, &config);
        let workers = self.common.workers(&self.settings);
        let painter = Painter::new(&ctx.device, format);
        let mut eng = Engine::with_source(
            ctx,
            self.settings.clone(),
            self.source.clone(),
            self.edits.clone(),
            self.common.pool_scale,
            format,
            (config.width, config.height),
            workers,
        );
        // The screens over the world end each frame.
        eng.renderer.more_orders = true;
        let sp = self.st.world.spawn_point;
        eng.camera.pos = WorldPos::from_metres(DVec3::from_array(sp) + DVec3::new(0.0, 4.0, 0.0));
        let egui_ctx = egui::Context::default();
        egui_ctx.set_visuals(egui::Visuals::dark());
        screens::install_fonts(&egui_ctx, Vec::new());
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(eng.renderer.ctx.device.limits().max_texture_dimension_2d as usize),
        );
        self.gfx = Some(Gfx {
            window,
            surface,
            config,
            can_capture,
            eng,
            egui_ctx,
            egui_state,
            painter,
            glass: Vec::new(),
            sampler: Sampler::new(self.source.clone(), 0),
            textures: Default::default(),
        });
        self.sync_materials();
        self.sync_lighting();
        // The world that is open at startup: its entities and pins (a
        // world opened later goes through show_session_world).
        self.refresh_entities();
        self.refresh_pins(false);
        if let Some(port) = self.mcp_port {
            self.start_mcp(port);
        }
        Ok(())
    }

    fn reconfigure(&mut self) {
        if let Some(g) = &mut self.gfx {
            let size = g.window.inner_size();
            g.config.width = size.width.max(1);
            g.config.height = size.height.max(1);
            g.surface.configure(&g.eng.renderer.ctx.device, &g.config);
        }
    }

    /// Session events: what changed must be regenerated.
    fn drain_events(&mut self) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::WorldChanged { min, max, seq, .. } => {
                    // While playing, the screen shows the game's copy.
                    if let Some(g) = &mut self.gfx
                        && self.game.is_none()
                    {
                        let pad = DVec3::splat(0.5);
                        g.eng.invalidate(DVec3::from_array(min) - pad, DVec3::from_array(max) + pad);
                        g.sampler = Sampler::new(self.source.clone(), 0);
                    }
                    self.st.profiler.note_edit(seq);
                    self.st.history_dirty = true;
                }
                Event::WorldOpened { world } => {
                    self.st.log(false, format!("world {world} opened"));
                    // Follow the session when an agent opens another world.
                    // A joiner's copy also reloads when the host compacts or
                    // changes materials (same world name).
                    let other = world != self.st.world.name;
                    if (other || self.joined.is_some()) && self.gfx.is_some() && self.game.is_none() {
                        self.show_session_world(other);
                    }
                }
                Event::MaterialsChanged => self.sync_materials(),
                Event::EntitiesChanged { .. } => self.refresh_entities(),
                Event::LightingChanged { .. } => self.sync_lighting(),
                // Notes have no editor panel yet (see notes.rs).
                Event::PinsChanged { .. } => self.refresh_pins(true),
                Event::ProjectOpened { .. } => self.sync_materials(),
                Event::ProjectClosed => {}
            }
        }
    }

    fn apply_actions(&mut self) {
        for (error, text) in self.share_log.try_iter().collect::<Vec<_>>() {
            self.st.log(error, text);
        }
        if let Some(h) = &self.share_host {
            let n = h.joined();
            let base = format!("sharing on {} (key {})", h.addr, h.key);
            self.st.share_status = Some(if n.is_empty() {
                base
            } else {
                format!("{base}, with {}", n.join(", "))
            });
        }
        if let Some(j) = &self.joined
            && j.lost.load(std::sync::atomic::Ordering::Relaxed)
        {
            self.st.share_status = Some(format!("disconnected from {}", j.host));
        }
        // Lighting sliders show at once; they are saved when let go.
        if let Some(p) = self.st.look.preview.take()
            && let Some(g) = &mut self.gfx
            && self.game.is_none()
        {
            g.eng.set_light(&p);
        }
        let mut actions = std::mem::take(&mut self.st.actions);
        // Workshop symmetry repeats edits on the other side of the box.
        for a in &mut actions {
            if let Action::Edit(ops, _) = a {
                *ops = self.st.workshop.symmetric(std::mem::take(ops));
            }
        }
        if let Some(j) = &self.joined {
            // A joiner's changes go to the host; local-only actions stay.
            let mut keep = Vec::new();
            for a in actions {
                let cmd = match a {
                    Action::Edit(ops, label) => Some(share::Cmd::Edit { ops, label }),
                    Action::Undo => Some(share::Cmd::Undo),
                    Action::Redo => Some(share::Cmd::Redo),
                    Action::Checkpoint(name) => Some(share::Cmd::Checkpoint { name }),
                    Action::PrefabFromRegion { name, min, max, trim } => Some(share::Cmd::PrefabFromRegion { name, min, max, trim }),
                    Action::PrefabDelete(name) => Some(share::Cmd::PrefabDelete { name }),
                    Action::EntityPlace(e) => Some(share::Cmd::EntityPlace(e)),
                    Action::EntityUpdate(e) => Some(share::Cmd::EntityUpdate(Box::new(e))),
                    Action::EntityDelete(id) => Some(share::Cmd::EntityDelete { id }),
                    Action::OpenWorld(_)
                    | Action::CreateWorld { .. }
                    | Action::ImportVox { .. }
                    | Action::ImportMesh(_)
                    | Action::BookmarkSave(_)
                    | Action::WorkshopOpen(_)
                    | Action::WorkshopSave
                    | Action::LightingSet(_)
                    | Action::MaterialSave(_)
                    | Action::GraphSave(..)
                    | Action::GraphDelete(_)
                    | Action::EffectSave(..)
                    | Action::CutsceneSave(..)
                    | Action::CutsceneDelete(_)
                    | Action::ScreenSave(..)
                    | Action::ScreenDelete(_)
                    | Action::DialogueSave(..)
                    | Action::DialogueDelete(_)
                    | Action::PinAdd(_)
                    | Action::PinDone(..)
                    | Action::PinDelete(_)
                    | Action::EffectDelete(_)
                    | Action::WorkshopMirror(_) => {
                        self.st.log(true, "only the host can do that while you are joined");
                        None
                    }
                    other => {
                        keep.push(other);
                        None
                    }
                };
                if let Some(c) = cmd
                    && let Err(e) = j.send(c)
                {
                    self.st.log(true, format!("cannot reach the host: {e}"));
                }
            }
            actions = keep;
        }
        for a in actions {
            let author = self.st.author.clone();
            let r: ApiResult<String> = match a {
                Action::Edit(ops, label) => {
                    let n = ops.len();
                    self.handle
                        .call(move |s| s.edit(&author, &ops, Some(&label)))
                        .map(|r| format!("edit #{}: {n} op(s)", r.seq))
                }
                Action::Undo => self
                    .handle
                    .call(move |s| s.undo(&author))
                    .map(|r| format!("undo {}", r.label.unwrap_or_else(|| format!("#{}", r.target)))),
                Action::Redo => self
                    .handle
                    .call(move |s| s.redo(&author))
                    .map(|r| format!("redo {}", r.label.unwrap_or_else(|| format!("#{}", r.target)))),
                Action::Checkpoint(name) => self
                    .handle
                    .call(move |s| s.checkpoint(&author, &name))
                    .map(|c| format!("checkpoint {} at #{}", c.name, c.seq)),
                Action::RefreshHistory => {
                    self.st.history_dirty = true;
                    continue;
                }
                Action::Teleport(p) => {
                    if let Some(g) = &mut self.gfx {
                        g.eng.camera.pos = WorldPos::from_metres(p);
                    }
                    continue;
                }
                Action::OpenWorld(name) => self.handle.call(move |s| s.world_open(&name)).map(|w| {
                    let t = format!("opened world {}", w.name);
                    self.show_session_world(true);
                    t
                }),
                Action::CreateWorld {
                    name,
                    generator,
                    params,
                    seed,
                } => self
                    .handle
                    .call(move |s| s.world_create(&name, &generator, &params, seed, "", false))
                    .map(|w| {
                        let t = format!("created world {} ({})", w.name, w.generator);
                        self.show_session_world(true);
                        t
                    }),
                Action::Preview(on) => {
                    if on {
                        self.preview();
                    } else {
                        self.show_session_world(false);
                    }
                    continue;
                }
                Action::RefreshLibrary => {
                    self.st.library.dirty = true;
                    self.sync_materials();
                    continue;
                }
                Action::PrefabFromRegion { name, min, max, trim } => {
                    self.st.library.dirty = true;
                    self.handle
                        .call(move |s| s.prefab_from_region(&name, min, max, "", trim, false, &Cancel::default()))
                        .map(|p| {
                            let t = prefab_line("saved prefab", &p);
                            self.pick_prefab(&p);
                            t
                        })
                }
                Action::ImportVox { name, path, overwrite } => {
                    self.st.library.dirty = true;
                    self.handle
                        .call(move |s| s.prefab_import_vox(&name, &path, "", overwrite, true))
                        .map(|r| self.imported(r))
                }
                Action::ImportMesh(req) => {
                    self.st.library.dirty = true;
                    self.handle.call(move |s| s.prefab_import_mesh(&req)).map(|r| self.imported(r))
                }
                Action::LibraryAdd(name) => {
                    self.st.library.dirty = true;
                    let n = name.clone();
                    let r = self.handle.call(move |s| {
                        s.library_add(&voxel_api::session::library::LibraryAdd {
                            names: vec![n],
                            overwrite: false,
                        })
                    });
                    r.map(|added| {
                        self.sync_materials();
                        // A prop is ready to stamp straight away.
                        if let Some(a) = added.added.iter().find(|a| a.kind == "prop")
                            && let Ok(p) = self.handle.call({
                                let n = a.name.clone();
                                move |s| s.prefab_info(&n)
                            })
                        {
                            self.pick_prefab(&p);
                        }
                        match (added.added.first(), added.skipped.first()) {
                            (Some(a), _) => format!("added {} ({}): {}", a.name, a.kind, a.how_to_use),
                            (None, Some(k)) => format!("{}: {}", k.name, k.reason),
                            _ => format!("{name}: nothing to add"),
                        }
                    })
                }
                Action::PrefabDelete(name) => {
                    self.st.library.dirty = true;
                    if self.st.tools.stamp.prefab.as_ref().is_some_and(|(n, _)| *n == name) {
                        self.st.tools.stamp.prefab = None;
                    }
                    self.handle
                        .call(move |s| s.prefab_delete(&name).map(|_| format!("deleted prefab {name}")))
                }
                Action::BookmarkSave(name) => {
                    self.st.library.dirty = true;
                    let pose = *self.live.camera.lock().unwrap();
                    match pose {
                        Some(pose) => self
                            .handle
                            .call(move |s| s.bookmark_save(&name, &pose).map(|_| format!("saved bookmark {name}"))),
                        None => continue,
                    }
                }
                Action::WorkshopOpen(req) => {
                    self.handle.call(move |s| s.workshop_open(&author, &req)).map(|w| {
                        let t = format!(
                            "{} workshop for {} ({})",
                            if w.created { "new" } else { "opened" },
                            w.prefab,
                            w.hint
                        );
                        self.show_session_world(false);
                        if let Some(g) = &mut self.gfx {
                            // Look at the box from the front and above.
                            let (lo, hi) = (DVec3::from_array(w.box_min), DVec3::from_array(w.box_max));
                            let c = (lo + hi) * 0.5;
                            let r = (hi - lo).length().max(1.0);
                            let cam = &mut g.eng.camera;
                            cam.pos = WorldPos::from_metres(c + DVec3::new(0.0, 0.45 * r, -1.1 * r));
                            cam.yaw = std::f32::consts::FRAC_PI_2;
                            cam.pitch = -0.35;
                        }
                        t
                    })
                }
                Action::EntityPlace(e) => self.handle.call(move |s| s.entity_place(&e)).map(|e| {
                    self.st.entity_tool.selected = Some(e.id);
                    format!("placed {} #{}", e.kind, e.id)
                }),
                Action::EntityUpdate(e) => self
                    .handle
                    .call(move |s| s.entity_update(&e))
                    .map(|e| format!("changed {} #{}", e.kind, e.id)),
                Action::EntityDelete(id) => self
                    .handle
                    .call(move |s| s.entity_delete(id))
                    .map(|_| format!("deleted entity #{id}")),
                Action::LightingSet(l) => self
                    .handle
                    .call(move |s| s.lighting_set(&l))
                    .map(|p| format!("lighting saved (sun {:.0} degrees above the horizon)", p.sun_elevation)),
                Action::EffectsRefresh => match self.handle.call(|s| s.effect_list()) {
                    Ok(l) => {
                        self.st.effects.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::EffectOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.effect_get(&n)) {
                        Ok(fx) => {
                            self.st.effects.opened(name, &fx);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::EffectSave(name, fx) => {
                    let r = self.handle.call(move |s| s.effect_save(&name, &fx));
                    self.fx.cache.clear();
                    self.st.actions.push(Action::EffectsRefresh);
                    r.map(|i| format!("saved effect {} ({} particles, {:.1} s)", i.name, i.particles, i.seconds))
                }
                Action::EffectDelete(name) => {
                    let n = name.clone();
                    let r = self.handle.call(move |s| s.effect_delete(&n));
                    self.fx.cache.clear();
                    self.st.effects.open = None;
                    self.st.actions.push(Action::EffectsRefresh);
                    r.map(|_| format!("deleted effect {name}"))
                }
                Action::SplinePick => {
                    let Some(g) = &self.gfx else { continue };
                    let cam = &g.eng.camera;
                    let eye = cam.pos.to_metres();
                    let (look, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
                    let dir = look.as_dvec3().to_array();
                    let hit = self
                        .handle
                        .call(move |s| s.raycast(eye.to_array(), dir, 600.0, &voxel_api::Cancel::new(None)));
                    match hit {
                        Ok(Some(h)) => self.st.splines.add(h.point),
                        Ok(None) => self.st.splines.status = "Nothing there: point the middle of the view at the ground.".into(),
                        Err(e) => self.st.splines.status = e.to_string(),
                    }
                    continue;
                }
                Action::NavPick(which) => {
                    let Some(g) = &self.gfx else { continue };
                    let cam = &g.eng.camera;
                    let eye = cam.pos.to_metres();
                    let (look, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
                    let dir = look.as_dvec3().to_array();
                    let hit = self
                        .handle
                        .call(move |s| s.raycast(eye.to_array(), dir, 600.0, &voxel_api::Cancel::new(None)));
                    match hit {
                        Ok(Some(h)) => {
                            let p = &mut self.st.paths;
                            match which {
                                paths::NavPoint::Start => p.start = Some(h.point),
                                paths::NavPoint::Goal => p.goal = Some(h.point),
                                paths::NavPoint::Area => {
                                    let (c, r) = (h.point, p.area);
                                    let params = voxel_sim::NavParams {
                                        // At most 40 x 40 squares, so the dots stay cheap to draw.
                                        cell: (r / 20.0).max(0.5),
                                        ..Default::default()
                                    };
                                    // Around the ground of each square, so slopes show whole.
                                    let m = self.handle.call(move |s| {
                                        let mut w = s.sim_world()?;
                                        let cancel = voxel_api::Cancel::new(None);
                                        let mut near = |x: f64, z: f64| {
                                            s.ground_height(&[[x, z]], &cancel)
                                                .ok()
                                                .and_then(|g| g.first().and_then(|g| g.height))
                                                .filter(|y| (y - c[1]).abs() < 8.0)
                                                .or(Some(c[1]))
                                        };
                                        Ok(voxel_sim::nav::walk_map_with(
                                            &mut w,
                                            &params,
                                            [c[0] - r, c[2] - r],
                                            [c[0] + r, c[2] + r],
                                            &mut near,
                                            3.0,
                                        ))
                                    });
                                    match m {
                                        Ok(m) => {
                                            let n = m.floor.iter().flatten().count();
                                            p.status = format!(
                                                "{n} of {} squares around ({:.0}, {:.0}) are floor a character fits on.",
                                                m.floor.len(),
                                                c[0],
                                                c[2]
                                            );
                                            p.map = Some(m);
                                        }
                                        Err(e) => p.status = e.to_string(),
                                    }
                                }
                            }
                            continue;
                        }
                        Ok(None) => Err(voxel_api::ApiError::invalid(
                            "camera",
                            "the middle of the view shows no ground within 600 m",
                        )),
                        Err(e) => Err(e),
                    }
                }
                Action::NavFind => {
                    let p = &self.st.paths;
                    let (Some(a), Some(b)) = (p.start, p.goal) else { continue };
                    let mut params = voxel_sim::NavParams {
                        max_nodes: p.max_nodes,
                        ..Default::default()
                    };
                    if !p.jump {
                        params.jump_up = 0.0;
                    }
                    let r = self.handle.call(move |s| {
                        let mut w = s.sim_world()?;
                        let t = std::time::Instant::now();
                        let r = voxel_sim::nav::find_path(&mut w, &params, DVec3::from_array(a), DVec3::from_array(b));
                        Ok((r, t.elapsed().as_secs_f64() * 1000.0))
                    });
                    let p = &mut self.st.paths;
                    match r {
                        Ok((Ok(path), ms)) => {
                            p.status = paths::describe(&path, ms);
                            p.path = Some(path);
                        }
                        Ok((Err(e), _)) => {
                            p.status = format!("No path: {e}.");
                            p.path = None;
                        }
                        Err(e) => p.status = e.to_string(),
                    }
                    continue;
                }
                Action::PinAdd(req) => self
                    .handle
                    .call(move |s| s.pin_add(&author, &req))
                    .map(|p| format!("pin {} saved: your agent sees it with pin_list", p.id)),
                Action::PinDone(id, done) => {
                    let status = if done {
                        voxel_api::session::pins::PinStatus::Done
                    } else {
                        voxel_api::session::pins::PinStatus::Open
                    };
                    let req = voxel_api::session::pins::PinUpdate {
                        id,
                        status: Some(status),
                        ..Default::default()
                    };
                    self.handle
                        .call(move |s| s.pin_update(&author, &req))
                        .map(|p| format!("pin {} {}", p.id, if done { "marked done" } else { "reopened" }))
                }
                Action::PinDelete(id) => self.handle.call(move |s| s.pin_delete(id)).map(|_| format!("pin {id} deleted")),
                Action::CutscenesRefresh => match self.handle.call(|s| s.cutscene_list()) {
                    Ok(l) => {
                        self.st.cutscenes.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::CutsceneOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.cutscene_get(&n)) {
                        Ok(c) => {
                            self.st.cutscenes.opened(name, &c);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::CutsceneNew(name) => {
                    let Some(g) = &self.gfx else { continue };
                    let cam = &g.eng.camera;
                    let eye = cam.pos.to_metres();
                    let (look, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
                    let c = voxel_cutscene::example(eye, eye + look.as_dvec3() * 20.0);
                    self.st.cutscenes.opened(name, &c);
                    continue;
                }
                Action::CutsceneAddKey => {
                    let Some(g) = &self.gfx else { continue };
                    let cam = &g.eng.camera;
                    let eye = cam.pos.to_metres();
                    let (look, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
                    let r = |v: glam::DVec3| v.to_array().map(|x| (x * 100.0).round() / 100.0);
                    self.st
                        .cutscenes
                        .add_key(r(eye), r(eye + look.as_dvec3() * 20.0), cam.hfov.to_degrees() as f64);
                    continue;
                }
                Action::CutsceneSave(name, c) => {
                    let r = self.handle.call(move |s| s.cutscene_save(&name, &c));
                    self.st.actions.push(Action::CutscenesRefresh);
                    r.map(|i| format!("saved cutscene {} ({} keys, {:.1} s)", i.name, i.keys, i.seconds))
                }
                Action::CutsceneDelete(name) => {
                    let n = name.clone();
                    let r = self.handle.call(move |s| s.cutscene_delete(&n));
                    self.st.cutscenes.open = None;
                    self.st.actions.push(Action::CutscenesRefresh);
                    r.map(|_| format!("deleted cutscene {name}"))
                }
                Action::DialoguesRefresh => match self.handle.call(|s| s.dialogue_list()) {
                    Ok(l) => {
                        self.st.dialogue.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::DialogueOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.dialogue_get(&n)) {
                        Ok(d) => {
                            self.st.dialogue.opened(name, &d);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::DialogueSave(name, d) => {
                    let r = self.handle.call(move |s| s.dialogue_save(&name, &d));
                    self.st.actions.push(Action::DialoguesRefresh);
                    r.map(|i| format!("saved dialogue {} ({} nodes)", i.name, i.nodes))
                }
                Action::DialogueDelete(name) => {
                    let n = name.clone();
                    let r = self.handle.call(move |s| s.dialogue_delete(&n));
                    self.st.dialogue.open = None;
                    self.st.dialogue.trial = None;
                    self.st.actions.push(Action::DialoguesRefresh);
                    r.map(|_| format!("deleted dialogue {name}"))
                }
                Action::PlayForgetPlayers => {
                    if self.game.is_some() || self.starting.is_some() {
                        Err(voxel_api::ApiError::precondition("stop the game first, then forget its saves"))
                    } else {
                        let saves = play::saves_dir(&PathBuf::from(&self.st.project.root));
                        match std::fs::remove_dir_all(&saves) {
                            Ok(()) => Ok("forgot the play-test saves: the next play starts fresh".to_string()),
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("there were no play-test saves".to_string()),
                            Err(e) => Err(voxel_api::ApiError::new(
                                voxel_api::ErrorCode::Io,
                                format!("{}: {e}", saves.display()),
                            )),
                        }
                    }
                }
                Action::ScreensRefresh => match self.handle.call(|s| s.ui_list()) {
                    Ok(l) => {
                        self.st.screens.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::ScreenOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.ui_get(&n)) {
                        Ok(l) if l.glass.is_some() => Ok(format!(
                            "'{name}' is written in Glass: change assets/ui/{name}.glass, or ask your agent (glass_get, glass_save, glass_preview)"
                        )),
                        Ok(l) => {
                            self.st.screens.opened(name, &l);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::ScreenSave(name, l) => {
                    let r = self.handle.call(move |s| s.ui_save(&name, &l));
                    self.screen_cache.clear();
                    self.st.actions.push(Action::ScreensRefresh);
                    r.map(|i| format!("saved screen {} ({} elements)", i.name, i.elements))
                }
                Action::ScreenDelete(name) => {
                    let n = name.clone();
                    let r = self.handle.call(move |s| s.ui_delete(&n));
                    self.st.screens.open = None;
                    self.screen_cache.clear();
                    self.st.actions.push(Action::ScreensRefresh);
                    r.map(|_| format!("deleted screen {name}"))
                }
                Action::GraphsRefresh => match self.handle.call(|s| s.graph_list()) {
                    Ok(l) => {
                        self.st.graphs.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::GraphOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.graph_get(&n)) {
                        Ok(g) => {
                            self.st.graphs.opened(name, &g);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::GraphSave(name, g) => {
                    let r = self.handle.call(move |s| s.graph_save(&name, &g));
                    self.st.actions.push(Action::GraphsRefresh);
                    r.map(|i| format!("saved graph {} ({} nodes)", i.name, i.nodes))
                }
                Action::GraphDelete(name) => {
                    let n = name.clone();
                    let r = self.handle.call(move |s| s.graph_delete(&n));
                    self.st.graphs.open = None;
                    self.st.actions.push(Action::GraphsRefresh);
                    r.map(|_| format!("deleted graph {name}"))
                }
                Action::MaterialSave(spec) => self
                    .handle
                    .call(move |s| s.material_define_full(&spec))
                    .map(|m| format!("material {} saved (id {})", m.name, m.id)),
                Action::ScriptsRefresh => match self.handle.call(|s| s.script_list()) {
                    Ok(l) => {
                        self.st.scripts.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::ScriptOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.script_read(&n)) {
                        Ok(text) => {
                            self.st.scripts.opened(name, text);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::ScriptSave { name, source } => {
                    let (n, src) = (name.clone(), source.clone());
                    self.handle.call(move |s| s.script_write(&n, &src)).map(|i| {
                        self.st.scripts.saved_now(&name, &source);
                        format!("saved scripts/{}.luau ({} lines)", i.name, i.lines)
                    })
                }
                Action::ScriptDelete(name) => {
                    let n = name.clone();
                    self.handle.call(move |s| s.script_delete(&n)).map(|_| {
                        let sc = &mut self.st.scripts;
                        if sc.open.as_deref() == Some(name.as_str()) {
                            sc.open = None;
                        }
                        sc.dirty = true;
                        format!("deleted scripts/{name}.luau")
                    })
                }
                Action::AnimRefresh => match self.handle.call(|s| s.rig_list()) {
                    Ok(l) => {
                        self.st.anim.list = l;
                        continue;
                    }
                    Err(e) => Err(e),
                },
                Action::AnimOpen(name) => {
                    let n = name.clone();
                    match self.handle.call(move |s| s.rig_get(&n)) {
                        Ok(rig) => {
                            self.st.anim.opened(name, rig);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Action::AnimSave(name, rig) => {
                    let (n, r) = (name.clone(), rig.clone());
                    self.handle.call(move |s| s.rig_save(&n, &r)).map(|i| {
                        let a = &mut self.st.anim;
                        if a.name.as_deref() == Some(name.as_str()) {
                            a.saved = Some(rig);
                        }
                        a.dirty = true;
                        self.rigs.clear();
                        format!(
                            "saved assets/rigs/{}.toml ({} parts, {} clips)",
                            i.name,
                            i.parts.len(),
                            i.clips.len()
                        )
                    })
                }
                Action::AnimStage => {
                    // Stand the figure where the camera looks (or 4 m ahead).
                    let Some(g) = &self.gfx else { continue };
                    let cam = &g.eng.camera;
                    let (look, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
                    let look = look.as_dvec3();
                    let flat = DVec3::new(look.x, 0.0, look.z).normalize_or(DVec3::X);
                    let eye = cam.pos.to_metres();
                    let hit = self
                        .handle
                        .call(move |s| s.raycast(eye.to_array(), look.to_array(), 60.0, &Cancel::default()))
                        .ok()
                        .flatten();
                    let at = match hit {
                        Some(h) => DVec3::from_array(h.point),
                        None => eye + flat * 4.0 - DVec3::Y * 1.6,
                    };
                    let yaw = (-flat.z).atan2(-flat.x).to_degrees();
                    self.st.anim.stage = Some((at, yaw));
                    continue;
                }
                Action::PlayStart(how) => {
                    if self.game.is_some() || self.starting.is_some() {
                        continue;
                    }
                    self.start_game(how);
                    continue;
                }
                Action::PlayStop => {
                    self.stop_play();
                    continue;
                }
                Action::Together(ask) => {
                    self.together(ask);
                    continue;
                }
                Action::WorkshopSave => {
                    self.st.library.dirty = true;
                    self.handle
                        .call(|s| s.workshop_save(&Default::default(), &Cancel::default()))
                        .map(|p| prefab_line("saved model", &p))
                }
                Action::WorkshopMirror(m) => self
                    .handle
                    .call(move |s| s.workshop_mirror(&author, &m, &Cancel::default()))
                    .map(|r| format!("edit #{}: mirrored half", r.seq)),
                Action::SetCamera(p) => {
                    if let Some(g) = &mut self.gfx {
                        let c = &mut g.eng.camera;
                        c.pos = WorldPos::from_metres(DVec3::from_array(p.position));
                        c.yaw = p.yaw_deg.to_radians();
                        c.pitch = p.pitch_deg.to_radians().clamp(-1.55, 1.55);
                        c.hfov = p.fov_deg.to_radians();
                    }
                    continue;
                }
            };
            match r {
                Ok(t) => self.st.log(false, t),
                Err(e) => self.st.log(true, e.to_string()),
            }
            self.st.history_dirty = true;
        }
        if self.st.history_dirty {
            self.st.history_dirty = false;
            let author = self.st.author.clone();
            if let Ok(h) = self.handle.call(|s| s.history(200, 0)) {
                self.st.history = Some(h);
            }
            if let Ok(w) = self.handle.call(move |s| s.world_info(&author)) {
                self.st.world = w;
            }
        }
        let library_open = self.st.show_left && self.st.left_tab == ui::LeftTab::Library;
        if self.st.library.needs_reload(library_open) {
            self.refresh_library();
        }
        if library_open && self.st.library.starter_open {
            self.draw_library_icons();
        }
    }

    /// Draw a few missing starter-library icons each frame (they are made
    /// on the CPU, about a millisecond each), so the panel fills in quickly
    /// without stalling a frame.
    fn draw_library_icons(&mut self) {
        let missing: Vec<String> = self
            .st
            .library
            .starter
            .iter()
            .filter(|i| !self.st.library.icons.contains_key(&i.name))
            .take(6)
            .map(|i| i.name.clone())
            .collect();
        for name in missing {
            let n = name.clone();
            let icon = self.handle.call(move |s| s.library_icon(&n, library::ICON_PX)).ok();
            self.st.library.icons.insert(name, library::IconSlot::Pixels(icon));
        }
    }

    /// Upload a prefab's voxels as an object model once; None if it cannot
    /// be loaded.
    fn object_model(&mut self, name: &str) -> Option<ObjModel> {
        if let Some(m) = self.object_models.get(name) {
            return Some(m.clone());
        }
        if self.object_missing.contains(name) {
            return None;
        }
        if self.models_due.is_some_and(|due| std::time::Instant::now() > due) {
            return None;
        }
        let g = self.gfx.as_mut()?;
        let n = name.to_string();
        // '#<hash>' models are made while a game runs (debris): they live in
        // the game client's copy of the project, and may not have arrived yet.
        let found = match (name.starts_with('#'), &self.game) {
            (true, Some(game)) => game.client.core.session.prefab_object(name),
            (true, None) => return None,
            // In a friend's game its models count, not this project's.
            (false, Some(game)) if game.server.is_none() => game.client.core.session.prefab_object(name),
            _ => self.handle.call(move |s| s.prefab_object(&n)),
        };
        let Ok((hash, model, vs)) = found else {
            if !name.starts_with('#') {
                self.object_missing.insert(name.to_string());
            }
            return None;
        };
        let id = crate::object_models::model_id(&hash);
        let r = &mut g.eng.renderer;
        match crate::object_models::upload_what_fits(&mut r.objects, &r.ctx.queue, id, model.size(), &model.voxels()) {
            Ok(0) => {}
            Ok(_) => self.st.log(
                true,
                format!("object {name}: the pool for moving models is full, so it is drawn coarser than it is up close"),
            ),
            Err(e) => {
                self.st.log(true, format!("object {name}: {e}"));
                return None;
            }
        }
        let names = match (name.starts_with('#'), &self.game) {
            (true, _) => Vec::new(),
            (false, Some(game)) if game.server.is_none() => game.client.core.session.prefab_colours(name),
            _ => {
                let n = name.to_string();
                self.handle.call(move |s| Ok(s.prefab_colours(&n))).unwrap_or_default()
            }
        };
        if let Some(g) = self.gfx.as_mut() {
            g.eng
                .renderer
                .objects
                .set_colour_names(id, crate::object_models::colour_names(&names));
        }
        let m = ObjModel {
            id,
            voxel_size: vs,
            height: model.size().y as f64 * vs,
        };
        self.object_models.insert(name.to_string(), m.clone());
        Some(m)
    }

    /// Objects drawn this frame: level props, and under the Stamp tool the
    /// picked prefab where a click would place it.
    fn update_objects(&mut self) {
        if self.gfx.is_none() {
            return;
        }
        self.models_due = None;
        if self.objects_stale {
            // Prefabs may have changed: forget models no longer current.
            self.objects_stale = false;
            self.object_missing.clear();
            self.rigs.clear();
            if let Some(g) = &mut self.game {
                g.forget_smooth();
            }
            let old = std::mem::take(&mut self.object_models);
            let keep: Vec<String> = old.keys().cloned().collect();
            for n in keep {
                let _ = self.object_model(&n);
            }
            if let Some(g) = &mut self.gfx {
                let live: std::collections::HashSet<u64> = self.object_models.values().map(|m| m.id).collect();
                for m in old.values() {
                    if !live.contains(&m.id) {
                        g.eng.renderer.objects.remove_model(m.id);
                    }
                }
            }
        }
        // New models get a share of each frame; the rest come next frame.
        self.models_due = Some(std::time::Instant::now() + MODELS_PER_FRAME);
        if let Some(game) = &mut self.game {
            let names = game.model_names();
            let mut found = std::collections::HashMap::new();
            for n in names {
                if let Some(m) = self.object_model(&n) {
                    found.insert(n, (m.id, m.voxel_size, m.height));
                }
            }
            let mut inst = self.game.as_mut().unwrap().objects(|n| found.get(n).copied());
            inst.extend(self.hand_objects());
            let models = self.object_models.iter().map(|(n, m)| (n, m.id, m.voxel_size));
            self.game.as_mut().unwrap().smooth_things(&mut inst, models);
            if self.game.as_ref().is_some_and(|g| g.alone.is_none()) {
                inst.extend(self.particle_objects());
                inst.extend(self.ruin_objects());
            }
            if let Some(g) = &mut self.gfx {
                g.eng.renderer.objects.set_instances(inst);
                let people = std::mem::take(&mut self.game.as_mut().unwrap().people);
                crate::people_draw::show(&mut g.eng.renderer, &people, &mut self.people_meshes);
            }
            return;
        }
        let mut people = Vec::new();
        let mut inst = Vec::new();
        let place = |m: &ObjModel, bottom: DVec3, yaw_deg: f64| voxel_render::ObjectInstance {
            model: m.id,
            position: bottom + DVec3::Y * (m.height * 0.5),
            // Positive angles turn +x towards +z.
            rotation: glam::DQuat::from_rotation_y(-yaw_deg.to_radians()),
            voxel_size: m.voxel_size,
            warp: glam::DMat3::IDENTITY,
            colours: None,
        };
        if !self.st.worlds_ui.previewing {
            // Entities with a rig stand in their idle clip (or a pose the
            // Animation tab shows).
            let t = self.started.elapsed().as_secs_f64();
            let rigged: Vec<(u32, String, DVec3, f64)> = self
                .st
                .entities
                .iter()
                .filter_map(|e| Some((e.id, e.rig.clone()?, DVec3::from_array(e.pos), e.yaw)))
                .collect();
            let mut figures = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for (id, rig, at, yaw) in rigged {
                let handle = &self.handle;
                let Some(rig) = self.rigs.get(&rig, |n| {
                    let n = n.to_string();
                    handle.call(move |s| s.rig_shared(&n)).ok()
                }) else {
                    continue;
                };
                seen.insert(id);
                let (local, _) = self.edit_animators.pose(id, &rig, at, t, None, Default::default());
                figures.push((rig, local, at, yaw));
            }
            if let Some((rig, local, at, yaw)) = self.st.anim.stage_pose(t) {
                figures.push((rig, local, at, yaw));
            }
            self.edit_animators.keep(&seen);
            for (rig, local, at, yaw) in figures {
                if let Some(name) = rig.smooth.clone()
                    && let Ok(source) = self.handle.call(move |s| s.smooth_source(&name))
                {
                    let turn = glam::DQuat::from_rotation_y(-yaw.to_radians());
                    match source.soon(&rig) {
                        Some(Ok(p)) => {
                            people.push(p.posed(&rig, &local, glam::DAffine3::from_rotation_translation(turn, at), []));
                            continue;
                        }
                        // Still being read.
                        None => continue,
                        Some(Err(_)) => {}
                    }
                }
                let mut models = std::collections::HashMap::new();
                for p in &rig.parts {
                    if let Some(m) = self.object_model(&p.model) {
                        models.insert(p.model.clone(), (m.id, m.voxel_size, m.height));
                    }
                }
                inst.extend(figures::figure(&rig, &local, at, yaw, 1.0, |n| models.get(n).copied()));
            }
            let props: Vec<(String, DVec3, f64)> = self
                .st
                .entities
                .iter()
                .filter(|e| e.rig.is_none())
                .filter_map(|e| Some((e.model.clone()?, DVec3::from_array(e.pos), e.yaw)))
                .collect();
            for (name, at, yaw) in props {
                if let Some(m) = self.object_model(&name) {
                    inst.push(place(&m, at, yaw));
                }
            }
            let t = &self.st.tools;
            if let (Some((name, _)), Some(hit), tools::Tool::Stamp) = (&t.stamp.prefab, &t.hover, t.tool) {
                let at = tools::StampState::at(hit, voxel_core::coords::voxel_size(0));
                let (name, rot) = (name.clone(), t.stamp.rotation as f64);
                if let Some(m) = self.object_model(&name) {
                    inst.push(place(&m, at, rot));
                }
            }
        }
        inst.extend(self.particle_objects());
        if let Some(g) = &mut self.gfx {
            crate::people_draw::show(&mut g.eng.renderer, &people, &mut self.people_meshes);
            g.eng.renderer.objects.set_instances(inst);
        }
    }

    /// Buildings coming down in the game: their pieces and dust.
    fn ruin_objects(&mut self) -> Vec<voxel_render::ObjectInstance> {
        let (Some(game), Some(g)) = (&mut self.game, &mut self.gfx) else {
            return Vec::new();
        };
        let (list, t) = game.buildings();
        let r = &mut g.eng.renderer;
        self.ruins.keep(&mut r.objects, |id| list.iter().any(|b| b.0 == id));
        let session = &game.client.core.session;
        let eye = g.eng.camera.pos.to_metres();
        for (id, foot, name, how) in list {
            // Its model may still be on its way.
            if !self.ruins.knows(id)
                && let Ok((_, model, _)) = session.prefab_object(&name)
            {
                self.ruins.add(&r.objects, eye, crate::ruins::Building { id, foot, model, how });
            }
        }
        if self.ruins.is_empty() {
            return Vec::new();
        }
        let queue = &r.ctx.queue;
        self.ruins.show(&mut r.objects, queue, t, |objects, material| {
            let id = session
                .materials()
                .resolve("material", &voxel_api::MaterialRef::Name(material.into()))
                .ok()?;
            crate::ruins::cube(objects, queue, id)
        })
    }

    /// The player's own arm, or what it holds, in front of the camera.
    fn hand_objects(&mut self) -> Vec<voxel_render::ObjectInstance> {
        let (Some(game), Some(ui), Some(g)) = (&self.game, &self.st.play, &self.gfx) else {
            return Vec::new();
        };
        // Nobody holds anything in front of a cutscene's camera, and in
        // third person the figure is seen instead.
        // The player's own body carries what it carries.
        let camera = &ui.first_person.camera;
        if !game.shown || self.st.cutscene_view.is_some() || camera.third_person || camera.own_body().is_some() {
            return Vec::new();
        }
        let now = game.now();
        let hand = ui.hand.clone();
        let cam = &g.eng.camera;
        let (f, r, u) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
        let eye = cam.pos.to_metres();
        let basis = (f.as_dvec3(), r.as_dvec3(), u.as_dvec3());
        let mut models = std::collections::HashMap::new();
        let rig = hand.borrow().rig_name().and_then(|r| game.client.core.session.rig_shared(r).ok());
        let names = hand.borrow().models(rig.as_deref());
        for n in names {
            let Some(m) = self.object_model(&n) else { continue };
            let size = match &self.game {
                Some(g) => g.client.core.session.prefab_object(&n).map(|(_, v, vs)| v.size().as_dvec3() * vs),
                None => continue,
            };
            if let Ok(size) = size {
                models.insert(n, (m.id, m.voxel_size, size));
            }
        }
        let hand = hand.borrow();
        if hand.rig_name().is_some() {
            let Some(posed) = rig.and_then(|r| hand.posed(r, eye, basis, now)) else {
                return Vec::new();
            };
            let find = |n: &str| models.get(n).map(|m| (m.0, m.1, m.2.y));
            return self.game.as_mut().map_or_else(Vec::new, |g| g.hand_rig(&posed, find));
        }
        let (arm, _) = hands::arm_model();
        hand.objects(eye, basis, now, |n| match n {
            None => Some((hands::ARM_MODEL, play::PLAYER_VOXEL, arm.as_dvec3() * play::PLAYER_VOXEL)),
            Some(n) => models.get(n).copied(),
        })
    }

    /// Particles of running effects (a game's, and the Effects tab's
    /// preview) as objects.
    fn particle_objects(&mut self) -> Vec<voxel_render::ObjectInstance> {
        let now = self.started.elapsed().as_secs_f64();
        let Some(g) = &self.gfx else { return Vec::new() };
        let cam = &g.eng.camera;
        let eye = cam.pos.to_metres();
        let (look, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
        if let Some(game) = &mut self.game {
            let game_now = game.now();
            for c in std::mem::take(&mut game.client.core.effects) {
                let pos = DVec3::from_array(c.pos);
                let pace = game.client.core.time_scale_for(game_now, None, pos);
                self.fx.add_paced(&c.name, pos, c.dir, c.material, now, pace);
            }
        }
        // The Effects tab's preview, 6 m in front of the camera.
        let e = &mut self.st.effects;
        let again = e.repeat
            && e.preview
                .as_ref()
                .zip(self.fx.preview_started)
                .is_some_and(|(fx, t0)| now - t0 > fx.length() + 0.4);
        if e.show || again {
            e.show = false;
            self.fx
                .add(effects::PREVIEW, eye + look.as_dvec3() * 6.0, None, Some("dirt".into()), now);
            self.fx.preview_started = Some(now);
        }
        // The AI paths and Splines tabs' markers are editing aids: not
        // part of a game being played.
        let mut dots = Vec::new();
        if self.game.is_none() {
            dots.extend(self.st.paths.dots());
            dots.extend(self.st.splines.dots());
        }
        if self.fx.emitters.list.is_empty() && dots.is_empty() {
            return Vec::new();
        }
        let preview = e.preview.clone();
        let game = self.game.as_ref();
        let handle = &self.handle;
        let cache = &mut self.fx.cache;
        let mut lookup = |n: &str| -> Option<voxel_fx::Effect> {
            if n == effects::PREVIEW {
                return preview.clone();
            }
            cache
                .entry(n.to_string())
                .or_insert_with(|| match game {
                    Some(gm) => gm.client.core.session.effect_get(n).ok(),
                    None => {
                        let n = n.to_string();
                        handle.call(move |s| s.effect_get(&n)).ok()
                    }
                })
                .clone()
        };
        let mut parts = self.fx.emitters.particles(&mut lookup, now, eye);
        parts.extend(dots.into_iter().map(|(pos, size, m)| voxel_fx::Particle {
            pos,
            size,
            rotation: glam::DQuat::IDENTITY,
            material: m.into(),
        }));
        let Some(g) = &mut self.gfx else { return Vec::new() };
        let game = self.game.as_ref();
        let mats = &self.st.materials;
        let uploaded = &mut self.fx_models;
        effects::instances(&parts, |name| {
            let id = match game {
                Some(gm) => gm
                    .client
                    .core
                    .session
                    .materials()
                    .resolve("m", &voxel_api::MaterialRef::Name(name.into()))
                    .ok(),
                None => mats.iter().find(|m| m.name == name).map(|m| m.id),
            }?;
            let model = 0xFE00_0000_0000_0000u64 | id as u64;
            if uploaded.insert(model) {
                let r = &mut g.eng.renderer;
                r.objects.set_model(&r.ctx.queue, model, glam::IVec3::ONE, &[id]).ok()?;
            }
            Some(model)
        })
    }

    /// Load the open world's light into the viewport and the Lighting tab.
    fn sync_lighting(&mut self) {
        let Ok(l) = self.handle.call(|s| s.lighting()) else { return };
        match l.params() {
            Ok(p) => {
                if let Some(g) = &mut self.gfx
                    && self.game.is_none()
                {
                    g.eng.set_light(&p);
                }
                self.st.look.loaded(l, p);
            }
            Err(e) => self.st.log(true, format!("lighting: {e}")),
        }
    }

    /// Project materials changed (or a project opened): new swatches, and
    /// the renderer's material table, so voxels already on the GPU recolour.
    fn sync_materials(&mut self) {
        if let Ok(list) = self.handle.call(|s| Ok(s.materials().list())) {
            self.st.materials = list;
        }
        if let (Some(g), Ok(p)) = (&mut self.gfx, self.handle.call(|s| Ok(s.palette()))) {
            g.eng.renderer.set_palette(&p);
        }
    }

    /// One frame of play mode: the game client, its world on screen, the
    /// camera at the player's eyes.
    fn update_play(&mut self, dt: f64) {
        let Some(game) = &mut self.game else { return };
        let mut ui = self.st.play.take().unwrap_or_default();
        let test_dt = dt.min(LONGEST_TEST_FRAME);
        self.frame_excess = dt - test_dt;
        if self.st.player.as_ref().is_some_and(|p| p.ready_at.is_some()) {
            self.test_time += test_dt;
        }
        if ui.ready
            && let (Some(r), Some(g)) = (&mut self.replay, &mut self.gfx)
        {
            let cam = &mut g.eng.camera;
            // The game quits when the list ends, once every picture asked
            // for is taken.
            if r.drive(test_dt, game, &mut ui, (&mut cam.yaw, &mut cam.pitch)) && self.shots_taken >= self.test.shots.len() {
                self.quit = true;
            }
        }
        // Watching a cutscene: the character stands still.
        let watching = game.client.core.cutscene_time(game.now()).is_some();
        // Talking: the character stands still too.
        if watching || game.client.core.dialogue.is_some() {
            ui.controls.dir_xz = [0.0, 0.0];
            ui.controls.jump = false;
            ui.controls.run = false;
            ui.controls.dive = false;
        }
        let quits = ui.first_person.quits;
        let lines = game.update(dt, &mut ui);
        // A script closed the game for this player (`game.quit`).
        if ui.first_person.quits > quits && ui.ready {
            match &mut self.st.player {
                Some(pl) => pl.quit = true,
                None => self.st.actions.push(Action::PlayStop),
            }
        }
        // Scripts send players to other games and back, and open the
        // built-in screen for it.
        if ui.ready {
            let f = &ui.first_person;
            if f.travel.count != game.travels {
                game.travels = f.travel.count;
                self.st.actions.push(Action::Together(match f.travel.to.clone() {
                    Some((address, key)) => together::Ask::Join {
                        address,
                        key,
                        name: f.travel.name.clone(),
                    },
                    None => together::Ask::Leave,
                }));
            }
            // The list of games on this network, while the screen shows it.
            let now = self.st.started.elapsed().as_secs_f64();
            let t = &mut self.st.together;
            if t.open && !t.away && !t.setup.no_join && now - t.looked >= 1.0 {
                t.looked = now;
                if let Some(s) = &game.server {
                    t.nearby = s.nearby(t.invite.as_ref().map(|i| i.port)).unwrap_or_default();
                }
            }
            if f.together.count != game.togethers {
                game.togethers = f.together.count;
                let name = together::friends_name(&self.st);
                let t = &mut self.st.together;
                t.setup = f.together.clone();
                t.open = true;
                t.problem = None;
                t.invite = game.server.as_ref().and_then(|s| s.invite());
                if t.name.is_empty() {
                    t.name = name;
                }
            }
        }
        if self.replay.is_some() {
            // Its own chat lines are stage cues, not part of the show.
            ui.messages.clear();
        }
        // The game starts looking the way the spawn point faces, not
        // where the editor camera happened to look.
        if let (Some(yaw), Some(g)) = (game.client.core.spawn_yaw.take(), &mut self.gfx) {
            (g.eng.camera.yaw, g.eng.camera.pitch) = play::start_look(yaw);
        }
        // The time of day and lighting the game's scripts set; a
        // day-night cycle moves on every frame.
        if let (Some(l), Some(g)) = (game.client.core.light_params_at(game.now()), &mut self.gfx) {
            match l {
                Ok(p) => g.eng.set_light(&p),
                Err(e) => log::warn!("game lighting: {e}"),
            }
        }
        // Lights its scripts put in the world.
        if let Some(g) = &mut self.gfx {
            let now = game.now();
            g.eng.set_lamps(play::shown_lamps(&game.client.core, now));
        }
        // The player's game screen, loaded once per name.
        let core = &game.client.core;
        ui.digging = core.digging;
        ui.screen = core.ui.screen.as_ref().and_then(|name| {
            let l = self
                .screen_cache
                .entry(name.clone())
                .or_insert_with(|| core.session.ui_get(name).ok().map(std::sync::Arc::new))
                .clone()?;
            Some((l, core.ui.values.clone()))
        });
        ui.icons.time = core.view_time(game.now()).unwrap_or(0.0);
        if let Some((l, v)) = &ui.screen {
            ui.icons.fetch(l, v, |name| core.session.item_icon(name, screens::Icons::PX).ok());
        }
        // The inventory and quest log: the project's screen "inventory",
        // or the built-in one.
        ui.inventory = if ui.inventory_open {
            self.screen_cache
                .entry(voxel_ui::INVENTORY.to_string())
                .or_insert_with(|| Some(std::sync::Arc::new(core.inventory_layout())))
                .clone()
                .map(|l| (l, core.inventory_values()))
        } else {
            None
        };
        if let Some((l, v)) = &ui.inventory {
            ui.icons.fetch(l, v, |name| core.session.item_icon(name, screens::Icons::PX).ok());
        }
        // A conversation: the project's screen "dialogue", or the engine's.
        ui.talk = core.dialogue_values().and_then(|v| {
            let of = || Some(std::sync::Arc::new(core.session.engine_screen(voxel_ui::DIALOGUE)));
            let l = self.screen_cache.entry("(conversation)".to_string()).or_insert_with(of);
            Some((l.clone()?, v))
        });
        for l in ui.glass.borrow_mut().iter_mut() {
            l.fetch(&core.canvases, |name| core.session.item_icon(name, voxel_ui::glass::ICON).ok());
        }
        let lost = game.client.lost();
        let mut show = None;
        if !game.shown && game.client.core.ready {
            game.shown = true;
            let (tx, rx) = crossbeam_channel::unbounded();
            game.client.core.session.subscribe(tx);
            self.play_events = Some(rx);
            show = game.client.core.session.world_source().ok();
            // This world's own light and materials: the last game played
            // may have been another one (`game.join`).
            let s = &game.client.core.session;
            if let Some(g) = &mut self.gfx {
                g.eng.renderer.set_palette(&s.palette());
                if let Some(p) = s.lighting().ok().and_then(|l| l.params().ok()) {
                    g.eng.set_light(&p);
                }
            }
            self.st.materials = s.materials().list();
        }
        // The view turns with the vehicle one sits in.
        if game.shown && !watching {
            let now = game.now();
            let turn = game.client.core.seat_turn(now);
            if let Some(g) = &mut self.gfx {
                g.eng.camera.yaw += turn.to_radians() as f32;
            }
        }
        // The camera between ticks, easing into the game's changes.
        let drawn = (game.shown && !watching).then(|| {
            let now = game.now();
            game.client.core.drawn_camera(now)
        });
        let eye = drawn.as_ref().map(|d| d.pos);
        // A camera the game points (a strategy view from above): the
        // mouse does not turn it.
        let fixed_look = drawn.as_ref().and_then(|d| d.look);
        let mut view = game.client.core.first_person.camera.clone();
        if let Some(d) = &drawn {
            (view.fov, view.tilt) = (d.fov, d.tilt);
        }
        if let Some(p) = &mut self.st.player
            && game.shown
            && p.ready_at.is_none()
        {
            p.ready_at = Some(self.st.started.elapsed().as_secs_f64());
        }
        self.st.play = Some(ui);
        for (e, t) in lines {
            self.st.log(e, t);
        }
        if let Some((_, source, edits)) = show
            && let Some(g) = &mut self.gfx
        {
            self.play_source = Some(source.clone());
            g.eng.set_source(source.clone(), edits);
            g.sampler = Sampler::new(source, 0);
            let (size, voxels) = play::player_model();
            if let Err(e) = g
                .eng
                .renderer
                .objects
                .set_model(&g.eng.renderer.ctx.queue, play::PLAYER_MODEL, size, &voxels)
            {
                self.st.log(true, format!("player figure: {e}"));
            }
            let (size, voxels) = hands::arm_model();
            let r = &mut g.eng.renderer;
            if let Err(e) = r.objects.set_model(&r.ctx.queue, hands::ARM_MODEL, size, &voxels) {
                self.st.log(true, format!("player arm: {e}"));
            }
        }
        if let Some(rx) = &self.play_events
            && let Some(g) = &mut self.gfx
        {
            for ev in rx.try_iter() {
                if let Event::WorldChanged { min, max, .. } = ev {
                    let pad = DVec3::splat(0.5);
                    g.eng.invalidate(DVec3::from_array(min) - pad, DVec3::from_array(max) + pad);
                    if let Some(src) = &self.play_source {
                        g.sampler = Sampler::new(src.clone(), 0);
                    }
                }
            }
        }
        if let (Some(eye), Some(g)) = (eye, &mut self.gfx) {
            g.eng.camera.pos = WorldPos::from_metres(eye);
            if let Some((yaw, pitch)) = fixed_look {
                g.eng.camera.yaw = (yaw as f32).to_radians();
                g.eng.camera.pitch = (pitch as f32).to_radians().clamp(-1.5607, 1.5607);
            }
            // The game's field of view and tilt; the player's own field of
            // view comes back when the game lets go of it.
            let cam = &mut g.eng.camera;
            match (view.fov, self.own_fov) {
                (Some(f), None) => {
                    self.own_fov = Some(cam.hfov);
                    cam.hfov = (f as f32).to_radians();
                }
                (Some(f), Some(_)) => cam.hfov = (f as f32).to_radians(),
                (None, Some(own)) => {
                    cam.hfov = own;
                    self.own_fov = None;
                }
                (None, None) => {}
            }
            cam.roll = (view.tilt as f32).to_radians();
        }
        if let (Some(game), Some(g)) = (&mut self.game, &mut self.gfx)
            && game.shown
        {
            if let Some(line) = self.sound.start() {
                self.st.log(false, line);
            }
            self.sound.volume = self.st.sound_volume;
            self.sound.muted = self.st.sound_muted;
            let cam = &g.eng.camera;
            let (fwd, _, _) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
            let now = game.now();
            self.sound
                .update(dt, now, game, &mut g.sampler, cam.pos.to_metres(), fwd.as_dvec3());
            if let Some(ui) = &mut self.st.play {
                ui.stats += &format!("\n{}", self.sound.describe());
            }
        }
        if lost && self.st.together.away {
            self.go_home(Some("the connection to the game was lost".into()));
        } else if lost && self.st.player.is_some() {
            eprintln!("cubiq play: the connection to the game was lost");
            self.exit_code = 1;
            self.quit = true;
        } else if lost {
            self.stop_play();
        }
    }

    /// Effects written in Flare in the running game, for the camera of this
    /// frame: call it once the camera and the figures are where they are
    /// drawn.
    fn update_flares(&mut self) {
        let (Some(game), Some(g)) = (&mut self.game, &mut self.gfx) else {
            return;
        };
        let aspect = g.config.width as f32 / g.config.height.max(1) as f32;
        let cam = &g.eng.camera;
        let camera = CameraPose {
            position: cam.pos.to_metres().to_array(),
            yaw_deg: cam.yaw.to_degrees(),
            pitch_deg: cam.pitch.to_degrees(),
            fov_deg: cam.hfov.to_degrees(),
        };
        let frame = game.flare_frame(&camera, aspect, self.st.cutscene_view.is_some());
        g.eng.add_lamps(voxel_api::flare_run::lamps(&frame));
        g.eng.set_flares(&frame, aspect);
        for p in game.flares.take_problems() {
            self.st.log(true, format!("flare: {p}"));
        }
    }

    /// Drive the camera from a cutscene: the Cutscenes tab's preview, or
    /// the one a game has this player watching.
    fn update_cutscene(&mut self) {
        let now = self.st.started.elapsed().as_secs_f64();
        let c = &mut self.st.cutscenes;
        let mut shot = None;
        let mut overlay = None;
        if let Some(game) = &self.game {
            if let Some((name, t)) = game.client.core.cutscene_time(game.now()) {
                let name = name.to_string();
                let cs = self
                    .cutscene_cache
                    .entry(name.clone())
                    .or_insert_with(|| game.client.core.session.cutscene_get(&name).ok())
                    .clone();
                if let Some(cs) = cs {
                    shot = cs.sample(t);
                    overlay = Some(cutscenes::Overlay {
                        bars: cs.bars,
                        captions: cs.captions_at(t).into_iter().map(str::to_string).collect(),
                    });
                }
            }
        } else {
            if c.play {
                c.play = false;
                c.playing = c.parse().map(|cs| (cs, now));
            }
            if let Some(t) = c.show_at.take()
                && let Some(cs) = c.parse()
            {
                shot = cs.sample(t);
            }
            if let Some((cs, t0)) = &c.playing {
                let t = now - t0;
                if t > cs.length() + 0.3 {
                    c.playing = None;
                } else {
                    shot = cs.sample(t);
                    overlay = Some(cutscenes::Overlay {
                        bars: cs.bars,
                        captions: cs.captions_at(t).into_iter().map(str::to_string).collect(),
                    });
                }
            }
        }
        // Back to the camera from before when it ends.
        match (&overlay, self.cutscene_camera) {
            (Some(_), None) => {
                if let Some(g) = &self.gfx {
                    let cam = &g.eng.camera;
                    self.cutscene_camera = Some((cam.pos, cam.yaw, cam.pitch, cam.hfov));
                }
            }
            (None, Some((pos, yaw, pitch, hfov))) => {
                self.cutscene_camera = None;
                if let Some(g) = &mut self.gfx {
                    let cam = &mut g.eng.camera;
                    if self.game.is_none() {
                        cam.pos = pos;
                    }
                    (cam.yaw, cam.pitch, cam.hfov) = (yaw, pitch, hfov);
                }
            }
            _ => {}
        }
        self.st.cutscene_view = overlay;
        if let (Some(s), Some(g)) = (shot, &mut self.gfx) {
            let cam = &mut g.eng.camera;
            cam.pos = WorldPos::from_metres(DVec3::from_array(s.pos));
            cam.yaw = (s.yaw as f32).to_radians();
            cam.pitch = (s.pitch as f32).to_radians();
            cam.hfov = (s.fov as f32).to_radians();
        }
    }

    /// Player mode: capture the mouse while playing, free it while paused
    /// or while the game screen has buttons.
    fn sync_grab(&mut self) {
        let (Some(p), Some(g)) = (&mut self.st.player, &self.gfx) else {
            return;
        };
        let want = self.game.is_some() && !p.paused && !p.pointer;
        if want == p.grabbed {
            return;
        }
        if want {
            let _ = g
                .window
                .set_cursor_grab(winit::window::CursorGrabMode::Locked)
                .or_else(|_| g.window.set_cursor_grab(winit::window::CursorGrabMode::Confined));
        } else {
            let _ = g.window.set_cursor_grab(winit::window::CursorGrabMode::None);
        }
        g.window.set_cursor_visible(!want);
        p.grabbed = want;
    }

    /// Do what the "Play together" screen or a script asked for.
    fn together(&mut self, ask: together::Ask) {
        let now = self.st.started.elapsed().as_secs_f64();
        let root = PathBuf::from(&self.st.project.root);
        let Some(game) = &self.game else { return };
        match ask {
            together::Ask::Host { key } => {
                let Some(s) = &game.server else { return };
                self.st.together.problem = None;
                match s.host(None, Some(key)) {
                    Ok(i) => self.st.together.invite = Some(i),
                    Err(e) => self.st.together.failed(e, now),
                }
            }
            together::Ask::StopHosting => {
                if let Some(s) = &game.server {
                    s.stop_hosting();
                    self.st.together.invite = s.invite();
                }
            }
            together::Ask::Join { address, key, name } => {
                if self.trip.is_some() {
                    return;
                }
                let typed = name.unwrap_or_else(|| self.st.together.name.trim().to_string());
                let name = if typed.is_empty() {
                    together::friends_name(&self.st)
                } else {
                    typed
                };
                if self.st.player.is_some() && self.st.author == crate::player::PLAYER_NAME {
                    together::keep_name(&root, &name);
                }
                self.st.log(false, format!("joining {address} as {name}"));
                self.trips += 1;
                let dir = play::Play::joined_dir(&root, self.trips);
                // The installed game, and the copy of the last visit.
                let others = vec![root.clone(), play::Play::joined_dir(&root, self.trips + 1)];
                match together::Trip::start(address.clone(), key, name, dir, others) {
                    Ok(t) => {
                        self.st.together.progress = t.progress.clone();
                        self.trip = Some(t);
                        self.st.together.joining = true;
                        self.st.together.problem = None;
                    }
                    Err(e) => {
                        if let Some(s) = &game.server {
                            s.join_failed(address, e.clone());
                        }
                        self.st.together.failed(e, now);
                    }
                }
            }
            together::Ask::Leave if self.st.together.away => self.go_home(None),
            together::Ask::Leave => {}
        }
    }

    /// A friend's game was fetched: go there.
    fn arrive(&mut self) {
        let Some(t) = &self.trip else { return };
        let Ok(r) = t.arrived.try_recv() else { return };
        let (address, started) = (t.address.clone(), t.started);
        self.trip = None;
        if self.game.is_none() {
            // Stopped meanwhile (the editor).
            return;
        }
        match r {
            Ok(client) => {
                self.st.log(false, format!("joined {address}"));
                self.close_game();
                self.open_game(play::Play::joined(client, started));
                self.st.together.away = true;
            }
            Err(e) => {
                self.st.log(true, format!("cannot join {address}: {e}"));
                // The game's scripts hear it too (`join_failed`).
                if let Some(s) = self.game.as_ref().and_then(|g| g.server.as_ref()) {
                    s.join_failed(address, e.clone());
                }
                let now = self.st.started.elapsed().as_secs_f64();
                self.st.together.failed(e, now);
            }
        }
    }

    /// From a friend's game back to the player's own.
    fn go_home(&mut self, why: Option<String>) {
        self.close_game();
        let home = self.home.clone().unwrap_or(play::Start::Single);
        self.back_home = Some(why);
        self.start_game(home);
    }

    /// Start a game beside the window, which goes on drawing ("Loading...")
    /// until [`Self::started`] takes it in.
    fn start_game(&mut self, how: play::Start) {
        let root = PathBuf::from(&self.st.project.root);
        let after = self.given_up.take();
        match play::Starting::begin(how, self.handle.clone(), root, self.st.author.clone(), after) {
            Ok(s) => {
                self.starting = Some(s);
                self.st.play = Some(play::PlayUi::default());
            }
            Err(e) => self.not_started(e),
        }
    }

    /// The game being started is there: play it.
    fn started(&mut self) {
        let Some(s) = &self.starting else { return };
        let r = match s.done.try_recv() {
            Ok(r) => r,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => Err("starting it failed".into()),
        };
        let how = s.how.clone();
        self.starting = None;
        let g = match r {
            Ok(g) => g,
            Err(e) => return self.not_started(e),
        };
        if let Some(why) = self.back_home.take() {
            self.open_game(g);
            if let Some(w) = why {
                self.st.log(true, w.clone());
                let now = self.st.started.elapsed().as_secs_f64();
                self.st.together.failed(w, now);
            }
            return;
        }
        self.st.log(false, format!("game started: {}", g.title));
        if let (Some((port, key)), Some(s)) = (self.open_at_start.take(), &g.server) {
            match s.host(port, key) {
                Ok(i) => println!("Friends join with: --join {} --key {}", i.address, i.key),
                Err(e) => {
                    eprintln!("cubiq play: {e}");
                    self.exit_code = 1;
                    self.quit = true;
                }
            }
        }
        self.home = Some(how);
        self.st.together = Default::default();
        self.game = Some(g);
        self.st.play = Some(play::PlayUi::default());
        if let Some(gfx) = &self.gfx {
            let c = &gfx.eng.camera;
            self.editor_camera = Some((c.pos, c.yaw, c.pitch));
        }
    }

    fn not_started(&mut self, e: String) {
        self.st.play = None;
        let back = self.back_home.take().is_some();
        if self.st.player.is_some() {
            eprintln!("cubiq play: the game did not start: {e}");
            self.exit_code = 1;
            self.quit = true;
            return;
        }
        self.st.log(true, e);
        if back {
            self.show_session_world(false);
        }
    }

    /// Swap in another game; its world shows once it is ready.
    fn open_game(&mut self, g: play::Play) {
        self.game = Some(g);
        self.st.play = Some(play::PlayUi::default());
        self.st.together = together::TogetherUi {
            name: std::mem::take(&mut self.st.together.name),
            ..Default::default()
        };
        // Models, effects and sounds of the same name may differ.
        self.objects_stale = true;
        self.fx.cache.clear();
        self.sound.forget_game();
    }

    /// Stop the running game and forget what belonged to it.
    fn close_game(&mut self) -> bool {
        let Some(mut game) = self.game.take() else { return false };
        if let Some(g) = &mut self.gfx {
            self.ruins.keep(&mut g.eng.renderer.objects, |_| false);
        }
        if let Some(g) = &mut self.gfx {
            g.eng.set_lamps([]);
            g.eng.set_flares(&Default::default(), 1.0);
            if let Some(f) = self.own_fov.take() {
                g.eng.camera.hfov = f;
            }
            g.eng.camera.roll = 0.0;
        }
        game.stop();
        self.st.play = None;
        self.play_events = None;
        self.play_source = None;
        self.screen_cache.clear();
        self.cutscene_cache.clear();
        true
    }

    fn stop_play(&mut self) {
        if let Some(s) = self.starting.take() {
            self.given_up = Some(s.thread);
            self.st.play = None;
            if self.back_home.take().is_some() {
                self.show_session_world(false);
            }
            return;
        }
        if !self.close_game() {
            return;
        }
        if std::mem::take(&mut self.st.together).away {
            // The editor's own models again.
            self.objects_stale = true;
            self.fx.cache.clear();
            self.sound.forget_game();
        }
        self.trip = None;
        self.st.log(false, "game stopped");
        self.show_session_world(false);
        self.sync_materials();
        if let (Some((pos, yaw, pitch)), Some(g)) = (self.editor_camera.take(), &mut self.gfx) {
            g.eng.camera.pos = pos;
            g.eng.camera.yaw = yaw;
            g.eng.camera.pitch = pitch;
        }
    }

    fn refresh_entities(&mut self) {
        self.st.entities = self.handle.call(|s| s.entity_list()).unwrap_or_default();
        let ids: Vec<u32> = self.st.entities.iter().map(|e| e.id).collect();
        let t = &mut self.st.entity_tool;
        if t.selected.is_some_and(|id| !ids.contains(&id)) {
            t.selected = None;
        }
        t.props_for = None;
        self.objects_stale = true;
    }

    /// Reload the world's feedback pins. `announce`: log notes and answers
    /// others wrote since the last load (not when the world changed).
    fn refresh_pins(&mut self, announce: bool) {
        let list = self.handle.call(|s| s.pin_list()).unwrap_or_default();
        if announce {
            let news = pins::news(&self.st.pins.list, &list, &self.st.author);
            if !self.st.show_bottom || self.st.bottom_tab != ui::BottomTab::Pins {
                self.st.pins.unseen += news.len();
            }
            for n in news {
                self.st.log(false, n);
            }
        } else {
            self.st.pins.draft = None;
            self.st.pins.unseen = 0;
        }
        self.st.pins.set(list);
    }

    fn refresh_library(&mut self) {
        self.objects_stale = true;
        let lib = &mut self.st.library;
        lib.dirty = false;
        // A game shows no library: thousands of prefabs read for nothing
        // held its window up for half a minute (dev team issue #164).
        if self.st.player.is_some() {
            return;
        }
        lib.loaded_at = Some(std::time::Instant::now());
        if let Ok(p) = self.handle.call(|s| s.prefab_list()) {
            lib.prefabs = p;
        }
        lib.bookmarks = self.handle.call(|s| s.bookmark_list()).unwrap_or_default();
        if let Ok(l) = self.handle.call(|s| s.library_list(&Default::default())) {
            lib.starter = l.items;
        }
        lib.files = library::scan_imports(std::path::Path::new(&self.st.project.root));
    }

    fn pick_prefab(&mut self, p: &voxel_api::prefabs::PrefabInfo) {
        self.st.tools.stamp.prefab = Some((p.name.clone(), p.size_m));
        self.st.tools.tool = tools::Tool::Stamp;
    }

    fn imported(&mut self, r: voxel_api::prefabs::ImportReport) -> String {
        for n in &r.notes {
            self.st.log(false, format!("import: {n}"));
        }
        self.pick_prefab(&r.prefab);
        prefab_line("imported prefab", &r.prefab)
    }

    /// Point the viewport at the session's open world again (after opening
    /// or creating a world, or leaving a preview).
    fn show_session_world(&mut self, to_spawn: bool) {
        let Ok((_, source, edits)) = self.handle.call(|s| s.world_source()) else {
            return;
        };
        self.source = source.clone();
        self.edits = edits.clone();
        self.st.library.dirty = true;
        let previous = self.st.world.name.clone();
        if let Ok(w) = self.handle.call(|s| s.world_info("")) {
            self.st.world = w;
        }
        if let Ok(w) = self.handle.call(|s| s.world_list()) {
            self.st.worlds_ui.worlds = w;
        }
        self.st.worlds_ui.previewing = false;
        self.st.history_dirty = true;
        if previous != self.st.world.name {
            // Points picked in the other world mean nothing here.
            self.st.splines.points.clear();
            self.st.splines.status.clear();
        }
        self.refresh_entities();
        self.refresh_pins(false);
        self.sync_lighting();
        let ws = &mut self.st.workshop;
        let was_workshop = ws.info.is_some();
        ws.info = self.handle.call(|s| s.workshop_info()).ok();
        if ws.info.is_none() {
            ws.return_world = None;
        } else if !was_workshop && previous != self.st.world.name {
            ws.return_world = Some(previous);
        }
        if let Some(g) = &mut self.gfx {
            g.eng.set_source(source.clone(), edits);
            g.sampler = Sampler::new(source, 0);
            if to_spawn {
                g.eng.camera.pos = WorldPos::from_metres(DVec3::from_array(self.st.world.spawn_point) + DVec3::Y * 4.0);
            }
            g.window
                .set_title(&format!("Cubiq editor: {} / {}", self.st.project.name, self.st.world.name));
        }
    }

    /// Show the Worlds workspace's generator settings without saving them.
    fn preview(&mut self) {
        let w = &mut self.st.worlds_ui;
        w.dirty = false;
        let params = match w.parsed() {
            Ok(p) => p,
            Err(e) => {
                w.error = Some(e);
                return;
            }
        };
        let id = w.generator.clone();
        let built = self.handle.call(move |s| s.build_generator(&id, &params));
        let w = &mut self.st.worlds_ui;
        match built {
            Ok((generator, _)) => {
                w.error = None;
                let first = !w.previewing;
                w.previewing = true;
                let edits = Arc::new(voxel_gen::EditList::default());
                let source = generator.source(w.seed, edits.clone());
                if let Some(g) = &mut self.gfx {
                    g.eng.set_source(source.clone(), edits);
                    g.sampler = Sampler::new(source.clone(), 0);
                    if first {
                        let p = source.spawn_point();
                        g.eng.camera.pos = WorldPos::from_metres(p + DVec3::new(0.0, 30.0, 0.0));
                    }
                }
            }
            Err(e) => w.error = Some(e.to_string()),
        }
    }

    fn live_requests(&mut self) -> Vec<(u32, u32, crossbeam_channel::Sender<ApiResult<voxel_api::render::Image>>)> {
        let reqs = std::mem::take(&mut *self.live.requests.lock().unwrap());
        let mut captures = Vec::new();
        for r in reqs {
            match r {
                LiveRequest::Capture { max_w, max_h, reply } => captures.push((max_w, max_h, reply)),
                LiveRequest::SetCamera(p) => {
                    if let Some(g) = &mut self.gfx {
                        let c = &mut g.eng.camera;
                        c.pos = WorldPos::from_metres(DVec3::from_array(p.position));
                        c.yaw = p.yaw_deg.to_radians();
                        c.pitch = p.pitch_deg.to_radians().clamp(-1.55, 1.55);
                        c.hfov = p.fov_deg.to_radians();
                        self.st.log(false, "camera moved by agent");
                    }
                }
            }
        }
        captures
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = self.last_frame.map(|l| (now - l).as_secs_f64()).unwrap_or(1.0 / 60.0);
        self.last_frame = Some(now);
        self.drain_events();
        let captures = self.live_requests();
        let cpu_start = Instant::now();

        let Some(g) = &mut self.gfx else { return };
        // UI pass. The closure gets the engine and the editor state.
        let mut raw = g.egui_state.take_egui_input(&g.window);
        // A replay's mouse: moves and clicks as if a person made them.
        if let (Some(r), Some(rect)) = (&mut self.replay, self.st.view_rect) {
            let screen = self.st.play.as_ref().and_then(|p| p.screen.as_ref());
            let layers = self.st.play.as_ref().map(|p| p.glass.clone());
            let find = |id: &str| layers.as_ref()?.borrow().iter().rev().find_map(|l| l.find(id));
            let (events, at) = r.mouse(rect, screen, &find);
            raw.events.extend(events);
            self.st.replay_pointer = at;
        }
        // The controller: the replay's, or a real one while the window is in
        // front.
        if let Some(p) = &mut self.st.play {
            p.pad_now = match self.replay.as_ref() {
                Some(r) => r.pad(),
                None if raw.focused => self.pads.used().map(|p| (p.device, p.state)),
                None => None,
            };
        }
        let ctx = g.egui_ctx.clone();
        // A game's screens use its own fonts (assets/fonts) while it runs.
        let fonts_for = self.game.as_ref().and_then(|gm| gm.client.core.session.project_root().ok());
        if fonts_for != self.fonts_game {
            self.fonts_game = fonts_for;
            let own = self
                .game
                .as_ref()
                .map(|gm| gm.client.core.session.project_fonts())
                .unwrap_or_default();
            screens::install_fonts(&ctx, own);
        }
        let size = (g.config.width, g.config.height);
        let ppp = ctx.pixels_per_point();
        let full = {
            let eng = &mut g.eng;
            let st = &mut self.st;
            let sampler = &mut g.sampler;
            ctx.run_ui(raw, |ui| ui::draw(ui, eng, st, sampler, size, dt))
        };
        g.egui_state.handle_platform_output(&g.window, full.platform_output);
        g.textures.append(full.textures_delta);
        let prims = ctx.tessellate(full.shapes, full.pixels_per_point);

        self.arrive();
        self.started();
        self.update_play(dt);
        self.sync_grab();
        self.update_cutscene();
        self.update_objects();
        self.update_flares();
        let Some(g) = &mut self.gfx else { return };
        let eng = &mut g.eng;
        eng.update(dt);
        *self.live.camera.lock().unwrap() = Some(CameraPose {
            position: eng.camera.pos.to_metres().to_array(),
            yaw_deg: eng.camera.yaw.to_degrees(),
            pitch_deg: eng.camera.pitch.to_degrees(),
            fov_deg: eng.camera.hfov.to_degrees(),
        });

        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.reconfigure();
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let input = eng.frame_input(self.st.started.elapsed().as_secs_f32(), false);
        eng.renderer.render(&view, size, &input);
        let (device, queue) = (&eng.renderer.ctx.device, &eng.renderer.ctx.queue);
        g.painter.update_textures(device, queue, &g.textures);
        let mut enc = device.create_command_encoder(&Default::default());
        // Glass screens of the game stand between the world and egui.
        if let Some(p) = &self.st.play {
            for (i, l) in p.glass.borrow().iter().enumerate() {
                let Some(stage) = l.stage.as_ref().filter(|_| !l.prims.is_empty()) else {
                    continue;
                };
                if g.glass.len() <= i {
                    g.glass
                        .resize_with(i + 1, || voxel_egui::glass::GlassPainter::new(device, g.config.format));
                }
                g.glass[i].paint(
                    device,
                    queue,
                    &mut enc,
                    &view,
                    &voxel_egui::glass::GlassFrame {
                        prims: &l.prims,
                        letters: &stage.sheet,
                        pictures: &stage.pictures,
                        size: [size.0, size.1],
                        origin: l.origin,
                        area: l.size,
                        world: g.can_capture.then_some(&frame.texture),
                    },
                );
            }
        }
        g.painter.paint(
            device,
            queue,
            &mut enc,
            &view,
            &prims,
            ScreenDesc {
                size_px: [size.0, size.1],
                pixels_per_point: ppp,
            },
        );
        eng.renderer.clock.close(&eng.renderer.ctx, None, enc);
        g.painter.free_textures(&g.textures);
        g.textures.clear();
        if !captures.is_empty() {
            if g.can_capture {
                let img = live::read_rgba(device, queue, &frame.texture);
                for (w, h, reply) in captures {
                    let _ = reply.send(Ok(live::fit(img.clone(), w, h)));
                }
            } else {
                for (_, _, reply) in captures {
                    let _ = reply.send(Err(voxel_api::ApiError::precondition(
                        "this GPU cannot read back the window; use render_view instead",
                    )));
                }
            }
        }
        // Test runs: pictures at the chosen moments, and the recording.
        let ready = self.st.player.as_ref().and_then(|p| p.ready_at);
        if ready.is_some()
            && let Some(at) = self.test.shots.get(self.shots_taken)
            && self.test_time >= *at
        {
            self.shots_taken += 1;
            let path = record::shot_path(self.capture.as_ref().map(|c| c.0.as_path()), self.shots_taken);
            let img = live::read_rgba(device, queue, &frame.texture);
            match crate::headless::save_png(&path, (img.width, img.height), &img.rgba) {
                Ok(()) => println!("saved {}", path.display()),
                Err(e) => {
                    eprintln!("cannot save {}: {e}", path.display());
                    self.exit_code = 1;
                }
            }
            if self.shots_taken == self.test.shots.len() {
                self.quit = true;
            }
        }
        if let Some(rec) = &mut self.recorder
            && ready.is_some()
            && let Some(copies) = rec.due(self.test_time)
        {
            rec.frame(live::read_rgba(device, queue, &frame.texture), copies);
        }
        // The sound goes into sound.wav as it is heard, from the moment
        // the game is ready (the pictures start then too).
        if let Some(rec) = &mut self.recorder
            && let Some((mut s, rate)) = self.sound.drain_recording()
            && ready.is_some()
        {
            let excess = ((self.frame_excess * rate as f64) as usize * 2).min(s.len());
            s.drain(..excess);
            if let Err(e) = rec.sound(&s, rate) {
                eprintln!("--record: {e}");
            }
        }
        if let Some((path, after)) = &self.capture
            && self.test.shots.is_empty()
            && self.st.started.elapsed().as_secs_f64() >= *after
        {
            let img = live::read_rgba(device, queue, &frame.texture);
            match crate::headless::save_png(path, (img.width, img.height), &img.rgba) {
                Ok(()) => println!("saved {}", path.display()),
                Err(e) => {
                    eprintln!("cannot save {}: {e}", path.display());
                    self.exit_code = 1;
                }
            }
            self.quit = true;
        }
        queue.present(frame);
        let cpu_ms = cpu_start.elapsed().as_secs_f64() * 1e3;
        let got = eng.renderer.poll();
        eng.renderer.steer(got);
        self.st.profiler.record(dt * 1e3, cpu_ms, eng);

        self.apply_actions();
    }
}

impl ApplicationHandler for EditorApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_none()
            && let Err(e) = self.init(el)
        {
            eprintln!("startup failed: {e}");
            self.exit_code = 2;
            el.exit();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(g) = &mut self.gfx {
            let _ = g.egui_state.on_window_event(&g.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            // Switching away pauses (once the window ever had focus: some
            // window systems report no focus before the first).
            WindowEvent::Focused(f) => {
                if let Some(p) = &mut self.st.player {
                    p.paused |= !f && p.had_focus && self.replay.is_none();
                    p.had_focus |= f;
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.reconfigure(),
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: winit::event::DeviceId, event: winit::event::DeviceEvent) {
        if let winit::event::DeviceEvent::MouseMotion { delta } = event
            && let Some(g) = &mut self.gfx
            && self.st.tools.looking
        {
            g.eng.camera.look(delta.0 as f32, delta.1 as f32);
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.quit || self.st.player.as_ref().is_some_and(|p| p.quit) {
            let missed = self.test.shots.len().saturating_sub(self.shots_taken);
            if missed > 0 {
                eprintln!(
                    "--shots: {missed} of {} pictures were not taken (the game closed first)",
                    self.test.shots.len()
                );
                self.exit_code = 1;
            }
            if self.replay.as_ref().is_some_and(|r| !r.problems.is_empty()) {
                // Each was printed when it happened.
                self.exit_code = 1;
            }
            if let Some(rec) = self.recorder.take() {
                let sound = self.sound.take_recording();
                match rec.finish(sound) {
                    Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                    Err(e) => {
                        eprintln!("--record: {e}");
                        self.exit_code = 1;
                    }
                }
            }
            el.exit();
            return;
        }
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }
}

fn prefab_line(what: &str, p: &voxel_api::prefabs::PrefabInfo) -> String {
    format!(
        "{what} {}: {:.2} x {:.2} x {:.2} m, {} voxels",
        p.name, p.size_m[0], p.size_m[1], p.size_m[2], p.solid_voxels
    )
}
