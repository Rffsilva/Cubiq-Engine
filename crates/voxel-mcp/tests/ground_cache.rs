//! Dev team issue #281: game.ground answers places asked before from
//! memory, forgets them when the world changes, ignores edits that are not
//! over the place, and game.grounds gives a whole area at once.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r#"
game.after(0.1, function()
    game.log("before", game.ground(0.5, 0.5), game.ground(10.5, 0.5))
    game.box({x = 0, y = 40, z = 0}, {x = 1, y = 41, z = 1}, "rock")
    game.box({x = 280, y = 300, z = 0}, {x = 281, y = 301, z = 1}, "rock")
end)
game.after(0.3, function()
    game.log("after", game.ground(0.5, 0.5), game.ground(10.5, 0.5), game.ground(280.5, 0.5))
    local g = game.grounds({x = 0.5, z = 0.5}, {x = 10.5, z = 2.5}, 2)
    local same = true
    for j = 0, g.h - 1 do
        for i = 0, g.w - 1 do
            if g.heights[j * g.w + i + 1] ~= game.ground(g.x + i * g.step, g.z + j * g.step) then same = false end
        end
    end
    game.log("grounds", g.w, g.h, g.heights[1], same)
    game.log("too many", pcall(game.grounds, {x = 0, z = 0}, {x = 1000, z = 1000}, 1))
end)
"#;

#[test]
fn ground_heights_are_remembered_until_the_world_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 3}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [5, 3, 5]})).unwrap())
        .unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/main.luau"), SCRIPT).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    let spec: StepSpec = serde_json::from_value(json!({"ticks": 15})).unwrap();
    play.step(&spec, &Default::default()).unwrap();
    let log = play.log_tail(30).join("\n");
    assert!(log.contains("before 3 3"), "{log}");
    assert!(log.contains("after 41 3 301"), "{log}");
    assert!(log.contains("grounds 6 2 41 true"), "{log}");
    assert!(log.contains("too many false") && log.contains("over 65536"), "{log}");
}
