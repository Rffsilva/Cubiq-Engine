//! `game.work`: long work in a script pauses when its share of a tick is
//! used up and goes on next tick (dev team issue #309).

use std::path::Path;
use std::time::Instant;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};

fn open(dir: &Path, main: &str) -> ServerCore {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(src) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    let list = vec![Script {
        name: "main".into(),
        source: main.into(),
    }];
    core.rules = Some(Box::new(ScriptRules::new(list).unwrap()));
    core
}

fn lines(core: &mut ServerCore) -> Vec<String> {
    core.log
        .drain(..)
        .map(|l| match l {
            LogLine::Info(t) => t,
            LogLine::Error(e) => panic!("{e}"),
        })
        .collect()
}

#[test]
fn long_work_goes_on_over_ticks() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
n = 0
local sorted = nil
counting = game.work(function()
    for i = 1, 1e12 do n = i end
end, {ms = 4})
-- Nested loops, a pcall, sorting and world calls, much longer than a tick.
local built = game.work(function()
    local list = {}
    for x = 1, 300 do
        for z = 1, 300 do
            local ok = pcall(function() list[#list + 1] = (x * 7919 + z * 104729) % 1000003 end)
        end
    end
    table.sort(list)
    for i = 1, 20 do game.fill({x = i, y = 3, z = 0}, 0.5, "rock") end
    sorted = list[1] <= list[#list]
    game.log("built", #list, sorted, game.voxel({x = 20, y = 3, z = 0}) ~= nil)
end)
game.every(0.5, function()
    game.log("count", n, game.working(counting), game.working(built))
end)
game.after(3, function() game.log("stopped", game.stop_work(counting), game.stop_work(counting)) end)
game.log("bad", (select(2, pcall(game.work, function() end, {ms = 500}))))
"#;
    let mut core = open(dir.path(), main);
    core.connect(1, VERSION, "ana", true).unwrap();
    let mut slowest = 0.0f64;
    let mut all = Vec::new();
    for i in 0..120 {
        let t0 = Instant::now();
        core.tick();
        if i > 2 {
            slowest = slowest.max(t0.elapsed().as_secs_f64() * 1000.0);
        }
        core.take_outgoing();
        all.extend(lines(&mut core));
    }
    let all = all.join("\n");
    assert!(all.contains("ms must be 0.1 to 50"), "{all}");
    assert!(all.contains("built 90000 true true"), "{all}");
    // The count went up between every look while it ran, and stopped.
    let counts: Vec<(f64, bool)> = all
        .lines()
        .filter_map(|l| l.split_once("] count ").map(|x| x.1))
        .map(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            (w[0].parse().unwrap(), w[1] == "true")
        })
        .collect();
    let running: Vec<f64> = counts.iter().filter(|c| c.1).map(|c| c.0).collect();
    assert!(running.len() >= 4, "{all}");
    assert!(running.windows(2).all(|w| w[1] > w[0]), "{all}");
    assert!(counts.last().is_some_and(|c| !c.1), "{all}");
    assert!(all.contains("stopped true false"), "{all}");
    // The game kept its pace: work never took the whole tick.
    assert!(slowest < 45.0, "slowest tick {slowest:.1} ms");
}

#[test]
fn game_calls_in_long_work_never_meet_last_ticks_binding() {
    // A pause inside a `game.*` wrapper used to keep the tick's binding on
    // the stack, and the call failed next tick ("a destructed callback").
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
local bad, calls = 0, 0
game.work(function()
    for i = 1, 300000 do
        local ok, e = pcall(game.time)
        calls += 1
        if not ok then bad += 1; last = e end
    end
    game.log("done", calls, bad, last)
end, {ms = 2})
"#;
    let mut core = open(dir.path(), main);
    let mut all = Vec::new();
    for _ in 0..600 {
        core.tick();
        all.extend(lines(&mut core));
        if all.iter().any(|l| l.contains("] done")) {
            break;
        }
    }
    assert!(all.iter().any(|l| l.ends_with("] done 300000 0 nil")), "{all:?}");
}
