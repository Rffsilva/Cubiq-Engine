//! Glass, the language for game screens: written, checked and played over
//! MCP, with pages, switches and sliders that bots use as players do.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

async fn refused(c: &mut InProcess, tool: &str, args: Value) -> String {
    let a = c.call(tool, args).await.unwrap();
    assert!(!a.ok, "{tool} should refuse: {}", a.text);
    a.text
}

const GAME: &str = r#"
game.on("join", function(p)
    game.ui(p, "menu")
    game.ui_set(p, "music", 40)
end)
game.on("ui_click", function(p, id, screen) game.log("click " .. id .. " on " .. screen) end)
game.on("ui_input", function(p, id, text) game.log("set " .. id .. " = " .. text) end)
"#;

const MENU: &str = r#"glass menu "The way in."
look mine
menu
preview music=60 name="" subs=false

page main
  panel at=center w=560
    heading "Hill of Bells"
    button play "Play" .primary first
    button "Settings" go=options
page options
  panel at=center w=640
    heading "Settings"
    slider music "Music" value=music step=5 first
    toggle subs "Subtitles" value=subs
    input name "" hint="Your name" letters=8
    button "Back" go=back key="Esc"
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_menu_from_text_to_play() {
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

    let l = ok(&mut c, "glass_language", json!({})).await;
    assert!(l["reference"].as_str().unwrap().contains("panel"));
    let has = |list: &str, n: &str| l[list].as_array().unwrap().iter().any(|e| e["name"] == n && e["about"] != "");
    assert!(has("looks", "ember") && has("screens", "inventory"), "{l}");

    // A ready screen in another look.
    let hud = ok(
        &mut c,
        "glass_save",
        json!({"name": "hud", "from": "adventure_hud", "look": "parchment"}),
    )
    .await;
    assert_eq!(hud["kind"], "screen");
    let text = ok(&mut c, "glass_get", json!({"name": "hud"})).await;
    assert!(
        text["own"] == true && text["text"].as_str().unwrap().contains("look parchment"),
        "{text}"
    );

    // Its look is missing, then there.
    let e = refused(&mut c, "glass_save", json!({"name": "menu", "text": MENU})).await;
    assert!(e.contains("line 2") && e.contains("mine"), "{e}");
    let look = "look mine from ember\nstyle button.primary fill=#ffcc44 color=#201408\n";
    let s = ok(&mut c, "glass_save", json!({"name": "mine", "text": look})).await;
    assert_eq!(s["kind"], "look");
    let s = ok(&mut c, "glass_save", json!({"name": "menu", "text": MENU})).await;
    assert_eq!(s["notes"], json!([]), "{s}");
    // Mistakes say where and what instead.
    let e = refused(
        &mut c,
        "glass_save",
        json!({"name": "x", "text": "glass x \"X\"\npanle at=center\n"}),
    )
    .await;
    assert!(e.contains("line 2") && e.contains("panel"), "{e}");
    // Listed beside the others; the older tools say where to look.
    let l = ok(&mut c, "screen_list", json!({})).await;
    let menu = l["screens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "menu")
        .unwrap()
        .clone();
    assert!(menu["buttons"].to_string().contains("play"), "{menu}");
    let e = refused(&mut c, "screen_get", json!({"name": "menu"})).await;
    assert!(e.contains("glass_get"), "{e}");

    ok(&mut c, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 3})).await;
    let does = |k: &str, v: Value| json!({"ticks": 2, "inputs": [{"bot": "ana", k: v}]});
    let e = refused(&mut c, "play_step", does("click", json!("music"))).await;
    assert!(e.contains("settings"), "the page with it is not open: {e}");
    ok(&mut c, "play_step", does("click", json!("settings"))).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    let bot = &st["bots"][0];
    assert!(
        bot["buttons"].to_string().contains("subs") && !bot["buttons"].to_string().contains("\"play\""),
        "{bot}"
    );
    let s = ok(&mut c, "play_step", does("click", json!("subs"))).await;
    assert!(s["log"].to_string().contains("set subs = true"), "{s}");
    let s = ok(&mut c, "play_step", does("type_in", json!({"music": "75", "name": "Annabella"}))).await;
    assert!(s["log"].to_string().contains("set music = 75"), "{s}");
    assert!(s["log"].to_string().contains("set name = Annabell"), "{s}");
    ok(&mut c, "play_step", does("click", json!("back"))).await;
    let s = ok(&mut c, "play_step", does("click", json!("play"))).await;
    assert!(s["log"].to_string().contains("click play on menu"), "{s}");
}
