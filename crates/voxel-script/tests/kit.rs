//! The game kit's behaviours on a real game server core with a player.

use std::path::Path;

use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules, kit};
use voxel_sim::EntityId;

/// Script time allowed per tick here. These tests are about what the
/// scripts do; with the game's 50 ms (wall clock) a busy test machine
/// now and then stopped an innocent script as "an endless loop". The
/// limit itself is tested in scripts.rs.
const PATIENT: std::time::Duration = std::time::Duration::from_secs(20);

/// A flat level (ground top at y = 0) with a spawn at the origin and
/// `entities`, running `scripts` (kit scripts come from the engine).
fn server(dir: &Path, entities: &[Value], scripts: &[(&str, &str)]) -> ServerCore {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(src.clone()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    for e in entities {
        s.entity_place(&serde_json::from_value(e.clone()).unwrap())
            .unwrap_or_else(|err| panic!("{e}: {err:?}"));
    }
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    let list = scripts
        .iter()
        .map(|(n, s)| Script {
            name: n.to_string(),
            source: s.to_string(),
        })
        .collect();
    core.rules = Some(Box::new(ScriptRules::new(list).unwrap().with_tick_budget(PATIENT)));
    core.connect(1, VERSION, "ann", true).unwrap();
    core
}

fn run(core: &mut ServerCore, ticks: u32) -> Vec<String> {
    let mut info = Vec::new();
    for _ in 0..ticks {
        core.tick();
        for l in core.log.drain(..) {
            match l {
                // Only what scripts logged ("[script] text"), without the script name.
                LogLine::Info(s) => {
                    if let Some((_, text)) = s.strip_prefix('[').and_then(|s| s.split_once("] ")) {
                        info.push(text.to_string());
                    }
                }
                LogLine::Error(s) => panic!("script error: {s}\nlog so far: {info:#?}"),
            }
        }
    }
    info
}

fn player(core: &ServerCore) -> EntityId {
    core.clients[&1].entity
}

fn prop(core: &ServerCore, id: EntityId, key: &str) -> Value {
    core.sim.entities[&id].props.get(key).cloned().unwrap_or(Value::Null)
}

fn solid(core: &ServerCore, p: [f64; 3]) -> bool {
    core.session.voxel_get(&[p]).unwrap()[0].solid
}

/// A script that moves the first player to places at given times.
fn moves(steps: &[(f64, [f64; 3])]) -> String {
    let mut s = String::new();
    for (t, p) in steps {
        s.push_str(&format!(
            "game.after({t}, function() game.move(game.players()[1], {{x = {}, y = {}, z = {}}}) end)\n",
            p[0], p[1], p[2]
        ));
    }
    s
}

#[test]
fn every_behaviour_loads_and_runs_without_errors() {
    let dir = tempfile::tempdir().unwrap();
    let requires: String = kit::names()
        .iter()
        .map(|n| format!("assert(type(require(\"{n}\")) == \"table\", \"{n}\")\n"))
        .collect();
    let entities = [
        json!({"kind": "rules", "name": "health_rules", "pos": [0, 0, 0], "script": "kit/health", "props": {"max_hp": 80}}),
        json!({"kind": "rules", "name": "score_rules", "pos": [0, 0, 0], "script": "kit/score", "props": {"win_score": 50, "teams": "red,blue"}}),
        json!({"kind": "rules", "name": "round_rules", "pos": [0, 0, 0], "script": "kit/round", "props": {"countdown": 1, "length": 2, "intermission": 1}}),
        json!({"kind": "crate", "pos": [20, 0, 20], "script": "kit/health", "props": {"max_hp": 5}}),
        json!({"kind": "coin", "pos": [20, 0, 0], "script": "kit/pickup"}),
        json!({"kind": "trigger", "pos": [24, 0, 0], "size": [1, 1, 1], "script": "kit/pickup", "props": {"heal": 10, "value": 0}}),
        json!({"kind": "door", "pos": [30, 0, 0], "size": [2, 3, 0.5], "script": "kit/door"}),
        json!({"kind": "trigger", "pos": [34, 0, 0], "size": [2, 2, 2], "script": "kit/checkpoint"}),
        json!({"kind": "flag", "pos": [36, 0, 0], "script": "kit/checkpoint", "props": {"order": 2}}),
        json!({"kind": "trigger", "pos": [40, 0, 0], "size": [4, 1, 4], "script": "kit/killzone", "props": {"per_second": 5, "damage": 10}}),
        json!({"kind": "rules", "name": "void", "pos": [0, 0, 0], "script": "kit/killzone", "props": {"below": -30}}),
        json!({"kind": "platform", "pos": [44, 2, 0], "script": "kit/platform", "props": {"move": [0, 0, 5]}}),
        json!({"kind": "spawner", "pos": [0, 0, 30], "script": "kit/spawner", "props": {"every": 0.5, "max": 2}}),
        json!({"kind": "enemy", "pos": [10, 0, 30], "rig": "player", "script": "kit/enemy"}),
        json!({"kind": "trigger", "pos": [50, 0, 0], "script": "kit/race", "props": {"role": "start"}}),
        json!({"kind": "trigger", "pos": [54, 0, 0], "script": "kit/race", "props": {"role": "gate"}}),
        json!({"kind": "trigger", "pos": [58, 0, 0], "script": "kit/race", "props": {"role": "finish"}}),
    ];
    let mut core = server(dir.path(), &entities, &[("main", &requires)]);
    run(&mut core, 240);
    let p = player(&core);
    assert_eq!(prop(&core, p, "hp"), json!(80), "the rules entity set the players' health");
    assert_eq!(prop(&core, p, "team"), json!("red"));
    assert_eq!(
        core.sim.entities.values().filter(|e| e.kind == "enemy").count(),
        3,
        "one placed, two spawned"
    );
    // No project scripts at all: entities still get their kit behaviours.
    let dir2 = tempfile::tempdir().unwrap();
    let mut bare = server(
        dir2.path(),
        &[json!({"kind": "coin", "pos": [0.5, 0, 0], "script": "kit/pickup", "props": {"value": 3}})],
        &[],
    );
    run(&mut bare, 10);
    assert_eq!(prop(&bare, player(&bare), "score"), json!(3));
}

#[test]
fn pickups_raise_the_score_give_items_and_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "coin", "name": "gold", "pos": [5, 0, 0], "script": "kit/pickup", "props": {"value": 5}}),
        json!({"kind": "coin", "name": "again", "pos": [10, 0, 0], "script": "kit/pickup", "props": {"respawn": 1}}),
        json!({"kind": "trigger", "name": "key", "pos": [15, 0, 0], "size": [1, 2, 1], "script": "kit/pickup",
               "props": {"value": 0, "item": "key_red", "sound": "", "effect": ""}}),
    ];
    let main = format!(
        "local kit = require(\"kit/core\")\nkit.on(\"pickup\", function(p, id, info) game.log(\"got\", info.name, info.value, tostring(info.item)) end)\n{}",
        moves(&[
            (0.3, [5.0, 0.0, 0.3]),
            (0.6, [10.0, 0.0, 0.0]),
            (0.9, [15.0, 0.0, 0.0]),
            (1.2, [0.0, 0.0, 0.0])
        ])
    );
    let mut core = server(dir.path(), &entities, &[("main", &main)]);
    let info = run(&mut core, 8);
    assert!(info.is_empty(), "{info:?}");
    let p = player(&core);
    assert_eq!(prop(&core, p, "score"), Value::Null, "nothing taken from far away");
    let info = run(&mut core, 34);
    assert_eq!(prop(&core, p, "score"), json!(6));
    assert_eq!(prop(&core, p, "key_red"), json!(1));
    assert_eq!(info, ["got gold 5 nil", "got again 1 nil", "got key 0 key_red"]);
    assert!(!core.sim.entities.values().any(|e| e.kind == "coin"), "taken coins are gone");
    assert_eq!(core.clients[&1].ui.values["score"], json!(6));
    assert_eq!(core.clients[&1].hud.as_deref(), Some("Score: 6   Best: ann 6"));
    run(&mut core, 30);
    let back = core
        .sim
        .entities
        .values()
        .find(|e| e.kind == "coin")
        .expect("the coin with respawn came back");
    assert_eq!((back.name.as_str(), back.pos), ("again", [10.0, 0.0, 0.0]));
    assert!(back.id.0 >= voxel_sim::entity::RUNTIME_IDS);
}

