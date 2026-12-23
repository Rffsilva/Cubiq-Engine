//! Dev team issues #118 and #128: play_start shows what the scripts logged
//! while starting (first-tick errors included), and a game's own menu can
//! pause the world.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r##"
game.log("loaded")
game.after(0, function() error("first tick error") end)
local beats = 0
game.every(0.5, function() beats = beats + 1 end)
game.on("chat", function(p, text)
    if text == "menu" then game.log("pause", game.pause(true), game.paused()) end
    if text == "everyone" then game.log("pause all", game.pause(true, {all = true})) end
    if text == "close" then game.log("resume", game.pause(false), game.paused()) end
    if text == "when" then game.log("time", game.time(), "beats", beats) end
end)
"##;

async fn start(c: &mut InProcess) {
    ok(c, "project_create", json!({"path": "game"})).await;
    ok(
        c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(c, "script_write", json!({"name": "game", "source": GAME})).await;
}

fn said(step: &Value, what: &str) -> String {
    step["log"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l.as_str())
        .find(|l| l.contains(what))
        .unwrap_or_else(|| panic!("no '{what}' in {step}"))
        .trim_start_matches("[game] ")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_log_and_menu_pause() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    start(&mut c).await;
    let s = ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    // #118: what the first tick logged, errors included.
    let log = s["log"].to_string();
    assert!(log.contains("loaded"), "{s}");
    assert!(log.contains("ERROR") && log.contains("first tick error"), "{s}");

    let say = |text: &str| json!({"ticks": 2, "inputs": [{"bot": "ana", "chat": text}]});
    ok(&mut c, "play_step", json!({"ticks": 30})).await;
    let before = ok(&mut c, "play_step", say("when")).await;
    let s = ok(&mut c, "play_step", say("menu")).await;
    assert_eq!(said(&s, "pause"), "pause true true");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(st["paused"], true, "{st}");
    let pos = st["bots"][0]["pos"].clone();
    let tick = st["tick"].clone();
    // Ten seconds of walking in the menu: nobody moves, no timer runs and
    // the clock stands.
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 300, "inputs": [{"bot": "ana", "move": [1, 0], "run": true}]}),
    )
    .await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(st["bots"][0]["pos"], pos, "{st}");
    assert_eq!(st["tick"], tick);
    let during = ok(&mut c, "play_step", say("when")).await;
    let (b, d) = (said(&before, "time"), said(&during, "time"));
    let beats = |l: &str| l.rsplit(' ').next().unwrap().parse::<u32>().unwrap();
    assert_eq!(beats(&b), beats(&d), "{b} / {d}");
    // The menu's close button ends it.
    let s = ok(&mut c, "play_step", say("close")).await;
    assert_eq!(said(&s, "resume"), "resume true false");
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 30, "inputs": [{"bot": "ana", "move": [1, 0]}]}),
    )
    .await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(st.get("paused").is_none_or(|p| p == false), "{st}");
    assert_ne!(st["bots"][0]["pos"], pos, "{st}");
    let after = ok(&mut c, "play_step", say("when")).await;
    assert!(beats(&said(&after, "time")) > beats(&d));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_players_menu_does_not_stop_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    start(&mut c).await;
    ok(&mut c, "play_start", json!({"bots": ["ana", "bo"]})).await;
    let say = |text: &str| json!({"ticks": 2, "inputs": [{"bot": "ana", "chat": text}]});
    let s = ok(&mut c, "play_step", say("menu")).await;
    assert_eq!(said(&s, "pause"), "pause false false");
    let s = ok(&mut c, "play_step", say("everyone")).await;
    assert_eq!(said(&s, "pause all"), "pause all true");
    ok(&mut c, "play_step", say("close")).await;
}
