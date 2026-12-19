//! Several agents on one game: who is who (`team_join`), the shared task
//! board, region and file claims that keep agents out of each other's
//! work, and short messages between them. The board itself and the claim
//! checks live in voxel-api (team.rs); this file is the MCP face.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::session::team::{self, Board, Claim, ClaimReq, Member, Message, Task, TaskAdd, TaskClaimed, TaskStatus};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// A member counts as active when seen within this long.
const ACTIVE_MS: u64 = 15 * 60_000;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TeamJoinArgs {
    /// Your name on this game for this connection: written on your edits,
    /// tasks, claims and messages ("builder-1", "scripter"). Unique per agent.
    pub name: String,
    /// What you are here for: "lead", "builder", "scripter", "tester"...
    #[serde(default)]
    pub role: String,
    /// What you are doing now, in a few words.
    #[serde(default)]
    pub doing: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TeamJoinOut {
    pub me: Member,
    /// Another active member already used this name (two agents with one
    /// name share undo and claims: pick another).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub board: BoardView,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct TeamBoardArgs {
    /// Include done tasks (default: only the last 5).
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BoardView {
    /// Your name on this connection.
    pub me: String,
    /// The board in a few lines: members, tasks, claims, your messages.
    pub lines: Vec<String>,
    pub members: Vec<MemberView>,
    pub tasks: Vec<Task>,
    pub claims: Vec<Claim>,
    /// Messages to you or to everyone you have not read (now marked read).
    pub unread: Vec<Message>,
    /// What to do next.
    pub next: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberView {
    pub name: String,
    pub role: String,
    pub doing: String,
    pub active: bool,
    pub minutes_since_seen: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TaskAddArgs {
    pub title: String,
    /// What done looks like, in plain words.
    #[serde(default)]
    pub detail: String,
    /// Task ids that must be done first.
    #[serde(default)]
    pub depends_on: Vec<u32>,
    /// World of the box (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    /// Box this task works in (two opposite corners, metres): claiming the
    /// task claims it.
    #[serde(default)]
    pub min: Option<[f64; 3]>,
    #[serde(default)]
    pub max: Option<[f64; 3]>,
    /// Scripts this task changes ("door" or "scripts/door.luau").
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct TaskClaimArgs {
    /// The task; leave out to take the next open task whose dependencies are done.
    #[serde(default)]
    pub id: Option<u32>,
    /// How long the task's area and files stay claimed (default 60, at most 1440).
    #[serde(default)]
    pub minutes: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TaskUpdateArgs {
    pub id: u32,
    /// "open" (give it back), "claimed", "blocked" or "done".
    #[serde(default)]
    pub status: Option<String>,
    /// A note for the others: what you did, what is left, why it is blocked.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RegionClaimArgs {
    /// World of the box (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    /// Two opposite corners of the box, metres.
    #[serde(default)]
    pub min: Option<[f64; 3]>,
    #[serde(default)]
    pub max: Option<[f64; 3]>,
    /// Scripts to claim too ("door" or "scripts/door.luau").
    #[serde(default)]
    pub files: Vec<String>,
    /// What you are doing there, for the others.
    #[serde(default)]
    pub purpose: String,
    /// How long (default 60, at most 1440). Claim again to extend.
    #[serde(default)]
    pub minutes: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RegionReleaseArgs {
    /// The claim's id (the number after "c").
    pub id: u32,
    /// Release another agent's claim (it stopped, or a lead decides).
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TeamPostArgs {
    pub text: String,
    /// One member's name; leave out to tell everyone.
    #[serde(default)]
    pub to: Option<String>,
}

fn status_of(s: &str) -> Result<TaskStatus, ToolError> {
    Ok(match s {
        "open" => TaskStatus::Open,
        "claimed" => TaskStatus::Claimed,
        "blocked" => TaskStatus::Blocked,
        "done" => TaskStatus::Done,
        _ => {
            return Err(ToolError(ApiError::invalid(
                "status",
                "\"open\", \"claimed\", \"blocked\" or \"done\"",
            )));
        }
    })
}

fn view(b: &Board, me: &str, all: bool, now: u64) -> BoardView {
    let mut lines = Vec::new();
    let members: Vec<MemberView> = b
        .members
        .iter()
        .map(|m| MemberView {
            name: m.name.clone(),
            role: m.role.clone(),
            doing: m.doing.clone(),
            active: now.saturating_sub(m.last_seen_ms) < ACTIVE_MS,
            minutes_since_seen: now.saturating_sub(m.last_seen_ms) / 60_000,
        })
        .collect();
    if members.is_empty() {
        lines.push("team: nobody has joined yet".into());
    } else {
        let who: Vec<String> = members
            .iter()
            .map(|m| {
                let mut s = m.name.clone();
                if !m.role.is_empty() {
                    s.push_str(&format!(" ({})", m.role));
                }
                if !m.doing.is_empty() {
                    s.push_str(&format!(": {}", m.doing));
                }
                if !m.active {
                    s.push_str(&format!(" [away {} min]", m.minutes_since_seen));
                }
                s
            })
            .collect();
        lines.push(format!("team: {}", who.join("; ")));
    }
    let done: Vec<&Task> = b.tasks.iter().filter(|t| t.status == TaskStatus::Done).collect();
    let keep_done = if all { done.len() } else { 5 };
    let tasks: Vec<Task> = b
        .tasks
        .iter()
        .filter(|t| t.status != TaskStatus::Done || done.iter().rev().take(keep_done).any(|d| d.id == t.id))
        .cloned()
        .collect();
    for t in &tasks {
        let mut s = format!("#{} {} {}", t.id, t.status.word(), t.title);
        if let Some(o) = &t.owner
            && t.status != TaskStatus::Open
        {
            s.push_str(&format!(" [{o}]"));
        }
        let waiting = b.waiting_on(t);
        if !waiting.is_empty() && t.status != TaskStatus::Done {
            let w: Vec<String> = waiting.iter().map(|d| format!("#{d}")).collect();
            s.push_str(&format!(" (waits for {})", w.join(", ")));
        }
        if let Some(n) = t.notes.last() {
            s.push_str(&format!(" | {}: {}", n.by, short(&n.text, 80)));
        }
        lines.push(s);
    }
    let claims: Vec<Claim> = b.claims.iter().filter(|c| c.live(now)).cloned().collect();
    for c in &claims {
        lines.push(c.describe(now));
    }
    let read_upto = b.members.iter().find(|m| m.name == me).map_or(0, |m| m.read_upto);
    let unread: Vec<Message> = b
        .messages
        .iter()
        .filter(|m| m.id > read_upto && m.from != me && m.to.as_deref().is_none_or(|t| t == me))
        .cloned()
        .collect();
    for m in &unread {
        let to = if m.to.is_some() { " (to you)" } else { "" };
        lines.push(format!("message m{} from {}{to}: {}", m.id, m.from, short(&m.text, 200)));
    }
    let mine = b
        .tasks
        .iter()
        .find(|t| t.status == TaskStatus::Claimed && t.owner.as_deref() == Some(me));
    let next = if !b.members.iter().any(|m| m.name == me) {
        "team_join {\"name\": ..., \"role\": ...} first, so your edits and claims carry your name".to_string()
    } else if let Some(t) = mine {
        format!(
            "carry on with task #{} ({}); task_update {{\"id\": {}, \"status\": \"done\", \"note\": ...}} when it is finished",
            t.id, t.title, t.id
        )
    } else if let Some(t) = b.next_task() {
        format!("task_claim {{}} takes #{} ({})", t.id, t.title)
    } else if b.tasks.is_empty() {
        "no tasks yet: a lead splits the game into tasks with task_add (one area or script each, depends_on for order)".into()
    } else {
        "nothing is free right now: help test (play_start, game_check), or post to a busy member".into()
    };
    BoardView {
        me: me.into(),
        lines,
        members,
        tasks,
        claims,
        unread,
        next,
    }
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(n).collect::<String>())
    }
}

#[tool_router(router = team_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Join the team working on this game, as one of several agents sharing this server (cubiq mcp --http, or the editor's MCP address). Sets your name for this connection: it goes on your edits (per-author undo), tasks, claims and messages. Call it first, with a name no other agent uses, then team_board. Example: {\"name\": \"builder-1\", \"role\": \"builder\", \"doing\": \"the castle\"}."
    )]
    async fn team_join(&self, ct: CancellationToken, Parameters(a): Parameters<TeamJoinArgs>) -> Result<Json<TeamJoinOut>, ToolError> {
        let name = a.name.trim().to_string();
        if name.is_empty() || name.len() > 64 || name.chars().any(|c| c.is_control()) {
            return Err(ToolError(ApiError::invalid("name", "1 to 64 printable characters")));
        }
        let before = self.author_name();
        let n2 = name.clone();
        let (me, warning, board) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                let now = team::now_ms();
                let old = s.team_board()?;
                let warning = old
                    .members
                    .iter()
                    .find(|m| m.name == n2 && now.saturating_sub(m.last_seen_ms) < ACTIVE_MS && before != n2)
                    .map(|m| {
                        format!(
                            "'{}' was active {} min ago; if that is another agent, join with a different name",
                            m.name,
                            now.saturating_sub(m.last_seen_ms) / 60_000
                        )
                    });
                let me = s.team_join(&n2, &a.role, &a.doing)?;
                Ok((me, warning, s.team_board()?))
            })
            .await?
            .0;
        self.set_author(&name);
        let board = view(&board, &name, false, team::now_ms());
        Ok(Json(TeamJoinOut { me, warning, board }))
    }

    #[tool(
        description = "The shared team board: who is on the team and what they are doing, every task (open, claimed, blocked, done) with owner, dependencies and last note, live region and file claims, and messages to you you have not read (marked read by this call). `lines` is the whole board in a few lines; `next` says what to do. Call it when you start, between tasks, and when an edit is refused because of a claim. Example: {}.",
        annotations(read_only_hint = false)
    )]
    async fn team_board(&self, ct: CancellationToken, Parameters(a): Parameters<TeamBoardArgs>) -> Result<Json<BoardView>, ToolError> {
        let me = self.author_name();
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let b = s.team_board()?;
            let v = view(&b, &me, a.all, team::now_ms());
            if let Some(last) = v.unread.iter().map(|m| m.id).max()
                && b.members.iter().any(|m| m.name == me)
            {
                s.team_mark_read(&me, last)?;
            }
            Ok(v)
        })
        .await
    }

    #[tool(
        description = "Add a task to the team board: a title, what done looks like, tasks it waits for (depends_on), and optionally the box of a world it works in and the scripts it changes, which are claimed by whoever takes it. A lead splits the game into tasks that do not overlap, so agents can work at the same time. Example: {\"title\": \"Build the castle\", \"detail\": \"walls, gate, two towers\", \"min\": [0,0,0], \"max\": [40,30,40]} or {\"title\": \"Door script\", \"files\": [\"door\"], \"depends_on\": [1]}."
    )]
    async fn task_add(&self, ct: CancellationToken, Parameters(a): Parameters<TaskAddArgs>) -> Result<Json<Task>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, who| {
            s.task_add(
                who,
                &TaskAdd {
                    title: a.title,
                    detail: a.detail,
                    depends_on: a.depends_on,
                    world: a.world,
                    min: a.min,
                    max: a.max,
                    files: a.files,
                },
            )
        })
        .await
    }

    #[tool(
        description = "Take a task: by id, or with no id the next open task whose dependencies are done. Its box and scripts are claimed for you (default 60 minutes; take it again to extend), so other agents' edits there are refused until you finish. Refused when someone else holds it or an overlapping claim. Example: {} or {\"id\": 3, \"minutes\": 90}."
    )]
    async fn task_claim(&self, ct: CancellationToken, Parameters(a): Parameters<TaskClaimArgs>) -> Result<Json<TaskClaimed>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, who| s.task_claim(who, a.id, a.minutes))
            .await
    }

    #[tool(
        description = "Change a task's status or leave a note for the team: \"done\" when finished (its claims end), \"blocked\" with a note saying why, \"open\" to give it back. Example: {\"id\": 3, \"status\": \"done\", \"note\": \"castle built; gate trigger is named castle_gate\"}."
    )]
    async fn task_update(&self, ct: CancellationToken, Parameters(a): Parameters<TaskUpdateArgs>) -> Result<Json<Task>, ToolError> {
        let status = a.status.as_deref().map(status_of).transpose()?;
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, who| {
            s.task_update(who, a.id, status, a.note.as_deref())
        })
        .await
    }

    #[tool(
        description = "Claim a box of a world (and/or scripts) for yourself for a while, without a task: while it lasts, other agents' edits, entity changes and script writes there are refused with your name and purpose. Refused if it overlaps someone else's live claim. Claims end on their own (default 60 minutes, at most 1440). Example: {\"min\": [0,0,0], \"max\": [20,15,20], \"purpose\": \"village houses\", \"minutes\": 45} or {\"files\": [\"boss\"], \"purpose\": \"boss fight script\"}."
    )]
    async fn region_claim(&self, ct: CancellationToken, Parameters(a): Parameters<RegionClaimArgs>) -> Result<Json<Claim>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, who| {
            s.region_claim(
                who,
                &ClaimReq {
                    world: a.world,
                    min: a.min,
                    max: a.max,
                    files: a.files,
                    purpose: a.purpose,
                    minutes: a.minutes,
                },
            )
        })
        .await
    }

    #[tool(
        description = "End a claim early so others can work there: your own, or with force: true another agent's (it stopped, or you are the lead). Example: {\"id\": 2}."
    )]
    async fn region_release(&self, ct: CancellationToken, Parameters(a): Parameters<RegionReleaseArgs>) -> Result<Json<Claim>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, who| s.region_release(who, a.id, a.force))
            .await
    }

    #[tool(
        description = "Send a short message to the team or to one member (by name): ask for a claimed region, hand over (\"the gate trigger is ready\"), report a bug in someone's part. Others see it in team_board's unread. Example: {\"text\": \"can I put a torch at [12,3,8]?\", \"to\": \"builder-1\"}."
    )]
    async fn team_post(&self, ct: CancellationToken, Parameters(a): Parameters<TeamPostArgs>) -> Result<Json<Message>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, who| s.team_post(who, a.to.as_deref(), &a.text))
            .await
    }
}
