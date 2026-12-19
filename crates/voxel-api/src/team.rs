//! Several agents on one game: a shared task board and region claims.
//!
//! The board lives in the project at `team/board.json`, so every agent
//! connected to the same server (and a later session) sees the same
//! tasks, claims, members and messages. A claim reserves a box of one
//! world (and optionally script files) for one agent for a while; while it
//! lasts, edits, entity changes and script writes by anyone else that
//! touch it are refused with a message that names the owner. Claims expire
//! on their own, so a crashed agent never locks a region for good.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Session;
use crate::{ApiError, ApiResult, ErrorCode};

pub const BOARD_FILE: &str = "team/board.json";
pub const MAX_TASKS: usize = 500;
pub const MAX_CLAIMS: usize = 200;
pub const MAX_MESSAGES: usize = 200;
pub const MAX_NOTES: usize = 50;
pub const MAX_TEXT: usize = 2000;
pub const MAX_MINUTES: u32 = 24 * 60;
pub const DEFAULT_MINUTES: u32 = 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct Board {
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub claims: Vec<Claim>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub next_task: u32,
    #[serde(default)]
    pub next_claim: u32,
    #[serde(default)]
    pub next_message: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub name: String,
    /// What this agent is for ("builder", "scripter", "tester", "lead").
    #[serde(default)]
    pub role: String,
    /// What it is doing right now, in a few words.
    #[serde(default)]
    pub doing: String,
    pub joined_ms: u64,
    pub last_seen_ms: u64,
    /// Newest message id this member has read.
    #[serde(default)]
    pub read_upto: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Open,
    Claimed,
    Blocked,
    Done,
}

