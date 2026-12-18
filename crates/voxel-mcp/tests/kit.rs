//! The game kit over MCP: behaviours, templates, and a templated game
//! played by a bot.

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use voxel_mcp::{ServerOptions, VoxelServer};

async fn connect(root: &std::path::Path) -> RunningService<RoleClient, ()> {
    let (server, thread) = VoxelServer::new(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    });
    let (a, b) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        let s = server.serve(a).await.unwrap();
        let _ = s.waiting().await;
        drop(thread);
    });
    ().serve(b).await.unwrap()
}

async fn call(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> CallToolResult {
    let mut p = CallToolRequestParams::new(name);
    if let Value::Object(m) = args {
        p = p.with_arguments(m);
    }
    c.call_tool(p).await.unwrap()
}

async fn ok(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> Value {
    let r = call(c, name, args).await;
    assert_ne!(r.is_error, Some(true), "{name} failed: {r:?}");
    r.structured_content.unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread")]
async fn kit_and_templates_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;

    // The kit needs no project.
    let kit = ok(&c, "kit_list", json!({})).await;
    let names: Vec<&str> = kit["behaviours"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    for want in [
        "kit/health",
        "kit/pickup",
        "kit/door",
        "kit/checkpoint",
        "kit/spawner",
        "kit/enemy",
        "kit/race",
        "kit/score",
        "kit/killzone",
        "kit/platform",
        "kit/round",
    ] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    let pickup = kit["behaviours"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "kit/pickup")
        .unwrap();
    assert!(
        pickup["props"].as_array().unwrap().iter().any(|p| p["name"] == "respawn"),
        "{pickup}"
    );
    assert!(!pickup["events"].as_array().unwrap().is_empty() && pickup["use"].as_str().unwrap().contains("kit/pickup"));
    let got = ok(&c, "kit_get", json!({"name": "door"})).await;
    assert_eq!(got["name"], "kit/door");
    assert!(got["source"].as_str().unwrap().contains("game.box") && got["replaced_in_project"] == false);
    let r = call(&c, "kit_get", json!({"name": "jetpack"})).await;
    assert_eq!(r.is_error, Some(true));
    let templates = ok(&c, "template_list", json!({})).await;
    assert_eq!(templates["templates"].as_array().unwrap().len(), 4);

    let r = call(&c, "template_apply", json!({"template": "coin_hunt", "world": "lvl"})).await;
    assert_eq!(r.is_error, Some(true), "no project open yet");
    ok(&c, "project_create", json!({"path": "g"})).await;
    let made = ok(
        &c,
        "template_apply",
        json!({"template": "coin_hunt", "world": "lvl", "options": {"coins": 5, "size": 16, "intro": false}}),
    )
    .await;
    assert_eq!(made["created_world"], true, "{made}");
    assert_eq!(made["scripts"], json!(["coin_hunt"]));
    let check = ok(&c, "script_check", json!({})).await;
    assert_eq!(check["problems"], json!([]), "kit scripts on entities are known: {check}");
    // A script for a world that does not exist is pointed out.
    ok(&c, "script_write", json!({"name": "lost", "source": "-- world: nowhere\n"})).await;
    let check = ok(&c, "script_check", json!({})).await;
    let p = &check["problems"][0];
    assert_eq!(
        (p["script"].as_str(), p["severity"].as_str()),
        (Some("lost"), Some("warning")),
        "{check}"
    );
    assert!(p["message"].as_str().unwrap().contains("`-- world: nowhere`"), "{check}");
    assert!(p["message"].as_str().unwrap().contains("(worlds: lvl)"), "{check}");
    ok(&c, "script_delete", json!({"name": "lost"})).await;
    let entities = ok(&c, "entity_list", json!({})).await;
    let coin = entities["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "coin")
        .unwrap_or_else(|| panic!("{entities}"))
        .clone();
    assert_eq!(coin["script"], "kit/pickup");

    // A bot plays it: the round starts and walking into a coin scores.
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&c, "play_step", json!({"ticks": 110})).await;
    let pos = coin["pos"].as_array().unwrap();
    let st = ok(
        &c,
        "play_step",
        json!({"ticks": 400, "inputs": [{"bot": "ana", "toward": [pos[0], 0, pos[2]]}], "until": {"arrived": true}}),
    )
    .await;
    assert_eq!(st["stopped_because"], "arrived", "{st}");
    let state = ok(&c, "play_state", json!({})).await;
    assert_eq!(state["errors_logged"], 0, "{state}");
    let ana = &state["bots"][0];
    assert_eq!(ana["screen"], "coin_hunt_hud", "{state}");
    assert_eq!(ana["screen_values"]["score"], 1, "the bot picked the coin up: {state}");
    assert_eq!(ana["screen_values"]["info"], "4 coins left");

    // A project's own copy of a behaviour replaces the built-in one.
    ok(&c, "play_stop", json!({})).await;
    ok(&c, "script_write", json!({"name": "kit/door", "source": "return {}"})).await;
    let got = ok(&c, "kit_get", json!({"name": "kit/door"})).await;
    assert_eq!(
        (got["replaced_in_project"].clone(), got["source"].clone()),
        (json!(true), json!("return {}"))
    );
}
