//! Luau game scripts. The game server runs them as its [`GameRules`]:
//! each tick they see what happened (players joining, triggers) and may
//! change the game through the `game` table (entities, voxels, messages).
//!
//! Scripts are sandboxed (no files, no clock, no `os`), limited in time and
//! memory, and deterministic, so the same game runs the same everywhere.
//!
//! [`GameRules`]: voxel_net::core::GameRules

pub mod kit;
mod runtime;

use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

pub use runtime::ScriptRules;

/// The scripting reference: what scripts can do, with examples.
pub const API_DOC: &str = include_str!("api.md");

/// Every function of the `game` table.
pub const GAME_FUNCTIONS: &[&str] = &[
    "on",
    "after",
    "every",
    "cancel",
    "time",
    "tick",
    "random",
    "log",
    "broadcast",
    "tell",
    "hud",
    "sound",
    "sound_to",
    "effect",
    "players",
    "entity",
    "find",
    "entities",
    "near",
    "spawn",
    "remove",
    "move",
    "impulse",
    "in_water",
    "set_density",
    "prop",
    "set_prop",
    "play",
    "rig",
    "voxel",
    "ground",
    "raycast",
    "dig",
    "fill",
    "box",
    "path",
    "walk_to",
    "follow",
    "stop",
    "walking",
    "can_see",
    "cutscene",
    "stop_cutscene",
    "ui",
    "ui_set",
    "talk",
    "end_talk",
    "data",
    "set_data",
    "give",
    "take",
    "count",
    "items",
    "quest_info",
    "quest_list",
    "quest_start",
    "quest_progress",
    "quest_state",
    "hit_scan",
    "hit_sphere",
    "damage",
    "shoot",
    "set_digging",
];

/// Events `game.on` accepts.
pub const EVENTS: &[&str] = &[
    "join",
    "leave",
    "enter",
    "exit",
    "tick",
    "break",
    "arrive",
    "stuck",
    "ui_click",
    "choice",
    "talk_end",
    "action",
    "damage",
    "projectile_hit",
    "enter_water",
    "leave_water",
    "quest_start",
    "quest_step",
    "quest_done",
];

/// Events of [`EVENTS`] that `kit/quests` reports: `game.on` hands them to
/// the kit's own events.
pub const QUEST_EVENTS: &[&str] = &["quest_start", "quest_step", "quest_done"];

/// Methods a behaviour table may have.
pub const METHODS: &[&str] = &[
    "init",
    "tick",
    "enter",
    "exit",
    "arrive",
    "stuck",
    "removed",
    "damaged",
    "interact",
    "enter_water",
    "leave_water",
];

/// Script folder inside a project.
pub const DIR: &str = "scripts";
/// Largest script file accepted.
pub const MAX_SCRIPT_BYTES: usize = 256 * 1024;
/// Most scripts a project may have.
pub const MAX_SCRIPTS: usize = 500;

/// One script: its name (`coin` for `scripts/coin.luau`) and source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub name: String,
    pub source: String,
}

/// A problem found in a script.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Problem {
    pub script: String,
    /// 1-based line, when known.
    pub line: Option<u32>,
    /// "error" (the script will not load or will fail) or "warning".
    pub severity: String,
    pub message: String,
}

/// The worlds a script is written for: the names on a `-- world: arena`
/// line (several: `-- world: arena, lobby`) in the comment lines the
/// file starts with. `Some(vec![])` for `-- world: none` (it runs only
/// where an entity uses it); `None` without such a line (every world).
pub fn worlds(source: &str) -> Option<Vec<String>> {
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let comment = line.strip_prefix("--")?.trim();
        let Some(list) = comment.strip_prefix("world:").or_else(|| comment.strip_prefix("worlds:")) else {
            continue;
        };
        return Some(
            list.split(',')
                .map(|w| w.trim().to_string())
                .filter(|w| !w.is_empty() && w != "none")
                .collect(),
        );
    }
    None
}

/// Does a script start by itself when a game of `world` starts? One
/// without a `-- world:` line does in every world; one with the line
/// only in the worlds it names. (Any script still runs wherever an
/// entity's `script` names it or another script requires it.)
pub fn starts_in(source: &str, world: &str) -> bool {
    worlds(source).is_none_or(|w| w.iter().any(|n| n == world))
}

/// Is `name` a valid script name (letters, digits, `_` and `-`)?
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 {
        return Err("script names are 1 to 64 characters".into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!(
            "script name '{name}' may only use letters, digits, '_' and '-' (no folders or extension)"
        ));
    }
    Ok(())
}

