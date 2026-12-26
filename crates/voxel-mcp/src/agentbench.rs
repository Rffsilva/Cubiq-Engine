//! The agent benchmark: fixed game-making tasks with automatic scores, so
//! "how well can an AI make games with Cubiq" is a number that changes
//! visibly when the engine, its tools or its guide change.
//!
//! A task is a brief (what the person asked for), a starting project (an
//! empty one, a template, plus set-up calls that may break something on
//! purpose), and checks: tool calls whose answers must say the right
//! thing ("bots win every world", "at least 20 coins", "the quest
//! completes"). Each check is worth points. The efficiency of an attempt
//! (calls, failed calls, bytes read and written, time) comes from the
//! server's call log (`CUBIQ_CALL_LOG`).
//!
//! Every task ships with a reference solution: tool calls that solve it.
//! Replaying it (`cubiq agent-bench replay`, run in CI) proves the task can
//! be done and that its checks score a correct game fully. A live run
//! (`scripts/agent-bench.sh`) gives the brief to a real agent instead.
//!
//! Tasks live in `crates/voxel-mcp/agent-bench/<id>/` and are built into
//! the program.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::calllog::CallRecord;
use crate::client::{InProcess, ToolAnswer};
use crate::tools::ServerOptions;

/// (id, task.toml, solution.jsonl) of every bundled task.
const BUNDLED: &[(&str, &str, &str)] = &[
    (
        "coin-hunt",
        include_str!("../agent-bench/coin-hunt/task.toml"),
        include_str!("../agent-bench/coin-hunt/solution.jsonl"),
    ),
    (
        "fix-the-win",
        include_str!("../agent-bench/fix-the-win/task.toml"),
        include_str!("../agent-bench/fix-the-win/solution.jsonl"),
    ),
    (
        "parkour-course",
        include_str!("../agent-bench/parkour-course/task.toml"),
        include_str!("../agent-bench/parkour-course/solution.jsonl"),
    ),
    (
        "arena-waves",
        include_str!("../agent-bench/arena-waves/task.toml"),
        include_str!("../agent-bench/arena-waves/solution.jsonl"),
    ),
    (
        "tougher-wolves",
        include_str!("../agent-bench/tougher-wolves/task.toml"),
        include_str!("../agent-bench/tougher-wolves/solution.jsonl"),
    ),
    (
        "dusk-town",
        include_str!("../agent-bench/dusk-town/task.toml"),
        include_str!("../agent-bench/dusk-town/solution.jsonl"),
    ),
];

/// One tool call.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Call {
    pub tool: String,
    #[serde(default)]
    pub args: Value,
}

/// Where a task starts.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Start {
    /// A starter template ("coin_hunt", "race", ...) built into `world`;
    /// none: an empty project.
    #[serde(default)]
    pub template: Option<String>,
    /// The template's options.
    #[serde(default)]
    pub options: Option<serde_json::Map<String, Value>>,
    /// The world the template goes into.
    #[serde(default = "main_world")]
    pub world: String,
    /// Calls made after the template, with the project open (to break
    /// something for a "fix it" task, say). Not shown to the agent.
    #[serde(default)]
    pub calls: Vec<Call>,
}

fn one_point() -> u32 {
    1
}

fn main_world() -> String {
    "main".into()
}

/// One scored check: a tool call and what its answer must say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    /// What it checks, in words ("bots win every world").
    pub name: String,
    /// Points it is worth (benchmark tasks; designs ignore it).
    #[serde(default = "one_point")]
    pub points: u32,
    pub tool: String,
    #[serde(default)]
    pub args: Value,
    /// JSON pointer into the tool's structured answer ("/passed",
    /// "/entities"); empty or left out: the whole answer.
    #[serde(default)]
    pub path: String,
    /// The tool must succeed (default true). With `ok = false` the tool
    /// must fail.
    #[serde(default)]
    pub ok: Option<bool>,
    /// The value there must equal this.
    #[serde(default)]
    pub eq: Option<Value>,
    /// The value there must equal one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub one_of: Vec<Value>,
    /// The number there (or an array's or object's length) must be at least this.
    #[serde(default)]
    pub gte: Option<f64>,
    /// The number there (or an array's or object's length) must be at most this.
    #[serde(default)]
    pub lte: Option<f64>,
    /// The value there, as text, must contain this (case ignored).
    #[serde(default)]
    pub contains: Option<String>,
    /// Count only the array items whose field `count_where.0` (a name, or
    /// a JSON pointer such as "/props/item") equals `count_where.1`, then
    /// compare the count with eq/gte/lte.
    #[serde(default)]
    pub count_where: Option<(String, Value)>,
    /// Count only the array items whose field `count_like.0`, as text,
    /// contains any of the words `count_like.1` (case ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_like: Option<(String, Vec<String>)>,
    /// With an array: add up this numeric field of its items (after
    /// `count_where` and `count_like`, if given) instead of counting them.
    #[serde(default)]
    pub sum: Option<String>,
}

