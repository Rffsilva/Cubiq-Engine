//! Telemetry: what real players do in a shipped game, recorded on the
//! game server and read back as a report an AI can act on.
//!
//! [`Recorder`] wraps the game's rules and writes one JSON line per thing
//! that happened to `telemetry/<time>-<world>-<source>.jsonl` in the
//! project: joins and leaves, a position every few seconds, respawns
//! (a jump of more than 4 m), triggers entered, dialogue answers, chat
//! lines (counted, never their text) and the game's own `game.track`
//! events. Players are a short hash of their name with a salt that stays
//! on the server.
//!
//! [`analyse`] turns the files into a [`Report`]: how long plays last,
//! how far players get through the game's tracked steps, where they quit,
//! die and stand idle, a heat map, and findings with fixes.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_sim::{EntityId, SimEvent, TICK_HZ};

use crate::core::{CoreAccess, GameRules};

/// Folder in the project.
pub const DIR: &str = "telemetry";
/// Seconds between position samples.
pub const SAMPLE_S: u64 = 2;
/// Lines written per file at most (a long-running server starts a new
/// file after this many).
pub const MAX_LINES: u64 = 500_000;

/// One line of a telemetry file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Line {
    Start {
        /// Unix seconds.
        at: u64,
        world: String,
        /// "players" (a real server) or "bots" (a play session).
        source: String,
    },
    Join {
        tick: u64,
        p: String,
    },
    Leave {
        tick: u64,
        p: String,
        pos: [f32; 3],
    },
    Pos {
        tick: u64,
        p: String,
        pos: [f32; 3],
    },
    Respawn {
        tick: u64,
        p: String,
        from: [f32; 3],
        to: [f32; 3],
    },
    Trigger {
        tick: u64,
        p: String,
        name: String,
    },
    Choice {
        tick: u64,
        p: String,
        dialogue: String,
    },
    Chat {
        tick: u64,
        p: String,
    },
    Track {
        tick: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        p: Option<String>,
        name: String,
        value: f64,
    },
}

impl Line {
    fn tick(&self) -> u64 {
        match self {
            Line::Start { .. } => 0,
            Line::Join { tick, .. }
            | Line::Leave { tick, .. }
            | Line::Pos { tick, .. }
            | Line::Respawn { tick, .. }
            | Line::Trigger { tick, .. }
            | Line::Choice { tick, .. }
            | Line::Chat { tick, .. }
            | Line::Track { tick, .. } => *tick,
        }
    }
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The project's salt for player hashes (made once, kept on the server).
fn salt(dir: &Path) -> String {
    let p = dir.join("salt");
    if let Ok(s) = std::fs::read_to_string(&p)
        && !s.trim().is_empty()
    {
        return s.trim().to_string();
    }
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    let s: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let _ = std::fs::write(&p, &s);
    s
}

fn f3(p: DVec3) -> [f32; 3] {
    [
        (p.x * 10.0).round() as f32 / 10.0,
        (p.y * 10.0).round() as f32 / 10.0,
        (p.z * 10.0).round() as f32 / 10.0,
    ]
}

struct Writer {
    dir: PathBuf,
    world: String,
    source: String,
    file: Option<std::io::BufWriter<std::fs::File>>,
    lines: u64,
    salt: String,
    names: HashMap<EntityId, String>,
    last: HashMap<EntityId, DVec3>,
}

impl Writer {
    fn open(&mut self) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut n = 0;
        let path = loop {
            let p = self.dir.join(format!("{at}-{}-{}-{n}.jsonl", self.world, self.source));
            if !p.exists() {
                break p;
            }
            n += 1;
        };
        match std::fs::File::create(&path) {
            Ok(f) => {
                self.file = Some(std::io::BufWriter::new(f));
                self.lines = 0;
                let start = Line::Start {
                    at,
                    world: self.world.clone(),
                    source: self.source.clone(),
                };
                self.write(&start);
            }
            Err(e) => log::warn!("telemetry: {}: {e}", path.display()),
        }
    }

