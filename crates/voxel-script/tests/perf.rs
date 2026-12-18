//! Speed and sameness of the game server tick and of running scripts.
//!
//! - `same_results_server` (run by default): a small game stepped for a
//!   few seconds, with a fingerprint of where everything ended up compared
//!   with what the engine gave before collision and path finding were
//!   optimised.
//! - `bench_server` and `bench_luau` (ignored; run them in release): time
//!   a busy server tick and the cost of the script time budget. See
//!   docs/performance.md.
//!
//! `PERF_PRINT=1` prints the fingerprint instead of checking it.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Instant;

use glam::{DVec3, IVec3};
use serde_json::json;
use voxel_api::{Cancel, Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{CoreAccess, GameRules, ServerCore};
use voxel_script::{Script, ScriptRules};
use voxel_sim::{Entity, EntityId, SimEvent};

/// A terrain world with `bots` characters to walk about and `extras`
/// other entities (triggers, props, platforms), and a server playing it.
/// Returns the server and each bot's two ends to walk between.
fn server(dir: &Path, bots: usize, extras: usize) -> (ServerCore, Vec<(EntityId, DVec3, DVec3)>) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.join("src")),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "terrain", &json!({"style": "gentle"}), 1, "", true).unwrap();
    let ground = |s: &Session, x: f64, z: f64| s.ground_height(&[[x, z]], &Cancel::default()).unwrap()[0].height.unwrap();
    let place = |s: &mut Session, v: serde_json::Value| s.entity_place(&serde_json::from_value(v).unwrap()).unwrap().id;
    let y = ground(&s, 0.5, 0.5);
    place(&mut s, json!({"kind": "spawn", "pos": [0.5, y, 0.5]}));
    for i in 0..extras {
        let (x, z) = ((i % 10) as f64 * 4.0 - 18.0, (i / 10) as f64 * 4.0 - 18.0);
        let y = ground(&s, x, z);
        match i % 10 {
            0..=2 => place(
                &mut s,
                json!({"kind": "trigger", "name": format!("zone{i}"), "pos": [x, y, z], "size": [3, 2, 3]}),
            ),
            3 => place(&mut s, json!({"kind": "platform", "pos": [x, y + 0.5, z], "size": [2, 0.5, 2]})),
            _ => place(&mut s, json!({"kind": "prop", "name": format!("thing{i}"), "pos": [x, y, z]})),
        };
    }
    // Bots in a square in the middle, each with somewhere 14 m away to go.
    let side = (bots as f64).sqrt().ceil() as usize;
    let mut ends = Vec::new();
    for i in 0..bots {
        let (x, z) = ((i % side) as f64 * 2.5 - 9.25, (i / side) as f64 * 2.5 - 9.25);
        let turn = i as f64 * 2.4;
        let (tx, tz) = (x + 14.0 * turn.cos(), z + 14.0 * turn.sin());
        let (a, b) = (DVec3::new(x, ground(&s, x, z), z), DVec3::new(tx, ground(&s, tx, tz), tz));
        let id = place(&mut s, json!({"kind": "npc", "name": format!("bot{i}"), "pos": a.to_array()}));
        ends.push((EntityId(id), a, b));
    }
    let (world, files) = s.snapshot_files().unwrap();
    let core = ServerCore::new(&dir.join("game"), &world, files, "perf").unwrap();
    (core, ends)
}

/// Rules that keep every bot walking between its two ends, asking for at
/// most 8 paths a tick as scripts may.
struct Herd {
    ends: Vec<(EntityId, DVec3, DVec3)>,
    /// Bots waiting for a path: index into `ends` and which end to go to.
    queue: VecDeque<(usize, bool)>,
    started: bool,
    paths: usize,
    path_secs: f64,
}

impl Herd {
    fn new(ends: Vec<(EntityId, DVec3, DVec3)>) -> Self {
        Self {
            ends,
            queue: VecDeque::new(),
            started: false,
            paths: 0,
            path_secs: 0.0,
        }
    }
}

