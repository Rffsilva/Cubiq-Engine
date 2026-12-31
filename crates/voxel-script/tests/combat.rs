//! Actions, hits, damage, projectiles and the combat kit behaviours on a
//! real game server core with a player.

use std::path::Path;

use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::{ClientMsg, ServerMsg};
use voxel_script::{Script, ScriptRules};
use voxel_sim::{ActionKind, EntityId};

/// Script time allowed per tick here. These tests are about what the
/// scripts do; with the game's 50 ms (wall clock) a busy test machine
/// now and then stopped an innocent script as "an endless loop". The
/// limit itself is tested in scripts.rs.
const PATIENT: std::time::Duration = std::time::Duration::from_secs(20);

/// A flat level (ground top at y = 0) with a spawn at the origin facing
/// +x, `ops` built into it and `entities`, running `scripts`.
fn server(dir: &Path, ops: &[Value], entities: &[Value], scripts: &[(&str, &str)]) -> ServerCore {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(src.clone()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    if !ops.is_empty() {
        let ops: Vec<voxel_api::EditOp> = ops.iter().map(|o| serde_json::from_value(o.clone()).unwrap()).collect();
        s.edit("test", &ops, None).unwrap();
    }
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

/// Run ticks; returns what scripts logged. Script errors fail the test.
fn run(core: &mut ServerCore, ticks: u32) -> Vec<String> {
    let mut info = Vec::new();
    for _ in 0..ticks {
        core.tick();
        for l in core.log.drain(..) {
            match l {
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

fn named(core: &ServerCore, name: &str) -> Option<EntityId> {
    core.sim.entities.values().find(|e| e.name == name).map(|e| e.id)
}

fn solid(core: &ServerCore, p: [f64; 3]) -> bool {
    core.session.voxel_get(&[p]).unwrap()[0].solid
}

fn press(core: &mut ServerCore, which: ActionKind, aim: [f32; 3]) {
    core.handle(1, ClientMsg::Act { which, aim, from: None });
}

#[test]
fn actions_reach_scripts_rate_limited_and_melee_kills_an_enemy() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "rules", "name": "sword", "pos": [0, 0, 0], "script": "kit/weapon",
               "props": {"damage": 20, "range": 2.4, "cooldown": 0.3}}),
        // It does not hit back, so the log below stays simple.
        json!({"kind": "enemy", "name": "grunt", "pos": [1.6, 0, 0], "rig": "player", "script": "kit/enemy",
               "props": {"max_hp": 30, "points": 3, "damage": 0}}),
        json!({"kind": "lever", "name": "lever", "pos": [0, 0, 1.5], "size": [0.4, 1, 0.4], "script": "lever"}),
    ];
    let main = r#"
local kit = require("kit/core")
game.on("action", function(player, which, aim, eye)
    game.log("action", which, string.format("%.1f %.1f %.1f", aim.x, aim.y, aim.z), string.format("%.2f", eye.y))
end)
game.on("damage", function(target, amount, source)
    game.log("damage", game.entity(target).name, amount, source == game.players()[1])
end)
kit.on("weapon_hit", function(by, target, damage) game.log("weapon_hit", damage) end)
kit.on("enemy_down", function(e, p) game.log("down", p == game.players()[1]) end)
"#;
    let lever = r#"
local Lever = {}
function Lever.interact(self, player) game.log("pulled by", game.entity(player).name) end
function Lever.damaged(self, amount, source) game.log("lever hit", amount) end
return Lever
"#;
    let mut core = server(dir.path(), &[], &entities, &[("main", main), ("lever", lever)]);
    let mut info = run(&mut core, 5);
    let p = player(&core);
    assert_eq!(prop(&core, p, "weapon"), json!("sword"), "the rules entity gave it to the player");
    assert_eq!(core.clients[&1].ui.values["weapon"], json!("sword"));
    // Five presses in one tick: one gets through. The swing hits the
    // enemy in front (20 of its 30 health) and the lever beside it.
    for _ in 0..5 {
        press(&mut core, ActionKind::Primary, [1.0, 0.0, 0.0]);
    }
    info.extend(run(&mut core, 2));
    assert_eq!(
        info,
        ["action primary 1.0 0.0 0.0 1.62", "weapon_hit 20", "damage grunt 20 true"],
        "one press of five got through"
    );
    let grunt = named(&core, "grunt").unwrap();
    assert_eq!(prop(&core, grunt, "hp"), json!(10));
    // Too soon for the weapon (cooldown 0.3 s): the press arrives, no swing.
    let info = run(&mut core, 2);
    assert!(info.is_empty(), "{info:?}");
    press(&mut core, ActionKind::Primary, [1.0, 0.0, 0.0]);
    let info = run(&mut core, 2);
    assert_eq!(info, ["action primary 1.0 0.0 0.0 1.62"]);
    // No aim given: where the character looks (yaw 0 = +x). It dies.
    run(&mut core, 8);
    press(&mut core, ActionKind::Primary, [0.0; 3]);
    let info = run(&mut core, 2);
    assert_eq!(
        info,
        [
            "action primary 1.0 0.0 0.0 1.62",
            "weapon_hit 20",
            "damage grunt 20 true",
            "down true"
        ]
    );
    assert!(named(&core, "grunt").is_none(), "the enemy is gone");
    assert_eq!(prop(&core, p, "score"), json!(3));
    // The other buttons are their own events; interact reaches the
    // nearest entity whose behaviour has an interact method.
    press(&mut core, ActionKind::Secondary, [0.0, 1.0, 0.0]);
    press(&mut core, ActionKind::Interact, [0.0, 0.0, 1.0]);
    let info = run(&mut core, 2);
    assert_eq!(
        info,
        [
            "action secondary 0.0 1.0 0.0 1.62",
            "pulled by ann",
            "action interact 0.0 0.0 1.0 1.62"
        ]
    );
    // A swing at the lever: its own damaged method hears it; it has no
    // health, so nothing else happens.
    run(&mut core, 10);
    press(&mut core, ActionKind::Primary, [0.0, -0.5, 1.0]);
    let info = run(&mut core, 2);
    assert!(info.contains(&"lever hit 20".to_string()), "{info:?}");
    assert!(named(&core, "lever").is_some());
}

#[test]
fn hit_scan_and_hit_sphere_see_walls_and_entities() {
    let dir = tempfile::tempdir().unwrap();
    // A wall across x = 6 m.
    let ops = [json!({"op": "fill", "shape": {"kind": "box", "min": [6, 0, -3], "max": [6.5, 3, 3]}, "material": "rock"})];
    let entities = [
        json!({"kind": "crate", "name": "near", "pos": [3, 0, 0], "size": [1, 1, 1]}),
        json!({"kind": "crate", "name": "hidden", "pos": [8, 0, 0], "size": [1, 1, 1]}),
        json!({"kind": "trigger", "name": "zone", "pos": [2, 0, 0], "size": [1, 2, 1]}),
    ];
    let main = r#"
game.after(0.1, function()
    local me = game.players()[1]
    local eye = {x = 0, y = 0.5, z = 0}
    local name = function(id) return id and game.entity(id).name or "nothing" end
    local h = game.hit_scan(eye, {x = 1, y = 0, z = 0}, 50, me)
    game.log("scan", name(h.id), string.format("%.2f", h.distance), h.normal.x)
    h = game.hit_scan(eye, {x = 1, y = 0, z = 0}, 50, {me, game.find("near")})
    game.log("past", name(h.id), string.format("%.2f", h.distance), h.material)
    game.log("short", game.hit_scan(eye, {x = 1, y = 0, z = 0}, 2, me) == nil)
    h = game.hit_scan({x = 0, y = 1.6, z = 0}, {x = 0, y = -1, z = 0}, 5)
    game.log("down", name(h.id), "player in the way")
    h = game.hit_scan({x = 0, y = 1.6, z = 0}, {x = 0, y = -1, z = 0}, 5, {me})
    game.log("ground", h.id == nil, string.format("%.2f", h.distance), h.normal.y)
    local names = {}
    for _, id in game.hit_sphere({x = 5.5, y = 0.5, z = 0}, 3, me) do table.insert(names, name(id)) end
    game.log("sphere", table.concat(names, ","))
    names = {}
    for _, id in game.hit_sphere({x = 5.5, y = 0.5, z = 0}, 3, me, true) do table.insert(names, name(id)) end
    game.log("through", table.concat(names, ","))
    game.log(pcall(game.hit_scan, eye, {x = 0, y = 0, z = 0}))
    game.log(pcall(game.shoot, {from = eye, dir = {x = 1, y = 0, z = 0}, sped = 3}))
    game.log(pcall(game.shoot, {from = eye, dir = {x = 1, y = 0, z = 0}, explode = 9}))
end)
"#;
    let mut core = server(dir.path(), &ops, &entities, &[("main", main)]);
    let info = run(&mut core, 6);
    assert_eq!(
        info[..7],
        [
            "scan near 2.50 -1",
            "past nothing 6.00 rock",
            "short true",
            "down ann player in the way",
            "ground true 1.60 1",
            "sphere near",
            "through near,hidden",
        ],
        "{info:#?}"
    );
    assert!(info[7].contains("game.hit_scan: dir must not be zero"), "{}", info[7]);
    assert!(info[8].contains("unknown field 'sped'; fields are from, dir, speed"), "{}", info[8]);
    assert!(info[9].contains("game.shoot: explode must be 0 to 4"), "{}", info[9]);
}

#[test]
fn projectiles_hit_walls_and_targets_and_are_cheap_to_send() {
    let dir = tempfile::tempdir().unwrap();
    let ops = [json!({"op": "fill", "shape": {"kind": "box", "min": [10, 0, -3], "max": [10.5, 3, 3]}, "material": "rock"})];
    let entities = [
        json!({"kind": "crate", "name": "crate", "pos": [0, 0, 8], "size": [1, 2, 1], "script": "kit/health", "props": {"max_hp": 5}}),
        json!({"kind": "prop", "name": "statue", "pos": [0, 0, -8], "size": [1, 2, 1]}),
    ];
    let main = r#"
local kit = require("kit/core")
local name = function(id) return id and game.entity(id) and game.entity(id).name or "nothing" end
game.on("projectile_hit", function(hit)
    game.log("hit", name(hit.target), string.format("%.1f %.1f %.1f", hit.pos.x, hit.pos.y, hit.pos.z), name(hit.owner), hit.damage)
end)
kit.on("death", function(id, by) game.log("death", name(id), name(by)) end)
local function shoot(dir, more)
    local shot = {from = {x = 0, y = 1.5, z = 0}, dir = dir, speed = 20, owner = game.players()[1], damage = 8, effect = "sparks", sound = "impact"}
    for k, v in more or {} do shot[k] = v end
    return game.shoot(shot)
end
game.after(0.1, function()
    local id = shoot({x = 1, y = 0, z = 0})
    local e = game.entity(id)
    game.log("shot", e.kind, #game.entities("projectile"))
end)
game.after(1.5, function() shoot({x = 0, y = 0, z = 1}, {name = "arrow"}) end)
game.after(2.5, function() shoot({x = 0, y = 0, z = -1}) end)
game.after(3.5, function() shoot({x = 0, y = 1, z = 0}, {life = 0.3}) end)
"#;
    let mut core = server(dir.path(), &ops, &entities, &[("main", main)]);
    core.take_outgoing();
    let mut info = Vec::new();
    let mut seen = Vec::new();
    let (mut moves, mut gone, mut effects, mut sounds) = (0, 0, 0, 0);
    for _ in 0..150 {
        info.extend(run(&mut core, 1));
        for o in core.take_outgoing() {
            if let ServerMsg::State(s) = o.msg {
                for e in s.entities.iter().filter(|e| e.kind == "projectile") {
                    seen.push(e.clone());
                }
                let ids: Vec<f64> = seen.iter().map(|e| e.id as f64).collect();
                moves += s.moves.iter().filter(|m| ids.contains(&m[0])).count();
                gone += s.gone.iter().filter(|g| ids.contains(&(**g as f64))).count();
                effects += s.effects.iter().filter(|e| e.name == "sparks").count();
                sounds += s.sounds.iter().filter(|e| e.name == "impact").count();
            }
        }
    }
    assert_eq!(
        info,
        [
            "shot projectile 1",
            // The wall, half a second later (10 m at 20 m/s).
            "hit nothing 10.0 1.5 0.0 ann 8",
            // The crate: the projectile's damage went through game.damage
            // to kit/health and killed it.
            "hit crate 0.0 1.5 7.4 ann 8",
            "death crate ann",
            // The statue has no health: it is hit and stands.
            "hit statue 0.0 1.5 -7.4 ann 8",
        ],
        "the fourth ran out of time without a word"
    );
    assert!(named(&core, "crate").is_none() && named(&core, "statue").is_some());
    assert_eq!(core.sim.projectile_count(), 0);
    // To the client: each projectile once, as its launch (where, how fast,
    // when); never a move; one number when it is gone.
    assert_eq!(seen.len(), 4, "{seen:?}");
    let first = &seen[0];
    let f = first.flight.clone().unwrap();
    assert_eq!((first.pos, f.v, f.g), ([0.0, 1.5, 0.0], [20.0, 0.0, 0.0], 0.0));
    let (at, yaw, _) = f.at(first.pos, (f.t + 6) as f64 * voxel_sim::DT);
    assert!((at[0] - 4.0).abs() < 1e-9 && yaw == 0.0, "clients work out where it is: {at:?}");
    assert_eq!(seen[1].name, "arrow");
    assert_eq!((moves, gone), (0, 4));
    assert_eq!((effects, sounds), (3, 3), "the three that hit something showed and sounded");
    let one = serde_json::to_string(first).unwrap();
    assert!(one.len() < 140, "a projectile is {} bytes on the wire: {one}", one.len());
}

#[test]
fn explosives_carve_the_world_and_loose_pieces_fall() {
    let dir = tempfile::tempdir().unwrap();
    // A post at x = 6 holding a slab, and a player-sized dummy beside it.
    let ops = [
        json!({"op": "fill", "shape": {"kind": "box", "min": [6, 0, -0.25], "max": [6.5, 2, 0.25]}, "material": "rock"}),
        json!({"op": "fill", "shape": {"kind": "box", "min": [5.5, 2, -0.75], "max": [7, 2.5, 0.75]}, "material": "brick_red"}),
    ];
    let entities = [
        json!({"kind": "dummy", "name": "dummy", "pos": [5.2, 0, 0.9], "rig": "player", "script": "kit/health", "props": {"max_hp": 50, "keep": true}}),
        json!({"kind": "dummy", "name": "far", "pos": [6, 0, 6], "rig": "player", "script": "kit/health", "props": {"max_hp": 50}}),
    ];
    let main = r#"
game.on("break", function(id, voxels) game.log("broke off", voxels > 1000) end)
game.on("projectile_hit", function(hit)
    game.log("boom", hit.explode, hit.target == nil, game.voxel({x = 6.1, y = 1, z = 0}) == nil)
end)
game.after(0.1, function()
    game.shoot({from = {x = 0, y = 1, z = 0}, dir = {x = 1, y = 0, z = 0}, speed = 30, damage = 20, explode = 1.2, owner = game.players()[1]})
end)
"#;
    let mut core = server(dir.path(), &ops, &entities, &[("main", main)]);
    assert!(solid(&core, [6.1, 1.0, 0.0]) && solid(&core, [6.1, 2.2, 0.0]));
    let seq = core.session.journal_seq().unwrap();
    core.take_outgoing();
    let info = run(&mut core, 30);
    // The handler already sees the hole; the slab lost its post and fell.
    assert_eq!(info, ["boom 1.2 true true", "broke off true"]);
    assert!(!solid(&core, [6.1, 1.0, 0.0]), "the post has a hole");
    assert!(!solid(&core, [6.1, 2.2, 0.0]), "the slab is no longer part of the world");
    assert!(solid(&core, [6.1, -0.5, 0.0]), "the ground below the blast is still there");
    let debris: Vec<_> = core.sim.entities.values().filter(|e| e.kind == "debris").collect();
    // The slab, and the chunks blown out of the post.
    let slab = |e: &&&voxel_sim::Entity| e.size.is_some_and(|s| s[0] > 1.2);
    assert_eq!(debris.iter().filter(slab).count(), 1);
    assert!((2..=11).contains(&debris.len()), "{}", debris.len());
    assert!(core.session.journal_seq().unwrap() > seq, "the hole is an edit every client gets");
    // The blast hurt what was in it (through game.damage), not what was far.
    assert_eq!(prop(&core, named(&core, "dummy").unwrap(), "hp"), json!(30));
    assert_eq!(prop(&core, named(&core, "far").unwrap(), "hp"), json!(50));
    let out = core.take_outgoing();
    let debris_shown = out.iter().any(|o| match &o.msg {
        ServerMsg::State(s) => s
            .effects
            .iter()
            .any(|e| e.name == "debris" && e.material.as_deref() == Some("rock")),
        _ => false,
    });
    assert!(debris_shown, "the explosion threw rock debris");
    assert!(out.iter().any(|o| matches!(&o.msg, ServerMsg::Entries { .. })));
}

#[test]
fn npc_patrols_chases_attacks_and_returns_home() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [json!({
        "kind": "guard", "name": "guard", "pos": [12, 0, 0], "rig": "player", "script": "kit/npc",
        "props": {"patrol": [[12, 0, 0], [12, 0, 6]], "wait": 0.5, "sight": 8, "forget": 1, "damage": 5, "cooldown": 0.5, "run": true},
    })];
    let main = r#"
local kit = require("kit/core")
kit.on("npc_state", function(id, state, before) game.log(state) end)
kit.on("npc_attack", function(id, player) game.log("strike") end)
"#;
    let mut core = server(dir.path(), &[], &entities, &[("main", main)]);
    let p = player(&core);
    let guard = named(&core, "guard").unwrap();
    // The player is 12 m away, out of its sight: it walks its round.
    let mut info = run(&mut core, 150);
    assert_eq!(info, ["patrol"]);
    assert_eq!(prop(&core, guard, "state"), json!("patrol"));
    let mut far = 0.0f64;
    for _ in 0..120 {
        info.extend(run(&mut core, 1));
        far = far.max(core.sim.entities[&guard].pos[2]);
    }
    assert!(far > 5.5, "it walked to its second point: {far}");
    assert_eq!(info, ["patrol"], "still on patrol");
    assert_eq!(prop(&core, p, "hp"), json!(100), "untouched so far");
    // The player steps into sight: it comes running and strikes.
    let at = core.sim.entities[&guard].pos;
    let me = core.sim.entities.get_mut(&p).unwrap();
    me.pos = [at[0] + 7.0, 0.0, at[2]];
    me.character.as_mut().unwrap().pos = me.pos;
    let info = run(&mut core, 90);
    assert_eq!(info[..3], ["chase", "attack", "strike"], "{info:?}");
    assert_eq!(prop(&core, guard, "state"), json!("attack"));
    let d = (core.sim.entities[&guard].pos() - core.sim.entities[&p].pos()).length();
    assert!(d < 1.8, "it came to the player: {d}");
    let hp = prop(&core, p, "hp").as_f64().unwrap();
    assert!((60.0..100.0).contains(&hp), "its strikes hurt: {hp}");
    // The player leaves: after a moment it gives up, walks home and goes
    // back on patrol.
    let me = core.sim.entities.get_mut(&p).unwrap();
    me.pos = [80.0, 0.0, 0.0];
    me.character.as_mut().unwrap().pos = me.pos;
    let away = (core.sim.entities[&guard].pos() - glam::DVec3::new(12.0, 0.0, 0.0)).length();
    let mut info = Vec::new();
    for _ in 0..400 {
        info.extend(run(&mut core, 1));
        if info.contains(&"patrol".to_string()) {
            break;
        }
    }
    assert_eq!(info, ["chase", "return", "patrol"]);
    assert!(away > 4.0, "the chase had taken it away from home: {away}");
    let home = (core.sim.entities[&guard].pos() - glam::DVec3::new(12.0, 0.0, 0.0)).length();
    assert!(home < 1.3, "back at home: {home}");
    assert_eq!(prop(&core, p, "hp").as_f64(), Some(hp), "no more strikes after the player left");
}

/// Attacks are seen coming (dev team issue #254): kit/npc and kit/enemy
/// stop, play their attack clip and say so, and the blow lands after the
/// wind-up, only if the player is still within reach.
#[test]
fn kit_attacks_wind_up_and_can_be_dodged() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "guard", "name": "guard", "pos": [1.5, 0, 0], "rig": "player", "script": "kit/npc",
               "props": {"damage": 5, "cooldown": 2, "windup": 0.5}}),
        json!({"kind": "grunt", "name": "grunt", "pos": [-1.2, 0, 0], "rig": "player", "script": "kit/enemy",
               "props": {"damage": 7, "hit_every": 3, "windup": 0.6, "stomp": false}}),
    ];
    let main = r#"
