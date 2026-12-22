//! How many players a game holds: `play_load_test`.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use voxel_api::session::Cancel;
use voxel_api::{ApiError, ApiResult};
use voxel_net::MAX_PLAYERS_CEILING;
use voxel_script::loadtest::{COMFORTABLE, Load, Plan, TICK_MS, measure};

use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct LoadTestArgs {
    /// World to test (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    /// Numbers of players to try, each in a fresh game (1 to 256, at most
    /// 6 of them; default [16, 64, 128]).
    #[serde(default)]
    pub players: Option<Vec<usize>>,
    /// Game seconds measured for each (1 to 60, default 10).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Times a second each player digs a hole (0 to 10, default 0): for
    /// games about mining and building.
    #[serde(default)]
    pub digs_per_s: Option<f64>,
    /// Times a second each player presses the attack button (0 to 10,
    /// default 1).
    #[serde(default)]
    pub presses_per_s: Option<f64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LoadTestResult {
    /// In words: how many players keep up, and what limits it.
    pub summary: String,
    pub world: String,
    /// One row per number of players.
    pub loads: Vec<Load>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn number(field: &str, v: Option<f64>, default: f64, lo: f64, hi: f64) -> ApiResult<f64> {
    let v = v.unwrap_or(default);
    if !(lo..=hi).contains(&v) {
        return Err(ApiError::invalid(field, format!("must be {lo} to {hi}, got {v}")));
    }
    Ok(v)
}

fn summary(loads: &[Load]) -> String {
    let budget = TICK_MS * COMFORTABLE;
    let good = loads.iter().filter(|l| l.keeps_up).max_by_key(|l| l.players);
    let bad = loads.iter().filter(|l| !l.keeps_up).min_by_key(|l| l.players);
    let mut s = match good {
        Some(l) => format!(
            "{} players keep up on this machine: 95% of ticks take at most {:.1} ms (comfortable is {budget:.0} of the {TICK_MS:.1} ms a tick has), and the server sends {:.1} kB/s to each player, {:.1} Mbit/s in all.",
            l.players, l.tick_p95_ms, l.down_kb_per_s_per_player, l.upload_mbit_per_s
        ),
        None => String::new(),
    };
    if let Some(l) = bad {
        if !s.is_empty() {
            s.push(' ');
        }
        s += &format!(
            "{} players are too many here: the slowest 5% of ticks take {:.1} ms or more. See what takes the time with play_start and play_profile (scripts), or have fewer moving entities.",
            l.players, l.tick_p95_ms
        );
    }
    s
}

#[tool_router(router = load_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "How many players does this multiplayer game hold? Fills the real game server (scripts included) with fake players who walk about, press attack and, with digs_per_s, dig, for each number of players in `players`, and reports the server's time per tick (average, p95, slowest) against its 33 ms, kB/s sent to and by each player, the upload the server needs in Mbit/s, script errors, and in words how many players keep up on this machine. Use it before inviting many players and after adding many entities; then set the limit with game.set_limits{players = n} or `cubiq serve --max-players n`. The running test game is left alone. Example: {\"players\": [32, 64, 128], \"digs_per_s\": 0.5}.",
        annotations(read_only_hint = true)
    )]
    async fn play_load_test(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<LoadTestArgs>,
    ) -> Result<Json<LoadTestResult>, ToolError> {
        self.load_test(ct, a).await.map(Json).map_err(ToolError)
    }
}

impl VoxelServer {
    async fn load_test(&self, ct: CancellationToken, a: LoadTestArgs) -> ApiResult<LoadTestResult> {
        let mut counts = a.players.unwrap_or_else(|| vec![16, 64, 128]);
        counts.sort();
        counts.dedup();
        if counts.is_empty() || counts.len() > 6 || counts.iter().any(|n| !(1..=MAX_PLAYERS_CEILING).contains(n)) {
            return Err(ApiError::invalid(
                "players",
                format!("give 1 to 6 numbers of players, each 1 to {MAX_PLAYERS_CEILING}, like [16, 64]"),
            ));
        }
        let plan = Plan {
            seconds: number("seconds", a.seconds, 10.0, 1.0, 60.0)?,
            digs_per_s: number("digs_per_s", a.digs_per_s, 0.0, 0.0, 10.0)?,
            presses_per_s: number("presses_per_s", a.presses_per_s, 1.0, 0.0, 10.0)?,
        };
        let world = a.world;
        let (world, files, root) = self
            .session_call(move |s| {
                let before = s.world_name().ok();
                let other = world.filter(|w| Some(w) != before.as_ref());
                if let Some(w) = &other {
                    s.world_open(w)?;
                }
                let r = s.snapshot_files();
                if other.is_some()
                    && let Some(b) = &before
                {
                    s.world_open(b)?;
                }
                let (world, files) = r?;
                Ok((world, files, s.project_root()?))
            })
            .await?;
        let cancel = Cancel::new(Some(Duration::from_secs(600)));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let r = tokio::task::spawn_blocking(move || {
            let dir = root.join(".voxel").join("load-test");
            let mut loads: Vec<Load> = Vec::new();
            let mut notes = Vec::new();
            for n in counts {
                let scripts = voxel_script::load_dir(&root).map_err(ApiError::internal)?;
                let r = measure(&dir, &root, &world, files.clone(), scripts, n, plan, &|| cancel.is_cancelled());
                cancel.check()?;
                loads.push(r.map_err(ApiError::precondition)?);
                // Far past the limit: more players only take longer.
                if loads.last().is_some_and(|l| l.tick_avg_ms > TICK_MS * 3.0) {
                    notes.push(format!("stopped at {n} players: the server is already far behind"));
                    break;
                }
            }
            if cfg!(debug_assertions) {
                notes.push("this is a debug build of the engine: a release build is several times faster".into());
            }
            Ok(LoadTestResult {
                summary: summary(&loads),
                world,
                loads,
                notes,
            })
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()));
        watcher.abort();
        r?
    }
}
