//! Playing by intent with a memory: play_intent (pick_up, attack, explore,
//! go_to, flee) and play_memory (things seen, ground walked, notes).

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

/// The text of a tool's answer.
async fn text(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> String {
    let r = call(c, name, args).await;
    assert_ne!(r.is_error, Some(true), "{name} failed: {r:?}");
    let s = r.structured_content.unwrap_or(Value::Null);
    s["text"].as_str().unwrap_or_else(|| panic!("{name}: no text: {s}")).to_string()
}

fn first_letter(obs: &str, kind: &str) -> Option<String> {
    obs.lines()
        .find(|l| l.len() > 2 && l.as_bytes()[1] == b' ' && l[2..].starts_with(kind))
        .map(|l| l[..1].to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_collects_coins_by_intent_and_remembers() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "template_apply",
        json!({"template": "coin_hunt", "world": "lvl", "options": {"coins": 4, "size": 16, "intro": false}}),
    )
    .await;
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    let mut obs = text(&c, "play_observe", json!({"bot": "ana"})).await;

    // A wrong intent is an argument error.
    let r = call(&c, "play_intent", json!({"bot": "ana", "intent": {"do": "dance"}})).await;
    assert_eq!(r.is_error, Some(true), "{r:?}");

    // One call per coin: no steering.
    let mut picked = 0;
    for _ in 0..8 {
        let Some(coin) = first_letter(&obs, "coin") else { break };
        let r = ok(
            &c,
            "play_intent",
            json!({"bot": "ana", "intent": {"do": "pick_up", "target": coin}, "seconds": 30}),
        )
        .await;
        println!("{} {}", r["outcome"], r["why"]);
        obs = r["text"].as_str().unwrap().to_string();
        if r["outcome"] == "done" {
            picked += 1;
        }
    }
    println!("{obs}");
    assert!(picked >= 3, "picked {picked} coins by intent: {obs}");

    // The memory: coins it took are gone, the ground it walked counts,
    // and the intents are in its history.
    let m = ok(&c, "play_memory", json!({"bot": "ana", "note": {"plan": "find the exit"}})).await;
    println!("{}", m["lines"]);
    let gone = m["things"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["gone"] == true && t["what"].as_str().unwrap().starts_with("coin"))
        .count();
    assert!(gone >= 3, "{m}");
    assert!(m["explored"]["cells"].as_u64().unwrap() >= 2, "{m}");
    assert!(
        m["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h.as_str().unwrap().starts_with("pick up")),
        "{m}"
    );
    assert_eq!(m["notes"]["plan"], "find the exit");
    // Notes show in observations; null deletes them.
    let o = text(&c, "play_observe", json!({"bot": "ana"})).await;
    assert!(o.contains("NOTE plan: find the exit"), "{o}");
    let m = ok(&c, "play_memory", json!({"bot": "ana", "note": {"plan": null}})).await;
    assert!(m["notes"].as_object().unwrap().is_empty(), "{m}");

    // Explore walks to ground it has not walked yet.
    let before = ok(&c, "play_memory", json!({"bot": "ana"})).await["explored"]["cells"]
        .as_u64()
        .unwrap();
    let r = ok(&c, "play_intent", json!({"bot": "ana", "intent": {"do": "explore"}, "seconds": 20})).await;
    println!("explore: {} {}", r["outcome"], r["why"]);
    assert_eq!(r["outcome"], "done", "{r}");
    let after = ok(&c, "play_memory", json!({"bot": "ana"})).await["explored"]["cells"]
        .as_u64()
        .unwrap();
    assert!(after > before, "explored {before} -> {after}");

    // go_to a point, then flee from it.
    let r = ok(
        &c,
        "play_intent",
        json!({"bot": "ana", "intent": {"do": "go_to", "target": [2, 0, 2]}}),
    )
    .await;
    assert_eq!(r["outcome"], "done", "{r}");
    let r = ok(
        &c,
        "play_intent",
        json!({"bot": "ana", "intent": {"do": "flee", "from": [2, 0, 2], "distance": 5}}),
    )
    .await;
    assert_eq!(r["outcome"], "done", "{r}");
    // Picking up a point makes no sense: it fails and says why.
    let r = ok(
        &c,
        "play_intent",
        json!({"bot": "ana", "intent": {"do": "pick_up", "target": [0, 0, 0]}}),
    )
    .await;
    assert_eq!(r["outcome"], "failed", "{r}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_fights_by_intent() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "template_apply",
        json!({"template": "arena_survival", "world": "arena", "options": {"size": 24, "waves": 1, "intro": false}}),
    )
    .await;
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    let r = ok(&c, "play_intent", json!({"bot": "ana", "intent": {"do": "wait"}, "seconds": 6})).await;
    let mut obs = r["text"].as_str().unwrap().to_string();
    let mut beaten = 0;
    for _ in 0..10 {
        let Some(e) = first_letter(&obs, "enemy") else {
            let r = ok(&c, "play_intent", json!({"bot": "ana", "intent": {"do": "wait"}, "seconds": 2})).await;
            obs = r["text"].as_str().unwrap().to_string();
            continue;
        };
        let r = ok(
            &c,
            "play_intent",
            json!({"bot": "ana", "intent": {"do": "attack", "target": e, "ranged": true}, "seconds": 15}),
        )
        .await;
        println!("{} {}", r["outcome"], r["why"]);
        obs = r["text"].as_str().unwrap().to_string();
        if r["outcome"] == "done" {
            beaten += 1;
            break;
        }
    }
    println!("{obs}");
    assert!(beaten >= 1, "an enemy beaten by intent: {obs}");
}