local kit = require("kit/core")
local t0 = {}
kit.on("npc_windup", function(id) t0[id] = game.time() game.log("npc winds up") end)
kit.on("npc_attack", function(id) game.log(string.format("npc lands %.1f", game.time() - t0[id])) end)
kit.on("enemy_windup", function(id) t0[id] = game.time() game.log("enemy winds up") end)
kit.on("enemy_hit", function(id) game.log(string.format("enemy lands %.1f", game.time() - t0[id])) end)
"#;
    let mut core = server(dir.path(), &[], &entities, &[("main", main)]);
    let p = player(&core);
    let info = run(&mut core, 45);
    assert!(
        info.contains(&"npc winds up".to_string()) && info.contains(&"enemy winds up".to_string()),
        "{info:?}"
    );
    assert!(info.contains(&"npc lands 0.5".to_string()), "{info:?}");
    assert!(info.contains(&"enemy lands 0.6".to_string()), "{info:?}");
    assert_eq!(prop(&core, p, "hp"), json!(88), "both blows landed once");
    // The next wind-up: the player steps away before the blow.
    let mut info = Vec::new();
    for _ in 0..120 {
        let more = run(&mut core, 1);
        let stepped = more.iter().any(|l| l.ends_with("winds up"));
        info.extend(more);
        if stepped {
            let me = core.sim.entities.get_mut(&p).unwrap();
            me.pos = [0.0, 0.0, 30.0];
            me.character.as_mut().unwrap().pos = me.pos;
            break;
        }
    }
    info.extend(run(&mut core, 30));
    assert!(info.iter().any(|l| l.ends_with("winds up")), "{info:?}");
    assert!(!info.iter().any(|l| l.contains("lands")), "a dodged blow misses: {info:?}");
    assert_eq!(prop(&core, p, "hp"), json!(88));
}

