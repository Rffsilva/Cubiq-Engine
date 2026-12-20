//! What a test player can do beyond walking and pressing: click menu
//! buttons, look without pressing anything, hold the mouse buttons down,
//! use test shortcuts (items, teleport, saved data, time of day), and
//! scripts that change how high players jump. Also the sound report.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r#"
game.on("join", function(p)
    game.ui(p, "menu")
    game.ui_set(p, "label", "Start")
end)
game.on("ui_click", function(p, id, screen)
    game.log("clicked", id, screen)
    game.ui_set(p, "label", "Started")
end)
game.on("action", function(p, which) game.log("pressed", which) end)
local held = 0
game.on("tick", function()
    for _, p in ipairs(game.players()) do
        if game.held(p, "primary") then held = held + 1 end
    end
end)
game.every(1, function()
    if held > 0 then game.log("held ticks", held) end
    for _, p in ipairs(game.players()) do
        local d = game.data(p, "level")
        if d then game.log("level", d, "torches", game.count(p, "torch")) end
    end
    local t = game.time_of_day()
    if t then game.log("hour", math.floor(t)) end
end)
game.on("chat", function(p, text)
    if text == "high" then game.set_movement({jump = 2.5}) end
    local m = game.movement()
    game.log("jump", m.jump)
    game.sound("coin", {0, 1, 0})
end)
"#;

