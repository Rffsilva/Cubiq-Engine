//! Combat over MCP: a bot fights kit enemies in a play session with the
//! weapon the arena template hands out.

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

fn enemies(state: &Value) -> Vec<Value> {
    state["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "enemy")
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_shoots_kit_enemies_in_a_play_session() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;

    // The kit documents the new behaviours like the others.
    let kit = ok(&c, "kit_list", json!({})).await;
    let list = kit["behaviours"].as_array().unwrap();
    let weapon = list.iter().find(|b| b["name"] == "kit/weapon").expect("kit/weapon");
    for p in ["mode", "damage", "range", "cooldown", "speed", "effect", "sound", "explode"] {
        assert!(
            weapon["props"].as_array().unwrap().iter().any(|x| x["name"] == p),
            "weapon prop {p}"
        );
    }
    let npc = list.iter().find(|b| b["name"] == "kit/npc").expect("kit/npc");
    for p in ["patrol", "sight", "attack", "flee_below", "leash", "hostile"] {
        assert!(npc["props"].as_array().unwrap().iter().any(|x| x["name"] == p), "npc prop {p}");
    }
    assert!(
        npc["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"].as_str().unwrap().starts_with("\"npc_state\""))
    );
    let reference = ok(&c, "script_reference", json!({})).await;
    let text = reference["reference"].as_str().unwrap();
    for word in [
        "game.hit_scan",
        "game.hit_sphere",
        "game.damage",
        "game.shoot",
        "\"projectile_hit\"",
        "\"action\"",
    ] {
        assert!(text.contains(word), "the scripting reference explains {word}");
    }

    // The arena template hands every player a blaster.
    ok(&c, "project_create", json!({"path": "g"})).await;
    let r = call(
        &c,
        "template_apply",
        json!({"template": "arena_survival", "world": "arena", "options": {"weapon": "bazooka"}}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    assert!(format!("{r:?}").contains("options.weapon"), "{r:?}");
    ok(
        &c,
        "template_apply",
        json!({"template": "arena_survival", "world": "arena", "options": {"size": 24, "waves": 1, "intro": false}}),
    )
    .await;
    let check = ok(&c, "script_check", json!({})).await;
    assert_eq!(check["problems"], json!([]), "{check}");
    let entities = ok(&c, "entity_list", json!({})).await;
    let blaster = entities["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "blaster")
        .unwrap_or_else(|| panic!("{entities}"))
        .clone();
    assert_eq!(
        (&blaster["script"], &blaster["props"]["mode"]),
        (&json!("kit/weapon"), &json!("ranged"))
    );

    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    let r = call(
        &c,
        "play_step",
        json!({"ticks": 1, "inputs": [{"bot": "ana", "aim_at": [5, 1, 0]}]}),
    )
    .await;
    // Aiming without a button only looks: nothing is pressed.
    assert!(r.is_error != Some(true) && !format!("{r:?}").contains("\\\"action\\\""), "{r:?}");
    // Bad inputs say which field and how to fix it.
    let r = call(
        &c,
        "play_step",
        json!({"ticks": 1, "inputs": [{"bot": "ana", "act": "primary", "aim": [0, 0, 0]}]}),
    )
    .await;
    assert!(r.is_error == Some(true) && format!("{r:?}").contains("inputs[0].aim"), "{r:?}");
    let r = call(&c, "play_step", json!({"ticks": 1, "inputs": [{"bot": "ana", "act": "kick"}]})).await;
    assert_eq!(r.is_error, Some(true), "{r:?}");

    // The first wave comes out of the nests and walks at the bot.
    ok(&c, "play_step", json!({"ticks": 170})).await;
    let state = ok(&c, "play_state", json!({})).await;
    assert_eq!(state["bots"][0]["screen_values"]["weapon"], "blaster", "{state}");
    let wave = enemies(&state);
    assert_eq!(wave.len(), 3, "{state}");
    for e in &wave {
        assert_eq!(e["props"]["hp"], 30);
    }

    // Shoot whichever is nearest until one is down. Each step: look
    // where it is, check the aim, fire once (the blaster's cooldown is
    // 0.35 s, a step is 0.4 s).
    let mut shots = 0;
    let mut aimed_at_enemy = false;
    let mut left = wave.len();
    while left >= wave.len() && shots < 40 {
        let state = ok(&c, "play_state", json!({})).await;
        let me = state["bots"][0]["pos"].as_array().unwrap().clone();
        let dist = |e: &Value| {
            let p = e["pos"].as_array().unwrap();
            let (dx, dz) = (
                p[0].as_f64().unwrap() - me[0].as_f64().unwrap(),
                p[2].as_f64().unwrap() - me[2].as_f64().unwrap(),
            );
            (dx * dx + dz * dz).sqrt()
        };
        let mut now = enemies(&state);
        left = now.len();
        if left < wave.len() {
            break;
        }
        now.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
        let p = now[0]["pos"].as_array().unwrap();
        let at = json!([p[0], p[1].as_f64().unwrap() + 1.0, p[2]]);
        let aim = ok(&c, "play_aim", json!({"bot": "ana", "aim_at": at})).await;
        aimed_at_enemy |= aim["hit"]["what"] == "entity" && aim["hit"]["entity"]["kind"] == "enemy";
        ok(
            &c,
            "play_step",
            json!({"ticks": 12, "inputs": [{"bot": "ana", "act": "primary", "aim_at": at}]}),
        )
        .await;
        shots += 1;
    }
    assert!(aimed_at_enemy, "play_aim saw an enemy on the line of fire");
    assert!(left < wave.len(), "an enemy went down after {shots} shots");
    assert!((2..40).contains(&shots), "{shots} shots");

    let state = ok(&c, "play_state", json!({})).await;
    assert_eq!(state["errors_logged"], 0, "{state}");
    assert!(
        state["bots"][0]["screen_values"]["score"].as_f64().unwrap() >= 1.0,
        "beating an enemy scores: {state}"
    );
    let checked = ok(
        &c,
        "play_expect",
        json!({"expect": [
            {"expect": "event", "event": "action", "trigger": "primary", "bot": "ana"},
            {"expect": "event", "event": "projectile_hit", "bot": "ana"},
            {"expect": "no_event", "event": "action", "trigger": "secondary"},
            {"expect": "no_errors"},
        ]}),
    )
    .await;
    assert_eq!(checked["passed"], true, "{checked}");
    let events = ok(&c, "play_events", json!({})).await;
    let hit = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "projectile_hit" && !e["target"].is_null())
        .unwrap_or_else(|| panic!("{events}"));
    assert_eq!((&hit["who"], &hit["damage"]), (&json!("ana"), &json!(15.0)));

    // Interact is a button too.
    let st = ok(&c, "play_step", json!({"ticks": 3, "inputs": [{"bot": "ana", "act": "interact"}]})).await;
    assert!(
        st["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "action" && e["which"] == "interact" && e["who"] == "ana"),
        "{st}"
    );
    ok(&c, "play_stop", json!({})).await;
}
