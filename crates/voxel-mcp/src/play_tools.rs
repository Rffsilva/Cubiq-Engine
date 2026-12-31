//! Play tools: run the game with bot players and check what happens.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::{CameraPose, CameraSpec, DebugView, ViewRequest};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};

use crate::play::intent::{IntentSpec, MemoryView, Outcome};
use crate::play::observe::{Observation, ObserveFormat, ObserveOptions, TurnSpec};
use crate::play::{
    CutsceneLine, EffectLine, EventLine, Expect, ExpectResult, MessageLine, PlaySession, PlayState, PlayTest, SoundLine, StepReport,
    StepSpec, play_test_names, play_test_path,
};
use crate::render_tools::{Marker, draw_markers, draw_overlay, image_result, rel, save, size};
use crate::tools::{ToolError, VoxelServer};

pub(crate) const PLAY_TIMEOUT: Duration = Duration::from_secs(180);

/// The server's play session, if one is running.
pub type PlaySlot = Arc<Mutex<Option<PlaySession>>>;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayStartArgs {
    /// Bot player names, joined in this order (1 to 64). Default ["bot1"].
    #[serde(default = "one_bot")]
    pub bots: Vec<String>,
    /// World to play (default: the open world). Unsaved changes don't
    /// exist: every edit is already saved.
    #[serde(default)]
    pub world: Option<String>,
    /// Record telemetry for this game, as a real server does (source
    /// "bots"), so telemetry_report can compare bots with real players.
    #[serde(default)]
    pub telemetry: bool,
    /// Seconds every bot was away since it last played (`game.away` in
    /// scripts), to test what a game does for a returning player, such as
    /// "you were gone 3 hours: your crops grew". Default: none, every bot
    /// is a new player (game.away is nil). Example: 10800.
    #[serde(default)]
    pub away: Option<f64>,
    /// Games `game.nearby` finds on the network in this test (a test game
    /// has no network), to try a game's own list of games to join.
    /// Example: [{"name": "Ana's farm", "host": "Ana", "players": 2,
    /// "locked": false, "version": 34, "address": "192.168.1.20:7800"}].
    #[serde(default)]
    pub nearby: Vec<voxel_net::lan::Nearby>,
    /// The real time scripts see (`game.now`, `game.date`): UTC seconds
    /// since 1970, or text like "2026-12-27T23:59:00Z". From then it runs
    /// on with the ticks, so the test plays the same every time;
    /// play_step's `clock` moves it on (a day, a week). Default: the
    /// computer's clock.
    #[serde(default)]
    pub now: Option<serde_json::Value>,
}

/// UTC seconds from a number or text like "2026-12-27T23:59:00Z".
pub(crate) fn utc_of(v: &serde_json::Value, field: &str) -> ApiResult<f64> {
    let t = match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => voxel_net::calendar::parse(s),
        _ => None,
    };
    t.filter(|t| t.is_finite() && t.abs() < 1e13)
        .ok_or_else(|| ApiError::invalid(field, "UTC seconds since 1970, or text like \"2026-12-27T23:59:00Z\""))
}