/// A benchmark task.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Task {
    pub id: String,
    pub title: String,
    /// 1 (easy) to 5 (hard).
    pub level: u8,
    /// What the person asks for, word for word: the agent gets this.
    pub brief: String,
    /// Minutes a good agent should need.
    pub minutes: u32,
    #[serde(default)]
    pub start: Start,
    #[serde(rename = "check")]
    pub checks: Vec<Check>,
    /// The reference solution (from solution.jsonl).
    #[serde(skip_deserializing, default)]
    pub solution: Vec<Call>,
}

impl Task {
    pub fn max_points(&self) -> u32 {
        self.checks.iter().map(|c| c.points).sum()
    }

    /// The whole prompt a live agent gets.
    pub fn prompt(&self) -> String {
        format!(
            "You are making a game with the Cubiq engine through its MCP tools (server \"cubiq\"). \
             The game project is already open. Read the guide (resource voxel://guide, or tool_help {{}}) first. \
             Work only through the cubiq tools; nobody will answer questions, so decide yourself. \
             When the game is done and you have checked it, stop and say DONE.\n\n\
             The request:\n{}\n",
            self.brief.trim()
        )
    }
}

fn parse(id: &str, toml_text: &str, solution: &str) -> Result<Task, String> {
    let mut t: Task = toml::from_str(toml_text).map_err(|e| format!("agent-bench/{id}/task.toml: {e}"))?;
    if t.id != id {
        return Err(format!("agent-bench/{id}/task.toml: id is {:?}, the folder is {id:?}", t.id));
    }
    for (i, line) in solution.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let c: Call = serde_json::from_str(line).map_err(|e| format!("agent-bench/{id}/solution.jsonl line {}: {e}", i + 1))?;
        t.solution.push(c);
    }
    Ok(t)
}

/// Every bundled task, easiest first.
pub fn tasks() -> Result<Vec<Task>, String> {
    let mut v = BUNDLED.iter().map(|(id, t, s)| parse(id, t, s)).collect::<Result<Vec<_>, _>>()?;
    v.sort_by(|a, b| a.level.cmp(&b.level).then(a.id.cmp(&b.id)));
    Ok(v)
}

/// One bundled task by id.
pub fn task(id: &str) -> Result<Task, String> {
    tasks()?.into_iter().find(|t| t.id == id).ok_or_else(|| {
        let ids: Vec<String> = tasks().unwrap_or_default().into_iter().map(|t| t.id).collect();
        format!("no benchmark task {id:?}; there are: {}", ids.join(", "))
    })
}

// ------------------------------------------------------------------ results

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CheckResult {
    pub name: String,
    pub points: u32,
    pub passed: bool,
    /// What the answer said, briefly.
    pub detail: String,
}

/// How an attempt went, from the call log.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Effort {
    pub calls: usize,
    pub failed_calls: usize,
    /// Bytes the agent sent (arguments) and read (answers).
    pub in_bytes: usize,
    pub out_bytes: usize,
    /// About (in_bytes + out_bytes) / 4: what the tool traffic costs in
    /// model tokens, roughly.
    pub est_tokens: usize,
    /// First call to last call.
    pub minutes: f64,
    /// Calls per tool, most used first (at most 15).
    pub by_tool: Vec<(String, usize)>,
    /// The failed calls' tools and first error lines (at most 10).
    pub errors: Vec<String>,
}

