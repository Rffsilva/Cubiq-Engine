//! Dev team issue #184, item 4: what a figure reaches for and looks at is
//! told to players that go by text.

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
    local other
    for _, q in game.players() do
        if q ~= p then other = q end
    end
    if text == "act" then
        local rail = game.entity(p).pos
        rail.y += 1.3
        rail.x += 0.3
        game.log("there", tostring(game.reach(p, "hand_r", rail)))
        game.look_at(p, "head", other)
        game.feet(p)
    end
    if text == "stop" then
        game.reach(p, "hand_r", nil, {back = 0})
        game.look_at(p, "head", nil)
        game.feet(p, false)
    end
end)
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_player_is_told_what_others_reach_for() {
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
    let say = |text: &str| json!({"ticks": 9, "inputs": [{"bot": "ana", "chat": text}]});
    ok(&mut c, "play_step", json!({"ticks": 10})).await;
    let s = ok(&mut c, "play_step", say("act")).await;
    assert!(s.to_string().contains("there true"), "{s}");
    let o = ok(&mut c, "play_observe", json!({"bot": "bo", "format": "json"})).await.to_string();
    for want in ["hand_r is on (", "head looks at bo #", "(head)", "feet follow the ground"] {
        assert!(o.contains(want), "{want}: {o}");
    }
    ok(&mut c, "play_step", say("stop")).await;
    let o = ok(&mut c, "play_observe", json!({"bot": "bo", "format": "json"})).await.to_string();
    assert!(
        !o.contains("hand_r") && !o.contains("looks at") && !o.contains("feet follow"),
        "{o}"
    );
}
