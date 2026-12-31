//! Scripts running on a real game server core (no sockets).

use std::path::Path;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules, check};
use voxel_sim::EntityId;

fn project(root: &Path) -> (String, Vec<(String, Vec<u8>)>) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let place = |s: &mut Session, v: serde_json::Value| {
        s.entity_place(&serde_json::from_value(v).unwrap()).unwrap();
    };
    place(&mut s, json!({"kind": "spawn", "pos": [0, 0, 0]}));
    place(
        &mut s,
        json!({"kind": "trigger", "name": "goal", "pos": [10, 0, 0], "size": [2, 2, 2], "script": "goal",
               "props": {"value": 5}}),
    );
    let mut intro = voxel_cutscene::example(glam::DVec3::new(0.0, 5.0, -10.0), glam::DVec3::ZERO);
    intro.keys[1].t = 1.0;
    intro.captions.clear();
    s.cutscene_save("intro", &intro).unwrap();
    let mut hud = voxel_ui::example();
    let b = hud.add(voxel_ui::Kind::Button);
    hud.elements[b].id = "ok".into();
    s.ui_save("hud", &hud).unwrap();
    s.snapshot_files().unwrap()
}

fn scripts(list: &[(&str, &str)]) -> Vec<Script> {
    list.iter()
        .map(|(n, s)| Script {
            name: n.to_string(),
            source: s.to_string(),
        })
        .collect()
}

