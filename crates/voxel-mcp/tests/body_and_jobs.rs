//! Engine team feedback, seen by a bot: a giant shows as a giant, slows
//! and stuns add up, a hidden player is left out, warning rings carry
//! their colour and a long job shows as busy instead of a frozen game.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r##"
game.on("chat", function(p, text)
    if text == "giant" then game.set_movement({scale = 3}, p) end
    if text == "slow" then game.movement_effect(p, "slow", {speed = 0.5}, 30) end
    if text == "frost" then game.movement_effect(p, "frost", {speed = 0.5, jump = 0.5}) end
    if text == "stun" then game.movement_effect(p, "stun", {stun = true}, 0.5) end
    if text == "thaw" then game.end_movement_effect(p, "frost") end
    if text == "hide" then game.hide(p, 1) end
    if text == "ring" then
        local e = game.entity(p)
        game.ring(e.pos, 3, {color = "#ff2020", seconds = 5})
    end
    if text == "build" then
        -- Each step takes 1 ms of real time, so the job needs dozens of
        -- ticks on any machine.
        game.job("Building the town", 2000, function(i)
            local t = game.clock()
            while game.clock() - t < 1 do end
        end, function() game.broadcast("built") end)
    end
    if text == "biome" then game.log("biome", tostring(game.biome(0, 0))) end
    local m = game.movement(p)
    game.log("moves", m.walk, tostring(game.hidden(p)))
end)
"##;

fn me(state: &Value, name: &str) -> Value {
    state["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["bot"] == name)
        .cloned()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bots_see_size_effects_hiding_colours_and_jobs() {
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
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(&mut c, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana", "bo"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10})).await;
    let say = |text: &str| json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": text}]});

    // A giant: play_state says how big, and so does play_observe.
    ok(&mut c, "play_step", say("giant")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    let ana = me(&st, "ana");
    assert!((ana["size"][1].as_f64().unwrap() - 5.4).abs() < 0.01, "{ana}");
    assert_eq!(ana["scale"], 3.0);
    assert!((ana["body"]["height"].as_f64().unwrap() - 5.4).abs() < 0.01, "{ana}");
    let o = ok(&mut c, "play_observe", json!({"bot": "bo", "format": "json"})).await;
    assert!(o.to_string().contains("big: 5.4 m tall (x3 size)"), "{o}");
    let o = ok(&mut c, "play_observe", json!({"bot": "ana", "format": "json"})).await;
    assert!(o.to_string().contains("5.4 m tall"), "{o}");

    // Slows add up instead of replacing each other; a stun stops all.
    let walk = |st: &Value| me(st, "ana")["body"]["walk"].as_f64().unwrap();
    let base = walk(&ok(&mut c, "play_state", json!({})).await);
    ok(&mut c, "play_step", say("slow")).await;
    ok(&mut c, "play_step", say("frost")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!((walk(&st) - base * 0.25).abs() < 1e-3, "{} vs {base}", walk(&st));
    assert_eq!(me(&st, "ana")["body"]["effects"].as_array().unwrap().len(), 2, "{st}");
    ok(&mut c, "play_step", say("stun")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(walk(&st), 0.0);
    // The stun has a time; afterwards the two slows are still there.
    ok(&mut c, "play_step", json!({"ticks": 40})).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!((walk(&st) - base * 0.25).abs() < 1e-3, "{st}");
    ok(&mut c, "play_step", say("thaw")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!((walk(&st) - base * 0.5).abs() < 1e-3, "{st}");
    // The bot's own prediction agrees with the server while slowed.
    let before = st["bots"][0]["corrections"].as_u64().unwrap();
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 40, "inputs": [{"bot": "ana", "move": [1, 0]}]}),
    )
    .await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(st["bots"][0]["corrections"].as_u64().unwrap() - before <= 1, "{st}");

    // Hidden for a second: marked, and left out of what others observe.
    ok(&mut c, "play_step", say("hide")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(me(&st, "ana")["hidden"], true);
    let o = ok(&mut c, "play_observe", json!({"bot": "bo", "format": "json"})).await;
    assert!(!o["data"]["things"].to_string().contains("ana"), "{o}");
    ok(&mut c, "play_step", json!({"ticks": 70})).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(me(&st, "ana").get("hidden").is_none(), "{st}");

    // A warning ring reaches the bots with its colour.
    ok(&mut c, "play_step", say("ring")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    let marks = st["bots"][1]["marks"].to_string();
    assert!(marks.contains("red #ff2020"), "{marks}");

    // A big job: busy (with how far) until it is done, then "built".
    let s = ok(&mut c, "play_step", say("build")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    let busy = st["busy"].to_string();
    assert!(busy.contains("Building the town"), "{st} {s}");
    let o = ok(&mut c, "play_observe", json!({"bot": "bo"})).await;
    assert!(o.to_string().contains("game busy: Building the town"), "{o}");
    let s = ok(&mut c, "play_step", json!({"ticks": 600, "until": {"message": "built"}})).await;
    assert!(s.to_string().contains("built"), "{s}");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(st.get("busy").is_none(), "{st}");

    // No biomes on a flat world.
    let s = ok(&mut c, "play_step", say("biome")).await;
    assert!(s.to_string().contains("biome nil"), "{s}");
}
