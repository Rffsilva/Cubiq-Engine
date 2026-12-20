//! The Loamhold suits: flying, a rope and a jetpack run on both sides, so
//! a bot's own prediction is never corrected; a giant body and keys the
//! game makes itself, pressed by a bot.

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
    game.set_keys({controls = {reload = "R"}}, p)
end)
game.on("chat", function(p, text)
    if text == "fly" then game.set_motion(p, {mode = "fly", speed = 6}) end
    if text == "jet" then game.set_motion(p, {accel = {x = 0, y = 28, z = 0}, drag = 0.5}) end
    if text == "rope" then
        local e = game.entity(p)
        game.set_motion(p, {tether = {point = {x = e.pos.x + 4, y = e.pos.y + 6, z = e.pos.z}, length = 5}})
    end
    if text == "land" then game.set_motion(p, nil) end
    if text == "giant" then game.set_movement({scale = 2}, p) end
    local m = game.motion(p)
    game.log("motion", m.mode, game.movement(p).height)
end)
game.on("control", function(p, name, down)
    game.log("control", name, tostring(down), tostring(game.held(p, name)))
end)
"#;

fn bot(state: &Value) -> &Value {
    &state["bots"][0]
}

async fn corrections(c: &mut InProcess) -> u64 {
    bot(&ok(c, "play_state", json!({})).await)["corrections"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn suits_move_smoothly_and_use_their_own_keys() {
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
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10})).await;

    // Fly up for two seconds, holding jump: rises, and the bot's own
    // prediction agrees with the server all the way.
    let s = ok(&mut c, "play_step", json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": "fly"}]})).await;
    assert!(s.to_string().contains("motion fly"), "{s}");
    let before = corrections(&mut c).await;
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 60, "inputs": [{"bot": "ana", "jump": true, "move": [1, 0]}]}),
    )
    .await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(bot(&st)["pos"][1].as_f64().unwrap() > 6.0, "{st}");
    let flew = corrections(&mut c).await - before;
    assert!(flew <= 1, "{flew} corrections while flying");

    // A jetpack and a rope: a steady push and a swing, no corrections.
    for how in ["land", "jet", "rope"] {
        ok(&mut c, "play_step", json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": how}]})).await;
        let before = corrections(&mut c).await;
        ok(&mut c, "play_step", json!({"ticks": 45})).await;
        let more = corrections(&mut c).await - before;
        assert!(more <= 1, "{more} corrections with {how}");
    }

    // A giant: twice as tall.
    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": "giant"}]}),
    )
    .await;
    assert!(s.to_string().contains("3.6"), "{s}");

    // The game's own key, pressed and let go by the bot.
    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 3, "inputs": [{"bot": "ana", "controls": {"reload": true}}]}),
    )
    .await;
    assert!(s.to_string().contains("control reload true true"), "{s}");
    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 3, "inputs": [{"bot": "ana", "controls": {"reload": false}}]}),
    )
    .await;
    assert!(s.to_string().contains("control reload false false"), "{s}");
}
