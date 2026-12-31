//! Dev team issues #286 (game.info: the game's own name and version) and
//! #288 (kit.players gives each caller a list of its own).

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r#"
local kit = require("kit/core")
game.after(0.1, function()
    local i = game.info()
    game.log("info", i.name, i.id, i.version, i.engine ~= nil, i.packaged)
    local ps = kit.players()
    table.insert(ps, {id = 999, pos = {x = 0, y = 0, z = 0}})
    ps[1].pos.x = 1234
    game.log("players", #kit.players(), #game.players(), kit.players()[1].pos.x ~= 1234)
end)
"#;

fn run(extra: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/main.luau"), SCRIPT).unwrap();
    for (f, text) in extra {
        std::fs::write(root.join(f), text).unwrap();
    }
    let (world, files) = s.snapshot_files().unwrap();
    let bots = ["ana".to_string(), "bo".to_string()];
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &bots, Some(&root)).unwrap();
    let spec: StepSpec = serde_json::from_value(json!({"ticks": 10})).unwrap();
    play.step(&spec, &Default::default()).unwrap();
    play.log_tail(30).join("\n")
}

#[test]
fn a_game_knows_its_name_and_version() {
    let log = run(&[]);
    assert!(log.contains("info g nil nil true false"), "{log}");
    let log = run(&[("package.toml", "name = \"Loamhold Beta\"\nversion = \"0.30.0\"\n")]);
    assert!(log.contains("info Loamhold Beta nil 0.30.0 true false"), "{log}");
    let stamp = "name = \"Test\"\nid = \"com.test.game\"\nversion = \"9.9.9\"\nengine = \"0.20.0\"\nhash = \"x\"\n";
    let log = run(&[("package.toml", "version = \"0.30.0\"\n"), (".voxel-package.toml", stamp)]);
    assert!(log.contains("info Test com.test.game 9.9.9 true true"), "{log}");
}

#[test]
fn kit_players_is_a_list_of_its_own() {
    let log = run(&[]);
    assert!(log.contains("players 2 2 true"), "{log}");
}