impl GameRules for Herd {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        if !self.started {
            self.started = true;
            self.queue.extend((0..self.ends.len()).map(|i| (i, true)));
            // A few loose blocks dropped among the bots.
            for i in 0..self.ends.len() / 3 {
                let at = self.ends[i * 3].1 + DVec3::new(1.2, 3.0, 0.4);
                let body = voxel_sim::body::Body::from_voxels(IVec3::splat(6), vec![true; 216], 0.0625, at).unwrap();
                let mut e = Entity::new("debris", at.to_array());
                e.body = Some(Box::new(body));
                core.sim.spawn(e);
            }
        }
        for e in events {
            if let SimEvent::Arrived { entity } | SimEvent::Stuck { entity } = e
                && let Some(i) = self.ends.iter().position(|b| b.0 == *entity)
            {
                // Turn round: go to whichever end is further away.
                let pos = DVec3::from_array(core.sim.entities[entity].pos);
                let to_far = (pos - self.ends[i].1).length() < (pos - self.ends[i].2).length();
                self.queue.push_back((i, to_far));
            }
        }
        for _ in 0..8 {
            let Some((i, far)) = self.queue.pop_front() else { break };
            let (id, a, b) = self.ends[i];
            let t = Instant::now();
            let _ = core.sim.walk_to(core.world, id, if far { b } else { a }, false);
            self.path_secs += t.elapsed().as_secs_f64();
            self.paths += 1;
        }
    }
}

/// Step the server `ticks` times. Returns each tick's milliseconds without
/// the time spent finding paths, the paths found and their total seconds.
fn run(core: &mut ServerCore, ends: Vec<(EntityId, DVec3, DVec3)>, clients: u64, ticks: usize) -> (Vec<f64>, usize, f64) {
    for c in 0..clients {
        core.connect(c + 1, VERSION, &format!("player{c}"), true).unwrap();
    }
    core.rules = Some(Box::new(Shared(std::sync::Arc::new(std::sync::Mutex::new(Herd::new(ends))))));
    let mut ms = Vec::with_capacity(ticks);
    let (mut paths, mut path_secs) = (0, 0.0);
    for _ in 0..ticks {
        let t = Instant::now();
        core.tick();
        let all = t.elapsed().as_secs_f64();
        core.take_outgoing();
        let (p, s) = LAST.with(|l| l.replace((0, 0.0)));
        paths += p;
        path_secs += s;
        ms.push((all - s) * 1000.0);
    }
    (ms, paths, path_secs)
}

thread_local! {
    /// Paths found and seconds spent on them in the tick just run.
    static LAST: std::cell::Cell<(usize, f64)> = const { std::cell::Cell::new((0, 0.0)) };
}

/// The herd behind a lock (rules must be `Send`), reporting each tick's
/// path finding to `LAST`.
struct Shared(std::sync::Arc<std::sync::Mutex<Herd>>);

impl GameRules for Shared {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        let mut h = self.0.lock().unwrap();
        let (p0, s0) = (h.paths, h.path_secs);
        h.on_tick(core, events);
        LAST.with(|l| l.set((h.paths - p0, h.path_secs - s0)));
    }
}