#[test]
fn npc_flees_when_badly_hurt_and_ranged_ones_shoot() {
    let dir = tempfile::tempdir().unwrap();
    let entities = [
        json!({"kind": "rules", "name": "bow", "pos": [0, 0, 0], "script": "kit/weapon",
               "props": {"mode": "ranged", "damage": 30, "speed": 60, "cooldown": 0.2}}),
        json!({"kind": "guard", "name": "coward", "pos": [6, 0, 0], "rig": "player", "script": "kit/npc",
               "props": {"attack": "none", "sight": 10, "max_hp": 100, "flee_below": 0.5, "flee_time": 2, "heal": 0}}),
        json!({"kind": "guard", "name": "archer", "pos": [0, 0, 40], "rig": "player", "script": "kit/npc",
               "props": {"attack": "ranged", "range": 10, "sight": 12, "damage": 7, "cooldown": 0.5, "speed": 30, "flee_below": 0}}),
    ];
    let main = r#"
local kit = require("kit/core")
kit.on("npc_state", function(id, state) game.log(game.entity(id).name, state) end)
game.on("projectile_hit", function(hit)
    if hit.target then game.log("shot", game.entity(hit.owner).name, game.entity(hit.target).name) end
end)
"#;
    let mut core = server(dir.path(), &[], &entities, &[("main", main)]);
    let p = player(&core);
    let coward = named(&core, "coward").unwrap();
    // It sees the player and follows; two arrows (60 of its 100 health)
    // and it runs away.
    let mut info = run(&mut core, 20);
    assert!(info.contains(&"coward chase".to_string()), "{info:?}");
    for _ in 0..2 {
        let to = core.sim.entities[&coward].pos() - core.sim.entities[&p].pos();
        let aim = glam::DVec3::new(to.x, 0.0, to.z).normalize().as_vec3();
        press(&mut core, ActionKind::Primary, [aim.x, -0.1, aim.z]);
        info.extend(run(&mut core, 10));
    }
    assert_eq!(prop(&core, coward, "hp"), json!(40), "{info:?}");
    assert!(info.contains(&"shot ann coward".to_string()), "{info:?}");
    assert_eq!(prop(&core, coward, "state"), json!("flee"), "{info:?}");
    let before = (core.sim.entities[&coward].pos() - core.sim.entities[&p].pos()).length();
    info.extend(run(&mut core, 45));
    let after = (core.sim.entities[&coward].pos() - core.sim.entities[&p].pos()).length();
    assert!(after > before + 4.0, "it ran: {before} -> {after}");
    // The archer: the player comes into its sight, it stops at a
    // distance and its arrows hurt.
    let me = core.sim.entities.get_mut(&p).unwrap();
    me.pos = [0.0, 0.0, 31.0];
    me.character.as_mut().unwrap().pos = me.pos;
    let info = run(&mut core, 90);
    assert!(info.contains(&"archer attack".to_string()), "{info:?}");
    assert!(info.contains(&"shot archer ann".to_string()), "{info:?}");
    let archer = named(&core, "archer").unwrap();
    let d = (core.sim.entities[&archer].pos() - core.sim.entities[&p].pos()).length();
    assert!(d > 5.0, "it keeps its distance: {d}");
    assert!(prop(&core, p, "hp").as_f64().unwrap() < 100.0);
}