fn server(dir: &Path, list: &[(&str, &str)]) -> ServerCore {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let (world, files) = project(&dir.join("src"));
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    core.rules = Some(Box::new(ScriptRules::new(scripts(list)).unwrap()));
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

fn player(core: &ServerCore, client: u64) -> EntityId {
    core.clients[&client].entity
}

const MAIN: &str = r#"
local count = 0
game.on("join", function(p, name)
    game.hud(p, "hello " .. name)
    game.log("joined", name, p)
end)
game.every(1, function()
    count += 1
    game.log("second", count)
end)
game.after(0.5, function() game.log("half", game.time()) end)
local r = {}
for i = 1, 5 do r[i] = math.random(100) end
game.log("random", table.concat(r, ","))
"#;

const GOAL: &str = r#"
local Goal = {}
function Goal.init(self)
    self.hits = 0
end
function Goal.enter(self, who)
    self.hits += 1
    local points = (game.prop(who, "points") or 0) + game.prop(self.id, "value")
    game.set_prop(who, "points", points)
    game.hud(who, "points " .. points)
    local id = game.spawn{kind = "coin", pos = {x = 0, y = 1, z = 0}, script = "spinner"}
    game.dig({x = 10, y = -0.5, z = 0}, 1)
end
return Goal
"#;

const SPINNER: &str = r#"
local S = {}
function S.tick(self, dt)
    local e = game.entity(self.id)
    game.move(self.id, e.pos, e.yaw + 90 * dt)
end
return S
"#;

#[test]
fn events_timers_behaviours_and_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(dir.path(), &[("main", MAIN), ("goal", GOAL), ("spinner", SPINNER)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..31 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    let p = player(&core, 1);
    assert_eq!(core.clients[&1].hud.as_deref(), Some("hello ann"));
    assert!(info.iter().any(|l| l == &format!("[main] joined ann {}", p.0)), "{info:?}");
    assert!(info.iter().any(|l| l == "[main] half 0.5"), "{info:?}");
    assert!(info.iter().any(|l| l == "[main] second 1"), "{info:?}");
    let random = info.iter().find(|l| l.starts_with("[main] random")).unwrap().clone();

    // The same scripts give the same random numbers.
    let dir2 = tempfile::tempdir().unwrap();
    let mut core2 = server(dir2.path(), &[("main", MAIN)]);
    core2.tick();
    let (info2, _) = logs(&mut core2);
    assert!(info2.contains(&random), "{info2:?} vs {random}");

    // Walk into the goal (teleport next to it, then a tick of falling).
    let ground = core.session.voxel_get(&[[10.0, -0.5, 0.0]]).unwrap()[0].solid;
    assert!(ground);
    let tp = r#"game.move(game.players()[1], {x = 10, y = 0, z = 0})"#;
    let mut extra = scripts(&[("main", MAIN), ("goal", GOAL), ("spinner", SPINNER), ("tp", tp)]);
    extra.sort_by(|a, b| a.name.cmp(&b.name));
    core.rules = Some(Box::new(ScriptRules::new(extra).unwrap()));
    for _ in 0..3 {
        core.tick();
    }
    let (_, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    let e = &core.sim.entities[&p];
    assert_eq!(e.props.get("points"), Some(&json!(5)), "{:?}", e.props);
    assert_eq!(core.clients[&1].hud.as_deref(), Some("points 5"));
    let coin = core.sim.entities.values().find(|e| e.kind == "coin").expect("coin spawned");
    let yaw0 = coin.yaw;
    let coin = coin.id;
    core.tick();
    assert!(core.sim.entities[&coin].yaw > yaw0, "the spinner behaviour turns the coin");
    assert!(
        !core.session.voxel_get(&[[10.0, -0.5, 0.0]]).unwrap()[0].solid,
        "the goal dug a hole"
    );
}

#[test]
fn errors_name_the_script_and_line_and_loops_stop() {
    let dir = tempfile::tempdir().unwrap();
    let bad = "game.on(\"tick\", function()\n  local x = nil\n  x.y = 1\nend)\n";
    let lp = "game.on(\"join\", function() while true do end end)";
    let spawn = "game.on(\"join\", function() game.spawn{pos = {0, 0, 0}} end)";
    let fine = "game.on(\"tick\", function() game.set_prop(game.players()[1], \"ok\", true) end)";
    let mut core = server(
        dir.path(),
        &[("bad", bad), ("fine", fine), ("goal", "return {}"), ("loop", lp), ("spawn", spawn)],
    );
    core.connect(1, VERSION, "ann", true).unwrap();
    let t0 = std::time::Instant::now();
    for _ in 0..10 {
        core.tick();
    }
    assert!(t0.elapsed().as_secs_f64() < 2.0, "the endless loop was stopped");
    let (info, err) = logs(&mut core);
    assert!(err.iter().any(|e| e.starts_with("scripts/bad.luau:3:")), "{err:?}");
    assert_eq!(
        info.iter()
            .filter(|e| e.contains("loop.luau ran longer than") && e.contains("cut short"))
            .count(),
        1,
        "one slow call is cut short with a warning, not an error: {info:?}"
    );
    assert!(
        err.iter()
            .any(|e| e.contains("scripts/spawn.luau:1") && e.contains("kind is required")),
        "{err:?}"
    );
    assert!(err.iter().any(|e| e.contains("hiding it")), "repeated errors are hidden: {err:?}");
    assert!(err.len() < 12, "{err:?}");
    let p = player(&core, 1);
    assert_eq!(
        core.sim.entities[&p].props.get("ok"),
        Some(&json!(true)),
        "other scripts keep running"
    );
}

#[test]
fn sandbox_require_and_check() {
    let dir = tempfile::tempdir().unwrap();
    let util = "local M = {}\nfunction M.twice(x) return x * 2 end\nreturn M";
    let main = r#"
local util = require("util")
game.log("twice", util.twice(21))
game.log("os", tostring(os), "getfenv", tostring(getfenv))
leak = 1
"#;
    let other = "game.log(\"leak\", tostring(leak))";
    let big = "local big = string.rep(\"x\", 80 * 1024 * 1024)";
    let cyc_a = "return require(\"cyc_b\")";
    let cyc_b = "return require(\"cyc_a\")";
    let mut core = server(
        dir.path(),
        &[
            ("big", big),
            ("cyc_a", cyc_a),
            ("cyc_b", cyc_b),
            ("main", main),
            ("other", other),
            ("util", util),
        ],
    );
    core.tick();
    let (info, err) = logs(&mut core);
    assert!(info.contains(&"[main] twice 42".to_string()), "{info:?}");
    assert!(info.contains(&"[main] os nil getfenv nil".to_string()), "{info:?}");
    assert!(info.contains(&"[other] leak nil".to_string()), "globals are per script: {info:?}");
    assert!(err.iter().any(|e| e.contains("require loop")), "{err:?}");
    assert!(err.iter().any(|e| e.contains("more than 64 MB")), "{err:?}");

    let problems = check(&scripts(&[
        ("a", "local x = = 1"),
        ("b", "game.spwan{}\ngame.on(\"jion\", print)\nlocal t = game.time()"),
        ("c", "return {}"),
    ]));
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert_eq!((problems[0].script.as_str(), problems[0].line), ("a", Some(1)));
    assert!(problems[1].message.contains("game.spwan"));
    assert_eq!(problems[2].line, Some(2));
}

#[test]
fn animation_and_every_game_function_is_reachable() {
    let dir = tempfile::tempdir().unwrap();
    // Every listed function is callable from scripts (no missing wrapper).
    let names: Vec<String> = voxel_script::GAME_FUNCTIONS.iter().map(|f| format!("\"{f}\"")).collect();
    let all = format!(
        "for _, f in {{{}}} do if type(game[f]) ~= \"function\" then game.log(\"missing\", f) end end",
        names.join(", ")
    );
    let anim = r#"
game.on("join", function(p)
    local e = game.entity(p)
    game.log("rig", e.rig, e.clip)
    game.play(p, "jump")
    game.log("clip", game.entity(p).clip)
    local ok, err = pcall(game.play, p, "dance")
    game.log("bad", tostring(err))
    local npc = game.spawn{kind = "npc", pos = {x = 3, y = 0, z = 0}, rig = "player"}
    game.play(npc, "walk")
    local cut = game.spawn{kind = "npc", name = "cut", pos = {x = 4, y = 0, z = 0}, rig = "player"}
    game.play(cut, "walk", {over = "torso", once = true, fade = 0.2})
    game.log("part", tostring(select(2, pcall(game.play, cut, "walk", {over = "wing"}))))
    game.log("option", tostring(select(2, pcall(game.play, cut, "walk", {loop = true}))))
end)
"#;
    let mut core = server(dir.path(), &[("all", &all), ("anim", anim), ("goal", "return {}")]);
    core.connect(1, VERSION, "ann", true).unwrap();
    core.tick();
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(!info.iter().any(|l| l.contains("missing")), "{info:?}");
    assert!(info.iter().any(|l| l == "[anim] rig player nil"), "{info:?}");
    assert!(info.iter().any(|l| l == "[anim] clip jump"), "{info:?}");
    assert!(info.iter().any(|l| l.contains("has no clip 'dance'")), "{info:?}");
    let p = player(&core, 1);
    let a = core.sim.entities[&p].anim.clone().unwrap();
    assert_eq!(a.clip, "jump");
    let npc = core.sim.entities.values().find(|e| e.kind == "npc").unwrap();
    assert_eq!(npc.rig.as_deref(), Some("player"));
    assert_eq!(npc.anim.as_ref().unwrap().clip, "walk");
    assert!(info.iter().any(|l| l.contains("has no part 'wing'")), "{info:?}");
    assert!(info.iter().any(|l| l.contains("no option 'loop'")), "{info:?}");
    // `once` ends by itself; the others go on.
    let clip = |core: &ServerCore| {
        let e = core.sim.entities.values().find(|e| e.name == "cut").unwrap();
        e.anim.clone()
    };
    let a = clip(&core).unwrap();
    assert_eq!((a.over.as_deref(), a.fade), (Some("torso"), Some(0.2)));
    let left = a.until.unwrap() - core.sim.tick;
    for _ in 0..left - 1 {
        core.tick();
    }
    assert!(clip(&core).is_some());
    core.tick();
    assert!(clip(&core).is_none());
    assert!(core.sim.entities[&p].anim.is_some());
}

#[test]
fn sounds_reach_players_and_bad_names_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let s = r#"
game.on("join", function(p)
    game.sound("coin", {x = 1, y = 0, z = 0}, 0.5)
    game.sound_to(p, "beep")
    game.sound("goal", {x = 900, y = 0, z = 0})
    local ok, err = pcall(game.sound, "nope", nil)
    game.log("bad", tostring(err))
end)
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("s", s)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..3 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l.contains("no sound 'nope'")), "{info:?}");
    let sounds: Vec<voxel_net::proto::SoundCue> = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            voxel_net::proto::ServerMsg::State(s) => Some(s.sounds),
            _ => None,
        })
        .flatten()
        .collect();
    let names: Vec<&str> = sounds.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["coin", "beep"], "the far one is not sent: {sounds:?}");
    assert_eq!(sounds[0].volume, 0.5);
    assert!(sounds[1].pos.is_none());
}

