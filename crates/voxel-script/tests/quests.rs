//! Quests on a real game server core with a connected player: every goal
//! type, starting from a dialogue, rewards, the quest log sent to the
//! client, and progress that survives a server restart.

use std::path::Path;

use serde_json::{Value, json};
use voxel_api::session::{dialogue, quests};
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::{ClientMsg, QuestView, ServerMsg};
use voxel_script::{Script, ScriptRules, check};
use voxel_sim::ActionKind;

const ELDER: &str = r#"
[[nodes]]
id = "hello"
speaker = "Elder"
text = "Welcome, {name}."

[[nodes.choices]]
text = "Any work for me?"
if = "!quest_tour"
set = { quest_tour = "active" }

[[nodes.choices]]
text = "I am on it."
if = "quest_tour_gather"

[[nodes.choices]]
text = "All done!"
if = "quest_tour_done"

[[nodes.choices]]
text = "Bye."
"#;

const SMITH: &str = r#"
[[nodes]]
id = "hi"
speaker = "Smith"
text = "Mind the sparks."
"#;

const TOUR: &str = r#"
title = "Grand tour"
description = "One step of every kind."

[[steps]]
id = "greet"
text = "Say hello to the smith"
goal = "talk_to"
target = "smith"

[[steps]]
id = "gather"
text = "Find 2 herbs"
goal = "collect"
target = "herb"
count = 2
take = true

[[steps]]
goal = "reach"
target = "well"
radius = 2

[[steps]]
text = "Walk through the gate"
goal = "reach"
target = "gate"

[[steps]]
goal = "reach"
at = [30, 0, 30]

[[steps]]
id = "hunt"
goal = "defeat"
target = "wolf"
count = 2

[[steps]]
goal = "flag"
target = "blessed"

[[steps]]
text = "Wait for the bell"
goal = "flag"
target = "never_set"

[rewards]
items = { coin = 5 }
data = { hero = true }
score = 3
"#;

const SCRIPT: &str = r#"
game.on("quest_start", function(p, quest) game.log("start", quest) end)
game.on("quest_step", function(p, quest, step) game.log("step", quest, step, game.quest_state(p, quest)) end)
game.on("quest_done", function(p, quest) game.log("done", quest, game.count(p, "coin")) end)
game.on("action", function(p, which)
    if which == "secondary" then
        for _, id in game.entities("wolf") do
            game.damage(id, 100, p)
            break
        end
    elseif which == "primary" then
        if game.data(p, "blessed") then
            game.log("progress", game.quest_progress(p, "tour"))
        else
            game.set_data(p, "blessed", true)
        end
    end
end)
game.on("join", function(p)
    game.log("joined", game.quest_state(p, "tour"))
    game.log("bad", tostring(select(2, pcall(game.quest_start, p, "nope"))))
end)
"#;

fn project(root: &Path) -> (String, Vec<(String, Vec<u8>)>) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let mut place = |e: Value| {
        s.entity_place(&serde_json::from_value(e.clone()).unwrap())
            .unwrap_or_else(|err| panic!("{e}: {err:?}"));
    };
    place(json!({"kind": "spawn", "pos": [0, 0, 0]}));
    place(json!({"kind": "villager", "name": "elder", "pos": [10, 0, 0], "script": "kit/talker", "props": {"dialogue": "elder"}}));
    place(
        json!({"kind": "villager", "name": "smith", "pos": [20, 0, 0], "script": "kit/talker", "props": {"dialogue": "smith", "hint": ""}}),
    );
    for z in [10, 14] {
        place(json!({"kind": "herb", "pos": [0, 0.5, z], "script": "kit/pickup", "props": {"item": "herb", "value": 0}}));
    }
    place(json!({"kind": "marker", "name": "well", "pos": [-20, 0, 0]}));
    place(json!({"kind": "trigger", "name": "gate", "pos": [-20, 0, -40], "size": [20, 4, 20]}));
    for x in [50, 52] {
        place(json!({"kind": "wolf", "pos": [x, 0, 50], "script": "kit/health", "props": {"max_hp": 10}}));
    }
    s.dialogue_save("elder", &dialogue::parse(ELDER).unwrap()).unwrap();
    s.dialogue_save("smith", &dialogue::parse(SMITH).unwrap()).unwrap();
    let tour = quests::parse(TOUR).unwrap();
    let c = s.quest_check("tour", &tour).unwrap();
    assert!(c.ok && c.warnings.is_empty(), "{c:?}");
    s.quest_save("tour", &tour).unwrap();
    s.snapshot_files().unwrap()
}

fn server(dir: &Path, n: usize) -> ServerCore {
    // Each start copies a fresh project; the game folder (saves) is shared.
    let src = dir.join(format!("src{n}"));
    std::fs::create_dir_all(&src).unwrap();
    let (world, files) = project(&src);
    let scripts = vec![Script {
        name: "s".into(),
        source: SCRIPT.into(),
    }];
    assert_eq!(check(&scripts), Vec::new(), "the checker knows the quest functions and events");
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    core.rules = Some(Box::new(ScriptRules::new(scripts).unwrap()));
    core.connect(1, VERSION, "ann", true).unwrap();
    core
}

