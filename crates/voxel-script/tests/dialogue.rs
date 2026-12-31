//! Dialogue and saved player data on a real game server core.

use std::path::Path;

use serde_json::json;
use voxel_api::session::dialogue;
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::{ClientMsg, DialogueView, ServerMsg};
use voxel_script::{Script, ScriptRules, check};

/// Script time allowed per tick here. These tests are about what the
/// scripts do; with the game's 50 ms (wall clock) a busy test machine
/// now and then stopped an innocent script as "an endless loop". The
/// limit itself is tested in scripts.rs.
const PATIENT: std::time::Duration = std::time::Duration::from_secs(20);

const GUARD: &str = r#"
start = "halt"

[[nodes]]
id = "halt"
speaker = "Guard"
text = "Halt, {name}! You carry {coin} coins."

[[nodes.choices]]
text = "I have a pass."
goto = "pass"
if = "pass"

[[nodes.choices]]
text = "Who are you?"
goto = "who"
if = "!met_guard"
set = { met_guard = true, mood = "curious" }

[[nodes.choices]]
text = "Never mind."

[[nodes]]
id = "who"
speaker = "Guard"
text = "I guard this gate."

[[nodes.choices]]
text = "Back"
goto = "halt"

[[nodes]]
id = "pass"
speaker = "Guard"
text = "Go on through."
"#;

fn project(root: &Path) -> (String, Vec<(String, Vec<u8>)>) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    s.dialogue_save("guard", &dialogue::parse(GUARD).unwrap()).unwrap();
    s.snapshot_files().unwrap()
}

fn server(dir: &Path, source: &str) -> ServerCore {
    // Each start gets a fresh project to copy; the game folder is shared.
    let src = (0..).map(|i| dir.join(format!("src{i}"))).find(|p| !p.exists()).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    let (world, files) = project(&src);
    let scripts = vec![Script {
        name: "s".into(),
        source: source.into(),
    }];
    assert_eq!(check(&scripts), Vec::new(), "the checker knows the new functions and events");
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    core.rules = Some(Box::new(ScriptRules::new(scripts).unwrap().with_tick_budget(PATIENT)));
    core
}

fn logs(core: &mut ServerCore) -> (Vec<String>, Vec<String>) {
    let mut info = Vec::new();
    let mut err = Vec::new();
    for l in core.log.drain(..) {
        match l {
            LogLine::Info(s) => info.push(s),
            LogLine::Error(s) => err.push(s),
        }
    }
    (info, err)
}

/// What one client was sent: dialogue updates and item updates.
#[derive(Default)]
struct Seen {
    dialogue: Vec<DialogueView>,
    items: Vec<std::collections::BTreeMap<String, u32>>,
}

fn run(core: &mut ServerCore, ticks: usize, seen: &mut Seen) {
    for _ in 0..ticks {
        core.tick();
        for o in core.take_outgoing() {
            if let ServerMsg::State(st) = o.msg {
                seen.dialogue.extend(st.dialogue);
                seen.items.extend(st.items);
            }
        }
    }
}

fn choose(core: &mut ServerCore, node: &str, index: u32) {
    core.handle(1, ClientMsg::DialogueChoose { node: node.into(), index });
}

const TALK: &str = r#"
game.on("join", function(p, name)
    game.give(p, "coin", 3)
    game.talk(p, "guard")
    local ok, err = pcall(game.talk, p, "nobody")
    game.log("bad", tostring(err))
end)
game.on("choice", function(p, dialogue, node, index)
    game.log("choice", dialogue, node, index, tostring(game.data(p, "met_guard")), tostring(game.data(p, "mood")))
end)
game.on("talk_end", function(p, dialogue)
    game.log("ended", dialogue)
    game.set_data(p, "talked", true)
end)
"#;

