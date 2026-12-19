//! An AI player without graphics: play_observe and play_turn. A loop
//! that reads only the text observation (no positions from play_state)
//! collects coins in a coin hunt, as an LLM playing the game would.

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

/// The letter of the nearest coin in an observation's NEAR lines.
fn nearest_coin(obs: &str) -> Option<String> {
    obs.lines()
        .find(|l| l.len() > 2 && l.as_bytes()[1] == b' ' && l[2..].starts_with("coin"))
        .map(|l| l[..1].to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_plays_a_coin_hunt_from_text_alone() {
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

    // Asking before the game runs: an error that says how to fix it.
    let r = call(&c, "play_observe", json!({"bot": "bob"})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(format!("{r:?}").contains("no bot named 'bob'"), "{r:?}");
    let r = call(&c, "play_observe", json!({"bot": "ana", "map": 99})).await;
    assert!(r.is_error == Some(true) && format!("{r:?}").contains("map"), "{r:?}");

    // The first look: everything is new, the coins are listed with
    // letters, and there is a map with the bot in its middle.
    let first = text(&c, "play_observe", json!({"bot": "ana"})).await;
    println!("{first}");
    assert!(first.starts_with("== ana | tick "), "{first}");
    assert!(first.contains("YOU at ("), "{first}");
    assert!(first.contains("first look"), "{first}");
    assert!(first.contains("NEAR (o'clock"), "{first}");
    let map: Vec<&str> = first.lines().skip_while(|l| !l.starts_with("MAP ")).skip(1).collect();
    assert_eq!(map.len(), 21, "{first}");
    assert!(map.iter().all(|r| r.chars().count() == 21), "{first}");
    assert_eq!(map[10].chars().nth(10), Some('@'), "{first}");
    assert!(first.contains(". floor at your level"), "{first}");
    let coin = nearest_coin(&first).unwrap_or_else(|| panic!("a coin is listed: {first}"));

    // Nothing happened: a second look says so.
    let again = text(&c, "play_observe", json!({"bot": "ana"})).await;
    assert!(again.contains("- nothing new"), "{again}");
    // The letters stay the same between looks.
    assert_eq!(nearest_coin(&again), Some(coin.clone()), "{again}");

    // JSON carries the same.
    let j = ok(&c, "play_observe", json!({"bot": "ana", "format": "json"})).await;
    assert!(j.get("text").is_none(), "{j}");
    let j = &j["data"];
    assert_eq!(j["bot"], "ana");
    assert!(
        j["things"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["kind"] == "coin" && t["tag"] == coin),
        "{j}"
    );
    assert!(j["me"]["facing"].is_string());

    // Play: walk to the nearest coin by its letter, reading only text,
    // until the screen says no coins are left.
    let coins = |obs: &str| -> usize {
        obs.lines()
            .filter(|l| l.len() > 2 && l.as_bytes()[1] == b' ' && l[2..].starts_with("coin"))
            .count()
    };
    let mut letter = coin;
    let mut turns = 0;
    let mut last = String::new();
    for turn in 0..16 {
        turns = turn + 1;
        let obs = text(
            &c,
            "play_turn",
            json!({"bot": "ana", "go_to": letter, "ticks": 240, "do": {"run": true}}),
        )
        .await;
        println!("--- turn {turn}\n{obs}");
        last = obs.clone();
        match nearest_coin(&obs) {
            Some(l) if coins(&obs) > 0 => letter = l,
            _ => break,
        }
    }
    let state = ok(&c, "play_state", json!({})).await;
    let coins_left = state["entities"].as_array().unwrap().iter().filter(|e| e["kind"] == "coin").count();
    assert_eq!(coins_left, 0, "after {turns} turns: {last}");
    assert!(last.contains("got") || last.contains("score") || last.contains("is gone"), "{last}");

    // A turn with an unknown thing names the field.
    let r = call(&c, "play_turn", json!({"bot": "ana", "go_to": "nowhere"})).await;
    assert!(r.is_error == Some(true) && format!("{r:?}").contains("go_to"), "{r:?}");
    let r = call(
        &c,
        "play_turn",
        json!({"bot": "ana", "go_to": [0, 0, 0], "do": {"toward": [1, 0, 1]}}),
    )
    .await;
    assert_eq!(r.is_error, Some(true), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_fights_in_the_arena_by_letters() {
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
    // Wait for the first wave, looking every second.
    let mut enemy = None;
    let mut obs = String::new();
    for _ in 0..12 {
        obs = text(&c, "play_turn", json!({"bot": "ana", "ticks": 30})).await;
        enemy = obs
            .lines()
            .find(|l| l.len() > 2 && l.as_bytes()[1] == b' ' && l[2..].starts_with("enemy"))
            .map(|l| l[..1].to_string());
        if enemy.is_some() {
            break;
        }
    }
    println!("{obs}");
    let enemy = enemy.unwrap_or_else(|| panic!("an enemy is listed: {obs}"));
    assert!(obs.contains("health "), "the player's health is shown: {obs}");
    assert!(
        obs.lines().any(|l| l.starts_with(&format!("{enemy} enemy")) && l.contains("hp ")),
        "{obs}"
    );
    // Shoot it by its letter until a shot hits.
    let mut hit = false;
    let mut enemy = enemy;
    for _ in 0..20 {
        let o = text(&c, "play_turn", json!({"bot": "ana", "ticks": 6, "act_on": enemy})).await;
        if o.contains("your shot hit") {
            println!("{o}");
            hit = true;
            break;
        }
        if !o.lines().any(|l| l.starts_with(&format!("{enemy} enemy"))) {
            // It died or moved off the list: the first enemy listed now.
            if let Some(l) = o
                .lines()
                .find(|l| l.len() > 2 && l.as_bytes()[1] == b' ' && l[2..].starts_with("enemy"))
            {
                enemy = l[..1].to_string();
            }
        }
    }
    assert!(hit, "a shot aimed by letter hits");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ai_play_stream_reads_turns_and_writes_observations() {
    let d = tempfile::tempdir().unwrap();
    {
        let c = connect(d.path()).await;
        ok(&c, "project_create", json!({"path": "g"})).await;
        ok(
            &c,
            "template_apply",
            json!({"template": "coin_hunt", "world": "lvl", "options": {"coins": 3, "size": 16, "intro": false}}),
        )
        .await;
    }
    let root = d.path().to_path_buf();
    let out = tokio::task::spawn_blocking(move || {
        let opts = ServerOptions {
            projects_root: Some(root),
            open: Some("g".into()),
            ..Default::default()
        };
        let mut input = std::io::Cursor::new("\n{\"go_to\": \"A\", \"ticks\": 200}\nnot json\n{\"go_to\": \"Q\"}\nquit\n{\"ticks\": 1}\n");
        let mut out = Vec::new();
        voxel_mcp::ai_play(
            opts,
            None,
            vec!["ana".into()],
            voxel_mcp::play::observe::ObserveOptions::default(),
            &mut input,
            &mut out,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    })
    .await
    .unwrap();
    println!("{out}");
    let parts: Vec<&str> = out.split("---\n").filter(|p| !p.trim().is_empty()).collect();
    // The first look, a wait, a walk, two bad lines; nothing after quit.
    assert_eq!(parts.len(), 5, "{out}");
    assert!(parts[0].starts_with("== ana | tick"), "{out}");
    assert!(parts[1].contains("SINCE tick"), "{out}");
    assert!(parts[2].contains("TURN ENDED: arrived"), "{out}");
    assert!(parts[3].starts_with("ERROR turn:"), "{out}");
    assert!(parts[4].starts_with("ERROR go_to:"), "{out}");
}
