//! What can be broken, over MCP: read, set and try the rules, and break an
//! object in a game.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_are_set_tried_and_played() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    ok(
        &mut c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    let wall = |x: f64, m: &str| json!({"op": "fill", "shape": {"kind": "box", "min": [x, 0, -2], "max": [x + 0.5, 3, 2]}, "material": m});
    ok(
        &mut c,
        "edit",
        json!({"ops": [wall(4.0, "brick_red"), wall(8.0, "rock"), {"op": "fill", "shape": {"kind": "box", "min": [40, 0, 40], "max": [40.5, 1, 40.5]}, "material": "bark"}]}),
    )
    .await;

    // Usual strengths, then the world's own.
    let b = ok(&mut c, "breaking_get", json!({})).await;
    assert_eq!((&b["strengths"]["brick_red"], &b["strengths"]["rock"]), (&json!(4.0), &json!(8.0)));
    let hit = |x: f64, power: f64| json!({"pos": [x, 1.5, 0], "radius": 0.8, "power": power});
    let t = ok(&mut c, "break_test", hit(8.0, 10.0)).await;
    assert!(t["broken"]["rock"].as_u64().unwrap() > 500, "{t}");
    let bad = c.call("breaking_set", json!({"materials": {"brik": 3}})).await.unwrap();
    assert!(!bad.ok && bad.text.contains("brik"), "{}", bad.text);
    let rules = json!({"materials": {"rock": "never"}, "keep": [{"name": "shrine", "min": [3, 0, 1], "max": [6, 4, 3]}]});
    let b = ok(&mut c, "breaking_set", rules).await;
    assert_eq!(b["strengths"]["rock"], "never");
    let t = ok(&mut c, "break_test", hit(8.0, 1000.0)).await;
    assert!(
        t["broken"].as_object().unwrap().is_empty() && t["held"]["rock"].as_u64().unwrap() > 500,
        "{t}"
    );
    let t = ok(&mut c, "break_test", json!({"pos": [4, 1.5, 2], "radius": 0.5, "power": 10})).await;
    assert!(t["held"]["shrine"].as_u64().unwrap() > 100, "{t}");
    let house = json!({"min": [3.5, 0, -3], "max": [9, 4, 3]});
    let t = ok(&mut c, "collapse_test", house).await;
    assert!(
        t["falls"]["brick_red"].as_u64().unwrap() > 1000 && t["held"]["rock"].as_u64().unwrap() > 1000,
        "{t}"
    );
    assert!(t["summary"].as_str().unwrap().contains("rubble"), "{t}");
    let far = c.call("break_test", json!({"pos": [0, 0, 0], "radius": 50})).await.unwrap();
    assert!(!far.ok && far.text.contains("radius"), "{}", far.text);

    // An object, broken by a script, and what an AI player is told.
    ok(
        &mut c,
        "prefab_from_region",
        json!({"name": "log", "min": [40, 0, 40], "max": [40.5, 1, 40.5]}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(
        &mut c,
        "entity_place",
        json!({"kind": "prop", "name": "log", "model": "log", "pos": [2, 0, 0], "props": {"breaks": {"strength": 3}}}),
    )
    .await;
    let script = "game.on(\"action\", function(p) game.strike{pos = {1.8, 0.8, 0}, radius = 0.3, power = 2, by = p} end)";
    ok(&mut c, "script_write", json!({"name": "hit", "source": script})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 5})).await;
    let near = ok(&mut c, "play_observe", json!({"bot": "ana"})).await.to_string();
    assert!(near.contains("breakable"), "{near}");
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 5, "inputs": [{"bot": "ana", "act": "primary"}]}),
    )
    .await;
    let near = ok(&mut c, "play_observe", json!({"bot": "ana"})).await.to_string();
    assert!(near.contains("cracked"), "{near}");
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 5, "inputs": [{"bot": "ana", "act": "primary"}]}),
    )
    .await;
    let near = ok(&mut c, "play_observe", json!({"bot": "ana"})).await.to_string();
    assert!(near.contains("broke"), "{near}");
}
