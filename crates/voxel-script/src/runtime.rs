//! The script runtime: one Luau state for all of a game's scripts.
//!
//! The `game.*` functions reach the server only during a tick: each tick
//! binds them afresh inside a [`mlua::Lua::scope`] that borrows the
//! server's [`CoreAccess`]. Scripts see small Luau wrappers that look the
//! current binding up on each call, so keeping `local spawn = game.spawn`
//! in a script works across ticks.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use glam::DVec3;
use mlua::{Function, Lua, LuaSerdeExt, MultiValue, Table, Value, VmState};
use voxel_api::{Cancel, EditOp, MaterialRef, ShapeSpec};
use voxel_net::core::{CoreAccess, Eval, EvalAsk, LogLine, Outgoing};
use voxel_net::proto::ServerMsg;
use voxel_sim::{DT, Entity, EntityId, SimEvent, TICK_HZ};

use crate::trace::{self, Tracer};
use crate::{EVENTS, GAME_FUNCTIONS, Script};

mod acting;
mod bodies;
mod clock;
mod combat;
mod flares;
mod friends;
mod light;
mod marks;
mod movement;
mod pad;
mod time;

/// Script time allowed per tick, all scripts together.
pub const TICK_BUDGET_MS: u64 = 50;
/// The tick that starts the scripts has this many times the budget.
const FIRST_TICK: u64 = 20;
/// Processor time this thread has used, ns. Where it cannot be read, a
/// huge number: then only the wall clock counts.
fn thread_cpu_ns() -> u64 {
    #[cfg(unix)]
    {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: the pointer is valid for the call, which only writes to it.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) } == 0 {
            return t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64;
        }
    }
    u64::MAX
}

/// A script that runs out of time this many times within
/// [`OVERRUN_WINDOW`] ticks is stopped (an endless loop); fewer times, only
/// the call that ran long is cut short.
pub const OVERRUN_STOP: usize = 3;
/// Ticks over which running out of time is counted (10 seconds).
pub const OVERRUN_WINDOW: u64 = 10 * TICK_HZ as u64;
/// A script that ran out of time [`OVERRUN_STOP`] times rests this many
/// ticks (2 seconds), then runs again: a heavy moment in a published game
/// must not end it.
pub const OVERRUN_REST: u64 = 2 * TICK_HZ as u64;
/// Rested this many times within [`OVERRUN_GIVE_UP`] ticks, a script never
/// gets through: an endless loop. It is stopped for good.
pub const OVERRUN_RESTS: usize = 3;
pub const OVERRUN_GIVE_UP: u64 = 30 * TICK_HZ as u64;
/// The time budget is checked once in this many interrupts (Luau
/// interrupts a script at every loop turn and function call).
const CHECK_EVERY: u32 = 256;

/// mlua's interrupt entry point, as `set_interrupt` installs it.
static MLUA_INTERRUPT: std::sync::OnceLock<mlua::ffi::lua_InterruptFunction> = std::sync::OnceLock::new();
/// Interrupts seen, all script states together (only ever used to pick
/// one in `CHECK_EVERY`, so a lost count between threads does not matter).
static INTERRUPTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What Luau calls at every loop turn and call. Going into mlua's handler
/// (and from there to the clock) each time made a script loop several
/// times slower than plain Luau; this passes on one call in `CHECK_EVERY`
/// and returns at once for the rest. A runaway script is still stopped
/// within a fraction of a millisecond of its budget.
unsafe extern "C-unwind" fn sparse_interrupt(state: *mut mlua::ffi::lua_State, gc: std::ffi::c_int) {
    if gc >= 0 {
        // Garbage collector steps: mlua ignores them too.
        return;
    }
    let n = INTERRUPTS.load(Ordering::Relaxed).wrapping_add(1);
    INTERRUPTS.store(n, Ordering::Relaxed);
    if n.is_multiple_of(CHECK_EVERY)
        && let Some(mlua_interrupt) = MLUA_INTERRUPT.get()
    {
        // SAFETY: the function mlua itself registered with this Luau
        // state, called with the arguments Luau gave. It may raise a Lua
        // error through this frame, which holds nothing to drop.
        unsafe { mlua_interrupt(state, gc) }
    }
}

/// Put [`sparse_interrupt`] in front of the interrupt handler mlua
/// installed in `lua`.
fn thin_interrupt(lua: &Lua) -> mlua::Result<()> {
    // SAFETY: the closure only reads and writes the state's callback
    // table (plain C data), cannot raise a Lua error and does not unwind.
    unsafe {
        lua.exec_raw::<()>((), |state| {
            let callbacks = mlua::ffi::lua_callbacks(state);
            if let Some(installed) = (*callbacks).interrupt
                && !std::ptr::fn_addr_eq(installed, sparse_interrupt as mlua::ffi::lua_InterruptFunction)
            {
                let _ = MLUA_INTERRUPT.set(installed);
                (*callbacks).interrupt = Some(sparse_interrupt);
            }
        })
    }
}
/// Memory all scripts together may use.
pub const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
/// What `game.strike` understands.
const STRIKE_FIELDS: &[&str] = &["pos", "radius", "power", "dir", "push", "chunks", "world", "objects", "by"];
/// What `game.collapse` understands.
const COLLAPSE_FIELDS: &[&str] = &[
    "min",
    "max",
    "name",
    "delay",
    "pieces",
    "toward",
    "rubble",
    "dust",
    "dust_material",
    "power",
    "sound",
    "land_sound",
    "by",
];
/// Voxel edits scripts may make per tick.
pub const MAX_EDITS_PER_TICK: u32 = 64;
/// Path searches scripts may start per tick.
pub const MAX_PATHS_PER_TICK: u32 = 8;
/// Most squares one script path search may look at.
pub const MAX_PATH_NODES: usize = 40_000;
/// A navigation call's options (`game.path`, `walk_to`, `follow`).
#[derive(Default)]
struct NavCall {
    p: voxel_sim::NavParams,
    run: bool,
    /// Search over the next ticks instead of now.
    later: bool,
    /// Walk only if the way goes all the way.
    whole: bool,
    /// Which named areas it heeds (`areas`, `ignore_areas`); None: all.
    pick: Option<voxel_sim::sim::AreaPick>,
}
/// Entities a game may have in total.
pub const MAX_ENTITIES: usize = 20_000;
/// The author scripts' voxel edits are recorded under.
pub const AUTHOR: &str = "script";
/// How often the same error is shown before it is hidden.
const ERROR_REPEATS: u32 = 3;
/// Marks the interrupt's error.
const TIMEOUT: &str = "script time is up";

const SETUP: &str = r#"
local core, names = ...
local game = {}
for _, n in ipairs(names) do
    game[n] = function(...) return core[n](...) end
end
-- Quests live in the kit: these load it on first use.
for _, n in ipairs({"start", "progress", "state"}) do
    game["quest_" .. n] = function(...) return core.require("kit/quests")[n](...) end
end
-- A long job spread over ticks: step(i) for i = 1..count, as many each
-- tick as the script time allows, shown to players as busy until done.
game.job = function(text, count, step, done)
    if type(text) ~= "string" or text == "" then error("game.job: give the job a text (\"Building the town\")", 2) end
    if type(count) ~= "number" or count < 0 or count ~= count then error("game.job: count must be a number of steps, 0 or more", 2) end
    if type(step) ~= "function" then error("game.job: step must be a function(i)", 2) end
    if done ~= nil and type(done) ~= "function" then error("game.job: done must be a function or nil", 2) end
    local i = 1
    local function run()
        while i <= count do
            step(i)
            i += 1
            if core.time_left() < 8 then break end
        end
        if i <= count then
            core.busy(text, (i - 1) / count)
            core.after(0, run)
        else
            core.not_busy(text)
            if done then done() end
        end
    end
    core.busy(text, 0)
    run()
end
local quest_events = {quest_start = true, quest_step = true, quest_done = true}
game.on = function(event, fn)
    if quest_events[event] and type(fn) == "function" then
        core.require("kit/quests")
        return core.require("kit/core").on(event, fn)
    end
    return core.on(event, fn)
end
table.freeze(game)
local m = table.clone(math)
m.random = function(...) return core.random(...) end
m.randomseed = function() end
table.freeze(m)
local function print_(...) return core.log(...) end
local function require_(name) return core.require(name) end
return game, m, print_, require_
"#;

enum Module {
    Loading,
    Done(Value),
}

struct Timer {
    script: String,
    due: u64,
    every: u64,
    f: Function,
}

/// A `game.ask` waiting for its answer.
struct PendingAsk {
    script: String,
    f: Function,
    persona: String,
    player: Option<u32>,
    text: String,
    at: u64,
    /// The live brain was asked (else the answer is in `ready`).
    live: bool,
}

/// An answer to deliver.
struct Answer {
    text: String,
    source: &'static str,
    reason: String,
    tokens_in: u64,
    tokens_out: u64,
}

#[derive(Default)]
struct Asks {
    pending: BTreeMap<u64, PendingAsk>,
    ready: Vec<(u64, Answer)>,
    seq: u64,
    budget: crate::brain::Budget,
    /// npc_ai.toml, loaded on the first ask.
    ai: Option<Arc<crate::brain::NpcAi>>,
    memory: HashMap<(String, u32), std::collections::VecDeque<(String, String)>>,
    fallback_turn: HashMap<String, usize>,
}

/// Ids of asks: unique per rules instance (a script reload makes new
/// rules while the live brain may still answer the old ones).
static ASK_BASE: AtomicU64 = AtomicU64::new(1);

/// Long work of a script (`game.work`): a coroutine paused where its
/// share of a tick ran out, going on next tick.
struct Work {
    script: String,
    thread: mlua::Thread,
    /// Its share of each tick, nanoseconds.
    share: u64,
}

/// The work running now and when its share is up (nanoseconds since the
/// rules' epoch): the interrupt pauses it then.
type Running = Arc<std::sync::Mutex<Option<(mlua::Thread, u64)>>>;

/// Longest a work may go on past the tick's script time where it cannot
/// be paused (inside a `table.sort` comparison, say) before it is cut off.
const WORK_GRACE_NS: u64 = 50_000_000;
/// A work's share of each tick unless it says otherwise, milliseconds.
const WORK_MS: f64 = 5.0;

struct Instance {
    script: String,
    me: Table,
    methods: Table,
}

#[derive(Default)]
struct Rt {
    current: String,
    handlers: Vec<(String, String, Function)>,
    timers: BTreeMap<u64, Timer>,
    next_timer: u64,
    /// Long work (`game.work`), by id: it runs a share of each tick.
    works: BTreeMap<u64, Work>,
    modules: HashMap<String, Module>,
    /// Each script's globals.
    envs: HashMap<String, Table>,
    instances: BTreeMap<u32, Instance>,
    rng: u64,
    errors: HashMap<String, u32>,
    /// Errors reported this tick: log index, count, text (to count repeats
    /// on one line instead of logging each).
    tick_errors: HashMap<String, (usize, u32, String)>,
    edits: u32,
    paths: u32,
    /// The project's scripts were run (on the first tick).
    started: bool,
    /// Scripts that ran out of time too often: the tick they run again
    /// (u64::MAX: stopped for good).
    stopped: HashMap<String, u64>,
    /// Ticks on which each script was made to rest.
    rests: HashMap<String, Vec<u64>>,
    /// Overruns since the last tick, for the "overrun" event: script,
    /// where it was, seconds it rests (0: none; -1: for good).
    overrun_news: Vec<(String, String, f64)>,
    /// Ticks on which each script recently ran out of time.
    overruns: HashMap<String, Vec<u64>>,
    /// How deep inside "damage" handlers `game.damage` is being called.
    damage_depth: u32,
    /// `game.spawn` made an entity with a script since the last instance
    /// sync: its behaviour starts before the next script code runs.
    spawned: bool,
    /// Each player's HUD line set by the game's scripts, and the one the
    /// game kit set (shown under it).
    hud_game: HashMap<u32, String>,
    hud_kit: HashMap<u32, String>,
    asks: Asks,
    /// Clips scripts play, and the second of them that was reached (for
    /// "clip_event").
    clips: HashMap<u32, (voxel_sim::entity::Anim, f64)>,
    /// Script time per (script, what it handled): calls, total and
    /// slowest call, nanoseconds.
    profile: HashMap<(String, String), (u64, u64, u64)>,
    /// Ticks run, all script time and the slowest tick, nanoseconds.
    profile_ticks: (u64, u64, u64),
}

/// What a call handled, without the names in it ("'join' of player 'ann'"
/// is "'join'"), to add up calls of one kind.
fn call_kind(what: &str) -> String {
    if let Some(rest) = what.strip_prefix('\'')
        && let Some(end) = rest.find('\'')
    {
        return format!("'{}'", &rest[..end]);
    }
    if let Some(i) = what.find('(') {
        return format!("{}()", &what[..i]);
    }
    what.to_string()
}

/// Runs a project's scripts as the game server's rules.
pub struct ScriptRules {
    lua: Lua,
    rt: RefCell<Rt>,
    sources: HashMap<String, String>,
    names: Vec<String>,
    core: Table,
    game: Table,
    math: Table,
    print: Function,
    require: Function,
    /// When this tick's script time is up.
    clock: Arc<clock::Clock>,
    epoch: Instant,
    /// Where the script was when its time ran out (file:line in
    /// function; empty when not in a game script), found by the interrupt
    /// itself, so it is known even when a `pcall` caught the error.
    /// Some: the time ran out in the running call.
    timeout_at: Arc<std::sync::Mutex<Option<String>>>,
    /// See [`Running`].
    running: Running,
    /// Script time allowed per tick, nanoseconds ([`TICK_BUDGET_MS`]).
    budget: u64,
    /// The game has quest files (looked up once).
    has_quests: std::cell::OnceCell<bool>,
    tracer: Tracer,
    project_root: Option<std::path::PathBuf>,
}

pub(crate) fn chunk_name(script: &str) -> String {
    format!("scripts/{script}.luau")
}

/// A value a script saves (`game.set_data`, `game.set_world_data`): nil
/// (removes it), a number, true/false, text or a table of those.
fn saved_value(lua: &Lua, what: &str, value: Value) -> mlua::Result<Option<serde_json::Value>> {
    let bad = || rt_err(format!("{what}: values are numbers, text, true/false, tables of those, or nil"));
    match value {
        Value::Nil => Ok(None),
        Value::Boolean(b) => Ok(Some(serde_json::Value::Bool(b))),
        Value::Integer(n) => Ok(Some(serde_json::json!(n))),
        Value::Number(n) if n.is_finite() => Ok(Some(serde_json::json!(n))),
        Value::String(s) => Ok(Some(serde_json::Value::String(s.to_str()?.to_string()))),
        Value::Table(_) => lua.from_value::<serde_json::Value>(value).map(Some).map_err(|e| {
            rt_err(format!(
                "{what}: a table to save holds only numbers, text, true/false and tables ({e})"
            ))
        }),
        _ => Err(bad()),
    }
}

/// What a game says about itself (`game.info`): what `cubiq package` was
/// given, from the stamp it leaves in the package; from source, what
/// `package.toml` says.
#[derive(Debug, Default)]
struct GameInfo {
    name: Option<String>,
    id: Option<String>,
    version: Option<String>,
    packaged: bool,
}

impl GameInfo {
    fn of(root: Option<&std::path::Path>) -> Self {
        let read = |f: &str| -> Option<GameInfo> {
            let text = std::fs::read_to_string(root?.join(f)).ok()?;
            let v: toml::Table = toml::from_str(&text).ok()?;
            let get = |k: &str| v.get(k).and_then(|x| x.as_str()).map(String::from);
            Some(GameInfo {
                name: get("name"),
                id: get("id"),
                version: get("version"),
                packaged: false,
            })
        };
        let mut i = match read(".voxel-package.toml") {
            Some(i) => GameInfo { packaged: true, ..i },
            None => read("package.toml").unwrap_or_default(),
        };
        if i.name.is_none() {
            i.name = root.and_then(|r| r.file_name()).map(|n| n.to_string_lossy().into_owned());
        }
        i
    }
}

/// Most places one `game.grounds` call answers.
const MAX_GROUNDS: usize = 65_536;

fn rt_err(s: impl Into<String>) -> mlua::Error {
    mlua::Error::runtime(s.into())
}

/// A readable one-line error with the script line when there is one.
fn describe(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { traceback, cause } => {
            let inner = describe(cause);
            if inner.contains("scripts/") {
                return inner;
            }
            let at = traceback
                .lines()
                .map(str::trim)
                .find(|l| l.starts_with("scripts/"))
                .map(|l| l.split_whitespace().next().unwrap_or(l).trim_end_matches(':').to_string());
            match at {
                Some(at) => format!("{at}: {inner}"),
                None => inner,
            }
        }
        mlua::Error::RuntimeError(s) | mlua::Error::SyntaxError { message: s, .. } => s.lines().next().unwrap_or(s).to_string(),
        mlua::Error::MemoryError(_) => format!("scripts used more than {} MB of memory", MEMORY_LIMIT >> 20),
        mlua::Error::WithContext { cause, .. } => describe(cause),
        other => other.to_string().lines().next().unwrap_or("").to_string(),
    }
}

/// A sound's volume group (`game.set_volume`): 1 to 40 letters, digits,
/// '_' or '-'. "effects" is the default, so it is kept as None.
fn sound_group(call: &str, group: Option<String>) -> mlua::Result<Option<String>> {
    let Some(g) = group else { return Ok(None) };
    let ok = !g.is_empty() && g.len() <= 40 && g.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !ok || g == "master" {
        return Err(rt_err(format!(
            "{call}: a volume group is 1 to 40 letters, digits, '_' or '-', like \"music\" or \"effects\" (not \"master\")"
        )));
    }
    Ok((g != voxel_net::proto::Volumes::EFFECTS).then_some(g))
}

fn voxel_audio_names() -> String {
    voxel_api::session::sounds::BUILTIN_NAMES.join(", ")
}

fn vec3(v: &Value, what: &str) -> mlua::Result<DVec3> {
    let p = match v {
        Value::Table(t) => {
            let x: Option<f64> = t.get("x")?;
            match x {
                Some(x) => DVec3::new(
                    x,
                    t.get::<Option<f64>>("y")?.unwrap_or(0.0),
                    t.get::<Option<f64>>("z")?.unwrap_or(0.0),
                ),
                None => DVec3::new(t.raw_get(1)?, t.raw_get(2)?, t.raw_get(3)?),
            }
        }
        Value::Vector(v) => DVec3::new(v.x() as f64, v.y() as f64, v.z() as f64),
        _ => return Err(rt_err(format!("{what} must be a position like {{x = 1, y = 2, z = 3}}"))),
    };
    if !p.is_finite() {
        return Err(rt_err(format!("{what} must be finite numbers")));
    }
    Ok(p)
}

fn pos_table(lua: &Lua, p: [f64; 3]) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set("x", p[0])?;
    t.raw_set("y", p[1])?;
    t.raw_set("z", p[2])?;
    Ok(t)
}

fn material(v: &Value) -> mlua::Result<MaterialRef> {
    match v {
        Value::Integer(n) => Ok(MaterialRef::Id(u16::try_from(*n).map_err(|_| rt_err("material id out of range"))?)),
        Value::Number(n) if n.fract() == 0.0 && (0.0..65536.0).contains(n) => Ok(MaterialRef::Id(*n as u16)),
        Value::String(s) => Ok(MaterialRef::Name(s.to_str()?.to_string())),
        _ => Err(rt_err("material must be a name like \"stone\" or a number")),
    }
}

fn entity_table(lua: &Lua, e: &Entity, tick: u64) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set("id", e.id.0)?;
    t.raw_set("kind", e.kind.as_str())?;
    t.raw_set("name", e.name.as_str())?;
    t.raw_set("pos", pos_table(lua, e.pos)?)?;
    t.raw_set("yaw", e.yaw)?;
    t.raw_set("model", e.model.clone())?;
    if let Some(s) = e.size {
        t.raw_set("size", pos_table(lua, s)?)?;
    }
    t.raw_set("script", e.script.clone())?;
    t.raw_set("rig", e.rig.clone())?;
    t.raw_set("clip", e.anim.as_ref().map(|a| a.clip.clone()))?;
    t.raw_set("clip_time", e.anim.as_ref().map(|a| a.time(tick)))?;
    t.raw_set("clip_speed", e.anim.as_ref().map(|a| a.own_speed()))?;
    t.raw_set("is_player", e.player.is_some())?;
    t.raw_set("props", lua.to_value(&e.props)?)?;
    Ok(t)
}

impl ScriptRules {
    /// Rules running `scripts` (they load on the first tick).
    pub fn new(scripts: Vec<Script>) -> Result<Self, String> {
        Self::build(scripts).map_err(|e| describe(&e))
    }

