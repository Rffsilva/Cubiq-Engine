//! Issue #184, item 2: named looks a script switches in one tick, for one
//! player or everybody, with a fade or a hard cut.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r#"
game.on("chat", function(p, t)
    if t == "off" then game.set_look(nil)
    elseif t == "mine" then game.set_look("ink", {player = p})
    elseif t == "slow" then game.set_look("ember", {fade = 0.5})
    else game.set_look(t) end
    game.log("look", game.look(), game.look(p))
end)
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn looks_switch_in_one_tick() {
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
    let ember = json!({"figure_light": "toon", "toon_tones": 3, "line_swell": 1.5, "rim_colour": "#ffb040", "sky_colour": "#401010"});
    ok(&mut c, "look_save", json!({"name": "ember", "look": ember})).await;
    let listed = ok(
        &mut c,
        "look_save",
        json!({"name": "ink", "look": {"figure_light": "toon", "ink": "ink", "ink_keep": "#e08030"}}),
    )
    .await;
    assert_eq!(listed["looks"].as_array().unwrap().len(), 2, "{listed}");
    // Bad settings are refused with the field that is wrong.
    let bad = c.call("look_save", json!({"name": "x", "look": {"toon_tones": 9}})).await.unwrap();
    assert!(!bad.ok && bad.text.contains("toon_tones"), "{}", bad.text);
    let bad = c.call("look_save", json!({"name": "x", "look": {"time": 3}})).await.unwrap();
    assert!(!bad.ok, "{}", bad.text);
    ok(&mut c, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;

    let say = |t: &str| json!({"ticks": 1, "inputs": [{"bot": "ana", "chat": t}]});
    let s = ok(&mut c, "play_step", say("ember")).await;
    assert!(s["log"].to_string().contains("look ember ember"), "{s}");
    let s = ok(&mut c, "play_step", say("ink")).await;
    assert!(s["log"].to_string().contains("look ink ink"), "{s}");
    let s = ok(&mut c, "play_step", say("off")).await;
    assert!(s["log"].to_string().contains("look nil nil"), "{s}");
    // One player's own look; the game's stays.
    let s = ok(&mut c, "play_step", say("mine")).await;
    assert!(s["log"].to_string().contains("look nil ink"), "{s}");
    let s = ok(&mut c, "play_step", say("slow")).await;
    assert!(s["log"].to_string().contains("look ember ink"), "{s}");
    // A look that does not exist says so.
    let s = ok(&mut c, "play_step", say("nothing")).await;
    assert!(s["log"].to_string().contains("there is no look 'nothing'"), "{s}");
}
