//! Playing a whole game with nothing but a controller, over MCP: walking,
//! looking, pressing buttons, a conversation, and both kinds of menus.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r#"
game.set_keys{own_menu = true, controls = {reload = "R"}}
local menu = "menu"
game.on("join", function(p) game.ui(p, "hud") end)
game.on("device", function(p, d) game.log("device", d, game.prompt(p, "interact")) end)
game.on("control", function(p, name, down) game.log("control", name, down) end)
game.on("action", function(p, which)
    game.log("action", which)
    if which == "menu" then game.ui(p, menu) game.pause(true) end
    if which == "interact" then game.talk(p, "guard") end
end)
game.on("ui_click", function(p, id, screen, button)
    game.log("click", id, button)
    if id == "close" then game.pause(false) game.ui(p, "hud") end
    if id == "other" then menu = "glass" end
end)
game.on("ui_input", function(p, id, text) game.log("set", id, text) end)
game.on("choice", function(p, d, node, i) game.log("choice", node, i) end)
"#;

const GLASS: &str = r#"
glass glass "A menu with two pages" sort=menu
page main
  panel at=center
    button play "Play" first
    button settings "Settings" go=options
page options
  panel at=center
    slider volume "Volume" value=volume min=0 max=10 step=1 first
"#;

fn button(id: &str, y: f64) -> Value {
    json!({"id": id, "kind": "button", "anchor": "center", "offset": [0, y], "size": [300, 80], "text": id})
}