    /// Rules running the scripts of the project at `root`.
    pub fn from_project(root: &std::path::Path) -> Result<Self, String> {
        Ok(Self::new(crate::load_dir(root)?)?.with_project_root(root))
    }

    /// The project folder for files only the server reads (`npc_ai.toml`);
    /// without it they are looked for in the game's own copy.
    pub fn with_project_root(mut self, root: &std::path::Path) -> Self {
        self.project_root = Some(root.to_path_buf());
        self
    }

    fn build(scripts: Vec<Script>) -> mlua::Result<Self> {
        let lua = Lua::new();
        let g = lua.globals();
        for name in [
            "os",
            "getfenv",
            "setfenv",
            "loadstring",
            "load",
            "dofile",
            "loadfile",
            "collectgarbage",
        ] {
            g.raw_set(name, Value::Nil)?;
        }
        lua.set_memory_limit(MEMORY_LIMIT)?;
        lua.sandbox(true)?;
        let clock = Arc::new(clock::Clock::default());
        clock.stop();
        let epoch = Instant::now();
        let timeout_at = Arc::new(std::sync::Mutex::new(None));
        let running: Running = Default::default();
        {
            let (clock, at, running) = (clock.clone(), timeout_at.clone(), running.clone());
            lua.set_interrupt(move |lua| {
                let now = epoch.elapsed().as_nanos() as u64;
                let up = clock.is_up(now, thread_cpu_ns);
                // Long work pauses when its share, or the tick's script
                // time, is used up, and goes on next tick. Where it cannot
                // pause, the tick's time is up and it goes on too long,
                // it is cut off as any call.
                if let Ok(w) = running.lock()
                    && let Some((thread, until)) = w.as_ref()
                    && (now >= *until || up)
                    && !(up && now > until + WORK_GRACE_NS)
                    && lua.current_thread() == *thread
                    // Never inside the engine's own `game.*` wrappers: one
                    // may hold this tick's binding, which is gone next tick.
                    && lua.inspect_stack(0, |d| d.source().short_src.is_none_or(|s| s != "engine")).unwrap_or(true)
                {
                    return Ok(VmState::Yield);
                }
                if up {
                    // Where it was, before any pcall swallows it.
                    let mut here = None;
                    for level in 0..64 {
                        let Some((src, line, name)) = lua.inspect_stack(level, |d| {
                            (
                                d.source().short_src.map(|s| s.to_string()).unwrap_or_default(),
                                d.current_line(),
                                d.names().name.map(|n| n.to_string()),
                            )
                        }) else {
                            break;
                        };
                        if let (true, Some(line)) = (src.starts_with("scripts/"), line) {
                            here = Some(match name {
                                Some(n) => format!("{src}:{line} in function '{n}'"),
                                None => format!("{src}:{line}"),
                            });
                            break;
                        }
                    }
                    if let Ok(mut a) = at.lock()
                        && a.is_none()
                    {
                        *a = Some(here.unwrap_or_default());
                    }
                    return Err(rt_err(TIMEOUT));
                }
                Ok(VmState::Continue)
            });
        }
        thin_interrupt(&lua)?;
        let core = lua.create_table()?;
        let names = lua.create_sequence_from(GAME_FUNCTIONS.iter().copied().chain(["require"]))?;
        let (game, math, print, require): (Table, Table, Function, Function) =
            lua.load(SETUP).set_name("=engine").call((core.clone(), names))?;
        let sources: HashMap<String, String> = scripts.iter().map(|s| (s.name.clone(), s.source.clone())).collect();
        let names = scripts.into_iter().map(|s| s.name).collect();
        Ok(Self {
            rt: RefCell::new(Rt {
                rng: 0x9E37_79B9_7F4A_7C15,
                asks: Asks {
                    seq: ASK_BASE.fetch_add(1, Ordering::Relaxed) << 32,
                    ..Default::default()
                },
                ..Default::default()
            }),
            sources,
            names,
            core,
            game,
            math,
            print,
            require,
            clock,
            epoch,
            timeout_at,
            running,
            budget: TICK_BUDGET_MS * 1_000_000,
            has_quests: Default::default(),
            tracer: Tracer::new(&lua)?,
            project_root: None,
            lua,
        })
    }

    /// For tests only: allow `budget` of script time per tick instead of
    /// [`TICK_BUDGET_MS`]. The budget is measured on the wall clock, so
    /// on a machine busy with other work (a test run on every core) an
    /// innocent script can be paused past 50 ms and be stopped as if it
    /// were an endless loop. Tests that are about what scripts do, not
    /// how long they take, give themselves room with this. Games never
    /// call it: they keep the 50 ms that protects the tick rate.
    pub fn with_tick_budget(mut self, budget: std::time::Duration) -> Self {
        self.budget = budget.as_nanos().min(u64::MAX as u128 / 2) as u64;
        self
    }

    /// Run `f` without its time counting against the scripts' budget:
    /// reading rigs and prefabs (the first look at a big rig takes tens of
    /// milliseconds through no fault of the script, dev team issue #143),
    /// world queries and path searches.
    pub(crate) fn untimed<R>(&self, f: impl FnOnce() -> R) -> R {
        let (t, cpu) = (Instant::now(), thread_cpu_ns());
        let r = f();
        let cpu = thread_cpu_ns().saturating_sub(cpu);
        self.clock.add(t.elapsed().as_nanos() as u64, cpu);
        r
    }

    /// Give the scripts `budget` ns from now.
    fn start_clock(&self, budget: u64) {
        *self.timeout_at.lock().unwrap() = None;
        self.clock.start(self.now_ns(), thread_cpu_ns(), budget);
    }

    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    /// Script names, sorted.
    pub fn scripts(&self) -> &[String] {
        &self.names
    }

    /// Log an error. Repeats within a tick count on the first line; across
    /// ticks the same error shows a few times, then is hidden.
    fn report(&self, ac: &RefCell<&mut CoreAccess<'_>>, msg: String) {
        let key = msg.lines().next().unwrap_or("").to_string();
        let again = self.rt.borrow_mut().tick_errors.get_mut(&key).map(|e| {
            e.1 += 1;
            (e.0, e.1, e.2.clone())
        });
        if let Some((at, n, text)) = again {
            if let Some(LogLine::Error(l)) = ac.borrow_mut().log.get_mut(at) {
                *l = trace_count(&text, n);
            }
            return;
        }
        let n = {
            let mut rt = self.rt.borrow_mut();
            let n = rt.errors.entry(key.clone()).or_insert(0);
            *n += 1;
            *n
        };
        let line = match n {
            n if n <= ERROR_REPEATS => msg,
            n if n == ERROR_REPEATS + 1 => trace_suffix(&msg, "(repeats; hiding it from now on)"),
            _ => {
                self.rt.borrow_mut().tick_errors.insert(key, (usize::MAX, 1, String::new()));
                return;
            }
        };
        log::warn!("script: {line}");
        let mut a = ac.borrow_mut();
        let at = a.log.len();
        a.log.push(LogLine::Error(line.clone()));
        self.rt.borrow_mut().tick_errors.insert(key, (at, 1, line));
    }

    /// Call `f` as `script`, reporting errors with `what` was being handled
    /// ("'enter' for trigger 'goal'") and the arguments. Stopped scripts are
    /// skipped.
    fn call(&self, ac: &RefCell<&mut CoreAccess<'_>>, script: &str, f: &Function, args: impl mlua::IntoLuaMulti, what: &str) {
        {
            let tick = ac.borrow().sim.tick;
            let mut rt = self.rt.borrow_mut();
            match rt.stopped.get(script) {
                Some(&until) if tick < until => return,
                Some(_) => {
                    // Rested: it runs again.
                    rt.stopped.remove(script);
                    rt.overruns.remove(script);
                    drop(rt);
                    let line = format!("{} runs again after resting", chunk_name(script));
                    log::info!("script: {line}");
                    ac.borrow_mut().log.push(LogLine::Info(line));
                    rt = self.rt.borrow_mut();
                }
                None => {}
            }
            rt.current = script.to_string();
        }
        let args = match args.into_lua_multi(&self.lua) {
            Ok(a) => a,
            Err(e) => return self.failed(ac, script, &e),
        };
        let shown = args.clone();
        let t0 = Instant::now();
        let result = self.tracer.call(f, args);
        {
            let ns = t0.elapsed().as_nanos() as u64;
            let mut rt = self.rt.borrow_mut();
            let e = rt.profile.entry((script.to_string(), call_kind(what))).or_default();
            e.0 += 1;
            e.1 += ns;
            e.2 = e.2.max(ns);
        }
        if let Err(fail) = result {
            let entity = |id: u32| {
                let a = ac.borrow();
                let e = a.sim.entities.get(&EntityId(id))?;
                Some(match (e.kind.as_str(), e.name.as_str()) {
                    (k, "") => k.to_string(),
                    (k, n) => format!("{k} '{n}'"),
                })
            };
            let vals: Vec<String> = shown.iter().map(|v| trace::show_value(v, &entity)).collect();
            let ctx = if vals.is_empty() {
                what.to_string()
            } else {
                format!("{what} with ({})", vals.join(", "))
            };
            self.failed_in(ac, script, &fail.error, &fail.frames, Some(&ctx));
        }
        // The time ran out but a pcall in the script caught it: still an
        // overrun (dev team issue #151).
        if self.timeout_at.lock().unwrap().is_some() {
            self.overran(ac, script, &[], Some(what));
        }
    }

    /// Report an error of `script`. A call that ran out of time was cut
    /// short; a script that does so [`OVERRUN_STOP`] times within
    /// [`OVERRUN_WINDOW`] ticks is stopped. The others get a fresh budget.
    fn failed(&self, ac: &RefCell<&mut CoreAccess<'_>>, script: &str, e: &mlua::Error) {
        self.failed_in(ac, script, e, &[], None);
    }

    /// [`Self::failed`] with the traceback and what was being handled.
    fn failed_in(&self, ac: &RefCell<&mut CoreAccess<'_>>, script: &str, e: &mlua::Error, frames: &[String], what: Option<&str>) {
        let msg = describe(e);
        if msg.contains(TIMEOUT) {
            return self.overran(ac, script, frames, what);
        }
        let head = if msg.contains("scripts/") {
            msg
        } else {
            format!("{}: {msg}", chunk_name(script))
        };
        self.report(ac, self.render(&head, frames, what));
    }

    /// `script` ran out of time in this call (the error may have been
    /// caught by a `pcall` in the script): cut short, rest or stop it.
    fn overran(&self, ac: &RefCell<&mut CoreAccess<'_>>, script: &str, frames: &[String], what: Option<&str>) {
        {
            let tick = ac.borrow().sim.tick;
            let at = self.timeout_at.lock().unwrap().take().filter(|a| !a.is_empty());
            // None: goes on; Some(false): rests; Some(true): for good.
            let stop = {
                let mut rt = self.rt.borrow_mut();
                let list = rt.overruns.entry(script.to_string()).or_default();
                list.retain(|t| tick.saturating_sub(*t) < OVERRUN_WINDOW);
                list.push(tick);
                if list.len() >= OVERRUN_STOP {
                    let rests = rt.rests.entry(script.to_string()).or_default();
                    rests.retain(|t| tick.saturating_sub(*t) < OVERRUN_GIVE_UP);
                    rests.push(tick);
                    let good = rests.len() >= OVERRUN_RESTS;
                    let until = if good { u64::MAX } else { tick + OVERRUN_REST };
                    rt.stopped.insert(script.to_string(), until);
                    Some(good)
                } else {
                    None
                }
            };
            let place = at.clone().or_else(|| frames.first().cloned()).unwrap_or_default();
            let rest = match stop {
                None => 0.0,
                Some(false) => (OVERRUN_REST / TICK_HZ as u64) as f64,
                Some(true) => -1.0,
            };
            self.rt.borrow_mut().overrun_news.push((script.to_string(), place, rest));
            self.start_clock(self.budget);
            let ms = self.budget / 1_000_000;
            let secs = OVERRUN_WINDOW / TICK_HZ as u64;
            let rest_s = OVERRUN_REST / TICK_HZ as u64;
            let mut m = if stop == Some(true) {
                format!(
                    "{} ran longer than {ms} ms in one tick again and again, also after resting (an endless loop?); it is stopped until the scripts reload",
                    chunk_name(script),
                )
            } else if stop == Some(false) {
                format!(
                    "{} ran longer than {ms} ms in one tick {OVERRUN_STOP} times within {secs} seconds; it rests for {rest_s} seconds and then runs again (resting {OVERRUN_RESTS} times within {} seconds stops it for good)",
                    chunk_name(script),
                    OVERRUN_GIVE_UP / TICK_HZ as u64,
                )
            } else {
                format!(
                    "warning: {} ran longer than {ms} ms in one tick, so this call was cut short (what it changed before that stays) and the game goes on; spread long work over several ticks (check game.time_left()). A script that does this {OVERRUN_STOP} times within {secs} seconds rests for {rest_s} seconds",
                    chunk_name(script),
                )
            };
            if let Some(w) = what {
                m += &format!("\n  while handling {w}");
            }
            if let Some(f) = at.as_ref().or(frames.first()) {
                m += &format!("\n  it was at {f}");
            }
            if stop.is_some() {
                self.report(ac, m);
            } else {
                log::warn!("script: {m}");
                ac.borrow_mut().log.push(LogLine::Info(m));
            }
        }
    }

    /// An error as several lines: `scripts/x.luau:3: message` in plain
    /// words, then what was handled, the source line, a hint and the
    /// game-script traceback.
    fn render(&self, head: &str, frames: &[String], what: Option<&str>) -> String {
        // "scripts/NAME.luau:LINE: body"
        let at = head.strip_prefix("scripts/").and_then(|r| {
            let (name, rest) = r.split_once(".luau:")?;
            let (line, body) = rest.split_once(':')?;
            Some((name, line.trim().parse::<usize>().ok()?, body.trim()))
        });
        let Some((name, line, body)) = at else {
            let mut out = head.to_string();
            if let Some(w) = what {
                out += &format!("\n  while handling {w}");
            }
            return out;
        };
        let src = self.sources.get(name).and_then(|s| s.lines().nth(line.saturating_sub(1)));
        let (plain, hint) = trace::explain(body, src);
        let mut out = format!("scripts/{name}.luau:{line}: {plain}");
        if let Some(w) = what {
            out += &format!("\n  while handling {w}");
        }
        if let Some(l) = src {
            out += &format!("\n  line {line}: {}", l.trim());
        }
        if let Some(h) = hint {
            out += &format!("\n  hint: {h}");
        }
        if !frames.is_empty() {
            out += "\n  traceback (game scripts, innermost first):";
            for f in frames.iter().take(trace::MAX_FRAMES) {
                out += &format!("\n    {f}");
            }
        }
        out
    }

    /// A script's own table of globals: what it can name.
    fn names_for(&self) -> mlua::Result<Table> {
        let env = self.lua.create_table()?;
        env.raw_set("game", self.game.clone())?;
        env.raw_set("math", self.math.clone())?;
        env.raw_set("print", self.print.clone())?;
        env.raw_set("require", self.require.clone())?;
        let mt = self.lua.create_table()?;
        mt.raw_set("__index", self.lua.globals())?;
        env.set_metatable(Some(mt))?;
        Ok(env)
    }

    /// Run code beside a script, seeing its variables (see [`crate::peek`]).
    fn eval_in(&self, q: &EvalAsk) -> Result<Eval, String> {
        let me = match q.entity {
            None => None,
            Some(id) => {
                let rt = self.rt.borrow();
                let i = rt.instances.get(&id).ok_or(format!("entity {id} has no script running"))?;
                Some((i.script.clone(), i.me.clone()))
            }
        };
        let running: Vec<String> = {
            let rt = self.rt.borrow();
            let mut v: Vec<String> = rt.envs.keys().cloned().collect();
            v.sort();
            v
        };
        let script = match (&q.script, &me) {
            (Some(s), _) => s.clone(),
            (None, Some((s, _))) => s.clone(),
            (None, None) if running.iter().any(|s| s == "main") => "main".into(),
            (None, None) => running
                .iter()
                .find(|s| !s.starts_with(crate::kit::PREFIX))
                .cloned()
                .ok_or("no script is running")?,
        };
        let Some(env) = self.rt.borrow().envs.get(&script).cloned() else {
            return Err(format!("no script '{script}' is running (running: {})", running.join(", ")));
        };
        let roots: Vec<Function> = {
            let rt = self.rt.borrow();
            let mut v: Vec<Function> = rt.handlers.iter().filter(|h| h.0 == script).map(|h| h.2.clone()).collect();
            v.extend(rt.timers.values().filter(|t| t.script == script).map(|t| t.f.clone()));
            match rt.modules.get(&script) {
                Some(Module::Done(Value::Table(t))) => v.extend(crate::peek::functions(t)),
                Some(Module::Done(Value::Function(f))) => v.push(f.clone()),
                _ => {}
            }
            v.extend(crate::peek::functions(&env));
            v
        };
        let vars = crate::peek::variables(&self.lua, &chunk_name(&script), roots);
        let code = q.code.trim();
        if code.is_empty() {
            let seen = vars
                .iter()
                .map(|v| (v.name.clone(), v.get(&self.lua)))
                .filter(|(_, v)| !matches!(v, Value::Function(_)))
                .map(|(n, v)| {
                    let mut text = crate::peek::write_out(&v);
                    if text.chars().count() > 200 {
                        text = text.chars().take(200).collect::<String>() + "...";
                    }
                    (n, text)
                })
                .collect();
            return Ok(Eval {
                script,
                values: Vec::new(),
                variables: seen,
            });
        }
        let source = self.sources.get(&script).cloned().unwrap_or_default();
        let env = crate::peek::environment(&self.lua, vars, me.map(|m| m.1), env, source).map_err(|e| describe(&e))?;
        let load = |src: String| {
            self.lua
                .load(src)
                .set_name("=your code")
                .set_environment(env.clone())
                .into_function()
        };
        // An expression gives its value; anything else runs as it is.
        let f = load(format!("return {code}"))
            .or_else(|_| load(code.to_string()))
            .map_err(|e| describe(&e))?;
        let before = std::mem::replace(&mut self.rt.borrow_mut().current, script.clone());
        let r = f.call::<mlua::MultiValue>(());
        self.rt.borrow_mut().current = before;
        let r = r.map_err(|e| describe(&e))?;
        Ok(Eval {
            script,
            values: r.iter().map(crate::peek::write_out).collect(),
            variables: Default::default(),
        })
    }

    /// Run a script file once and keep what it returned.
    fn load_module(&self, name: &str) -> mlua::Result<Value> {
        match self.rt.borrow().modules.get(name) {
            Some(Module::Done(v)) => return Ok(v.clone()),
            Some(Module::Loading) => return Err(rt_err(format!("require loop: '{name}' requires itself through others"))),
            None => {}
        }
        // The project's own script wins; kit behaviours are built in.
        let src = match self.sources.get(name) {
            Some(s) => s.as_str(),
            None => crate::kit::source(name)
                .filter(|_| name.starts_with(crate::kit::PREFIX))
                .ok_or_else(|| {
                    if name.starts_with(crate::kit::PREFIX) {
                        rt_err(format!(
                            "there is no kit script '{name}' (the kit has: {})",
                            crate::kit::names().join(", ")
                        ))
                    } else {
                        rt_err(format!("there is no script '{name}' (scripts/{name}.luau)"))
                    }
                })?,
        };
        let env = self.names_for()?;
        self.rt.borrow_mut().envs.insert(name.to_string(), env.clone());
        let f = self
            .lua
            .load(src)
            // Keeps the names of locals, for `eval`.
            .set_compiler(mlua::chunk::Compiler::new().set_debug_level(2))
            .set_name(format!("={}", chunk_name(name)))
            .set_environment(env)
            .into_function()?;
        let before = std::mem::replace(&mut self.rt.borrow_mut().current, name.to_string());
        self.rt.borrow_mut().modules.insert(name.to_string(), Module::Loading);
        let r = f.call::<Value>(());
        let mut rt = self.rt.borrow_mut();
        rt.current = before;
        match r {
            Ok(v) => {
                rt.modules.insert(name.to_string(), Module::Done(v.clone()));
                Ok(v)
            }
            Err(e) => {
                rt.modules.insert(name.to_string(), Module::Done(Value::Nil));
                Err(e)
            }
        }
    }

    /// After script code ran: start the behaviours of entities it spawned,
    /// so the next code sees them (`enemy.count()` right after a spawner
    /// made enemies counts them).
    fn settle(&self, ac: &RefCell<&mut CoreAccess<'_>>) {
        let spawned = std::mem::take(&mut self.rt.borrow_mut().spawned);
        if spawned {
            self.sync_instances(ac);
        }
    }

