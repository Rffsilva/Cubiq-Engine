//! npc_ai_get / save / test, and game.ask in a play session (rules and
//! fallback lines only: play sessions never call the model).

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn personas_saved_tested_and_asked_in_play() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    let got = ok(&mut c, "npc_ai_get", json!({})).await;
    assert_eq!(got["exists"], json!(false));
    let mut ai = got["npc_ai"].clone();
    assert!(ai["persona"]["baker"]["who"].is_string());

    // Errors name the field.
    ai["effort"] = json!("extreme");
    let bad = c.call("npc_ai_save", json!({"npc_ai": ai})).await.unwrap();
    assert!(!bad.ok);
    assert_eq!(bad.structured["field"], json!("npc_ai.effort"), "{}", bad.text);
    ai["effort"] = json!("low");
    ai["provider"] = json!("claude");
    let saved = ok(&mut c, "npc_ai_save", json!({"npc_ai": ai})).await;
    assert_eq!(saved["personas"], json!(["baker"]));
    assert!(saved["budget"].as_str().unwrap().contains("300 model calls a game"), "{saved}");
    assert!(tmp.path().join("game/npc_ai.toml").exists());

    let t = ok(&mut c, "npc_ai_test", json!({"persona": "baker", "text": "hello!"})).await;
    assert_eq!(t["source"], json!("rules"));
    let t = ok(&mut c, "npc_ai_test", json!({"persona": "baker", "text": "where are the coins?"})).await;
    assert_eq!(t["source"], json!("fallback"));
    assert!(t["system"].as_str().unwrap().contains("Three coins are hidden"), "{t}");
    let bad = c.call("npc_ai_test", json!({"persona": "smith", "text": "hi"})).await.unwrap();
    assert_eq!(bad.structured["field"], json!("persona"), "{}", bad.text);

    // In play: a chat line reaches game.ask; the answer is a rule or a
    // fallback line, never a model call.
    ok(
        &mut c,
        "world_create",
        json!({"name": "main", "generator": "flat", "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 1, 0]})).await;
    ok(
        &mut c,
        "script_write",
        json!({"name": "talk", "source": "game.on(\"chat\", function(p, text)\n  game.ask(\"baker\", p, text, function(reply, info)\n    game.tell(p, \"Mira: \" .. reply .. \" [\" .. info.source .. \"]\")\n  end)\nend)\n"}),
    )
    .await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 20, "inputs": [{"bot": "ana", "chat": "hi Mira"}]}),
    )
    .await;
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 20, "inputs": [{"bot": "ana", "chat": "where are the coins?"}]}),
    )
    .await;
    let r = ok(
        &mut c,
        "play_expect",
        json!({"expect": [
            {"expect": "message", "contains": "Mira: Hello, dear! Fresh bread today. [rules]"},
            {"expect": "message", "contains": "[fallback]"}
        ]}),
    )
    .await;
    assert_eq!(r["passed"], json!(true), "{r}");
}