#[test]
fn health_death_and_respawn_at_the_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "rules", "pos": [0, 0, 0], "script": "kit/health", "props": {"respawn_time": 0.5, "safe_time": 0.2}}),
        json!({"kind": "trigger", "name": "cp", "pos": [8, 0, 0], "size": [2, 2, 2], "script": "kit/checkpoint"}),
        json!({"kind": "trigger", "name": "lava", "pos": [20, 0, 0], "size": [4, 2, 4], "script": "kit/killzone"}),
    ];
    let main = format!(
        r#"
local kit = require("kit/core")
local health = require("kit/health")
kit.on("death", function(id, by) game.log("death", id == game.players()[1], game.entity(by).name) end)
kit.on("respawn", function(id) game.log("respawn", health.get(id)) end)
kit.on("checkpoint", function(p, id) game.log("checkpoint", game.entity(id).name) end)
game.after(0.2, function()
    local p = game.players()[1]
    game.log("hit", health.damage(p, 30), health.get(p))
    health.heal(p, 10)
    game.log("healed", health.get(p), health.max(p))
end)
{}"#,
        moves(&[(0.4, [8.0, 0.0, 0.0]), (0.7, [20.0, 0.0, 0.0])])
    );
    let mut core = server(dir.path(), &entities, &[("main", &main)]);
    let mut info = run(&mut core, 24);
    let p = player(&core);
    assert_eq!(prop(&core, p, "dead"), json!(true));
    assert_eq!(prop(&core, p, "hp"), json!(0));
    assert_eq!(core.clients[&1].ui.values["health"], json!(0));
    info.extend(run(&mut core, 20));
    assert_eq!(
        info,
        ["hit false 70", "healed 80 100", "checkpoint cp", "death true lava", "respawn 100"]
    );
    assert_eq!(prop(&core, p, "dead"), Value::Null);
    assert_eq!(prop(&core, p, "hp"), json!(100));
    let pos = core.sim.entities[&p].pos;
    assert!((pos[0] - 8.0).abs() < 0.01 && pos[1].abs() < 0.2, "back at the checkpoint: {pos:?}");
    assert_eq!(core.clients[&1].ui.values["health"], json!(100));
}