/// What the client was sent and what scripts logged.
#[derive(Default)]
struct Seen {
    quests: Vec<Vec<QuestView>>,
    log: Vec<String>,
}

impl Seen {
    fn quest(&self) -> &QuestView {
        &self.quests.last().expect("a quest log was sent")[0]
    }
}

fn run(core: &mut ServerCore, ticks: usize, seen: &mut Seen) {
    for _ in 0..ticks {
        core.tick();
        for l in core.log.drain(..) {
            match l {
                LogLine::Info(s) => {
                    if let Some((_, text)) = s.strip_prefix('[').and_then(|s| s.split_once("] ")) {
                        seen.log.push(text.to_string());
                    }
                }
                LogLine::Error(s) => panic!("script error: {s}\nlog so far: {:#?}", seen.log),
            }
        }
        for o in core.take_outgoing() {
            if let ServerMsg::State(st) = o.msg {
                seen.quests.extend(st.quests);
            }
        }
    }
}

fn teleport(core: &mut ServerCore, to: [f64; 3]) {
    let p = core.clients[&1].entity;
    let e = core.sim.entities.get_mut(&p).unwrap();
    e.pos = to;
    let c = e.character.as_mut().unwrap();
    c.pos = to;
    c.vel = [0.0; 3];
}

fn press(core: &mut ServerCore, which: ActionKind) {
    core.handle(
        1,
        ClientMsg::Act {
            which,
            aim: [1.0, 0.0, 0.0],
            from: None,
        },
    );
}

fn data(core: &ServerCore, key: &str) -> Value {
    core.clients[&1].data.data.get(key).cloned().unwrap_or(Value::Null)
}