/// Players' clicks can be told not to dig.
#[test]
fn digging_can_be_switched_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(dir.path(), &[], &[], &[("main", "game.set_digging(false)")]);
    run(&mut core, 2);
    let dig = voxel_net::proto::Action::Dig {
        at: [1.0, -0.2, 0.0],
        radius: 0.4,
    };
    core.handle(1, ClientMsg::Action(dig.clone()));
    run(&mut core, 2);
    assert!(solid(&core, [1.0, -0.2, 0.0]));
    core.digging = true;
    core.handle(1, ClientMsg::Action(dig));
    run(&mut core, 2);
    assert!(!solid(&core, [1.0, -0.2, 0.0]));
}

/// Number keys and the mouse wheel reach "action" handlers by name, and
/// clients hear whether they may dig.
#[test]
fn number_keys_and_wheel_reach_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.set_digging(false)
game.on("action", function(p, which) game.log("pressed " .. which) end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    run(&mut core, 2);
    press(&mut core, ActionKind::Key3, [1.0, 0.0, 0.0]);
    press(&mut core, ActionKind::Key0, [1.0, 0.0, 0.0]);
    press(&mut core, ActionKind::ScrollUp, [1.0, 0.0, 0.0]);
    press(&mut core, ActionKind::ScrollDown, [1.0, 0.0, 0.0]);
    let info = run(&mut core, 2);
    assert_eq!(info, ["pressed key3", "pressed key0", "pressed scroll_up", "pressed scroll_down"]);
    // The digging switch went to the client once, with the state.
    let mut digging = Vec::new();
    core.take_outgoing();
    core.connect(2, VERSION, "bob", true).unwrap();
    run(&mut core, 4);
    for o in core.take_outgoing() {
        if let ServerMsg::State(s) = o.msg
            && o.to == 2
            && let Some(d) = s.digging
        {
            digging.push(d);
        }
    }
    assert_eq!(digging, [false]);
}

/// Block games: the arm, held buttons, where a player aims, the block
/// cursor, movement, their own inventory key, and blocks that stay up.
#[test]
fn first_person_calls_reach_the_player() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.set_digging(false)
game.set_fall_limit(0)
game.set_movement{jump = 1.28}
game.on("join", function(p)
    game.set_inventory(p, false)
    game.hold(p, "")
    game.block_cursor(p, 1, 5)
end)
game.on("action", function(p, which)
    game.log(which, pcall(game.hold, p, "nothing like it"))
    game.swing(p)
    game.block_progress(p, 0.52)
end)
game.after(0.3, function()
    local p = game.players()[1]
    local dir, eye = game.aim(p)
    game.log(string.format("%.1f %.1f %.1f", dir.x, dir.y, dir.z), eye.y > 1, game.held(p, "primary"), game.held(p, "jump"))
    game.box({x = 4, y = 3, z = 4}, {x = 5, y = 4, z = 5}, "rock")
    game.spawn{kind = "drop", pos = {x = 2, y = 0, z = 2}, scale = 0.25, hover = true}
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    run(&mut core, 2);
    let i = voxel_sim::Input::new(1, [0.0, 0.0], 90.0, 0.0, false, false).holding(true, false);
    core.handle(1, ClientMsg::Input(i));
    press(&mut core, ActionKind::Drop, [1.0, 0.0, 0.0]);
    let info = run(&mut core, 40);
    assert!(info[0].starts_with("drop false"), "{info:?}");
    assert_eq!(info[1], "0.0 0.0 1.0 true true false");
    assert!(solid(&core, [4.5, 3.5, 4.5]), "a floating block stays");
    assert!(!core.sim.entities.values().any(|e| e.kind == "debris"));
    let drop = core.sim.entities.values().find(|e| e.kind == "drop").unwrap();
    assert_eq!((drop.scale, drop.hover), (Some(0.25), true));
    assert!((core.sim.params.jump_speed - 7.5).abs() < 0.01);
    let seen = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => s.first_person,
            _ => None,
        })
        .next_back()
        .unwrap();
    assert!(seen.own_inventory && seen.hand.is_some_and(|h| h.model.is_none()));
    assert_eq!((seen.swings, seen.progress), (1, 0.5));
    assert_eq!(seen.cursor.unwrap().size, 1.0);
}

