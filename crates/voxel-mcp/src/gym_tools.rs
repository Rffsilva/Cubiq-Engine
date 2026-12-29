//! The gym over MCP: what the training environment protocol is, and one
//! whole episode from a list of steps (to try a policy or a scripted run
//! and see the reward it earns). See [`crate::gym`].

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, Cancel};

use crate::gym::{Env, Observation, PROTOCOL, RewardSpec};
use crate::play::StepSpec;
use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct GymInfo {
    pub protocol: String,
    /// The reward settings when none are given.
    pub default_reward: RewardSpec,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GymEpisodeArgs {
    /// World to play (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    /// Bot names (default ["p1"]).
    #[serde(default)]
    pub bots: Option<Vec<String>>,
    /// What earns reward (gym_info shows the defaults).
    #[serde(default)]
    pub reward: Option<RewardSpec>,
    /// The steps to take, in order (play_step's form), 1 to 1000. The
    /// episode stops early at the win or at max_ticks.
    pub steps: Vec<StepSpec>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EpisodeStep {
    pub tick: u64,
    pub reward: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GymEpisode {
    pub total_reward: f64,
    pub done: bool,
    pub truncated: bool,
    pub ticks: u64,
    /// Steps taken (fewer than given when the episode ended).
    pub steps_taken: usize,
    pub steps: Vec<EpisodeStep>,
    pub final_obs: Observation,
    /// Game seconds simulated per real second.
    pub speed_x_realtime: f64,
}

#[tool_router(router = gym_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The training-environment protocol: `cubiq gym <project>` runs a project's games as environments (make, reset, step, step_all in parallel) over JSON lines, as fast as the machine runs, with observations (bots, nearest entities) and a reward (win, triggers, score prop, deaths, per tick). For other AIs (reinforcement learning, search) that play the game many times. Also the default reward settings.",
        annotations(read_only_hint = true)
    )]
    async fn gym_info(&self) -> Result<Json<GymInfo>, ToolError> {
        Ok(Json(GymInfo {
            protocol: PROTOCOL.into(),
            default_reward: RewardSpec::default(),
        }))
    }

    #[tool(
        description = "Play one whole episode in a fresh game: the steps you give (play_step's form), scored with a reward (gym_info shows the settings: win, triggers, score prop, deaths, per tick). Returns the reward per step and in total, whether it was won (done) or cut off (truncated), and the last observation. Changes nothing and leaves any running game alone. Example: {\"reward\": {\"win\": {\"hud_contains\": \"you win\"}}, \"steps\": [{\"ticks\": 300, \"inputs\": [{\"bot\": \"p1\", \"toward\": [10, 0, 4], \"run\": true}]}]}.",
        annotations(read_only_hint = true)
    )]
    async fn gym_episode(&self, Parameters(a): Parameters<GymEpisodeArgs>) -> Result<Json<GymEpisode>, ToolError> {
        if a.steps.is_empty() || a.steps.len() > 1000 {
            return Err(ToolError(ApiError::invalid("steps", "1 to 1000 steps")));
        }
        let bots = a.bots.clone().unwrap_or_else(|| vec!["p1".into()]);
        let session = self.start_play(a.world.clone(), bots, None).await.map_err(ToolError)?;
        let start = session.start_info().clone();
        let dir = session.dir().with_extension("gym");
        drop(session);
        let spec = a.reward.clone().unwrap_or_default();
        let r = tokio::task::spawn_blocking(move || {
            let mut env = Env::new(start, dir, spec)?;
            let mut obs = env.reset()?;
            let t0 = std::time::Instant::now();
            let cancel = Cancel::new(Some(std::time::Duration::from_secs(300)));
            let mut out = Vec::new();
            let (mut done, mut truncated, mut total, mut ticks) = (false, false, 0.0, 0);
            for s in &a.steps {
                let t = env.step(s, &cancel)?;
                out.push(EpisodeStep {
                    tick: t.obs.tick,
                    reward: t.reward,
                    why: t.why,
                });
                (done, truncated, total, ticks) = (t.done, t.truncated, t.episode_reward, t.episode_ticks);
                obs = t.obs;
                if done || truncated {
                    break;
                }
            }
            let secs = t0.elapsed().as_secs_f64();
            Ok::<_, ApiError>(GymEpisode {
                total_reward: total,
                done,
                truncated,
                ticks,
                steps_taken: out.len(),
                steps: out,
                final_obs: obs,
                speed_x_realtime: if secs > 0.0 {
                    (ticks as f64 / voxel_sim::TICK_HZ as f64 / secs * 10.0).round() / 10.0
                } else {
                    0.0
                },
            })
        })
        .await
        .map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
        r.map(Json).map_err(ToolError)
    }
}
