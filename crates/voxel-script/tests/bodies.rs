//! Physics bodies and joints of a game: made by scripts and by properties
//! of the level, with what players see of them.

use std::path::Path;

use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};
use voxel_sim::Entity;

/// A flat world (ground top at y = 0) with a stone post prefab, 0.5 m
/// thick and 2 m tall, and this built in it.
fn game(root: &Path, ops: &[Value], entities: &[Value], rules: Option<Value>, script: &str) -> ServerCore {
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(src) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    // The post, built far away.
    let post = json!({"op": "fill", "shape": {"kind": "box", "min": [100, 0, 100], "max": [100.5, 2, 100.5]}, "material": "rock"});
    let ops: Vec<voxel_api::EditOp> = std::iter::once(&post)
        .chain(ops)
        .map(|o| serde_json::from_value(o.clone()).unwrap())
        .collect();
    s.edit("t", &ops, None).unwrap();
    s.prefab_from_region(
        "post",
        [100.0, 0.0, 100.0],
        [100.5, 2.0, 100.5],
        "",
        true,
        false,
        &Default::default(),
    )
    .unwrap();
    for e in entities {
        s.entity_place(&serde_json::from_value(e.clone()).unwrap()).unwrap();
    }
    if let Some(r) = rules {
        s.breaking_set(&serde_json::from_value(r).unwrap()).unwrap();
    }
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&root.join("game"), &world, files, "test").unwrap();
    core.rules = Some(Box::new(
        ScriptRules::new(vec![Script {
            name: "main".into(),
            source: script.into(),
        }])
        .unwrap()
        // A busy test machine must not cut scripts short.
        .with_tick_budget(std::time::Duration::from_secs(20)),
    ));
    core.connect(1, VERSION, "ann", true).unwrap();
    core
}

/// Ticks, and what scripts logged. No errors allowed.
fn run(core: &mut ServerCore, ticks: usize) -> Vec<String> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        core.tick();
        for l in core.log.drain(..) {
            match l {
                LogLine::Info(s) => out.extend(s.strip_prefix("[main] ").map(str::to_string)),
                LogLine::Error(s) => panic!("{s}"),
            }
        }
    }
    out
}

