//! What a bot perceives, in words: the stream an AI player reads instead
//! of pictures.
//!
//! An observation is written for one bot, from its point of view: where it
//! is and which way it faces, what its screen says, what changed since it
//! last looked (items, health, quest steps, things that appeared or went,
//! sounds it heard, messages), the things around it (each tagged with a
//! letter that stays the same from look to look, with the direction as a
//! clock face from where the bot faces, whether a wall hides it and the
//! first step of a path to it) and a small map of the ground around it in
//! characters. The same data comes as text (few tokens, for reading) or
//! JSON (for programs).
//!
//! Directions: the map has north up. North is -z and east is +x (yaw 0
//! faces east, 90 faces south). A clock direction is relative to where
//! the bot faces: 12 o'clock is ahead, 3 is to the right, 6 behind.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, ApiResult, Cancel};
use voxel_net::breaking::Breaks;
use voxel_sim::{EntityId, SimEvent, TICK_HZ, VoxelWorld};

use super::{BotInput, PlaySession, StepReport, StepSpec, Until};

/// How long a way that was found is followed before looking again, in
/// ticks (doors open, bridges fall).
const ROUTE_TICKS: u64 = 300;

/// Most things listed in one observation (they are tagged A to Z).
pub const MAX_THINGS: usize = 26;
/// Most map cells from the bot to the map's edge.
pub const MAX_MAP: u32 = 24;
/// Most changes written out; the rest are counted.
const MAX_CHANGES: usize = 24;
/// Within this distance (metres, from the bot's eyes to a thing's middle)
/// a thing can be touched: talked to, hit with a sword, picked up.
pub const REACH_M: f64 = 2.5;
/// Path search budget for one way hint.
const WAY_NODES: usize = 20_000;

// -------------------------------------------------------------- arguments

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ObserveFormat {
    /// Compact text, for reading (default).
    #[default]
    Text,
    /// The same as structured data.
    Json,
    /// Both.
    Both,
}

/// How much an observation shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ObserveOptions {
    /// Things farther than this (metres) are only counted. Default 32.
    #[serde(default = "d_radius")]
    pub radius: f64,
    /// Map size: cells from the bot to the map's edge (10 = a 21 x 21
    /// map); 0 = no map. Up to 24. Default 10.
    #[serde(default = "d_map")]
    pub map: u32,
    /// Map cell size, metres (0.25 to 4). Default 1.
    #[serde(default = "d_cell")]
    pub cell: f64,
    /// Most things listed, nearest first (up to 26). Default 12.
    #[serde(default = "d_things")]
    pub things: usize,
    /// How many of the nearest things get a path hint (`way`: the length
    /// of the walk and where to head first). Up to 8. Default 4.
    #[serde(default = "d_paths")]
    pub paths: usize,
    #[serde(default)]
    pub format: ObserveFormat,
}

fn d_radius() -> f64 {
    32.0
}
fn d_map() -> u32 {
    10
}
fn d_cell() -> f64 {
    1.0
}
fn d_things() -> usize {
    12
}
fn d_paths() -> usize {
    4
}

impl Default for ObserveOptions {
    fn default() -> Self {
        Self {
            radius: d_radius(),
            map: d_map(),
            cell: d_cell(),
            things: d_things(),
            paths: d_paths(),
            format: ObserveFormat::Text,
        }
    }
}

impl ObserveOptions {
    pub fn validate(&self) -> ApiResult<()> {
        if !(self.radius.is_finite() && (1.0..=256.0).contains(&self.radius)) {
            return Err(ApiError::invalid("radius", "1 to 256 metres"));
        }
        if self.map > MAX_MAP {
            return Err(ApiError::invalid("map", format!("0 to {MAX_MAP} cells")));
        }
        if !(self.cell.is_finite() && (0.25..=4.0).contains(&self.cell)) {
            return Err(ApiError::invalid("cell", "0.25 to 4 metres"));
        }
        if self.things > MAX_THINGS {
            return Err(ApiError::invalid("things", format!("0 to {MAX_THINGS}")));
        }
        if self.paths > 8 {
            return Err(ApiError::invalid("paths", "0 to 8"));
        }
        Ok(())
    }
}

/// A thing to walk to or aim at: its letter from the last observation
/// ("B"), its name, "#<id>", or a point [x, y, z].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Target {
    Point([f64; 3]),
    Thing(String),
}

/// One turn of an AI player: what its bot does for a while, then what it
/// perceives.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnSpec {
    /// The bot this player controls.
    pub bot: String,
    /// Ticks to play (30 per second), 1 to 9000. Default 15 (half a
    /// second).
    #[serde(default = "d_ticks")]
    pub ticks: u64,
    /// What the bot does, as in play_step (`move`, `toward`, `yaw`, `jump`,
    /// `run`, `act`, `aim_at`, `chat`, `choose`...); `bot` may be left out.
    #[serde(default, rename = "do", skip_serializing_if = "Option::is_none")]
    pub input: Option<BotInput>,
    /// Walk there by a path around walls, jumping where the path needs it:
    /// a thing's letter ("B"), its name, "#<id>" or a point. The turn ends
    /// early on arrival.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub go_to: Option<Target>,
    /// Aim `do.act` (default "primary") at the middle of this thing: a
    /// letter, name, "#<id>" or a point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub act_on: Option<Target>,
    /// What other bots do meanwhile (each with its `bot`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<BotInput>,
    /// End the turn early (a trigger entered, a message...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Until>,
    #[serde(flatten)]
    pub look: ObserveOptions,
}

fn d_ticks() -> u64 {
    15
}

// ---------------------------------------------------------------- outputs

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Me {
    pub pos: [f64; 3],
    /// Degrees (0 = +x east, 90 = +z south).
    pub yaw: f64,
    /// Compass direction faced: N (-z), NE, E (+x), SE, S, SW, W, NW.
    pub facing: String,
    pub on_ground: bool,
    pub in_water: bool,
    /// Its eyes are under water too: it is diving.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub under_water: bool,
    /// Metres per second, flat.
    pub speed: f64,
    /// [current, full] from the game's health (kit/health), if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<[f64; 2]>,
    /// Material under the feet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing_on: Option<String>,
    /// Trigger zones the bot is inside.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<String>,
    /// A cutscene playing on its screen: controls do nothing until it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watching: Option<String>,
    /// How its body differs from the usual, when a script changed it:
    /// `5.4 m tall (x3 size)`, `hidden`, `slow: speed x0.5, 2.0 s left`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<String>,
}

/// The first part of a path to a thing.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Way {
    /// Metres of walking.
    pub length: f64,
    /// False: no full path was found; it ends as close as it gets.
    pub complete: bool,
    /// Head here first (`toward` this point), or use go_to.
    pub next: [f64; 3],
    /// Jumps (up a ledge) and gap leaps on the way.
    pub jumps: u32,
    pub leaps: u32,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Thing {
    /// Its letter, the same in later observations while it stays listed.
    pub tag: String,
    pub id: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub pos: [f64; 3],
    /// From the bot's eyes to its middle, metres.
    pub distance: f64,
    /// 1 to 12: 12 is ahead, 3 right, 6 behind, 9 left.
    pub clock: u8,
    /// Compass direction: N (-z), NE, E (+x)...
    pub compass: String,
    /// Height of its feet above the bot's feet, metres (negative: below).
    pub above: f64,
    /// False: a wall or the ground is between the bot's eyes and it.
    pub seen: bool,
    /// Close enough to touch (talk, melee, pick up): within 2.5 m.
    pub in_reach: bool,
    /// [hp, max_hp] if it has health.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hp: Option<[f64; 2]>,
    /// How it moved since the last look: "coming closer 2.1 m/s",
    /// "moving away", "moving".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion: Option<String>,
    /// Other details: a zone's size, the clip it plays, its own props.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub way: Option<Way>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Observation {
    pub bot: String,
    pub world: String,
    pub tick: u64,
    pub time_s: f64,
    /// The tick of the bot's previous observation (changes are since
    /// then); None on the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_tick: Option<u64>,
    pub me: Me,
    /// The HUD line and the game screen's texts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screen: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<voxel_net::proto::DialogueView>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, u32>,
    /// One line per quest: title, step, what it asks, progress.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<String>,
    /// What happened since the last observation, in words.
    pub changes: Vec<String>,
    /// The nearest things, nearest first.
    pub things: Vec<Thing>,
    /// Things beyond `radius` or past the list, counted by kind with the
    /// nearest's direction.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub farther: Vec<String>,
    /// Rows of the map, north first (see `legend`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub map: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub legend: String,
    /// What the bot can do right now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub can: Vec<String>,
    /// Why the last turn ended early, if it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_because: Option<String>,
    /// Things this bot saw before that are out of the list now: where it
    /// last saw them and how long ago (play_memory has them all).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remembered: Vec<String>,
    /// The player's own notes (play_memory `note`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub notes: BTreeMap<String, String>,
}