#[test]
fn effects_reach_players_and_bad_names_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let s = r#"
game.on("join", function(p)
    game.effect("sparks", {x = 1, y = 2, z = 0}, {x = 0, y = 0, z = 1})
    game.effect("dust", {x = 0, y = 0, z = 1}, nil, "sand")
    game.effect("smoke", {x = 900, y = 0, z = 0})
    local ok, err = pcall(game.effect, "nope", {x = 0, y = 0, z = 0})
    game.log("bad", tostring(err))
end)
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("s", s)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..3 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l.contains("no effect 'nope'")), "{info:?}");
    let fx: Vec<voxel_net::proto::EffectCue> = core
        .take_outgoing()
        .into_iter()
        .filter_map(|o| match o.msg {
            voxel_net::proto::ServerMsg::State(s) => Some(s.effects),
            _ => None,
        })
        .flatten()
        .collect();
    let names: Vec<&str> = fx.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["sparks", "dust"], "the far one is not sent: {fx:?}");
    assert_eq!(fx[0].dir, Some([0.0, 0.0, 1.0]));
    assert_eq!(fx[1].material.as_deref(), Some("sand"));
}

#[test]
fn characters_walk_where_scripts_send_them() {
    let dir = tempfile::tempdir().unwrap();
    let guard = r#"
local Guard = {}
function Guard.arrive(self)
    game.log("arrived", self.name)
    game.follow(self.id, game.players()[1], 2)
end
return Guard
"#;
    let s = r#"
game.on("join", function(p)
    local path = game.path({x = 0, y = 0, z = 0}, {x = 6, y = 0, z = 0})
    game.log("path", path.complete, #path.points, math.floor(path.length))
    local guard = game.spawn{kind = "npc", name = "guard", pos = {x = -4, y = 0, z = 3}, rig = "player", script = "guard"}
    game.log("sent", game.walk_to(guard, {x = 2, y = 0, z = 3}))
    game.log("walking", game.walking(guard))
    game.log("sees", game.can_see(p, guard), game.can_see({x = 0, y = 1, z = 0}, {x = 0, y = -5, z = 0}))
    local ok, err = pcall(game.walk_to, p, {x = 1, y = 0, z = 0})
    game.log("bad", tostring(err))
end)
game.on("arrive", function(e) game.log("on arrive", e) end)
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("s", s), ("guard", guard)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..200 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l == "[s] path true 2 6"), "{info:?}");
    assert!(info.iter().any(|l| l == "[s] sent true"), "{info:?}");
    assert!(info.iter().any(|l| l == "[s] walking true"), "{info:?}");
    assert!(info.iter().any(|l| l == "[s] sees true false"), "{info:?}");
    assert!(info.iter().any(|l| l.contains("players walk with their own controls")), "{info:?}");
    assert!(info.iter().any(|l| l == "[guard] arrived guard"), "{info:?}");
    assert!(info.iter().any(|l| l.starts_with("[s] on arrive")), "{info:?}");
    let g = core.sim.entities.values().find(|e| e.name == "guard").unwrap();
    let p = core.sim.entities[&player(&core, 1)].pos();
    assert!((g.pos() - p).length() < 2.2, "followed the player: {:?} vs {p}", g.pos);
}