impl Effort {
    pub fn from_log(log: &[CallRecord]) -> Self {
        let mut by: BTreeMap<&str, usize> = BTreeMap::new();
        for r in log {
            *by.entry(r.tool.as_str()).or_default() += 1;
        }
        let mut by_tool: Vec<(String, usize)> = by.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        by_tool.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        by_tool.truncate(15);
        let in_bytes: usize = log.iter().map(|r| r.in_bytes).sum();
        let out_bytes: usize = log.iter().map(|r| r.out_bytes).sum();
        let first = log.iter().map(|r| r.t_ms).min().unwrap_or(0);
        let last = log.iter().map(|r| r.t_ms + r.ms).max().unwrap_or(0);
        Self {
            calls: log.len(),
            failed_calls: log.iter().filter(|r| !r.ok).count(),
            in_bytes,
            out_bytes,
            est_tokens: (in_bytes + out_bytes) / 4,
            minutes: (last.saturating_sub(first)) as f64 / 60_000.0,
            by_tool,
            errors: log
                .iter()
                .filter(|r| !r.ok)
                .take(10)
                .map(|r| format!("{}: {}", r.tool, r.error.clone().unwrap_or_default()))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Score {
    pub task: String,
    pub title: String,
    pub points: u32,
    pub max_points: u32,
    /// 0 to 100.
    pub percent: f64,
    /// Every check passed.
    pub passed: bool,
    pub checks: Vec<CheckResult>,
    /// From the call log, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

impl Score {
    /// A short table for people and agents.
    pub fn table(&self) -> String {
        let mut s = format!(
            "{}: {} / {} points ({:.0}%){}\n",
            self.task,
            self.points,
            self.max_points,
            self.percent,
            if self.passed { ", all checks pass" } else { "" }
        );
        for c in &self.checks {
            s.push_str(&format!(
                "  {} {:>3}  {}  ({})\n",
                if c.passed { "PASS" } else { "FAIL" },
                c.points,
                c.name,
                c.detail
            ));
        }
        if let Some(e) = &self.effort {
            s.push_str(&format!(
                "  effort: {} calls ({} failed), ~{} tokens of tool traffic, {:.1} min\n",
                e.calls, e.failed_calls, e.est_tokens, e.minutes
            ));
        }
        s
    }
}

// ------------------------------------------------------------------ running

fn opts(root: &Path, open: Option<String>) -> ServerOptions {
    ServerOptions {
        projects_root: Some(root.to_path_buf()),
        author: "agent-bench".into(),
        open,
        ..Default::default()
    }
}

fn split(dir: &Path) -> Result<(PathBuf, String), String> {
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("{} needs a parent folder", dir.display()))?;
    let name = dir
        .file_name()
        .ok_or_else(|| format!("{} has no name", dir.display()))?
        .to_string_lossy()
        .into_owned();
    Ok((parent.to_path_buf(), name))
}

async fn must(c: &mut InProcess, call: &Call, what: &str) -> Result<ToolAnswer, String> {
    let a = c.call(&call.tool, call.args.clone()).await?;
    if !a.ok {
        return Err(format!("{what}: {} failed: {}", call.tool, a.text.lines().next().unwrap_or("")));
    }
    Ok(a)
}

/// Make the task's starting project in `dir` (which must not exist or be
/// empty). The project's name is the folder's name.
pub async fn setup(task: &Task, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let (root, _) = split(&dir)?;
    let mut c = InProcess::start(opts(&root, None)).await?;
    let create = Call {
        tool: "project_create".into(),
        args: json!({"path": dir.to_string_lossy(), "description": task.title}),
    };
    // project_create opens the new project too.
    must(&mut c, &create, "set-up").await?;
    if let Some(t) = &task.start.template {
        let mut args = json!({"template": t, "world": task.start.world});
        if let Some(o) = &task.start.options {
            args["options"] = Value::Object(o.clone());
        }
        must(
            &mut c,
            &Call {
                tool: "template_apply".into(),
                args,
            },
            "set-up",
        )
        .await?;
    }
    for call in &task.start.calls {
        must(&mut c, call, "set-up").await?;
    }
    // Let go of the project now (its write lock), not whenever the
    // server's task winds down.
    must(
        &mut c,
        &Call {
            tool: "project_close".into(),
            args: json!({}),
        },
        "set-up",
    )
    .await?;
    Ok(())
}

fn pointer<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() || path == "/" { Some(v) } else { v.pointer(path) }
}

fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Array(a) => Some(a.len() as f64),
        Value::Object(o) => Some(o.len() as f64),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn brief(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => format!("{} item(s)", a.len()),
        other => other.to_string(),
    };
    if s.chars().count() > 120 {
        format!("{}...", s.chars().take(117).collect::<String>())
    } else {
        s
    }
}

/// Judge one check against a tool's answer.
pub fn judge(check: &Check, answer: &ToolAnswer) -> (bool, String) {
    let want_ok = check.ok.unwrap_or(true);
    if answer.ok != want_ok {
        return (
            false,
            if answer.ok {
                "the call succeeded but should have failed".into()
            } else {
                format!("{} failed: {}", check.tool, answer.text.lines().next().unwrap_or(""))
            },
        );
    }
    let Some(v) = pointer(&answer.structured, &check.path) else {
        return (false, format!("the answer has nothing at {}", check.path));
    };
    let v = if check.count_where.is_some() || check.count_like.is_some() || check.sum.is_some() {
        let items: Vec<&Value> = v
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|it| match &check.count_where {
                        Some((field, want)) => field_of(it, field).is_some_and(|f| same(f, want)),
                        None => true,
                    })
                    .filter(|it| match &check.count_like {
                        Some((field, words)) => field_of(it, field).and_then(Value::as_str).is_some_and(|f| {
                            let f = f.to_lowercase();
                            words.iter().any(|w| f.contains(&w.to_lowercase()))
                        }),
                        None => true,
                    })
                    .collect()
            })
            .unwrap_or_default();
        match &check.sum {
            Some(f) => Value::from(items.iter().filter_map(|it| field_of(it, f).and_then(Value::as_f64)).sum::<f64>()),
            None => Value::from(items.len()),
        }
    } else {
        v.clone()
    };
    if let Some(eq) = &check.eq
        && !same(&v, eq)
    {
        return (false, format!("{} is {}, wanted {}", path_name(check), brief(&v), brief(eq)));
    }
    if !check.one_of.is_empty() && !check.one_of.iter().any(|w| same(&v, w)) {
        let want: Vec<String> = check.one_of.iter().map(brief).collect();
        return (
            false,
            format!("{} is {}, wanted one of {}", path_name(check), brief(&v), want.join(", ")),
        );
    }
    if let Some(min) = check.gte {
        match as_number(&v) {
            Some(n) if n >= min => {}
            Some(n) => return (false, format!("{} is {n}, wanted at least {min}", path_name(check))),
            None => return (false, format!("{} is not a number: {}", path_name(check), brief(&v))),
        }
    }
    if let Some(max) = check.lte {
        match as_number(&v) {
            Some(n) if n <= max => {}
            Some(n) => return (false, format!("{} is {n}, wanted at most {max}", path_name(check))),
            None => return (false, format!("{} is not a number: {}", path_name(check), brief(&v))),
        }
    }
    if let Some(sub) = &check.contains {
        let text = match &v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if !text.to_lowercase().contains(&sub.to_lowercase()) {
            return (false, format!("{} does not mention {sub:?}", path_name(check)));
        }
    }
    (true, format!("{} is {}", path_name(check), brief(&v)))
}