#[test]
fn spawners_stop_at_their_cap_and_refill() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "spawner", "name": "nest", "pos": [20, 0, 0], "script": "kit/spawner",
               "props": {"every": 0.2, "first": 0.1, "max": 3, "spawn_kind": "rat", "spawn_script": "", "give": {"colour": "grey"}}}),
        json!({"kind": "spawner", "name": "few", "pos": [-20, 0, 0], "script": "kit/spawner",
               "props": {"every": 0.2, "first": 0.1, "max": 10, "total": 2, "spawn_kind": "bat", "spawn_script": "", "follow": true}}),
    ];
    let main = r#"
local spawner = require("kit/spawner")
game.after(3, function()
    game.remove(game.entities("rat")[1])
    game.log("alive", spawner.alive("nest"))
end)
"#;
    let mut core = server(dir.path(), &entities, &[("main", main)]);
    let count = |core: &ServerCore, kind: &str| core.sim.entities.values().filter(|e| e.kind == kind).count();
    run(&mut core, 88);
    assert_eq!(count(&core, "rat"), 3, "capped at max");
    assert_eq!(count(&core, "bat"), 2, "capped at total");
    let rat = core.sim.entities.values().find(|e| e.kind == "rat").unwrap();
    assert_eq!(rat.props.get("colour"), Some(&json!("grey")));
    assert_eq!(rat.rig.as_deref(), Some("player"));
    assert!(
        (rat.pos[0] - 20.0).abs() <= 3.0 && rat.pos[1].abs() < 0.1,
        "near the spawner, on the ground: {:?}",
        rat.pos
    );
    let bat = core.sim.entities.values().find(|e| e.kind == "bat").unwrap();
    assert!(bat.walk.is_some(), "follow = true sends them after the player");
    let info = run(&mut core, 4);
    assert_eq!(info, ["alive 2"]);
    run(&mut core, 30);
    assert_eq!(count(&core, "rat"), 3, "refilled");
    assert_eq!(count(&core, "bat"), 2);
}

