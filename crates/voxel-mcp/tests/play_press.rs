//! play_press finds buttons that work only for a bot in a hurry.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

/// A clock writes "here" over the name of the town the shop needs.
const SHOP: &str = r##"
local towns = {ford = {price = 10}}
local at, coins, gear = nil, 100, false
local function show(p)
    game.ui_set(p, "coins", coins)
    game.ui_set(p, "goods", not gear)
    game.ui_set(p, "gear", gear)
end
game.on("action", function(p, which)
    if which == "interact" then at = "ford" show(p) game.ui(p, "shop") end
end)
game.every(1, function() if at then at = "here" end end)
game.on("ui_click", function(p, id)
    if id == "buy" then coins -= towns[at].price show(p) end
    if id == "sell" then coins += 5 show(p) end
    if id == "t_goods" then gear = false show(p) end
    if id == "t_gear" then gear = true show(p) end
    if id == "click" then game.sound_to(p, "tick") end
    if id == "hat" then coins -= 1 show(p) end
    if id == "leave" then game.ui(p, nil) end
end)
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finds_a_button_that_dies_after_a_second() {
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
    let button =
        |id: &str, y: i32| json!({"kind": "button", "id": id, "text": id, "offset": [0, y], "size": [200, 50], "anchor": "center"});
    let mut elements =
        vec![json!({"kind": "text", "id": "c", "text": "{coins}", "offset": [0, -200], "size": [200, 50], "anchor": "center"})];
    let ids = ["leave", "t_goods", "t_gear", "buy", "sell", "idle", "click", "hat"];
    for (i, id) in ids.iter().enumerate() {
        let mut b = button(id, i as i32 * 70 - 200);
        match *id {
            "buy" | "sell" => b["show_if"] = json!("goods"),
            "hat" => b["show_if"] = json!("gear"),
            _ => {}
        }
        elements.push(b);
    }
    ok(&mut c, "screen_save", json!({"name": "shop", "screen": {"elements": elements}})).await;
    ok(&mut c, "sound_design", json!({"name": "tick", "words": "short high retro coin"})).await;
    ok(&mut c, "script_write", json!({"name": "main", "source": SHOP})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    let none = c.call("play_press", json!({})).await.unwrap();
    assert!(!none.ok && none.text.contains("open"), "{}", none.text);

    let r = ok(&mut c, "play_press", json!({"open": {"act": "interact"}})).await;
    let of = |r: &Value, id: &str| {
        r["presses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["button"] == id)
            .unwrap_or_else(|| panic!("{id}: {r}"))
            .clone()
    };
    assert_eq!(of(&r, "buy")["result"], "error", "{r}");
    assert_eq!(of(&r, "idle")["result"], "nothing", "{r}");
    assert_eq!(of(&r, "sell")["result"], "answered", "{r}");
    assert_eq!(of(&r, "leave")["result"], "answered", "{r}");
    assert_eq!(of(&r, "click")["result"], "only a sound", "{r}");
    // Both pages behind the tabs were visited, on one opening of the shop.
    assert_eq!(of(&r, "hat")["result"], "answered", "{r}");
    assert!(r.get("not_pressed").is_none(), "{r}");
    // In a hurry the same button works.
    ok(&mut c, "play_stop", json!({})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    let r = ok(
        &mut c,
        "play_press",
        json!({"open": {"act": "interact"}, "wait_s": 0, "skip": ["leave", "sell", "idle", "t_goods", "t_gear", "click", "hat"]}),
    )
    .await;
    assert_eq!(of(&r, "buy")["result"], "answered", "{r}");
}