    /// Make instances for entities that name a script, and drop those of
    /// entities that are gone.
    fn sync_instances(&self, ac: &RefCell<&mut CoreAccess<'_>>) {
        let wanted: Vec<(u32, String, String, String)> = ac
            .borrow()
            .sim
            .entities
            .values()
            .filter_map(|e| Some((e.id.0, e.script.clone()?, e.name.clone(), e.kind.clone())))
            .filter(|e| !e.1.is_empty())
            .collect();
        let gone: Vec<u32> = {
            let rt = self.rt.borrow();
            let ids: std::collections::HashSet<u32> = wanted.iter().map(|w| w.0).collect();
            rt.instances.keys().filter(|id| !ids.contains(id)).copied().collect()
        };
        for id in gone {
            let Some(inst) = self.rt.borrow_mut().instances.remove(&id) else {
                continue;
            };
            if let Ok(Some(f)) = inst.methods.get::<Option<Function>>("removed") {
                self.call(ac, &inst.script, &f, inst.me.clone(), &format!("removed(self) of entity {id}"));
            }
        }
        for (id, script, name, kind) in wanted {
            if self.rt.borrow().instances.get(&id).is_some_and(|i| i.script == script) {
                continue;
            }
            let methods = match self.load_module(&script) {
                Ok(Value::Table(t)) => t,
                Ok(_) => {
                    self.report(
                        ac,
                        format!(
                            "entity {id} ({kind} '{name}') uses script '{script}', but scripts/{script}.luau does not return a table of methods"
                        ),
                    );
                    continue;
                }
                Err(e) => {
                    self.report(ac, format!("entity {id} uses script '{script}': {}", describe(&e)));
                    continue;
                }
            };
            let made = (|| -> mlua::Result<Table> {
                let me = self.lua.create_table()?;
                me.raw_set("id", id)?;
                me.raw_set("name", name.as_str())?;
                me.raw_set("kind", kind.as_str())?;
                let mt = self.lua.create_table()?;
                mt.raw_set("__index", methods.clone())?;
                me.set_metatable(Some(mt))?;
                Ok(me)
            })();
            let me = match made {
                Ok(m) => m,
                Err(e) => {
                    self.report(ac, describe(&e));
                    continue;
                }
            };
            self.rt.borrow_mut().instances.insert(
                id,
                Instance {
                    script: script.clone(),
                    me: me.clone(),
                    methods: methods.clone(),
                },
            );
            if let Ok(Some(f)) = methods.get::<Option<Function>>("init") {
                self.call(ac, &script, &f, me, &format!("init(self) of entity {id} ({kind} '{name}')"));
            }
        }
    }

    fn method(&self, id: u32, name: &str) -> Option<(String, Function, Table)> {
        let rt = self.rt.borrow();
        let i = rt.instances.get(&id)?;
        let f = i.methods.get::<Option<Function>>(name).ok()??;
        Some((i.script.clone(), f, i.me.clone()))
    }

    fn handlers(&self, event: &str) -> Vec<(String, Function)> {
        self.rt
            .borrow()
            .handlers
            .iter()
            .filter(|h| h.1 == event)
            .map(|h| (h.0.clone(), h.2.clone()))
            .collect()
    }

    fn dispatch(&self, ac: &RefCell<&mut CoreAccess<'_>>, events: &[SimEvent]) {
        for ev in events {
            match ev {
                SimEvent::PlayerJoined { entity, name, .. } => {
                    for (s, f) in self.handlers("join") {
                        self.call(ac, &s, &f, (entity.0, name.as_str()), &format!("'join' of player '{name}'"));
                    }
                }
                SimEvent::PlayerLeft { entity, name, .. } => {
                    for (s, f) in self.handlers("leave") {
                        self.call(ac, &s, &f, (entity.0, name.as_str()), &format!("'leave' of player '{name}'"));
                    }
                }
                SimEvent::BrokeOff { entity, voxels } => {
                    for (s, f) in self.handlers("break") {
                        self.call(ac, &s, &f, (entity.0, *voxels), "'break'");
                    }
                }
                SimEvent::Collapse {
                    entity,
                    name,
                    min,
                    max,
                    by,
                    down,
                } => {
                    let info = |lua: &Lua| -> mlua::Result<Table> {
                        let t = lua.create_table()?;
                        t.raw_set("id", entity.0)?;
                        t.raw_set("name", name.as_str())?;
                        t.raw_set("min", pos_table(lua, *min)?)?;
                        t.raw_set("max", pos_table(lua, *max)?)?;
                        t.raw_set("by", by.map(|b| b.0))?;
                        t.raw_set("down", *down)?;
                        Ok(t)
                    };
                    for (s, f) in self.handlers("collapse") {
                        match info(&self.lua) {
                            Ok(t) => self.call(ac, &s, &f, t, &format!("'collapse' of '{name}'")),
                            Err(e) => self.failed(ac, &s, &e),
                        }
                    }
                }
                SimEvent::Broken {
                    entity,
                    name,
                    pos,
                    by,
                    pieces,
                    gone,
                } => {
                    let info = |lua: &Lua| -> mlua::Result<Table> {
                        let t = lua.create_table()?;
                        t.raw_set("id", entity.0)?;
                        t.raw_set("name", name.as_str())?;
                        t.raw_set("pos", pos_table(lua, *pos)?)?;
                        t.raw_set("by", by.map(|b| b.0))?;
                        t.raw_set("pieces", *pieces)?;
                        t.raw_set("gone", *gone)?;
                        Ok(t)
                    };
                    for (s, f) in self.handlers("broken") {
                        match info(&self.lua) {
                            Ok(t) => self.call(ac, &s, &f, t, &format!("'broken' of '{name}'")),
                            Err(e) => self.failed(ac, &s, &e),
                        }
                    }
                }
                SimEvent::JointBroke { joint, name, a, b, pos } => {
                    let info = |lua: &Lua| -> mlua::Result<Table> {
                        let t = lua.create_table()?;
                        t.raw_set("id", *joint)?;
                        t.raw_set("name", name.as_str())?;
                        t.raw_set("a", a.0)?;
                        t.raw_set("b", b.map(|b| b.0))?;
                        t.raw_set("pos", pos_table(lua, *pos)?)?;
                        Ok(t)
                    };
                    for (s, f) in self.handlers("joint_broke") {
                        match info(&self.lua) {
                            Ok(t) => self.call(ac, &s, &f, t, &format!("'joint_broke' of '{name}'")),
                            Err(e) => self.failed(ac, &s, &e),
                        }
                    }
                }
                SimEvent::Impact { entity, speed } => {
                    for (s, f) in self.handlers("impact") {
                        self.call(ac, &s, &f, (entity.0, *speed), "'impact'");
                    }
                }
                SimEvent::GotUp { entity } => {
                    for (s, f) in self.handlers("got_up") {
                        self.call(ac, &s, &f, entity.0, "'got_up'");
                    }
                }
                SimEvent::RunInto { entity, by, speed } => {
                    for (s, f) in self.handlers("run_into") {
                        self.call(ac, &s, &f, (entity.0, by.0, *speed), "'run_into'");
                    }
                }
                SimEvent::FellOut { .. } => {}
                SimEvent::Action { entity, which, aim, from } => self.on_action(ac, *entity, *which, *aim, *from),
                SimEvent::Pointer { entity, pointer } => self.on_pointer(ac, *entity, pointer),
                SimEvent::Control { entity, name, down } => {
                    for (s, f) in self.handlers("control") {
                        self.call(ac, &s, &f, (entity.0, name.as_str(), *down), &format!("'control' {name}"));
                    }
                }
                SimEvent::Device { entity, device } => {
                    for (s, f) in self.handlers("device") {
                        self.call(ac, &s, &f, (entity.0, device.as_str()), "'device'");
                    }
                }
                SimEvent::ProjectileHit {
                    projectile,
                    owner,
                    target,
                    pos,
                    normal,
                    damage,
                    explode,
                    ..
                } => self.on_projectile_hit(ac, *projectile, *owner, *target, *pos, *normal, *damage, *explode),
                SimEvent::Track { .. } => {}
                SimEvent::JoinFailed {
                    entity,
                    address,
                    trouble,
                    reason,
                } => {
                    for (s, f) in self.handlers("join_failed") {
                        self.call(
                            ac,
                            &s,
                            &f,
                            (entity.0, trouble.as_str(), reason.as_str(), address.as_str()),
                            "'join_failed'",
                        );
                    }
                }
                SimEvent::Chat { entity, text } => {
                    for (s, f) in self.handlers("chat") {
                        self.call(ac, &s, &f, (entity.0, text.as_str()), "'chat'");
                    }
                }
                SimEvent::UiClick {
                    entity,
                    screen,
                    element,
                    button,
                    shift,
                } => {
                    for (s, f) in self.handlers("ui_click") {
                        self.call(
                            ac,
                            &s,
                            &f,
                            (entity.0, element.as_str(), screen.as_str(), button.as_str(), *shift),
                            &format!("'ui_click' on '{element}' of screen '{screen}'"),
                        );
                    }
                }
                SimEvent::UiInput {
                    entity,
                    screen,
                    element,
                    text,
                } => {
                    for (s, f) in self.handlers("ui_input") {
                        self.call(
                            ac,
                            &s,
                            &f,
                            (entity.0, element.as_str(), text.as_str(), screen.as_str()),
                            &format!("'ui_input' on '{element}' of screen '{screen}'"),
                        );
                    }
                }
                SimEvent::DialogueChoice {
                    entity,
                    dialogue,
                    node,
                    choice,
                } => {
                    for (s, f) in self.handlers("choice") {
                        self.call(
                            ac,
                            &s,
                            &f,
                            (entity.0, dialogue.as_str(), node.as_str(), *choice),
                            &format!("'choice' {choice} at '{node}' of dialogue '{dialogue}'"),
                        );
                    }
                }
                SimEvent::DialogueEnd { entity, dialogue } => {
                    for (s, f) in self.handlers("talk_end") {
                        self.call(
                            ac,
                            &s,
                            &f,
                            (entity.0, dialogue.as_str()),
                            &format!("'talk_end' of dialogue '{dialogue}'"),
                        );
                    }
                }
                SimEvent::Arrived { entity }
                | SimEvent::Stuck { entity }
                | SimEvent::NoWay { entity }
                | SimEvent::EnterWater { entity }
                | SimEvent::LeaveWater { entity } => {
                    let event = match ev {
                        SimEvent::Arrived { .. } => "arrive",
                        SimEvent::Stuck { .. } => "stuck",
                        SimEvent::NoWay { .. } => "no_way",
                        SimEvent::EnterWater { .. } => "enter_water",
                        _ => "leave_water",
                    };
                    if let Some((s, f, me)) = self.method(entity.0, event) {
                        self.call(ac, &s, &f, me, &format!("{event}(self) of entity {}", entity.0));
                    }
                    for (s, f) in self.handlers(event) {
                        self.call(ac, &s, &f, entity.0, &format!("'{event}' of entity {}", entity.0));
                    }
                }
                SimEvent::TriggerEnter {
                    trigger,
                    trigger_name,
                    entity,
                }
                | SimEvent::TriggerLeave {
                    trigger,
                    trigger_name,
                    entity,
                } => {
                    let (event, method) = match ev {
                        SimEvent::TriggerEnter { .. } => ("enter", "enter"),
                        _ => ("exit", "exit"),
                    };
                    if let Some((s, f, me)) = self.method(trigger.0, method) {
                        let what = format!("{method}(self, who) of trigger '{trigger_name}'");
                        self.call(ac, &s, &f, (me, entity.0), &what);
                    }
                    for (s, f) in self.handlers(event) {
                        let what = format!("'{event}' for trigger '{trigger_name}'");
                        self.call(ac, &s, &f, (trigger.0, entity.0, trigger_name.as_str()), &what);
                    }
                }
            }
        }
    }

    /// "clip_event": the moments (`event 0.4 hit hand_r` in Kata) that the
    /// clips scripts play went past since the last tick.
    fn clip_moments(&self, ac: &RefCell<&mut CoreAccess<'_>>) {
        let handlers = self.handlers("clip_event");
        let mut before = std::mem::take(&mut self.rt.borrow_mut().clips);
        if handlers.is_empty() {
            return;
        }
        let mut now = HashMap::new();
        let mut news: Vec<(u32, String, voxel_anim::ClipEvent)> = Vec::new();
        {
            let a = ac.borrow();
            let tick = a.sim.tick;
            let mut look = |id: u32, rig: &str, clip: &str, from: f64, to: f64| {
                if let Some(c) = a.session.rig_shared(rig).ok().as_ref().and_then(|r| r.clips.get(clip)) {
                    news.extend(c.passed(from, to).into_iter().map(|e| (id, clip.to_string(), e.clone())));
                }
            };
            for (id, e) in &a.sim.entities {
                let Some(rig) = &e.rig else { continue };
                let was = before.remove(&id.0);
                let same = was
                    .as_ref()
                    .filter(|w| e.anim.as_ref().is_some_and(|n| n.start == w.0.start && n.clip == w.0.clip));
                // One that ended by itself in this tick went to its end.
                if let (None, Some((w, t))) = (same, &was)
                    && let (Some(end), Some(until)) = (w.end, w.until)
                    && until <= tick
                {
                    look(id.0, rig, &w.clip, *t, end);
                }
                if let Some(n) = &e.anim {
                    let to = n.time(tick);
                    // Its first moment counts, also at 0 s.
                    let from = same.map_or_else(|| n.at.filter(|_| n.since() == n.start).unwrap_or(0.0) - 1e-9, |w| w.1);
                    look(id.0, rig, &n.clip, from, to);
                    now.insert(id.0, (n.clone(), to));
                }
            }
        }
        self.rt.borrow_mut().clips = now;
        news.sort_by(|a, b| (a.0, a.2.t).partial_cmp(&(b.0, b.2.t)).unwrap_or(std::cmp::Ordering::Equal));
        for (id, clip, e) in news {
            for (s, f) in &handlers {
                self.call(
                    ac,
                    s,
                    f,
                    (id, e.name.as_str(), e.part.as_deref(), clip.as_str()),
                    &format!("'clip_event' {} of clip '{clip}'", e.name),
                );
                self.settle(ac);
            }
        }
    }

    fn run_tick(&self, ac: &RefCell<&mut CoreAccess<'_>>, events: &[SimEvent]) {
        let mut events = events.to_vec();
        if !std::mem::replace(&mut self.rt.borrow_mut().started, true) {
            // Kit scripts load when something requires or uses them.
            // A script with a `-- world:` line starts only in the worlds
            // it names; elsewhere it runs if an entity uses it.
            let world = ac.borrow().session.world_name().ok();
            let mut skipped = Vec::new();
            for name in self.names.iter().filter(|n| !n.starts_with(crate::kit::PREFIX)) {
                if let (Some(w), Some(src)) = (&world, self.sources.get(name))
                    && !crate::starts_in(src, w)
                {
                    skipped.push(name.as_str());
                    continue;
                }
                if let Err(e) = self.load_module(name) {
                    self.failed(ac, name, &e);
                }
            }
            // Say what was left out (not the ones entities here use
            // or other scripts require).
            skipped.retain(|n| {
                !self.rt.borrow().modules.contains_key(*n) && !ac.borrow().sim.entities.values().any(|e| e.script.as_deref() == Some(*n))
            });
            if let (Some(w), false) = (&world, skipped.is_empty()) {
                ac.borrow_mut().log.push(LogLine::Info(format!(
                    "not started in world '{w}' (their `-- world:` line names other worlds, and no entity here uses them): {}",
                    skipped.join(", ")
                )));
            }
            // A game with quest files gets the quest behaviour by itself.
            let has_quests = ac.borrow().session.quest_list().is_ok_and(|l| !l.is_empty());
            if has_quests && let Err(e) = self.load_module("kit/quests") {
                self.failed(ac, "kit/quests", &e);
            }
            // Players already in the game join again for fresh scripts.
            let already: Vec<SimEvent> = {
                let a = ac.borrow();
                let mut v: Vec<SimEvent> = a
                    .sim
                    .players
                    .values()
                    .filter(|p| {
                        !events
                            .iter()
                            .any(|e| matches!(e, SimEvent::PlayerJoined { player, .. } if *player == p.id))
                    })
                    .map(|p| SimEvent::PlayerJoined {
                        player: p.id,
                        entity: p.entity,
                        name: p.name.clone(),
                    })
                    .collect();
                v.sort_by_key(|e| match e {
                    SimEvent::PlayerJoined { entity, .. } => entity.0,
                    _ => 0,
                });
                v
            };
            events.splice(0..0, already);
        }
        self.sync_instances(ac);
        self.dispatch(ac, &events);
        self.sync_instances(ac);
        // Scripts that ran out of time last tick: games hear it (to save,
        // or to do less).
        let news = std::mem::take(&mut self.rt.borrow_mut().overrun_news);
        for (script, at, rest) in news {
            for (s, f) in self.handlers("overrun") {
                self.call(ac, &s, &f, (script.clone(), at.clone(), rest), "'overrun'");
                self.settle(ac);
            }
        }
        // Paused (game.pause): only what players did is handled; behaviours,
        // 'tick' handlers and timers wait with the clock.
        if *ac.borrow().paused {
            self.deliver_asks(ac);
            return;
        }
        self.clip_moments(ac);
        // Per-tick methods and handlers.
        let tickers: Vec<(u32, String, Function, Table)> = {
            let rt = self.rt.borrow();
            rt.instances
                .iter()
                .filter_map(|(id, i)| {
                    Some((
                        *id,
                        i.script.clone(),
                        i.methods.get::<Option<Function>>("tick").ok()??,
                        i.me.clone(),
                    ))
                })
                .collect()
        };
        for (id, s, f, me) in tickers {
            // In slow motion an entity's script sees less time go by.
            let dt = DT * ac.borrow().sim.entities.get(&EntityId(id)).and_then(|e| e.slow).unwrap_or(1.0);
            self.call(ac, &s, &f, (me, dt), "tick(self, dt)");
            self.settle(ac);
        }
        for (s, f) in self.handlers("tick") {
            self.call(ac, &s, &f, DT, "'tick'");
            self.settle(ac);
        }
        self.deliver_asks(ac);
        // Timers due now, in id order.
        let now = ac.borrow().sim.tick;
        let due: Vec<u64> = self.rt.borrow().timers.iter().filter(|t| t.1.due <= now).map(|t| *t.0).collect();
        for id in due {
            let (s, f) = {
                let mut rt = self.rt.borrow_mut();
                let Some(t) = rt.timers.get_mut(&id) else { continue };
                let sf = (t.script.clone(), t.f.clone());
                if t.every > 0 {
                    t.due = now + t.every;
                } else {
                    rt.timers.remove(&id);
                }
                sf
            };
            self.call(ac, &s, &f, (), "a timer (game.after/game.every)");
            self.settle(ac);
        }
        self.run_works(ac);
        self.sync_instances(ac);
    }

    /// Each long work (`game.work`) goes on for its share of this tick, as
    /// far as the tick's script time allows, in the order they began.
    fn run_works(&self, ac: &RefCell<&mut CoreAccess<'_>>) {
        let ids: Vec<u64> = self.rt.borrow().works.keys().copied().collect();
        for id in ids {
            let left = self.clock.left(self.now_ns());
            // Leave a little of the tick for what comes after.
            if left < 2_000_000 {
                break;
            }
            let (script, thread, share) = {
                let rt = self.rt.borrow();
                let Some(w) = rt.works.get(&id) else { continue };
                (w.script.clone(), w.thread.clone(), w.share)
            };
            if self.rt.borrow().stopped.contains_key(&script) {
                continue;
            }
            self.rt.borrow_mut().current = script.clone();
            let t0 = self.epoch.elapsed().as_nanos() as u64;
            *self.running.lock().unwrap() = Some((thread.clone(), t0 + share.min(left - 1_000_000)));
            let r = thread.resume::<()>(());
            *self.running.lock().unwrap() = None;
            {
                let ns = self.epoch.elapsed().as_nanos() as u64 - t0;
                let mut rt = self.rt.borrow_mut();
                let e = rt.profile.entry((script.clone(), "game.work".into())).or_default();
                e.0 += 1;
                e.1 += ns;
                e.2 = e.2.max(ns);
            }
            let finished = !matches!(thread.status(), mlua::thread::ThreadStatus::Resumable);
            if finished {
                self.rt.borrow_mut().works.remove(&id);
            }
            if let Err(e) = r {
                self.rt.borrow_mut().works.remove(&id);
                self.failed(ac, &script, &e);
            }
            if self.timeout_at.lock().unwrap().is_some() {
                self.overran(ac, &script, &[], Some("game.work"));
            }
            self.settle(ac);
        }
    }
}

