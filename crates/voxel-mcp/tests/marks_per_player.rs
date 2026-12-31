//! Dev team issue #282: each player's own marks are counted apart, and a
//! full list leaves a mark out (or drops one that ends by itself) instead
//! of stopping the script.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r#"
game.after(0.1, function()
    local ps = game.players()
    local a, b = ps[1], ps[2]
    local made = 0
    for i = 1, 256 do
        if game.ring({x = i, y = 0, z = 0}, 1, {seconds = 0, player = a}) then made += 1 end
    end
    game.log("first player's own", made)
    game.log("second player's own", game.ring({x = 0, y = 0, z = 0}, 1, {seconds = 0, player = b}) ~= nil)
    game.log("everybody's label", game.label(a, "Ana") ~= nil)
    game.log("one too many", game.ring({x = 0, y = 0, z = 0}, 1, {seconds = 0, player = a}) == nil, "still running")
    -- A damage number makes way when the list is full of them.
    game.set_limits({player_marks = 3})
    game.log("limits", game.limits().player_marks, game.limits().marks)
end)
"#;

#[test]
fn each_players_marks_are_counted_apart() {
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
    let (world, files) = s.snapshot_files().unwrap();
    let bots = ["ana".to_string(), "bo".to_string()];
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &bots, Some(&root)).unwrap();
    let spec: StepSpec = serde_json::from_value(json!({"ticks": 10})).unwrap();
    play.step(&spec, &Default::default()).unwrap();
    let log = play.log_tail(40).join("\n");
    assert!(log.contains("first player's own 256"), "{log}");
    assert!(log.contains("second player's own true"), "{log}");
    assert!(log.contains("everybody's label true"), "{log}");
    assert!(log.contains("one too many true still running"), "{log}");
    assert!(log.contains("warning: game.ring: at most 256 marks for this player"), "{log}");
    assert!(log.contains("limits 3 256"), "{log}");
}
