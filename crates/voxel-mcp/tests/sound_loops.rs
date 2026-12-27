//! Issue #65: scripts keep looping sounds playing in named slots, change
//! them as players move, and bots hear the changes.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r##"
game.loop("weather", "whoosh", {volume = 0.4, pitch = 0.9, fade = 2})
game.on("chat", function(p, text)
    if text == "cave" then game.loop_to(p, "place", "dig", {volume = 0.3}) end
    if text == "out" then game.end_loop("place", p) end
    if text == "birds" then game.loop("place", "beep", {volume = 0.2}) end
    if text == "dry" then game.loop("weather", nil, {fade = 3}) end
    if text == "bad" then
        local ok, err = pcall(game.loop, "weather", "no_such_sound")
        game.log("bad", tostring(err))
    end
    if text == "list" then
        local n = 0
        for _, l in ipairs(game.loops(p)) do n = n + 1; game.log("loop", l.slot, l.name) end
        game.log("count", n)
    end
end)
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slots_play_change_and_go_quiet() {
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
    let s = ok(&mut c, "play_step", json!({"ticks": 10})).await;
    // Both hear the rain from the start.
    let sounds = s["sounds"].to_string();
    assert!(sounds.contains("\"slot\":\"weather\""), "{s}");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(
        st["bots"][0]["loops"]
            .to_string()
            .contains("weather: whoosh (volume 0.40, pitch 0.90)"),
        "{st}"
    );

    let say = |who: &str, text: &str| json!({"ticks": 3, "inputs": [{"bot": who, "chat": text}]});
    // Everyone's birds; Ana walks into a cave and hears the cave instead.
    ok(&mut c, "play_step", say("ana", "birds")).await;
    let s = ok(&mut c, "play_step", say("ana", "cave")).await;
    let changed: Vec<&Value> = s["sounds"].as_array().unwrap().iter().filter(|x| x["slot"] == "place").collect();
    assert_eq!(changed.len(), 1, "{s}");
    assert_eq!(changed[0]["heard_by"], "ana");
    assert_eq!(changed[0]["name"], "dig");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(st["bots"][0]["loops"].to_string().contains("place: dig"), "{st}");
    assert!(st["bots"][1]["loops"].to_string().contains("place: beep"), "{st}");
    let o = ok(&mut c, "play_observe", json!({"bot": "ana"})).await;
    assert!(o.to_string().contains("hearing place: dig"), "{o}");
    let s = ok(&mut c, "play_step", say("ana", "list")).await;
    assert!(s.to_string().contains("count 2"), "{s}");
    // Out again: the birds come back; then the rain stops for everyone.
    let s = ok(&mut c, "play_step", say("ana", "out")).await;
    assert!(s["sounds"].to_string().contains("\"name\":\"beep\""), "{s}");
    let s = ok(&mut c, "play_step", say("ana", "dry")).await;
    let quiet: Vec<&Value> = s["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["slot"] == "weather" && x["name"] == "")
        .collect();
    assert_eq!(quiet.len(), 2, "{s}");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(!st["bots"][0]["loops"].to_string().contains("weather"), "{st}");
    // Unknown sounds are named.
    let s = ok(&mut c, "play_step", say("ana", "bad")).await;
    assert!(s.to_string().contains("there is no sound 'no_such_sound'"), "{s}");
}