/// Equal, with numbers compared as numbers (180 equals 180.0).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

fn field_of<'a>(v: &'a Value, field: &str) -> Option<&'a Value> {
    if field.starts_with('/') { v.pointer(field) } else { v.get(field) }
}

fn path_name(c: &Check) -> String {
    let what = if c.sum.is_some() {
        " (sum)"
    } else if c.count_where.is_some() || c.count_like.is_some() {
        " (matching)"
    } else {
        ""
    };
    format!("{}{what}", place(c))
}

fn place(c: &Check) -> String {
    if c.path.is_empty() {
        format!("{}'s answer", c.tool)
    } else {
        format!("{}{}", c.tool, c.path)
    }
}

/// Score the project in `dir` against `task`. The project is opened
/// read-only when another process has it open for writing. `log`: the
/// attempt's call log, for the effort numbers.
pub async fn score(task: &Task, dir: &Path, log: Option<&[CallRecord]>) -> Result<Score, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let (root, name) = split(&dir)?;
    let mut c = InProcess::start(opts(&root, None)).await?;
    must(
        &mut c,
        &Call {
            tool: "project_open".into(),
            args: json!({"path": name}),
        },
        "scoring",
    )
    .await?;
    score_with(task, &mut c, log).await
}

async fn score_with(task: &Task, c: &mut InProcess, log: Option<&[CallRecord]>) -> Result<Score, String> {
    let mut checks = Vec::new();
    for ch in &task.checks {
        let a = c.call(&ch.tool, ch.args.clone()).await?;
        let (passed, detail) = judge(ch, &a);
        checks.push(CheckResult {
            name: ch.name.clone(),
            points: if passed { ch.points } else { 0 },
            passed,
            detail,
        });
    }
    let points: u32 = checks.iter().map(|c| c.points).sum();
    let max = task.max_points();
    Ok(Score {
        task: task.id.clone(),
        title: task.title.clone(),
        points,
        max_points: max,
        percent: if max == 0 { 100.0 } else { points as f64 * 100.0 / max as f64 },
        passed: checks.iter().all(|c| c.passed),
        checks,
        effort: log.map(Effort::from_log),
    })
}