/// Third person over the shoulder (dev team issue #262): `game.aim` gives
/// the point under the middle of the screen, from the real camera, and
/// with `screen` the camera's own line, which walls behind pull in.
#[test]
fn third_person_aims_through_the_middle_of_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.set_camera({view = "third", distance = 4, height = 0.5, side = 0.7}, p)
    game.box({x = -3, y = 0, z = 3}, {x = 3, y = 5, z = 4}, "rock")
end)
local function show(v) return string.format("%.2f %.2f %.2f", v.x, v.y, v.z) end
game.after(0.3, function()
    local p = game.players()[1]
    local dir, eye, at = game.aim(p)
    local sdir, cam, sat = game.aim(p, {screen = true})
    game.log("eye", show(dir), show(at), show(sat), string.format("%.2f", at.y - eye.y))
    game.log("screen", show(sdir), string.format("%.2f %.2f", cam.x, cam.z))
    local hit = game.hit_scan(cam, sdir, 20, {p})
    game.log("hits", show(hit.point))
    game.log(pcall(game.aim, p, {sreen = true}))
    game.log("near", game.aim(p, {reach = 2}) ~= nil, select(3, game.aim(p, {reach = 2})) == nil)
    game.box({x = -3, y = 0, z = -3}, {x = 3, y = 5, z = -2}, "rock")
end)
game.after(1.0, function()
    local p = game.players()[1]
    local _, cam = game.aim(p, {screen = true})
    game.log("pulled in", cam.z > -2, cam.z < 0)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    run(&mut core, 2);
    let i = voxel_sim::Input::new(1, [0.0, 0.0], 90.0, 0.0, false, false);
    core.handle(1, ClientMsg::Input(i));
    let info = run(&mut core, 20);
    // Over the right shoulder of a player looking along +z: the camera is
    // 0.7 m to their right (-x) and 0.5 m above the eyes, and the point
    // under the crosshair is on the wall there, not straight ahead of the eyes.
    assert_eq!(info[0], "eye 0.00 0.00 1.00 -0.70 2.12 3.00 -0.70 2.12 3.00 0.50", "{info:?}");
    assert_eq!(info[1], "screen 0.00 0.00 1.00 -0.70 -4.00", "{info:?}");
    assert_eq!(info[2], "hits -0.70 2.12 3.00", "{info:?}");
    assert!(
        info[3].starts_with("false") && info[3].contains("unknown or wrong option 'sreen'"),
        "{info:?}"
    );
    assert_eq!(info[4], "near true true", "{info:?}");
    let info = run(&mut core, 30);
    assert_eq!(info, ["pulled in true true"]);
}

/// A volume setting for each player (dev team issue #261): master and
/// group levels reach that player's machine, sounds and loops name their
/// group, and wrong levels or names are errors that say what is wanted.
#[test]
fn scripts_set_each_players_volume() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.set_volume(p, {master = 0.8, music = 0.5, steps = 0})
    game.set_volume(p, {effects = 0.9})
    local v = game.volume(p)
    game.log(v.master, v.music, v.effects, v.steps, v.voices)
    game.log(pcall(game.set_volume, p, {music = 5}))
    game.log(pcall(game.set_volume, p, {["bad name"] = 1}))
    game.sound("coin", nil, 1, nil, "music")
    game.sound_to(p, "beep", 1, "voices")
    game.log(pcall(game.sound, "coin", nil, 1, nil, "master"))
    game.loop("music", "coin", {group = "music"})
    game.log(game.loops()[1].group)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let info = run(&mut core, 3);
    assert_eq!(info[0], "0.8 0.5 0.9 0 nil", "{info:?}");
    assert!(
        info[1].starts_with("false") && info[1].contains("music is a level from 0"),
        "{info:?}"
    );
    assert!(info[2].starts_with("false") && info[2].contains("a volume group is"), "{info:?}");
    assert!(info[3].starts_with("false") && info[3].contains("not \"master\""), "{info:?}");
    assert_eq!(info[4], "music");
    let states: Vec<_> = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => Some(s),
            _ => None,
        })
        .collect();
    let fp = states.iter().filter_map(|s| s.first_person.clone()).next_back().unwrap();
    assert_eq!(fp.volume.master, 0.8);
    assert_eq!(
        (fp.volume.group("music"), fp.volume.group("effects"), fp.volume.group("steps")),
        (0.5, 0.9, 0.0)
    );
    assert!((fp.volume.steps() - 0.0).abs() < 1e-6 && (fp.volume.of(None) - 0.72).abs() < 1e-6);
    let groups: Vec<_> = states
        .iter()
        .flat_map(|s| s.sounds.iter())
        .map(|c| (c.name.as_str(), c.group.as_deref()))
        .collect();
    assert!(
        groups.contains(&("coin", Some("music"))) && groups.contains(&("beep", Some("voices"))),
        "{groups:?}"
    );
}

/// Nothing is reserved: scripts change any control's keys, take the menu
/// key for their own menu, and close the game.
#[test]
fn scripts_change_keys_and_take_the_menu_key() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.set_keys({jump = {"Space", "w"}, forward = "Up", drop = false, own_menu = true}, p)
    local k = game.keys(p)
    game.log(k.jump[2], k.forward[1], #k.drop, k.interact[1], tostring(k.own_menu))
    game.log(pcall(game.set_keys, {fly = "F"}, p))
    game.log(pcall(game.set_keys, {jump = "Hyper"}, p))
end)
game.on("action", function(p, which)
    game.log("action " .. which)
    game.quit(p)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let info = run(&mut core, 2);
    assert_eq!(info[0], "W Up 0 E true", "{info:?}");
    assert!(info[1].starts_with("false") && info[1].contains("no control 'fly'"), "{info:?}");
    assert!(info[2].starts_with("false") && info[2].contains("'Hyper'"), "{info:?}");
    press(&mut core, ActionKind::Menu, [1.0, 0.0, 0.0]);
    let info = run(&mut core, 2);
    assert_eq!(info, ["action menu"]);
    let seen = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => s.first_person,
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_eq!(seen.keys.keys("jump"), ["Space", "W"]);
    assert!(seen.keys.own_menu);
    assert_eq!(seen.quits, 1);
}

