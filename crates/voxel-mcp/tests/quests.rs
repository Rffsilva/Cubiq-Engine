//! Quests over MCP: the quest tools, the village template, and a bot that
//! plays the fetch quest from the first conversation to the reward.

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

/// Walk the bot to (x, z) and stop there.
async fn walk(c: &RunningService<RoleClient, ()>, x: f64, z: f64) {
    let st = ok(
        c,
        "play_step",
        json!({"ticks": 600, "inputs": [{"bot": "ana", "toward": [x, 0, z], "run": true}], "until": {"arrived": true}}),
    )
    .await;
    assert_eq!(st["stopped_because"], "arrived", "walking to ({x}, {z}): {st}");
}

async fn bot(c: &RunningService<RoleClient, ()>) -> Value {
    let state = ok(c, "play_state", json!({})).await;
    assert_eq!(state["errors_logged"], 0, "{state}");
    state["bots"][0].clone()
}

/// Press interact, then pick answers by their text until the conversation ends.
async fn talk(c: &RunningService<RoleClient, ()>, answers: &[&str]) {
    ok(c, "play_step", json!({"ticks": 4, "inputs": [{"bot": "ana", "act": "interact"}]})).await;
    for want in answers {
        let b = bot(c).await;
        let choices = b["dialogue"]["choices"]
            .as_array()
            .unwrap_or_else(|| panic!("no conversation open for answer '{want}': {b}"));
        let i = choices
            .iter()
            .position(|t| t == want)
            .unwrap_or_else(|| panic!("no answer '{want}' among {choices:?}"));
        ok(c, "play_step", json!({"ticks": 4, "inputs": [{"bot": "ana", "choose": i + 1}]})).await;
    }
    let b = bot(c).await;
    assert!(b["dialogue"].is_null(), "the conversation ended: {b}");
}