#[test]
fn doors_open_for_keys_and_triggers_and_close_again() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "door", "name": "red_door", "pos": [10, 0, 0], "size": [0.5, 3, 2], "script": "kit/door",
               "props": {"key": "key_red", "use_key": true, "material": "brick_red", "radius": 2}}),
        json!({"kind": "key", "pos": [5, 0, 0], "script": "kit/pickup", "props": {"item": "key_red", "value": 0}}),
        json!({"kind": "trigger", "name": "plate", "pos": [0, 0, 20], "size": [2, 1, 2]}),
        json!({"kind": "door", "name": "gate", "pos": [0, 0, 25], "size": [3, 3, 0.5], "script": "kit/door",
               "props": {"open_on": "plate", "close_after": 1}}),
    ];
    let main = format!(
        "local kit = require(\"kit/core\")\nkit.on(\"door_open\", function(id) game.log(\"open\", game.entity(id).name) end)\nkit.on(\"door_close\", function(id) game.log(\"close\", game.entity(id).name) end)\n{}",
        moves(&[
            (0.5, [8.5, 0.0, 0.0]),
            (1.5, [5.0, 0.0, 0.0]),
            (2.0, [8.5, 0.0, 0.0]),
            (3.0, [0.0, 0.0, 20.0])
        ])
    );
    let mut core = server(dir.path(), &entities, &[("main", &main)]);
    let red = [10.0, 1.0, 0.0];
    let gate = [0.0, 1.0, 25.0];
    run(&mut core, 40);
    assert!(solid(&core, red) && solid(&core, gate), "doors start as blocks");
    assert_eq!(core.session.voxel_get(&[red]).unwrap()[0].material_name, "brick_red");
    let p = player(&core);
    assert!(
        core.clients[&1].hud.as_deref().unwrap_or("").contains("locked"),
        "{:?}",
        core.clients[&1].hud
    );
    let mut info = run(&mut core, 40);
    assert!(!solid(&core, red), "the key opened it");
    assert_eq!(prop(&core, p, "key_red"), Value::Null, "the key was used up");
    assert!(solid(&core, gate));
    info.extend(run(&mut core, 20));
    assert!(!solid(&core, gate), "the plate opened it");
    info.extend(run(&mut core, 45));
    assert!(solid(&core, gate), "it shut again after a second");
    assert!(!solid(&core, red));
    assert_eq!(info, ["open red_door", "open gate", "close gate"]);
}

#[test]
fn enemies_chase_and_hurt_players_and_can_be_stomped() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "enemy", "name": "grunt", "pos": [7, 0, 0], "rig": "player", "script": "kit/enemy",
                           "props": {"damage": 5, "hit_every": 0.5, "run": true, "points": 4}}),
    ];
    let main = r#"
local kit = require("kit/core")
kit.on("enemy_hit", function(e, p, damage) game.log("hit", damage) end)
kit.on("enemy_down", function(e, p) game.log("down", p == game.players()[1]) end)
"#;
    let mut core = server(dir.path(), &entities, &[("main", main)]);
    let info = run(&mut core, 150);
    let p = player(&core);
    let hits = info.iter().filter(|l| *l == "hit 5").count();
    assert!(hits >= 2, "{info:?}");
    assert_eq!(prop(&core, p, "hp"), json!(100 - 5 * hits as i64));
    let grunt = core.sim.entities.values().find(|e| e.name == "grunt").unwrap();
    let d = (grunt.pos() - core.sim.entities[&p].pos()).length();
    assert!(d < 1.5, "it came to the player: {d}");
    // Drop the player onto its head.
    let at = grunt.pos;
    let drop = format!(
        "game.move(game.players()[1], {{x = {}, y = {}, z = {}}})",
        at[0],
        at[1] + 2.1,
        at[2]
    );
    core.rules = Some(Box::new(
        ScriptRules::new(vec![
            Script {
                name: "drop".into(),
                source: drop,
            },
            Script {
                name: "main".into(),
                source: main.into(),
            },
        ])
        .unwrap()
        .with_tick_budget(PATIENT),
    ));
    let info = run(&mut core, 30);
    assert!(info.contains(&"down true".to_string()), "{info:?}");
    assert!(!core.sim.entities.values().any(|e| e.kind == "enemy"));
    assert_eq!(prop(&core, p, "score"), json!(4));
}

#[test]
fn platforms_are_solid_and_carry_players() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "platform", "name": "lift", "pos": [4, 1, 0], "size": [2, 0.5, 2], "script": "kit/platform",
                           "props": {"move": [0, 3, 6], "speed": 3, "wait": 0.5}}),
    ];
    let main = "local kit = require(\"kit/core\")\nkit.on(\"platform_stop\", function(id, n) game.log(\"stop\", n) end)\n\
                game.move(game.players()[1], {x = 4, y = 1.6, z = 0})";
    let mut core = server(dir.path(), &entities, &[("main", main)]);
    run(&mut core, 12);
    let p = player(&core);
    let pos = core.sim.entities[&p].pos;
    assert!((pos[1] - 1.5).abs() < 0.07, "standing on top of the platform: {pos:?}");
    let info = run(&mut core, 75);
    let lift = core.sim.entities.values().find(|e| e.name == "lift").unwrap().pos;
    assert_eq!(lift, [4.0, 4.0, 6.0]);
    let pos = core.sim.entities[&p].pos;
    assert!((pos[1] - 4.5).abs() < 0.07 && (pos[2] - 6.0).abs() < 0.3, "rode along: {pos:?}");
    assert_eq!(info, ["stop 2"]);
    let info = run(&mut core, 85);
    assert_eq!(info, ["stop 1"]);
    let pos = core.sim.entities[&p].pos;
    assert!((pos[1] - 1.5).abs() < 0.07 && pos[2].abs() < 0.3, "and back: {pos:?}");
}