/// Set the task up in `dir`, replay its reference solution there and
/// score the result. A solution call that fails stops the replay.
pub async fn replay(task: &Task, dir: &Path) -> Result<Score, String> {
    setup(task, dir).await?;
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let (root, name) = split(&dir)?;
    let mut c = InProcess::start(opts(&root, Some(name))).await?;
    // A task must be work: its starting project must not pass already.
    let before = score_with(task, &mut c, None).await?;
    if before.passed {
        return Err(format!("{}: the starting project already passes every check", task.id));
    }
    let mut log = Vec::new();
    for (i, call) in task.solution.iter().enumerate() {
        let start = std::time::Instant::now();
        let a = c.call(&call.tool, call.args.clone()).await?;
        log.push(CallRecord {
            t_ms: 0,
            tool: call.tool.clone(),
            in_bytes: call.args.to_string().len(),
            args: call.args.clone(),
            ok: a.ok,
            out_bytes: a.bytes(),
            ms: start.elapsed().as_millis() as u64,
            error: (!a.ok).then(|| a.text.lines().next().unwrap_or("").to_string()),
        });
        if !a.ok {
            return Err(format!(
                "{}: solution call {} ({}) failed: {}",
                task.id,
                i + 1,
                call.tool,
                a.text.lines().next().unwrap_or("")
            ));
        }
    }
    let mut s = score_with(task, &mut c, None).await?;
    let mut e = Effort::from_log(&log);
    e.minutes = log.iter().map(|r| r.ms).sum::<u64>() as f64 / 60_000.0;
    s.effort = Some(e);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_tasks_parse() {
        let ts = tasks().unwrap();
        assert_eq!(ts.len(), BUNDLED.len());
        for t in &ts {
            assert!(!t.solution.is_empty(), "{} has no reference solution", t.id);
            assert!(t.max_points() > 0, "{} scores nothing", t.id);
            assert!((1..=5).contains(&t.level), "{} level", t.id);
            for c in &t.checks {
                assert!(
                    c.eq.is_some() || !c.one_of.is_empty() || c.gte.is_some() || c.lte.is_some() || c.contains.is_some() || c.ok.is_some(),
                    "{}: check {:?} tests nothing",
                    t.id,
                    c.name
                );
            }
        }
    }

    #[test]
    fn judging() {
        let a = ToolAnswer {
            ok: true,
            structured: json!({"passed": true, "list": [{"kind": "coin"}, {"kind": "coin"}, {"kind": "tree"}], "n": 3}),
            text: String::new(),
            raw: Value::Null,
        };
        let mut c = Check {
            name: "x".into(),
            points: 1,
            tool: "t".into(),
            args: Value::Null,
            path: "/passed".into(),
            ok: None,
            eq: Some(json!(true)),
            one_of: vec![],
            gte: None,
            lte: None,
            contains: None,
            count_where: None,
            count_like: None,
            sum: None,
        };
        assert!(judge(&c, &a).0);
        c.path = "/list".into();
        c.eq = None;
        c.count_where = Some(("kind".into(), json!("coin")));
        c.gte = Some(2.0);
        assert!(judge(&c, &a).0);
        c.gte = Some(3.0);
        assert!(!judge(&c, &a).0);
        c.count_where = None;
        assert!(judge(&c, &a).0);
        c.count_where = Some(("/kind".into(), json!("coin")));
        c.sum = Some("n".into());
        c.gte = Some(0.0);
        assert!(judge(&c, &a).0);
        c.count_where = None;
        c.sum = None;
        c.count_like = Some(("kind".into(), vec!["gravel".into(), "COI".into()]));
        c.gte = Some(2.0);
        assert!(judge(&c, &a).0);
        c.count_like = Some(("kind".into(), vec!["gravel".into()]));
        assert!(!judge(&c, &a).0);
        c.count_like = None;
        c.gte = None;
        c.path = "/passed".into();
        c.one_of = vec![json!("no"), json!(true)];
        assert!(judge(&c, &a).0);
        c.one_of = vec![json!("no")];
        assert!(!judge(&c, &a).0);
        c.one_of.clear();
        c.path = "/missing".into();
        assert!(!judge(&c, &a).0);
    }
}