fn one_bot() -> Vec<String> {
    vec!["bot1".into()]
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayStarted {
    pub world: String,
    pub tick: u64,
    pub tick_hz: u32,
    pub state: PlayState,
    pub events: Vec<EventLine>,
    /// What the game's scripts wrote while starting (loading and the first
    /// tick; errors start "ERROR"), the last 50 lines.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayPadArgs {
    /// Whose controls (default: the first bot; a game may give each player
    /// their own).
    #[serde(default)]
    pub bot: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayEventsArgs {
    /// Events and messages from this tick on (default 0: all kept).
    #[serde(default)]
    pub since_tick: u64,
    /// Log lines to return (default 50).
    #[serde(default = "fifty")]
    pub log_lines: usize,
}

fn fifty() -> usize {
    50
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayEvents {
    pub tick: u64,
    pub events: Vec<EventLine>,
    pub messages: Vec<MessageLine>,
    pub sounds: Vec<SoundLine>,
    pub effects: Vec<EffectLine>,
    /// Drawn effects (`game.flare`) that started and stopped.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flares: Vec<crate::play::flares::FlareLine>,
    pub cutscenes: Vec<CutsceneLine>,
    pub log: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExpectArgs {
    pub expect: Vec<Expect>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ExpectReport {
    pub passed: bool,
    pub tick: u64,
    /// Failures first.
    pub results: Vec<ExpectResult>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayViewArgs {
    /// See through this bot's eyes (its own figure is left out unless the game shows it: game.set_camera body).
    #[serde(default)]
    pub bot: Option<String>,
    /// Or look from this camera instead (every figure drawn).
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    #[serde(default = "w640")]
    pub width: u32,
    #[serde(default = "h400")]
    pub height: u32,
    /// Label the other entities (players, triggers, props) over the
    /// picture. Characters, props and debris are drawn as their 3D models
    /// either way.
    #[serde(default = "yes")]
    pub mark_entities: bool,
    /// Through a bot's eyes: draw the game screen it is shown (HUD, menu)
    /// and the conversation it is in over the picture, as in the game window.
    #[serde(default)]
    pub screens: bool,
    /// From a camera: the moment this share of a tick earlier (0 to 1; 0.5
    /// lies half way back to the last tick). The game has 30 ticks a
    /// second: a film with 60 pictures a second takes two at every tick,
    /// `back` 0.5 and then 0. Figures, movement and effects are drawn at
    /// that moment, the voxels as they are now.
    #[serde(default)]
    pub back: f64,
    /// Frames the picture is built up over, 1 to 64 (default 16). For
    /// films 5 to 7 are enough and two to three times as fast; fewer are
    /// noisier where light and edges are still settling.
    #[serde(default)]
    pub frames: Option<u32>,
    /// Send the picture back in the answer too (default true). Films that
    /// only need the saved file set false: faster, and no picture to read.
    #[serde(default = "yes")]
    pub inline: bool,
    /// Save the picture in .voxel/renders (play_film keeps its own).
    #[serde(skip, default = "yes")]
    #[schemars(skip)]
    pub(crate) keep: bool,
}

fn w640() -> u32 {
    640
}
fn h400() -> u32 {
    400
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayView {
    pub path: String,
    pub tick: u64,
    pub camera: CameraPose,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayStopped {
    pub stopped: bool,
    pub tick: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayTestSaveArgs {
    pub name: String,
    pub test: PlayTest,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayTestRunArgs {
    /// Tests to run (default: all in tests/play/).
    #[serde(default)]
    pub names: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayTestOutcome {
    pub name: String,
    pub passed: bool,
    pub tick: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<ExpectResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
    pub real_ms: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayTestReport {
    pub passed: usize,
    pub failed: usize,
    pub tests: Vec<PlayTestOutcome>,
    /// One line per failed expectation or error.
    pub failures: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayTestSaved {
    pub path: String,
    /// The test was run once before saving; its result.
    pub dry_run: PlayTestOutcome,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayTestList {
    pub tests: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ObserveArgs {
    /// The bot that looks.
    pub bot: String,
    #[serde(flatten)]
    pub look: ObserveOptions,
}

/// An observation as a tool's structured answer.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ObserveOut {
    /// The observation as text (formats "text" and "both").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The observation as data (formats "json" and "both").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Observation>,
}

/// An observation as the tool's answer: the text (or the JSON) as the
/// content an agent reads, and [`ObserveOut`] as structured content.
pub(crate) fn observation_result(obs: &Observation, format: ObserveFormat) -> Result<CallToolResult, ToolError> {
    use rmcp::model::ContentBlock;
    let text = matches!(format, ObserveFormat::Text | ObserveFormat::Both).then(|| obs.text());
    let data = matches!(format, ObserveFormat::Json | ObserveFormat::Both).then(|| obs.clone());
    let out = ObserveOut { text, data };
    let json = serde_json::to_value(&out).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    let shown = match &out.text {
        Some(t) => t.clone(),
        None => json["data"].to_string(),
    };
    let mut r = CallToolResult::success(vec![ContentBlock::text(shown)]);
    r.structured_content = Some(json);
    Ok(r)
}

/// What an intent did, then what the bot perceives.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct IntentOut {
    pub outcome: Outcome,
    pub why: String,
    pub seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Observation>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MemoryArgs {
    pub bot: String,
    /// Notes to write: {"plan": "get the key, then the door"}; null deletes
    /// one ({"plan": null}).
    #[serde(default)]
    pub note: std::collections::BTreeMap<String, Option<String>>,
}

/// A marker on each entity of the game (up to 32), except `skip`: the
/// middle of a character or trigger, not its feet.
pub(crate) fn entity_markers(st: &PlayState, skip: Option<u32>) -> Vec<Marker> {
    st.entities
        .iter()
        .filter(|e| Some(e.id) != skip)
        .take(32)
        .map(|e| {
            let label = e
                .bot
                .clone()
                .unwrap_or_else(|| if e.name.is_empty() { e.kind.clone() } else { e.name.clone() });
            let up = e.size.map(|s| s[1] / 2.0).unwrap_or(if e.bot.is_some() { 1.0 } else { 0.3 });
            Marker {
                at: [e.pos[0], e.pos[1] + up, e.pos[2]],
                label,
            }
        })
        .collect()
}

fn no_play() -> ApiError {
    ApiError::new(ErrorCode::FailedPrecondition, "no game is running").with_hint("call play_start first")
}

fn sorted(mut r: Vec<ExpectResult>) -> Vec<ExpectResult> {
    r.sort_by_key(|x| x.passed);
    r
}

impl VoxelServer {
    /// Run `f` on the play session off the async runtime.
    pub(crate) async fn with_play<R: Send + 'static>(
        &self,
        ct: CancellationToken,
        f: impl FnOnce(&mut PlaySession, &Cancel) -> ApiResult<R> + Send + 'static,
    ) -> ApiResult<R> {
        self.with_play_for(ct, PLAY_TIMEOUT, f).await
    }

    /// [`Self::with_play`] with its own time limit.
    pub(crate) async fn with_play_for<R: Send + 'static>(
        &self,
        ct: CancellationToken,
        timeout: Duration,
        f: impl FnOnce(&mut PlaySession, &Cancel) -> ApiResult<R> + Send + 'static,
    ) -> ApiResult<R> {
        let slot = self.play_slot().clone();
        let cancel = Cancel::new(Some(timeout));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let r = tokio::task::spawn_blocking(move || {
            let mut g = slot.lock().unwrap();
            let p = g.as_mut().ok_or_else(no_play)?;
            f(p, &cancel)
        })
        .await;
        watcher.abort();
        r.map_err(|e| ApiError::internal(e.to_string()))?
    }

    /// Start a session from the open project (copy of its files).
    pub(crate) async fn start_play(&self, world: Option<String>, bots: Vec<String>, away: Option<f64>) -> ApiResult<PlaySession> {
        let (world_name, files, base, root) = self
            .session_call(move |s| {
                if let Some(w) = &world
                    && s.world_name().ok().as_deref() != Some(w.as_str())
                {
                    s.world_open(w).map_err(|e| e.with_field("world"))?;
                }
                let (name, files) = s.snapshot_files()?;
                let root = s.project_root()?;
                let base = root.join(".voxel").join("play");
                Ok((name, files, base, root))
            })
            .await?;
        tokio::task::spawn_blocking(move || {
            // A folder per running game, so games started side by side (a
            // check while another game runs, parallel playtests) never
            // share one; kept for the next game, which then writes only
            // the files that changed.
            voxel_net::files::sweep_old_dirs(&base);
            let claimed = voxel_net::files::claim_dir(&base, "game-")
                .map_err(|e| ApiError::new(ErrorCode::Io, format!("could not start the game: {e}")))?;
            PlaySession::start_in(claimed, &world_name, files, &bots, Some(&root), away)
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
    }

    pub(crate) async fn run_play_test(&self, name: String, t: PlayTest, ct: CancellationToken) -> PlayTestOutcome {
        let t0 = std::time::Instant::now();
        let mut out = PlayTestOutcome {
            name,
            passed: false,
            tick: 0,
            results: Vec::new(),
            error: None,
            real_ms: 0.0,
        };
        let r: ApiResult<(u64, Vec<ExpectResult>)> = async {
            t.validate()?;
            let now = t.now.as_ref().map(|v| utc_of(v, "now")).transpose()?;
            let mut session = self.start_play(Some(t.world.clone()), t.bots.clone(), None).await?;
            if let Some(n) = now {
                session.set_clock(n);
            }
            let cancel = Cancel::new(Some(PLAY_TIMEOUT));
            let c2 = cancel.clone();
            let watcher = tokio::spawn(async move {
                ct.cancelled().await;
                c2.cancel();
            });
            let r = tokio::task::spawn_blocking(move || {
                let mut session = session;
                for (i, st) in t.steps.iter().enumerate() {
                    session.step(st, &cancel).map_err(|e| {
                        let f = e.field.clone().map(|f| format!("steps[{i}].{f}")).unwrap_or(format!("steps[{i}]"));
                        e.with_field(f)
                    })?;
                }
                Ok((session.tick(), session.check(&t.expect)?))
            })
            .await;
            watcher.abort();
            r.map_err(|e| ApiError::internal(e.to_string()))?
        }
        .await;
        match r {
            Ok((tick, results)) => {
                out.tick = tick;
                out.passed = results.iter().all(|r| r.passed);
                out.results = sorted(results);
            }
            Err(e) => out.error = Some(e),
        }
        out.real_ms = t0.elapsed().as_secs_f64() * 1000.0;
        out
    }
}

#[tool_router(router = play_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Start the game on the open world (or `world`) with bot players: the real game server and real clients, in memory, frozen at tick 0 until play_step runs it. The project's Luau scripts (scripts/) run as in the real game; what they log while starting (errors included) is in this answer's `log`; later lines appear in play_step and play_events. Use it to playtest a level: walk bots through it, check triggers fire, scripts react and players can reach places. Replaces any running game. Example: {\"bots\": [\"ana\", \"ben\"]}."
    )]
    async fn play_start(&self, Parameters(a): Parameters<PlayStartArgs>) -> Result<Json<PlayStarted>, ToolError> {
        let go = async {
            // Stop the old game first so its folder is free.
            let slot = self.play_slot().clone();
            tokio::task::spawn_blocking(move || slot.lock().unwrap().take())
                .await
                .map_err(|e| ApiError::internal(e.to_string()))?;
            let now = a.now.as_ref().map(|v| utc_of(v, "now")).transpose()?;
            let mut s = self.start_play(a.world, a.bots, a.away).await?;
            if let Some(t) = now {
                s.set_clock(t);
            }
            if !a.nearby.is_empty() {
                s.pretend_nearby(a.nearby);
            }
            if a.telemetry {
                let root = self.session_call(|s| s.project_root()).await?;
                s.record_telemetry(&root)?;
            }
            let started = PlayStarted {
                world: s.world.clone(),
                tick: s.tick(),
                tick_hz: voxel_sim::TICK_HZ,
                state: s.state(),
                events: s.events_since(0),
                log: s.log_tail(50),
            };
            *self.play_slot().lock().unwrap() = Some(s);
            Ok(started)
        };
        go.await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "Run the game for some ticks (30 per second) with bots following inputs: `move` [x, z] direction, or `toward` a point (stops on arrival; a straight line, so it stops at walls: play_turn's `go_to` and play_do walk a path round them), plus yaw, pitch, jump, run, a one-time `action` (dig/build), `act` (press an action button once: \"primary\" attacks or uses, \"secondary\", \"interact\"; aim with `aim_at` a point or `aim` a direction, otherwise the bot aims where it looks), `chat` and `choose` (pick answer 1-9 of the conversation the bot is in; play_state shows it), or `pad` (a game controller in its hands: buttons and sticks; see play_pad). `until` ends the step early (a trigger entered, all bots arrived, a message). `clock` moves the real time scripts see (game.now) on by that many seconds first: 86400 a day, 604800 a week. Returns bot positions, events (trigger enter/leave, joins, actions, projectile hits), messages and log lines. Same inputs, same result. Examples: {\"ticks\": 300, \"inputs\": [{\"bot\": \"ana\", \"toward\": [12, 0, 4], \"run\": true}], \"until\": {\"arrived\": true}}; an attack: {\"ticks\": 15, \"inputs\": [{\"bot\": \"ana\", \"act\": \"primary\", \"aim_at\": [14, 1, 4]}]}."
    )]
    async fn play_step(&self, ct: CancellationToken, Parameters(a): Parameters<StepSpec>) -> Result<Json<StepReport>, ToolError> {
        self.with_play(ct, move |p, c| p.step(&a, c)).await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "What a game controller (gamepad) does in the running game: every control with its buttons, keys and what a hint should call it, the stick settings, and `problems` a player with a controller would meet (a control of the game's own without a button, one button doing two things). Controllers work in every game by default; scripts change them with game.set_pad. To play with one, give a bot `pad` in play_step: {\"bot\": \"ana\", \"pad\": {\"left\": [0, 1], \"hold\": [\"A\"]}} walks forward and jumps, {\"pad\": {\"press\": [\"Down\", \"A\"]}} picks the second button of a menu.",
        annotations(read_only_hint = true)
    )]
    async fn play_pad(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<PlayPadArgs>,
    ) -> Result<Json<crate::play::PadView>, ToolError> {
        self.with_play(ct, move |p, _| p.pad_view(a.bot.as_deref()))
            .await
            .map(Json)
            .map_err(ToolError)
    }

    #[tool(
        description = "The running game now: tick, every bot (server position, velocity, on ground, client prediction, HUD text, game screen and its values, the conversation it is in, and what a player sees on the inventory screen (I key): `items` it holds and `quests`, its quest log with each quest's step, text, have/need and done) and every entity (players, spawns, triggers, props with their props).",
        annotations(read_only_hint = true)
    )]
    async fn play_state(&self, ct: CancellationToken) -> Result<Json<PlayState>, ToolError> {
        self.with_play(ct, |p, _| Ok(p.state())).await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "The running game's event log (trigger enter/leave, joins and leaves), messages bots received, and server/script log lines (errors start with ERROR).",
        annotations(read_only_hint = true)
    )]
    async fn play_events(&self, ct: CancellationToken, Parameters(a): Parameters<PlayEventsArgs>) -> Result<Json<PlayEvents>, ToolError> {
        self.with_play(ct, move |p, _| {
            if a.log_lines > 5000 {
                return Err(ApiError::invalid("log_lines", "at most 5000"));
            }
            Ok(PlayEvents {
                tick: p.tick(),
                events: p.events_since(a.since_tick),
                messages: p.messages_since(a.since_tick),
                sounds: p.sounds_since(a.since_tick),
                effects: p.effects_since(a.since_tick),
                flares: p.flares_since(a.since_tick),
                cutscenes: p.cutscenes_since(a.since_tick),
                log: p.log_tail(a.log_lines),
            })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Check expectations on the running game: an event happened (by a tick; also \"action\" and \"projectile_hit\"), did not happen, a bot is near/far from a point, on the ground, above a height (didn't fall through), its HUD shows text, a message arrived, no script errors, clients in sync, entity counts, a prop a script set, a clip a script is playing, a sound a bot heard, an effect a bot saw. Returns pass/fail with what was found.",
        annotations(read_only_hint = true)
    )]
    async fn play_expect(&self, ct: CancellationToken, Parameters(a): Parameters<ExpectArgs>) -> Result<Json<ExpectReport>, ToolError> {
        self.with_play(ct, move |p, _| {
            if a.expect.is_empty() || a.expect.len() > 100 {
                return Err(ApiError::invalid("expect", "1 to 100 expectations"));
            }
            let results = sorted(p.check(&a.expect)?);
            Ok(ExpectReport {
                passed: results.iter().all(|r| r.passed),
                tick: p.tick(),
                results,
            })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "A picture of the running game through a bot's eyes ({\"bot\": \"ana\"}) or from a camera ({\"camera\": {\"position\": [..], \"look_at\": [..]}}), drawn as a player sees it: voxels as they are now (digging and building show), characters as their posed 3D figures, props and debris as their models, and through a bot's eyes its own first-person arm and held model (game.hold, swinging as in the game window); other entities are also labelled unless mark_entities is false; screens: true draws the game screen the bot is shown (HUD, menu) over it. notes say what was left out (figures that did not fit the renderer's model pool). width and height up to 2048 (1920x1080 for films; the saved file has the full size, the picture in the answer is scaled to fit 1536); frames (1-64, default 16) is how many frames each picture is built over, 5-7 film two to three times as fast; inline: false leaves the picture out of the answer. Use it to see what a player sees: is the goal visible, is the path blocked.",
        annotations(read_only_hint = true),
        output_schema = rmcp::handler::server::tool::schema_for_output::<PlayView>()
    )]
    async fn play_view(&self, ct: CancellationToken, Parameters(a): Parameters<PlayViewArgs>) -> Result<CallToolResult, ToolError> {
        let inline = a.inline;
        let (img, v) = self.play_view_inner(ct, a).await.map_err(ToolError)?;
        if !inline {
            return crate::render_tools::data_result(&v);
        }
        image_result(&img, &v)
    }

    #[tool(
        description = "Find clipping in the running game: parts going into other models, and how near named pairs come. The game runs on for `seconds` (0: only now; bots doing `inputs`, as in play_step) and every `step` seconds (default 0.1) each entity is posed as everyone sees it (its clip, game.reach, game.look_at, game.feet), every part of a rig on its own and things as their prefab. Reports each part that goes into a model of another entity more than `least` metres (default 0.01): which part, into what, from when to when, how deep at its deepest and where. `pairs` [[\"man.hand_r\", \"bowl\"]] also gives their distance at each moment (an entity's name stands for all its parts; negative: in each other by that much). `only` limits the check to these entities (names or #id); `ignore` leaves out models worn or held on purpose (\"man.sword\", \"cape\"). Bodies are their rig's voxel parts, which the smooth skin sits on. Stage the scene with a script first. Example: {\"seconds\": 3, \"pairs\": [[\"man.hand_r\", \"bowl\"]]}.",
        output_schema = rmcp::handler::server::tool::schema_for_output::<ClippingReport>()
    )]
    async fn play_clipping(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ClippingArgs>,
    ) -> Result<Json<ClippingReport>, ToolError> {
        self.play_clipping_inner(ct, a).await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "What a bot perceives, in words: the stream an AI player reads instead of pictures. Gives where the bot is and faces, its health, screen text, conversation, items and quests; what changed since this bot last looked (items got or lost, health, new screen text, quest steps, things that appeared or are gone, zones entered, shots, messages, sounds heard with their direction); the nearest things, each with a letter that stays the same between looks, distance, clock direction from where the bot faces (12 ahead, 3 right), compass (north is -z, east +x), height, whether a wall hides it, whether it is in reach, hp, how it moves and the first step of a path to it; and a small map of the ground in characters (. level floor, + step, ^ ledge to jump, # wall, - lower, v drop, ~ water, x deadly, letters = things). format \"text\" (default, fewest tokens), \"json\" or \"both\". Use it to play a game without graphics; play_turn acts and observes in one call. Example: {\"bot\": \"ana\"}.",
        annotations(read_only_hint = true),
        output_schema = rmcp::handler::server::tool::schema_for_output::<ObserveOut>()
    )]
    async fn play_observe(&self, ct: CancellationToken, Parameters(a): Parameters<ObserveArgs>) -> Result<CallToolResult, ToolError> {
        let format = a.look.format;
        let obs = self
            .with_play(ct, move |p, _| p.observe(&a.bot, &a.look))
            .await
            .map_err(ToolError)?;
        observation_result(&obs, format)
    }

    #[tool(
        description = "One turn of an AI player: its bot acts for `ticks` (default 15 = half a second), then the turn returns what it perceives (as play_observe). `do` is the bot's input as in play_step (move, toward, yaw, jump, run, act, aim_at, chat, choose; `bot` may be left out). `go_to` walks a path around walls to a thing (its letter from the last observation, its name, \"#id\") or a point, jumping where needed; the turn ends on arrival. `act_on` aims `do.act` (default \"primary\") at a thing's middle. `others` steers other bots; `until` ends the turn early. Same inputs, same result. Examples: {\"bot\": \"ana\", \"go_to\": \"B\", \"ticks\": 120, \"do\": {\"run\": true}}; {\"bot\": \"ana\", \"act_on\": \"C\", \"do\": {\"act\": \"interact\"}}; {\"bot\": \"ana\", \"do\": {\"choose\": 1}}.",
        output_schema = rmcp::handler::server::tool::schema_for_output::<ObserveOut>()
    )]
    async fn play_turn(&self, ct: CancellationToken, Parameters(a): Parameters<TurnSpec>) -> Result<CallToolResult, ToolError> {
        let format = a.look.format;
        let (_, obs) = self.with_play(ct, move |p, c| p.turn(&a, c)).await.map_err(ToolError)?;
        observation_result(&obs, format)
    }

    #[tool(
        description = "Play by intent: say what the bot should do and it does it for up to `seconds` (default 20 game seconds), finding paths, getting in reach, aiming and pressing the right key, then answers how it went (outcome done, failed, interrupted or out_of_time, with why) and what the bot perceives now (as play_observe). Intents: {\"do\": \"go_to\", \"target\": \"B\"}, \"pick_up\" (walks into it and presses interact until it is gone or items change), \"talk_to\" (until a conversation opens), \"use\" (interact once: lever, door, chest), \"attack\" (until beaten; ranged: true stays put; act picks the key), \"flee\" {from, distance}, \"follow\" {target, distance}, \"explore\" {toward?: \"NE\"} (walks to ground it has not walked yet), \"wait\" {until}. Targets are letters from the last observation, names, \"#id\" or points. It stops early when the bot is hurt, someone talks to it or a cutscene starts (stop_if_hurt: false to go on). Example: {\"bot\": \"ana\", \"intent\": {\"do\": \"pick_up\", \"target\": \"B\"}}.",
        output_schema = rmcp::handler::server::tool::schema_for_output::<IntentOut>()
    )]
    async fn play_intent(&self, ct: CancellationToken, Parameters(a): Parameters<IntentSpec>) -> Result<CallToolResult, ToolError> {
        use rmcp::model::ContentBlock;
        let format = a.look.format;
        let r = self.with_play(ct, move |p, c| p.intent(&a, c)).await.map_err(ToolError)?;
        let text = matches!(format, ObserveFormat::Text | ObserveFormat::Both).then(|| r.observation.text());
        let data = matches!(format, ObserveFormat::Json | ObserveFormat::Both).then(|| r.observation.clone());
        let out = IntentOut {
            outcome: r.outcome,
            why: r.why,
            seconds: r.seconds,
            text,
            data,
        };
        let json = serde_json::to_value(&out).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
        let shown = match &out.text {
            Some(t) => t.clone(),
            None => json.to_string(),
        };
        let mut res = CallToolResult::success(vec![ContentBlock::text(shown)]);
        res.structured_content = Some(json);
        Ok(res)
    }

    #[tool(
        description = "What a bot's player remembers in this game, and its notes: every thing it has seen with where and how long ago it last saw it (also out of view, and whether it is gone), how much ground it has walked and which directions nearby it has not, its own notes, and how its last intents went. `note` writes notes ({\"plan\": \"key first, then the door\"}; null deletes one); observations show the notes and the nearest remembered things. Example: {\"bot\": \"ana\"} or {\"bot\": \"ana\", \"note\": {\"key\": \"under the bridge\"}}."
    )]
    async fn play_memory(&self, ct: CancellationToken, Parameters(a): Parameters<MemoryArgs>) -> Result<Json<MemoryView>, ToolError> {
        self.with_play(ct, move |p, _| {
            for (k, v) in &a.note {
                p.note(&a.bot, k, v.as_deref())?;
            }
            p.memory(&a.bot)
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(description = "Stop the running game and delete its scratch copy. The project is not changed by playing.")]
    async fn play_stop(&self) -> Result<Json<PlayStopped>, ToolError> {
        let slot = self.play_slot().clone();
        let old = tokio::task::spawn_blocking(move || slot.lock().unwrap().take())
            .await
            .map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
        Ok(Json(PlayStopped {
            stopped: old.is_some(),
            tick: old.map(|p| p.tick()).unwrap_or(0),
        }))
    }

    #[tool(
        description = "Save a play test in tests/play/<name>.json: a world, bots, steps (as play_step takes them) and expectations checked at the end. It is run once first and saved whatever the result; the dry run is returned. Example test: {\"world\": \"level-1\", \"bots\": [\"ana\"], \"steps\": [{\"ticks\": 600, \"inputs\": [{\"bot\": \"ana\", \"toward\": [20, 0, 0]}], \"until\": {\"trigger_enter\": \"goal\"}}], \"expect\": [{\"expect\": \"event\", \"event\": \"trigger_enter\", \"trigger\": \"goal\", \"bot\": \"ana\"}]}."
    )]
    async fn play_test_save(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<PlayTestSaveArgs>,
    ) -> Result<Json<PlayTestSaved>, ToolError> {
        let go = async {
            a.test.validate()?;
            let name = a.name.clone();
            let root = self.session_call(|s| s.project_root()).await?;
            let path = play_test_path(&root, &name)?;
            let dry_run = self.run_play_test(name, a.test.clone(), ct).await;
            if let Some(e) = &dry_run.error
                && e.code == ErrorCode::InvalidArgument
            {
                return Err(e.clone());
            }
            std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
            let json = serde_json::to_vec_pretty(&a.test).map_err(|e| ApiError::internal(e.to_string()))?;
            voxel_project::fsutil::atomic_write(&path, &json)?;
            Ok(PlayTestSaved {
                path: rel(&root, &path),
                dry_run,
            })
        };
        go.await.map(Json).map_err(ToolError)
    }

    #[tool(description = "The project's saved play tests (tests/play/).", annotations(read_only_hint = true))]
    async fn play_test_list(&self) -> Result<Json<PlayTestList>, ToolError> {
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        Ok(Json(PlayTestList {
            tests: play_test_names(&root),
        }))
    }

    #[tool(
        description = "Run saved play tests (all, or the named ones), each in a fresh game, and report pass/fail with one line per failed expectation. Stops any running game. Run after changing a level or its scripts.",
        annotations(read_only_hint = true)
    )]
    async fn play_test_run(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<PlayTestRunArgs>,
    ) -> Result<Json<PlayTestReport>, ToolError> {
        let go = async {
            let root = self.session_call(|s| s.project_root()).await?;
            let names = match a.names {
                Some(n) if n.is_empty() => return Err(ApiError::invalid("names", "give at least one name, or omit it")),
                Some(n) => n,
                None => play_test_names(&root),
            };
            if names.is_empty() {
                return Err(ApiError::new(ErrorCode::NotFound, "this project has no play tests").with_hint("play_test_save makes one"));
            }
            let before = self.session_call(|s| Ok(s.world_name().ok())).await?;
            let slot = self.play_slot().clone();
            tokio::task::spawn_blocking(move || slot.lock().unwrap().take())
                .await
                .map_err(|e| ApiError::internal(e.to_string()))?;
            let mut tests = Vec::new();
            for n in names {
                let path = play_test_path(&root, &n)?;
                let t: ApiResult<PlayTest> = std::fs::read(&path)
                    .map_err(|e| ApiError::new(ErrorCode::NotFound, format!("play test '{n}': {e}")).with_field("names"))
                    .and_then(|b| {
                        serde_json::from_slice(&b).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))
                    });
                tests.push(match t {
                    Ok(t) => self.run_play_test(n, t, ct.clone()).await,
                    Err(e) => PlayTestOutcome {
                        name: n,
                        passed: false,
                        tick: 0,
                        results: Vec::new(),
                        error: Some(e),
                        real_ms: 0.0,
                    },
                });
                if ct.is_cancelled() {
                    break;
                }
            }
            if let Some(w) = before {
                let _ = self
                    .session_call(move |s| {
                        if s.world_name().ok().as_deref() != Some(w.as_str()) {
                            s.world_open(&w)?;
                        }
                        Ok(())
                    })
                    .await;
            }
            let mut failures = Vec::new();
            for t in &tests {
                if let Some(e) = &t.error {
                    failures.push(format!("{}: {}", t.name, e));
                }
                for r in t.results.iter().filter(|r| !r.passed) {
                    failures.push(format!(
                        "{}: {} ({})",
                        t.name,
                        serde_json::to_string(&r.expect).unwrap_or_default(),
                        r.detail
                    ));
                }
            }
            let passed = tests.iter().filter(|t| t.passed).count();
            Ok(PlayTestReport {
                passed,
                failed: tests.len() - passed,
                tests,
                failures,
            })
        };
        go.await.map(Json).map_err(ToolError)
    }
}