async fn setup(c: &mut InProcess) {
    ok(c, "project_create", json!({"path": "game"})).await;
    ok(
        c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(
        c,
        "screen_save",
        json!({"name": "menu", "screen": {"elements": [
            {"id": "go", "kind": "button", "anchor": "center", "size": [300, 80], "text": "{label}"},
            {"id": "hidden", "kind": "button", "anchor": "top", "size": [300, 80], "text": "Never", "show_if": "nothing"}
        ]}}),
    )
    .await;
    ok(c, "script_write", json!({"name": "game", "source": GAME})).await;
}

fn bot(state: &Value) -> &Value {
    &state["bots"][0]
}

fn logged(v: &Value, text: &str) -> bool {
    v.to_string().contains(text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bots_click_look_hold_and_use_test_shortcuts() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    setup(&mut c).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    let s = ok(&mut c, "play_step", json!({"ticks": 5})).await;
    let s = if bot(&s)["buttons"].is_null() {
        ok(&mut c, "play_state", json!({})).await
    } else {
        s
    };
    assert_eq!(
        bot(&s)["buttons"],
        json!([{"id": "go", "text": "Start"}]),
        "only shown buttons: {s}"
    );

    // A button that is not shown is refused, naming the ones that are.
    let e = c
        .call("play_step", json!({"ticks": 1, "inputs": [{"bot": "ana", "click": "hidden"}]}))
        .await
        .unwrap();
    assert!(!e.ok && e.text.contains("go"), "{}", e.text);
    let s = ok(&mut c, "play_step", json!({"ticks": 5, "inputs": [{"bot": "ana", "click": "go"}]})).await;
    assert!(logged(&s, "clicked go menu"), "{s}");
    let s = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(bot(&s)["buttons"][0]["text"], json!("Started"), "{s}");

    // Looking only turns: nothing is pressed.
    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 5, "inputs": [{"bot": "ana", "aim_at": [5, 1, 5]}]}),
    )
    .await;
    assert!(!logged(&s, "pressed"), "{s}");

    // Holding the primary button: scripts see it every tick.
    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 40, "inputs": [{"bot": "ana", "hold_primary": true}]}),
    )
    .await;
    assert!(logged(&s, "held ticks"), "{s}");

    // Test shortcuts.
    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 35, "inputs": [{"bot": "ana", "cheat": {
            "give": {"torch": 16}, "teleport": [10, 0, 10], "data": {"level": 3}, "time_of_day": 20
        }}]}),
    )
    .await;
    assert!(logged(&s, "level 3 torches 16"), "{s}");
    assert!(logged(&s, "hour 20"), "{s}");
    let st = ok(&mut c, "play_state", json!({})).await;
    let pos = &bot(&st)["pos"];
    assert!((pos[0].as_f64().unwrap() - 10.0).abs() < 0.5, "{st}");
    assert_eq!(bot(&st)["items"]["torch"], json!(16), "{st}");
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 1, "inputs": [{"bot": "ana", "cheat": {"take": {"torch": 99}}}]}),
    )
    .await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(bot(&st)["items"].get("torch").is_none(), "{st}");
    let e = c
        .call(
            "play_step",
            json!({"ticks": 1, "inputs": [{"bot": "ana", "cheat": {"time_of_day": 30}}]}),
        )
        .await
        .unwrap();
    assert!(!e.ok, "{}", e.text);

    // Scripts set the jump height; the bot really jumps that high, and
    // its own prediction agrees with the server.
    let before = ok(&mut c, "play_state", json!({})).await;
    let corrections = bot(&before)["corrections"].as_u64().unwrap();
    let s = ok(&mut c, "play_step", json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": "high"}]})).await;
    assert!(logged(&s, "jump 2.5"), "{s}");
    let ground = bot(&ok(&mut c, "play_state", json!({})).await)["pos"][1].as_f64().unwrap();
    let mut top: f64 = ground;
    for _ in 0..30 {
        let s = ok(&mut c, "play_step", json!({"ticks": 1, "inputs": [{"bot": "ana", "jump": true}]})).await;
        let st = if bot(&s)["pos"].is_null() {
            ok(&mut c, "play_state", json!({})).await
        } else {
            s
        };
        top = top.max(bot(&st)["pos"][1].as_f64().unwrap());
    }
    assert!(top - ground > 2.0, "jumped {:.2} m", top - ground);
    let after = ok(&mut c, "play_state", json!({})).await;
    let more = bot(&after)["corrections"].as_u64().unwrap() - corrections;
    assert!(more <= 2, "{more} corrections: the client did not learn the new jump");

    // The sound report counts sounds the game played.
    for _ in 0..12 {
        ok(
            &mut c,
            "play_step",
            json!({"ticks": 2, "inputs": [{"bot": "ana", "chat": "again"}]}),
        )
        .await;
    }
    let r = ok(&mut c, "sound_report", json!({"names": ["coin"]})).await;
    assert_eq!(r["sounds"][0]["name"], json!("coin"), "{r}");
    assert!(r["sounds"][0]["peak_db"].as_f64().unwrap() > -60.0, "{r}");
    let coin = r["repeats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "coin")
        .expect("coin counted");
    assert!(coin["problem"].is_string(), "13 coins in a few seconds is too many: {r}");
    assert!(r["summary"].as_str().unwrap().contains("repeat"), "{r}");
    ok(&mut c, "play_stop", json!({})).await;

    // All sounds, without a game.
    let r = ok(&mut c, "sound_report", json!({})).await;
    assert!(r["sounds"].as_array().unwrap().len() > 3, "{r}");
    assert!(r.get("repeats").is_none(), "{r}");
    let e = c.call("sound_report", json!({"names": ["no_such_sound"]})).await.unwrap();
    assert!(!e.ok, "{}", e.text);
}

/// Bots keep reading chat after more lines than a player's window keeps,
/// and click item slots like buttons.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bots_hear_everything_and_click_slots() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    setup(&mut c).await;
    ok(
        &mut c,
        "screen_save",
        json!({"name": "menu", "screen": {"elements": [
            {"id": "s1", "kind": "slot", "anchor": "center", "size": [60, 60], "value": "s1", "click": true}
        ]}}),
    )
    .await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 5})).await;
    for i in 0..130 {
        ok(
            &mut c,
            "play_step",
            json!({"ticks": 1, "inputs": [{"bot": "ana", "chat": format!("line {i}")}]}),
        )
        .await;
    }
    let r = ok(
        &mut c,
        "play_step",
        json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": "the last"}]}),
    )
    .await;
    assert!(logged(&r, "the last"), "{r}");
    let r = ok(&mut c, "play_step", json!({"ticks": 3, "inputs": [{"bot": "ana", "click": "s1"}]})).await;
    assert!(logged(&r, "clicked s1"), "{r}");
}