/// Labels, rising numbers, beams, rings and following effects reach the
/// players, end by themselves and go with their entity.
#[test]
fn marks_over_the_world_reach_players() {
    let dir = tempfile::tempdir().unwrap();
    let main = r##"
local box = game.spawn{kind = "crate", pos = {x = 3, y = 0, z = 0}, size = {x = 1, y = 1, z = 1}}
game.on("join", function(p)
    game.label(p, "Ana", {color = "#80ff80"})
    game.float_text(box, "-12", {color = "#ff4040"})
    game.beam(p, box)
    local r = game.ring({x = 0, y = 0, z = 0}, 3, {to_radius = 6, seconds = 0})
    game.follow_effect("sparks", box, {seconds = 1})
    game.log(#game.marks(), pcall(game.label, p, "x", {colour = "blue"}))
    game.log(pcall(game.ring, {x = 0, y = 0, z = 0}, 3, {shape = "square"}))
    game.log(tostring(game.unmark(r)), tostring(game.unmark(r)))
    game.hold(p, "", nil, {scale = 1.5, offset = {x = 0, y = 0.1, z = 0}, turn = {x = 0, y = 20, z = 0}})
    game.log(pcall(game.hold, p, "", nil, {scale = 99}))
    game.after(0.5, function() game.remove(box) end)
end)
"##;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let info = run(&mut core, 3);
    assert!(info[0].starts_with("4 false") && info[0].contains("#rrggbb"), "{info:?}");
    assert!(
        info[1].starts_with("false") && info[1].contains("unknown option 'shape'"),
        "{info:?}"
    );
    assert_eq!(info[2], "true false");
    assert!(info[3].starts_with("false") && info[3].contains("0.05 to 10"), "{info:?}");
    let states: Vec<_> = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => Some(s),
            _ => None,
        })
        .collect();
    let marks = states.iter().filter_map(|s| s.marks.clone()).next_back().unwrap();
    let text: Vec<String> = marks.iter().map(|m| m.describe()).collect();
    assert_eq!(marks.len(), 3, "{text:?}");
    assert!(text.iter().any(|t| t.starts_with("label \"Ana\" on")), "{text:?}");
    assert!(text.iter().any(|t| t.starts_with("text \"-12\" on")), "{text:?}");
    assert!(text.iter().any(|t| t.starts_with("beam on")), "{text:?}");
    let effects: usize = states.iter().map(|s| s.effects.iter().filter(|e| e.name == "sparks").count()).sum();
    assert!(effects >= 1, "the following effect showed");
    let hand = states
        .iter()
        .filter_map(|s| s.first_person.clone())
        .next_back()
        .unwrap()
        .hand
        .unwrap();
    assert_eq!((hand.scale, hand.offset), (Some(1.5), Some([0.0, 0.1, 0.0])));
    // The beam and the number end when the box is gone; the label stays.
    run(&mut core, 30);
    let last = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => s.marks,
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].text, "Ana");
}

/// kit/enemy with targets = "pet" goes after pets, not players.
#[test]
fn kit_enemies_hunt_pets() {
    let dir = tempfile::tempdir().unwrap();
    let enemy = json!({"kind": "wolf", "pos": [6.0, 0.0, 0.0], "rig": "player", "script": "kit/enemy",
        "props": {"targets": "pet", "needs_sight": false, "damage": 5, "hit_every": 0.2}});
    let pet = json!({"kind": "pet", "name": "rex", "pos": [2.0, 0.0, 0.0], "rig": "player", "props": {"hp": 50, "max_hp": 50}});
    let main = r#"
local kit = require("kit/core")
kit.on("enemy_hit", function(e, target, dmg) game.log("hit " .. game.entity(target).kind) end)
"#;
    let mut core = server(dir.path(), &[], &[enemy, pet], &[("main", main)]);
    let info = run(&mut core, 300);
    assert!(info.iter().any(|l| l == "hit pet"), "{info:?}");
    assert!(!info.iter().any(|l| l == "hit player"), "{info:?}");
}

/// Scripts set the time of day (with a day-night cycle) and lighting;
/// clients get the change once and move the clock on themselves.
#[test]
fn scripts_set_time_of_day_and_lighting() {
    let dir = tempfile::tempdir().unwrap();
    let main = r##"
game.log("before " .. tostring(game.time_of_day()))
game.set_time_of_day(6, 1)
game.after(15, function() game.log(string.format("half a minute later %.1f", game.time_of_day())) end)
game.after(1, function() game.set_lighting{fog_m = 60, sky_colour = "#5a6070"} end)
game.after(2, function()
  local ok, e = pcall(game.set_lighting, {fog = 3})
  game.log(ok and "accepted" or ("refused: " .. tostring(e)))
  ok, e = pcall(game.set_time_of_day, 25)
  game.log(ok and "accepted" or ("refused: " .. tostring(e)))
end)
"##;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    core.take_outgoing();
    let mut info = run(&mut core, 1);
    let mut cues = Vec::new();
    for _ in 0..(16 * voxel_sim::TICK_HZ) {
        info.extend(run(&mut core, 1));
        for o in core.take_outgoing() {
            if let ServerMsg::State(s) = o.msg
                && let Some(l) = s.light
            {
                cues.push(l);
            }
        }
    }
    assert_eq!(info[0], "before nil");
    // A whole day per minute: 15 s is 6 hours.
    assert!(info.contains(&"half a minute later 12.0".to_string()), "{info:?}");
    let refused: Vec<&String> = info.iter().filter(|l| l.starts_with("refused")).collect();
    assert_eq!(refused.len(), 2, "{info:?}");
    assert!(refused[0].contains("unknown field `fog`"), "{refused:?}");
    assert!(refused[1].contains("hour must be 0 to 24"), "{refused:?}");
    // Two changes reached the client: the hour, then the fog (the cycle
    // going on from where it was).
    assert_eq!(cues.len(), 2, "{cues:?}");
    assert_eq!(cues[0].day_secs, 60.0);
    assert_eq!(cues[1].lighting.fog_m, 60.0);
    assert_eq!(cues[1].day_secs, 60.0);
    let t = 5.0;
    let h0 = cues[0].hour_at(t).unwrap();
    let h1 = cues[1].hour_at(t).unwrap();
    assert!((h0 - h1).abs() < 0.01, "the same clock: {h0} {h1}");
    assert!((h0 - 8.0).abs() < 0.05, "6 o'clock plus 5 s of a 60 s day: {h0}");
}

/// Class games: one character's own speed and gravity, leaps, stunned
/// enemies, hidden players, and shields that take the damage.
#[test]
fn one_character_can_be_slowed_launched_stunned_and_shielded() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
local health = require("kit/health")
health.filter(function(id, amount) return if id == game.players()[1] then amount - 6 else nil end)
game.after(0.2, function()
    local p = game.players()[1]
    game.set_movement({walk = 0, run = 0, jump = 0}, p)
    game.log(game.movement(p).walk, game.movement().walk > 0)
    game.set_movement(nil, p)
    game.log(game.movement(p).walk == game.movement().walk)
    game.damage(p, 5)
    game.log(health.get(p))
    game.damage(p, 10)
    game.log(health.get(p))
    game.log(game.launch(p, {x = 0, y = 6, z = 9}))
    local foe = game.spawn{kind = "foe", pos = {x = 6, y = 0, z = 0}, rig = "player", script = "kit/enemy"}
    game.set_prop(foe, "busy_until", game.time() + 2)
    local post = game.spawn{kind = "post", pos = {x = -6, y = 0, z = 0}, size = {x = 1, y = 1, z = 1}}
    game.launch(post, {x = -8, y = 6, z = 0})
    game.after(1.5, function() game.log("thrown", game.entity(post).pos.x < -7) end)
    game.after(1.5, function() game.log("stunned", game.walking(foe)) end)
    game.after(4, function() game.log("awake", game.entity(foe).pos.x < 5.5) end)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let before = run(&mut core, 2);
    assert!(before.is_empty(), "{before:?}");
    let z0 = core.sim.entities.values().find(|e| e.player.is_some()).unwrap().pos[2];
    let info = run(&mut core, 30);
    assert_eq!(info, ["0 true", "true", "100", "96", "true"]);
    let z1 = core.sim.entities.values().find(|e| e.player.is_some()).unwrap().pos[2];
    assert!(z1 - z0 > 2.0, "leapt {} m", z1 - z0);
    let info = run(&mut core, 120);
    assert_eq!(info, ["thrown true", "stunned false", "awake true"]);
}

