//! Dev team issue #326: a game that raised `saved_values` keeps room for
//! them in bytes, and a value over the byte limit can still get shorter.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r#"
game.after(0.1, function() game.work(function()
    local p = game.players()[1]
    game.set_limits({saved_values = 16384})
    game.log("bytes after saved_values", game.limits().saved_bytes)
    local made = 0
    for i = 1, 6000 do
        local ok, e = pcall(game.set_data, p, "k" .. i, string.rep("x", 300))
        if ok then made += 1 else game.log("failed", i, e) end
    end
    game.log("values of 300 letters kept", made)
    game.set_limits({saved_bytes = 1000000})
    game.log("shorten one over the limit", (pcall(game.set_data, p, "k1", "short")))
    game.log("lengthen one over the limit", (pcall(game.set_data, p, "k2", string.rep("y", 400))))
end, {ms = 20}) end)
"#;

#[test]
fn saved_bytes_follow_saved_values() {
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
    let bots = ["ana".to_string()];
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &bots, Some(&root)).unwrap();
    let spec: StepSpec = serde_json::from_value(json!({"ticks": 600})).unwrap();
    play.step(&spec, &Default::default()).unwrap();
    let log = play.log_tail(40).join("\n");
    assert!(log.contains("bytes after saved_values 5242880"), "{log}");
    assert!(log.contains("values of 300 letters kept 6000"), "{log}");
    assert!(log.contains("shorten one over the limit true"), "{log}");
    assert!(log.contains("lengthen one over the limit false"), "{log}");
}
