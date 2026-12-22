//! play_load_test: fake players fill the game server, and the answer says
//! how it copes.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_is_load_tested() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "g"})).await;
    ok(
        &mut c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    // The game's own limit does not stop the test.
    let src = "game.set_limits{players = 3}\nassert(game.limits().players == 3)\ngame.on(\"action\", function(p) game.sound(\"coin\", game.entity(p).pos) end)";
    ok(&mut c, "script_write", json!({"name": "main", "source": src})).await;
    let r = ok(&mut c, "play_load_test", json!({"players": [8, 4], "seconds": 2, "digs_per_s": 1})).await;
    let loads = r["loads"].as_array().unwrap();
    assert_eq!(loads.iter().map(|l| l["players"].as_u64().unwrap()).collect::<Vec<_>>(), [4, 8]);
    for l in loads {
        assert!(l.get("errors").is_none(), "{l}");
        let down = l["down_kb_per_s_per_player"].as_f64().unwrap();
        assert!(down > 0.0 && down < 10.0, "{l}");
    }
    assert!(r["summary"].as_str().unwrap().contains("players"), "{r}");
    assert!(!tmp.path().join("g/.voxel/load-test").exists());
    let bad = c.call("play_load_test", json!({"players": [1000]})).await.unwrap();
    assert!(!bad.ok && bad.text.contains("players"), "{}", bad.text);
}
