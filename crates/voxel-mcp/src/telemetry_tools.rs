//! Telemetry over MCP: what real players did in the shipped game (and
//! bots, for comparison), as a report with findings and fixes.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::ApiError;
use voxel_net::telemetry::{self, Report};

use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TelemetryArgs {
    /// "players" (real servers, the default), "bots" (play sessions
    /// started with telemetry: true) or "all".
    #[serde(default = "players")]
    pub source: String,
    /// Only the newest this many files (sessions); 0: all.
    #[serde(default)]
    pub last: usize,
    /// Only files of this world.
    #[serde(default)]
    pub world: Option<String>,
}

fn players() -> String {
    "players".into()
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TelemetryOut {
    pub report: Report,
    /// For "all": the same numbers for players and bots side by side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    pub next: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Compare {
    pub players: Report,
    pub bots: Report,
    /// Steps both reach, with median seconds for each: where players are
    /// much slower than bots, the game is harder than its tests think.
    pub steps: Vec<StepCompare>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StepCompare {
    pub step: String,
    pub players_share: f64,
    pub bots_share: f64,
    pub players_median_s: f64,
    pub bots_median_s: f64,
}

#[tool_router(router = telemetry_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "What players really do in the game, from the telemetry its server records (cubiq serve writes telemetry/; anonymous): plays and how long they last, the funnel of game.track milestones and triggers (share reaching each, median time, how many go on), where players quit, die (respawn) and stand idle, a heat map, and findings with fixes. source \"all\" also compares players with bots (play_start telemetry: true) step by step. Example: {\"source\": \"players\", \"last\": 20}.",
        annotations(read_only_hint = true)
    )]
    async fn telemetry_report(&self, Parameters(a): Parameters<TelemetryArgs>) -> Result<Json<TelemetryOut>, ToolError> {
        if !["players", "bots", "all"].contains(&a.source.as_str()) {
            return Err(ToolError(ApiError::invalid("source", "\"players\", \"bots\" or \"all\"")));
        }
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let mut files = telemetry::files(&root);
        if let Some(w) = &a.world {
            files.retain(|f| f.file_name().is_some_and(|n| n.to_string_lossy().contains(&format!("-{w}-"))));
        }
        if a.last > 0 {
            files.truncate(a.last);
        }
        let out = tokio::task::spawn_blocking(move || {
            let report = telemetry::analyse(&files, &a.source);
            let compare = (a.source == "all").then(|| {
                let p = telemetry::analyse(&files, "players");
                let b = telemetry::analyse(&files, "bots");
                let steps = p
                    .funnel
                    .iter()
                    .filter_map(|s| {
                        let o = b.funnel.iter().find(|x| x.step == s.step)?;
                        Some(StepCompare {
                            step: s.step.clone(),
                            players_share: s.share,
                            bots_share: o.share,
                            players_median_s: s.median_first_s,
                            bots_median_s: o.median_first_s,
                        })
                    })
                    .collect();
                Compare {
                    players: p,
                    bots: b,
                    steps,
                }
            });
            let next = if report.files == 0 {
                "no telemetry yet: players' games are recorded by `cubiq serve`; for bots, play_start {\"telemetry\": true}".to_string()
            } else if let Some(f) = report.findings.first() {
                format!("fix first: {} ({})", f.detail, f.fix)
            } else {
                "nothing stands out; add game.track at milestones for a finer funnel".into()
            };
            TelemetryOut { report, compare, next }
        })
        .await
        .map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
        Ok(Json(out))
    }
}
