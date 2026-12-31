//! Dev team issue #147: a view from above can keep its distance when a
//! roof stands between the camera and the player (`walls = "ignore"`).

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

fn camera_distance(walls: &str) -> f64 {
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
        format!(
            r#"
game.edits{{ {{min = {{-6, 3, -6}}, max = {{6, 3.5, 6}}, material = "rock"}} }}
game.on("join", function(p)
    game.set_camera({{view = "third", distance = 8, pitch = -60, yaw = 0, walls = "{walls}"}}, p)
end)
"#
        ),
    )
    .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    play.step(
        &StepSpec {
            ticks: 10,
            inputs: vec![],
            until: None,
            clock: None,
        },
        &Default::default(),
    )
    .unwrap();
    let (cam, _, _) = play.view("ana").unwrap();
    let (eye, _, _) = play.eye("ana").unwrap();
    cam.distance(eye)
}

#[test]
fn a_view_from_above_keeps_its_distance_under_a_roof() {
    let pulled = camera_distance("pull");
    let kept = camera_distance("ignore");
    assert!(pulled < 3.0, "the roof pulls a shooter's camera in: {pulled}");
    assert!((kept - 8.0).abs() < 0.6, "the view from above stays: {kept}");
}