impl voxel_net::core::GameRules for ScriptRules {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        // No project scripts: still run, for entities that use kit behaviours.
        if self.names.is_empty()
            && !self.rt.borrow().started
            && !core.sim.entities.values().any(|e| e.script.is_some())
            && !*self
                .has_quests
                .get_or_init(|| core.session.quest_list().is_ok_and(|l| !l.is_empty()))
        {
            return;
        }
        {
            let mut rt = self.rt.borrow_mut();
            rt.edits = 0;
            rt.paths = 0;
            rt.tick_errors.clear();
        }
        let ac = RefCell::new(core);
        let tick_t0 = Instant::now();
        // Loading the scripts and building the level happens once.
        let first = !self.rt.borrow().started;
        self.start_clock(if first { self.budget * FIRST_TICK } else { self.budget });
        let this = &*self;
        let r = this.lua.scope(|scope| {
            bind(scope, this, &ac)?;
            this.run_tick(&ac, events);
            Ok(())
        });
        self.clock.stop();
        if let Err(e) = r {
            let msg = describe(&e);
            ac.borrow_mut().log.push(LogLine::Error(format!("scripting: {msg}")));
        }
        let ns = tick_t0.elapsed().as_nanos() as u64;
        let p = &mut self.rt.borrow_mut().profile_ticks;
        p.0 += 1;
        p.1 += ns;
        p.2 = p.2.max(ns);
    }

    fn profile(&self) -> voxel_net::core::Profile {
        let rt = self.rt.borrow();
        let ms = |ns: u64| ns as f64 / 1e6;
        let all: u64 = rt.profile.values().map(|v| v.1).sum();
        let mut lines: Vec<voxel_net::core::ProfileLine> = rt
            .profile
            .iter()
            .map(|((script, what), (calls, total, max))| voxel_net::core::ProfileLine {
                script: script.clone(),
                what: what.clone(),
                calls: *calls,
                total_ms: ms(*total),
                average_ms: ms(*total) / (*calls).max(1) as f64,
                max_ms: ms(*max),
                share: if all == 0 { 0.0 } else { *total as f64 / all as f64 },
            })
            .collect();
        lines.sort_by(|a, b| b.total_ms.total_cmp(&a.total_ms));
        let (ticks, total, worst) = rt.profile_ticks;
        voxel_net::core::Profile {
            ticks,
            total_ms: ms(total),
            worst_tick_ms: ms(worst),
            lines,
        }
    }

    fn profile_reset(&mut self) {
        let mut rt = self.rt.borrow_mut();
        rt.profile.clear();
        rt.profile_ticks = (0, 0, 0);
    }

    fn eval(&mut self, core: &mut CoreAccess<'_>, q: &EvalAsk) -> Result<Eval, String> {
        {
            let mut rt = self.rt.borrow_mut();
            rt.edits = 0;
            rt.paths = 0;
        }
        let ac = RefCell::new(core);
        self.start_clock(self.budget);
        let this = &*self;
        let r = this.lua.scope(|scope| {
            bind(scope, this, &ac)?;
            let r = this.eval_in(q);
            this.settle(&ac);
            Ok(r)
        });
        self.clock.stop();
        if self.timeout_at.lock().unwrap().take().is_some() {
            return Err(format!("the code ran longer than a tick's {TICK_BUDGET_MS} ms and was stopped"));
        }
        r.map_err(|e| describe(&e))?
    }
}