/// Where everything is, as one hash.
fn fingerprint(core: &ServerCore) -> String {
    let mut h = String::new();
    for e in core.sim.entities.values() {
        h.push_str(&format!("{} {} {:?} {:?} {:?}\n", e.id.0, e.kind, e.pos, e.yaw, e.rot));
    }
    let mut x = 0xcbf2_9ce4_8422_2325u64;
    for b in h.bytes() {
        x = (x ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{x:016x}")
}

#[test]
fn same_results_server() {
    let d = tempfile::tempdir().unwrap();
    let (mut core, ends) = server(d.path(), 9, 20);
    let (_, paths, _) = run(&mut core, ends, 1, 240);
    assert!(paths >= 9, "every bot was sent walking");
    let moved = core
        .sim
        .entities
        .values()
        .filter(|e| e.kind == "npc" && e.character.is_some())
        .count();
    assert_eq!(moved, 9);
    let got = format!("{paths} {}", fingerprint(&core));
    if std::env::var("PERF_PRINT").is_ok() {
        println!("server: {got}");
    } else {
        assert_eq!(got, "27 f03d9978e722cf57", "the simulation's result changed");
    }
}

fn row(name: &str, value: String) {
    println!("| {name:<38} | {value}");
}

/// `cargo test --release -p voxel-script --test perf -- --ignored --nocapture`
#[test]
#[ignore = "a benchmark: run it in release"]
fn bench_server() {
    let d = tempfile::tempdir().unwrap();
    let t = Instant::now();
    let (mut core, ends) = server(d.path(), 64, 100);
    let setup = t.elapsed().as_secs_f64();
    let (mut ms, paths, path_secs) = run(&mut core, ends, 4, 600);
    let entities = core.sim.entities.len();
    let warm: Vec<f64> = ms.split_off(60);
    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
    let mut sorted = warm.clone();
    sorted.sort_by(f64::total_cmp);
    println!("| measure                                | value");
    row("server start, 64 bots + 100 entities", format!("{:.0} ms", setup * 1000.0));
    row(
        "tick, first 2 s (cold world)",
        format!("{:.2} ms avg, {:.2} ms worst", avg(&ms), max(&ms)),
    );
    row(
        "tick, next 18 s",
        format!(
            "{:.2} ms avg, {:.2} ms 99th, {:.2} ms worst",
            avg(&warm),
            sorted[sorted.len() * 99 / 100],
            max(&warm)
        ),
    );
    row(
        "path search for a bot (14 m)",
        format!("{:.2} ms avg over {paths}", path_secs * 1000.0 / paths.max(1) as f64),
    );
    row("entities at the end", format!("{entities}, fingerprint {}", fingerprint(&core)));
}

/// What the script time budget costs: the same loop in a plain Luau state
/// and in a game script, and a tick of a script that does nothing.
#[test]
#[ignore = "a benchmark: run it in release"]
fn bench_luau() {
    const LOOP: &str = "local s = 0 for i = 1, 300000 do s = s + i % 7 end return s";
    const TICKS: usize = 60;
    let lua = mlua::Lua::new();
    lua.sandbox(true).unwrap();
    let f: mlua::Function = lua.load(format!("return function() {LOOP} end")).eval().unwrap();
    let t = Instant::now();
    for _ in 0..TICKS {
        let _: f64 = f.call(()).unwrap();
    }
    let plain = t.elapsed().as_secs_f64() / TICKS as f64;

    let tick_with = |source: &str| -> f64 {
        let d = tempfile::tempdir().unwrap();
        let (mut core, _) = server(d.path(), 0, 0);
        let scripts = vec![Script {
            name: "main".into(),
            source: source.into(),
        }];
        core.rules = Some(Box::new(ScriptRules::new(scripts).unwrap()));
        for _ in 0..5 {
            core.tick();
        }
        let t = Instant::now();
        for _ in 0..TICKS {
            core.tick();
        }
        let secs = t.elapsed().as_secs_f64() / TICKS as f64;
        let errors: Vec<_> = core
            .log
            .iter()
            .filter(|l| matches!(l, voxel_net::core::LogLine::Error(_)))
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        secs
    };
    let idle = tick_with("game.on(\"tick\", function(dt) end)");
    let busy = tick_with(&format!(
        "local n = 0 game.on(\"tick\", function(dt) {} end)",
        LOOP.replace("return s", "n = s")
    ));
    println!("| measure                                | value");
    row("tick with a script that does nothing", format!("{:.3} ms", idle * 1000.0));
    row("300k loop turns, plain Luau", format!("{:.2} ms", plain * 1000.0));
    row("300k loop turns, in a game script", format!("{:.2} ms", (busy - idle) * 1000.0));
    row("time budget overhead", format!("{:+.0} %", ((busy - idle) / plain - 1.0) * 100.0));
}
