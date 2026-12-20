//! A game that changes its world and keeps it: a test player has a
//! script place 1000 blocks at once, the game is closed and opened again
//! (play_restart), and the blocks are all still there, with the player's
//! saved data. A world without save_world starts as built.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

/// Pressing key 1 builds a 10 x 10 x 10 cube of 0.5 m blocks with one
/// game.edits call; joining logs whether the cube is there.
const BUILDER: &str = r#"
game.on("action", function(player, which)
    if which ~= "key1" then return end
    local list = {}
    for x = 0, 9 do for y = 0, 9 do for z = 0, 9 do
        local lo = {20 + x * 0.5, 1 + y * 0.5, 20 + z * 0.5}
        table.insert(list, {min = lo, max = {lo[1] + 0.5, lo[2] + 0.5, lo[3] + 0.5}, material = "rock"})
    end end end
    game.log("built", game.edits(list))
    game.set_data(player, "built", true)
end)
game.on("join", function(player)
    game.log("cube corners", game.voxel({20.25, 1.25, 20.25}), game.voxel({24.75, 5.75, 24.75}),
        "built before:", game.data(player, "built"))
end)
"#;

async fn setup(c: &mut InProcess, save: bool) {
    ok(c, "project_create", json!({"path": format!("game-{save}")})).await;
    ok(
        c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(c, "script_write", json!({"name": "builder", "source": BUILDER})).await;
    let w = ok(c, "world_settings", json!({"save_world": save})).await;
    assert_eq!(w["world"]["save_world"], json!(save), "{w}");
    let info = ok(c, "world_info", json!({})).await;
    assert_eq!(info["save_world"], json!(save), "{info}");
}

fn has(log: &Value, text: &str) -> bool {
    log.as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains(text))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocks_survive_closing_and_reopening_the_game() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    setup(&mut c, true).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    let t = std::time::Instant::now();
    let step = ok(&mut c, "play_step", json!({"ticks": 10, "inputs": [{"bot": "ana", "act": "key1"}]})).await;
    let secs = t.elapsed().as_secs_f64();
    assert!(step.to_string().contains("built 1000"), "{step}");
    assert!(secs < 5.0, "1000 blocks took {secs} s");

    let r = ok(&mut c, "play_restart", json!({})).await;
    assert_eq!(r["saves_world"], json!(true), "{r}");
    assert_eq!(r["tick"], json!(1), "a new game: {r}");
    assert!(has(&r["log"], "put back 1000 changes"), "{r}");
    assert!(has(&r["log"], "cube corners rock rock built before: true"), "{r}");

    // Again: still there, and not doubled.
    let r = ok(&mut c, "play_restart", json!({})).await;
    assert!(has(&r["log"], "put back 1000 changes"), "{r}");
    assert!(has(&r["log"], "cube corners rock rock"), "{r}");

    // The world as built did not change, and saved changes can be cleared.
    let v = ok(&mut c, "voxel_get", json!({"points": [[20.25, 1.25, 20.25]]})).await;
    assert!(!v.to_string().contains("rock"), "{v}");
    ok(&mut c, "play_stop", json!({})).await;
    // A game played from the editor kept a save: clear_saved forgets it.
    let saves = tmp.path().join("game-true/.voxel/play/server/saves/worlds");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("main.json"), "{}").unwrap();
    let r = ok(&mut c, "world_settings", json!({"clear_saved": true})).await;
    assert_eq!(r["cleared"], json!([".voxel/play/server"]), "{r}");
    assert_eq!(r["world"]["save_world"], json!(true), "settings left out stay as they were: {r}");
    assert!(!saves.join("main.json").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn worlds_that_do_not_save_start_as_built() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    setup(&mut c, false).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10, "inputs": [{"bot": "ana", "act": "key1"}]})).await;
    let r = ok(&mut c, "play_restart", json!({})).await;
    assert_eq!(r["saves_world"], json!(false), "{r}");
    assert!(!has(&r["log"], "put back"), "{r}");
    // Player data is kept either way; the blocks are not.
    assert!(has(&r["log"], "cube corners nil nil built before: true"), "{r}");
    let e = c.call("play_restart", json!({})).await.unwrap();
    assert!(e.ok);
    ok(&mut c, "play_stop", json!({})).await;
    let e = c.call("play_restart", json!({})).await.unwrap();
    assert!(!e.ok && e.text.contains("play_start"), "{}", e.text);
}
