//! Films over MCP: moments of a scene file with an actor in cloth.

use serde_json::json;
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

const FILM: &str = r##"{"seconds": 1, "fps": 10, "width": 64, "height": 48,
 "camera": {"fov": 45, "keys": [{"t": 0, "pos": [4, 1, 0], "look_at": [0, 1, 0]}]},
 "actors": [{"clay": "hero.clay", "motion": "hero.kata", "voxel": 0.05,
   "cloth": [{"kind": "skirt", "bone": "hips", "colour": "#a02030", "length": 0.6, "top": [0.13, 0.15], "hem": [0.3, 0.4], "points": [24, 8]}]}]}"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moments_of_a_film() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(c.call("project_create", json!({"path": "game"})).await.unwrap().ok);
    let dir = tmp.path().join("game/films");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hero.clay"), "model hero\nbody human height=1.75\n").unwrap();
    std::fs::write(dir.join("hero.kata"), "at 0 stand\nat 1 stand: arm_r spread=90\n").unwrap();
    std::fs::write(dir.join("walk.json"), FILM).unwrap();

    let file = "films/walk.json";
    let late = c.call("film_look", json!({"file": file, "times": [3]})).await.unwrap();
    assert!(!late.ok && late.text.contains("0 to 1"), "{}", late.text);
    let away = c.call("film_look", json!({"file": "../../etc/passwd"})).await.unwrap();
    assert!(!away.ok, "{}", away.text);

    // Without a GPU the film is still built, and the answer says what is missing.
    let a = c
        .call("film_look", json!({"file": file, "times": [0, 1], "tile_width": 64}))
        .await
        .unwrap();
    assert!(!a.ok && a.text.contains("render"), "{}", a.text);
}