impl TaskStatus {
    pub fn word(self) -> &'static str {
        match self {
            TaskStatus::Open => "open",
            TaskStatus::Claimed => "claimed",
            TaskStatus::Blocked => "blocked",
            TaskStatus::Done => "done",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Area {
    pub world: String,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Task {
    pub id: u32,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    pub status: TaskStatus,
    #[serde(default)]
    pub owner: Option<String>,
    pub created_by: String,
    /// Tasks that must be done before this one can be claimed.
    #[serde(default)]
    pub depends_on: Vec<u32>,
    /// The part of a world this task works in: claiming the task claims it.
    #[serde(default)]
    pub area: Option<Area>,
    /// Script files this task changes (`scripts/door.luau`): claimed with it.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub notes: Vec<Note>,
    pub updated_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub by: String,
    pub at_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    pub id: u32,
    pub owner: String,
    #[serde(default)]
    pub area: Option<Area>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub purpose: String,
    /// The task this claim was made for, if any: finishing the task ends it.
    #[serde(default)]
    pub task: Option<u32>,
    pub expires_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Message {
    pub id: u32,
    pub from: String,
    /// One member, or everyone when empty.
    #[serde(default)]
    pub to: Option<String>,
    pub text: String,
    pub at_ms: u64,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn check_text(field: &str, s: &str, required: bool) -> ApiResult<()> {
    if required && s.trim().is_empty() {
        return Err(ApiError::invalid(field, "must not be empty"));
    }
    if s.chars().count() > MAX_TEXT {
        return Err(ApiError::invalid(field, format!("at most {MAX_TEXT} characters")));
    }
    Ok(())
}

/// `scripts/door.luau`, `scripts/door` or `door` -> `door` (a script name).
pub fn file_key(f: &str) -> String {
    let f = f.trim().trim_start_matches("./");
    let f = f.strip_prefix("scripts/").unwrap_or(f);
    f.strip_suffix(".luau").unwrap_or(f).to_string()
}

fn overlaps(a: &Area, world: &str, lo: [f64; 3], hi: [f64; 3]) -> bool {
    a.world == world && (0..3).all(|i| a.min[i] < hi[i] && lo[i] < a.max[i])
}

fn area_text(a: &Area) -> String {
    let f = |v: [f64; 3]| format!("[{} {} {}]", v[0].round(), v[1].round(), v[2].round());
    format!("{} {}..{}", a.world, f(a.min), f(a.max))
}

fn minutes_left(c: &Claim, now: u64) -> u64 {
    c.expires_ms.saturating_sub(now).div_ceil(60_000)
}

impl Claim {
    pub fn live(&self, now: u64) -> bool {
        self.expires_ms > now
    }

    pub fn describe(&self, now: u64) -> String {
        let mut s = format!("claim c{} by '{}'", self.id, self.owner);
        if !self.purpose.is_empty() {
            s.push_str(&format!(" (\"{}\")", self.purpose));
        }
        if let Some(a) = &self.area {
            s.push_str(&format!(" on {}", area_text(a)));
        }
        if !self.files.is_empty() {
            s.push_str(&format!(" files {}", self.files.join(", ")));
        }
        s.push_str(&format!(", {} min left", minutes_left(self, now)));
        s
    }
}

impl Board {
    fn prune(&mut self, now: u64) {
        self.claims.retain(|c| c.live(now));
        if self.messages.len() > MAX_MESSAGES {
            let cut = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(..cut);
        }
    }

    fn seen(&mut self, who: &str, now: u64) {
        match self.members.iter_mut().find(|m| m.name == who) {
            Some(m) => m.last_seen_ms = now,
            None => self.members.push(Member {
                name: who.into(),
                role: String::new(),
                doing: String::new(),
                joined_ms: now,
                last_seen_ms: now,
                read_upto: 0,
            }),
        }
    }

    pub fn task(&self, id: u32) -> ApiResult<&Task> {
        self.tasks.iter().find(|t| t.id == id).ok_or_else(|| {
            ApiError::new(ErrorCode::NotFound, format!("there is no task #{id}"))
                .with_field("id")
                .with_hint("team_board lists the tasks")
        })
    }

    fn task_mut(&mut self, id: u32) -> ApiResult<&mut Task> {
        self.task(id)?;
        Ok(self.tasks.iter_mut().find(|t| t.id == id).expect("found above"))
    }

    /// Tasks this one waits for that are not done yet.
    pub fn waiting_on(&self, t: &Task) -> Vec<u32> {
        t.depends_on
            .iter()
            .copied()
            .filter(|d| self.tasks.iter().find(|o| o.id == *d).is_some_and(|o| o.status != TaskStatus::Done))
            .collect()
    }

    /// The first open task whose dependencies are done.
    pub fn next_task(&self) -> Option<&Task> {
        self.tasks
            .iter()
            .find(|t| t.status == TaskStatus::Open && self.waiting_on(t).is_empty())
    }

    /// A live claim by someone other than `who` that the area or files touch.
    pub fn conflict(&self, who: &str, area: Option<&Area>, files: &[String], now: u64) -> Option<&Claim> {
        let keys: Vec<String> = files.iter().map(|f| file_key(f)).collect();
        self.claims.iter().find(|c| {
            c.live(now)
                && c.owner != who
                && (area.is_some_and(|a| c.area.as_ref().is_some_and(|b| overlaps(b, &a.world, a.min, a.max)))
                    || c.files.iter().any(|f| keys.contains(&file_key(f))))
        })
    }

    /// Add `c` (its owner, area, files, purpose and task; `expires_ms`
    /// holds the minutes) with a fresh id, unless it overlaps another's.
    fn add_claim(&mut self, mut c: Claim, now: u64) -> ApiResult<Claim> {
        if let Some(c) = self.conflict(&c.owner, c.area.as_ref(), &c.files, now) {
            return Err(ApiError::new(ErrorCode::Conflict, format!("that overlaps {}", c.describe(now)))
                .with_hint("claim a box beside it, ask the owner with team_post, or wait until it expires"));
        }
        if self.claims.len() >= MAX_CLAIMS {
            return Err(ApiError::new(ErrorCode::LimitExceeded, format!("at most {MAX_CLAIMS} live claims")));
        }
        self.next_claim += 1;
        c.id = self.next_claim;
        c.expires_ms = now + c.expires_ms * 60_000;
        self.claims.push(c.clone());
        Ok(c)
    }
}

// ---------------------------------------------------------------- requests

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct TaskAdd {
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub depends_on: Vec<u32>,
    /// World for `min`/`max` (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    #[serde(default)]
    pub min: Option<[f64; 3]>,
    #[serde(default)]
    pub max: Option<[f64; 3]>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct ClaimReq {
    #[serde(default)]
    pub world: Option<String>,
    #[serde(default)]
    pub min: Option<[f64; 3]>,
    #[serde(default)]
    pub max: Option<[f64; 3]>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub minutes: Option<u32>,
}

/// The result of claiming a task: the task and the claim made for its area
/// or files (none when it has neither).
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TaskClaimed {
    pub task: Task,
    pub claim: Option<Claim>,
}

// ----------------------------------------------------------------- session

impl Session {
    fn board_path(&self) -> ApiResult<PathBuf> {
        Ok(self.project_root()?.join(BOARD_FILE))
    }

    /// The board as it is on disk (empty when there is none yet).
    pub fn team_board(&self) -> ApiResult<Board> {
        let p = self.board_path()?;
        match std::fs::read(&p) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| {
                ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())).with_hint("fix or delete the file; it is rebuilt empty")
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Board::default()),
            Err(e) => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
        }
    }

    fn board_change<R>(&self, who: &str, f: impl FnOnce(&mut Board, u64) -> ApiResult<R>) -> ApiResult<R> {
        super::check_author(who)?;
        self.writable_root()?;
        let now = now_ms();
        let mut b = self.team_board()?;
        b.prune(now);
        b.seen(who, now);
        let r = f(&mut b, now)?;
        let p = self.board_path()?;
        let io = |e: std::io::Error| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()));
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(io)?;
        }
        let text = serde_json::to_vec_pretty(&b).map_err(|e| ApiError::internal(e.to_string()))?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &p)).map_err(io)?;
        Ok(r)
    }

    fn area_of(&self, world: Option<&str>, min: Option<[f64; 3]>, max: Option<[f64; 3]>) -> ApiResult<Option<Area>> {
        match (min, max) {
            (None, None) => Ok(None),
            (Some(a), Some(b)) => {
                if a.iter().chain(b.iter()).any(|v| !v.is_finite()) {
                    return Err(ApiError::invalid("min", "corners must be finite numbers"));
                }
                let lo = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
                let hi = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
                if (0..3).any(|i| hi[i] - lo[i] <= 0.0) {
                    return Err(ApiError::invalid("max", "the box has no volume: give two opposite corners"));
                }
                let world = match world {
                    Some(w) => {
                        if !self.world_list()?.iter().any(|x| x.name == w) {
                            return Err(ApiError::new(ErrorCode::NotFound, format!("there is no world '{w}'")).with_field("world"));
                        }
                        w.to_string()
                    }
                    None => self.world()?.name.clone(),
                };
                Ok(Some(Area { world, min: lo, max: hi }))
            }
            _ => Err(ApiError::invalid("max", "give both min and max, or neither")),
        }
    }

    /// Join (or update) the team as `who`, with a role and what you are doing.
    pub fn team_join(&self, who: &str, role: &str, doing: &str) -> ApiResult<Member> {
        check_text("role", role, false)?;
        check_text("doing", doing, false)?;
        self.board_change(who, |b, _| {
            let m = b.members.iter_mut().find(|m| m.name == who).expect("seen adds it");
            if !role.is_empty() {
                m.role = role.into();
            }
            if !doing.is_empty() {
                m.doing = doing.into();
            }
            Ok(m.clone())
        })
    }

    pub fn task_add(&self, who: &str, req: &TaskAdd) -> ApiResult<Task> {
        check_text("title", &req.title, true)?;
        check_text("detail", &req.detail, false)?;
        let area = self.area_of(req.world.as_deref(), req.min, req.max)?;
        self.board_change(who, |b, now| {
            if b.tasks.len() >= MAX_TASKS {
                return Err(ApiError::new(ErrorCode::LimitExceeded, format!("at most {MAX_TASKS} tasks")));
            }
            for d in &req.depends_on {
                b.task(*d).map_err(|e| e.with_field("depends_on"))?;
            }
            b.next_task += 1;
            let t = Task {
                id: b.next_task,
                title: req.title.trim().into(),
                detail: req.detail.clone(),
                status: TaskStatus::Open,
                owner: None,
                created_by: who.into(),
                depends_on: req.depends_on.clone(),
                area,
                files: req.files.iter().map(|f| file_key(f)).collect(),
                notes: Vec::new(),
                updated_ms: now,
            };
            b.tasks.push(t.clone());
            Ok(t)
        })
    }

    /// Take a task (`id`, or the next open one whose dependencies are done)
    /// and claim its area and files for `minutes`.
    pub fn task_claim(&self, who: &str, id: Option<u32>, minutes: Option<u32>) -> ApiResult<TaskClaimed> {
        let minutes = minutes.unwrap_or(DEFAULT_MINUTES).clamp(1, MAX_MINUTES);
        self.board_change(who, |b, now| {
            let id = match id {
                Some(i) => i,
                None => b.next_task().map(|t| t.id).ok_or_else(|| {
                    ApiError::new(
                        ErrorCode::NotFound,
                        "no open task is ready (all are taken, done, or waiting on others)",
                    )
                    .with_hint("team_board shows what is left; task_add adds work")
                })?,
            };
            let t = b.task(id)?.clone();
            match (&t.owner, t.status) {
                (_, TaskStatus::Done) => return Err(ApiError::precondition(format!("task #{id} is done"))),
                (Some(o), TaskStatus::Claimed) if o != who => {
                    return Err(ApiError::new(ErrorCode::Conflict, format!("task #{id} is taken by '{o}'"))
                        .with_hint("task_claim {} takes the next free task"));
                }
                _ => {}
            }
            let waiting = b.waiting_on(&t);
            if !waiting.is_empty() {
                let w: Vec<String> = waiting.iter().map(|d| format!("#{d}")).collect();
                return Err(ApiError::precondition(format!("task #{id} waits for {} to be done", w.join(", "))));
            }
            // A claim this agent already holds for the task is renewed.
            b.claims.retain(|c| !(c.task == Some(id) && c.owner == who));
            let claim = if t.area.is_some() || !t.files.is_empty() {
                let c = Claim {
                    id: 0,
                    owner: who.into(),
                    area: t.area.clone(),
                    files: t.files.clone(),
                    purpose: format!("task #{id}: {}", t.title),
                    task: Some(id),
                    expires_ms: minutes.into(),
                };
                Some(b.add_claim(c, now)?)
            } else {
                None
            };
            let t = b.task_mut(id)?;
            t.status = TaskStatus::Claimed;
            t.owner = Some(who.into());
            t.updated_ms = now;
            let task = t.clone();
            if let Some(m) = b.members.iter_mut().find(|m| m.name == who) {
                m.doing = format!("task #{id}: {}", task.title);
            }
            Ok(TaskClaimed { task, claim })
        })
    }

    /// Change a task's status or add a note. Done or open (given back) ends
    /// the claims made for it.
    pub fn task_update(&self, who: &str, id: u32, status: Option<TaskStatus>, note: Option<&str>) -> ApiResult<Task> {
        if let Some(n) = note {
            check_text("note", n, true)?;
        }
        if status.is_none() && note.is_none() {
            return Err(ApiError::invalid("status", "give a status, a note, or both"));
        }
        self.board_change(who, |b, now| {
            let t = b.task_mut(id)?;
            if let Some(s) = status {
                t.status = s;
                match s {
                    TaskStatus::Open => t.owner = None,
                    TaskStatus::Claimed => t.owner = Some(who.into()),
                    _ => {}
                }
            }
            if let Some(n) = note {
                if t.notes.len() >= MAX_NOTES {
                    t.notes.remove(0);
                }
                t.notes.push(Note {
                    by: who.into(),
                    at_ms: now,
                    text: n.into(),
                });
            }
            t.updated_ms = now;
            let task = t.clone();
            if matches!(status, Some(TaskStatus::Done | TaskStatus::Open)) {
                b.claims.retain(|c| c.task != Some(id));
                if let Some(m) = b
                    .members
                    .iter_mut()
                    .find(|m| m.name == who && m.doing.starts_with(&format!("task #{id}:")))
                {
                    m.doing.clear();
                }
            }
            Ok(task)
        })
    }

    pub fn region_claim(&self, who: &str, req: &ClaimReq) -> ApiResult<Claim> {
        check_text("purpose", &req.purpose, false)?;
        let area = self.area_of(req.world.as_deref(), req.min, req.max)?;
        if area.is_none() && req.files.is_empty() {
            return Err(ApiError::invalid("min", "claim a box (min and max) or files, or both"));
        }
        let minutes = req.minutes.unwrap_or(DEFAULT_MINUTES).clamp(1, MAX_MINUTES);
        let files = req.files.iter().map(|f| file_key(f)).collect();
        let c = Claim {
            id: 0,
            owner: who.into(),
            area,
            files,
            purpose: req.purpose.clone(),
            task: None,
            expires_ms: minutes.into(),
        };
        self.board_change(who, |b, now| b.add_claim(c, now))
    }

    /// End a claim. Only its owner may, unless `force` (a lead or the person
    /// clearing a claim left by an agent that stopped).
    pub fn region_release(&self, who: &str, id: u32, force: bool) -> ApiResult<Claim> {
        self.board_change(who, |b, now| {
            let i = b
                .claims
                .iter()
                .position(|c| c.id == id)
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("there is no live claim c{id}")).with_field("id"))?;
            if b.claims[i].owner != who && !force {
                return Err(
                    ApiError::new(ErrorCode::Conflict, format!("{} is not yours", b.claims[i].describe(now)))
                        .with_hint("ask its owner with team_post, or pass force: true if that agent has stopped"),
                );
            }
            Ok(b.claims.remove(i))
        })
    }

    pub fn team_post(&self, who: &str, to: Option<&str>, text: &str) -> ApiResult<Message> {
        check_text("text", text, true)?;
        self.board_change(who, |b, now| {
            if let Some(t) = to
                && !b.members.iter().any(|m| m.name == t)
            {
                return Err(ApiError::new(ErrorCode::NotFound, format!("no team member is called '{t}'"))
                    .with_field("to")
                    .with_hint("team_board lists the members; leave `to` out to tell everyone"));
            }
            b.next_message += 1;
            let m = Message {
                id: b.next_message,
                from: who.into(),
                to: to.map(str::to_string),
                text: text.into(),
                at_ms: now,
            };
            b.messages.push(m.clone());
            Ok(m)
        })
    }

    /// Mark messages up to `upto` as read for `who`.
    pub fn team_mark_read(&self, who: &str, upto: u32) -> ApiResult<()> {
        self.board_change(who, |b, _| {
            if let Some(m) = b.members.iter_mut().find(|m| m.name == who) {
                m.read_upto = m.read_upto.max(upto);
            }
            Ok(())
        })
    }

    /// Refuse a change by `who` to `[lo, hi]` of `world` that touches
    /// another agent's live claim. No board, no check.
    pub(crate) fn check_claims_box(&self, who: &str, world: &str, lo: [f64; 3], hi: [f64; 3]) -> ApiResult<()> {
        let Ok(p) = self.board_path() else { return Ok(()) };
        if who.is_empty() || !p.exists() {
            return Ok(());
        }
        let b = self.team_board()?;
        let now = now_ms();
        // A box with no thickness (one point, a flat op) still counts.
        let hi = [hi[0].max(lo[0] + 1e-6), hi[1].max(lo[1] + 1e-6), hi[2].max(lo[2] + 1e-6)];
        let area = Area {
            world: world.into(),
            min: lo,
            max: hi,
        };
        match b.conflict(who, Some(&area), &[], now) {
            None => Ok(()),
            Some(c) => Err(claimed_error(c, now, &format!("'{who}' cannot change {}", area_text(&area)))),
        }
    }

    /// Refuse a write by `who` to a script another agent has claimed.
    pub(crate) fn check_claims_file(&self, who: &str, script: &str) -> ApiResult<()> {
        let Ok(p) = self.board_path() else { return Ok(()) };
        if who.is_empty() || !p.exists() {
            return Ok(());
        }
        let b = self.team_board()?;
        let now = now_ms();
        match b.conflict(who, None, &[script.to_string()], now) {
            None => Ok(()),
            Some(c) => Err(claimed_error(c, now, &format!("'{who}' cannot write script '{script}'"))),
        }
    }

    /// Set who the next commands act for (the MCP server sets it per call),
    /// so entity and script changes are checked against claims too. Empty:
    /// nobody in particular (not checked).
    pub fn set_actor(&mut self, who: &str) {
        self.actor.clear();
        self.actor.push_str(who);
    }

    pub(crate) fn actor(&self) -> &str {
        &self.actor
    }
}

