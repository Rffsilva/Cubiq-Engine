//! Dev team issue #167: a game opens its own menu on Esc and pauses in the
//! same tick. The player must see the menu every time, and Esc must reach
//! the game while it is paused, so it can close the menu.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r#"
game.set_keys{own_menu = true}
game.on("join", function(p) game.ui(p, "hud") end)
local open = false
local function close(p)
    open = false
    game.pause(false)
    game.ui(p, "hud")
end
game.on("action", function(p, which)
    if which ~= "menu" then return end
    game.log("menu pressed", open)
    if open then return close(p) end
    open = true
    game.ui(p, "menu")
    game.pause(true)
end)
game.on("ui_click", function(p, id) if id == "close" then close(p) end end)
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
        json!({"name": "hud", "screen": {"elements": [
            {"id": "hp", "kind": "text", "anchor": "top_left", "size": [200, 40], "text": "HP"}
        ]}}),
    )
    .await;
    ok(
        c,
        "screen_save",
        json!({"name": "menu", "screen": {"elements": [
            {"id": "close", "kind": "button", "anchor": "center", "size": [300, 80], "text": "Close"}
        ]}}),
    )
    .await;
    ok(c, "script_write", json!({"name": "game", "source": GAME})).await;
}

async fn state(c: &mut InProcess) -> (bool, String) {
    let st = ok(c, "play_state", json!({})).await;
    let paused = st.get("paused").is_some_and(|p| p == true);
    (paused, st["bots"][0]["screen"].as_str().unwrap_or("").to_string())
}

fn press() -> Value {
    json!({"ticks": 1, "inputs": [{"bot": "ana", "act": "menu"}]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn menu_opened_with_a_pause_shows_and_esc_closes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    setup(&mut c).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 20})).await;
    for round in 0..4 {
        ok(&mut c, "play_step", press()).await;
        ok(&mut c, "play_step", json!({"ticks": 10})).await;
        assert_eq!(state(&mut c).await, (true, "menu".into()), "round {round}: opened");
        if round % 2 == 0 {
            ok(
                &mut c,
                "play_step",
                json!({"ticks": 1, "inputs": [{"bot": "ana", "click": "close"}]}),
            )
            .await;
        } else {
            // Esc again, while the world stands still.
            ok(&mut c, "play_step", press()).await;
        }
        ok(&mut c, "play_step", json!({"ticks": 10})).await;
        assert_eq!(state(&mut c).await, (false, "hud".into()), "round {round}: closed");
        // An odd number of ticks, so the next pause starts on a tick of
        // the other kind (states go out every second tick).
        ok(&mut c, "play_step", json!({"ticks": 101})).await;
    }
}
