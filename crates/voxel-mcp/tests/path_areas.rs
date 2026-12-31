//! Dev team issue #285: scripts say what a place costs (roads) and where
//! nobody walks, and searches heed it.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

// Flat ground from x 0 to 30. The straight way from (2, 0) to (28, 0) is
// over grass; a road runs out to z 8 and back (about 1.4 times as long).
const SCRIPT: &str = r#"
local A, B = {x = 2, y = 0, z = 0.25}, {x = 28, y = 0, z = 0.25}
local function show(label, p)
    if not p then game.log(label, "no path") return end
    local far = 0
    for _, q in p.points do far = math.max(far, math.abs(q.z)) end
    game.log(string.format("%s: length %.1f, furthest from the straight line %.1f m, complete %s", label, p.length, far, tostring(p.complete)))
end
game.after(0.1, function()
    show("no areas", game.path(A, B))
    game.nav_area("road_a", {min = {x = 1, y = -1, z = 0}, max = {x = 3.5, y = 3, z = 9}}, {cost = 0.5, tag = "road"})
    game.nav_area("road_b", {min = {x = 1, y = -1, z = 7}, max = {x = 29, y = 3, z = 9}}, {cost = 0.5, tag = "road"})
    game.nav_area("road_c", {min = {x = 26.5, y = -1, z = 0}, max = {x = 29, y = 3, z = 9}}, {cost = 0.5, tag = "road"})
    show("road at cost 0.5", game.path(A, B))
    show("raider ignoring roads", game.path(A, B, {ignore_areas = {"road"}}))
    game.nav_area("site", {min = {x = 14, y = -1, z = -500}, max = {x = 16, y = 3, z = 500}}, {closed = true, tag = "site"})
    show("closed across the only way", game.path(A, B))
    game.log("areas", game.nav_areas().site.closed, game.nav_area("site", nil), game.nav_areas().site == nil)
end)
"#;

#[test]
fn roads_are_preferred_and_closed_areas_kept_out_of() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, -10]})).unwrap())
        .unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/main.luau"), SCRIPT).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    let spec: StepSpec = serde_json::from_value(json!({"ticks": 10})).unwrap();
    play.step(&spec, &Default::default()).unwrap();
    let log = play.log_tail(30).join("\n");
    println!("{log}");
    let far = |label: &str| -> f64 {
        let l = log
            .lines()
            .find(|l| l.contains(&format!("{label}:")))
            .unwrap_or_else(|| panic!("{label}: {log}"));
        l.split("straight line ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    assert!(far("no areas") < 1.0, "{log}");
    assert!(far("road at cost 0.5") > 6.5, "takes the road: {log}");
    assert!(far("raider ignoring roads") < 1.0, "{log}");
    assert!(
        log.contains("closed across the only way") && log.contains("complete false"),
        "{log}"
    );
    assert!(log.contains("areas true true true"), "{log}");
}