#[test]
fn background_searches_walk_later_and_say_when_there_is_no_way() {
    let dir = tempfile::tempdir().unwrap();
    let s = r#"
local near, far
game.on("join", function(p)
    local t0 = game.clock()
    near = game.spawn{kind = "npc", name = "near", pos = {x = -4, y = 0, z = 3}}
    far = game.spawn{kind = "npc", name = "far", pos = {x = 4, y = 0, z = 3}}
    game.set_path_budget(50)
    game.log("budget", game.path_budget())
    game.log("sent", game.walk_to(near, {x = 2, y = 0, z = 3}, {later = true}))
    game.log("searching", game.walking(near))
    game.log("far", game.walk_to(far, {x = 40, y = 0, z = 3}, {later = true, max_nodes = 30, whole = true}))
    game.log("body", game.path({x = 0, y = 0, z = 0}, {x = 3, y = 0, z = 0}, {body = near}).complete)
    game.log("clock", game.clock() >= t0)
end)
game.on("arrive", function(e) game.log("arrive", game.entity(e).name) end)
game.on("no_way", function(e) game.log("no way", game.entity(e).name, game.walking(e)) end)
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("s", s)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..200 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    for want in [
        "[s] budget 50",
        "[s] sent true",
        "[s] searching true",
        "[s] far true",
        "[s] body true",
        "[s] clock true",
        "[s] arrive near",
        "[s] no way far false",
    ] {
        assert!(info.iter().any(|l| l == want), "{want}: {info:?}");
    }
    let f = core.sim.entities.values().find(|e| e.name == "far").unwrap();
    assert!((f.pos().x - 4.0).abs() < 0.1, "stayed: {:?}", f.pos);
}