/// What a bot remembers from its last observation, for the changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    tick: u64,
    screen: Vec<String>,
    items: BTreeMap<String, u32>,
    health: Option<f64>,
    quests: BTreeMap<String, (u32, bool)>,
    dialogue: Option<String>,
    /// Listed things: id -> (tag, label, position, distance).
    listed: BTreeMap<u32, (char, String, DVec3, f64)>,
    /// Every entity there was, for "appeared" (by id).
    known: BTreeSet<u32>,
    events: usize,
    messages: usize,
    sounds: usize,
    effects: usize,
    flares: usize,
    cutscenes: usize,
}

// --------------------------------------------------------------- geometry

const COMPASS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];

/// Degrees clockwise from north (-z) of a flat direction.
pub(super) fn bearing(d: DVec3) -> f64 {
    d.x.atan2(-d.z).to_degrees().rem_euclid(360.0)
}

pub(super) fn compass(deg: f64) -> String {
    COMPASS[((deg / 45.0).round() as usize) % 8].to_string()
}

/// Bearing of a yaw (0 = +x = east, 90 = +z = south).
pub(super) fn yaw_bearing(yaw: f64) -> f64 {
    (yaw + 90.0).rem_euclid(360.0)
}

pub(super) fn clock(target_bearing: f64, facing_bearing: f64) -> u8 {
    let rel = (target_bearing - facing_bearing).rem_euclid(360.0);
    match (rel / 30.0).round() as u8 % 12 {
        0 => 12,
        n => n,
    }
}

pub(super) fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

pub(super) fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

pub(super) fn p1(p: DVec3) -> [f64; 3] {
    [r1(p.x), r1(p.y), r1(p.z)]
}

pub(super) fn fmt_p(p: [f64; 3]) -> String {
    format!("({}, {}, {})", p[0], p[1], p[2])
}

pub(super) fn num(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
}

/// The HUD line, then the game screen's values as `key: value` (health
/// is shown with the bot itself).
fn screen_lines(st: &super::BotState) -> Vec<String> {
    let mut out: Vec<String> = st
        .hud
        .iter()
        .flat_map(|h| h.lines())
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    for (k, v) in &st.screen_values {
        if matches!(k.as_str(), "health" | "max_health") {
            continue;
        }
        let v = match v {
            serde_json::Value::String(s) if !s.trim().is_empty() => s.split_whitespace().collect::<Vec<_>>().join(" "),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        out.push(format!("{k}: {v}"));
    }
    // Labels, damage numbers, beams and rings the game draws over the world.
    // Lights last: they say least.
    let (lights, marks): (Vec<_>, Vec<_>) = st.marks.iter().partition(|m| m.starts_with("light "));
    out.extend(marks.iter().chain(&lights).take(12).map(|m| format!("shown: {m}")));
    out
}

/// Entities a player would not see or care about: level markers and
/// invisible script holders.
/// How a character's body differs from everyone's usual one: its size,
/// whether it is hidden, the movement effects on it, what it carries.
/// Empty when nothing does.
pub(super) fn body_notes(sim: &voxel_sim::Sim, e: &voxel_sim::Entity) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(b) = e.props.get(voxel_net::breaking::BREAKS).and_then(|v| Breaks::read(v).ok()) {
        let cracked = e.props.get(voxel_net::breaking::CRACKED).and_then(num).unwrap_or(0.0);
        out.push(match b.strength.value() {
            Some(s) if s.is_finite() && cracked > 0.0 => format!("breakable (strength {s}, {:.0}% cracked)", cracked * 100.0),
            Some(s) if s.is_finite() => format!("breakable (strength {s})"),
            _ => "unbreakable".into(),
        });
    }
    if e.character.is_some() {
        let base = sim.params.height;
        let h = sim.params_of(e.id).height;
        let scale = e.scale.unwrap_or(1.0);
        if (h - base).abs() > base * 0.1 || (scale - 1.0).abs() > 0.05 {
            let word = if h > base * 1.5 {
                "big: "
            } else if h < base * 0.67 {
                "small: "
            } else {
                ""
            };
            let mut t = format!("{word}{} m tall", r1(h));
            if (scale - 1.0).abs() > 0.05 {
                t.push_str(&format!(" (x{} size)", r2(scale)));
            }
            out.push(t);
        }
        out.extend(e.effects.iter().map(|m| super::describe_effect(m, sim.tick)));
    }
    out.extend(crate::contraption::notes(sim, e));
    if e.hidden() {
        out.push("hidden from players".into());
    }
    // What it carries (`game.attach`), as players see it.
    if !e.attached.is_empty() {
        let list: Vec<String> = e.attached.iter().map(|a| format!("{} on {}", a.model, a.part)).collect();
        out.push(format!("carries {}", list.join(", ")));
    }
    if let Some(a) = &e.acting {
        out.extend(aims(sim, a));
    }
    if let Some(d) = &e.drawn {
        out.extend(d.model.iter().map(|m| format!("looks like {m}")));
        out.extend(d.parts.iter().map(|(p, m)| format!("{p} of {m}")));
        let now = sim.tick as f64 * voxel_sim::DT;
        out.extend(d.smears.iter().filter(|s| s.shows(now, d.rate)).map(|s| {
            let how = if s.by < 1.0 { "squashed" } else { "stretched" };
            format!("{} {how} to x{}", s.part.as_deref().unwrap_or("body"), r2(s.by))
        }));
        out.extend(d.rate.map(|r| format!("drawn {r} times a second")));
    }
    out
}

/// What it reaches for and looks at now, in words.
fn aims(sim: &voxel_sim::Sim, a: &voxel_sim::acting::Acting) -> Vec<String> {
    let now = sim.tick as f64 * voxel_sim::DT;
    let goal = |g: &voxel_sim::acting::Goal| match g.entity {
        Some(id) => {
            let name = sim.entities.get(&voxel_sim::EntityId(id)).map_or("", |e| match e.name.as_str() {
                "" => e.kind.as_str(),
                n => n,
            });
            let part = g.part.as_ref().map(|p| format!(" ({p})")).unwrap_or_default();
            format!("{name} #{id}{part}")
        }
        None => format!("({}, {}, {})", r1(g.offset[0]), r1(g.offset[1]), r1(g.offset[2])),
    };
    let mut out = Vec::new();
    for r in a.reach.iter().filter(|r| r.shows(now) > 0.0) {
        let how = if r.shows(now) >= r.weight { "is on" } else { "reaches for" };
        out.push(format!("{} {how} {}", r.part, goal(&r.to)));
    }
    let on = |l: &&voxel_sim::acting::Look| l.until.is_none();
    out.extend(a.look.iter().filter(on).map(|l| format!("{} looks at {}", l.part, goal(&l.to))));
    if a.feet.is_some() {
        out.push("feet follow the ground".into());
    }
    out
}

pub(super) fn hidden(e: &voxel_sim::Entity) -> bool {
    e.hidden()
        || matches!(e.kind.as_str(), "spawn" | "rules")
        || (e.model.is_none() && e.size.is_none() && e.rig.is_none() && e.character.is_none() && e.kind != "debris")
        || e.props.get("hidden").and_then(|v| v.as_bool()) == Some(true)
}