#[test]
fn races_time_players_and_rounds_go_round() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "trigger", "pos": [10, 0, 0], "script": "kit/race", "props": {"role": "start"}}),
        json!({"kind": "trigger", "pos": [20, 0, 0], "script": "kit/race", "props": {"role": "gate", "order": 1}}),
        json!({"kind": "trigger", "pos": [30, 0, 0], "script": "kit/race", "props": {"role": "finish"}}),
        json!({"kind": "rules", "pos": [0, 0, 0], "script": "kit/round",
               "props": {"countdown": 0.4, "length": 1, "intermission": 0.4, "to_start": false}}),
    ];
    let main = format!(
        r#"
local kit = require("kit/core")
local race = require("kit/race")
kit.on("race_finish", function(p, name, time, best) game.log("finish", name, kit.time_text(time), best, #race.results(name)) end)
kit.on("round_state", function(state) game.log("state", state) end)
{}"#,
        moves(&[
            (0.5, [10.0, 0.0, 0.0]),
            (1.0, [30.0, 0.0, 0.0]),
            (1.5, [20.0, 0.0, 0.0]),
            (2.0, [30.0, 0.0, 0.0])
        ])
    );
    let mut core = server(dir.path(), &entities, &[("main", &main)]);
    let info = run(&mut core, 50);
    let p = player(&core);
    assert_eq!(
        prop(&core, p, "best_race"),
        Value::Null,
        "the finish does not count before the gate"
    );
    assert!(core.clients[&1].ui.values.contains_key("time"));
    let more = run(&mut core, 40);
    assert!(more.contains(&"finish race 0:01.5 true 1".to_string()), "{more:?}");
    let best = prop(&core, p, "best_race").as_f64().unwrap();
    assert!((best - 1.5).abs() < 0.05, "{best}");
    assert_eq!(core.clients[&1].ui.values["best"], json!("0:01.5"));
    let states: Vec<&str> = info.iter().chain(&more).filter_map(|l| l.strip_prefix("state ")).collect();
    assert_eq!(
        &states[..6],
        ["waiting", "countdown", "playing", "ended", "countdown", "playing"],
        "{states:?}"
    );
}

#[test]
fn a_project_file_replaces_a_built_in_behaviour() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(
        dir.path(),
        &[json!({"kind": "coin", "pos": [8, 0, 0], "script": "kit/pickup"})],
        &[],
    );
    let root = dir.path().join("proj");
    std::fs::create_dir_all(root.join("scripts/kit")).unwrap();
    std::fs::write(
        root.join("scripts/kit/pickup.luau"),
        "local P = {}\nfunction P.init(self) game.log(\"my own pickup\", self.kind) end\nreturn P",
    )
    .unwrap();
    let sig = voxel_script::dir_signature(&root);
    let scripts = voxel_script::load_dir(&root).unwrap();
    assert_eq!(scripts.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["kit/pickup"]);
    core.rules = Some(Box::new(ScriptRules::new(scripts).unwrap().with_tick_budget(PATIENT)));
    let info = run(&mut core, 5);
    assert_eq!(info, ["my own pickup coin"]);
    let p = player(&core);
    let e = core.sim.entities.get_mut(&p).unwrap();
    e.pos = [8.0, 0.0, 0.0];
    e.character.as_mut().unwrap().pos = [8.0, 0.0, 0.0];
    run(&mut core, 5);
    assert_eq!(prop(&core, p, "score"), Value::Null, "the built-in one does not run");
    std::fs::write(root.join("scripts/kit/pickup.luau"), "return {} -- changed").unwrap();
    assert_ne!(
        voxel_script::dir_signature(&root),
        sig,
        "edits to scripts/kit are noticed for reloading"
    );
    // A kit name that does not exist is an error that lists the kit.
    let mut core = server(
        dir.path().join("b").as_path(),
        &[json!({"kind": "coin", "pos": [5, 0, 0], "script": "kit/jetpack"})],
        &[],
    );
    core.tick();
    let errors: Vec<String> = core
        .log
        .drain(..)
        .filter_map(|l| match l {
            LogLine::Error(e) => Some(e),
            _ => None,
        })
        .collect();
    assert!(
        errors
            .iter()
            .any(|e| e.contains("no kit script 'kit/jetpack'") && e.contains("kit/pickup")),
        "{errors:?}"
    );
}