#[tokio::test(flavor = "multi_thread")]
async fn quest_tools_check_and_save_quests() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    assert_eq!(ok(&c, "quest_list", json!({})).await["quests"], json!([]));

    let quest = json!({
        "title": "Herbs for the healer",
        "steps": [
            {"id": "gather", "text": "Find 3 herbs", "goal": "collect", "target": "herb", "count": 3},
            {"id": "return", "goal": "talk_to", "target": "healer"},
        ],
        "rewards": {"items": {"coin": 10}, "score": 5},
    });
    // A check before saving: fine, with a warning about the missing dialogue.
    let check = ok(&c, "quest_check", json!({"name": "herbs", "quest": quest})).await;
    assert_eq!(check["ok"], true, "{check}");
    assert!(
        check["warnings"][0]["message"].as_str().unwrap().contains("no dialogue 'healer'"),
        "{check}"
    );
    assert!(
        check["outline"]
            .as_str()
            .unwrap()
            .contains("2. [return] Talk to healer (talk_to healer)"),
        "{check}"
    );
    let keys: Vec<&str> = check["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "quest_herbs",
            "quest_herbs_done",
            "quest_herbs_step",
            "quest_herbs_count",
            "quest_herbs_gather",
            "quest_herbs_return"
        ]
    );

    // Problems name the field, in the check and when saving.
    let mut bad = quest.clone();
    bad["steps"][0]["target"] = json!("");
    bad["steps"][1]["count"] = json!(4);
    bad["rewards"]["items"]["coin"] = json!(0);
    let check = ok(&c, "quest_check", json!({"name": "herbs", "quest": bad})).await;
    let fields: Vec<&str> = check["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        (check["ok"].clone(), fields),
        (json!(false), vec!["steps[0].target", "steps[1].count", "rewards.items.coin"])
    );
    let r = call(&c, "quest_save", json!({"name": "herbs", "quest": bad})).await;
    assert!(
        r.is_error == Some(true) && format!("{r:?}").contains("quest.steps[0].target"),
        "{r:?}"
    );
    let r = call(
        &c,
        "quest_save",
        json!({"name": "herbs", "quest": {"title": "x", "steps": [{"goal": "dance"}]}}),
    )
    .await;
    assert_eq!(r.is_error, Some(true), "an unknown goal is refused: {r:?}");
    let r = call(&c, "quest_check", json!({"name": "nope"})).await;
    assert!(r.is_error == Some(true) && format!("{r:?}").contains("quest_list"), "{r:?}");

    let saved = ok(&c, "quest_save", json!({"name": "herbs", "quest": quest})).await;
    assert_eq!(
        (&saved["key"], &saved["done_key"], &saved["steps"]),
        (&json!("quest_herbs"), &json!("quest_herbs_done"), &json!(2))
    );
    let got = ok(&c, "quest_get", json!({"name": "herbs"})).await;
    assert_eq!(got["quest"]["steps"][0]["count"], 3);
    assert_eq!(ok(&c, "quest_list", json!({})).await["quests"][0]["title"], "Herbs for the healer");
    assert_eq!(ok(&c, "quest_check", json!({"name": "herbs"})).await["ok"], true);
    ok(&c, "quest_delete", json!({"name": "herbs"})).await;
    assert_eq!(call(&c, "quest_get", json!({"name": "herbs"})).await.is_error, Some(true));

    // The kit and the reference explain quests.
    let kit = ok(&c, "kit_get", json!({"name": "quests"})).await;
    assert!(
        kit["functions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"].as_str().unwrap().starts_with("quests.start")),
        "{kit}"
    );
    let reference = ok(&c, "script_reference", json!({})).await;
    for word in [
        "game.quest_start",
        "game.quest_progress",
        "game.quest_state",
        "\"quest_done\"",
        "quest_herbs_done",
        "inventory",
    ] {
        assert!(
            reference["reference"].as_str().unwrap().contains(word),
            "the scripting reference explains {word}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_completes_the_village_fetch_quest() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    let templates = ok(&c, "template_list", json!({})).await;
    assert!(
        templates["templates"].as_array().unwrap().iter().any(|t| t["name"] == "village"),
        "{templates}"
    );
    let made = ok(
        &c,
        "template_apply",
        json!({"template": "village", "world": "home", "options": {"intro": false}}),
    )
    .await;
    assert_eq!(made["quests"], json!(["village_herbs", "village_wolves"]), "{made}");
    assert_eq!(made["dialogues"], json!(["village_elder", "village_smith", "village_traveller"]));
    assert_eq!(ok(&c, "script_check", json!({})).await["problems"], json!([]));
    assert_eq!(ok(&c, "quest_list", json!({})).await["quests"].as_array().unwrap().len(), 2);
    let check = ok(&c, "quest_check", json!({"name": "village_wolves"})).await;
    assert_eq!((&check["ok"], &check["warnings"]), (&json!(true), &json!([])), "{check}");
    let entities = ok(&c, "entity_list", json!({})).await;
    let list = entities["entities"].as_array().unwrap();
    let xz = |e: &Value| (e["pos"][0].as_f64().unwrap(), e["pos"][2].as_f64().unwrap());
    let elder = xz(list.iter().find(|e| e["name"] == "elder").expect("the elder"));
    let mut herbs: Vec<(f64, f64)> = list.iter().filter(|e| e["kind"] == "herb").map(xz).collect();
    assert_eq!(herbs.len(), 3, "{entities}");
    herbs.sort_by(|a, b| a.1.total_cmp(&b.1));

    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&c, "play_step", json!({"ticks": 20})).await;
    let b = bot(&c).await;
    assert_eq!(b["screen"], "village_hud", "{b}");
    assert!(
        b["screen_values"]["info"].as_str().unwrap().starts_with("Talk to the villagers"),
        "{b}"
    );
    assert!(b.get("quests").is_none() && b.get("items").is_none(), "nothing yet: {b}");

    // The elder gives the quest: a dialogue choice starts it.
    walk(&c, elder.0 - 1.3, elder.1 + 0.5).await;
    talk(&c, &["Can I help with anything?", "I will."]).await;
    ok(&c, "play_step", json!({"ticks": 10})).await;
    let b = bot(&c).await;
    let q = &b["quests"][0];
    assert_eq!(
        (&q["name"], &q["done"], &q["step"], &q["steps"]),
        (&json!("village_herbs"), &json!(false), &json!(1), &json!(2)),
        "{b}"
    );
    assert_eq!(
        (&q["text"], &q["have"], &q["need"]),
        (&json!("Pick 3 herbs in the west meadow"), &json!(0), &json!(3))
    );
    assert_eq!(
        b["screen_values"]["quest"],
        "Herbs for the healer: Pick 3 herbs in the west meadow (0/3)"
    );

    // The herbs are in the meadow west of the well.
    walk(&c, -10.0, 0.0).await;
    for (i, h) in herbs.iter().enumerate() {
        walk(&c, h.0, h.1).await;
        ok(&c, "play_step", json!({"ticks": 10})).await;
        let b = bot(&c).await;
        assert_eq!(b["items"]["herb"], i + 1, "picked herb {}: {b}", i + 1);
    }
    let b = bot(&c).await;
    let q = &b["quests"][0];
    assert_eq!(
        (&q["step"], &q["text"]),
        (&json!(2), &json!("Bring the herbs to Elder Mara")),
        "{b}"
    );

    // Back to the elder, who now takes them.
    walk(&c, -10.0, 0.0).await;
    walk(&c, elder.0 - 1.3, elder.1 + 0.5).await;
    talk(&c, &["I have the herbs.", "Continue"]).await;
    ok(&c, "play_step", json!({"ticks": 15})).await;
    let b = bot(&c).await;
    let q = &b["quests"][0];
    assert_eq!((&q["name"], &q["done"]), (&json!("village_herbs"), &json!(true)), "{b}");
    assert_eq!(b["items"], json!({"coin": 10}), "the reward came and the herbs went: {b}");
    assert_eq!(b["screen_values"]["score"], 10, "{b}");
    assert!(b["screen_values"].get("quest").is_none(), "{b}");
    assert_eq!(b["screen_values"]["info"], "Smith Bram has a sword to spare");

    // The smith hands out the sword and the second quest.
    let smith = xz(list.iter().find(|e| e["name"] == "smith").expect("the smith"));
    walk(&c, smith.0 - 1.2, smith.1 - 0.8).await;
    talk(&c, &["Do you have a weapon for me?", "Thank you."]).await;
    ok(&c, "play_step", json!({"ticks": 15})).await;
    let b = bot(&c).await;
    assert_eq!(b["items"]["sword"], 1, "{b}");
    assert_eq!(b["screen_values"]["weapon"], "sword");
    assert_eq!(
        (&b["quests"][0]["name"], &b["quests"][0]["need"]),
        (&json!("village_wolves"), &json!(3)),
        "active quests come first: {b}"
    );
    assert_eq!(b["quests"][1]["done"], true);
    ok(&c, "play_stop", json!({})).await;
}