#[test]
fn cutscenes_play_for_players_and_end_by_themselves() {
    let dir = tempfile::tempdir().unwrap();
    let s = r#"
game.on("join", function(p)
    game.log("seconds", game.cutscene(p, "intro"))
    local ok, err = pcall(game.cutscene, nil, "nope")
    game.log("bad", tostring(err))
end)
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("s", s)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    let mut seen = Vec::new();
    for _ in 0..45 {
        core.tick();
        for o in core.take_outgoing() {
            if let voxel_net::proto::ServerMsg::State(st) = o.msg {
                seen.push(st.cutscene.map(|c| (c.name, c.seconds)));
            }
        }
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l == "[s] seconds 1"), "{info:?}");
    assert!(info.iter().any(|l| l.contains("no cutscene 'nope'")), "{info:?}");
    assert_eq!(seen.first().cloned().flatten(), Some(("intro".to_string(), 1.0)));
    assert_eq!(seen.last().cloned().flatten(), None, "ended after a second");
}

#[test]
fn runtime_errors_show_the_event_the_trace_and_count_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"local function award(who)
  local e = game.entity(999)
  return e.pos
end
game.on("join", function(p, name)
  award(p)
end)
for i = 1, 3 do
  game.on("tick", function(dt) game.hud(nil, "x") end)
end
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("main", main)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    core.tick();
    core.tick();
    let (_, err) = logs(&mut core);
    let p = player(&core, 1).0;
    let join = err
        .iter()
        .find(|e| e.starts_with("scripts/main.luau:3: attempt to index nil with 'pos'"))
        .unwrap_or_else(|| panic!("{err:#?}"));
    assert!(
        join.contains(&format!(
            "\n  while handling 'join' of player 'ann' with ({p} (player 'ann'), \"ann\")"
        )),
        "{join}"
    );
    assert!(join.contains("\n  line 3: return e.pos"), "{join}");
    assert!(join.contains("\n  hint: something is nil where a table was expected"), "{join}");
    assert!(
        join.contains(
            "\n  traceback (game scripts, innermost first):\n    scripts/main.luau:3 in function 'award'\n    scripts/main.luau:6 in a function"
        ),
        "{join}"
    );
    // Three handlers fail the same way each tick: one line per tick.
    let hud: Vec<&String> = err.iter().filter(|e| e.contains("game.hud")).collect();
    assert!(!hud.is_empty() && hud.len() <= 3, "one line per tick: {err:#?}");
    for h in hud {
        assert!(
            h.starts_with(
                "scripts/main.luau:9: game.hud: argument 1 should be a number, but it is nil (3 times this tick)\n  while handling 'tick' with (0.033)\n  line 9: game.on(\"tick\", function(dt) game.hud(nil, \"x\") end)"
            ),
            "{h}"
        );
    }
}