/// Bind every `game.*` function to this tick's server access.
fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    let rt = &this.rt;

    set(
        "on",
        scope.create_function(move |_, (event, f): (String, Function)| {
            if !EVENTS.contains(&event.as_str()) {
                return Err(rt_err(format!(
                    "game.on: unknown event '{event}'; events are {}",
                    EVENTS.join(", ")
                )));
            }
            let mut rt = rt.borrow_mut();
            let s = rt.current.clone();
            rt.handlers.push((s, event, f));
            Ok(())
        })?,
    )?;
    let timer = move |secs: f64, f: Function, repeat: bool| -> mlua::Result<u64> {
        if !(secs.is_finite() && (0.0..=1e6).contains(&secs)) {
            return Err(rt_err("seconds must be between 0 and 1000000"));
        }
        let ticks = ((secs * TICK_HZ as f64).round() as u64).max(1);
        let now = ac.borrow().sim.tick;
        let mut rt = rt.borrow_mut();
        rt.next_timer += 1;
        let id = rt.next_timer;
        let script = rt.current.clone();
        rt.timers.insert(
            id,
            Timer {
                script,
                due: now + ticks,
                every: if repeat { ticks } else { 0 },
                f,
            },
        );
        Ok(id)
    };
    set(
        "after",
        scope.create_function(move |_, (s, f): (f64, Function)| timer(s, f, false))?,
    )?;
    set("every", scope.create_function(move |_, (s, f): (f64, Function)| timer(s, f, true))?)?;
    set(
        "cancel",
        scope.create_function(move |_, id: u64| Ok(rt.borrow_mut().timers.remove(&id).is_some()))?,
    )?;
    set(
        "work",
        scope.create_function(move |lua, (f, opts): (Function, Option<Table>)| {
            const W: &str = "game.work";
            let mut ms = WORK_MS;
            for pair in opts.iter().flat_map(|o| o.pairs::<String, Value>()) {
                let (k, v) = pair?;
                match (k.as_str(), v) {
                    ("ms", Value::Integer(n)) => ms = n as f64,
                    ("ms", Value::Number(n)) => ms = n,
                    ("ms", _) => return Err(rt_err(format!("{W}: ms must be a number"))),
                    _ => return Err(rt_err(format!("{W}: unknown setting '{k}'; the setting is ms"))),
                }
            }
            if !(ms.is_finite() && (0.1..=TICK_BUDGET_MS as f64).contains(&ms)) {
                return Err(rt_err(format!("{W}: ms must be 0.1 to {TICK_BUDGET_MS}")));
            }
            let thread = lua.create_thread(f)?;
            let mut rt = rt.borrow_mut();
            rt.next_timer += 1;
            let id = rt.next_timer;
            let script = rt.current.clone();
            rt.works.insert(
                id,
                Work {
                    script,
                    thread,
                    share: (ms * 1e6) as u64,
                },
            );
            Ok(id)
        })?,
    )?;
    set(
        "working",
        scope.create_function(move |_, id: u64| Ok(rt.borrow().works.contains_key(&id)))?,
    )?;
    set(
        "stop_work",
        scope.create_function(move |_, id: u64| Ok(rt.borrow_mut().works.remove(&id).is_some()))?,
    )?;
    set("time", scope.create_function(move |_, ()| Ok(ac.borrow().sim.tick as f64 * DT))?)?;
    set("tick", scope.create_function(move |_, ()| Ok(ac.borrow().sim.tick))?)?;
    set(
        "random",
        scope.create_function(move |_, (a, b): (Option<i64>, Option<i64>)| {
            let r = {
                let mut rt = rt.borrow_mut();
                // xorshift64*
                let mut x = rt.rng;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                rt.rng = x;
                x.wrapping_mul(0x2545_F491_4F6C_DD1D)
            };
            let (lo, hi) = match (a, b) {
                (None, _) => return Ok(Value::Number((r >> 11) as f64 / (1u64 << 53) as f64)),
                (Some(n), None) => (1, n),
                (Some(a), Some(b)) => (a, b),
            };
            if hi < lo {
                return Err(rt_err(format!("game.random: empty range {lo}..{hi}")));
            }
            let span = (hi - lo) as u64 + 1;
            Ok(Value::Integer(lo + (r % span) as i64))
        })?,
    )?;
    set(
        "log",
        scope.create_function(move |_, args: MultiValue| {
            let parts: Vec<String> = args.iter().map(|v| v.to_string().unwrap_or_else(|_| "?".into())).collect();
            let text: String = parts.join(" ").chars().take(2000).collect();
            let s = rt.borrow().current.clone();
            ac.borrow_mut().log.push(LogLine::Info(format!("[{s}] {text}")));
            Ok(())
        })?,
    )?;
    let clip = |s: String| -> String { s.chars().filter(|c| !c.is_control() || *c == '\n').take(500).collect() };
    set(
        "broadcast",
        scope.create_function(move |_, text: String| {
            ac.borrow_mut().broadcast("game", &clip(text));
            Ok(())
        })?,
    )?;
    set(
        "tell",
        scope.create_function(move |_, (player, text): (u32, String)| {
            let mut a = ac.borrow_mut();
            let to: Vec<u64> = a.clients.iter().filter(|c| c.1.entity.0 == player).map(|c| *c.0).collect();
            for to in to {
                a.out.push(Outgoing {
                    to,
                    msg: ServerMsg::Message {
                        text: clip(text.clone()),
                        from: "game".into(),
                    },
                    blob: Vec::new(),
                });
            }
            Ok(())
        })?,
    )?;
    set(
        "hud",
        scope.create_function(move |lua, (player, text): (u32, Option<String>)| {
            // The game kit keeps its own line (health, score...) and the
            // game's scripts theirs, so neither wipes out the other: the
            // game's line shows first, the kit's under it.
            let from_kit = (1..6)
                .filter_map(|level| lua.inspect_stack(level, |d| d.source().short_src.map(|s| s.to_string()).unwrap_or_default()))
                .find(|src| src.starts_with("scripts/"))
                .is_some_and(|src| src.starts_with("scripts/kit/"));
            let text = text.map(clip).filter(|t| !t.is_empty());
            let shown = {
                let mut r = rt.borrow_mut();
                let lines = if from_kit { &mut r.hud_kit } else { &mut r.hud_game };
                match text {
                    Some(t) => lines.insert(player, t),
                    None => lines.remove(&player),
                };
                match (r.hud_game.get(&player), r.hud_kit.get(&player)) {
                    (Some(g), Some(k)) => Some(format!("{g}\n{k}")),
                    (Some(g), None) => Some(g.clone()),
                    (None, Some(k)) => Some(k.clone()),
                    (None, None) => None,
                }
            };
            ac.borrow_mut().set_hud(EntityId(player), shown);
            Ok(())
        })?,
    )?;
    set(
        "cutscene",
        scope.create_function(move |_, (player, name): (Option<u32>, String)| {
            ac.borrow_mut()
                .play_cutscene(player.map(EntityId), &name)
                .map_err(|e| rt_err(format!("game.cutscene: {e}")))
        })?,
    )?;
    set(
        "ui",
        scope.create_function(move |_, (player, screen): (Option<u32>, Option<String>)| {
            ac.borrow_mut()
                .ui_show(player.map(EntityId), screen.as_deref())
                .map_err(|e| rt_err(format!("game.ui: {e}")))
        })?,
    )?;
    set(
        "ui_set",
        scope.create_function(move |lua, (player, key, value): (Option<u32>, String, Value)| {
            let v = match value {
                Value::Nil => None,
                Value::Boolean(b) => Some(serde_json::Value::Bool(b)),
                Value::Integer(n) => Some(serde_json::json!(n)),
                Value::Number(n) if n.is_finite() => Some(serde_json::json!(n)),
                Value::String(s) => Some(serde_json::Value::String(s.to_str()?.to_string())),
                // A list (Glass repeats a thing for each entry), an entry
                // with fields, or what a slot shows.
                t @ Value::Table(_) => {
                    let options = mlua::serde::DeserializeOptions::new().encode_empty_tables_as_array(true);
                    let v: serde_json::Value = lua.from_value_with(t, options).map_err(|e| {
                        rt_err(format!(
                            "game.ui_set: tables hold numbers, text, true/false and more such tables: {e}"
                        ))
                    })?;
                    if v.get("icon").is_some() {
                        serde_json::from_value::<voxel_ui::SlotItem>(v.clone())
                            .map_err(|e| rt_err(format!("game.ui_set: a slot's table is {{icon, count, left, tip, on, dim}}: {e}")))?;
                    }
                    Some(v)
                }
                _ => return Err(rt_err("game.ui_set: values are numbers, text, true/false, tables or nil")),
            };
            ac.borrow_mut()
                .ui_set(player.map(EntityId), &key, v)
                .map_err(|e| rt_err(format!("game.ui_set: {e}")))
        })?,
    )?;
    set(
        "talk",
        scope.create_function(move |_, (player, name, start): (u32, String, Option<String>)| {
            ac.borrow_mut()
                .talk(EntityId(player), &name, start.as_deref())
                .map_err(|e| rt_err(format!("game.talk: {e}")))
        })?,
    )?;
    set(
        "quest_info",
        scope.create_function(move |lua, name: String| {
            let Some(q) = ac.borrow().quest(&name) else {
                return Ok(Value::Nil);
            };
            let mut v = serde_json::to_value(&q).map_err(|e| rt_err(e.to_string()))?;
            // What scripts need of each step without knowing the defaults.
            if let Some(steps) = v.get_mut("steps").and_then(|s| s.as_array_mut()) {
                for (s, step) in steps.iter_mut().zip(&q.steps) {
                    s["line"] = step.line().into();
                    s["need"] = step.need().into();
                }
            }
            lua.to_value(&v)
        })?,
    )?;
    set(
        "quest_list",
        scope.create_function(move |lua, ()| {
            let names: Vec<String> = ac
                .borrow()
                .session
                .quest_list()
                .map(|l| l.into_iter().map(|q| q.name).collect())
                .unwrap_or_default();
            lua.create_sequence_from(names)
        })?,
    )?;
    set(
        "end_talk",
        scope.create_function(move |_, player: u32| Ok(ac.borrow_mut().end_talk(EntityId(player))))?,
    )?;
    set(
        "away",
        scope.create_function(move |_, player: u32| Ok(ac.borrow().player_data(EntityId(player)).and_then(|d| d.away)))?,
    )?;
    set("now", scope.create_function(move |_, ()| Ok(ac.borrow().now))?)?;
    set(
        "date",
        scope.create_function(move |lua, t: Value| {
            use voxel_net::calendar;
            let t = match t {
                Value::Nil => Some(ac.borrow().now),
                Value::Integer(i) => Some(i as f64),
                Value::Number(n) => Some(n),
                Value::String(s) => calendar::parse(&s.to_string_lossy()),
                _ => None,
            };
            let Some(t) = t.filter(|t| t.is_finite() && t.abs() < 1e13) else {
                return Err(rt_err(
                    "game.date: seconds since 1970 (UTC), as game.now gives, or text like \"2026-12-27T23:59:00Z\"",
                ));
            };
            let d = calendar::Date::of(t);
            let out = lua.create_table()?;
            out.set("year", d.year)?;
            out.set("month", d.month)?;
            out.set("day", d.day)?;
            out.set("hour", d.hour)?;
            out.set("minute", d.minute)?;
            out.set("second", d.second)?;
            out.set("weekday", d.weekday)?;
            out.set("yearday", d.yearday)?;
            out.set("week", d.week)?;
            out.set("week_year", d.week_year)?;
            out.set("week_start", d.week_start)?;
            out.set("day_start", d.day_start)?;
            out.set("time", t)?;
            Ok(out)
        })?,
    )?;
    set(
        "data",
        scope.create_function(move |lua, (player, key): (u32, String)| {
            let a = ac.borrow();
            match a.player_data(EntityId(player)).and_then(|d| d.data.get(&key)) {
                Some(v) => lua.to_value(v),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    set(
        "set_data",
        scope.create_function(move |lua, (player, key, value): (u32, String, Value)| {
            let v = saved_value(lua, "game.set_data", value)?;
            ac.borrow_mut()
                .data_set(EntityId(player), &key, v)
                .map_err(|e| rt_err(format!("game.set_data: {e}")))
        })?,
    )?;
    set(
        "world_data",
        scope.create_function(move |lua, key: String| match ac.borrow().world_values.data.get(&key) {
            Some(v) => lua.to_value(v),
            None => Ok(Value::Nil),
        })?,
    )?;
    set(
        "set_world_data",
        scope.create_function(move |lua, (key, value): (String, Value)| {
            let v = saved_value(lua, "game.set_world_data", value)?;
            ac.borrow_mut()
                .world_values
                .set(&key, v)
                .map(|_| ())
                .map_err(|e| rt_err(format!("game.set_world_data: {e}")))
        })?,
    )?;
    set(
        "world_data_keys",
        scope.create_function(move |_, prefix: Option<String>| {
            let a = ac.borrow();
            let p = prefix.unwrap_or_default();
            Ok(a.world_values
                .data
                .keys()
                .filter(|k| k.starts_with(&p))
                .cloned()
                .collect::<Vec<_>>())
        })?,
    )?;
    let item_count = |f: &str, n: Option<f64>| -> mlua::Result<u32> {
        match n {
            None => Ok(1),
            Some(n) if n.is_finite() && n >= 0.0 && n.fract() == 0.0 && n <= 1e9 => Ok(n as u32),
            Some(_) => Err(rt_err(format!("game.{f}: count must be a whole number from 0 to 1000000000"))),
        }
    };
    set(
        "give",
        scope.create_function(move |_, (player, item, count): (u32, String, Option<f64>)| {
            let n = item_count("give", count)?;
            ac.borrow_mut()
                .give(EntityId(player), &item, n)
                .map_err(|e| rt_err(format!("game.give: {e}")))
        })?,
    )?;
    set(
        "take",
        scope.create_function(move |_, (player, item, count): (u32, String, Option<f64>)| {
            let n = item_count("take", count)?;
            ac.borrow_mut()
                .take(EntityId(player), &item, n)
                .map_err(|e| rt_err(format!("game.take: {e}")))
        })?,
    )?;
    set(
        "count",
        scope.create_function(move |_, (player, item): (u32, String)| {
            Ok(ac.borrow().player_data(EntityId(player)).map_or(0, |d| d.count(&item)))
        })?,
    )?;
    set(
        "items",
        scope.create_function(move |lua, player: u32| {
            let t = lua.create_table()?;
            if let Some(d) = ac.borrow().player_data(EntityId(player)) {
                for (k, n) in &d.items {
                    t.raw_set(k.as_str(), *n)?;
                }
            }
            Ok(t)
        })?,
    )?;
    set(
        "stop_cutscene",
        scope.create_function(move |_, player: Option<u32>| {
            ac.borrow_mut().stop_cutscene(player.map(EntityId));
            Ok(())
        })?,
    )?;
    set(
        "sound",
        scope.create_function(
            move |_, (name, pos, volume, material, group): (String, Value, Option<f32>, Option<String>, Option<String>)| {
                let pos = match pos {
                    Value::Nil => None,
                    v => Some(vec3(&v, "game.sound: pos")?.to_array()),
                };
                let group = sound_group("game.sound", group)?;
                let mut a = ac.borrow_mut();
                if !a.session.sound_exists(&name) {
                    return Err(rt_err(format!(
                        "game.sound: there is no sound '{name}' (built in: {})",
                        voxel_audio_names()
                    )));
                }
                a.sound(
                    voxel_net::proto::SoundCue {
                        group,
                        name,
                        pos,
                        volume: volume.unwrap_or(1.0).clamp(0.0, 4.0),
                        material,
                        by: None,
                    },
                    None,
                );
                Ok(())
            },
        )?,
    )?;
    set(
        "track",
        scope.create_function(move |_, (name, player, value): (String, Option<u32>, Option<f64>)| {
            let ok = !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !ok {
                return Err(rt_err(
                    "game.track: the name is 1 to 40 letters, digits, '_' or '-' (like \"coin\" or \"boss_down\")",
                ));
            }
            let value = value.unwrap_or(1.0);
            if !value.is_finite() {
                return Err(rt_err("game.track: the value must be a finite number"));
            }
            let mut a = ac.borrow_mut();
            if a.events.len() < 1024 {
                a.events.push(SimEvent::Track {
                    entity: player.map(EntityId),
                    name,
                    value,
                });
            }
            Ok(())
        })?,
    )?;
    set(
        "info",
        scope.create_function(move |lua, ()| {
            let root = match &this.project_root {
                Some(r) => Some(r.clone()),
                None => ac.borrow().session.project_root().ok(),
            };
            let i = GameInfo::of(root.as_deref());
            let out = lua.create_table()?;
            out.set("name", i.name)?;
            out.set("id", i.id)?;
            out.set("version", i.version)?;
            out.set("engine", voxel_api::session::ENGINE_VERSION)?;
            out.set("packaged", i.packaged)?;
            Ok(out)
        })?,
    )?;
    set(
        "ask",
        scope.create_function(move |_, (persona, player, text, f): (String, Option<u32>, String, Function)| {
            ask(this, ac, persona, player, text, f)
        })?,
    )?;
    set(
        "sound_to",
        scope.create_function(
            move |_, (player, name, volume, group): (u32, String, Option<f32>, Option<String>)| {
                let group = sound_group("game.sound_to", group)?;
                let mut a = ac.borrow_mut();
                if !a.session.sound_exists(&name) {
                    return Err(rt_err(format!("game.sound_to: there is no sound '{name}'")));
                }
                a.sound(
                    voxel_net::proto::SoundCue {
                        group,
                        name,
                        pos: None,
                        volume: volume.unwrap_or(1.0).clamp(0.0, 4.0),
                        material: None,
                        by: None,
                    },
                    Some(EntityId(player)),
                );
                Ok(())
            },
        )?,
    )?;
    // Looping sounds in named slots (rain, birds, music).
    let set_loop = move |call: &str, player: Option<u32>, slot: String, name: Option<String>, opts: Option<Table>| -> mlua::Result<()> {
        let ok = !slot.is_empty() && slot.len() <= 40 && slot.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !ok {
            return Err(rt_err(format!(
                "{call}: the slot is 1 to 40 letters, digits, '_' or '-' (like \"weather\" or \"music\")"
            )));
        }
        let mut a = ac.borrow_mut();
        let name = name.unwrap_or_default();
        if !name.is_empty() && !a.session.sound_exists(&name) {
            return Err(rt_err(format!(
                "{call}: there is no sound '{name}' (built in: {})",
                voxel_audio_names()
            )));
        }
        let mut view = voxel_net::loops::LoopView {
            slot,
            name,
            volume: 1.0,
            pitch: 1.0,
            fade: 1.0,
            pos: None,
            entity: None,
            player,
            group: None,
        };
        if let Some(t) = opts {
            for pair in t.pairs::<String, Value>() {
                let (k, v) = pair?;
                let num = |v: &Value| match v {
                    Value::Integer(n) => Some(*n as f64),
                    Value::Number(n) => Some(*n),
                    _ => None,
                };
                match k.as_str() {
                    "volume" => match num(&v) {
                        Some(x) if (0.0..=4.0).contains(&x) => view.volume = x as f32,
                        _ => return Err(rt_err(format!("{call}: volume is a number from 0 to 4"))),
                    },
                    "pitch" => match num(&v) {
                        // In steps a player cannot hear, so that a pitch
                        // that follows a speed is not news every tick.
                        Some(x) if (0.1..=4.0).contains(&x) => view.pitch = ((x * 200.0).round() / 200.0) as f32,
                        _ => {
                            return Err(rt_err(format!(
                                "{call}: pitch is a number from 0.1 to 4 (1 as made, 2 an octave up)"
                            )));
                        }
                    },
                    "fade" => match num(&v) {
                        Some(x) if (0.0..=voxel_net::loops::MAX_FADE as f64).contains(&x) => view.fade = x as f32,
                        _ => return Err(rt_err(format!("{call}: fade is seconds from 0 to 60"))),
                    },
                    "player" => match num(&v) {
                        Some(x) if x >= 0.0 => view.player = Some(x as u32),
                        _ => return Err(rt_err(format!("{call}: player is a player's id"))),
                    },
                    "at" => match &v {
                        Value::Integer(_) | Value::Number(_) => {
                            let id = num(&v).unwrap_or(-1.0);
                            if id < 0.0 || !a.sim.entities.contains_key(&EntityId(id as u32)) {
                                return Err(rt_err(format!("{call}: at: there is no entity {id}")));
                            }
                            view.entity = Some(id as u32);
                        }
                        _ => view.pos = Some(vec3(&v, &format!("{call}: at"))?.to_array()),
                    },
                    "group" => match v {
                        Value::String(g) => view.group = sound_group(call, Some(g.to_str()?.to_string()))?,
                        _ => return Err(rt_err(format!("{call}: group is a name, like \"music\""))),
                    },
                    _ => {
                        return Err(rt_err(format!(
                            "{call}: unknown option '{k}' (options: volume, pitch, fade, at, player, group)"
                        )));
                    }
                }
            }
        }
        a.loops
            .set(view)
            .map_err(|e| rt_err(format!("{call}: {e}; end one with game.end_loop(slot)")))
    };
    set(
        "set_volume",
        scope.create_function(move |_, (player, levels): (Option<u32>, Table)| {
            // Only the levels given change; the rest stay as they were.
            let mut set: Vec<(String, f32)> = Vec::new();
            for pair in levels.pairs::<String, Value>() {
                let (k, v) = pair?;
                let x = match v {
                    Value::Integer(n) => n as f64,
                    Value::Number(n) => n,
                    _ => f64::NAN,
                };
                if !(0.0..=voxel_net::proto::Volumes::MAX as f64).contains(&x) {
                    return Err(rt_err(format!(
                        "game.set_volume: {k} is a level from 0 (silent) to 1 (as made), up to 4"
                    )));
                }
                if k != "master" {
                    sound_group("game.set_volume", Some(k.clone()))?;
                }
                set.push((k, x as f32));
            }
            ac.borrow_mut().first_person(player.map(EntityId), |f| {
                for (k, x) in &set {
                    if k == "master" {
                        f.volume.master = *x;
                    } else if *x == 1.0 {
                        f.volume.groups.remove(k);
                    } else {
                        f.volume.groups.insert(k.clone(), *x);
                    }
                }
            });
            Ok(())
        })?,
    )?;
    set(
        "volume",
        scope.create_function(move |lua, player: u32| {
            let a = ac.borrow();
            let Some(c) = a.clients.values().find(|c| c.entity == EntityId(player)) else {
                return Ok(Value::Nil);
            };
            let v = &c.first_person.volume;
            // Levels travel as f32: read back as the number that was set.
            let read = |x: f32| (x as f64 * 1000.0).round() / 1000.0;
            let t = lua.create_table()?;
            t.set("master", read(v.master))?;
            for g in [voxel_net::proto::Volumes::EFFECTS, "music", voxel_net::proto::Volumes::STEPS] {
                t.set(g, read(v.group(g)))?;
            }
            for (g, x) in &v.groups {
                t.set(g.as_str(), read(*x))?;
            }
            Ok(Value::Table(t))
        })?,
    )?;
    set(
        "loop",
        scope.create_function(move |_, (slot, name, opts): (String, Option<String>, Option<Table>)| {
            set_loop("game.loop", None, slot, name, opts)
        })?,
    )?;
    set(
        "loop_to",
        scope.create_function(move |_, (player, slot, name, opts): (u32, String, Option<String>, Option<Table>)| {
            set_loop("game.loop_to", Some(player), slot, name, opts)
        })?,
    )?;
    set(
        "end_loop",
        scope.create_function(move |_, (slot, player): (String, Option<u32>)| Ok(ac.borrow_mut().loops.remove(&slot, player)))?,
    )?;
    set(
        "loops",
        scope.create_function(move |lua, player: Option<u32>| {
            let a = ac.borrow();
            let list = match player {
                Some(p) => a.loops.for_player(EntityId(p)),
                None => a.loops.list.clone(),
            };
            let out = lua.create_table()?;
            for (i, l) in list.iter().enumerate() {
                let t = lua.create_table()?;
                t.set("slot", l.slot.as_str())?;
                t.set("name", l.name.as_str())?;
                t.set("volume", l.volume)?;
                t.set("pitch", l.pitch)?;
                t.set("fade", l.fade)?;
                if let Some(g) = &l.group {
                    t.set("group", g.as_str())?;
                }
                if let Some(p) = l.player {
                    t.set("player", p)?;
                }
                if let Some(e) = l.entity {
                    t.set("entity", e)?;
                }
                if let Some(p) = l.pos {
                    t.set("pos", pos_table(lua, p)?)?;
                }
                out.set(i + 1, t)?;
            }
            Ok(out)
        })?,
    )?;
    set(
        "effect",
        scope.create_function(move |_, (name, pos, dir, material): (String, Value, Value, Option<String>)| {
            let pos = vec3(&pos, "game.effect: pos")?.to_array();
            let dir = match dir {
                Value::Nil => None,
                v => Some(vec3(&v, "game.effect: dir")?.to_array()),
            };
            let mut a = ac.borrow_mut();
            if a.session.effect_get(&name).is_err() {
                return Err(rt_err(format!(
                    "game.effect: there is no effect '{name}' (built in: dust, debris, sparks, smoke, splash)"
                )));
            }
            a.effect(voxel_net::proto::EffectCue { name, pos, dir, material }, None);
            Ok(())
        })?,
    )?;
    set(
        "players",
        scope.create_function(move |_, ()| {
            let mut v: Vec<u32> = ac.borrow().sim.players.values().map(|p| p.entity.0).collect();
            v.sort();
            Ok(v)
        })?,
    )?;
    set(
        "entity",
        scope.create_function(move |lua, id: u32| {
            let a = ac.borrow();
            match a.sim.entities.get(&EntityId(id)) {
                Some(e) => Ok(Value::Table(entity_table(lua, e, a.sim.tick)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    set(
        "find",
        scope.create_function(move |_, name: String| Ok(ac.borrow().sim.entities.values().find(|e| e.name == name).map(|e| e.id.0)))?,
    )?;
    set(
        "entities",
        scope.create_function(move |_, kind: Option<String>| {
            Ok(ac
                .borrow()
                .sim
                .entities
                .values()
                .filter(|e| kind.as_ref().is_none_or(|k| *k == e.kind))
                .map(|e| e.id.0)
                .collect::<Vec<u32>>())
        })?,
    )?;
    set(
        "near",
        scope.create_function(move |_, (pos, radius, kind): (Value, f64, Option<String>)| {
            let p = vec3(&pos, "game.near: pos")?;
            if !(radius.is_finite() && radius >= 0.0) {
                return Err(rt_err("game.near: radius must be 0 or more"));
            }
            let a = ac.borrow();
            let mut v: Vec<(f64, u32)> = a
                .sim
                .entities
                .values()
                .filter(|e| kind.as_ref().is_none_or(|k| *k == e.kind))
                .map(|e| (e.pos().distance(p), e.id.0))
                .filter(|(d, _)| *d <= radius)
                .collect();
            v.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
            Ok(v.into_iter().map(|x| x.1).collect::<Vec<u32>>())
        })?,
    )?;
    set(
        "spawn",
        scope.create_function(move |lua, def: Table| {
            let kind: String = def
                .get::<Option<String>>("kind")?
                .ok_or_else(|| rt_err("game.spawn: kind is required"))?;
            if kind.is_empty() || kind.len() > 40 || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return Err(rt_err("game.spawn: kind must be a word like \"coin\""));
            }
            if kind == voxel_sim::entity::kinds::PLAYER {
                return Err(rt_err("game.spawn: players appear by joining, not by spawning"));
            }
            if kind == voxel_sim::entity::kinds::PROJECTILE {
                return Err(rt_err(
                    "game.spawn: projectiles are launched with game.shoot{from = ..., dir = ...}",
                ));
            }
            let pos = vec3(&def.get::<Value>("pos")?, "game.spawn: pos")?;
            let size = match def.get::<Value>("size")? {
                Value::Nil => None,
                v => {
                    let s = vec3(&v, "game.spawn: size")?;
                    if s.min_element() <= 0.0 || s.max_element() > 1000.0 {
                        return Err(rt_err("game.spawn: size must be between 0 and 1000 m"));
                    }
                    Some(s.to_array())
                }
            };
            let size = if kind == voxel_sim::entity::kinds::TRIGGER && size.is_none() {
                Some([2.0; 3])
            } else if kind == voxel_sim::entity::kinds::PLATFORM && size.is_none() {
                Some([2.0, 0.5, 2.0])
            } else {
                size
            };
            let model: Option<String> = def.get("model")?;
            let rig: Option<String> = def.get("rig")?;
            let script: Option<String> = def.get("script")?;
            let props: Value = def.get("props")?;
            let props: BTreeMap<String, serde_json::Value> = match props {
                Value::Nil => BTreeMap::new(),
                v => lua
                    .from_value(v)
                    .map_err(|_| rt_err("game.spawn: props must be a table of names to values"))?,
            };
            let mut a = ac.borrow_mut();
            if let Some(m) = &model
                && this.untimed(|| a.session.prefab_info(m)).is_err()
            {
                return Err(rt_err(format!("game.spawn: there is no prefab '{m}'")));
            }
            if let Some(r) = &rig
                && this.untimed(|| a.session.rig_shared(r)).is_err()
            {
                return Err(rt_err(format!("game.spawn: there is no rig '{r}'")));
            }
            if a.sim.entities.len() >= MAX_ENTITIES {
                return Err(rt_err(format!("game.spawn: the game already has {MAX_ENTITIES} entities")));
            }
            if script.as_deref().is_some_and(|s| !s.is_empty()) {
                rt.borrow_mut().spawned = true;
            }
            let id = a.sim.spawn(Entity {
                id: EntityId(0),
                kind,
                name: def.get::<Option<String>>("name")?.unwrap_or_default(),
                pos: pos.to_array(),
                yaw: def.get::<Option<f64>>("yaw")?.unwrap_or(0.0),
                pitch: 0.0,
                model,
                size,
                scale: match def.get::<Option<f64>>("scale")? {
                    Some(s) if !(0.01..=16.0).contains(&s) => return Err(rt_err("game.spawn: scale must be 0.01 to 16")),
                    s => s,
                },
                hover: def.get::<Option<bool>>("hover")?.unwrap_or(false),
                character: None,
                player: None,
                script,
                props,
                rot: None,
                rig,
                anim: None,
                acting: None,
                drawn: None,
                body: None,
                walk: None,
                projectile: None,
                collapse: None,
                moves: None,
                effects: Vec::new(),
                slow: None,
                hidden_until: None,
                untouchable: false,
                attached: Vec::new(),
                colours: Default::default(),
                seat: None,
                limp: None,
            });
            Ok(id.0)
        })?,
    )?;
    set(
        "remove",
        scope.create_function(move |_, id: u32| {
            let mut a = ac.borrow_mut();
            match a.sim.entities.get(&EntityId(id)) {
                None => Ok(false),
                Some(e) if e.player.is_some() => Err(rt_err("game.remove: players cannot be removed")),
                Some(_) => Ok(a.sim.remove(EntityId(id)).is_some()),
            }
        })?,
    )?;
    set(
        "hide",
        scope.create_function(move |_, (id, seconds, opts): (u32, Option<f64>, Option<Table>)| {
            let mut untouchable = false;
            if let Some(t) = opts {
                for pair in t.pairs::<String, Value>() {
                    let (k, v) = pair?;
                    match (k.as_str(), v) {
                        ("untouchable", Value::Boolean(b)) => untouchable = b,
                        ("untouchable", _) => return Err(rt_err("game.hide: untouchable must be true or false")),
                        _ => return Err(rt_err(format!("game.hide: unknown option '{k}' (options: untouchable)"))),
                    }
                }
            }
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let until = match seconds {
                None => u64::MAX,
                Some(s) if s.is_finite() && s > 0.0 && s <= 86400.0 => tick + (s * TICK_HZ as f64).round().max(1.0) as u64,
                Some(_) => {
                    return Err(rt_err(
                        "game.hide: seconds must be above 0 and at most 86400 (leave it out: until game.show)",
                    ));
                }
            };
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.hide: there is no entity {id}")))?;
            e.hidden_until = Some(until);
            e.untouchable = untouchable;
            Ok(())
        })?,
    )?;
    set(
        "show",
        scope.create_function(move |_, id: u32| {
            let mut a = ac.borrow_mut();
            Ok(a.sim.entities.get_mut(&EntityId(id)).is_some_and(|e| {
                e.untouchable = false;
                e.hidden_until.take().is_some()
            }))
        })?,
    )?;
    set(
        "hidden",
        scope.create_function(move |_, id: u32| {
            let a = ac.borrow();
            Ok(match a.sim.entities.get(&EntityId(id)).and_then(|e| e.hidden_until) {
                None => Value::Boolean(false),
                Some(u64::MAX) => Value::Boolean(true),
                // Seconds left.
                Some(u) => Value::Number(u.saturating_sub(a.sim.tick) as f64 * DT),
            })
        })?,
    )?;
    set(
        "move",
        scope.create_function(move |_, (id, pos, yaw): (u32, Value, Option<f64>)| {
            let p = vec3(&pos, "game.move: pos")?;
            let mut a = ac.borrow_mut();
            // One that sits gets up there.
            if a.sim.entities.get(&EntityId(id)).is_some_and(|e| e.seat.is_some()) {
                a.stand(EntityId(id), Some(p));
            }
            if a.sim.move_limp(EntityId(id), p) {
                return Ok(());
            }
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.move: there is no entity {id}")))?;
            e.pos = p.to_array();
            if let Some(y) = yaw.filter(|y| y.is_finite()) {
                e.yaw = y;
            }
            if let Some(b) = e.body.as_mut().filter(|_| e.rot.is_some() || e.rig.is_some()) {
                let rot = yaw.map_or(b.rot, voxel_sim::exact::facing);
                b.place(p, rot);
                (b.vel, b.ang) = (DVec3::ZERO, DVec3::ZERO);
                if e.rot.is_some() {
                    e.rot = Some(rot.to_array());
                }
            }
            if let Some(c) = e.character.as_mut() {
                c.pos = p.to_array();
                c.vel = [0.0; 3];
            }
            Ok(())
        })?,
    )?;
    set(
        "impulse",
        scope.create_function(move |_, (id, j, at): (u32, Value, Value)| {
            let j = vec3(&j, "game.impulse: push")?;
            let at = if at.is_nil() { None } else { Some(vec3(&at, "game.impulse: at")?) };
            let mut a = ac.borrow_mut();
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.impulse: there is no entity {id}")))?;
            if let Some(l) = &mut e.limp {
                l.impulse(j, at);
                return Ok(l.mass());
            }
            match e.body.as_mut() {
                Some(b) => {
                    match at {
                        Some(p) => b.impulse_at(j, p),
                        None => b.impulse(j),
                    }
                    Ok(b.mass())
                }
                None => Err(rt_err(format!(
                    "game.impulse: entity {id} has no physics body; give it one with game.set_body({id})"
                ))),
            }
        })?,
    )?;
    set(
        "in_water",
        scope.create_function(move |_, id: u32| {
            let mut guard = ac.borrow_mut();
            let a = &mut **guard;
            let Some(e) = a.sim.entities.get(&EntityId(id)) else {
                return Ok(false);
            };
            // Characters and bodies: what the simulation found last tick.
            // Anything else: is there liquid where it is?
            if e.character.is_some() || e.body.is_some() {
                return Ok(a.sim.in_water(EntityId(id)));
            }
            let vs = voxel_sim::VoxelWorld::voxel_size(&*a.world);
            let p = e.pos() + glam::DVec3::new(0.0, vs * 0.5, 0.0);
            Ok(voxel_sim::VoxelWorld::liquid(&mut *a.world, (p / vs).floor().as_ivec3()))
        })?,
    )?;
    set(
        "set_density",
        scope.create_function(move |_, (id, density): (u32, f64)| {
            if !(density.is_finite() && (0.05..=20.0).contains(&density)) {
                return Err(rt_err(
                    "game.set_density: density must be 0.05 to 20 (water is 1: below 1 floats, above 1 sinks; wood 0.6, stone 2.4)",
                ));
            }
            let mut a = ac.borrow_mut();
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.set_density: there is no entity {id}")))?;
            match e.body.as_mut() {
                Some(b) => {
                    b.density = density * voxel_sim::body::WATER_DENSITY;
                    b.wake();
                    Ok(())
                }
                None => Err(rt_err(format!(
                    "game.set_density: entity {id} has no physics body (debris has one, and what game.set_body gave one; characters always float)"
                ))),
            }
        })?,
    )?;
    set(
        "prop",
        scope.create_function(move |lua, (id, key): (u32, String)| {
            let a = ac.borrow();
            match a.sim.entities.get(&EntityId(id)).and_then(|e| e.props.get(&key)) {
                Some(v) => lua.to_value(v),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    set(
        "clips",
        scope.create_function(move |lua, who: Value| {
            let a = ac.borrow();
            let rig = match &who {
                Value::Integer(_) | Value::Number(_) => {
                    let id = lua.from_value::<u32>(who.clone())?;
                    let e = a
                        .sim
                        .entities
                        .get(&EntityId(id))
                        .ok_or_else(|| rt_err(format!("game.clips: there is no entity {id}")))?;
                    e.rig.clone()
                }
                Value::String(s) => Some(s.to_str()?.to_string()),
                _ => return Err(rt_err("game.clips: give an entity id or a rig's name")),
            };
            let t = lua.create_table()?;
            if let Some(r) = rig {
                let rig = this
                    .untimed(|| a.session.rig_shared(&r))
                    .map_err(|e| rt_err(format!("game.clips: {}", e.message)))?;
                for (name, k) in &rig.clips {
                    t.set(name.as_str(), k.length)?;
                }
            }
            Ok(t)
        })?,
    )?;
    set(
        "play",
        scope.create_function(move |_, (id, clip, opts): (u32, Option<String>, Option<Table>)| {
            let how = play_options(opts)?;
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let rig = {
                let e = a
                    .sim
                    .entities
                    .get(&EntityId(id))
                    .ok_or_else(|| rt_err(format!("game.play: there is no entity {id}")))?;
                e.rig.clone()
            };
            let mut anim = None;
            if let Some(c) = clip {
                let r = rig.ok_or_else(|| rt_err(format!("game.play: entity {id} has no rig (game.rig sets one)")))?;
                let rig = this
                    .untimed(|| a.session.rig_shared(&r))
                    .map_err(|e| rt_err(format!("game.play: {}", e.message)))?;
                let Some(k) = rig.clips.get(&c) else {
                    let have: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
                    return Err(rt_err(format!(
                        "game.play: rig '{r}' has no clip '{c}' (it has: {})",
                        have.join(", ")
                    )));
                };
                if how.from > k.length {
                    return Err(rt_err(format!(
                        "game.play: clip '{c}' is {:.2} seconds long, from = {} is past its end",
                        k.length, how.from
                    )));
                }
                let end = how.once.then_some(k.length);
                if let Some(part) = &how.over
                    && rig.branch(part).is_none()
                {
                    let have: Vec<&str> = rig.parts.iter().map(|p| p.name.as_str()).collect();
                    return Err(rt_err(format!(
                        "game.play: rig '{r}' has no part '{part}' to play over (it has: {})",
                        have.join(", ")
                    )));
                }
                let mut new = voxel_sim::entity::Anim {
                    clip: c,
                    start: tick,
                    over: how.over,
                    fade: how.fade,
                    until: None,
                    end,
                    speed: None,
                    at: (how.from > 0.0).then_some(how.from),
                    since: None,
                    slowed: None,
                    before: None,
                };
                if how.once || how.speed != 1.0 {
                    new.set_speed(how.speed, tick);
                }
                anim = Some(new);
            }
            let e = a.sim.entities.get_mut(&EntityId(id)).expect("checked above");
            // In slow motion it plays slower from its first picture.
            if let (Some(n), Some(s)) = (anim.as_mut(), e.slow) {
                n.slow(s, tick);
            }
            e.set_anim(anim, tick);
            Ok(())
        })?,
    )?;
    set(
        "play_speed",
        scope.create_function(move |_, (id, speed): (u32, Option<f64>)| {
            let speed = speed.unwrap_or(1.0);
            if !(0.0..=MAX_PLAY_SPEED).contains(&speed) {
                return Err(rt_err(format!("game.play_speed: speed is {PLAY_SPEEDS}")));
            }
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.play_speed: there is no entity {id}")))?;
            let Some(anim) = &mut e.anim else { return Ok(false) };
            anim.slowed = None;
            anim.set_speed(speed, tick);
            anim.slow(e.slow.unwrap_or(1.0), tick);
            if let Some(a) = &mut e.acting {
                a.clip_speed(speed * e.slow.unwrap_or(1.0), tick);
            }
            Ok(true)
        })?,
    )?;
    set(
        "rig",
        scope.create_function(move |_, (id, name): (u32, Option<String>)| {
            let mut a = ac.borrow_mut();
            if let Some(r) = &name
                && let Err(e) = this.untimed(|| a.session.rig_shared(r))
            {
                return Err(rt_err(format!("game.rig: {}", e.message)));
            }
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.rig: there is no entity {id}")))?;
            e.rig = name;
            (e.anim, e.acting, e.drawn) = (None, None, None);
            Ok(())
        })?,
    )?;
    set(
        "set_prop",
        scope.create_function(move |lua, (id, key, value): (u32, String, Value)| {
            if key.is_empty() || key.len() > 64 {
                return Err(rt_err("game.set_prop: keys are 1 to 64 characters"));
            }
            let v: serde_json::Value = match value {
                Value::Nil => serde_json::Value::Null,
                v => lua.from_value(v).map_err(|e| rt_err(format!("game.set_prop: {e}")))?,
            };
            if serde_json::to_string(&v).map(|s| s.len()).unwrap_or(usize::MAX) > 16 * 1024 {
                return Err(rt_err("game.set_prop: values are at most 16 KB"));
            }
            let mut a = ac.borrow_mut();
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.set_prop: there is no entity {id}")))?;
            if v.is_null() {
                e.props.remove(&key);
            } else {
                e.props.insert(key, v);
            }
            Ok(())
        })?,
    )?;
    // World queries (voxels, ground, rays) and path searches: the time
    // they take does not count against the script time budget. The first
    // look at a part of the world that is not loaded yet generates it,
    // which can take far longer than the budget, through no fault of the
    // script (a game spawning animals on the ground as it starts).
    let untimed = move |f: &mut dyn FnMut()| this.untimed(f);
    set(
        "voxel",
        scope.create_function(move |_, pos: Value| {
            let p = vec3(&pos, "game.voxel: pos")?;
            let a = ac.borrow();
            let mut r = Err(voxel_api::ApiError::internal("not run"));
            untimed(&mut || r = a.session.voxel_get(&[p.to_array()]));
            let s = r.map_err(|e| rt_err(format!("game.voxel: {}", e.message)))?;
            Ok(s.into_iter().next().filter(|s| s.solid || s.liquid).map(|s| s.material_name))
        })?,
    )?;
    set(
        "ground",
        scope.create_function(move |_, (x, z): (f64, f64)| {
            let a = ac.borrow();
            let mut r = Err(voxel_api::ApiError::internal("not run"));
            untimed(&mut || r = a.session.ground_samples(&[[x, z]], &Cancel::new(None)));
            let s = r.map_err(|e| rt_err(format!("game.ground: {}", e.message)))?;
            Ok(s.first().and_then(|s| s.height))
        })?,
    )?;
    set(
        "grounds",
        scope.create_function(move |lua, (min, max, step): (Value, Value, Option<f64>)| {
            let lo = vec3(&min, "game.grounds: min")?;
            let hi = vec3(&max, "game.grounds: max")?;
            let step = step.unwrap_or(1.0);
            if !(step.is_finite() && step >= 0.05) {
                return Err(rt_err("game.grounds: step is metres between places, 0.05 or more"));
            }
            let (x0, z0) = (lo.x.min(hi.x), lo.z.min(hi.z));
            let nx = ((lo.x.max(hi.x) - x0) / step + 1e-9).floor() as usize + 1;
            let nz = ((lo.z.max(hi.z) - z0) / step + 1e-9).floor() as usize + 1;
            if nx.saturating_mul(nz) > MAX_GROUNDS {
                return Err(rt_err(format!(
                    "game.grounds: {nx} x {nz} places is over {MAX_GROUNDS}; ask for a smaller box or a longer step"
                )));
            }
            let points: Vec<[f64; 2]> = (0..nz)
                .flat_map(|j| (0..nx).map(move |i| [x0 + i as f64 * step, z0 + j as f64 * step]))
                .collect();
            let a = ac.borrow();
            let mut r = Err(voxel_api::ApiError::internal("not run"));
            untimed(&mut || r = a.session.ground_samples(&points, &Cancel::new(None)));
            let found = r.map_err(|e| rt_err(format!("game.grounds: {}", e.message)))?;
            let heights = lua.create_table_with_capacity(found.len(), 0)?;
            for (i, g) in found.iter().enumerate() {
                match g.height {
                    Some(h) => heights.raw_set(i + 1, h)?,
                    None => heights.raw_set(i + 1, false)?,
                }
            }
            let out = lua.create_table()?;
            out.set("x", x0)?;
            out.set("z", z0)?;
            out.set("step", step)?;
            out.set("w", nx)?;
            out.set("h", nz)?;
            out.set("heights", heights)?;
            Ok(out)
        })?,
    )?;
    set(
        "biome",
        scope.create_function(move |_, (x, z): (f64, f64)| {
            let a = ac.borrow();
            a.session.biome_at(x, z).map_err(|e| rt_err(format!("game.biome: {}", e.message)))
        })?,
    )?;
    // Working out places the first time takes a moment, and is the
    // engine's time, not the script's. Worlds without places have none.
    set(
        "places",
        scope.create_function(move |lua, (x, z, opts): (f64, f64, Option<Value>)| {
            let a = ac.borrow();
            #[derive(Default, serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Opts {
                kind: Option<String>,
                style: Option<String>,
                within: Option<f64>,
                limit: Option<usize>,
                #[serde(default)]
                detail: bool,
            }
            let o: Opts = match opts {
                None | Some(Value::Nil) => Opts::default(),
                Some(v) => lua
                    .from_value(v)
                    .map_err(|e| rt_err(format!("game.places: {e}; opts are kind, style, within, limit, detail")))?,
            };
            if a.session.places().is_err() {
                return Ok(Value::Table(lua.create_table()?));
            }
            let q = voxel_api::places::FindPlaces {
                at: [x, z],
                kind: o.kind,
                style: o.style,
                within_m: o.within,
                limit: o.limit,
                detail: o.detail,
            };
            let mut r = Err(voxel_api::ApiError::internal("not run"));
            untimed(&mut || r = a.session.places_find(&q));
            let r = r.map_err(|e| rt_err(format!("game.places: {e}")))?;
            in_script(lua, &r.found)
        })?,
    )?;
    set(
        "place",
        scope.create_function(move |lua, id: String| {
            let a = ac.borrow();
            if a.session.places().is_err() {
                return Ok(Value::Nil);
            }
            let mut r = Err(voxel_api::ApiError::internal("not run"));
            untimed(&mut || r = a.session.place(&id));
            match r.map_err(|e| rt_err(format!("game.place: {e}")))? {
                Some(p) => in_script(lua, &p),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    set(
        "roads",
        scope.create_function(move |lua, (x, z, within): (f64, f64, Option<f64>)| {
            let a = ac.borrow();
            if a.session.places().is_err() {
                return Ok(Value::Table(lua.create_table()?));
            }
            let mut r = Err(voxel_api::ApiError::internal("not run"));
            untimed(&mut || r = a.session.roads_near([x, z], within.unwrap_or(200.0)));
            let r = r.map_err(|e| rt_err(format!("game.roads: {e}")))?;
            in_script(lua, &r)
        })?,
    )?;
    set(
        "busy",
        scope.create_function(move |_, (text, done): (String, Option<f64>)| {
            let text = clip(text);
            if text.trim().is_empty() {
                return Err(rt_err("game.busy: say what the game is doing (\"Building the town\")"));
            }
            if done.is_some_and(|d| !d.is_finite()) {
                return Err(rt_err("game.busy: done must be a number from 0 to 1"));
            }
            if !ac.borrow_mut().busy.set(&text, done.map(|d| d as f32)) {
                return Err(rt_err(format!(
                    "game.busy: at most {} jobs show at once; end one with game.not_busy(text)",
                    voxel_net::core::Busy::MAX
                )));
            }
            Ok(())
        })?,
    )?;
    set(
        "not_busy",
        scope.create_function(move |_, text: Option<String>| {
            ac.borrow_mut().busy.end(text.map(clip).as_deref());
            Ok(())
        })?,
    )?;
    set(
        "raycast",
        scope.create_function(move |lua, (from, dir, max): (Value, Value, Option<f64>)| {
            let o = vec3(&from, "game.raycast: from")?;
            let d = vec3(&dir, "game.raycast: dir")?;
            let a = ac.borrow();
            let mut r = Ok(None);
            untimed(&mut || {
                r = a
                    .session
                    .raycast(o.to_array(), d.to_array(), max.unwrap_or(100.0), &Cancel::new(None))
            });
            let hit = r.map_err(|e| rt_err(format!("game.raycast: {}", e.message)))?;
            match hit {
                None => Ok(Value::Nil),
                Some(h) => {
                    let t = lua.create_table()?;
                    t.raw_set("point", pos_table(lua, h.point)?)?;
                    t.raw_set("normal", pos_table(lua, h.normal)?)?;
                    t.raw_set("distance", h.distance)?;
                    t.raw_set("material", h.material_name)?;
                    Ok(Value::Table(t))
                }
            }
        })?,
    )?;
    let edits = move |what: &str, ops: &[EditOp]| -> mlua::Result<()> {
        {
            let mut rt = rt.borrow_mut();
            if rt.edits >= MAX_EDITS_PER_TICK {
                return Err(rt_err(format!(
                    "game.{what}: at most {MAX_EDITS_PER_TICK} voxel edit calls per tick; put many changes in one game.edits{{...}} call"
                )));
            }
            rt.edits += 1;
        }
        let label = format!("script {}", rt.borrow().current);
        ac.borrow_mut()
            .session
            .edit(AUTHOR, ops, Some(&label))
            .map(|_| ())
            .map_err(|mut e| {
                if let Some(h) = &e.hint {
                    e.message = format!("{} ({h})", e.message);
                }
                let at = e
                    .field
                    .as_deref()
                    .and_then(|f| f.strip_prefix("ops["))
                    .and_then(|f| f.split(']').next());
                match (what, at.and_then(|i| i.parse::<usize>().ok())) {
                    ("edits", Some(i)) => rt_err(format!("game.edits: change {} of {}: {}", i + 1, ops.len(), e.message)),
                    _ => rt_err(format!("game.{what}: {}", e.message)),
                }
            })
    };
    let edit = move |what: &str, op: EditOp| -> mlua::Result<()> { edits(what, &[op]) };
    let radius = |what: &str, r: f64| -> mlua::Result<f64> {
        if !(r.is_finite() && (0.05..=8.0).contains(&r)) {
            return Err(rt_err(format!("game.{what}: radius must be 0.05 to 8 m")));
        }
        Ok(r)
    };
    set(
        "dig",
        scope.create_function(move |_, (pos, r): (Value, f64)| {
            let center = vec3(&pos, "game.dig: pos")?.to_array();
            let radius = radius("dig", r)?;
            edit(
                "dig",
                EditOp::Carve {
                    shape: ShapeSpec::Sphere { center, radius },
                },
            )
        })?,
    )?;
    set(
        "fill",
        scope.create_function(move |_, (pos, r, m): (Value, f64, Value)| {
            let center = vec3(&pos, "game.fill: pos")?.to_array();
            let radius = radius("fill", r)?;
            edit(
                "fill",
                EditOp::Fill {
                    shape: ShapeSpec::Sphere { center, radius },
                    material: material(&m)?,
                },
            )
        })?,
    )?;
    set(
        "box",
        scope.create_function(move |_, (lo, hi, m): (Value, Value, Value)| {
            let min = vec3(&lo, "game.box: min")?;
            let max = vec3(&hi, "game.box: max")?;
            if (max - min).abs().max_element() > 64.0 {
                return Err(rt_err("game.box: boxes are at most 64 m on a side"));
            }
            let shape = ShapeSpec::Box {
                min: min.to_array(),
                max: max.to_array(),
            };
            match m {
                Value::Nil => edit("box", EditOp::Carve { shape }),
                m => edit(
                    "box",
                    EditOp::Fill {
                        shape,
                        material: material(&m)?,
                    },
                ),
            }
        })?,
    )?;
    set(
        "stamp",
        scope.create_function(move |_, (prefab, pos, turn): (String, Value, Option<f64>)| {
            let at = vec3(&pos, "game.stamp: pos")?;
            let turn = turn.unwrap_or(0.0).rem_euclid(360.0);
            if turn % 90.0 != 0.0 {
                return Err(rt_err("game.stamp: turn must be 0, 90, 180 or 270 degrees"));
            }
            edit(
                "stamp",
                EditOp::Stamp {
                    prefab,
                    at: at.to_array(),
                    rotation: turn as u16,
                    mirror: false,
                    carve_air: false,
                    anchor: Default::default(),
                },
            )
        })?,
    )?;
    set(
        "edits",
        scope.create_function(move |_, list: Table| {
            let n = list.raw_len();
            if n == 0 {
                return Ok(0);
            }
            if n > voxel_api::limits::MAX_OPS_PER_BATCH {
                return Err(rt_err(format!(
                    "game.edits: {n} changes in one call; at most {} (call it again next tick for the rest)",
                    voxel_api::limits::MAX_OPS_PER_BATCH
                )));
            }
            let mut ops = Vec::with_capacity(n);
            for i in 1..=n {
                let item: Value = list.raw_get(i)?;
                let bad = |m: &str| rt_err(format!("game.edits: change {i} of {n}: {m}"));
                let Value::Table(t) = item else {
                    return Err(bad(
                        "each change is a table: {min = {x, y, z}, max = {x, y, z}, material = \"stone\"} for a box, or {pos = {x, y, z}, radius = 0.5, material = \"stone\"} for a ball; leave material out to empty it",
                    ));
                };
                let m: Value = t.raw_get("material")?;
                let shape = if t.contains_key("min")? || t.contains_key("max")? {
                    let lo = vec3(&t.raw_get("min")?, "min").map_err(|e| bad(&e.to_string()))?;
                    let hi = vec3(&t.raw_get("max")?, "max").map_err(|e| bad(&e.to_string()))?;
                    if (hi - lo).abs().max_element() > 64.0 {
                        return Err(bad("boxes are at most 64 m on a side"));
                    }
                    ShapeSpec::Box {
                        min: lo.to_array(),
                        max: hi.to_array(),
                    }
                } else if t.contains_key("pos")? {
                    let center = vec3(&t.raw_get("pos")?, "pos").map_err(|e| bad(&e.to_string()))?.to_array();
                    let r: f64 = t.raw_get::<Option<f64>>("radius")?.ok_or_else(|| bad("a ball needs a radius (0.05 to 8 m)"))?;
                    if !(r.is_finite() && (0.05..=8.0).contains(&r)) {
                        return Err(bad("radius must be 0.05 to 8 m"));
                    }
                    ShapeSpec::Sphere { center, radius: r }
                } else {
                    return Err(bad("give min and max (a box) or pos and radius (a ball)"));
                };
                ops.push(match m {
                    Value::Nil => EditOp::Carve { shape },
                    m => EditOp::Fill {
                        shape,
                        material: material(&m).map_err(|e| bad(&e.to_string()))?,
                    },
                });
            }
            edits("edits", &ops)?;
            Ok(n)
        })?,
    )?;
    set(
        "set_fall_limit",
        scope.create_function(move |_, m3: f64| {
            let max = voxel_api::session::destruction::MAX_PIECE_LIMIT as f64 / voxel_api::session::destruction::VOXELS_PER_M3;
            if !(m3.is_finite() && (0.0..=max).contains(&m3)) {
                return Err(rt_err(format!(
                    "game.set_fall_limit: cubic metres must be 0 to {max:.0} (0: nothing falls; the default is 128)"
                )));
            }
            *ac.borrow_mut().fall_limit = (m3 * voxel_api::session::destruction::VOXELS_PER_M3).round() as usize;
            Ok(())
        })?,
    )?;
    set(
        "preload",
        scope.create_function(move |_, t: Table| {
            const W: &str = "game.preload";
            let mut problems = Vec::new();
            let mut n = 0;
            for pair in t.pairs::<String, Value>() {
                let (k, v) = pair?;
                let Value::Table(list) = v else {
                    return Err(rt_err(format!("{W}: {k} must be a list of names")));
                };
                for name in list.sequence_values::<String>() {
                    let name = name?;
                    let a = ac.borrow();
                    let r = match k.as_str() {
                        "rigs" => this.untimed(|| a.session.rig_shared(&name).map(|_| ())),
                        "prefabs" => this.untimed(|| a.session.prefab_object(&name).map(|_| ())),
                        _ => return Err(rt_err(format!("{W}: unknown list '{k}'; lists are rigs and prefabs"))),
                    };
                    match r {
                        Ok(()) => n += 1,
                        Err(e) => problems.push(e.message),
                    }
                }
            }
            if !problems.is_empty() {
                return Err(rt_err(format!("{W}: {}", problems.join("; "))));
            }
            Ok(n)
        })?,
    )?;
    set(
        "pause",
        scope.create_function(move |_, (on, opts): (bool, Option<Table>)| {
            let all = match &opts {
                Some(t) => t.get::<Option<bool>>("all")?.unwrap_or(false),
                None => false,
            };
            let mut a = ac.borrow_mut();
            // Several players: one player's menu should not stop the
            // others' game, unless the script says so.
            if on && !all && a.sim.players.len() > 1 {
                return Ok(false);
            }
            *a.paused = on;
            Ok(true)
        })?,
    )?;
    set("paused", scope.create_function(move |_, ()| Ok(*ac.borrow().paused))?)?;
    let strike_of = |name: &'static str, t: &Table| -> mlua::Result<voxel_net::breaking::Strike> {
        for k in t.clone().pairs::<Value, Value>() {
            let (k, _) = k?;
            let k = k.to_string()?;
            if !STRIKE_FIELDS.contains(&k.as_str()) {
                return Err(rt_err(format!(
                    "{name}: there is no field '{k}' (fields: {})",
                    STRIKE_FIELDS.join(", ")
                )));
            }
        }
        let num = |k: &str, or: f64, lo: f64, hi: f64| match t.get::<Value>(k)? {
            Value::Nil => Ok(or),
            Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(n as f64),
            Value::Number(n) if (lo..=hi).contains(&n) => Ok(n),
            _ => Err(rt_err(format!("{name}: {k} must be a number from {lo} to {hi}"))),
        };
        let yes = |k: &str| match t.get::<Value>(k)? {
            Value::Nil => Ok(true),
            Value::Boolean(b) => Ok(b),
            _ => Err(rt_err(format!("{name}: {k} must be true or false"))),
        };
        Ok(voxel_net::breaking::Strike {
            at: vec3(&t.get::<Value>("pos")?, &format!("{name}: pos"))?,
            reach: num("radius", 0.5, 0.05, voxel_api::breaking::MAX_REACH_M)?,
            power: num("power", voxel_api::breaking::USUAL_POWER, 0.0, 1e6)?,
            dir: match t.get::<Value>("dir")? {
                Value::Nil => None,
                v => vec3(&v, &format!("{name}: dir"))?.try_normalize(),
            },
            push: num("push", voxel_net::breaking::USUAL_PUSH, 0.0, 40.0)?,
            chunks: num("chunks", 8.0, 0.0, voxel_api::breaking::MAX_CHUNKS as f64)? as usize,
            world: yes("world")?,
            objects: yes("objects")?,
            by: match t.get::<Value>("by")? {
                Value::Nil => None,
                Value::Integer(n) if n >= 0 => Some(EntityId(n as u32)),
                Value::Number(n) if n >= 0.0 => Some(EntityId(n as u32)),
                _ => return Err(rt_err(format!("{name}: by must be an entity id"))),
            },
        })
    };
    set(
        "strike",
        scope.create_function(move |lua, t: Table| {
            let s = strike_of("game.strike", &t)?;
            {
                let mut r = rt.borrow_mut();
                r.edits += 1;
                if r.edits > MAX_EDITS_PER_TICK {
                    return Err(rt_err(format!(
                        "game.strike: at most {MAX_EDITS_PER_TICK} voxel edit calls per tick"
                    )));
                }
            }
            let done = ac.borrow_mut().strike(&s).map_err(|e| rt_err(format!("game.strike: {e}")))?;
            lua.to_value(&done)
        })?,
    )?;
    set(
        "strike_check",
        scope.create_function(move |lua, t: Table| {
            let s = strike_of("game.strike_check", &t)?;
            let a = ac.borrow();
            let blow = voxel_api::breaking::Blow {
                at: s.at,
                reach: s.reach,
                power: s.power,
                chunks: 0,
                seed: 0,
            };
            let d = a
                .session
                .strike_preview(&blow, &a.breaking.ready)
                .map_err(|e| rt_err(format!("game.strike_check: {}", e.message)))?;
            lua.to_value(&d)
        })?,
    )?;
    let collapse_of = |name: &'static str, t: &Table| -> mlua::Result<voxel_net::collapses::Ask> {
        for k in t.clone().pairs::<Value, Value>() {
            let k = k?.0.to_string()?;
            if !COLLAPSE_FIELDS.contains(&k.as_str()) {
                return Err(rt_err(format!(
                    "{name}: there is no field '{k}' (fields: {})",
                    COLLAPSE_FIELDS.join(", ")
                )));
            }
        }
        let num = |k: &str, or: f64, lo: f64, hi: f64| match t.get::<Value>(k)? {
            Value::Nil => Ok(or),
            Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(n as f64),
            Value::Number(n) if (lo..=hi).contains(&n) => Ok(n),
            _ => Err(rt_err(format!("{name}: {k} must be a number from {lo} to {hi}"))),
        };
        let text = |k: &str| match t.get::<Value>(k)? {
            Value::Nil => Ok(None),
            Value::String(s) => Ok(Some(s.to_str()?.to_string())),
            _ => Err(rt_err(format!("{name}: {k} must be text"))),
        };
        let corner = |k: &str| vec3(&t.get::<Value>(k)?, &format!("{name}: {k}")).map(|v| v.to_array());
        Ok(voxel_net::collapses::Ask {
            spec: voxel_api::collapse::CollapseSpec {
                min: corner("min")?,
                max: corner("max")?,
                power: num("power", voxel_api::breaking::USUAL_POWER, 0.0, 1e6)?,
                rubble: num("rubble", voxel_api::collapse::USUAL_RUBBLE, 0.0, 1.0)?,
            },
            name: text("name")?.unwrap_or_default(),
            pieces: num(
                "pieces",
                voxel_api::collapse::USUAL_PIECES as f64,
                1.0,
                voxel_api::collapse::MAX_PIECES as f64,
            )? as u16,
            toward: match t.get::<Value>("toward")? {
                Value::Nil => None,
                v => {
                    let d = vec3(&v, &format!("{name}: toward"))?;
                    let flat = glam::DVec2::new(d.x, d.z);
                    (flat.length() > 1e-6).then(|| (flat / flat.length().max(1.0)).to_array())
                }
            },
            dust: num("dust", 1.0, 0.0, 3.0)?,
            dust_material: text("dust_material")?.unwrap_or_else(|| "concrete".into()),
            delay: num("delay", 0.0, 0.0, voxel_net::collapses::MAX_DELAY)?,
            sound: text("sound")?.unwrap_or_else(|| "break".into()),
            land_sound: text("land_sound")?.unwrap_or_else(|| "impact".into()),
            by: match t.get::<Value>("by")? {
                Value::Nil => None,
                Value::Integer(n) if n >= 0 => Some(EntityId(n as u32)),
                Value::Number(n) if n >= 0.0 => Some(EntityId(n as u32)),
                _ => return Err(rt_err(format!("{name}: by must be an entity id"))),
            },
        })
    };
    set(
        "collapse",
        scope.create_function(move |lua, t: Table| {
            let ask = collapse_of("game.collapse", &t)?;
            {
                let mut r = rt.borrow_mut();
                r.edits += 1;
                if r.edits > MAX_EDITS_PER_TICK {
                    return Err(rt_err(format!(
                        "game.collapse: at most {MAX_EDITS_PER_TICK} voxel edit calls per tick"
                    )));
                }
            }
            let times = ac.borrow_mut().collapse(ask).map_err(|e| rt_err(format!("game.collapse: {e}")))?;
            let out = lua.create_table()?;
            out.raw_set("id", times.id.0)?;
            out.raw_set("falls", times.falls)?;
            out.raw_set("down", times.down)?;
            Ok(out)
        })?,
    )?;
    set(
        "collapse_check",
        scope.create_function(move |lua, t: Table| {
            let ask = collapse_of("game.collapse_check", &t)?;
            let a = ac.borrow();
            let bad = |e: voxel_api::ApiError| rt_err(format!("game.collapse_check: {}", e.message));
            let job = a.session.collapse_job(&ask.spec, &a.breaking.ready, 0).map_err(bad)?;
            let plan = this.untimed(|| job.run()).map_err(bad)?;
            lua.to_value(&a.session.collapse_taken(&plan))
        })?,
    )?;
    set(
        "set_breaking",
        scope.create_function(move |lua, v: Value| {
            let new: voxel_api::breaking::Breaking = match v {
                Value::Nil => Default::default(),
                // An empty table is a list to Lua.
                Value::Table(t) => {
                    for k in ["materials", "keep"] {
                        if t.get::<Value>(k)?.as_table().is_some_and(|t| t.is_empty()) {
                            t.raw_set(k, Value::Nil)?;
                        }
                    }
                    if t.is_empty() {
                        Default::default()
                    } else {
                        lua.from_value(Value::Table(t)).map_err(|e| {
                            rt_err(format!(
                                "game.set_breaking: {e} (like {{materials = {{brick_red = 6, gold = \"never\"}}, keep = {{{{name = \"gate\", min = {{0, 0, 0}}, max = {{4, 6, 2}}}}}}}})"
                            ))
                        })?
                    }
                }
                _ => return Err(rt_err("game.set_breaking: give a table, or nil for the usual rules")),
            };
            let mut a = ac.borrow_mut();
            let ready = a
                .session
                .strengths(&new)
                .map_err(|e| rt_err(format!("game.set_breaking: {e}")))?;
            *a.breaking = voxel_net::breaking::Rules::new(new, ready);
            Ok(())
        })?,
    )?;
    set(
        "breaking",
        scope.create_function(move |lua, ()| lua.to_value(&ac.borrow().breaking.now))?,
    )?;
    set(
        "set_limits",
        scope.create_function(move |_, t: Table| {
            const W: &str = "game.set_limits";
            let mut guard = ac.borrow_mut();
            let a = &mut **guard;
            let mut l = *a.limits;
            for pair in t.pairs::<String, f64>() {
                let (k, v) = pair.map_err(|_| rt_err(format!("{W}: give numbers, like {{saved_values = 8000}}")))?;
                let (field, max) = match k.as_str() {
                    "saved_values" => (&mut l.saved_values, voxel_net::players::MAX_KEYS_CEILING),
                    "saved_bytes" => (&mut l.saved_bytes, voxel_net::players::MAX_BYTES_CEILING),
                    "world_values" => (&mut l.world_values, voxel_net::players::WORLD_MAX_KEYS_CEILING),
                    "world_bytes" => (&mut l.world_bytes, voxel_net::players::MAX_BYTES_CEILING),
                    "screen_values" => (&mut l.screen_values, voxel_net::core::MAX_SCREEN_VALUES_CEILING),
                    "players" => (&mut l.players, voxel_net::MAX_PLAYERS_CEILING),
                    "marks" => (&mut l.marks, voxel_net::marks::MAX_MARKS_CEILING),
                    "player_marks" => (&mut l.player_marks, voxel_net::marks::MAX_MARKS_CEILING),
                    _ => {
                        return Err(rt_err(format!(
                            "{W}: unknown setting '{k}'; settings are players, saved_values, saved_bytes, world_values, world_bytes, screen_values, marks and player_marks"
                        )));
                    }
                };
                if !(v.is_finite() && (1.0..=max as f64).contains(&v)) {
                    return Err(rt_err(format!("{W}: {k} must be 1 to {max}")));
                }
                *field = v as usize;
            }
            // More values and no word on bytes: the bytes grow with them, as
            // each value had room for 300 letters before bytes were counted.
            if t.contains_key("saved_values")? && !t.contains_key("saved_bytes")? {
                let room = l.saved_values.saturating_mul(voxel_net::players::BYTES_PER_VALUE);
                l.saved_bytes = l.saved_bytes.max(room.min(voxel_net::players::MAX_BYTES_CEILING));
            }
            *a.limits = l;
            for c in a.clients.values_mut() {
                c.data.max_values = l.saved_values;
                c.data.max_bytes = l.saved_bytes;
            }
            a.world_values.max_values = l.world_values;
            a.world_values.max_bytes = l.world_bytes;
            a.marks.max_shared = l.marks;
            a.marks.max_own = l.player_marks;
            Ok(())
        })?,
    )?;
    set(
        "limits",
        scope.create_function(move |lua, ()| {
            let l = *ac.borrow().limits;
            let t = lua.create_table()?;
            t.raw_set("players", l.players)?;
            t.raw_set("saved_values", l.saved_values)?;
            t.raw_set("saved_bytes", l.saved_bytes)?;
            t.raw_set("world_values", l.world_values)?;
            t.raw_set("world_bytes", l.world_bytes)?;
            t.raw_set("screen_values", l.screen_values)?;
            t.raw_set("marks", l.marks)?;
            t.raw_set("player_marks", l.player_marks)?;
            Ok(t)
        })?,
    )?;
    set(
        "time_left",
        scope.create_function(move |_, ()| {
            let left = this.clock.left(this.now_ns());
            Ok(left as f64 / 1e6)
        })?,
    )?;
    // Wall-clock milliseconds, for scripts to measure their own cost. Not
    // the game's time (that is `game.time`): it differs run to run, so
    // nothing the game does should depend on it.
    set(
        "clock",
        scope.create_function(move |_, ()| Ok(this.epoch.elapsed().as_secs_f64() * 1e3))?,
    )?;
    // Navigation. Path searches are capped per tick and by size, and the
    // time they take does not count against the script time budget
    // (`untimed`, above).
    let path_budget = move |what: &str| -> mlua::Result<()> {
        let mut rt = rt.borrow_mut();
        if rt.paths >= MAX_PATHS_PER_TICK {
            return Err(rt_err(format!(
                "game.{what}: at most {MAX_PATHS_PER_TICK} path searches per tick; spread them over ticks"
            )));
        }
        rt.paths += 1;
        Ok(())
    };
    let nav_opts = move |opts: &Option<Table>| -> mlua::Result<NavCall> {
        let mut c = NavCall {
            p: ac.borrow().sim.nav,
            ..NavCall::default()
        };
        if let Some(o) = opts {
            if let Some(n) = o.get::<Option<f64>>("max_nodes")? {
                c.p.max_nodes = (n.max(1.0) as usize).min(MAX_PATH_NODES);
            }
            if o.get::<Option<bool>>("jump")? == Some(false) {
                c.p.jump_up = 0.0;
                c.p.leap_speed = 0.0;
            }
            if let Some(d) = o.get::<Option<f64>>("max_drop")? {
                c.p.max_drop = d.clamp(0.0, 20.0);
            }
            c.run = o.get::<Option<bool>>("run")?.unwrap_or(false);
            c.later = o.get::<Option<bool>>("later")?.unwrap_or(false);
            c.whole = o.get::<Option<bool>>("whole")?.unwrap_or(false);
            let only = o
                .get::<Option<Vec<String>>>("areas")
                .map_err(|_| rt_err("areas: a list of area names or tags"))?;
            let ignore = o
                .get::<Option<Vec<String>>>("ignore_areas")
                .map_err(|_| rt_err("ignore_areas: a list of area names or tags"))?;
            if only.is_some() || ignore.is_some() {
                c.pick = Some(voxel_sim::sim::AreaPick {
                    only,
                    ignore: ignore.unwrap_or_default(),
                });
            }
        }
        Ok(c)
    };
    let path_table = |lua: &Lua, path: &voxel_sim::NavPath| -> mlua::Result<Table> {
        let t = lua.create_table()?;
        let pts = lua.create_table()?;
        for (i, w) in path.points.iter().enumerate() {
            let p = pos_table(lua, w.pos)?;
            if w.jump {
                p.raw_set("jump", true)?;
            }
            pts.raw_set(i + 1, p)?;
        }
        t.raw_set("points", pts)?;
        t.raw_set("length", path.length)?;
        t.raw_set("complete", path.complete)?;
        Ok(t)
    };
    set(
        "path",
        scope.create_function(move |lua, (from, to, opts): (Value, Value, Option<Table>)| {
            let a = vec3(&from, "game.path: from")?;
            let b = vec3(&to, "game.path: to")?;
            path_budget("path")?;
            let mut c = nav_opts(&opts)?;
            // `body = id`: search as that character would walk (its size,
            // step and jump).
            if let Some(o) = &opts
                && let Some(id) = o.get::<Option<u32>>("body")?
            {
                let a = ac.borrow();
                if !a.sim.entities.contains_key(&EntityId(id)) {
                    return Err(rt_err(format!("game.path: there is no entity {id}")));
                }
                c.p = c.p.with_body(&a.sim.params_of(EntityId(id)));
            }
            let mut acc = ac.borrow_mut();
            let areas = acc.sim.areas_for(&c.pick.clone().unwrap_or_default());
            let mut r = Err(voxel_sim::nav::NavError::NoStart);
            untimed(&mut || r = voxel_sim::nav::find_path_in(&mut *acc.world, &c.p, &areas, a, b));
            match r {
                Ok(path) => Ok(Value::Table(path_table(lua, &path)?)),
                Err(_) => Ok(Value::Nil),
            }
        })?,
    )?;
    set(
        "walk_to",
        scope.create_function(move |_, (id, to, opts): (u32, Value, Option<Table>)| {
            let b = vec3(&to, "game.walk_to: pos")?;
            let c = nav_opts(&opts)?;
            if !c.later {
                path_budget("walk_to")?;
            }
            let mut guard = ac.borrow_mut();
            let acc = &mut **guard;
            let keep = std::mem::replace(&mut acc.sim.nav, c.p);
            match c.pick.clone() {
                Some(p) => drop(acc.sim.area_picks.insert(EntityId(id), p)),
                None => drop(acc.sim.area_picks.remove(&EntityId(id))),
            }
            let r = if c.later {
                acc.sim
                    .walk_to_later(&mut *acc.world, EntityId(id), b, c.run, None, c.whole)
                    .map(|()| true)
            } else {
                let mut r = Err(String::new());
                untimed(&mut || r = acc.sim.walk_to_with(&mut *acc.world, EntityId(id), b, c.run, c.whole));
                r.map(|path| path.complete)
            };
            acc.sim.nav = keep;
            match r {
                Ok(all_the_way) => Ok(Value::Boolean(all_the_way)),
                Err(e) if e.starts_with("there is nowhere") => Ok(Value::Nil),
                Err(e) => Err(rt_err(format!("game.walk_to: {e}"))),
            }
        })?,
    )?;
    set(
        "follow",
        scope.create_function(move |_, (id, target, distance, opts): (u32, u32, Option<f64>, Option<Table>)| {
            let c = nav_opts(&opts)?;
            if !c.later {
                path_budget("follow")?;
            }
            let mut guard = ac.borrow_mut();
            let acc = &mut **guard;
            let d = distance.filter(|d| d.is_finite()).unwrap_or(2.0);
            let keep = std::mem::replace(&mut acc.sim.nav, c.p);
            match c.pick.clone() {
                Some(p) => drop(acc.sim.area_picks.insert(EntityId(id), p)),
                None => drop(acc.sim.area_picks.remove(&EntityId(id))),
            }
            let r = if c.later {
                acc.sim.follow_later(&mut *acc.world, EntityId(id), EntityId(target), d, c.run)
            } else {
                let mut r = Err(String::new());
                untimed(&mut || {
                    r = acc
                        .sim
                        .follow(&mut *acc.world, EntityId(id), EntityId(target), d, c.run)
                        .map(|_| ())
                });
                r
            };
            acc.sim.nav = keep;
            match r {
                Ok(()) => Ok(true),
                Err(e) if e.starts_with("there is nowhere") => Ok(false),
                Err(e) => Err(rt_err(format!("game.follow: {e}"))),
            }
        })?,
    )?;
    set(
        "canvas",
        scope.create_function(move |_, (player, name, opts): (u32, String, Value)| {
            const W: &str = "game.canvas";
            use voxel_net::canvas::{self, Canvas};
            let mut a = ac.borrow_mut();
            let slot = a
                .clients
                .values_mut()
                .find(|c| c.entity.0 == player)
                .ok_or_else(|| rt_err(format!("{W}: {player} is not a player in the game")))?;
            let t = match opts {
                Value::Nil => {
                    let had = slot.canvases.remove(&name).is_some();
                    if had {
                        slot.canvases_gone.push(name);
                    }
                    return Ok(had);
                }
                Value::Table(t) => t,
                _ => {
                    return Err(rt_err(format!(
                        "{W}: give {{w = 256, h = 256, fill = \"#000000\", smooth = false}}, or nil to remove it"
                    )));
                }
            };
            if name.is_empty() || name.chars().count() > 64 {
                return Err(rt_err(format!("{W}: a name of 1 to 64 letters")));
            }
            let side = |k: &str| -> mlua::Result<usize> {
                let v = t.get::<Option<f64>>(k)?.unwrap_or(0.0);
                if !(v.is_finite() && v >= 1.0 && v <= canvas::MAX_SIDE as f64) {
                    return Err(rt_err(format!("{W}: {k} is 1 to {} cells", canvas::MAX_SIDE)));
                }
                Ok(v as usize)
            };
            let (w, h) = (side("w")?, side("h")?);
            let fill = match t.get::<Option<String>>("fill")? {
                Some(f) => canvas::colour(&f).ok_or_else(|| rt_err(format!("{W}: fill is a colour like \"#203040\"")))?,
                None => 0,
            };
            let smooth = t.get::<Option<bool>>("smooth")?.unwrap_or(false);
            if !slot.canvases.contains_key(&name) && slot.canvases.len() >= canvas::MAX_CANVASES {
                return Err(rt_err(format!("{W}: at most {} canvases a player", canvas::MAX_CANVASES)));
            }
            slot.canvases_gone.retain(|g| g != &name);
            slot.canvases.insert(name, Canvas::new(w, h, fill, smooth));
            Ok(true)
        })?,
    )?;
    set(
        "paint",
        scope.create_function(move |_, (player, name, cells): (u32, String, Table)| {
            const W: &str = "game.paint";
            let mut a = ac.borrow_mut();
            let slot = a
                .clients
                .values_mut()
                .find(|c| c.entity.0 == player)
                .ok_or_else(|| rt_err(format!("{W}: {player} is not a player in the game")))?;
            let Some(c) = slot.canvases.get_mut(&name) else {
                return Err(rt_err(format!(
                    "{W}: player {player} has no canvas '{name}'; make it with game.canvas"
                )));
            };
            let n = cells.raw_len();
            if n % 3 != 0 {
                return Err(rt_err(format!("{W}: cells come in threes: {{x, y, colour, x, y, colour, ...}}")));
            }
            let mut colours: std::collections::HashMap<String, u32> = Default::default();
            let mut painted = 0;
            for i in (1..=n).step_by(3) {
                let x: f64 = cells.raw_get(i)?;
                let y: f64 = cells.raw_get(i + 1)?;
                let colour = match cells.raw_get::<Value>(i + 2)? {
                    Value::Integer(v) => ((v as u32) << 8) | 0xff,
                    Value::Number(v) => ((v as u32) << 8) | 0xff,
                    Value::String(s) => {
                        let s = s.to_string_lossy();
                        match colours.get(&s) {
                            Some(&c) => c,
                            None => {
                                let c = voxel_net::canvas::colour(&s)
                                    .ok_or_else(|| rt_err(format!("{W}: '{s}' is not a colour like \"#203040\"")))?;
                                colours.insert(s, c);
                                c
                            }
                        }
                    }
                    _ => return Err(rt_err(format!("{W}: a colour is \"#rrggbb\" or 0xrrggbb"))),
                };
                if c.set(x.floor() as i64, y.floor() as i64, colour) {
                    painted += 1;
                }
            }
            Ok(painted)
        })?,
    )?;
    set(
        "nav_area",
        scope.create_function(move |_, (name, place, opts): (String, Value, Option<Table>)| {
            const W: &str = "game.nav_area";
            let mut a = ac.borrow_mut();
            if place.is_nil() {
                return Ok(a.sim.nav_areas.remove(&name).is_some());
            }
            if name.is_empty() || name.chars().count() > 64 {
                return Err(rt_err(format!("{W}: a name of 1 to 64 letters")));
            }
            let Value::Table(t) = &place else {
                return Err(rt_err(format!(
                    "{W}: give a box {{min = {{x, y, z}}, max = {{x, y, z}}}}, or nil to remove it"
                )));
            };
            let lo = vec3(&t.get::<Value>("min")?, &format!("{W}: min"))?;
            let hi = vec3(&t.get::<Value>("max")?, &format!("{W}: max"))?;
            let (mut cost, mut closed, mut tag) = (1.0, false, String::new());
            if let Some(o) = &opts {
                for pair in o.pairs::<String, Value>() {
                    let (k, v) = pair?;
                    match (k.as_str(), v) {
                        ("cost", Value::Number(n)) => cost = n,
                        ("cost", Value::Integer(n)) => cost = n as f64,
                        ("closed", Value::Boolean(b)) => closed = b,
                        ("tag", Value::String(s)) => tag = s.to_string_lossy(),
                        (k, _) => {
                            return Err(rt_err(format!(
                                "{W}: option '{k}' is not one of cost (a number), closed (true or false), tag (text)"
                            )));
                        }
                    }
                }
            }
            if !(cost.is_finite() && (0.1..=100.0).contains(&cost)) {
                return Err(rt_err(format!("{W}: cost is 0.1 to 100 (1: as anywhere else; 0.5: half)")));
            }
            if !a.sim.nav_areas.contains_key(&name) && a.sim.nav_areas.len() >= voxel_sim::sim::MAX_NAV_AREAS {
                return Err(rt_err(format!(
                    "{W}: at most {} areas; remove some with game.nav_area(name, nil)",
                    voxel_sim::sim::MAX_NAV_AREAS
                )));
            }
            let area = voxel_sim::NavArea {
                min: lo.min(hi),
                max: lo.max(hi),
                cost,
                closed,
            };
            a.sim.nav_areas.insert(name, voxel_sim::sim::NamedArea { area, tag });
            Ok(true)
        })?,
    )?;
    set(
        "nav_areas",
        scope.create_function(move |lua, ()| {
            let a = ac.borrow();
            let out = lua.create_table()?;
            for (name, n) in &a.sim.nav_areas {
                let t = lua.create_table()?;
                t.set("min", pos_table(lua, n.area.min.to_array())?)?;
                t.set("max", pos_table(lua, n.area.max.to_array())?)?;
                t.set("cost", n.area.cost)?;
                t.set("closed", n.area.closed)?;
                t.set("tag", n.tag.as_str())?;
                out.set(name.as_str(), t)?;
            }
            Ok(out)
        })?,
    )?;
    set(
        "set_path_budget",
        scope.create_function(move |_, nodes: f64| {
            if !nodes.is_finite() || nodes < 1.0 {
                return Err(rt_err("game.set_path_budget: give a number of squares, 1 or more"));
            }
            ac.borrow_mut().sim.nav_budget = (nodes as usize).min(MAX_PATH_NODES * 4);
            Ok(())
        })?,
    )?;
    set("path_budget", scope.create_function(move |_, ()| Ok(ac.borrow().sim.nav_budget))?)?;
    set(
        "stop",
        scope.create_function(move |_, id: u32| Ok(ac.borrow_mut().sim.stop_walking(EntityId(id))))?,
    )?;
    set(
        "walking",
        scope.create_function(move |_, id: u32| {
            Ok(ac
                .borrow()
                .sim
                .entities
                .get(&EntityId(id))
                .and_then(|e| e.walk.as_ref())
                .is_some_and(|w| !w.arrived || w.follow.is_some())
                || ac.borrow().sim.searching(EntityId(id)))
        })?,
    )?;
    let eye = move |v: &Value, what: &str| -> mlua::Result<DVec3> {
        match v {
            Value::Integer(_) | Value::Number(_) => {
                let id = match v {
                    Value::Integer(n) => *n as u32,
                    Value::Number(n) => *n as u32,
                    _ => unreachable!(),
                };
                let a = ac.borrow();
                let e = a
                    .sim
                    .entities
                    .get(&EntityId(id))
                    .ok_or_else(|| rt_err(format!("{what}: there is no entity {id}")))?;
                let up = if e.character.is_some() {
                    a.sim.eye_height_of(EntityId(id))
                } else {
                    e.size.map_or(0.5, |s| s[1] * 0.8)
                };
                Ok(e.pos() + DVec3::new(0.0, up, 0.0))
            }
            v => vec3(v, what),
        }
    };
    set(
        "can_see",
        scope.create_function(move |_, (a, b): (Value, Value)| {
            let pa = eye(&a, "game.can_see: from")?;
            let pb = eye(&b, "game.can_see: to")?;
            if (pb - pa).length() > 500.0 {
                return Ok(false);
            }
            let mut acc = ac.borrow_mut();
            let mut seen = false;
            untimed(&mut || seen = voxel_sim::nav::line_of_sight(&mut *acc.world, pa, pb));
            Ok(seen)
        })?,
    )?;
    combat::bind(scope, this, ac)?;
    light::bind(scope, this, ac)?;
    movement::bind(scope, this, ac)?;
    pad::bind(scope, this, ac)?;
    marks::bind(scope, this, ac)?;
    flares::bind(scope, this, ac)?;
    acting::bind(scope, this, ac)?;
    bodies::bind(scope, this, ac)?;
    friends::bind(scope, this, ac)?;
    time::bind(scope, this, ac)?;
    set(
        "require",
        scope.create_function(move |_, name: String| this.load_module(&name).map_err(|e| rt_err(describe(&e))))?,
    )?;
    Ok(())
}

#[allow(dead_code)]
fn _assert_send() {
    fn is_send<T: Send>() {}
    is_send::<ScriptRules>();
}

/// `text` with " (N times this tick)" on its first line.
fn trace_count(text: &str, n: u32) -> String {
    trace_suffix(text, &format!("({n} times this tick)"))
}

/// `text` with `suffix` at the end of its first line.
fn trace_suffix(text: &str, suffix: &str) -> String {
    match text.split_once('\n') {
        Some((first, rest)) => format!("{first} {suffix}\n{rest}"),
        None => format!("{text} {suffix}"),
    }
}

/// `game.ask(persona, player, text, fn(reply, info))`.
fn ask(
    this: &ScriptRules,
    ac: &RefCell<&mut CoreAccess<'_>>,
    persona: String,
    player: Option<u32>,
    text: String,
    f: Function,
) -> mlua::Result<()> {
    use crate::brain::{AskRequest, NpcAi, Provider, live_brain};
    let now = ac.borrow().sim.tick;
    let ai = {
        let loaded = this.rt.borrow().asks.ai.clone();
        match loaded {
            Some(a) => a,
            None => {
                let root = match &this.project_root {
                    Some(r) => r.clone(),
                    None => ac
                        .borrow()
                        .session
                        .project_root()
                        .map_err(|_| rt_err("game.ask: no project is open (npc_ai.toml lives in the project)"))?,
                };
                let a = NpcAi::load(&root)
                    .map_err(|e| rt_err(format!("game.ask: {e}")))?
                    .ok_or_else(|| rt_err("game.ask: the project has no npc_ai.toml; write one with the npc_ai_save tool"))?;
                let a = Arc::new(a);
                this.rt.borrow_mut().asks.ai = Some(a.clone());
                a
            }
        }
    };
    let Some(p) = ai.persona.get(&persona) else {
        return Err(rt_err(format!(
            "game.ask: no persona '{persona}' in npc_ai.toml; personas: {}",
            ai.persona.keys().cloned().collect::<Vec<_>>().join(", ")
        )));
    };
    let text: String = text.chars().filter(|c| !c.is_control()).take(ai.max_input_chars as usize).collect();
    let script = this.rt.borrow().current.clone();
    let mut rt = this.rt.borrow_mut();
    let asks = &mut rt.asks;
    asks.seq += 1;
    let id = asks.seq;
    if asks.pending.len() >= 256 {
        return Err(rt_err("game.ask: 256 questions are already waiting for answers"));
    }
    let mut pending = PendingAsk {
        script,
        f,
        persona: persona.clone(),
        player,
        text: text.clone(),
        at: now,
        live: false,
    };
    let answer = |text: String, source: &'static str, reason: String| Answer {
        text,
        source,
        reason,
        tokens_in: 0,
        tokens_out: 0,
    };
    if let Some(r) = p.rule_reply(&text) {
        asks.ready.push((id, answer(r.to_string(), "rules", "a rule matched".into())));
    } else {
        let why = match (ai.provider, live_brain()) {
            (Provider::Rules, _) => Err("provider is rules".to_string()),
            (Provider::Claude, None) => Err("no live AI here (tools, tests and bots use rules and fallback lines)".to_string()),
            (Provider::Claude, Some(b)) => match asks.budget.try_spend(&ai, now, player, TICK_HZ as u64) {
                Ok(()) => {
                    let history = player
                        .and_then(|pl| asks.memory.get(&(persona.clone(), pl)))
                        .map(|m| m.iter().cloned().collect())
                        .unwrap_or_default();
                    b.send(AskRequest {
                        id,
                        model: ai.model.clone(),
                        effort: ai.effort.clone(),
                        max_output_tokens: ai.max_output_tokens,
                        system: ai.system(p),
                        history,
                        text: text.clone(),
                    });
                    pending.live = true;
                    Ok(())
                }
                Err(e) => Err(e),
            },
        };
        if let Err(reason) = why {
            let line = fallback_line(asks, &persona, p);
            asks.ready.push((id, answer(line, "fallback", reason)));
        }
    }
    asks.pending.insert(id, pending);
    Ok(())
}

fn fallback_line(asks: &mut Asks, persona: &str, p: &crate::brain::Persona) -> String {
    if p.fallback.is_empty() {
        return "...".into();
    }
    let n = asks.fallback_turn.entry(persona.to_string()).or_insert(0);
    let line = p.fallback[*n % p.fallback.len()].clone();
    *n += 1;
    line
}

impl ScriptRules {
    /// Hand finished `game.ask` answers to their callbacks: rule and
    /// fallback answers on the tick after the ask, live ones when they
    /// arrive (or a fallback line after the timeout).
    fn deliver_asks(&self, ac: &RefCell<&mut CoreAccess<'_>>) {
        let now = ac.borrow().sim.tick;
        let mut out: Vec<(u64, Answer)> = Vec::new();
        {
            let mut rt = self.rt.borrow_mut();
            let asks = &mut rt.asks;
            if asks.pending.is_empty() {
                return;
            }
            let ready = std::mem::take(&mut asks.ready);
            for (id, a) in ready {
                if asks.pending.get(&id).is_some_and(|p| p.at < now) {
                    out.push((id, a));
                } else {
                    asks.ready.push((id, a));
                }
            }
            if asks.pending.values().any(|p| p.live)
                && let Some(b) = crate::brain::live_brain()
            {
                for r in b.take() {
                    if !asks.pending.contains_key(&r.id) {
                        continue;
                    }
                    let ai = asks.ai.clone().expect("asked");
                    let a = match r.text {
                        Some(t) if !t.trim().is_empty() => Answer {
                            text: t.trim().chars().take(ai.max_reply_chars as usize).collect(),
                            source: "ai",
                            reason: String::new(),
                            tokens_in: r.input_tokens,
                            tokens_out: r.output_tokens,
                        },
                        _ => {
                            let pa = &asks.pending[&r.id];
                            let persona = pa.persona.clone();
                            let line = fallback_line(asks, &persona, &ai.persona[&persona]);
                            Answer {
                                text: line,
                                source: "fallback",
                                reason: r.error.unwrap_or_else(|| "empty reply".into()),
                                tokens_in: r.input_tokens,
                                tokens_out: r.output_tokens,
                            }
                        }
                    };
                    out.push((r.id, a));
                }
            }
            if let Some(ai) = asks.ai.clone() {
                let limit = (ai.timeout_s * TICK_HZ as f32) as u64;
                let late: Vec<u64> = asks
                    .pending
                    .iter()
                    .filter(|(id, p)| p.live && now.saturating_sub(p.at) > limit && !out.iter().any(|o| o.0 == **id))
                    .map(|(id, _)| *id)
                    .collect();
                for id in late {
                    let persona = asks.pending[&id].persona.clone();
                    let line = fallback_line(asks, &persona, &ai.persona[&persona]);
                    out.push((
                        id,
                        Answer {
                            text: line,
                            source: "fallback",
                            reason: format!("no answer in {} s", ai.timeout_s),
                            tokens_in: 0,
                            tokens_out: 0,
                        },
                    ));
                }
            }
        }
        out.sort_by_key(|o| o.0);
        for (id, a) in out {
            let Some(p) = self.rt.borrow_mut().asks.pending.remove(&id) else {
                continue;
            };
            if a.source != "fallback"
                && let Some(pl) = p.player
            {
                let mut rt = self.rt.borrow_mut();
                let keep = rt.asks.ai.as_ref().map_or(0, |ai| ai.persona[&p.persona].memory) as usize;
                if keep > 0 {
                    let m = rt.asks.memory.entry((p.persona.clone(), pl)).or_default();
                    m.push_back((p.text.clone(), a.text.clone()));
                    while m.len() > keep {
                        m.pop_front();
                    }
                }
            }
            let wait = now.saturating_sub(p.at) as f64 * DT;
            ac.borrow_mut().log.push(LogLine::Info(format!(
                "[npc {}] {:?} -> {:?} ({}{}{})",
                p.persona,
                p.text,
                a.text,
                a.source,
                if a.reason.is_empty() {
                    String::new()
                } else {
                    format!(": {}", a.reason)
                },
                if a.tokens_in + a.tokens_out > 0 {
                    format!(", {} + {} tokens", a.tokens_in, a.tokens_out)
                } else {
                    String::new()
                }
            )));
            let info = (|| -> mlua::Result<Table> {
                let t = self.lua.create_table()?;
                t.raw_set("source", a.source)?;
                t.raw_set("reason", a.reason.as_str())?;
                t.raw_set("tokens_in", a.tokens_in)?;
                t.raw_set("tokens_out", a.tokens_out)?;
                t.raw_set("wait_s", wait)?;
                t.raw_set("persona", p.persona.as_str())?;
                if let Some(pl) = p.player {
                    t.raw_set("player", pl)?;
                }
                Ok(t)
            })();
            match info {
                Ok(info) => {
                    self.call(ac, &p.script, &p.f, (a.text, info), "the answer to game.ask");
                    self.settle(ac);
                }
                Err(e) => self.failed(ac, &p.script, &e),
            }
        }
    }
}

/// How `game.play` puts a clip on: `{over = "torso", fade = 0.1, once = true}`.
struct PlayOptions {
    over: Option<String>,
    fade: Option<f64>,
    once: bool,
    speed: f64,
    from: f64,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            over: None,
            fade: None,
            once: false,
            speed: 1.0,
            from: 0.0,
        }
    }
}

/// A Luau number, whole or not; anything else is not a number.
fn number(v: &Value) -> f64 {
    match v {
        Value::Integer(n) => *n as f64,
        Value::Number(n) => *n,
        _ => f64::NAN,
    }
}

/// The fastest a clip plays, times its own speed.
const MAX_PLAY_SPEED: f64 = 20.0;
const PLAY_SPEEDS: &str = "0 to 20 (1: as it was made, 0.5: half as fast, 0: held)";

fn play_options(opts: Option<Table>) -> mlua::Result<PlayOptions> {
    let mut out = PlayOptions::default();
    let Some(t) = opts else { return Ok(out) };
    for pair in t.pairs::<String, Value>() {
        let (k, v) = pair?;
        match (k.as_str(), v) {
            ("over", Value::String(s)) => out.over = Some(s.to_str()?.to_string()),
            // The parts the clip has keys for.
            ("over", Value::Boolean(b)) => out.over = b.then(|| "*".to_string()),
            ("once", Value::Boolean(b)) => out.once = b,
            ("fade", Value::Number(n)) if (0.0..=10.0).contains(&n) => out.fade = Some(n),
            ("fade", Value::Integer(n)) if (0..=10).contains(&n) => out.fade = Some(n as f64),
            ("speed" | "from", v @ (Value::Number(_) | Value::Integer(_))) => {
                let n = number(&v);
                match k.as_str() {
                    "speed" if (0.0..=MAX_PLAY_SPEED).contains(&n) => out.speed = n,
                    "from" if n >= 0.0 => out.from = n,
                    "speed" => return Err(rt_err(format!("game.play: speed is {PLAY_SPEEDS}"))),
                    _ => return Err(rt_err("game.play: from is seconds into the clip, 0 or more")),
                }
            }
            ("speed", _) => return Err(rt_err(format!("game.play: speed is {PLAY_SPEEDS}"))),
            ("from", _) => return Err(rt_err("game.play: from is seconds into the clip, 0 or more")),
            ("over", _) => return Err(rt_err("game.play: over is a part's name, or true for the parts the clip moves")),
            ("once", _) => return Err(rt_err("game.play: once is true or false")),
            ("fade", _) => return Err(rt_err("game.play: fade is 0 to 10 seconds")),
            _ => {
                return Err(rt_err(format!(
                    "game.play: there is no option '{k}' (over, once, fade, speed, from)"
                )));
            }
        }
    }
    Ok(out)
}
/// Data from the engine as scripts know it: positions and sizes as
/// {x, y, z}, not as lists.
fn in_script(lua: &Lua, v: &impl serde::Serialize) -> mlua::Result<Value> {
    use serde_json::Value as Json;
    fn point(v: &mut Json) {
        if let Json::Array(a) = v
            && let [x, y, z] = &a[..]
        {
            *v = serde_json::json!({"x": x, "y": y, "z": z});
        }
    }
    fn walk(v: &mut Json) {
        match v {
            Json::Array(a) => a.iter_mut().for_each(walk),
            Json::Object(o) => {
                for (k, v) in o.iter_mut() {
                    match (k.as_str(), &mut *v) {
                        ("pos" | "door" | "way_in" | "water" | "size", v) => point(v),
                        ("points" | "bridges", Json::Array(a)) => a.iter_mut().for_each(point),
                        (_, v) => walk(v),
                    }
                }
            }
            _ => {}
        }
    }
    let mut v = serde_json::to_value(v).map_err(|e| rt_err(e.to_string()))?;
    walk(&mut v);
    lua.to_value(&v)
}