/// Steady motion, body size, motion readout, game-made controls and the
/// camera: what the Loamhold suits need.
#[test]
fn suits_fly_swing_grow_and_take_their_own_keys() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.set_keys({controls = {reload = "r", dash = {"Q", "MouseMiddle"}}}, p)
    local k = game.keys(p)
    game.log("keys", k.controls.reload[1], #k.controls.dash)
    game.log(pcall(game.set_keys, {controls = {jump = "J"}}, p))
    game.set_camera({view = "third", distance = 5, hide_within = 0.5, fov = 100, tilt = 5}, p)
    local c = game.camera(p)
    game.log("camera", c.view, c.distance, c.hide_within, c.fov, c.tilt)
    game.set_movement({scale = 2}, p)
    local m = game.movement(p)
    game.log("size", m.height, m.width, m.scale)
    game.set_motion(p, {mode = "fly", seconds = 1})
    game.log(pcall(game.set_motion, p, {mode = "swim"}))
end)
game.on("control", function(p, name, down)
    game.log("control", name, tostring(down), tostring(game.held(p, name)))
end)
game.after(0.5, function()
    local p = game.players()[1]
    local m = game.motion(p)
    game.log("motion", m.mode, tostring(m.on_ground), m.seconds_left > 0)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let p = player(&core);
    core.sim.entities.get_mut(&p).unwrap().pos[1] = 3.0;
    if let Some(c) = core.sim.entities.get_mut(&p).unwrap().character.as_mut() {
        c.pos[1] = 3.0;
        c.on_ground = false;
    }
    let info = run(&mut core, 2);
    assert_eq!(info[0], "keys R 2", "{info:?}");
    assert!(info[1].starts_with("false") && info[1].contains("engine's controls"), "{info:?}");
    assert_eq!(info[2], "camera third 5 0.5 100 5", "{info:?}");
    assert_eq!(info[3], "size 3.6 1.2 2", "{info:?}");
    assert!(info[4].starts_with("false") && info[4].contains("mode 'swim'"), "{info:?}");
    // Flying: no fall while the motion lasts.
    let info = run(&mut core, 20);
    assert_eq!(info, ["motion fly false true"]);
    assert!(core.sim.entities[&p].pos[1] > 2.9, "{:?}", core.sim.entities[&p].pos);
    // It ends by itself after a second, and the player falls.
    run(&mut core, 30);
    assert!(core.sim.entities[&p].moves.is_some_and(|m| m.motion.is_none()));
    run(&mut core, 30);
    assert!(core.sim.entities[&p].pos[1] < 0.1, "{:?}", core.sim.entities[&p].pos);
    // Own controls: only the ones the game made, only changes.
    core.handle(
        1,
        ClientMsg::Control {
            name: "reload".into(),
            down: true,
        },
    );
    core.handle(
        1,
        ClientMsg::Control {
            name: "reload".into(),
            down: true,
        },
    );
    core.handle(
        1,
        ClientMsg::Control {
            name: "sneak".into(),
            down: true,
        },
    );
    let info = run(&mut core, 1);
    assert_eq!(info, ["control reload true true"]);
    core.handle(
        1,
        ClientMsg::Control {
            name: "reload".into(),
            down: false,
        },
    );
    let info = run(&mut core, 1);
    assert_eq!(info, ["control reload false false"]);
    let seen = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => s.first_person,
            _ => None,
        })
        .next_back()
        .unwrap();
    assert!(seen.camera.third_person);
    assert_eq!(seen.keys.keys("reload"), ["R"]);
}

const NPC_LIMITS: &str = r#"
local npc = require("kit/npc")
game.log(pcall(npc.configure, {speed = 3}))
npc.configure{path_nodes = 1000, nodes_per_tick = 2000}
"#;

/// Many npcs thinking together: their path search limits can be set,
/// and with them they still patrol and chase.
#[test]
fn many_npcs_think_cheaply() {
    let dir = tempfile::tempdir().unwrap();
    let mut entities = Vec::new();
    for i in 0..12 {
        entities.push(json!({
            "kind": "wolf", "name": format!("w{i}"), "pos": [8.0 + i as f64, 0, 6], "rig": "player",
            "script": "kit/npc", "props": {"patrol": [[8, 0, 30], [20, 0, -30]], "hostile": true}
        }));
    }
    let mut core = server(dir.path(), &[], &entities, &[("main", NPC_LIMITS)]);
    let info = run(&mut core, 90);
    assert!(
        info[0].starts_with("false") && info[0].contains("unknown setting 'speed'"),
        "{info:?}"
    );
    assert!(
        core.sim
            .entities
            .values()
            .any(|e| matches!(e.props.get("state").and_then(|s| s.as_str()), Some("chase" | "attack"))),
        "they still go after the player: {:?}",
        core.sim.entities.values().filter_map(|e| e.props.get("state")).collect::<Vec<_>>()
    );
    // Times are not checked here (debug builds and busy machines vary): in
    // a release build the worst search here takes about 7 ms, and the
    // limits keep a tick's searches to about two of them.
}

/// A town run from above: a fixed camera that looks down, a free pointer
/// the game hears, clicks on the world aimed from the camera, and
/// lighting for this player only.
#[test]
fn town_view_from_above_hears_the_pointer_and_clicks_from_the_camera() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
local joined = 0
game.on("join", function(p)
    joined += 1
    if joined > 1 then return end
    game.set_camera({at = {x = 0, y = 30, z = 0}, pitch = -60, yaw = 90}, p)
    local c = game.camera(p)
    game.log("camera", c.at.y, c.pitch, c.yaw)
    game.log(pcall(game.set_camera, {pitch = -120}, p))
    game.set_pointer({free = true, events = true, world_clicks = true}, p)
    game.log(pcall(game.set_pointer, {box = true}, p))
    game.set_lighting({exposure = 1.7}, p)
    game.log("pointer", tostring(game.pointer(p)))
end)
game.on("pointer", function(p, at)
    game.log("pointer", at.phase, tostring(at.button), at.x, tostring(at.shift), tostring(at.held.dash),
        tostring(at.over), at.point and math.floor(at.point.y + 0.5) or "none")
end)
game.on("action", function(p, which, aim, from)
    game.log("action", which, from.y)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    core.connect(2, VERSION, "bob", true).unwrap();
    let info = run(&mut core, 2);
    assert_eq!(info[0], "camera 30 -60 90", "{info:?}");
    assert!(info[1].starts_with("false") && info[1].contains("pitch"), "{info:?}");
    assert!(info[2].starts_with("false") && info[2].contains("world_clicks"), "{info:?}");
    assert_eq!(info[3], "pointer nil", "{info:?}");
    // Only ann's view changed: bob keeps the game's lighting.
    let mut lit = std::collections::BTreeMap::new();
    for o in core.take_outgoing() {
        if let ServerMsg::State(s) = o.msg
            && let Some(l) = s.light
        {
            lit.insert(o.to, l.lighting.exposure);
        }
    }
    assert_eq!(lit.get(&1), Some(&1.7), "{lit:?}");
    assert!(!lit.contains_key(&2), "{lit:?}");
    // The pointer: a press with Shift on the ground below the camera,
    // then two drags in one tick (only the newest is heard).
    let down = voxel_sim::Pointer {
        phase: voxel_sim::PointerPhase::Press,
        button: Some(voxel_sim::PointerButton::Left),
        screen: [0.25, 0.5],
        from: [0.0, 30.0, 0.0],
        dir: [0.0, -1.0, 0.0],
        shift: true,
        held: vec!["dash".into()],
        over: Some("map".into()),
        ..Default::default()
    };
    core.handle(1, ClientMsg::Pointer(down.clone()));
    for x in [0.3, 0.4] {
        core.handle(
            1,
            ClientMsg::Pointer(voxel_sim::Pointer {
                phase: voxel_sim::PointerPhase::Drag,
                screen: [x, 0.5],
                start: Some([0.25, 0.5]),
                shift: false,
                ..down.clone()
            }),
        );
    }
    // A world click aimed from the camera.
    core.handle(
        1,
        ClientMsg::Act {
            which: voxel_sim::ActionKind::Primary,
            aim: [0.0, -1.0, 0.0],
            from: Some([0.0, 30.0, 0.0]),
        },
    );
    // Bob has no pointer settings: his are dropped, and his clicks aim from his eyes.
    core.handle(2, ClientMsg::Pointer(down.clone()));
    core.handle(
        2,
        ClientMsg::Act {
            which: voxel_sim::ActionKind::Secondary,
            aim: [1.0, 0.0, 0.0],
            from: Some([0.0, 30.0, 0.0]),
        },
    );
    let info = run(&mut core, 1);
    assert_eq!(
        info,
        [
            "pointer press left 0.25 true true map 0",
            "pointer drag left 0.4 false true map 0",
            "action primary 30",
            "action secondary 1.62",
        ]
    );
}