impl VoxelServer {
    /// [`VoxelServer::play_view`]: the picture (saved) and what it shows.
    pub(crate) async fn play_view_inner(&self, ct: CancellationToken, a: PlayViewArgs) -> ApiResult<(voxel_api::render::Image, PlayView)> {
        let (w, h) = (size("width", a.width)?, size("height", a.height)?);
        let fixed = match (&a.bot, &a.camera) {
            (_, Some(c)) => Some(c.resolve("camera")?),
            (Some(_), None) => None,
            (None, None) => return Err(ApiError::invalid("bot", "give a bot to look through, or a camera")),
        };
        if a.screens && a.bot.is_none() {
            return Err(ApiError::invalid("screens", "a game screen belongs to a bot: give bot"));
        }
        if !(0.0..=1.0).contains(&a.back) {
            return Err(ApiError::invalid("back", "a share of a tick, 0 to 1"));
        }
        if let Some(f) = a.frames
            && !voxel_api::render::PICTURE_FRAMES_RANGE.contains(&f)
        {
            return Err(ApiError::invalid("frames", "1 to 64 frames a picture (16 by default)"));
        }
        if a.back > 0.0 && a.camera.is_none() {
            return Err(ApiError::invalid(
                "back",
                "pictures between two ticks need a camera of their own: give camera",
            ));
        }
        let back = a.back;
        let bot = a.bot.clone();
        let want_screen = a.screens;
        let (world, camera, markers, tick) = self
            .with_play(ct.clone(), move |p, _| {
                let st = p.state();
                let (camera, me) = match (fixed, &bot) {
                    (Some(c), _) => (c, None),
                    (None, Some(bot)) => {
                        let (eye, yaw, pitch) = p.view(bot)?;
                        let camera = CameraPose {
                            position: eye.to_array(),
                            yaw_deg: yaw as f32,
                            pitch_deg: pitch as f32,
                            fov_deg: p.fov(bot).unwrap_or(75.0) as f32,
                        };
                        (camera, p.bot_entity(bot))
                    }
                    (None, None) => unreachable!("checked above"),
                };
                let markers = entity_markers(&st, me);
                let overlay = p.overlay(me);
                p.seen_from(&camera, (w, h));
                let mut world = p.world_ref(me, back)?;
                // Through a bot's eyes: its own arm and what it holds.
                if fixed.is_none()
                    && let Some(bot) = &bot
                {
                    let eye = glam::DVec3::from_array(camera.position);
                    let (hand, arms) = p.hand_scene(bot, eye, camera.yaw_deg as f64, camera.pitch_deg as f64);
                    std::sync::Arc::make_mut(&mut world.objects).extend(hand);
                    std::sync::Arc::make_mut(&mut world.people).extend(arms);
                }
                let own_eyes = me.is_some() && !p.camera_outside(me);
                p.put_flares(&mut world, &camera, (w, h), me, own_eyes, back);
                let screens = match (&bot, want_screen) {
                    (Some(b), true) => (p.bot_screens(b)?, p.bot_canvases(b)?),
                    _ => Default::default(),
                };
                Ok((world, camera, (markers, overlay, screens), p.tick()))
            })
            .await?;
        let (markers, (overlay, holding), (screens, canvases)) = markers;
        let req = ViewRequest {
            camera,
            width: w,
            height: h,
            view: DebugView::default(),
            frames: a.frames,
        };
        let (mut imgs, root, dir, _) = self.render_world_views(ct, Some(world), vec![req]).await?;
        let mut img = imgs.remove(0);
        let mut notes = self.renderer().map(|r| r.last_notes()).unwrap_or_default();
        draw_overlay(&mut img, &camera, &overlay, holding.as_deref());
        if !overlay.is_empty() {
            notes.push(format!("{} marks drawn (beams, rings, labels, text)", overlay.len()));
        }
        if a.mark_entities {
            draw_markers(&mut img, &camera, &markers, &mut notes);
        }
        if screens.is_empty() && a.screens {
            notes.push("the bot is shown no game screen".into());
        }
        for (name, layout, values) in screens {
            if layout.glass.is_some() {
                self.glass_over(&mut img, &layout, &values, tick as f64 / voxel_sim::TICK_HZ as f64, &canvases)
                    .await?;
                notes.push(format!("screen '{name}' drawn over the picture"));
            } else {
                let placed = layout.place(w as f64, h as f64, &values);
                let want: std::collections::BTreeSet<(String, u32)> = placed
                    .iter()
                    .filter_map(|p| {
                        let px = (p.rect[2].round().min(p.rect[3].round()) * 0.8).round().clamp(16.0, 512.0) as u32;
                        if p.kind == voxel_ui::Kind::Icon {
                            return (!p.text.is_empty()).then(|| (p.text.clone(), px));
                        }
                        p.item.as_ref().filter(|i| !i.icon.is_empty()).map(|i| (i.icon.clone(), px))
                    })
                    .collect();
                let icons: std::collections::BTreeMap<(String, u32), voxel_api::render::Image> = self
                    .session_call(move |s| {
                        Ok(want
                            .into_iter()
                            .filter_map(|k| Some((k.clone(), s.item_icon(&k.0, k.1).ok()?)))
                            .collect())
                    })
                    .await?;
                let mut icon = |n: &str, px: u32| icons.get(&(n.to_string(), px)).cloned();
                let fonts = self.session_call(|s| Ok(s.project_fonts())).await?;
                let mut letters = voxel_ui::letters::Letters::new(fonts);
                crate::screen_tools::draw(&mut img, &placed, &mut icon, &mut letters);
                notes.push(format!("screen '{name}' drawn over the picture ({} elements shown)", placed.len()));
            }
        }
        let path = if a.keep {
            save(&dir, &format!("play-{}", a.bot.as_deref().unwrap_or("camera")), &img)?
        } else {
            dir.clone()
        };
        Ok((
            img,
            PlayView {
                path: rel(&root, &path),
                tick,
                camera,
                notes,
            },
        ))
    }
}