/// The scripts in a project folder, sorted by name. A missing folder is no
/// scripts.
pub fn load_dir(project_root: &Path) -> Result<Vec<Script>, String> {
    let dir = project_root.join(DIR);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".luau")) else {
            continue;
        };
        if check_name(name).is_err() || !p.is_file() {
            continue;
        }
        let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        if bytes.len() > MAX_SCRIPT_BYTES {
            return Err(format!("{}: larger than {} KB", p.display(), MAX_SCRIPT_BYTES / 1024));
        }
        let source = String::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", p.display()))?;
        out.push(Script {
            name: name.to_string(),
            source,
        });
        if out.len() > MAX_SCRIPTS {
            return Err(format!("more than {MAX_SCRIPTS} scripts in {}", dir.display()));
        }
    }
    // scripts/kit/<name>.luau replaces the built-in kit behaviour of that name.
    if let Ok(rd) = std::fs::read_dir(dir.join("kit")) {
        for e in rd.flatten() {
            let p = e.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".luau")) else {
                continue;
            };
            if check_name(name).is_err() || !p.is_file() {
                continue;
            }
            let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            if bytes.len() > MAX_SCRIPT_BYTES {
                return Err(format!("{}: larger than {} KB", p.display(), MAX_SCRIPT_BYTES / 1024));
            }
            let source = String::from_utf8(bytes).map_err(|_| format!("{}: not UTF-8 text", p.display()))?;
            out.push(Script {
                name: format!("{}{name}", kit::PREFIX),
                source,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// A cheap fingerprint of the scripts folder (names, sizes, times) to
/// notice edits for hot reload.
pub fn dir_signature(project_root: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for dir in [project_root.join(DIR), project_root.join(DIR).join("kit")] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut v: Vec<_> = rd
                .flatten()
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    Some((e.file_name(), m.len(), m.modified().ok()))
                })
                .collect();
            v.sort();
            v.hash(&mut h);
        }
    }
    h.finish()
}

/// Find mistakes without running anything: syntax errors, unknown `game.`
/// functions, unknown events.
pub fn check(scripts: &[Script]) -> Vec<Problem> {
    let lua = mlua::Lua::new();
    let mut out = Vec::new();
    for s in scripts {
        if let Err(e) = lua
            .load(&s.source)
            .set_name(format!("={}", runtime::chunk_name(&s.name)))
            .into_function()
        {
            let (line, message) = split_error(&runtime::chunk_name(&s.name), &e.to_string());
            out.push(Problem {
                script: s.name.clone(),
                line,
                severity: "error".into(),
                message,
            });
            continue;
        }
        lint(s, &mut out);
    }
    out
}

/// Pull "name:12: message" apart.
pub(crate) fn split_error(script: &str, e: &str) -> (Option<u32>, String) {
    let first = e.lines().next().unwrap_or(e);
    let first = first.strip_prefix("syntax error: ").unwrap_or(first);
    let first = first.strip_prefix("runtime error: ").unwrap_or(first);
    if let Some(rest) = first.strip_prefix(&format!("{script}:"))
        && let Some((n, msg)) = rest.split_once(':')
        && let Ok(n) = n.trim().parse()
    {
        return (Some(n), msg.trim().to_string());
    }
    (None, first.trim().to_string())
}

fn lint(s: &Script, out: &mut Vec<Problem>) {
    for (i, line) in s.source.lines().enumerate() {
        let code = line.split("--").next().unwrap_or("");
        let mut rest = code;
        while let Some(at) = rest.find("game.") {
            let before = rest[..at].chars().last();
            rest = &rest[at + 5..];
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
                continue;
            }
            let f: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !f.is_empty() && !GAME_FUNCTIONS.contains(&f.as_str()) {
                out.push(Problem {
                    script: s.name.clone(),
                    line: Some(i as u32 + 1),
                    severity: "error".into(),
                    message: format!("game.{f} does not exist (see the scripting reference)"),
                });
            }
            if f == "on" {
                let args = rest[2..].trim_start().trim_start_matches('(').trim_start();
                if let Some(q) = args.chars().next().filter(|c| *c == '"' || *c == '\'')
                    && let Some(end) = args[1..].find(q)
                {
                    let ev = &args[1..1 + end];
                    if !EVENTS.contains(&ev) {
                        out.push(Problem {
                            script: s.name.clone(),
                            line: Some(i as u32 + 1),
                            severity: "error".into(),
                            message: format!("unknown event '{ev}'; events are {}", EVENTS.join(", ")),
                        });
                    }
                }
            }
        }
    }
}

/// Notices edits to a project's scripts so a running game can reload them.
pub struct Watcher {
    root: std::path::PathBuf,
    signature: u64,
    last: Option<std::time::Instant>,
}

impl Watcher {
    pub fn new(project_root: &Path) -> Self {
        Self {
            root: project_root.to_path_buf(),
            signature: dir_signature(project_root),
            last: None,
        }
    }

    /// At most twice a second: fresh rules (and problems found by
    /// [`check`]) when the scripts changed since the last look.
    pub fn poll(&mut self) -> Option<Result<(ScriptRules, Vec<Problem>), String>> {
        if self.last.is_some_and(|t| t.elapsed().as_secs_f64() < 0.5) {
            return None;
        }
        self.last = Some(std::time::Instant::now());
        let sig = dir_signature(&self.root);
        if sig == self.signature {
            return None;
        }
        self.signature = sig;
        Some(load_dir(&self.root).and_then(|s| {
            let problems = check(&s);
            Ok((ScriptRules::new(s)?, problems))
        }))
    }
}