fn claimed_error(c: &Claim, now: u64, what: &str) -> ApiError {
    ApiError::new(ErrorCode::Conflict, format!("{what}: it is inside {}", c.describe(now))).with_hint(format!(
        "work outside it, ask '{}' with team_post, or wait until it expires; region_release {{\"id\": {}, \"force\": true}} clears it if that agent has stopped",
        c.owner, c.id
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_keys_match_any_spelling() {
        assert_eq!(file_key("scripts/door.luau"), "door");
        assert_eq!(file_key("./scripts/door"), "door");
        assert_eq!(file_key("door"), "door");
    }

    #[test]
    fn boxes_touching_only_at_a_face_do_not_overlap() {
        let a = Area {
            world: "w".into(),
            min: [0.0; 3],
            max: [10.0; 3],
        };
        assert!(overlaps(&a, "w", [5.0; 3], [6.0; 3]));
        assert!(!overlaps(&a, "w", [10.0, 0.0, 0.0], [20.0, 10.0, 10.0]));
        assert!(!overlaps(&a, "other", [5.0; 3], [6.0; 3]));
    }

    #[test]
    fn next_task_waits_for_dependencies() {
        let t = |id, status, deps: Vec<u32>| Task {
            id,
            title: format!("t{id}"),
            detail: String::new(),
            status,
            owner: None,
            created_by: "lead".into(),
            depends_on: deps,
            area: None,
            files: vec![],
            notes: vec![],
            updated_ms: 0,
        };
        let mut b = Board {
            tasks: vec![
                t(1, TaskStatus::Claimed, vec![]),
                t(2, TaskStatus::Open, vec![1]),
                t(3, TaskStatus::Open, vec![]),
            ],
            ..Default::default()
        };
        assert_eq!(b.next_task().map(|t| t.id), Some(3));
        b.tasks[0].status = TaskStatus::Done;
        assert_eq!(b.next_task().map(|t| t.id), Some(2));
    }
}
