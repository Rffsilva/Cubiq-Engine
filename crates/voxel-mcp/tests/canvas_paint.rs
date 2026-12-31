//! Dev team issue #304: a script paints a picture for one player, cell by
//! cell, and a Glass screen shows it with `canvas NAME`.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r##"
local p
game.after(0.1, function()
    p = game.players()[1]
    game.log("made", game.canvas(p, "map", {w = 256, h = 256, fill = "#10141c"}))
    local cells = {}
    for y = 0, 255 do
        for x = 0, 255 do
            table.insert(cells, x); table.insert(cells, y)
            table.insert(cells, if (x + y) % 2 == 0 then 0x3a7d44 else "#c9b27a")
        end
    end
    game.log("painted", game.paint(p, "map", cells))
    game.log("outside", game.paint(p, "map", {300, 0, "#ffffff"}))
    game.log("other", game.canvas(p, "small", {w = 4, h = 4, smooth = true}))
    game.log("gone", game.canvas(p, "small", nil))
end)
game.after(1.0, function()
    game.paint(p, "map", {3, 2, "#ff0000"})
    game.log("bad", pcall(game.paint, p, "nope", {0, 0, "#fff"}))
end)
"##;

#[test]
fn a_script_paints_a_canvas_for_one_player() {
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
    let spec: StepSpec = serde_json::from_value(json!({"ticks": 20})).unwrap();
    play.step(&spec, &Default::default()).unwrap();
    let log = play.log_tail(40).join("\n");
    for want in ["made true", "painted 65536", "outside 0", "other true", "gone true"] {
        assert!(log.contains(want), "{want}: {log}");
    }
    let c = play.bot_canvases("ana").unwrap();
    assert!(!c.contains_key("small"), "removed: {:?}", c.keys().collect::<Vec<_>>());
    let map = &c["map"];
    assert_eq!((map.w, map.h), (256, 256));
    assert_eq!(&map.rgba[..8], &[0x3a, 0x7d, 0x44, 255, 0xc9, 0xb2, 0x7a, 255]);
    let had = map.version;
    play.step(&spec, &Default::default()).unwrap();
    let log = play.log_tail(40).join("\n");
    assert!(log.contains("bad false") && log.contains("no canvas 'nope'"), "{log}");
    let map = &play.bot_canvases("ana").unwrap()["map"];
    let i = (2 * 256 + 3) * 4;
    assert_eq!(&map.rgba[i..i + 4], &[255, 0, 0, 255]);
    assert_eq!(map.version, had + 1, "one change, one news");
}
