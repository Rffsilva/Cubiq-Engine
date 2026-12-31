//! `game.away`: how long a player was gone, from their saved file.

use std::path::Path;
use std::time::Duration;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};

const MAIN: &str = r#"
game.on("join", function(p)
    local a = game.away(p)
    game.log("away", a == nil and "new" or string.format("%.0f", a))
end)
"#;

type Files = (String, Vec<(String, Vec<u8>)>);

fn project(dir: &Path) -> Files {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(src) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    s.snapshot_files().unwrap()
}

fn open(dir: &Path, (world, files): &Files) -> ServerCore {
    let mut core = ServerCore::new(&dir.join("game"), world, files.clone(), "test").unwrap();
    let list = vec![Script {
        name: "main".into(),
        source: MAIN.into(),
    }];
    core.rules = Some(Box::new(ScriptRules::new(list).unwrap().with_tick_budget(Duration::from_secs(10))));
    core
}

/// The player joins; what `game.away` said.
fn join(core: &mut ServerCore) -> String {
    core.connect(1, VERSION, "ana", true).unwrap();
    for _ in 0..3 {
        core.tick();
        core.take_outgoing();
    }
    let mut said = None;
    for l in core.log.drain(..) {
        match l {
            LogLine::Error(e) => panic!("{e}"),
            LogLine::Info(t) => {
                if let Some((_, a)) = t.split_once("] away ") {
                    said = Some(a.trim().to_string());
                }
            }
        }
    }
    said.expect("the join handler did not run")
}

#[test]
fn a_returning_player_is_told_how_long_they_were_gone() {
    let dir = tempfile::tempdir().unwrap();
    let files = project(dir.path());
    let file = dir.path().join("game/saves/players/ana.json");

    // New: nil, and leaving writes when they left.
    let mut core = open(dir.path(), &files);
    assert_eq!(join(&mut core), "new");
    core.disconnect(1);
    drop(core);
    let text = std::fs::read_to_string(&file).unwrap();
    let mut saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(saved["saved_at"].as_u64().is_some(), "{text}");

    // Left three hours ago.
    let now = voxel_net::players::unix_now();
    saved["saved_at"] = json!(now - 3 * 3600);
    std::fs::write(&file, saved.to_string()).unwrap();
    let mut core = open(dir.path(), &files);
    let a: f64 = join(&mut core).parse().unwrap();
    assert!((10_800.0..10_810.0).contains(&a), "{a}");
    core.disconnect(1);
    drop(core);

    // A clock set back never makes it negative.
    let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    saved["saved_at"] = json!(now + 3600);
    std::fs::write(&file, saved.to_string()).unwrap();
    let mut core = open(dir.path(), &files);
    assert_eq!(join(&mut core), "0");
    core.disconnect(1);
    drop(core);

    // Tests and replays say it themselves.
    let mut core = open(dir.path(), &files);
    core.away = Some(60.0);
    assert_eq!(join(&mut core), "60");
    core.disconnect(1);
    core.away = Some(-1.0);
    assert_eq!(join(&mut core), "new");
}

const SAVES: &str = r#"
game.on("join", function(p, name)
    local ok, why = pcall(game.set_data, p, "long", string.rep("a", 2000))
    game.log("long", ok, why)
    game.set_data(p, "tree", {explorer = {1, 2, 3}, name = "Ana", deep = {a = {b = true}}})
    local t = game.data(p, "tree")
    game.log("tree", t.explorer[3], t.name, t.deep.a.b)
    game.log("bad", (select(2, pcall(game.set_data, p, "f", {f = print}))))
    game.log("big", (select(2, pcall(game.set_data, p, "big", string.rep("b", 70000)))))
    game.log("deep", (select(2, pcall(game.set_data, p, "deep", {{{{{{{{{1}}}}}}}}}))))
    game.set_limits{saved_bytes = 3000}
    game.log("full", (select(2, pcall(game.set_data, p, "more", string.rep("c", 1500)))))
    game.set_world_data("visits", (game.world_data("visits") or 0) + 1)
    game.set_world_data("town_ana", {people = 12, goods = {"wood", "stone"}})
    game.log("visits", game.world_data("visits"), #game.world_data_keys("town_"), game.world_data("town_ana").goods[2])
end)
"#;

fn said(core: &mut ServerCore) -> Vec<String> {
    core.log
        .drain(..)
        .map(|l| match l {
            LogLine::Info(t) => t,
            LogLine::Error(e) => panic!("{e}"),
        })
        .collect()
}

/// Long text and tables are saved for a player, the world keeps values of
/// its own over a restart, and the limits hold (dev team issues #305,
/// #292).
#[test]
fn long_values_tables_and_the_worlds_own_values_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let files = project(dir.path());
    let open_with = |dir: &Path| {
        let mut core = open(dir, &files);
        let list = vec![Script {
            name: "main".into(),
            source: SAVES.into(),
        }];
        core.rules = Some(Box::new(ScriptRules::new(list).unwrap().with_tick_budget(Duration::from_secs(10))));
        core
    };
    let mut core = open_with(dir.path());
    core.connect(1, VERSION, "ana", true).unwrap();
    core.tick();
    core.tick();
    let all = said(&mut core).join("\n");
    for want in [
        "long true nil",
        "tree 3 Ana true",
        "a table to save holds only",
        "text values are at most 65536 bytes",
        "tables nest at most 8 deep",
        "holds at most 3000 bytes of values",
        "visits 1 1 stone",
    ] {
        assert!(all.contains(want), "{want}: {all}");
    }
    core.disconnect(1);
    drop(core);

    // The server starts again and somebody else comes: the world's values
    // are there, Ana's are hers.
    let mut core = open_with(dir.path());
    assert_eq!(core.world_values.data.get("visits"), Some(&json!(1)));
    core.connect(2, VERSION, "ben", true).unwrap();
    core.tick();
    core.tick();
    let all = said(&mut core).join("\n");
    assert!(all.contains("visits 2 1 stone"), "{all}");
    drop(core);
    let ana: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("game/saves/players/ana.json")).unwrap()).unwrap();
    assert_eq!(ana["data"]["long"].as_str().map(str::len), Some(2000));
    assert_eq!(ana["data"]["tree"]["explorer"], json!([1, 2, 3]));
}
