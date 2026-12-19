//! Telemetry: a bot game recorded like a real server, game.track
//! milestones as play events, and telemetry_report comparing players
//! (a recorded file) with bots.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bots_recorded_and_compared_with_players() {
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
        json!({"name": "main", "generator": "flat", "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 1, 0]})).await;
    ok(
        &mut c,
        "script_write",
        json!({"name": "goals", "source": "game.on(\"chat\", function(p, text)\n  game.track(text, p)\nend)\n"}),
    )
    .await;

    let r = ok(&mut c, "telemetry_report", json!({})).await;
    assert!(r["next"].as_str().unwrap().contains("no telemetry yet"), "{r}");

    ok(&mut c, "play_start", json!({"bots": ["ana", "ben"], "telemetry": true})).await;
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 90, "inputs": [{"bot": "ana", "chat": "coin"}, {"bot": "ben", "chat": "coin"}]}),
    )
    .await;
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 90, "inputs": [{"bot": "ana", "chat": "win", "move": [1, 0]}]}),
    )
    .await;
    let e = ok(
        &mut c,
        "play_expect",
        json!({"expect": [{"expect": "event", "event": "track", "trigger": "win", "bot": "ana"}]}),
    )
    .await;
    assert_eq!(e["passed"], json!(true), "{e}");
    ok(&mut c, "play_stop", json!({})).await;

    // A players' file as a real server writes it: four plays, one wins late.
    let dir = tmp.path().join("game/telemetry");
    let mut lines = vec![json!({"t": "start", "at": 1, "world": "main", "source": "players"})];
    for i in 0..4 {
        let p = format!("p{i}");
        lines.push(json!({"t": "join", "tick": 0, "p": p}));
        lines.push(json!({"t": "pos", "tick": 60, "p": p, "pos": [2.0, 1.0, 2.0]}));
        lines.push(json!({"t": "track", "tick": 600, "p": p, "name": "coin", "value": 1.0}));
        if i == 0 {
            lines.push(json!({"t": "track", "tick": 3000, "p": p, "name": "win", "value": 1.0}));
        }
        lines.push(json!({"t": "leave", "tick": 3600, "p": p, "pos": [2.0, 1.0, 2.0]}));
    }
    let text: String = lines.iter().map(|l| l.to_string() + "\n").collect();
    std::fs::write(dir.join("1-main-players-0.jsonl"), text).unwrap();

    let bots = ok(&mut c, "telemetry_report", json!({"source": "bots"})).await;
    assert_eq!(bots["report"]["plays"], json!(2), "{bots}");
    let steps: Vec<&str> = bots["report"]["funnel"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["step"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["track:coin", "track:win"], "{bots}");
    assert!(!bots["report"]["heat"].as_array().unwrap().is_empty());

    let all = ok(&mut c, "telemetry_report", json!({"source": "all"})).await;
    let cmp = &all["compare"]["steps"];
    let win = cmp.as_array().unwrap().iter().find(|s| s["step"] == "track:win").unwrap();
    assert_eq!(win["players_share"], json!(0.25), "{all}");
    assert_eq!(win["bots_share"], json!(0.5), "{all}");
    assert!(win["players_median_s"].as_f64().unwrap() > win["bots_median_s"].as_f64().unwrap());
    let players = ok(&mut c, "telemetry_report", json!({"source": "players"})).await;
    assert!(
        players["report"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "drop_off"),
        "{players}"
    );
}