/// How high the middle of an entity is above its `pos`.
pub(super) fn middle_height(e: &voxel_sim::Entity) -> f64 {
    if e.rot.is_some() {
        0.0
    } else if let Some(s) = e.size {
        s[1] / 2.0
    } else if e.character.is_some() || e.rig.is_some() {
        0.9
    } else {
        0.25
    }
}

/// A thing in words: its kind, and its name if it has one.
pub(super) fn what(kind: &str, name: &str) -> String {
    if name.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} \"{name}\"")
    }
}

fn label(e: &voxel_sim::Entity, bot: Option<&str>) -> String {
    let kind = if e.character.is_some() && e.kind == "player" {
        "player"
    } else {
        e.kind.as_str()
    };
    match (bot, e.name.as_str()) {
        (Some(b), _) => format!("{kind} \"{b}\""),
        (None, "") => kind.to_string(),
        (None, n) => format!("{kind} \"{n}\""),
    }
}

/// Props a player would know about a thing (what it gives, what it
/// needs, what it says), not the kit's settings.
const PLAYER_PROPS: &[&str] = &[
    "value", "item", "heal", "key", "locked", "open", "state", "team", "label", "text", "hint", "message", "damage", "price",
];

fn prop_notes(e: &voxel_sim::Entity) -> Vec<String> {
    e.props
        .iter()
        .filter(|(k, _)| PLAYER_PROPS.contains(&k.as_str()))
        .filter_map(|(k, v)| match v {
            serde_json::Value::String(s) if !s.is_empty() && s.len() <= 40 => Some(format!("{k}={s}")),
            serde_json::Value::Number(n) => Some(format!("{k}={n}")),
            serde_json::Value::Bool(b) => Some(format!("{k}={b}")),
            _ => None,
        })
        .take(4)
        .collect()
}

// ------------------------------------------------------------------ the map

/// Map characters, in the order the legend lists them.
const LEGEND: &[(char, &str)] = &[
    ('@', "you"),
    ('.', "floor at your level"),
    ('+', "step up (walk)"),
    ('^', "ledge (jump up)"),
    ('#', "wall or too high"),
    ('-', "lower (walk down)"),
    ('v', "drop over 3 m or no floor"),
    ('~', "water"),
    ('x', "deadly"),
    ('=', "platform"),
];

struct Zone {
    min: DVec3,
    max: DVec3,
}

impl PlaySession {
    fn map_rows(&self, feet: DVec3, o: &ObserveOptions, marks: &BTreeMap<(i32, i32), char>) -> Vec<String> {
        if o.map == 0 {
            return Vec::new();
        }
        let Ok(mut w) = self.core.session.sim_world() else {
            return Vec::new();
        };
        let nav = self.core.sim.nav;
        let vs = w.voxel_size();
        let kill = self.kill_below();
        let deadly: Vec<Zone> = self
            .core
            .sim
            .entities
            .values()
            .filter(|e| e.script.as_deref() == Some("kit/killzone"))
            .filter_map(|e| e.zone())
            .map(|z| Zone { min: z.min, max: z.max })
            .collect();
        let platforms: Vec<Zone> = self
            .core
            .sim
            .entities
            .values()
            .filter(|e| e.kind == "platform")
            .filter_map(|e| e.zone())
            .map(|z| Zone { min: z.min, max: z.max })
            .collect();
        let r = o.map as i32;
        let mut rows = Vec::new();
        for iz in -r..=r {
            let mut row = String::new();
            for ix in -r..=r {
                if let Some(c) = marks.get(&(ix, iz)) {
                    row.push(*c);
                    continue;
                }
                let at = DVec3::new(feet.x + ix as f64 * o.cell, feet.y, feet.z + iz as f64 * o.cell);
                let on_platform = platforms
                    .iter()
                    .any(|z| at.x >= z.min.x && at.x <= z.max.x && at.z >= z.min.z && at.z <= z.max.z && (z.max.y - feet.y).abs() < 3.0);
                let floor = voxel_sim::nav::floor_near(&mut w, &nav, at, 3.0, 6.0);
                let c = match floor {
                    Some(f) => {
                        let wet = w.liquid(IVec3::new(
                            (f.x / vs).floor() as i32,
                            ((f.y + 0.3) / vs).floor() as i32,
                            (f.z / vs).floor() as i32,
                        ));
                        let in_kill = deadly.iter().any(|z| {
                            f.x >= z.min.x && f.x <= z.max.x && f.z >= z.min.z && f.z <= z.max.z && f.y + 0.5 >= z.min.y && f.y <= z.max.y
                        });
                        let dy = f.y - feet.y;
                        if in_kill || kill.is_some_and(|k| f.y < k) {
                            'x'
                        } else if wet {
                            '~'
                        } else if dy.abs() <= 0.3 {
                            '.'
                        } else if dy > 0.0 && dy <= nav.step_up {
                            '+'
                        } else if dy > 0.0 && dy <= nav.jump_up {
                            '^'
                        } else if dy > 0.0 {
                            '#'
                        } else if dy >= -3.0 {
                            '-'
                        } else {
                            'v'
                        }
                    }
                    None => {
                        let v = |y: f64| IVec3::new((at.x / vs).floor() as i32, (y / vs).floor() as i32, (at.z / vs).floor() as i32);
                        if w.liquid(v(feet.y + 0.3)) || w.liquid(v(feet.y - 0.3)) {
                            '~'
                        } else if w.solid(v(feet.y + 1.0)) || w.solid(v(feet.y + 0.3)) {
                            '#'
                        } else {
                            'v'
                        }
                    }
                };
                row.push(if on_platform && matches!(c, 'v' | '-' | 'x' | '~') {
                    '='
                } else {
                    c
                });
            }
            rows.push(row);
        }
        rows
    }

    fn standing_on(&self, feet: DVec3) -> Option<String> {
        let mut w = self.core.session.sim_world().ok()?;
        let vs = w.voxel_size();
        let v = IVec3::new(
            (feet.x / vs).floor() as i32,
            ((feet.y - vs * 0.5) / vs).floor() as i32,
            (feet.z / vs).floor() as i32,
        );
        let m = w.material(v);
        (m != 0).then(|| self.core.session.materials().label(m))
    }

    /// Find a target: a letter from the bot's last observation, "#id", a
    /// name (entity or bot), or a point. Returns the point to go to or aim
    /// at (an entity's middle when `middle`) and the entity.
    pub fn resolve_target(&self, bot: &str, t: &Target, middle: bool, field: &str) -> ApiResult<(DVec3, Option<u32>)> {
        let s = match t {
            Target::Point(p) => {
                if p.iter().any(|x| !x.is_finite() || x.abs() > 1e6) {
                    return Err(ApiError::invalid(field, "must be finite numbers"));
                }
                return Ok((DVec3::from_array(*p), None));
            }
            Target::Thing(s) => s.trim(),
        };
        let mut id = None;
        if s.chars().count() == 1
            && let Some(m) = self.observed.get(bot)
        {
            let c = s.chars().next().unwrap_or(' ').to_ascii_uppercase();
            id = m.listed.iter().find(|(_, v)| v.0 == c).map(|(k, _)| *k);
        }
        if id.is_none()
            && let Some(n) = s.strip_prefix('#')
        {
            id = n.parse().ok();
        }
        if id.is_none() {
            id = self.bot_entity(s);
        }
        if id.is_none() {
            id = self
                .core
                .sim
                .entities
                .values()
                .filter(|e| e.name == s)
                .min_by(|a, b| a.id.0.cmp(&b.id.0))
                .map(|e| e.id.0);
        }
        let e = id.and_then(|i| self.core.sim.entities.get(&EntityId(i))).ok_or_else(|| {
            ApiError::invalid(field, format!("no thing '{s}'"))
                .with_hint("give a letter from the last observation (\"B\"), a name, \"#<id>\" or a point [x, y, z]")
        })?;
        let up = if middle { middle_height(e) } else { 0.0 };
        Ok((e.pos() + DVec3::Y * up, Some(e.id.0)))
    }