    fn write(&mut self, l: &Line) {
        if self.lines >= MAX_LINES {
            self.file = None;
            self.open();
        }
        if let Some(f) = &mut self.file
            && let Ok(s) = serde_json::to_string(l)
        {
            let _ = writeln!(f, "{s}");
            self.lines += 1;
        }
    }

    fn id(&mut self, e: EntityId, name: &str) -> String {
        let salt = &self.salt;
        self.names
            .entry(e)
            .or_insert_with(|| format!("{:012x}", fnv(&format!("{salt}:{name}")) & 0xffff_ffff_ffff))
            .clone()
    }

    fn join(&mut self, tick: u64, e: EntityId, name: &str) {
        if !self.names.contains_key(&e) {
            let p = self.id(e, name);
            self.write(&Line::Join { tick, p });
        }
    }

    fn observe(&mut self, core: &CoreAccess<'_>, events: &[SimEvent]) {
        let tick = core.sim.tick;
        let pos = |e: EntityId| core.sim.entities.get(&e).map(|x| DVec3::from_array(x.pos));
        let player_of = |e: EntityId| core.sim.players.values().find(|p| p.entity == e).map(|p| p.name.clone());
        // Players already in the game when recording started.
        let present: Vec<(EntityId, String)> = core.sim.players.values().map(|p| (p.entity, p.name.clone())).collect();
        for (e, name) in &present {
            let joined_now = events
                .iter()
                .any(|ev| matches!(ev, SimEvent::PlayerJoined { entity, .. } if entity == e));
            if !joined_now {
                self.join(tick, *e, name);
            }
        }
        for ev in events {
            match ev {
                SimEvent::PlayerJoined { entity, name, .. } => self.join(tick, *entity, name),
                SimEvent::PlayerLeft { entity, name, .. } => {
                    let p = self.id(*entity, name);
                    let at = self.last.remove(entity).unwrap_or_default();
                    self.write(&Line::Leave { tick, p, pos: f3(at) });
                    self.names.remove(entity);
                }
                SimEvent::TriggerEnter { trigger_name, entity, .. } => {
                    if let Some(n) = player_of(*entity) {
                        let p = self.id(*entity, &n);
                        self.write(&Line::Trigger {
                            tick,
                            p,
                            name: trigger_name.clone(),
                        });
                    }
                }
                SimEvent::DialogueChoice { entity, dialogue, .. } => {
                    if let Some(n) = player_of(*entity) {
                        let p = self.id(*entity, &n);
                        self.write(&Line::Choice {
                            tick,
                            p,
                            dialogue: dialogue.clone(),
                        });
                    }
                }
                SimEvent::Chat { entity, .. } => {
                    if let Some(n) = player_of(*entity) {
                        let p = self.id(*entity, &n);
                        self.write(&Line::Chat { tick, p });
                    }
                }
                SimEvent::Track { entity, name, value } => {
                    let p = entity.and_then(|e| player_of(e).map(|n| self.id(e, &n)));
                    self.write(&Line::Track {
                        tick,
                        p,
                        name: name.clone(),
                        value: *value,
                    });
                }
                _ => {}
            }
        }
        let players: Vec<(EntityId, String)> = core.sim.players.values().map(|p| (p.entity, p.name.clone())).collect();
        let sample = tick.is_multiple_of(SAMPLE_S * TICK_HZ as u64);
        for (e, name) in players {
            let Some(now) = pos(e) else { continue };
            let p = self.id(e, &name);
            if let Some(before) = self.last.get(&e).copied()
                && before.distance(now) > 4.0
            {
                self.write(&Line::Respawn {
                    tick,
                    p: p.clone(),
                    from: f3(before),
                    to: f3(now),
                });
            }
            self.last.insert(e, now);
            if sample {
                self.write(&Line::Pos { tick, p, pos: f3(now) });
            }
        }
        if tick.is_multiple_of(5 * TICK_HZ as u64)
            && let Some(f) = &mut self.file
        {
            let _ = f.flush();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some(f) = &mut self.file {
            let _ = f.flush();
        }
    }
}

/// Records telemetry for a running game. Clone it into [`Recorder::wrap`]
/// each time the rules are replaced (scripts reloaded).
#[derive(Clone)]
pub struct Recorder(Arc<Mutex<Writer>>);

impl Recorder {
    /// Start a file in `<project>/telemetry/`. `source` is "players" for
    /// a real server, "bots" for play sessions.
    pub fn start(project_root: &Path, world: &str, source: &str) -> Result<Self, String> {
        let dir = project_root.join(DIR);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut w = Writer {
            salt: salt(&dir),
            dir,
            world: world.into(),
            source: source.into(),
            file: None,
            lines: 0,
            names: HashMap::new(),
            last: HashMap::new(),
        };
        w.open();
        Ok(Self(Arc::new(Mutex::new(w))))
    }