fn named<'a>(core: &'a ServerCore, name: &'a str) -> impl Iterator<Item = &'a Entity> {
    core.sim.entities.values().filter(move |e| e.name == name)
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn a_door_of_the_level_opens_with_its_motor() {
    let t = dir();
    let door = json!({"kind": "prop", "name": "door", "model": "post", "pos": [3, 0, 3],
        "props": {"body": {"mass": 40}, "joints": [{"kind": "hinge", "name": "hinge", "at": [-0.25, 0, 0], "limits": [0, 90]}]}});
    let script = r#"
        game.after(1, function()
            local d = game.find("door")
            assert(#game.joints(d) == 1, "one joint")
            local j = game.joints(d)[1]
            assert(math.abs(game.body(d).mass - 40) < 0.01)
            game.set_joint(j, {motor = {speed = 90, to = 90}})
            game.after(2, function()
                local i = game.joint_info(j)
                game.log(i.name, i.kind, math.round(i.angle), math.round(game.body(d).yaw))
            end)
        end)
    "#;
    let mut core = game(t.path(), &[], &[door], None, script);
    let out = run(&mut core, 120);
    assert_eq!(out, ["hinge hinge 90 -90"], "{out:?}");
}

#[test]
fn a_rope_is_drawn_and_holds_until_it_breaks() {
    let t = dir();
    let script = r#"
        local ball = game.spawn{kind = "prop", name = "ball", model = "post", pos = {x = 0, y = 4, z = 5}}
        game.set_body(ball, {mass = 100, friction = 0.5})
        local rope = game.joint{kind = "rope", a = ball, at = {0, 6, 5}, to = {0, 9, 5}, strength = 4000, name = "rope"}
        game.on("joint_broke", function(j) game.log("broke", j.name, j.a == ball) end)
        game.after(2, function()
            local i = game.joint_info(rope)
            game.log(i.taut, math.round(i.pull / 100), math.round(game.entity(ball).pos.y))
            game.push(ball, "heavy", {force = {0, -8000, 0}, seconds = 1})
        end)
    "#;
    let mut core = game(t.path(), &[], &[], None, script);
    let out = run(&mut core, 50);
    assert!(out.is_empty(), "{out:?}");
    let e = named(&core, "ball").next().unwrap();
    let ropes = &e.drawn.as_ref().unwrap().ropes;
    assert_eq!(ropes.len(), 1);
    assert!(
        (ropes[0].length - 3.0).abs() < 1e-9 && (ropes[0].to[1] - 4.0).abs() < 0.2,
        "{ropes:?}"
    );
    let out = run(&mut core, 90);
    assert_eq!(out, ["true 14 5", "broke rope true"], "{out:?}");
    assert!(named(&core, "ball").next().unwrap().drawn.is_none());
}

#[test]
fn a_figure_with_a_body_leans_and_stays_a_figure() {
    let t = dir();
    let script = r#"
        local man = game.spawn{kind = "statue", name = "man", rig = "player", pos = {x = 2, y = 0, z = 2}, yaw = 90}
        local kg = game.set_body(man)
        game.log(kg > 50, game.entity(man).pos.y)
        game.after(0.5, function() game.log(math.round(game.body(man).lean)) game.impulse(man, {x = kg * 3, y = 0, z = 0}, {x = 2, y = 1.7, z = 2}) end)
        game.after(3, function() local b = game.body(man) game.log(b.lean > 60) end)
    "#;
    let mut core = game(t.path(), &[], &[], None, script);
    let out = run(&mut core, 120);
    assert_eq!(out, ["true 0", "0", "true"], "{out:?}");
    let e = named(&core, "man").next().unwrap();
    assert!(e.rot.is_none() && e.drawn.as_ref().unwrap().lean.is_some());
}

#[test]
fn mistakes_say_how_to_put_them_right() {
    let t = dir();
    let script = r#"
        local a = game.spawn{kind = "prop", model = "post", pos = {x = 0, y = 0, z = 5}}
        local function try(f, ...) local ok, e = pcall(f, ...) game.log(tostring(e)) end
        try(game.set_body, a, {weight = 3})
        try(game.joint, {kind = "hinge", a = a, swing = 3})
        try(game.joint, {kind = "rope", a = a})
        try(game.push, 99999, "x", {force = {0, 1, 0}})
        try(game.set_body, game.players()[1])
        try(game.set_joint, 77, {motor = false})
    "#;
    let mut core = game(t.path(), &[], &[], None, script);
    let out = run(&mut core, 3).join("\n");
    for want in [
        "unknown field `weight`",
        "swing is for ball joints, not for a hinge",
        "a rope needs its other end",
        "there is no entity 99999",
        "characters move by themselves",
        "there is no joint 77",
    ] {
        assert!(out.contains(want), "{want}\n{out}");
    }
}

/// A game's own `body`, `vehicle` or `joints` value that is not `true` or a
/// table (dev team issue #272: the name of a player's rig) is left alone:
/// no error, no physics body. A table still makes one.
#[test]
fn a_games_own_text_under_body_is_left_alone() {
    let t = dir();
    let script = r#"
        game.on("join", function(p) game.set_prop(p, "body", "player") end)
        local crate = game.spawn{kind = "crate", name = "crate", model = "post", pos = {x = 3, y = 0, z = 3}}
        game.set_prop(crate, "body", "wooden")
        game.set_prop(crate, "vehicle", "cart")
        game.set_prop(crate, "joints", 2)
        local box = game.spawn{kind = "crate", name = "box", model = "post", pos = {x = -3, y = 0, z = 3}}
        game.set_prop(box, "body", {mass = 20})
        game.after(0.5, function() game.log(game.prop(crate, "body"), game.body(crate) == nil, game.body(box) ~= nil) end)
    "#;
    let mut core = game(t.path(), &[], &[], None, script);
    let out = run(&mut core, 30);
    assert_eq!(out, ["wooden true true"], "{out:?}");
}