#[test]
fn a_conversation_runs_from_talk_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(dir.path(), TALK);
    core.connect(1, VERSION, "ann", true).unwrap();
    let mut seen = Seen::default();
    run(&mut core, 4, &mut seen);
    assert_eq!(seen.dialogue.len(), 1, "sent once, when it opens");
    let v = seen.dialogue[0].clone();
    assert_eq!((v.name.as_str(), v.node.as_str(), v.speaker.as_str()), ("guard", "halt", "Guard"));
    assert_eq!(v.text, "Halt, ann! You carry 3 coins.");
    assert_eq!(v.choices, ["Who are you?", "Never mind."], "the pass answer needs a pass");
    assert_eq!(seen.items.last().unwrap()["coin"], 3);

    // Answers that are not on offer change nothing.
    choose(&mut core, "halt", 7);
    choose(&mut core, "who", 0);
    run(&mut core, 2, &mut seen);
    assert_eq!(seen.dialogue.len(), 1);

    // "Who are you?" is the node's second choice as written.
    choose(&mut core, "halt", 0);
    run(&mut core, 2, &mut seen);
    assert_eq!(seen.dialogue.last().unwrap().node, "who");
    assert_eq!(seen.dialogue.last().unwrap().choices, ["Back"]);
    let slot = &core.clients[&1];
    assert_eq!(slot.data.data["met_guard"], json!(true));
    assert_eq!(slot.data.data["mood"], json!("curious"));

    // Back: the answer that needed "not met yet" is gone.
    choose(&mut core, "who", 0);
    run(&mut core, 2, &mut seen);
    assert_eq!(seen.dialogue.last().unwrap().choices, ["Never mind."]);
    choose(&mut core, "halt", 0);
    run(&mut core, 2, &mut seen);
    assert_eq!(
        seen.dialogue.last().unwrap(),
        &DialogueView::default(),
        "an empty view closes the box"
    );
    assert!(core.clients[&1].talk.is_none());
    choose(&mut core, "", 0);
    run(&mut core, 2, &mut seen);

    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l.contains("no dialogue 'nobody'")), "{info:?}");
    let mine: Vec<&str> = info
        .iter()
        .filter_map(|l| l.strip_prefix("[s] "))
        .filter(|l| !l.starts_with("bad"))
        .collect();
    assert_eq!(
        mine,
        [
            "choice guard halt 2 true curious",
            "choice guard who 1 true curious",
            "choice guard halt 3 true curious",
            "ended guard",
        ]
    );
    assert_eq!(core.clients[&1].data.data["talked"], json!(true));
}

#[test]
fn scripts_start_anywhere_end_early_and_nodes_without_choices_continue() {
    let dir = tempfile::tempdir().unwrap();
    let s = r#"
game.on("join", function(p)
    game.give(p, "pass")
    game.talk(p, "guard")
end)
game.on("choice", function(p, dialogue, node, index)
    game.log("choice", node, index)
    if node == "pass" then
        game.talk(p, "guard", "who")
        game.after(0.2, function() game.log("closed", tostring(game.end_talk(p)), tostring(game.end_talk(p))) end)
    end
end)
game.on("talk_end", function(p, dialogue) game.log("ended", dialogue) end)
"#;
    let mut core = server(dir.path(), s);
    core.connect(1, VERSION, "ann", true).unwrap();
    let mut seen = Seen::default();
    run(&mut core, 4, &mut seen);
    assert_eq!(
        seen.dialogue[0].choices,
        ["I have a pass.", "Who are you?", "Never mind."],
        "holding the item counts"
    );
    choose(&mut core, "halt", 0);
    run(&mut core, 2, &mut seen);
    assert_eq!(seen.dialogue.last().unwrap().choices, ["Continue"]);
    choose(&mut core, "pass", 0);
    run(&mut core, 12, &mut seen);
    let nodes: Vec<&str> = seen.dialogue.iter().map(|d| d.node.as_str()).collect();
    assert_eq!(
        nodes,
        ["halt", "pass", "who", ""],
        "closing and reopening in one tick is one update"
    );
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    let mine: Vec<&str> = info.iter().filter_map(|l| l.strip_prefix("[s] ")).collect();
    assert_eq!(
        mine,
        ["choice halt 1", "choice pass 0", "ended guard", "closed true false", "ended guard"]
    );
}

