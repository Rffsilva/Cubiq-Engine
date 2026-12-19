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
        description = "Close the running test game and open it again, as a player quitting and starting the game: everything the game saves is written first, then the same bots join a new game in the same folder. Players' saved data (game.set_data, items) is kept, and so are the world's changes when the world has save_world on (world_settings); everything else (where things are, timers, script variables) starts over. Use it to test that saving works: build or dig with play_step, play_restart, then check with play_observe, play_expect or play_state. Example: {}."
    )]
    async fn play_restart(&self) -> Result<Json<PlayReopened>, ToolError> {
        let slot = self.play_slot().clone();
        let r: ApiResult<PlayReopened> = tokio::task::spawn_blocking(move || {
            let mut g = slot.lock().unwrap();
            let old = g
                .take()
                .ok_or_else(|| ApiError::precondition("no game is running").with_hint("call play_start first"))?;
            let s = old.reopen()?;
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
