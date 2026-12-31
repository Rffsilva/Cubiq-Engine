//! Dev team issue #150: characters a script moves with game.move walk in
//! pictures as they do in the game window (legs move), instead of gliding.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

#[test]
fn script_moved_figures_walk_in_pictures() {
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
    std::fs::write(
        root.join("scripts/main.luau"),
        r#"
local walker = game.spawn{kind = "npc", name = "walker", pos = {5, 0, 5}, rig = "player"}
local still = game.spawn{kind = "npc", name = "still", pos = {-5, 0, 5}, rig = "player"}
local x = 5
game.on("tick", function()
    x += 0.1
    game.move(walker, {x, 0, 5}, 0)
end)
"#,
    )
    .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    let cancel = Default::default();
    let step = |n| StepSpec {
        ticks: n,
        inputs: vec![],
        until: None,
        clock: None,
    };
    play.step(&step(10), &cancel).unwrap();
    // The figure's parts relative to its feet, at two moments five ticks
    // apart: a walking figure's legs differ, a still one's do not.
    let parts = |play: &mut PlaySession, near_x: f64| -> Vec<glam::DVec3> {
        let w = play.world_ref(None, 0.0).unwrap();
        let mut v: Vec<&voxel_api::render::SceneObject> = w
            .objects
            .iter()
            .filter(|o| (o.position.x - near_x).abs() < 1.5 && (o.position.z - 5.0).abs() < 1.5)
            .collect();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        let base = v.iter().map(|o| o.position.x).fold(f64::MAX, f64::min);
        v.iter().map(|o| o.position - glam::DVec3::new(base, 0.0, 0.0)).collect()
    };
    let x0 = 5.0 + 0.1 * 11.0;
    let (walk_a, still_a) = (parts(&mut play, x0), parts(&mut play, -5.0));
    play.step(&step(5), &cancel).unwrap();
    let (walk_b, still_b) = (parts(&mut play, x0 + 0.5), parts(&mut play, -5.0));
    assert!(
        !walk_a.is_empty() && walk_a.len() == walk_b.len(),
        "{} {}",
        walk_a.len(),
        walk_b.len()
    );
    let moved = walk_a.iter().zip(&walk_b).map(|(a, b)| a.distance(*b)).fold(0.0, f64::max);
    assert!(moved > 0.02, "the walker's legs move: {moved}");
    // The still one only breathes (its idle clip).
    let idle = still_a.iter().zip(&still_b).map(|(a, b)| a.distance(*b)).fold(0.0, f64::max);
    assert!(idle * 3.0 < moved, "idle {idle} vs walking {moved}");
}