#[test]
fn good_scripts_and_the_reference_examples_have_no_problems() {
    let p = check(&scripts(&[("goal", GOAL), ("main", MAIN), ("spinner", SPINNER)]));
    assert!(p.is_empty(), "{p:#?}");
    let blocks = voxel_script::API_DOC.split("```lua").skip(1);
    let mut n = 0;
    for b in blocks {
        let src = b.split("```").next().unwrap();
        let p = check(&scripts(&[("example", src)]));
        assert!(p.is_empty(), "{src}\n{p:#?}");
        n += 1;
    }
    assert!(n >= 3);
}

#[test]
fn screens_show_values_and_buttons_reach_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let s = r#"
game.on("join", function(p)
    game.ui(p, "hud")
    game.ui_set(p, "score", 10)
    game.ui_set(nil, "message", "Go!")
    local ok, err = pcall(game.ui, p, "nope")
    game.log("bad", tostring(err))
end)
game.on("ui_click", function(p, button, screen)
    game.log("clicked", button, screen)
    game.ui_set(p, "message", nil)
end)
"#;
    let mut core = server(dir.path(), &[("goal", "return {}"), ("s", s)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    let mut uis = Vec::new();
    let take = |core: &mut voxel_net::core::ServerCore, uis: &mut Vec<Option<voxel_net::proto::UiState>>| {
        for o in core.take_outgoing() {
            if let voxel_net::proto::ServerMsg::State(st) = o.msg {
                uis.push(st.ui);
            }
        }
    };
    for _ in 0..4 {
        core.tick();
        take(&mut core, &mut uis);
    }
    let first = uis.iter().flatten().next().cloned().expect("a screen was sent");
    assert_eq!(first.screen.as_deref(), Some("hud"));
    assert_eq!(first.values["score"], serde_json::json!(10));
    assert_eq!(first.values["message"], serde_json::json!("Go!"));
    assert_eq!(uis.iter().flatten().count(), 1, "sent once, only when it changes");
    core.handle(
        1,
        voxel_net::proto::ClientMsg::UiClick {
            element: "nope".into(),
            right: false,
            shift: false,
        },
    );
    core.handle(
        1,
        voxel_net::proto::ClientMsg::UiClick {
            element: "ok".into(),
            right: false,
            shift: false,
        },
    );
    for _ in 0..3 {
        core.tick();
        take(&mut core, &mut uis);
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l.contains("no screen 'nope'")), "{info:?}");
    assert_eq!(
        info.iter().filter(|l| l.starts_with("[s] clicked")).collect::<Vec<_>>(),
        ["[s] clicked ok hud"]
    );
    let last = uis.iter().flatten().last().unwrap();
    assert!(!last.values.contains_key("message"));
}

