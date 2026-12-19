//! The agent benchmark over MCP: read the tasks, and score the open
//! project against one (see [`crate::agentbench`]).

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, ErrorCode};

use crate::agentbench::{self, Score};
use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct BenchTaskInfo {
    pub id: String,
    pub title: String,
    /// 1 (easy) to 5 (hard).
    pub level: u8,
    /// Minutes a good agent should need.
    pub minutes: u32,
    /// What the person asks for.
    pub brief: String,
    /// The starter template the task's project begins with, if any.
    pub starts_from: Option<String>,
    pub max_points: u32,
    /// What is scored, with points.
    pub checks: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BenchTaskList {
    pub how: String,
    pub tasks: Vec<BenchTaskInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BenchScoreArgs {
    /// The task's id from agent_bench_list.
    pub task: String,
}

const HOW: &str = "The agent benchmark measures how well an AI makes games with Cubiq. Each task is a brief, a starting project and scored checks. \
To attempt one: `cubiq agent-bench setup <task> <folder>` makes the starting project; work in it through the MCP tools \
(set CUBIQ_CALL_LOG=<file> on the server to measure the effort); agent_bench_score {\"task\": ...} or `cubiq agent-bench score <task> <folder>` scores it. \
`cubiq agent-bench replay` runs every task's reference solution (CI does this); scripts/agent-bench.sh runs a live agent on every task.";

fn bad(e: String) -> ToolError {
    ToolError(ApiError::new(ErrorCode::InvalidArgument, e).with_hint("agent_bench_list shows the tasks"))
}

#[tool_router(router = agentbench_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The agent benchmark's tasks: game-making briefs with automatic scores (what is checked and for how many points), easiest first. Use it to see what a good result for a typical request looks like, or to attempt a task and score it with agent_bench_score.",
        annotations(read_only_hint = true)
    )]
    async fn agent_bench_list(&self) -> Result<Json<BenchTaskList>, ToolError> {
        let tasks = agentbench::tasks().map_err(bad)?;
        Ok(Json(BenchTaskList {
            how: HOW.into(),
            tasks: tasks
                .into_iter()
                .map(|t| BenchTaskInfo {
                    max_points: t.max_points(),
                    checks: t.checks.iter().map(|c| format!("{} ({} points)", c.name, c.points)).collect(),
                    starts_from: t.start.template.clone(),
                    id: t.id,
                    title: t.title,
                    level: t.level,
                    minutes: t.minutes,
                    brief: t.brief.trim().to_string(),
                })
                .collect(),
        }))
    }

    #[tool(
        description = "Score the open project against an agent benchmark task: runs the task's checks (bots play the game, entities and settings are counted) and returns points per check with what each found, plus the effort (calls, failed calls, bytes, minutes) when the server keeps a call log (CUBIQ_CALL_LOG). Changes nothing. Example: {\"task\": \"coin-hunt\"}.",
        annotations(read_only_hint = true)
    )]
    async fn agent_bench_score(&self, Parameters(a): Parameters<BenchScoreArgs>) -> Result<Json<Score>, ToolError> {
        let task = agentbench::task(&a.task).map_err(bad)?;
        let dir = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let log = std::env::var_os(crate::calllog::ENV)
            .filter(|v| !v.is_empty())
            .and_then(|p| crate::calllog::read(std::path::Path::new(&p)).ok());
        agentbench::score(&task, &dir, log.as_deref())
            .await
            .map(Json)
            .map_err(|e| ToolError(ApiError::new(ErrorCode::FailedPrecondition, e)))
    }
}