    /// The game's rules with this recorder watching each tick.
    pub fn wrap(&self, inner: Option<Box<dyn GameRules>>) -> Box<dyn GameRules> {
        Box::new(Watched { rec: self.clone(), inner })
    }

    pub fn flush(&self) {
        if let Some(f) = &mut self.0.lock().unwrap_or_else(|e| e.into_inner()).file {
            let _ = f.flush();
        }
    }
}

struct Watched {
    rec: Recorder,
    inner: Option<Box<dyn GameRules>>,
}

impl GameRules for Watched {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        if let Some(r) = self.inner.as_mut() {
            r.on_tick(core, events);
        }
        self.rec.0.lock().unwrap_or_else(|e| e.into_inner()).observe(core, events);
    }

    fn profile(&self) -> crate::core::Profile {
        self.inner.as_ref().map(|r| r.profile()).unwrap_or_default()
    }

    fn profile_reset(&mut self) {
        if let Some(r) = self.inner.as_mut() {
            r.profile_reset();
        }
    }

    fn eval(&mut self, core: &mut CoreAccess<'_>, ask: &crate::core::EvalAsk) -> Result<crate::core::Eval, String> {
        match self.inner.as_mut() {
            Some(r) => r.eval(core, ask),
            None => Err("this game has no scripts".into()),
        }
    }
}

// ---------------------------------------------------------------- reading