/// Longest stretch `play_clipping` looks at in one call.
const CHECK_MAX_S: f64 = 60.0;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClippingArgs {
    /// Seconds of game to look at from now (0: only now; up to 60).
    #[serde(default)]
    pub seconds: f64,
    /// Seconds between looks (default 0.1; at least one tick).
    #[serde(default)]
    pub step: Option<f64>,
    /// Metres a part must be in to count (default 0.01).
    #[serde(default)]
    pub least: Option<f64>,
    /// Pairs whose distance to give at each moment: [["man.hand_r", "bowl"]].
    #[serde(default)]
    pub pairs: Vec<[String; 2]>,
    /// Only these entities (names or #id), against each other.
    #[serde(default)]
    pub only: Vec<String>,
    /// Models to leave out: "man.sword", "cape", "#12".
    #[serde(default)]
    pub ignore: Vec<String>,
    /// What bots do the whole time, as in play_step.
    #[serde(default)]
    pub inputs: Vec<crate::play::BotInput>,
}

/// One part in one model for a while.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Clipping {
    pub part: String,
    pub into: String,
    /// Seconds from the start of the check.
    pub from_s: f64,
    pub to_s: f64,
    /// Metres at its deepest, and when and where that was.
    pub depth: f64,
    pub deepest_at_s: f64,
    pub at: [f64; 3],
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PairDistance {
    pub a: String,
    pub b: String,
    /// The nearest they came (negative: in each other), and when.
    pub nearest: Option<f64>,
    pub nearest_at_s: Option<f64>,
    /// [seconds, metres] at each look.
    pub distances: Vec<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClippingReport {
    /// Empty when nothing goes into anything.
    pub clipping: Vec<Clipping>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pairs: Vec<PairDistance>,
    pub looks: usize,
    pub from_tick: u64,
    pub to_tick: u64,
    /// Models looked at, at the first look.
    pub models: usize,
}

impl VoxelServer {
    async fn play_clipping_inner(&self, ct: CancellationToken, a: ClippingArgs) -> ApiResult<ClippingReport> {
        use voxel_api::session::clipping::{Shapes, gap, intos, labelled, solids};
        if !(0.0..=CHECK_MAX_S).contains(&a.seconds) {
            return Err(ApiError::invalid("seconds", format!("0 to {CHECK_MAX_S}")));
        }
        let hz = voxel_sim::TICK_HZ as f64;
        let step = a.step.unwrap_or(0.1);
        if !(step >= 1.0 / hz && step <= 10.0) {
            return Err(ApiError::invalid("step", "one tick (0.034) to 10 seconds"));
        }
        let least = a.least.unwrap_or(0.01).max(0.0);
        let start = self.with_play(ct.clone(), |p, _| Ok(p.tick())).await?;
        let looks = (a.seconds / step).floor() as usize + 1;
        let shapes = Arc::new(Mutex::new(Shapes::default()));
        let mut open: Vec<Clipping> = Vec::new();
        let mut done: Vec<Clipping> = Vec::new();
        let mut pairs: Vec<PairDistance> = a
            .pairs
            .iter()
            .map(|[x, y]| PairDistance {
                a: x.clone(),
                b: y.clone(),
                nearest: None,
                nearest_at_s: None,
                distances: Vec::new(),
                missing: None,
            })
            .collect();
        let mut models = 0;
        let mut last_tick = start;
        for k in 0..looks {
            if ct.is_cancelled() {
                return Err(ApiError::new(ErrorCode::Cancelled, "the check was stopped"));
            }
            let goal = start + (k as f64 * step * hz).round() as u64;
            let (inputs, shapes) = (a.inputs.clone(), shapes.clone());
            let (only, ignore, asked) = (a.only.clone(), a.ignore.clone(), a.pairs.clone());
            let (found, gaps, n, tick) = self
                .with_play(ct.clone(), move |p, c| {
                    let ticks = goal.saturating_sub(p.tick());
                    if ticks > 0 {
                        p.step(
                            &StepSpec {
                                ticks,
                                inputs,
                                until: None,
                                clock: None,
                            },
                            c,
                        )?;
                    }
                    let sim = p.sim();
                    let t = sim.tick as f64 / voxel_sim::TICK_HZ as f64;
                    let mut shapes = shapes.lock().expect("shapes");
                    let all = solids(p.session(), sim, t, &mut shapes);
                    let keep = |s: &voxel_api::session::clipping::Solid| {
                        !ignore.iter().any(|l| labelled(s, l)) && (only.is_empty() || only.iter().any(|l| labelled(s, l)))
                    };
                    let found = intos(&all, least, keep);
                    let gaps: Vec<Option<f64>> = asked.iter().map(|[x, y]| gap(&all, x, y)).collect();
                    Ok((found, gaps, all.len(), p.tick()))
                })
                .await?;
            last_tick = tick;
            if k == 0 {
                models = n;
            }
            let now = ((tick - start) as f64 / hz * 1000.0).round() / 1000.0;
            // Stretches go on while the same part stays in the same model.
            let mut still = Vec::new();
            for f in found {
                match open.iter().position(|c| c.part == f.part && c.into == f.into) {
                    Some(i) => {
                        let mut c = open.remove(i);
                        c.to_s = now;
                        if f.depth > c.depth {
                            (c.depth, c.deepest_at_s, c.at) = (f.depth, now, f.at);
                        }
                        still.push(c);
                    }
                    None => still.push(Clipping {
                        part: f.part,
                        into: f.into,
                        from_s: now,
                        to_s: now,
                        depth: f.depth,
                        deepest_at_s: now,
                        at: f.at,
                    }),
                }
            }
            done.append(&mut open);
            open = still;
            for (p, g) in pairs.iter_mut().zip(gaps) {
                match g {
                    Some(d) => {
                        p.distances.push([now, d]);
                        if p.nearest.is_none_or(|n| d < n) {
                            (p.nearest, p.nearest_at_s) = (Some(d), Some(now));
                        }
                    }
                    None => p.missing = Some(format!("at {now} s there was no model named {} or {}", p.a, p.b)),
                }
            }
        }
        done.append(&mut open);
        done.sort_by(|x, y| y.depth.total_cmp(&x.depth).then(x.from_s.total_cmp(&y.from_s)));
        Ok(ClippingReport {
            clipping: done,
            pairs,
            looks,
            from_tick: start,
            to_tick: last_tick,
            models,
        })
    }
}
