//! Worlds that games change and keep: the `save_world` setting
//! (world_settings) and closing and reopening a running test game
//! (play_restart) to check what it keeps.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::WorldInfo;
use voxel_api::session::playsave::WorldSettingsArgs;
use voxel_api::{ApiError, ApiResult};

use crate::play::PlayState;
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldSettingsToolArgs {
    #[serde(flatten)]
    pub settings: WorldSettingsArgs,
    /// true: forget the changes earlier games saved for this world (the
    /// games played from the editor, `cubiq serve` and `cubiq play`), so
    /// the next game starts from the world as built.
    #[serde(default)]
    pub clear_saved: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct WorldSettingsResult {
    pub world: WorldInfo,
    /// Game folders whose saved changes of this world were removed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PlayProfileArgs {
    /// Start counting again after this report (to measure one part of a
    /// test).
    #[serde(default)]
    pub reset: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayProfile {
    /// In words: how much of each tick scripts take, and the slowest.
    pub summary: String,
    #[serde(flatten)]
    pub profile: voxel_net::core::Profile,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayEvalArgs {
    /// Luau: an expression ("wave", "#enemies", "game.position(3)") or
    /// statements ("gold = 500"). Left out: the script's variables.
    #[serde(default)]
    pub code: String,
    /// The script whose variables the code sees by name ("main" when left
    /// out, or the entity's own).
    #[serde(default)]
    pub script: Option<String>,
    /// Run beside this entity's script, which is `self` in the code.
    #[serde(default)]
    pub entity: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayEval {
    #[serde(flatten)]
    pub done: voxel_net::core::Eval,
    /// What the code logged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PlayRestartArgs {
    /// Seconds the players were away before coming back: what game.away
    /// gives scripts when they join again. Default 0.
    #[serde(default)]
    pub away: Option<f64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayReopened {
    pub world: String,
    pub tick: u64,
    /// The world keeps its changes between sessions (save_world).
    pub saves_world: bool,
    /// The game's log since it opened again (it says how many saved world
    /// changes were put back).
    pub log: Vec<String>,
    pub state: PlayState,
}

/// Game folders inside a project where games keep their saves.
fn game_dirs(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    vec![
        root.join(".voxel").join("play").join("server"),
        root.join(".voxel").join("serve").join("server"),
    ]
}

#[tool_router(router = worldsave_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Change the open world's settings. save_world: true makes games keep the changes players and scripts make to this world (digging, building, pieces breaking off) when the game closes, and put them back when it opens again; they are saved with the game, not in a player's data, and the world as built is not changed. Use it for games where players change the world (mining, building). clear_saved: true forgets what earlier games saved. Test it with play_restart. Example: {\"save_world\": true}."
    )]
    async fn world_settings(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WorldSettingsToolArgs>,
    ) -> Result<Json<WorldSettingsResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let world = s.world_settings(&a.settings)?;
            let mut cleared = Vec::new();
            if a.clear_saved {
                let root = s.project_root()?;
                for d in game_dirs(&root) {
                    if voxel_net::worldsave::clear(&d, Some(&world.name)).map_err(ApiError::internal)? {
                        cleared.push(d.strip_prefix(&root).unwrap_or(&d).display().to_string().replace('\\', "/"));
                    }
                }
            }
            Ok(WorldSettingsResult { world, cleared })
        })
        .await
    }

    #[tool(
        description = "Script profiler for the running test game (play_start): where script time went since the game started (or the last reset), per script and per kind of call ('tick', tick() of a behaviour, 'join', timers...): calls, total, average and slowest call in ms and share of all script time, plus ticks run, script time per tick against the 50 ms budget and the slowest tick. Use it when a game runs slowly or a script overran. Example: {} or {\"reset\": true}."
    )]
    async fn play_profile(&self, Parameters(a): Parameters<PlayProfileArgs>) -> Result<Json<PlayProfile>, ToolError> {
        let slot = self.play_slot().clone();
        let r: ApiResult<PlayProfile> = tokio::task::spawn_blocking(move || {
            let mut g = slot.lock().unwrap();
            let p = g
                .as_mut()
                .ok_or_else(|| ApiError::precondition("no game is running").with_hint("call play_start, then play_step"))?;
            let profile = p.profile(a.reset);
            let per_tick = profile.total_ms / profile.ticks.max(1) as f64;
            let budget = voxel_script::TICK_BUDGET_MS as f64;
            let mut summary = format!(
                "{} ticks: scripts took {:.2} ms a tick on average ({:.0}% of the {budget} ms budget), the slowest tick {:.1} ms",
                profile.ticks,
                per_tick,
                per_tick / budget * 100.0,
                profile.worst_tick_ms
            );
            if let Some(l) = profile.lines.first() {
                summary += &format!(
                    "; most time: {} in {} ({:.0}%, {} calls, slowest {:.2} ms)",
                    l.what,
                    l.script,
                    l.share * 100.0,
                    l.calls,
                    l.max_ms
                );
            }
            Ok(PlayProfile { summary, profile })
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))
        .and_then(|r| r);
        r.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "Look into the scripts of the running test game (play_start) and change them there: runs Luau beside a script, which sees that script's own local variables and functions by name, and gives back what the code returns, tables written out. No code lists the variables and what they hold. Use it to find out why a game does what it does, instead of adding game.log lines, and to set up a moment to test (gold = 500; start_wave(9)). A new name is kept for later calls (plan = {...}, or a helper function). A local that never changes is built into the script's code and cannot be set. Nothing is saved to the script files. Examples: {} or {\"code\": \"wave, #enemies, towers[1]\"} or {\"code\": \"gold = 500\"} or {\"entity\": 12, \"code\": \"self.health\"} or {\"script\": \"shop\", \"code\": \"prices.sword\"}."
    )]
    async fn play_eval(&self, Parameters(a): Parameters<PlayEvalArgs>) -> Result<Json<PlayEval>, ToolError> {
        let slot = self.play_slot().clone();
        let r: ApiResult<PlayEval> = tokio::task::spawn_blocking(move || {
            let mut g = slot.lock().unwrap();
            let s = g
                .as_mut()
                .ok_or_else(|| ApiError::precondition("no game is running").with_hint("call play_start first"))?;
            let (done, log) = s.eval(&voxel_net::core::EvalAsk {
                code: a.code,
                script: a.script,
                entity: a.entity,
            })?;
            Ok(PlayEval { done, log })
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))
        .and_then(|r| r);
        r.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "Close the running test game and open it again, as a player quitting and starting the game: everything the game saves is written first, then the same bots join a new game in the same folder. Players' saved data (game.set_data, items) is kept, and so are the world's changes when the world has save_world on (world_settings); everything else (where things are, timers, script variables) starts over. Use it to test that saving works: build or dig with play_step, play_restart, then check with play_observe, play_expect or play_state. `away`: seconds the players were away before coming back (game.away in scripts; default 0), to test a game's \"while you were gone\" rewards. Example: {} or {\"away\": 3600}."
    )]
    async fn play_restart(&self, Parameters(a): Parameters<PlayRestartArgs>) -> Result<Json<PlayReopened>, ToolError> {
        let slot = self.play_slot().clone();
        let r: ApiResult<PlayReopened> = tokio::task::spawn_blocking(move || {
            let mut g = slot.lock().unwrap();
            let old = g
                .take()
                .ok_or_else(|| ApiError::precondition("no game is running").with_hint("call play_start first"))?;
            let s = old.reopen(a.away)?;
            let out = PlayReopened {
                world: s.world.clone(),
                tick: s.tick(),
                saves_world: s.saves_world(),
                log: s.log_tail(50),
                state: s.state(),
            };
            *g = Some(s);
            Ok(out)
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))
        .and_then(|r| r);
        r.map(Json).map_err(ToolError)
    }
}