/// Dev team issue #152: a shake of one player's view, drawn by the window.
#[test]
fn a_script_shakes_a_view() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.shake(p, 1, 0.5)
    game.shake(p, 0.2, 3) -- a softer hit in the same tick
    local s = game.camera(p).shake
    game.log("shake", s.strength, s.rate > 0)
    game.log("bad", pcall(game.shake, p, -1, 1))
    game.log("bad", pcall(game.shake, p, 1, 1, {fast = true}))
    game.after(1, function()
        game.log("over", tostring(game.camera(p).shake))
        game.shake(nil, 2, 0.3, {rate = 20})
    end)
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let info = run(&mut core, 40);
    assert!(info.iter().any(|l| l.starts_with("shake 1") && l.ends_with("true")), "{info:?}");
    assert!(info.iter().any(|l| l.contains("strength is 0 to 20")), "{info:?}");
    assert!(info.iter().any(|l| l.contains("no option 'fast'")), "{info:?}");
    assert!(info.iter().any(|l| l == "over nil"), "{info:?}");
    let s = core.clients.values().next().unwrap().first_person.shake.unwrap();
    assert_eq!((s.strength, s.rate), (2.0, 20.0));
}

/// Controllers: buttons a game changes, what a player plays with, and what
/// to call a control when telling them.
#[test]
fn scripts_set_up_controllers() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.set_keys({controls = {reload = "R"}}, p)
    game.set_pad({jump = "circle", drop = false, look_speed = 90, look = "left", walk = "right",
        invert_y = true, controls = {reload = {"RS", "Back"}}}, p)
    local b = game.pad(p)
    game.log(b.jump[1], #b.drop, b.interact[1], b.controls.reload[2], b.look_speed, b.look, b.walk, b.invert_y)
    game.log(pcall(game.set_pad, {jump = "Q"}, p))
    game.log(pcall(game.set_pad, {fly = "A"}, p))
    game.log(pcall(game.set_pad, {dead_zone = 3}, p))
    game.log(pcall(game.prompt, p, "fly"))
    game.log(game.device(p), game.prompt(p, "interact"), game.prompt(p, "reload"))
end)
game.on("device", function(p, device)
    game.log(device, game.device(p), game.prompt(p, "interact"), game.prompt(p, "reload"), game.prompt(p, "forward"))
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let info = run(&mut core, 2);
    assert_eq!(info[0], "B 0 X Back 90 left right true", "{info:?}");
    for (i, part) in ["'Q'", "'fly'", "dead_zone", "'fly'"].iter().enumerate() {
        assert!(info[i + 1].starts_with("false") && info[i + 1].contains(part), "{info:?}");
    }
    assert_eq!(info[5], "keys E R", "{info:?}");
    let device = voxel_net::pad::Device::Playstation;
    core.handle(1, voxel_net::proto::ClientMsg::Device { device });
    let info = run(&mut core, 2);
    assert_eq!(info, ["playstation playstation Square R3 right stick"]);
}

#[test]
fn a_script_sees_the_liquid_at_a_point() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(
        dir.path(),
        &[
            json!({"op": "carve", "shape": {"kind": "box", "min": [4, -2, -2], "max": [8, 0, 2]}}),
            json!({"op": "fill", "shape": {"kind": "box", "min": [4, -2, -2], "max": [8, -0.5, 2]}, "material": "water"}),
        ],
        &[],
        &[(
            "look",
            "game.after(0.1, function() game.log(tostring(game.voxel({x = 6, y = -1, z = 0})), tostring(game.voxel({x = 6, y = 1, z = 0}))) end)",
        )],
    );
    let log = run(&mut core, 10).join("\n");
    assert!(log.contains("water") && log.contains("nil"), "{log}");
}

/// Dev team issue #283: first person through the player's own body, a
/// swing of the script's choice, a rig in the hand.
#[test]
fn first_person_shows_the_own_body_and_swings_as_the_script_says() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.set_camera({body = {back = 0.25, follow = 50, hide = {"head"}, clips = {idle = "walk"}}}, p)
    local b = game.camera(p).body
    game.log(b.back, b.arms, b.follow, b.hide[1], b.clips.idle)
    game.hold(p, "", nil, {swing = {seconds = 0.6, kind = "slash"}})
    game.swing(p, "stab")
    game.swing(p, {seconds = 0.5, keys = {{t = 0.5, offset = {x = 0, y = 0.2, z = 0}, turn = {x = 40, y = 0, z = 0}}}})
    local arms = {rig = "human", clip = "walk", swing = {clip = "run"}}
    game.hold(p, "", nil, arms)
    game.log(arms.rig, arms.swing.clip)
    for _, f in {
        function() game.set_camera({body = {clips = {idle = "fly"}}}, p) end,
        function() game.set_camera({body = {hide = {"tail"}}}, p) end,
        function() game.set_camera({body = {behind = 1}}, p) end,
        function() game.swing(p, "whirl") end,
        function() game.swing(p, {clip = "fly"}) end,
        function() game.hold(p, "", nil, {clip = "walk"}) end,
        function() game.hold(p, "", nil, {rig = "human", clip = "fly"}) end,
        function() game.hold(p, "", nil, {rig = "nobody"}) end,
        function() game.hold(p, "", nil, {size = 1}) end,
    } do
        local ok, why = pcall(f)
        game.log(tostring(ok) .. " " .. tostring(why))
    end
    game.swing(p, {clip = "run", seconds = 0.4})
end)
"#;
    let mut core = server(dir.path(), &[], &[], &[("main", main)]);
    let info = run(&mut core, 3);
    assert_eq!(info[0], "0.25 0.1 50 head walk");
    assert_eq!(info[1], "human run", "the game's own table stays as it is");
    let whys = [
        "no clip 'fly'",
        "no part 'tail'",
        "unknown setting 'behind'",
        "slash",
        "no clip 'fly'",
        "go with rig",
        "no clip 'fly'",
        "nobody",
        "unknown option 'size'",
    ];
    for (line, why) in info[2..].iter().zip(whys) {
        assert!(line.starts_with("false") && line.contains(why), "{why}: {line}");
    }
    let seen = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => s.first_person,
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_eq!(seen.camera.own_body().unwrap().back, 0.25);
    let hand = seen.hand.unwrap();
    assert_eq!((hand.rig.as_deref(), hand.clip.as_deref()), (Some("human"), Some("walk")));
    let usual = hand.swing.unwrap();
    assert!(usual.clip.as_deref() == Some("run") && usual.seconds > 0.3, "as long as the clip");
    assert_eq!((seen.swings, seen.swung.unwrap().seconds), (3, 0.4));
}