async fn setup() -> (tempfile::TempDir, InProcess) {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    let c2 = &mut c;
    ok(c2, "project_create", json!({"path": "game"})).await;
    let flat = json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true});
    ok(c2, "world_create", flat).await;
    ok(c2, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    let hud = json!([{"id": "hp", "kind": "text", "anchor": "top_left", "size": [200, 40], "text": "HP"}]);
    ok(c2, "screen_save", json!({"name": "hud", "screen": {"elements": hud}})).await;
    let menu = json!([button("close", -100.0), button("start", 0.0), button("other", 100.0)]);
    ok(c2, "screen_save", json!({"name": "menu", "screen": {"elements": menu}})).await;
    ok(c2, "glass_save", json!({"name": "glass", "text": GLASS})).await;
    let talk = json!({"start": "hello", "nodes": [{"id": "hello", "speaker": "Guard", "text": "Halt!", "choices": [
        {"text": "Why?", "goto": "end"}, {"text": "Let me in", "goto": "end"}, {"text": "Bye", "goto": "end"}]}]});
    ok(c2, "dialogue_save", json!({"name": "guard", "dialogue": talk})).await;
    ok(c2, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(c2, "play_start", json!({"bots": ["ana"]})).await;
    ok(c2, "play_step", json!({"ticks": 20})).await;
    (tmp, c)
}

/// A step with this controller, then half a second without a touch. What
/// the scripts logged, and the bot after it.
async fn pad(c: &mut InProcess, ticks: u64, pad: Value) -> (Vec<String>, Value) {
    let mut log = Vec::new();
    let mut bot = Value::Null;
    for (ticks, pad) in [(ticks, pad), (15, json!({}))] {
        let step = json!({"ticks": ticks, "inputs": [{"bot": "ana", "pad": pad}]});
        let r = ok(c, "play_step", step).await;
        for l in r["log"].as_array().unwrap() {
            let l = l.as_str().unwrap();
            assert!(!l.contains("ERROR"), "{l}");
            log.push(l.rsplit("[game] ").next().unwrap().to_string());
        }
        bot = r["bots"][0].clone();
    }
    (log, bot)
}

fn at(bot: &Value, i: usize) -> f64 {
    bot["pos"][i].as_f64().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_controller_plays_the_whole_game() {
    let (_tmp, mut c) = setup().await;
    let c = &mut c;
    // Forward is where the bot looks: +x at the start.
    let (log, bot) = pad(c, 30, json!({"left": [0, 1]})).await;
    assert_eq!(log, ["device xbox X"]);
    let walked = at(&bot, 0);
    assert!(walked > 2.0 && at(&bot, 2).abs() < 0.1, "{bot}");
    // A stick half over walks slower.
    let (_, bot) = pad(c, 30, json!({"left": [0, 0.5]})).await;
    let slow = at(&bot, 0) - walked;
    assert!(slow > 0.4 && slow < walked * 0.7, "{slow} against {walked}");
    // Turned right, forward is +z.
    let (_, bot) = pad(c, 14, json!({"right": [1, 0]})).await;
    let (x, z) = (at(&bot, 0), at(&bot, 2));
    let (_, bot) = pad(c, 30, json!({"left": [0, 1], "press": ["LS"]})).await;
    assert!(at(&bot, 2) - z > walked && (at(&bot, 0) - x).abs() < 1.0, "ran right: {bot}");

    // Action buttons; the game's own control has no button until it gets one.
    let (log, _) = pad(c, 12, json!({"press": ["RT", "RB", "Up"]})).await;
    assert_eq!(log, ["action primary", "action scroll_down", "action key1"]);
    let view = ok(c, "play_pad", json!({})).await;
    assert!(
        view["problems"][0].as_str().unwrap().contains("'reload' has no controller button"),
        "{view}"
    );

    // A conversation: down to the third answer, round to the first, back up.
    let (_, bot) = pad(c, 4, json!({"press": ["X"]})).await;
    assert_eq!(bot["pad_focus"], "answer 1", "{bot}");
    let (_, bot) = pad(c, 12, json!({"press": ["Down", "Down", "Down"]})).await;
    assert_eq!(bot["pad_focus"], "answer 1");
    let (log, _) = pad(c, 8, json!({"press": ["Up", "A"]})).await;
    assert_eq!(log, ["choice hello 3"]);

    // A menu of plain elements: the first button that is not the way out.
    let (log, bot) = pad(c, 4, json!({"press": ["Start"]})).await;
    assert_eq!(log, ["action menu"]);
    assert_eq!((&bot["screen"], &bot["pad_focus"]), (&json!("menu"), &json!("button start")));
    let (log, _) = pad(c, 12, json!({"press": ["Down", "A", "X"]})).await;
    assert_eq!(log, ["click other left", "click other right"]);
    let y = at(&bot, 1);
    let (log, bot) = pad(c, 4, json!({"press": ["B"]})).await;
    assert_eq!(log, ["click close left"], "and not the drop action");
    assert_eq!((&bot["screen"], at(&bot, 1)), (&json!("hud"), y));

    // A Glass menu: a page, a slider, and back.
    let (_, bot) = pad(c, 4, json!({"press": ["Start"]})).await;
    assert_eq!(bot["pad_focus"], "button play", "{bot}");
    let (log, bot) = pad(c, 12, json!({"press": ["Down", "A", "Right"]})).await;
    assert_eq!(bot["pad_focus"], "button volume", "{bot}");
    assert_eq!(log, ["click settings left", "set volume 1"]);
    let (_, bot) = pad(c, 4, json!({"press": ["B"]})).await;
    assert_eq!(bot["pad_focus"], "button play", "{bot}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mistakes_are_named() {
    let (_tmp, mut c) = setup().await;
    for (input, says) in [
        (json!({"pad": {"hold": ["Q"]}}), "no button 'Q'"),
        (json!({"pad": {"left": [0, 2]}}), "-1 to 1"),
        (json!({"pad": {"press": ["A", "A", "A"]}}), "12 ticks"),
        (json!({"pad": {}, "jump": true}), "leave out"),
    ] {
        let mut input = input;
        input["bot"] = json!("ana");
        let a = c.call("play_step", json!({"ticks": 10, "inputs": [input]})).await.unwrap();
        assert!(!a.ok && a.text.contains(says), "{}", a.text);
    }
}