/// A script with a `-- world:` line starts only in the worlds it names;
/// without the line it starts everywhere, as scripts always did. An
/// entity that uses a script runs it whatever the line says.
#[test]
fn scripts_for_other_worlds_do_not_start_in_this_one() {
    assert_eq!(
        voxel_script::worlds("-- Coins.\n--\n-- world: arena, lobby\nlocal x = 1"),
        Some(vec!["arena".into(), "lobby".into()])
    );
    assert_eq!(voxel_script::worlds("-- world: none\n"), Some(vec![]));
    assert_eq!(voxel_script::worlds("-- just a script\ngame.log('hi')"), None);
    // Only the comment lines at the top count, not text further down.
    assert_eq!(voxel_script::worlds("local a = 1\n-- world: arena"), None);
    assert!(voxel_script::starts_in("-- world: arena, lvl", "lvl"));
    assert!(!voxel_script::starts_in("-- world: arena", "lvl"));
    assert!(voxel_script::starts_in("game.log('hi')", "lvl"));

    let dir = tempfile::tempdir().unwrap();
    // The test world is called "lvl".
    let mut core = server(
        dir.path(),
        &[
            ("anywhere", "game.log('started')"),
            ("here", "-- world: lvl\ngame.log('started')"),
            (
                "elsewhere",
                "-- The arena's rules.\n-- world: arena\ngame.log('started')\ngame.on('tick', function() error('ran in the wrong world') end)",
            ),
            // Named by the goal trigger: it runs although its line says none.
            (
                "goal",
                "-- world: none\ngame.log('started')\nreturn { init = function(self) game.log('goal ready') end }",
            ),
            ("unused", "-- world: none\ngame.log('started')"),
        ],
    );
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..3 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    let started: Vec<&str> = info.iter().filter_map(|l| l.strip_suffix(" started")).collect();
    assert_eq!(started, ["[anywhere]", "[here]", "[goal]"], "{info:?}");
    assert!(info.iter().any(|l| l == "[goal] goal ready"), "{info:?}");
    // The log says what was left out, and why.
    let note = info.iter().find(|l| l.starts_with("not started in world 'lvl'")).expect("a note");
    assert!(note.ends_with(": elsewhere, unused"), "{note}");
}

/// Scripts hear of the moments of a clip on the tick they are reached: a
/// held clip holds them, and one at the very end of a clip still counts.
#[test]
fn scripts_hear_the_moments_of_a_clip() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("clip_event", function(id, name, part, clip)
    game.log(game.entity(id).name, name, tostring(part), clip, game.tick() - start)
end)
game.on("join", function(p)
    start = game.tick()
    local function npc(name)
        return game.spawn{kind = "npc", name = name, pos = {x = 3, y = 0, z = 0}, rig = "one"}
    end
    game.play(npc("plain"), "blow", {once = true})
    game.play(npc("fast"), "blow", {once = true, speed = 2})
    game.play(npc("late"), "blow", {once = true, from = 0.6})
    game.play(npc("still"), "blow", {once = true, from = 0.3, speed = 0})
end)
"#;
    let mut core = server(dir.path(), &[("main", main), ("goal", "return {}")]);
    let mut rig = (*core.session.rig_shared("player").unwrap()).clone();
    let kata =
        voxel_kata::parse("body human\nat 0: arm_r swing=0\nat 1: arm_r swing=90\nevent 0 begin\nevent 0.5 hit hand_r\nevent 1.0 done\n")
            .unwrap();
    let (blow, _) = voxel_anim::kata::clip(&rig, &kata, false);
    rig.clips.insert("blow".into(), blow);
    core.session.rig_save("one", &rig).unwrap();
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..70 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    let of = |who: &str| -> Vec<(String, i64)> {
        info.iter()
            .filter_map(|l| l.strip_prefix(&format!("[main] {who} ")))
            .map(|l| {
                let (what, tick) = l.rsplit_once(' ').unwrap();
                (what.to_string(), tick.parse::<f64>().unwrap() as i64)
            })
            .collect()
    };
    let near = |who: &str, want: &[(&str, i64)]| {
        let got = of(who);
        assert_eq!(got.len(), want.len(), "{who}: {info:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(g.0 == w.0 && (g.1 - w.1).abs() <= 1, "{who}: {got:?}");
        }
    };
    near("plain", &[("begin nil blow", 0), ("hit hand_r blow", 15), ("done nil blow", 30)]);
    near("fast", &[("begin nil blow", 0), ("hit hand_r blow", 8), ("done nil blow", 15)]);
    near("late", &[("done nil blow", 12)]);
    near("still", &[]);
}

/// Dev team issue #152: a clip of one second held at 0.3 s for ten ticks
/// ends ten ticks later and shows the same pose meanwhile; `speed` and
/// `from` change how long it takes.
#[test]
fn clips_are_held_slowed_and_started_inside() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
local function npc(name)
    return game.spawn{kind = "npc", name = name, pos = {x = 3, y = 0, z = 0}, rig = "one"}