/// Telemetry files of a project, newest first.
pub fn files(project_root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(project_root.join(DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    v.sort();
    v.reverse();
    v
}

/// Read one file (bad lines are skipped and counted).
pub fn read(path: &Path) -> (Vec<Line>, usize) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut bad = 0;
    let lines = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match serde_json::from_str(l) {
            Ok(x) => Some(x),
            Err(_) => {
                bad += 1;
                None
            }
        })
        .collect();
    (lines, bad)
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Report {
    pub files: usize,
    pub source: String,
    /// Plays: one player from join to leave (or the end of the file).
    pub plays: usize,
    pub players: usize,
    pub median_play_min: f64,
    pub p90_play_min: f64,
    /// Plays shorter than a minute.
    pub left_within_1_min: usize,
    /// The game's game.track events and triggers, in the order players
    /// first reach them (median), with the share of plays that do.
    pub funnel: Vec<Step>,
    /// Where players were when they left (8 m cells, most first).
    pub quit_spots: Vec<Spot>,
    /// Where players respawned from (deaths, falls).
    pub death_spots: Vec<Spot>,
    /// Where players stood still for 30 s or more.
    pub idle_spots: Vec<Spot>,
    pub chats_per_play: f64,
    /// Top-down map of where players spent time: x across, z down, 8 m
    /// cells, ' ' none, '.' a little ... '9' the most.
    pub heat: Vec<String>,
    /// [x, z] of the heat map's top-left cell corner, metres.
    pub heat_origin: [f64; 2],
    /// What looks wrong, most important first.
    pub findings: Vec<Finding>,
    pub bad_lines: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Step {
    /// "track:<name>" or "trigger:<name>".
    pub step: String,
    pub plays: usize,
    pub share: f64,
    pub median_first_s: f64,
    /// Share of the previous step's plays that reached this one.
    pub kept: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Spot {
    /// Cell centre [x, y, z], metres.
    pub at: [f64; 3],
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Finding {
    /// "high", "medium" or "low".
    pub severity: String,
    pub kind: String,
    pub detail: String,
    pub fix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
}

const CELL: f64 = 8.0;

fn cell(p: [f32; 3]) -> (i64, i64, i64) {
    (
        (p[0] as f64 / CELL).floor() as i64,
        (p[1] as f64 / CELL).floor() as i64,
        (p[2] as f64 / CELL).floor() as i64,
    )
}

fn spots(m: &HashMap<(i64, i64, i64), usize>) -> Vec<Spot> {
    let mut v: Vec<_> = m.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    v.into_iter()
        .take(5)
        .map(|(c, n)| Spot {
            at: [(c.0 as f64 + 0.5) * CELL, (c.1 as f64 + 0.5) * CELL, (c.2 as f64 + 0.5) * CELL],
            count: *n,
        })
        .collect()
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

#[derive(Default)]
struct Play {
    start: u64,
    end: u64,
    first: BTreeMap<String, u64>,
    last_pos: Option<[f32; 3]>,
    still_since: Option<(u64, [f32; 3])>,
    chats: usize,
}

/// Read files into a report. `source`: "players", "bots" or "all".
pub fn analyse(paths: &[PathBuf], source: &str) -> Report {
    let mut r = Report {
        source: source.into(),
        ..Report::default()
    };
    let mut plays: Vec<Play> = Vec::new();
    let mut players = std::collections::HashSet::new();
    let (mut quits, mut deaths, mut idle, mut heat) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    for path in paths {
        let (lines, bad) = read(path);
        r.bad_lines += bad;
        let file_source = lines.iter().find_map(|l| match l {
            Line::Start { source, .. } => Some(source.clone()),
            _ => None,
        });
        if source != "all" && file_source.as_deref() != Some(source) {
            continue;
        }
        r.files += 1;
        let mut open: HashMap<String, Play> = HashMap::new();
        let end = lines.last().map_or(0, Line::tick);
        for l in &lines {
            match l {
                Line::Join { tick, p } => {
                    players.insert(p.clone());
                    if let Some(old) = open.insert(
                        p.clone(),
                        Play {
                            start: *tick,
                            end: *tick,
                            ..Play::default()
                        },
                    ) {
                        plays.push(old);
                    }
                }
                Line::Leave { tick, p, pos } => {
                    if let Some(mut pl) = open.remove(p) {
                        pl.end = *tick;
                        *quits.entry(cell(*pos)).or_insert(0) += 1;
                        plays.push(pl);
                    }
                }
                Line::Pos { tick, p, pos } => {
                    *heat.entry((cell(*pos).0, cell(*pos).2)).or_insert(0usize) += 1;
                    if let Some(pl) = open.get_mut(p) {
                        pl.end = *tick;
                        pl.last_pos = Some(*pos);
                        match pl.still_since {
                            Some((t0, at))
                                if (at[0] - pos[0]).abs() < 1.0 && (at[1] - pos[1]).abs() < 1.0 && (at[2] - pos[2]).abs() < 1.0 =>
                            {
                                if tick - t0 == 30 * TICK_HZ as u64 {
                                    *idle.entry(cell(*pos)).or_insert(0) += 1;
                                }
                            }
                            _ => pl.still_since = Some((*tick, *pos)),
                        }
                    }
                }
                Line::Respawn { p, from, .. } => {
                    *deaths.entry(cell(*from)).or_insert(0) += 1;
                    if let Some(pl) = open.get_mut(p) {
                        pl.still_since = None;
                    }
                }
                Line::Trigger { tick, p, name } => {
                    if let Some(pl) = open.get_mut(p) {
                        pl.first.entry(format!("trigger:{name}")).or_insert(tick - pl.start);
                    }
                }
                Line::Track {
                    tick, p: Some(p), name, ..
                } => {
                    if let Some(pl) = open.get_mut(p) {
                        pl.first.entry(format!("track:{name}")).or_insert(tick - pl.start);
                    }
                }
                Line::Chat { p, .. } => {
                    if let Some(pl) = open.get_mut(p) {
                        pl.chats += 1;
                    }
                }
                _ => {}
            }
        }
        for (_, mut pl) in open {
            pl.end = pl.end.max(end);
            if let Some(pos) = pl.last_pos {
                *quits.entry(cell(pos)).or_insert(0) += 1;
            }
            plays.push(pl);
        }
    }
    r.plays = plays.len();
    r.players = players.len();
    let mut mins: Vec<f64> = plays.iter().map(|p| (p.end - p.start) as f64 / TICK_HZ as f64 / 60.0).collect();
    r.left_within_1_min = mins.iter().filter(|m| **m < 1.0).count();
    r.median_play_min = (median(&mut mins) * 10.0).round() / 10.0;
    r.p90_play_min = mins.get(mins.len() * 9 / 10).copied().map_or(0.0, |m| (m * 10.0).round() / 10.0);
    r.chats_per_play = if plays.is_empty() {
        0.0
    } else {
        plays.iter().map(|p| p.chats).sum::<usize>() as f64 / plays.len() as f64
    };
    // Funnel: steps by median first time.
    let mut steps: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for p in &plays {
        for (k, t) in &p.first {
            steps.entry(k.clone()).or_default().push(*t as f64 / TICK_HZ as f64);
        }
    }
    let mut funnel: Vec<Step> = steps
        .into_iter()
        .map(|(k, mut ts)| Step {
            step: k,
            plays: ts.len(),
            share: if plays.is_empty() {
                0.0
            } else {
                ts.len() as f64 / plays.len() as f64
            },
            median_first_s: (median(&mut ts) * 10.0).round() / 10.0,
            kept: 1.0,
        })
        .collect();
    funnel.sort_by(|a, b| a.median_first_s.total_cmp(&b.median_first_s).then(b.plays.cmp(&a.plays)));
    let mut prev = plays.len();
    for s in &mut funnel {
        s.kept = if prev == 0 { 0.0 } else { (s.plays as f64 / prev as f64).min(1.0) };
        s.share = (s.share * 100.0).round() / 100.0;
        s.kept = (s.kept * 100.0).round() / 100.0;
        prev = s.plays;
    }
    r.funnel = funnel;
    r.quit_spots = spots(&quits);
    r.death_spots = spots(&deaths);
    r.idle_spots = spots(&idle);
    // Heat map.
    if !heat.is_empty() {
        let (x0, x1) = (heat.keys().map(|k| k.0).min().unwrap(), heat.keys().map(|k| k.0).max().unwrap());
        let (z0, z1) = (heat.keys().map(|k| k.1).min().unwrap(), heat.keys().map(|k| k.1).max().unwrap());
        let (x1, z1) = (x1.min(x0 + 63), z1.min(z0 + 63));
        let top = *heat.values().max().unwrap() as f64;
        r.heat_origin = [x0 as f64 * CELL, z0 as f64 * CELL];
        for z in z0..=z1 {
            let row: String = (x0..=x1)
                .map(|x| match heat.get(&(x, z)) {
                    None => ' ',
                    Some(n) => {
                        let f = (*n as f64 / top * 9.0).ceil() as u32;
                        if f <= 1 { '.' } else { char::from_digit(f.min(9), 10).unwrap() }
                    }
                })
                .collect();
            r.heat.push(row);
        }
    }
    r.findings = findings(&r);
    r
}

fn findings(r: &Report) -> Vec<Finding> {
    let mut f = Vec::new();
    if r.plays == 0 {
        return f;
    }
    let bounce = r.left_within_1_min as f64 / r.plays as f64;
    if bounce > 0.3 {
        f.push(Finding {
            severity: "high".into(),
            kind: "bounce".into(),
            detail: format!("{:.0}% of plays end within a minute", bounce * 100.0),
            fix: "make the first minute clear and rewarding: a goal on screen (HUD), something to do within 10 s".into(),
            at: None,
        });
    }
    for w in r.funnel.windows(2) {
        if w[1].kept < 0.6 && w[0].plays >= 3 {
            f.push(Finding {
                severity: if w[1].kept < 0.3 { "high" } else { "medium" }.into(),
                kind: "drop_off".into(),
                detail: format!(
                    "only {:.0}% of plays that reach {} go on to {}",
                    w[1].kept * 100.0,
                    w[0].step,
                    w[1].step
                ),
                fix: format!(
                    "look at what stands between {} and {}: is the way shown, is it too hard? Compare with a playtest_report",
                    w[0].step, w[1].step
                ),
                at: None,
            });
        }
    }
    if r.funnel.is_empty() {
        f.push(Finding {
            severity: "medium".into(),
            kind: "no_steps".into(),
            detail: "no tracked steps: the report cannot say how far players get".into(),
            fix: "call game.track(\"coin\", player) / game.track(\"win\", player) at the game's milestones".into(),
            at: None,
        });
    }
    if let Some(d) = r.death_spots.first()
        && d.count as f64 >= (r.plays as f64 * 0.25).max(3.0)
    {
        f.push(Finding {
            severity: "medium".into(),
            kind: "death_spot".into(),
            detail: format!("{} respawns from one 8 m spot", d.count),
            fix: "look there (render_view or world_text_map): a gap too wide, an enemy too strong, a missing rail?".into(),
            at: Some(d.at),
        });
    }
    if let Some(q) = r.quit_spots.first()
        && q.count as f64 >= (r.plays as f64 * 0.3).max(3.0)
    {
        f.push(Finding {
            severity: "medium".into(),
            kind: "quit_spot".into(),
            detail: format!("{} of {} plays ended at one spot", q.count, r.plays),
            fix: "players give up here: check it is not a dead end or a wall they cannot see past".into(),
            at: Some(q.at),
        });
    }
    if let Some(i) = r.idle_spots.first()
        && i.count >= 3
    {
        f.push(Finding {
            severity: "low".into(),
            kind: "idle_spot".into(),
            detail: format!("players stood still 30 s or more here {} times", i.count),
            fix: "they may be lost or waiting: show where to go next, or shorten the wait".into(),
            at: Some(i.at),
        });
    }
    let rank = |s: &str| match s {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    };
    f.sort_by_key(|x| rank(&x.severity));
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, lines: &[Line]) -> PathBuf {
        let p = dir.join(name);
        let text: String = lines.iter().map(|l| serde_json::to_string(l).unwrap() + "\n").collect();
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn funnel_quits_deaths_and_findings() {
        let tmp = tempfile::tempdir().unwrap();
        let mut lines = vec![Line::Start {
            at: 1,
            world: "w".into(),
            source: "players".into(),
        }];
        // Ten players: all get a coin, three win; four die at the same pit.
        for i in 0..10u64 {
            let p = format!("p{i}");
            let t0 = i * 1000;
            lines.push(Line::Join { tick: t0, p: p.clone() });
            lines.push(Line::Pos {
                tick: t0 + 60,
                p: p.clone(),
                pos: [4.0, 1.0, 4.0],
            });
            lines.push(Line::Track {
                tick: t0 + 300,
                p: Some(p.clone()),
                name: "coin".into(),
                value: 1.0,
            });
            if i < 4 {
                lines.push(Line::Respawn {
                    tick: t0 + 400,
                    p: p.clone(),
                    from: [20.0, -5.0, 3.0],
                    to: [0.0, 1.0, 0.0],
                });
            }
            if i < 3 {
                lines.push(Line::Track {
                    tick: t0 + 900,
                    p: Some(p.clone()),
                    name: "win".into(),
                    value: 1.0,
                });
            }
            lines.push(Line::Leave {
                tick: t0 + 950,
                p,
                pos: [20.0, 1.0, 3.0],
            });
        }
        let f = write(tmp.path(), "a.jsonl", &lines);
        let bots = write(
            tmp.path(),
            "b.jsonl",
            &[Line::Start {
                at: 2,
                world: "w".into(),
                source: "bots".into(),
            }],
        );
        let r = analyse(&[f, bots], "players");
        assert_eq!((r.files, r.plays, r.players), (1, 10, 10));
        assert_eq!(r.funnel[0].step, "track:coin");
        assert_eq!(r.funnel[1].step, "track:win");
        assert_eq!(r.funnel[1].kept, 0.3);
        assert_eq!(r.death_spots[0].count, 4);
        assert_eq!(r.quit_spots[0].count, 10);
        assert!(r.findings.iter().any(|x| x.kind == "drop_off"), "{:?}", r.findings);
        assert!(r.findings.iter().any(|x| x.kind == "death_spot"));
        assert!(!r.heat.is_empty());
    }
}