    // ------------------------------------------------------------ observe

    /// What `bot` perceives now, and what changed since it last looked
    /// (its memory moves on to now).
    pub fn observe(&mut self, bot: &str, o: &ObserveOptions) -> ApiResult<Observation> {
        o.validate()?;
        let b = self.bot_index(bot, "bot")?;
        let me_id = self.bots[b].client.entity;
        let states = self.bot_states();
        let st = states[b].clone();
        let feet = DVec3::from_array(st.pos);
        let eye = self.eye_of(b);
        let (yaw, _) = self.bots[b].client.look();
        let facing = yaw_bearing(yaw);
        let old = self.observed.get(bot).cloned();
        let health = match (
            st.screen_values.get("health").and_then(num),
            st.screen_values.get("max_health").and_then(num),
        ) {
            (Some(h), Some(m)) => Some([r1(h), r1(m)]),
            (Some(h), None) => Some([r1(h), 100.0]),
            _ => None,
        };
        let bot_of: BTreeMap<u32, String> = self.bots.iter().map(|b| (b.client.entity, b.name.clone())).collect();

        // Things, nearest first.
        let mut near: Vec<(f64, u32)> = Vec::new();
        let mut inside = Vec::new();
        for e in self.core.sim.entities.values() {
            if e.id.0 == me_id || hidden(e) {
                continue;
            }
            if e.kind == "trigger"
                && let Some(z) = e.zone()
                && z.contains(feet + DVec3::Y * 0.1)
            {
                inside.push(if e.name.is_empty() {
                    format!("#{}", e.id.0)
                } else {
                    e.name.clone()
                });
            }
            let d = (e.pos() + DVec3::Y * middle_height(e) - eye).length();
            near.push((d, e.id.0));
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let listed_ids: Vec<(f64, u32)> = near.iter().copied().filter(|(d, _)| *d <= o.radius).take(o.things).collect();
        let listed_set: BTreeSet<u32> = listed_ids.iter().map(|x| x.1).collect();

        // Letters: keep the old one, else the first free. A thing that
        // came back in the same place as one that went (a coin respawned
        // at the start of a round) keeps the letter, and is no change.
        let mut tags: BTreeMap<u32, char> = BTreeMap::new();
        let mut replaced: BTreeSet<u32> = BTreeSet::new();
        if let Some(m) = &old {
            for (_, id) in &listed_ids {
                if let Some(v) = m.listed.get(id) {
                    tags.insert(*id, v.0);
                }
            }
            for (_, id) in &listed_ids {
                if tags.contains_key(id) {
                    continue;
                }
                let Some(e) = self.core.sim.entities.get(&EntityId(*id)) else {
                    continue;
                };
                let w = what(&e.kind, bot_of.get(id).map(String::as_str).unwrap_or(&e.name));
                let twin = m.listed.iter().find(|(old_id, (tag, ow, p, _))| {
                    !self.core.sim.entities.contains_key(&EntityId(**old_id))
                        && !replaced.contains(*old_id)
                        && !tags.values().any(|t| t == tag)
                        && *ow == w
                        && (*p - e.pos()).length() < 0.75
                });
                if let Some((old_id, (tag, ..))) = twin {
                    tags.insert(*id, *tag);
                    replaced.insert(*old_id);
                    replaced.insert(*id);
                }
            }
        }
        let mut free = ('A'..='Z')
            .filter(|c| !tags.values().any(|t| t == c))
            .collect::<Vec<_>>()
            .into_iter();
        for (_, id) in &listed_ids {
            if !tags.contains_key(id) {
                tags.insert(*id, free.next().unwrap_or('?'));
            }
        }

        let dt = old
            .as_ref()
            .map(|m| self.tick().saturating_sub(m.tick) as f64 / TICK_HZ as f64)
            .unwrap_or(0.0);
        let mut things = Vec::new();
        let mut marks: BTreeMap<(i32, i32), char> = BTreeMap::new();
        marks.insert((0, 0), '@');
        let me = EntityId(me_id);
        for (i, (dist, id)) in listed_ids.iter().enumerate() {
            let Some(e) = self.core.sim.entities.get(&EntityId(*id)).cloned() else {
                continue;
            };
            let tag = tags[id];
            let mid = e.pos() + DVec3::Y * middle_height(&e);
            let to = mid - eye;
            let seen = match self.core.hit_scan(eye, to.normalize_or_zero(), to.length().max(0.01), &[me]) {
                None => true,
                Some(h) => h.entity == Some(e.id) || h.distance >= to.length() - 0.3,
            };
            let tb = bearing(e.pos() - feet);
            let hp = match (e.props.get("hp").and_then(num), e.props.get("max_hp").and_then(num)) {
                (Some(h), Some(m)) => Some([r1(h), r1(m)]),
                (Some(h), None) => Some([r1(h), r1(h)]),
                _ => None,
            };
            let motion = old.as_ref().and_then(|m| m.listed.get(id)).and_then(|(_, _, p0, d0)| {
                if dt <= 0.0 {
                    return None;
                }
                let moved = (e.pos() - *p0).length();
                if moved < 0.2 {
                    return None;
                }
                let closer = (d0 - dist) / dt;
                Some(if closer > 0.3 {
                    format!("coming closer {:.1} m/s", closer)
                } else if closer < -0.3 {
                    format!("moving away {:.1} m/s", -closer)
                } else {
                    format!("moving {:.1} m/s", moved / dt)
                })
            });
            let mut notes = Vec::new();
            if e.kind == "trigger" {
                if let Some(s) = e.size {
                    notes.push(format!("zone {}x{}x{} m", r1(s[0]), r1(s[1]), r1(s[2])));
                }
                if inside.contains(&e.name) {
                    notes.push("you are inside".into());
                }
            }
            if e.kind == "platform" {
                notes.push("platform: stand on it to ride".into());
            }
            notes.extend(body_notes(&self.core.sim, &e));
            if let Some(a) = &e.anim {
                notes.push(match a.speed() {
                    1.0 => format!("playing {}", a.clip),
                    0.0 => format!("playing {}, held at {} s", a.clip, r1(a.time(self.core.sim.tick))),
                    s => format!("playing {} at {s} times its speed", a.clip),
                });
            }
            if let Some(w) = &e.walk
                && !w.arrived
            {
                notes.push(match w.follow {
                    Some((f, _)) if f.0 == me_id => "following you".to_string(),
                    _ => "walking".to_string(),
                });
            }
            notes.extend(prop_notes(&e));
            let way = if i < o.paths && *dist > 1.5 {
                self.way(feet, e.pos())
            } else {
                None
            };
            if o.map > 0 {
                let ix = ((e.pos().x - feet.x) / o.cell).round() as i32;
                let iz = ((e.pos().z - feet.z) / o.cell).round() as i32;
                let r = o.map as i32;
                if ix.abs() <= r && iz.abs() <= r {
                    marks.entry((ix, iz)).or_insert(tag);
                }
            }
            things.push(Thing {
                tag: tag.to_string(),
                id: *id,
                kind: e.kind.clone(),
                name: bot_of.get(id).cloned().unwrap_or(e.name.clone()),
                pos: p1(e.pos()),
                distance: r1(*dist),
                clock: clock(tb, facing),
                compass: compass(tb),
                above: r1(e.pos().y - feet.y),
                seen,
                in_reach: *dist <= REACH_M,
                hp,
                motion,
                notes,
                way,
            });
        }

        // Everything else, by kind.
        let mut farther: BTreeMap<String, (usize, f64, DVec3)> = BTreeMap::new();
        for (d, id) in &near {
            if listed_set.contains(id) {
                continue;
            }
            let Some(e) = self.core.sim.entities.get(&EntityId(*id)) else {
                continue;
            };
            let k = farther.entry(e.kind.clone()).or_insert((0, *d, e.pos()));
            k.0 += 1;
        }
        let farther: Vec<String> = farther
            .into_iter()
            .map(|(k, (n, d, p))| {
                let tb = bearing(p - feet);
                format!(
                    "{n} {k}, nearest {:.0} m at {} o'clock ({}) {}",
                    d,
                    clock(tb, facing),
                    compass(tb),
                    fmt_p(p1(p))
                )
            })
            .collect();

        let map = self.map_rows(feet, o, &marks);
        let legend = if map.is_empty() {
            String::new()
        } else {
            let used: BTreeSet<char> = map.iter().flat_map(|r| r.chars()).collect();
            let mut parts: Vec<String> = LEGEND
                .iter()
                .filter(|(c, _)| used.contains(c))
                .map(|(c, t)| format!("{c} {t}"))
                .collect();
            if used.iter().any(|c| c.is_ascii_uppercase()) {
                parts.push("A-Z things".into());
            }
            format!(
                "{} x {} cells of {} m, north (-z) up, east (+x) right. {}",
                map.len(),
                map.len(),
                o.cell,
                parts.join(", ")
            )
        };

        // Changes since the last look.
        let mut changes = Vec::new();
        let (from_ev, from_msg, from_snd, from_fx, from_cut) = match &old {
            Some(m) => (m.events, m.messages, m.sounds, m.effects, m.cutscenes),
            None => (0, 0, 0, 0, 0),
        };
        if old.is_none() {
            changes.push("first look: everything below is new".into());
        }
        let mut screen = screen_lines(&st);
        // Long jobs the game is doing: it is working, not frozen.
        screen.extend(self.core.busy.list.iter().map(|b| format!("game busy: {}", b.describe())));
        // Slow motion: things move slower than they would.
        let tick = self.core.sim.tick;
        screen.extend(
            self.core
                .sim
                .slows
                .list
                .iter()
                .map(|s| format!("slow motion: {}", s.describe(tick))),
        );
        // Looping sounds it hears all the time (rain, music).
        screen.extend(
            self.bots[b]
                .client
                .loops
                .iter()
                .filter(|l| !l.name.is_empty())
                .map(|l| format!("hearing {}", l.describe())),
        );
        if let Some(m) = &old {
            for (k, n) in &st.items {
                let before = m.items.get(k).copied().unwrap_or(0);
                if *n > before {
                    changes.push(format!("got {} {k} (now {n})", n - before));
                } else if *n < before {
                    changes.push(format!("lost {} {k} (now {n})", before - n));
                }
            }
            for (k, before) in &m.items {
                if !st.items.contains_key(k) {
                    changes.push(format!("lost {before} {k} (now 0)"));
                }
            }
            match (m.health, health.map(|h| h[0])) {
                (Some(a), Some(b)) if b < a => changes.push(format!("health {a} -> {b} (lost {})", r1(a - b))),
                (Some(a), Some(b)) if b > a => changes.push(format!("health {a} -> {b} (gained {})", r1(b - a))),
                _ => {}
            }
            for l in &screen {
                if !m.screen.contains(l) {
                    changes.push(format!("screen {l}"));
                }
            }
            for q in &st.quests {
                match m.quests.get(&q.name) {
                    None => changes.push(format!("new quest: {}", q.title)),
                    Some((_, false)) if q.done => changes.push(format!("quest done: {}", q.title)),
                    Some((s, _)) if *s != q.step && !q.done => {
                        changes.push(format!("quest {} moved to step {} of {}", q.title, q.step, q.steps))
                    }
                    _ => {}
                }
            }
            let talk = st.dialogue.as_ref().map(|d| d.name.clone());
            if talk != m.dialogue {
                match &talk {
                    Some(n) => changes.push(format!("a conversation started ({n})")),
                    None => changes.push("the conversation ended".into()),
                }
            }
            for (id, (tag, what, _, _)) in &m.listed {
                if !self.core.sim.entities.contains_key(&EntityId(*id)) && !replaced.contains(id) && !what.starts_with("projectile") {
                    changes.push(format!("{tag} {what} is gone"));
                }
            }
            for (_, id) in &listed_ids {
                if !m.known.contains(id)
                    && !replaced.contains(id)
                    && let Some(e) = self.core.sim.entities.get(&EntityId(*id))
                {
                    changes.push(format!("{} {} appeared", tags[id], label(e, bot_of.get(id).map(String::as_str))));
                }
            }
        }
        let events = self.events.lock().unwrap().clone();
        let mut ev_lines = Vec::new();
        for (_, e) in events.iter().skip(from_ev) {
            let me_is = |x: &EntityId| x.0 == me_id;
            let line = match e {
                SimEvent::PlayerJoined { name, .. } if name != bot => Some(format!("player {name} joined")),
                SimEvent::PlayerLeft { name, .. } if name != bot => Some(format!("player {name} left")),
                SimEvent::TriggerEnter { trigger_name, entity, .. } if me_is(entity) => Some(format!("you entered zone {trigger_name}")),
                SimEvent::TriggerLeave { trigger_name, entity, .. } if me_is(entity) => Some(format!("you left zone {trigger_name}")),
                SimEvent::FellOut { entity } if me_is(entity) => Some("you fell out of the world".into()),
                SimEvent::Broken {
                    name, pieces, gone, by, ..
                } => {
                    let what = if name.is_empty() { "something" } else { name.as_str() };
                    let who = if by.as_ref().is_some_and(me_is) { "you broke" } else { "broken:" };
                    let left = if *gone { "nothing of it stands" } else { "part of it still stands" };
                    Some(format!("{who} {what} into {pieces} pieces, {left}"))
                }
                SimEvent::Collapse {
                    name, min, max, down, by, ..
                } => {
                    let what = if name.is_empty() { "a building" } else { name.as_str() };
                    let c = [(min[0] + max[0]) * 0.5, (min[2] + max[2]) * 0.5];
                    Some(match (down, by.as_ref().is_some_and(me_is)) {
                        (true, _) => format!("{what} at x {:.0}, z {:.0} lies in rubble", c[0], c[1]),
                        (_, true) => format!("you brought down {what} at x {:.0}, z {:.0}: it falls now", c[0], c[1]),
                        _ => format!("{what} at x {:.0}, z {:.0} comes down", c[0], c[1]),
                    })
                }
                SimEvent::JointBroke { name, a, .. } => {
                    let what = if name.is_empty() {
                        "a joint".into()
                    } else {
                        format!("the joint '{name}'")
                    };
                    Some(format!("{what} of {} was pulled apart", self.entity_name(a.0)))
                }
                SimEvent::GotUp { entity } => Some(if me_is(entity) {
                    "you are on your feet again".into()
                } else {
                    format!("{} got up", self.entity_name(entity.0))
                }),
                SimEvent::RunInto { entity, by, speed } => {
                    let by = self.entity_name(by.0);
                    Some(if me_is(entity) {
                        format!("{by} ran into you at {speed:.1} m/s")
                    } else {
                        format!("{by} ran into {} at {speed:.1} m/s", self.entity_name(entity.0))
                    })
                }
                SimEvent::BrokeOff { voxels, .. } => Some(format!("a piece of the world broke off ({voxels} voxels)")),
                SimEvent::ProjectileHit { owner, target, damage, .. } => {
                    let by_me = owner.as_ref().is_some_and(me_is);
                    let on_me = target.as_ref().is_some_and(me_is);
                    let name =
                        |t: &Option<EntityId>| t.map(|t| tags.get(&t.0).map(|c| c.to_string()).unwrap_or_else(|| self.entity_name(t.0)));
                    if by_me {
                        Some(match name(target) {
                            Some(t) => format!("your shot hit {t} ({damage} damage)"),
                            None => "your shot hit the ground or a wall".into(),
                        })
                    } else if on_me {
                        Some(format!(
                            "you were shot by {} ({damage} damage)",
                            name(owner).unwrap_or_else(|| "something".into())
                        ))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(l) = line {
                ev_lines.push(l);
            }
        }
        changes.extend(ev_lines);
        for m in self.messages.iter().skip(from_msg).filter(|m| m.to == bot) {
            changes.push(if m.from.is_empty() {
                format!("message: {}", m.text)
            } else {
                format!("message from {}: {}", m.from, m.text)
            });
        }
        // Sounds: grouped by name, own footsteps left out.
        let mut heard: BTreeMap<String, (usize, Option<[f64; 3]>)> = BTreeMap::new();
        for s in self.sounds.iter().skip(from_snd).filter(|s| s.heard_by == bot) {
            if s.by.as_deref() == Some(bot) {
                continue;
            }
            // Looping sounds that changed.
            if let Some(slot) = &s.slot {
                changes.push(if s.name.is_empty() {
                    format!("{slot} sound went quiet")
                } else {
                    format!("{slot} sound is now {} (looping)", s.name)
                });
                continue;
            }
            let k = heard.entry(s.name.clone()).or_insert((0, s.pos));
            k.0 += 1;
            k.1 = s.pos.or(k.1);
        }
        for (name, (n, pos)) in heard {
            let mut l = format!("heard {name}");
            if n > 1 {
                let _ = write!(l, " x{n}");
            }
            if let Some(p) = pos {
                let p = DVec3::from_array(p);
                let _ = write!(l, " at {} o'clock, {:.0} m", clock(bearing(p - feet), facing), (p - feet).length());
            }
            changes.push(l);
        }
        let mut saw: BTreeMap<String, usize> = BTreeMap::new();
        for f in self.effects.iter().skip(from_fx).filter(|f| f.seen_by == bot) {
            *saw.entry(f.name.clone()).or_default() += 1;
        }
        for (name, n) in saw {
            changes.push(if n > 1 {
                format!("saw effect {name} x{n}")
            } else {
                format!("saw effect {name}")
            });
        }
        // Drawn effects say who and what: an aura on a foe is a warning.
        let mut saw: Vec<(String, usize)> = Vec::new();
        for f in self.flares_after(old.as_ref().map_or(0, |m| m.flares)) {
            if !f.seen_by.iter().any(|b| b == bot) {
                continue;
            }
            let word = match f.change {
                super::flares::FlareChange::Started => "saw",
                super::flares::FlareChange::Stopped => "ended:",
            };
            let line = format!("{word} {}", f.what);
            match saw.iter_mut().find(|s| s.0 == line) {
                Some(s) => s.1 += 1,
                None => saw.push((line, 1)),
            }
        }
        changes.extend(saw.into_iter().map(|(l, n)| if n > 1 { format!("{l} x{n}") } else { l }));
        for c in self.cutscenes.iter().skip(from_cut).filter(|c| c.seen_by == bot) {
            changes.push(format!("cutscene {} started ({:.0} s)", c.name, c.seconds));
        }
        if changes.len() > MAX_CHANGES {
            let more = changes.len() - MAX_CHANGES;
            changes.truncate(MAX_CHANGES);
            changes.push(format!("... and {more} more"));
        }
        if changes.is_empty() {
            changes.push("nothing new".into());
        }

        // What it can do now.
        let mut can = Vec::new();
        if let Some(w) = &st.watching {
            can.push(format!(
                "wait: cutscene {} plays ({:.1} of {:.1} s); controls do nothing until it ends",
                w.name, w.t, w.seconds
            ));
        }
        if let Some(d) = &st.dialogue
            && !d.choices.is_empty()
        {
            can.push(format!("answer with choose 1 to {}", d.choices.len()));
        }
        let reach: Vec<&Thing> = things.iter().filter(|t| t.in_reach && t.kind != "trigger").collect();
        if !reach.is_empty() {
            can.push(format!(
                "touch {}: act \"interact\" (talk, use) or \"primary\" (attack) with act_on its letter",
                reach.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        if things.iter().any(|t| t.hp.is_some() && !t.in_reach && t.seen) {
            can.push("aim at a thing from afar: act_on its letter (\"primary\" uses what you hold, a gun shoots)".into());
        }
        if things.iter().any(|t| t.way.is_some()) {
            can.push("walk to a thing: go_to its letter".into());
        }

        let quests = st
            .quests
            .iter()
            .map(|q| {
                if q.done {
                    format!("{}: done", q.title)
                } else {
                    let mut l = format!("{} (step {} of {})", q.title, q.step, q.steps);
                    if !q.text.is_empty() {
                        let _ = write!(l, ": {}", q.text);
                    }
                    if q.need > 1 {
                        let _ = write!(l, " [{}/{}]", q.have, q.need);
                    }
                    l
                }
            })
            .collect();

        let obs = Observation {
            bot: bot.to_string(),
            world: self.world.clone(),
            tick: self.tick(),
            time_s: r2(self.tick() as f64 / TICK_HZ as f64),
            since_tick: old.as_ref().map(|m| m.tick),
            me: Me {
                pos: [r2(feet.x), r2(feet.y), r2(feet.z)],
                yaw: r1(yaw),
                facing: compass(facing),
                on_ground: st.on_ground,
                in_water: st.in_water,
                under_water: st.under_water,
                speed: r1(glam::DVec2::new(st.vel[0], st.vel[2]).length()),
                health,
                standing_on: if st.on_ground { self.standing_on(feet) } else { None },
                inside,
                watching: st.watching.as_ref().map(|w| w.name.clone()),
                body: self
                    .core
                    .sim
                    .entities
                    .get(&EntityId(me_id))
                    .map(|e| body_notes(&self.core.sim, e))
                    .unwrap_or_default(),
            },
            screen: screen.clone(),
            dialogue: st.dialogue.clone(),
            items: st.items.clone(),
            quests,
            changes,
            things,
            farther,
            map,
            legend,
            can,
            stopped_because: None,
            remembered: Vec::new(),
            notes: BTreeMap::new(),
        };

        let memory = Memory {
            tick: self.tick(),
            screen,
            items: st.items.clone(),
            health: health.map(|h| h[0]),
            quests: st.quests.iter().map(|q| (q.name.clone(), (q.step, q.done))).collect(),
            dialogue: st.dialogue.as_ref().map(|d| d.name.clone()),
            listed: obs
                .things
                .iter()
                .map(|t| {
                    let tag = t.tag.chars().next().unwrap_or('?');
                    (t.id, (tag, what(&t.kind, &t.name), DVec3::from_array(t.pos), t.distance))
                })
                .collect(),
            known: self.core.sim.entities.keys().map(|k| k.0).collect(),
            events: events.len(),
            messages: self.messages.len(),
            sounds: self.sounds.len(),
            effects: self.effects.len(),
            flares: self.flares.total,
            cutscenes: self.cutscenes.len(),
        };
        self.observed.insert(bot.to_string(), memory);
        let mut obs = obs;
        self.remember(bot, &obs);
        obs.remembered = self.recall_lines(bot, feet, facing, &obs, 6);
        obs.notes = self.minds.get(bot).map(|m| m.notes.clone()).unwrap_or_default();
        Ok(obs)
    }

    /// The start of a path from `from` to `to`.
    fn way(&mut self, from: DVec3, to: DVec3) -> Option<Way> {
        let p = self.nav_path(from, to, WAY_NODES).ok()?;
        if p.points.is_empty() {
            return None;
        }
        let next = p
            .points
            .iter()
            .skip(1)
            .find(|w| {
                let q = DVec3::from_array(w.pos);
                glam::DVec2::new(q.x - from.x, q.z - from.z).length() > 0.6 || w.jump || w.leap
            })
            .or(p.points.last())
            .map(|w| w.pos)?;
        Some(Way {
            length: r1(p.length),
            complete: p.complete,
            next: p1(DVec3::from_array(next)),
            jumps: p.points.iter().filter(|w| w.jump).count() as u32,
            leaps: p.points.iter().filter(|w| w.leap).count() as u32,
        })
    }

    // --------------------------------------------------------------- turns

    /// One turn of an AI player: the bot acts (and walks a path when
    /// `go_to` is given) for up to `ticks`, then observes.
    pub fn turn(&mut self, t: &TurnSpec, cancel: &Cancel) -> ApiResult<(StepReport, Observation)> {
        t.look.validate()?;
        let rep = self.act(t, cancel)?;
        let mut obs = self.observe(&t.bot, &t.look)?;
        obs.stopped_because = rep.stopped_because.clone();
        Ok((rep, obs))
    }

    /// The acting half of a turn, without looking: the bot's memory of
    /// what changed stays where it was, so a later observation reports
    /// everything since the last look. Marks the ground walked as visited.
    pub(crate) fn act(&mut self, t: &TurnSpec, cancel: &Cancel) -> ApiResult<StepReport> {
        let b = self.bot_index(&t.bot, "bot")?;
        let mut input = t.input.clone().unwrap_or_default();
        if input.bot.is_empty() {
            input.bot = t.bot.clone();
        } else if input.bot != t.bot {
            return Err(ApiError::invalid("do.bot", format!("this turn is for bot '{}'", t.bot)));
        }
        if let Some(target) = &t.act_on {
            let (p, _) = self.resolve_target(&t.bot, target, true, "act_on")?;
            input.aim_at = Some(super::Place::At(p.to_array()));
            input.aim = None;
            input.act.get_or_insert(voxel_sim::ActionKind::Primary);
        }
        let goal = match &t.go_to {
            Some(g) => {
                if input.r#move.is_some() || input.toward.is_some() {
                    return Err(ApiError::invalid("go_to", "give go_to, or do.move / do.toward, not both"));
                }
                Some(self.resolve_target(&t.bot, g, false, "go_to")?.0)
            }
            None => None,
        };
        let mut inputs = vec![input.clone()];
        inputs.extend(t.others.iter().cloned());
        let Some(goal) = goal else {
            let spec = StepSpec {
                ticks: t.ticks,
                inputs,
                until: t.until.clone(),
                clock: None,
            };
            let rep = self.step(&spec, cancel)?;
            self.mark_visited(&t.bot);
            return Ok(rep);
        };
        if t.ticks == 0 || t.ticks > super::MAX_STEP_TICKS {
            return Err(ApiError::invalid(
                "ticks",
                format!("1 to {} (30 per second)", super::MAX_STEP_TICKS),
            ));
        }
        // Walk the path in short legs, finding it again as the bot moves.
        let mut ran = 0;
        let mut report: Option<StepReport> = None;
        let mut first = true;
        let mut stopped = None;
        let mut path: Vec<voxel_sim::nav::Waypoint> = Vec::new();
        let mut path_tick = 0;
        let mut next = 0usize;
        let mut no_path: Option<String> = None;
        // The path only leads near the goal.
        let mut short = false;
        let mut still_since = 0;
        // Stuck on a post or a corner: this many tries to step round it.
        let mut nudges = 0u32;
        let mut nudge = false;
        // In the air on a leap, to see where it comes down.
        let mut leaping = false;
        let mut still_at = DVec3::splat(f64::MAX);
        let mut found = self.tick();
        if let Some(r) = self.bots[b].route.take()
            && (r.goal - goal).length() < 0.3
            && found < r.found + ROUTE_TICKS
        {
            (path, next, short, nudges, leaping, found) = (r.path, r.next, r.short, r.nudges, r.leaping, r.found);
        }
        while ran < t.ticks {
            let pos = DVec3::from_array(self.bot_states()[b].pos);
            let flat = |a: DVec3, b: DVec3| glam::DVec2::new(a.x - b.x, a.z - b.z).length();
            let on_floor = self.bot_states()[b].on_ground;
            if flat(pos, still_at) > 0.5 {
                (still_at, still_since) = (pos, ran);
            }
            if flat(pos, goal) < 0.6 && (pos.y - goal.y).abs() < 1.5 {
                stopped = Some("arrived".to_string());
                break;
            }
            // Off the path (pushed, fell, or the goal's way changed)?
            let lost = path.get(next).is_none_or(|q| {
                let to = DVec3::from_array(q.pos);
                let from = DVec3::from_array(path[next.saturating_sub(1)].pos);
                let leg = to - from;
                let t = ((pos - from).dot(leg) / leg.length_squared().max(1e-9)).clamp(0.0, 1.0);
                on_floor && ((from + leg * t) - pos).length() > 1.5
            });
            let still = ran >= still_since + 20;
            // A leap that came down short: again from the exact spot.
            let mut missed = false;
            if leaping && on_floor {
                leaping = false;
                missed = path.get(next).is_some_and(|q| q.leap && flat(DVec3::from_array(q.pos), pos) > 0.6);
            }
            if path.is_empty() || missed || ((lost || still) && ran >= path_tick + 20) || ran >= path_tick + 300 {
                nudge = still && !path.is_empty();
                if missed || (lost && path.get(next).is_some_and(|q| q.leap)) {
                    nudges += 1;
                }
                still_since = ran;
                path = self
                    .nav_path(pos, goal, 40_000)
                    .map(|p| {
                        short = !p.complete;
                        p.points
                    })
                    .unwrap_or_else(|e| {
                        no_path = Some(e);
                        vec![voxel_sim::nav::Waypoint {
                            pos: goal.to_array(),
                            jump: false,
                            leap: false,
                        }]
                    });
                path_tick = ran;
                found = self.tick();
                next = 1.min(path.len().saturating_sub(1));
            }
            while next + 1 < path.len() {
                let q = DVec3::from_array(path[next].pos);
                // After a jump that failed (a door post in the way), it
                // starts from the very spot the path says.
                let exact = nudges > 0 && path[next + 1].leap;
                if flat(q, pos) < if exact { 0.15 } else { 0.45 } && (q.y - pos.y).abs() < 1.0 {
                    next += 1;
                } else {
                    break;
                }
            }
            if short && next + 1 >= path.len() && path.last().is_some_and(|q| flat(DVec3::from_array(q.pos), pos) < 0.45) {
                stopped = Some(format!(
                    "as near as there is a way: {:.1} m from it, {:.1} m {}",
                    flat(pos, goal),
                    (goal.y - pos.y).abs(),
                    if goal.y >= pos.y { "below it" } else { "above it" }
                ));
                break;
            }
            let wp = path.get(next).cloned().unwrap_or(voxel_sim::nav::Waypoint {
                pos: goal.to_array(),
                jump: false,
                leap: false,
            });
            let target = DVec3::from_array(wp.pos);
            let on_ground = self.bot_states()[b].on_ground;
            let mut step_input = if first {
                input.clone()
            } else {
                BotInput {
                    bot: t.bot.clone(),
                    run: input.run,
                    ..Default::default()
                }
            };
            let leg = if std::mem::take(&mut nudge) {
                // To one side, then the other, hopping.
                let d = glam::DVec2::new(target.x - pos.x, target.z - pos.z).normalize_or(glam::DVec2::X);
                let side = if nudges.is_multiple_of(2) { 1.0 } else { -1.0 };
                nudges += 1;
                let m = (d * 0.3 + glam::DVec2::new(-d.y, d.x) * side).normalize();
                step_input.r#move = Some([m.x, m.y]);
                step_input.jump = on_ground;
                10
            } else if wp.leap {
                let d = glam::DVec2::new(target.x - pos.x, target.z - pos.z).normalize_or_zero();
                step_input.r#move = Some([d.x, d.y]);
                step_input.run = true;
                step_input.jump = on_ground && next > 0 && flat(DVec3::from_array(path[next - 1].pos), pos) < 0.5;
                leaping |= step_input.jump;
                2
            } else {
                step_input.toward = Some(target.to_array());
                step_input.jump = wp.jump && on_ground && flat(target, pos) < 1.5 && target.y > pos.y + 0.3;
                let leap_next = path.get(next + 1).is_some_and(|w| w.leap);
                if leap_next && nudges > 0 && flat(target, pos) < 1.0 {
                    step_input.run = false;
                }
                if leap_next { 2 } else { 6 }
            };
            let mut legs = vec![step_input];
            if first {
                legs.extend(t.others.iter().cloned());
            }
            let spec = StepSpec {
                ticks: leg.min(t.ticks - ran),
                inputs: legs,
                until: t.until.clone(),
                clock: None,
            };
            let rep = self.step(&spec, cancel)?;
            self.mark_visited(&t.bot);
            ran += rep.ticks_run;
            first = false;
            let why = rep.stopped_because.clone();
            report = Some(match report.take() {
                None => rep,
                Some(mut r) => {
                    r.tick = rep.tick;
                    r.ticks_run += rep.ticks_run;
                    r.game_time_s = rep.game_time_s;
                    r.bots = rep.bots;
                    r.events.extend(rep.events);
                    r.messages.extend(rep.messages);
                    r.sounds.extend(rep.sounds);
                    r.effects.extend(rep.effects);
                    r.flares.extend(rep.flares);
                    r.log.extend(rep.log);
                    r.real_ms += rep.real_ms;
                    r
                }
            });
            // "arrived" from a leg is only the waypoint.
            if let Some(w) = why
                && w != "arrived"
            {
                stopped = Some(w);
                break;
            }
        }
        if no_path.is_none() && stopped.as_deref() != Some("arrived") {
            self.bots[b].route = Some(super::Route {
                goal,
                path,
                next,
                short,
                nudges,
                leaping,
                found,
            });
        }
        let mut rep = match report {
            Some(r) => r,
            None => StepReport {
                tick: self.tick(),
                ticks_run: 0,
                game_time_s: self.tick() as f64 / TICK_HZ as f64,
                stopped_because: None,
                bots: self.bot_states(),
                events: Vec::new(),
                messages: Vec::new(),
                sounds: Vec::new(),
                effects: Vec::new(),
                flares: Vec::new(),
                log: Vec::new(),
                real_ms: 0.0,
            },
        };
        rep.stopped_because = stopped;
        if let Some(e) = no_path {
            rep.log
                .push(format!("go_to found no path ({e}), so {} walked straight towards it", t.bot));
        }
        Ok(rep)
    }
}

// ------------------------------------------------------------------- text

impl Observation {
    /// The observation as compact text: one fact per line, the map last.
    pub fn text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "== {} | tick {} ({:.1} s) | world {} ==",
            self.bot, self.tick, self.time_s, self.world
        );
        if let Some(w) = &self.stopped_because {
            let _ = writeln!(s, "TURN ENDED: {w}");
        }
        let m = &self.me;
        let mut me = format!("YOU at {} facing {}", fmt_p(m.pos), m.facing);
        if m.under_water {
            me.push_str(", under water");
        } else if m.in_water {
            me.push_str(", swimming");
        } else if m.on_ground {
            match &m.standing_on {
                Some(mat) => {
                    let _ = write!(me, ", on {mat}");
                }
                None => me.push_str(", on the ground"),
            }
        } else {
            me.push_str(", in the air");
        }
        if m.speed > 0.2 {
            let _ = write!(me, ", moving {} m/s", m.speed);
        }
        if let Some(h) = m.health {
            let _ = write!(me, "; health {}/{}", h[0], h[1]);
        }
        if !m.inside.is_empty() {
            let _ = write!(me, "; inside zone {}", m.inside.join(", "));
        }
        if !m.body.is_empty() {
            let _ = write!(me, "; {}", m.body.join("; "));
        }
        let _ = writeln!(s, "{me}");
        if let Some(w) = &m.watching {
            let _ = writeln!(s, "WATCHING cutscene {w}");
        }
        if !self.screen.is_empty() {
            let _ = writeln!(s, "SCREEN: {}", self.screen.join(" | "));
        }
        if let Some(d) = &self.dialogue {
            let who = if d.speaker.is_empty() { "someone" } else { d.speaker.as_str() };
            let mut l = format!("TALK {who}: \"{}\"", d.text);
            if !d.choices.is_empty() {
                let opts: Vec<String> = d.choices.iter().enumerate().map(|(i, c)| format!("{} \"{c}\"", i + 1)).collect();
                let _ = write!(l, " -> choose {}", opts.join(", "));
            }
            let _ = writeln!(s, "{l}");
        }
        if !self.items.is_empty() {
            let items: Vec<String> = self.items.iter().map(|(k, n)| format!("{k} x{n}")).collect();
            let _ = writeln!(s, "ITEMS: {}", items.join(", "));
        }
        for q in &self.quests {
            let _ = writeln!(s, "QUEST {q}");
        }
        match self.since_tick {
            Some(t) => {
                let _ = writeln!(s, "SINCE tick {t}:");
            }
            None => {
                let _ = writeln!(s, "SINCE start:");
            }
        }
        for c in &self.changes {
            let _ = writeln!(s, "- {c}");
        }
        if self.things.is_empty() {
            let _ = writeln!(s, "NEAR: nothing");
        } else {
            let _ = writeln!(s, "NEAR (o'clock from where you face; 12 ahead, 3 right, 6 behind):");
        }
        for t in &self.things {
            let what = if t.name.is_empty() {
                t.kind.clone()
            } else {
                format!("{} \"{}\"", t.kind, t.name)
            };
            let mut l = format!("{} {what} {} m at {} o'clock ({})", t.tag, t.distance, t.clock, t.compass);
            if t.above.abs() >= 0.5 {
                let _ = write!(l, ", {:+} m", t.above);
            }
            let _ = write!(l, " {}", fmt_p(t.pos));
            if !t.seen {
                l.push_str(", hidden");
            }
            if t.in_reach {
                l.push_str(", IN REACH");
            }
            if let Some(h) = t.hp {
                let _ = write!(l, ", hp {}/{}", h[0], h[1]);
            }
            if let Some(mo) = &t.motion {
                let _ = write!(l, ", {mo}");
            }
            for n in &t.notes {
                let _ = write!(l, ", {n}");
            }
            if let Some(w) = &t.way {
                let _ = write!(l, "; path {} m", w.length);
                if !w.complete {
                    l.push_str(" (no full path)");
                }
                if w.jumps > 0 {
                    let _ = write!(l, ", {} jump{}", w.jumps, if w.jumps > 1 { "s" } else { "" });
                }
                if w.leaps > 0 {
                    let _ = write!(l, ", {} gap{}", w.leaps, if w.leaps > 1 { "s" } else { "" });
                }
                let _ = write!(l, ", first to {}", fmt_p(w.next));
            }
            let _ = writeln!(s, "{l}");
        }
        for f in &self.farther {
            let _ = writeln!(s, "FARTHER: {f}");
        }
        for r in &self.remembered {
            let _ = writeln!(s, "REMEMBER: {r}");
        }
        for (k, v) in &self.notes {
            let _ = writeln!(s, "NOTE {k}: {v}");
        }
        if !self.can.is_empty() {
            let _ = writeln!(s, "YOU CAN: {}", self.can.join("; "));
        }
        if !self.map.is_empty() {
            let _ = writeln!(s, "MAP {}", self.legend);
            for r in &self.map {
                let _ = writeln!(s, "{r}");
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions() {
        // North is -z, east +x.
        assert_eq!(compass(bearing(DVec3::new(0.0, 0.0, -1.0))), "N");
        assert_eq!(compass(bearing(DVec3::new(1.0, 0.0, 0.0))), "E");
        assert_eq!(compass(bearing(DVec3::new(0.0, 0.0, 1.0))), "S");
        assert_eq!(compass(bearing(DVec3::new(-1.0, 0.0, -1.0))), "NW");
        // Yaw 0 faces +x (east); yaw 90 faces +z (south).
        assert_eq!(compass(yaw_bearing(0.0)), "E");
        assert_eq!(compass(yaw_bearing(90.0)), "S");
        // Facing east: north is on the left (9), south on the right (3).
        let f = yaw_bearing(0.0);
        assert_eq!(clock(bearing(DVec3::new(1.0, 0.0, 0.0)), f), 12);
        assert_eq!(clock(bearing(DVec3::new(0.0, 0.0, 1.0)), f), 3);
        assert_eq!(clock(bearing(DVec3::new(-1.0, 0.0, 0.0)), f), 6);
        assert_eq!(clock(bearing(DVec3::new(0.0, 0.0, -1.0)), f), 9);
    }
}
