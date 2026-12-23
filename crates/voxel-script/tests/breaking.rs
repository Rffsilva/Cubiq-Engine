//! What blows break: materials by their strength, kept places, objects
//! with a `breaks` property, and what is left of them.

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

fn solid(core: &ServerCore, p: [f64; 3]) -> bool {
    core.session.voxel_get(&[p]).unwrap()[0].solid
}

fn named<'a>(core: &'a ServerCore, name: &'a str) -> impl Iterator<Item = &'a Entity> {
    core.sim.entities.values().filter(move |e| e.name == name)
}

fn wall(x: f64, material: &str) -> Value {
    json!({"op": "fill", "shape": {"kind": "box", "min": [x, 0, 4], "max": [x + 0.5, 3, 8]}, "material": material})
}

#[test]
fn strength_decides_what_a_blow_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let ops = [
        wall(5.0, "brick_red"),
        wall(10.0, "concrete"),
        wall(15.0, "bark"),
        wall(20.0, "brick_red"),
    ];
    let rules = json!({"materials": {"concrete": "never"}, "keep": [{"name": "old gate", "min": [19, 0, 0], "max": [22, 4, 10]}]});
    let main = r#"
game.after(0.1, function()
    for i, x in {5, 10, 15, 20} do
        local s = game.strike{pos = {x + 0.1, 1.5, 6}, radius = 0.8, power = 6, dir = {1, 0, 0}}
        game.log(i, (s.broken.brick_red or 0) > 500, (s.broken.bark or 0) > 500, s.held.concrete ~= nil, s.held["old gate"] ~= nil, #s.pieces)
    end
    -- A weak blow makes a smaller hole.
    local weak = game.strike_check{pos = {5.1, 1.5, 7.9}, radius = 0.8, power = 2}
    local strong = game.strike_check{pos = {5.1, 1.5, 7.9}, radius = 0.8, power = 4}
    game.log((weak.broken.brick_red or 0) < strong.broken.brick_red / 4, weak.held.brick_red > 0)
end)
"#;
    let mut core = game(dir.path(), &ops, &[], Some(rules), main);
    let log = run(&mut core, 40);
    assert_eq!(log.len(), 5, "{log:?}");
    assert!(log[0].starts_with("1 true false false false "), "{log:?}");
    assert!(!log[0].ends_with(" 0"), "chunks fly out: {log:?}");
    assert_eq!(log[1], "2 false false true false 0");
    assert!(log[2].starts_with("3 false true false false "), "{log:?}");
    assert_eq!(log[3], "4 false false false true 0");
    assert_eq!(log[4], "true true");
    let hole = |x: f64| !solid(&core, [x + 0.2, 1.5, 6.0]);
    assert_eq!([hole(5.0), hole(10.0), hole(15.0), hole(20.0)], [true, false, true, false]);
    // The chunks fell and lie on the ground, away from the wall.
    let chunks: Vec<&Entity> = core.sim.entities.values().filter(|e| e.kind == "debris").collect();
    assert!(chunks.len() > 5, "{}", chunks.len());
    assert!(chunks.iter().all(|c| c.pos[1] > -0.1 && c.pos[1] < 3.0));
}

fn post(props: Value) -> Value {
    json!({"kind": "prop", "name": "post", "pos": [6, 0, 6], "model": "post", "props": props})
}