#[test]
fn a_quest_goes_through_every_goal_and_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(dir.path(), 0);
    let mut seen = Seen::default();
    run(&mut core, 5, &mut seen);
    assert_eq!(seen.log[0], "joined none");
    assert!(
        seen.log[1].contains("there is no quest 'nope'") && seen.log[1].contains("quests: tour"),
        "{}",
        seen.log[1]
    );
    assert!(seen.quests.is_empty(), "no quest log is sent before a quest starts");

    // The elder's first answer starts the quest (set = {quest_tour = "active"}).
    teleport(&mut core, [9.0, 0.0, 0.0]);
    run(&mut core, 2, &mut seen);
    press(&mut core, ActionKind::Interact);
    run(&mut core, 3, &mut seen);
    let talk = core.clients[&1].talk.clone().expect("the talker opened its dialogue");
    assert_eq!(talk.view.choices, ["Any work for me?", "Bye."]);
    core.handle(
        1,
        ClientMsg::DialogueChoose {
            node: "hello".into(),
            index: 0,
        },
    );
    run(&mut core, 8, &mut seen);
    assert!(seen.log.contains(&"start tour".to_string()), "{:?}", seen.log);
    assert_eq!(data(&core, "quest_tour"), "active");
    assert_eq!(
        (data(&core, "quest_tour_step"), data(&core, "quest_tour_greet")),
        (json!(1), json!(true))
    );
    let q = seen.quest().clone();
    assert_eq!(
        (q.name.as_str(), q.title.as_str(), q.done, q.step, q.steps),
        ("tour", "Grand tour", false, 1, 8)
    );
    assert_eq!((q.text.as_str(), q.have, q.need), ("Say hello to the smith", 0, 1));
    assert_eq!(core.clients[&1].ui.values["quest"], "Grand tour: Say hello to the smith");

    // talk_to: a conversation with the smith.
    teleport(&mut core, [19.0, 0.0, 0.0]);
    run(&mut core, 2, &mut seen);
    press(&mut core, ActionKind::Interact);
    run(&mut core, 3, &mut seen);
    core.handle(
        1,
        ClientMsg::DialogueChoose {
            node: "hi".into(),
            index: 0,
        },
    );
    run(&mut core, 8, &mut seen);
    assert_eq!(seen.log.last().unwrap(), "step tour 1 active 1 1 1");
    assert_eq!(
        (data(&core, "quest_tour_step"), data(&core, "quest_tour_greet")),
        (json!(2), Value::Null)
    );
    assert_eq!(data(&core, "quest_tour_gather"), true);

    // collect: two herbs lying around; the count shows on the way.
    teleport(&mut core, [0.0, 0.0, 10.0]);
    run(&mut core, 10, &mut seen);
    assert_eq!(core.clients[&1].data.count("herb"), 1, "kit/pickup gives saved items");
    assert_eq!((seen.quest().have, seen.quest().need), (1, 2));
    assert_eq!(core.clients[&1].ui.values["quest"], "Grand tour: Find 2 herbs (1/2)");
    teleport(&mut core, [0.0, 0.0, 14.0]);
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.log.last().unwrap(), "step tour 2 active 2 2 2");
    assert_eq!(core.clients[&1].data.count("herb"), 0, "take = true hands the herbs over");
    assert_eq!(seen.quest().text, "Go to well");

    // reach an entity: 5 m away is not there, 1.5 m is.
    teleport(&mut core, [-15.0, 0.0, 0.0]);
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.quest().step, 3);
    teleport(&mut core, [-18.5, 0.0, 0.0]);
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.quest().step, 4);

    // The server stops and starts again: the player is where they were.
    drop(core);
    let mut core = server(dir.path(), 1);
    let mut seen = Seen::default();
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.log[0], "joined active 4 0 1");
    let q = seen.quest().clone();
    assert_eq!((q.step, q.text.as_str()), (4, "Walk through the gate"));
    assert!(
        !seen.log.iter().any(|l| l.starts_with("start")),
        "not started twice: {:?}",
        seen.log
    );

    // reach a trigger: its edge is 9 m from its centre.
    teleport(&mut core, [-20.0, 0.0, -31.0]);
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.quest().step, 5);
    // reach a point.
    teleport(&mut core, [29.0, 0.0, 29.0]);
    run(&mut core, 10, &mut seen);
    assert_eq!((seen.quest().step, seen.quest().need), (6, 2));
    assert_eq!(data(&core, "quest_tour_hunt"), true);

    // defeat: two wolves beaten by the player.
    press(&mut core, ActionKind::Secondary);
    run(&mut core, 10, &mut seen);
    assert_eq!((seen.quest().step, seen.quest().have), (6, 1));
    press(&mut core, ActionKind::Secondary);
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.quest().step, 7);

    // flag: a saved value a script (or a dialogue) sets.
    press(&mut core, ActionKind::Primary);
    run(&mut core, 10, &mut seen);
    assert_eq!(seen.quest().step, 8);
    // The last step is finished by a script with game.quest_progress.
    press(&mut core, ActionKind::Primary);
    run(&mut core, 10, &mut seen);
    let tail: Vec<&str> = seen.log.iter().rev().take(3).rev().map(String::as_str).collect();
    assert_eq!(tail, ["step tour 8 active 8 1 1", "done tour 5", "progress done"]);
    let q = seen.quest().clone();
    assert!(q.done && q.text.is_empty(), "{q:?}");
    assert_eq!(
        (data(&core, "quest_tour"), data(&core, "quest_tour_done")),
        (json!("done"), json!(true))
    );
    assert_eq!((data(&core, "hero"), data(&core, "quest_tour_step")), (json!(true), Value::Null));
    assert_eq!(core.clients[&1].data.count("coin"), 5);
    assert_eq!(core.clients[&1].ui.values["score"], 3);
    assert!(!core.clients[&1].ui.values.contains_key("quest"), "nothing left to track");

    // The elder now offers the "done" answer, and the quest cannot start again.
    teleport(&mut core, [9.0, 0.0, 0.0]);
    run(&mut core, 2, &mut seen);
    press(&mut core, ActionKind::Interact);
    run(&mut core, 3, &mut seen);
    assert_eq!(core.clients[&1].talk.clone().unwrap().view.choices, ["All done!", "Bye."]);
}

#[test]
fn a_rules_entity_starts_quests_for_everyone_without_any_script() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().join("src")),
    });
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    for e in [
        json!({"kind": "spawn", "pos": [0, 0, 0]}),
        json!({"kind": "rules", "name": "quests", "pos": [0, 0, 0], "script": "kit/quests", "props": {"start": "herbs, nope"}}),
    ] {
        s.entity_place(&serde_json::from_value(e).unwrap()).unwrap();
    }
    s.quest_save("herbs", &quests::example()).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.path().join("game"), &world, files, "test").unwrap();
    core.rules = Some(Box::new(ScriptRules::new(Vec::new()).unwrap()));
    core.connect(1, VERSION, "ann", true).unwrap();
    let mut log = Vec::new();
    for _ in 0..10 {
        core.tick();
        log.append(&mut core.log);
    }
    assert_eq!(data(&core, "quest_herbs"), "active");
    assert_eq!(data(&core, "quest_herbs_gather"), true);
    assert!(
        log.iter()
            .any(|l| matches!(l, LogLine::Info(t) if t.contains("names the quest 'nope'"))),
        "{log:?}"
    );
    assert!(!log.iter().any(|l| matches!(l, LogLine::Error(_))), "{log:?}");
    // The text line shows the quest when the game has no screen.
    assert_eq!(
        core.clients[&1].hud.as_deref(),
        Some("Quest: Herbs for the healer: Find 3 herbs (0/3)\nNew quest: Herbs for the healer")
    );
}