end
game.on("join", function(p)
    local held = npc("held")
    game.play(held, "blow", {once = true})
    game.after(0.3, function() game.log("hold", tostring(game.play_speed(held, 0))) end)
    game.after(0.3 + 10 / 30, function()
        local e = game.entity(held)
        game.log("was", string.format("%.2f", e.clip_time), e.clip_speed)
        game.play_speed(held, 1)
    end)
    game.play(npc("slow"), "blow", {once = true, speed = 0.5})
    game.play(npc("late"), "blow", {once = true, from = 0.6, speed = 2})
    game.play(npc("still"), "blow", {once = true, from = 0.5, speed = 0})
    game.log("none", tostring(game.play_speed(p, 0)))
    for _, o in ipairs{{speed = -1}, {speed = "slow"}, {from = 2}, {from = -1}} do
        game.log("bad", select(2, pcall(game.play, held, "blow", o)))
    end
    game.log("bad", select(2, pcall(game.play_speed, held, 1e9)))
    game.log("bad", select(2, pcall(game.play_speed, 9999, 1)))
end)
"#;
    let mut core = server(dir.path(), &[("main", main), ("goal", "return {}")]);
    let mut rig = (*core.session.rig_shared("player").unwrap()).clone();
    let mut blow = rig.clips["run"].clone();
    let k = 1.0 / blow.length;
    for key in blow.tracks.values_mut().flatten() {
        key.t *= k;
    }
    (blow.length, blow.looping, blow.speed) = (1.0, false, None);
    rig.clips.insert("blow".into(), blow);
    core.session.rig_save("one", &rig).unwrap();
    core.connect(1, VERSION, "ann", true).unwrap();
    let find = |core: &ServerCore, name: &str| core.sim.entities.values().find(|e| e.name == name).unwrap().clone();
    core.tick();
    let start = find(&core, "held").anim.unwrap().start;
    let mut gone = std::collections::BTreeMap::new();
    let mut poses = Vec::new();
    for _ in 0..70 {
        core.tick();
        let now = core.sim.tick - start;
        for n in ["held", "slow", "late", "still"] {
            let e = find(&core, n);
            if e.anim.is_none() {
                gone.entry(n).or_insert(now);
            }
        }
        let e = find(&core, "held");
        if let Some(a) = &e.anim {
            // As play_view draws it.
            let f = voxel_api::session::figures::Figure {
                own: None,
                id: 0,
                acting: None,
                drawn: None,
                colours: None,
                scale: 1.0,
                pos: glam::DVec3::from_array(e.pos),
                yaw: e.yaw,
                rot: None,
                model: None,
                rig: e.rig.as_deref(),
                clip: Some(voxel_api::session::figures::playing(a)),
                motion: voxel_api::session::figures::STILL,
                attached: &[],
                collapse: None,
            };
            let t = core.sim.tick as f64 * voxel_sim::DT;
            poses.push((a.speed(), format!("{:?}", core.session.scene(&[f], t).0)));
        }
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l == "[main] hold true"), "{info:?}");
    assert!(
        info.iter().any(|l| l == "[main] was 0.30 0.0" || l == "[main] was 0.30 0"),
        "{info:?}"
    );
    assert!(info.iter().any(|l| l == "[main] none false"), "{info:?}");
    assert_eq!(info.iter().filter(|l| l.starts_with("[main] bad")).count(), 6, "{info:?}");
    assert!(info.iter().any(|l| l.contains("1.00 seconds long")), "{info:?}");
    assert_eq!(gone.get("held"), Some(&40), "{gone:?}");
    assert_eq!(gone.get("slow"), Some(&60), "{gone:?}");
    assert_eq!(gone.get("late"), Some(&6), "{gone:?}");
    assert_eq!(gone.get("still"), None);
    let held: Vec<_> = poses.iter().filter(|p| p.0 == 0.0).map(|p| &p.1).collect();
    assert_eq!(held.len(), 10);
    assert!(held.iter().all(|p| *p == held[0]) && held[0].len() > 10);
    let moving: std::collections::BTreeSet<_> = poses.iter().map(|p| &p.1).collect();
    assert!(moving.len() > 25, "{}", moving.len());
}