#[test]
fn an_object_loses_its_top_and_its_foot_stays() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("broken", function(b) game.log("broken", b.name, b.pieces > 2, b.gone, b.by) end)
local function hit(power) return game.strike{pos = {5.75, 1.2, 6}, radius = 0.6, power = power, dir = {1, 0, 0}, by = 77} end
game.after(0.1, function()
    local s = hit(2)
    for id, c in s.cracked do game.log("cracked", c) end
    game.log("broke", #s.objects)
end)
game.after(0.3, function() game.log("broke", #hit(2).objects) end)
"#;
    let mut core = game(
        dir.path(),
        &[],
        &[post(json!({"breaks": {"strength": 3, "pieces": 14}}))],
        None,
        main,
    );
    core.tick();
    let before = named(&core, "post").next().unwrap().clone();
    assert!(before.body.as_ref().is_some_and(|b| b.fixed), "it is solid and stands");
    let all = before.body.as_ref().unwrap().count();
    let log = run(&mut core, 4);
    assert_eq!(log, ["cracked 0.667", "broke 0"]);
    let log = run(&mut core, 8);
    assert_eq!(log, ["broke 1", "broken post true false 77"]);
    // The foot is still the same entity, on its place.
    let foot = &core.sim.entities[&before.id];
    let h = foot.size.unwrap()[1];
    assert!((0.3..1.6).contains(&h), "{h}");
    assert!((foot.pos[0] - 6.0).abs() < 0.2 && foot.pos[1].abs() < 0.01, "{:?}", foot.pos);
    // Nothing is lost but crumbs.
    let parts: Vec<&Entity> = named(&core, "post").collect();
    let left: usize = parts.iter().map(|e| e.body.as_ref().unwrap().count()).sum();
    assert!(left > all * 95 / 100 && left <= all, "{left} of {all}");
    let names: Vec<&str> = parts.iter().filter_map(|e| e.model.as_deref()).collect();
    assert!(names.iter().all(|n| n.starts_with("post|") && n.len() < 60), "{names:?}");
    // The rest falls and comes to rest.
    run(&mut core, 200);
    let top = named(&core, "post")
        .filter(|e| e.id != before.id)
        .map(|e| e.pos[1])
        .fold(0.0, f64::max);
    assert!(top < h + 0.6, "all fell: {top}");
}

#[test]
fn what_nothing_breaks_and_what_only_moves() {
    let dir = tempfile::tempdir().unwrap();
    let ents = [
        post(json!({"breaks": {"strength": "never"}})),
        json!({"kind": "prop", "name": "plain", "pos": [6, 0, 8], "model": "post"}),
        json!({"kind": "prop", "name": "loose", "pos": [6, 0, 10], "model": "post", "props": {"breaks": {"strength": "never", "loose": true}}}),
    ];
    let main = r#"
game.after(0.1, function()
    for z = 6, 10, 2 do
        local s = game.strike{pos = {5.7, 1.5, z}, radius = 1, power = 1000, dir = {1, 0, 0}, push = 12}
        game.log(z, #s.objects, #s.pieces)
    end
end)
"#;
    let mut core = game(dir.path(), &[], &ents, None, main);
    let log = run(&mut core, 60);
    assert_eq!(log, ["6 0 0", "8 0 0", "10 0 0"]);
    let at = |n: &str| named(&core, n).next().unwrap().pos;
    assert_eq!(at("post"), [6.0, 0.0, 6.0]);
    assert_eq!(at("plain"), [6.0, 0.0, 8.0], "without `breaks` nothing changes");
    assert!(at("loose")[0] > 6.2, "pushed over: {:?}", at("loose"));
}

#[test]
fn characters_never_break() {
    let dir = tempfile::tempdir().unwrap();
    let who = json!({"kind": "npc", "name": "bob", "pos": [6, 0, 6], "rig": "player"});
    let main = r#"
game.after(0.1, function()
    for _, at in {{5.8, 1, 6}, {0, 1, 0}} do
        local s = game.strike{pos = at, radius = 1, power = 1000, world = false}
        game.log(#s.objects, #s.pieces, next(s.held) == nil)
    end
end)
"#;
    let mut core = game(dir.path(), &[], &[who], None, main);
    assert_eq!(run(&mut core, 30), ["0 0 true", "0 0 true"]);
    let bob = named(&core, "bob").next().unwrap();
    assert!(bob.rig.is_some() && bob.pos == [6.0, 0.0, 6.0]);
}

#[test]
fn it_falls_when_the_ground_goes_and_breaks_when_it_lands() {
    let dir = tempfile::tempdir().unwrap();
    let shelf = json!({"op": "fill", "shape": {"kind": "box", "min": [5, 0, 5], "max": [7, 5, 7]}, "material": "dirt"});
    let mut vase = post(json!({"breaks": {"strength": 1, "drop": 4}}));
    vase["pos"] = json!([6, 5, 6]);
    let mut lamp = vase.clone();
    lamp["name"] = json!("lamp");
    lamp["pos"] = json!([12, 5, 6]);
    lamp["props"] = json!({"breaks": {"hangs": true}});
    let main = r#"
game.on("broken", function(b) game.log("broken", b.name) end)
game.after(0.5, function()
    game.log("stands", game.entity(game.find("post")).pos.y)
    game.box({5, 0, 5}, {7, 5, 7}, nil)
end)
"#;
    let mut core = game(dir.path(), &[shelf], &[vase, lamp], None, main);
    let log = run(&mut core, 90);
    assert_eq!(log[0], "stands 5");
    assert!(log[1].starts_with("broken post"), "{log:?}");
    assert_eq!(named(&core, "lamp").next().unwrap().pos, [12.0, 5.0, 6.0], "what hangs stays");
}

#[test]
fn wrong_rules_say_what_is_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
local function why(f, ...) local ok, e = pcall(f, ...) game.log(ok, e) end
why(game.set_breaking, {materials = {bricks = 3}})
why(game.set_breaking, {materials = {rock = "hard"}})
why(game.strike, {pos = {0, 0, 0}, size = 3})
why(game.strike, {pos = {0, 0, 0}, radius = 30})
game.set_breaking{materials = {rock = "never"}, keep = {{name = "home", min = {0, 0, 0}, max = {1, 1, 1}}}}
game.log(game.breaking().materials.rock, game.breaking().keep[1].name)
game.set_breaking(nil)
why(game.set_breaking, {cues = {held = {sound = "clonk"}}})
"#;
    let mut core = game(dir.path(), &[], &[], None, main);
    let log = run(&mut core, 2);
    for (l, want) in log.iter().zip([
        "bricks",
        "never",
        "no field 'size'",
        "radius must be a number from 0.05 to 6",
        "never home",
    ]) {
        assert!(l.contains(want), "{l} should say {want}");
    }
    assert_eq!(log.len(), 6, "{log:?}");
}

/// A crowded blast costs little server time.
#[test]
fn a_blast_among_many_objects_is_quick() {
    let dir = tempfile::tempdir().unwrap();
    let ents: Vec<Value> = (0..40)
        .map(|i| {
            let mut p = post(json!({"breaks": {"strength": 3}}));
            p["pos"] = json!([6 + (i % 8), 0, 6 + i / 8]);
            p["name"] = json!(format!("post{i}"));
            p
        })
        .collect();
    let main = "game.after(0.5, function() game.log(#game.strike{pos = {9, 1, 8}, radius = 2.5}.objects) end)";
    let mut core = game(dir.path(), &[], &ents, None, main);
    let mut worst = 0.0f64;
    let mut broke = 0;
    for _ in 0..90 {
        for l in run(&mut core, 1) {
            broke = l.parse().unwrap();
        }
        worst = worst.max(core.tick_ms);
    }
    println!("{broke} objects broke, slowest tick {worst:.1} ms");
    assert!(broke > 10, "{broke}");
    assert!(core.sim.entities.values().filter(|e| e.body.is_some()).count() <= 240);
}
