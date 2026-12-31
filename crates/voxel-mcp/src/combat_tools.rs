//! Combat over MCP: what a bot's attack would hit in the running game.
//!
//! Attacking itself is a play_step input (`act`, `aim`, `aim_at`), and
//! weapons, enemies and npcs are kit behaviours set up with entity props;
//! this tool answers the question that comes up when an attack misses.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::play::AimReport;
use crate::tools::{ToolError, VoxelServer};

fn default_range() -> f64 {
    50.0
}

fn default_reach() -> f64 {
    2.2
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayAimArgs {
    /// The bot that aims.
    pub bot: String,
    /// A point to aim at, metres (a target's `pos` plus about 1 m of
    /// height), or a place from a thing or the ground: {"entity": "sign",
    /// "offset": [0, 1, 0]}. Give this or `aim`; neither: where the bot looks.
    #[serde(default)]
    pub aim_at: Option<crate::play::Place>,
    /// A direction to aim in, [x, y, z].
    #[serde(default)]
    pub aim: Option<[f64; 3]>,
    /// How far a shot is followed, metres (default 50, up to 300).
    #[serde(default = "default_range")]
    pub range: f64,
    /// Length of a melee swing to check, metres (default 2.2, the reach
    /// of kit/weapon's melee; 0 = skip).
    #[serde(default = "default_reach")]
    pub reach: f64,
}

#[tool_router(router = combat_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "In the running game (play_start), what a bot's attack would hit right now, without attacking: the first entity or voxels on a line from its eyes (what a shot or game.hit_scan meets: a wall in the way shows up here), how far it is, and the entities a melee swing of `reach` metres would touch. Use it before play_step with `act` to see whether the bot is close enough and aiming right, or after an attack that did nothing. Example: {\"bot\": \"ana\", \"aim_at\": [14, 1, 4]}.",
        annotations(read_only_hint = true)
    )]
    async fn play_aim(&self, ct: CancellationToken, Parameters(a): Parameters<PlayAimArgs>) -> Result<Json<AimReport>, ToolError> {
        self.with_play(ct, move |p, _| p.aim(&a.bot, a.aim, a.aim_at, a.range, a.reach))
            .await
            .map(Json)
            .map_err(ToolError)
    }
}