const KEEP: &str = r#"
game.on("join", function(p, name)
    local visits = (game.data(p, "visits") or 0) + 1
    game.set_data(p, "visits", visits)
    game.set_data(p, "title", "hero")
    game.set_data(p, "gone", 1)
    game.set_data(p, "gone", nil)
    game.log("visit", name, visits, game.give(p, "coin", 5), tostring(game.take(p, "coin", 2)), tostring(game.take(p, "gem")))
    local n = 0
    for item, count in game.items(p) do n += count end
    game.log("holds", n, game.count(p, "coin"), game.count(p, "gem"), tostring(game.data(p, "gone")))
    game.log("bad", tostring(select(2, pcall(game.set_data, p, "t", print))), tostring(select(2, pcall(game.give, p, "coin", -1))),
        tostring(select(2, pcall(game.give, 9999, "coin"))))
end)
"#;

#[test]
fn player_data_survives_leaving_and_a_server_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut seen = Seen::default();
    {
        let mut core = server(dir.path(), KEEP);
        core.connect(1, VERSION, "ann", true).unwrap();
        core.connect(2, VERSION, "Bob B", true).unwrap();
        run(&mut core, 3, &mut seen);
        let (info, err) = logs(&mut core);
        assert!(err.is_empty(), "{err:?}");
        assert!(info.contains(&"[s] visit ann 1 5 true false".to_string()), "{info:?}");
        assert!(info.contains(&"[s] holds 3 3 0 nil".to_string()), "{info:?}");
        let bad = info.iter().find(|l| l.starts_with("[s] bad")).unwrap();
        assert!(
            bad.contains("values are numbers, text, true/false, tables of those, or nil"),
            "{bad}"
        );
        assert!(bad.contains("count must be a whole number"), "{bad}");
        assert!(bad.contains("9999 is not a player"), "{bad}");
        // Leaving writes the file at once; coming back reads it.
        core.disconnect(1);
        let file = dir.path().join("game/saves/players/ann.json");
        let mut on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        // With when it was written, for `game.away`.
        assert!(on_disk.as_object_mut().unwrap().remove("saved_at").is_some_and(|t| t.is_u64()));
        assert_eq!(on_disk, json!({"data": {"visits": 1, "title": "hero"}, "items": {"coin": 3}}));
        core.connect(3, VERSION, "ann", true).unwrap();
        run(&mut core, 3, &mut seen);
        let (info, _) = logs(&mut core);
        assert!(info.contains(&"[s] visit ann 2 8 true false".to_string()), "{info:?}");
        // Bob never leaves: the timed save has not come yet, stopping the
        // server writes him.
        assert!(!dir.path().join("game/saves/players/%42ob%20%42.json").exists());
    }
    assert!(dir.path().join("game/saves/players/%42ob%20%42.json").exists());

    // A new server on the same game folder: the project copy is written
    // again, the players' data is still there.
    let mut core = server(dir.path(), KEEP);
    core.connect(1, VERSION, "ann", true).unwrap();
    core.connect(2, VERSION, "Bob B", true).unwrap();
    core.connect(3, VERSION, "cy", true).unwrap();
    let mut seen = Seen::default();
    run(&mut core, 3, &mut seen);
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.contains(&"[s] visit ann 3 11 true false".to_string()), "{info:?}");
    assert!(info.contains(&"[s] visit Bob B 2 8 true false".to_string()), "{info:?}");
    assert!(info.contains(&"[s] visit cy 1 5 true false".to_string()), "{info:?}");
    assert_eq!(core.clients[&1].data.data["title"], json!("hero"));
    assert!(seen.items.iter().any(|i| i.get("coin") == Some(&9)), "clients are told their items");

    // Changes are written every 10 seconds without anyone leaving.
    let file = dir.path().join("game/saves/players/cy.json");
    assert!(!file.exists());
    run(&mut core, 300, &mut seen);
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"coin\": 3"));
}
