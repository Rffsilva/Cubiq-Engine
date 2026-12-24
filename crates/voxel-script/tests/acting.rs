//! `game.reach`, `game.look_at` and `game.feet` on a real game server
//! (dev team issue #184, item 4).

use std::path::Path;

use glam::DVec3;
use serde_json::json;
use voxel_anim::{Clip, Key};
use voxel_api::session::act::{Actor, Cast, SimCast, act};
use voxel_api::session::clay;
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};
use voxel_sim::DT;

/// Looks along +x; every leg has a joint and a paw.
const CAT: &str = "model cat
output OUT
color a #c08040
part body at=0,0.24,0
  tube -0.13,0,0 0.13,0,0 r=0.06 color=a
part head on body at=0.17,0.07,0
  ball size=0.12 color=a
part leg_fr on body at=0.13,-0.02,0.05
  tube 0,0,0 0,-0.1,0 r=0.02 color=a
part shin_fr on leg_fr at=0,-0.1,0
  tube 0,0,0 0,-0.1,0 r=0.018 color=a
part paw_fr on shin_fr at=0,-0.1,0
  ball size=0.04 color=a
part leg_fl on body at=0.13,-0.02,-0.05
  tube 0,0,0 0,-0.1,0 r=0.02 color=a
part shin_fl on leg_fl at=0,-0.1,0
  tube 0,0,0 0,-0.1,0 r=0.018 color=a
part paw_fl on shin_fl at=0,-0.1,0
  ball size=0.04 color=a
part leg_br on body at=-0.13,-0.02,0.05
  tube 0,0,0 0,-0.1,0 r=0.02 color=a
part shin_br on leg_br at=0,-0.1,0
  tube 0,0,0 0,-0.1,0 r=0.018 color=a
part paw_br on shin_br at=0,-0.1,0
  ball size=0.04 color=a
part leg_bl on body at=-0.13,-0.02,-0.05
  tube 0,0,0 0,-0.1,0 r=0.02 color=a
part shin_bl on leg_bl at=0,-0.1,0
  tube 0,0,0 0,-0.1,0 r=0.018 color=a
part paw_bl on shin_bl at=0,-0.1,0
  ball size=0.04 color=a";

/// Radius and height of the mug.
const MUG: (f64, f64) = (0.04, 0.1);

fn server(dir: &Path, main: &str, out: &str) -> ServerCore {
    let root = dir.join("src");
    std::fs::create_dir_all(&root).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(root) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let mut make = |name: &str, text: &str| {
        let b = clay::build(&text.replace("OUT", out), Default::default(), true).unwrap();
        s.clay_save(name, &b, 16, true).unwrap();
    };
    make("cat", CAT);
    make("mug", &format!("model mug\noutput OUT\ncyl r={} height={}", MUG.0, MUG.1));
    let mut rig = s.rig_get("cat").unwrap();
    let key = |t: f64, z: f64| Key {
        t,
        rot: [0.0, 0.0, z],
        pos: [0.0; 3],
        ease: Default::default(),
    };
    let mut swat = Clip {
        length: 1.0,
        looping: false,
        tracks: Default::default(),
        events: serde_json::from_value(json!([{"t": 0.4, "name": "hit", "part": "paw_fr"}])).unwrap(),
        speed: None,
    };
    swat.tracks
        .insert("leg_fr".into(), vec![key(0.0, 0.0), key(0.4, 80.0), key(1.0, 0.0)]);
    swat.tracks
        .insert("shin_fr".into(), vec![key(0.0, 0.0), key(0.2, 60.0), key(0.4, 10.0), key(1.0, 0.0)]);
    rig.clips.insert("swat".into(), swat);
    s.rig_save("cat", &rig).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    let list = vec![Script {
        name: "main".into(),
        source: main.into(),
    }];
    core.rules = Some(Box::new(ScriptRules::new(list).unwrap()));
    core.connect(1, VERSION, "ann", true).unwrap();
    core
}

fn logs(core: &mut ServerCore) -> Vec<String> {
    let mut info = Vec::new();
    for l in core.log.drain(..) {
        match l {
            LogLine::Info(s) => {
                if s.starts_with("[main]") {
                    info.push(s)
                }
            }
            LogLine::Error(s) => panic!("{s}"),
        }
    }
    info
}

/// Someone as everyone sees them now.
fn seen(core: &ServerCore, name: &str) -> Actor {
    let t = core.sim.tick as f64 * DT;
    let cast = SimCast::new(&core.session, &core.sim, t);
    let id = core.sim.entities.iter().find(|e| e.1.name == name).unwrap().0.0;
    let mut a = cast.actor(id).unwrap();
    act(&cast, &mut a, t, |_| {});
    a
}

fn joint(core: &ServerCore, who: &str, part: &str) -> DVec3 {
    let a = seen(core, who);
    let i = a.figure.as_ref().unwrap().0.part_index(part).unwrap();
    a.joint(i)
}

/// How far a point is from the side or an end of a standing mug.
fn to_mug(p: DVec3, foot: DVec3) -> f64 {
    let d = p - foot;
    let (side, up) = (d.x.hypot(d.z) - MUG.0, (d.y - MUG.1 / 2.0).abs() - MUG.1 / 2.0);
    if side <= 0.0 && up <= 0.0 {
        side.max(up).abs()
    } else {
        side.max(0.0).hypot(up.max(0.0))
    }
}

/// The studio's check: a mug at five heights and distances, and the gap
/// between paw and mug on the hit is under 1 cm each time; too far is said.
#[test]
fn a_cat_swats_the_mug_that_is_there() {
    // Metres ahead of the cat, up, and to its right.
    const PLACES: [[f64; 3]; 6] = [
        [0.27, 0.0, 0.05],
        [0.33, 0.1, 0.08],
        [0.35, 0.17, 0.02],
        [0.30, 0.28, 0.0],
        [0.24, 0.34, 0.06],
        [0.9, 0.1, 0.0],
    ];
    let main = format!(
        r#"
local places = {{{}}}
game.on("join", function(p)
    local yaw = math.rad(40)
    for i, m in places do
        local at = {{x = 3, y = 0, z = i * 3}}
        local cat = game.spawn{{kind = "cat", name = "cat" .. i, pos = at, yaw = 40, rig = "cat"}}
        local mug = game.spawn{{kind = "mug", name = "mug" .. i, model = "mug", pos = {{
            x = at.x + m[1] * math.cos(yaw) - m[3] * math.sin(yaw),
            y = m[2],
            z = at.z + m[1] * math.sin(yaw) + m[3] * math.cos(yaw)}}}}
        game.play(cat, "swat", {{once = true}})
        local ok, gap = game.reach(cat, "paw_fr", mug)
        game.log(i, tostring(ok), string.format("%.3f", gap))
    end
end)
"#,
        PLACES.map(|p| format!("{{{}, {}, {}}}", p[0], p[1], p[2])).join(", ")
    );
    for out in ["voxels", "smooth"] {
        let dir = tempfile::tempdir().unwrap();
        let mut core = server(dir.path(), &main, out);
        core.tick();
        let start = core
            .sim
            .entities
            .values()
            .find(|e| e.name == "cat1")
            .unwrap()
            .anim
            .as_ref()
            .unwrap()
            .start;
        let before: Vec<DVec3> = (1..=6).map(|i| joint(&core, &format!("cat{i}"), "paw_fr")).collect();
        while core.sim.tick < start + 12 {
            core.tick();
        }
        let rig = core.session.rig_shared("cat").unwrap();
        let paw = rig.part_index("paw_fr").unwrap();
        let tip = core.session.part_end(&rig, paw).unwrap();
        assert!((0.015..0.03).contains(&tip.length()), "{out}: {tip}");
        let info = logs(&mut core);
        for (i, before) in (1..=6).zip(before) {
            let foot = seen(&core, &format!("mug{i}")).pos;
            let gap = to_mug(seen(&core, &format!("cat{i}")).on_joint(paw, tip), foot);
            println!("{out} {i}: {gap:.4} {}", info[i - 1]);
            if i < 6 {
                // Voxels of its size make a mug that is up to one of them
                // rounder or squarer than the text.
                assert!(gap < 0.01, "{out} mug {i}: {gap}");
                assert_eq!(info[i - 1], format!("[main] {i} true 0.000"));
            } else {
                let said: f64 = info[i - 1].strip_prefix("[main] 6 false ").unwrap().parse().unwrap();
                assert!(said > 0.4 && (said - gap).abs() < 0.03, "{said} {gap}");
            }
            assert!(before.distance(joint(&core, &format!("cat{i}"), "paw_fr")) > 0.05);
        }
        // Then it lets go: at the end the clip is all there is.
        for _ in 0..40 {
            core.tick();
        }
        for i in 1..=6 {
            let e = core.sim.entities.values().find(|e| e.name == format!("cat{i}")).unwrap();
            assert!(
                e.anim.is_none() && e.acting.as_ref().is_none_or(|a| a.reach.is_empty()),
                "{:?}",
                e.acting
            );
        }
    }
}

#[test]
fn a_paw_stays_on_what_moves_and_a_head_looks_at_it() {
    let main = r#"
game.on("join", function(p)
    local cat = game.spawn{kind = "cat", name = "cat", pos = {x = 3, y = 0, z = 0}, rig = "cat"}
    local other = game.spawn{kind = "cat", name = "other", pos = {x = 3, y = 0, z = 2}, yaw = 90, rig = "cat"}
    local mug = game.spawn{kind = "mug", name = "mug", model = "mug", pos = {x = 3.32, y = 0.12, z = 0.05}}
    game.log("on", tostring(game.reach(cat, "paw_fr", mug, {hit = 0.2})))
    game.log("hand", tostring(game.reach(other, "paw_fl", {entity = cat, part = "paw_bl", offset = {0, 0, 0}})))
    game.look_at(cat, "head", mug, {fade = 0.2})
    game.look_at(other, nil, {3, 0.3, -50})
    game.after(1, function() game.move(mug, {x = 3.30, y = 0.2, z = 0.09}) end)
    game.after(2, function()
        game.log("off", tostring(game.reach(cat, "paw_fr", nil)), tostring(game.reach(cat, "paw_fr", nil)))
        game.look_at(cat, "head", nil)
    end)
    for _, f in {
        function() game.reach(cat, "hand", mug) end,
        function() game.reach(cat, "paw_fr", 9999) end,
        function() game.reach(cat, "paw_fr", {entity = other, part = "wing"}) end,
        function() game.reach(cat, "paw_fr", mug, {from = 1, hit = 0.5}) end,
        function() game.reach(cat, "paw_fr", mug, {speed = 1}) end,
        function() game.reach(mug, "paw_fr", cat) end,
        function() game.look_at(cat, "head", mug, {turn = 400}) end,
        function() game.feet(mug) end,
    } do
        game.log("bad", select(2, pcall(f)))
    end
end)
"#;
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(dir.path(), main, "voxels");
    let run = |core: &mut ServerCore, n: usize| (0..n).for_each(|_| core.tick());
    core.tick();
    let straight = DVec3::new(3.13, 0.02, 0.05);
    run(&mut core, 15);
    let paw = |core: &ServerCore| {
        let rig = core.session.rig_shared("cat").unwrap();
        let i = rig.part_index("paw_fr").unwrap();
        seen(core, "cat").on_joint(i, core.session.part_end(&rig, i).unwrap())
    };
    let mug = |core: &ServerCore| seen(core, "mug").pos;
    assert!(to_mug(paw(&core), mug(&core)) < 0.01);
    // Which way the front of a head points, from its neck.
    let front = |core: &ServerCore, who: &str| {
        let a = seen(core, who);
        let i = a.figure.as_ref().unwrap().0.part_index("head").unwrap();
        (a.on_joint(i, DVec3::X) - a.joint(i), a.joint(i))
    };
    let (way, from) = front(&core, "cat");
    let to = mug(&core) + DVec3::Y * MUG.1 / 2.0 - from;
    assert!(way.angle_between(to).to_degrees() < 3.0, "{way} {to}");
    // Straight behind it: not farther round than a neck goes.
    let (way, _) = front(&core, "other");
    assert!(way.angle_between(DVec3::Z).to_degrees() <= 70.5, "{way}");
    run(&mut core, 30);
    assert!(mug(&core).y > 0.19);
    assert!(to_mug(paw(&core), mug(&core)) < 0.011, "{}", to_mug(paw(&core), mug(&core)));
    run(&mut core, 45);
    assert!(joint(&core, "cat", "paw_fr").distance(straight) < 0.002);
    let (way, _) = front(&core, "cat");
    assert!(way.angle_between(DVec3::X).to_degrees() < 0.5);
    let info = logs(&mut core);
    println!("{info:#?}");
    assert_eq!(info[0], "[main] on true");
    assert!(info.contains(&"[main] off true false".to_string()));
    let bad: Vec<_> = info.iter().filter(|l| l.contains("[main] bad")).collect();
    let want = [
        "no part 'hand'",
        "no entity 9999",
        "no part 'wing'",
        "must follow each other",
        "no option 'speed'",
        "has no rig",
        "from 0 to 180",
        "has no feet",
    ];
    assert_eq!(bad.len(), want.len());
    for (b, w) in bad.iter().zip(want) {
        assert!(b.contains(w), "{b}: {w}");
    }
}

#[test]
fn paws_stand_on_the_step_under_them() {
    let main = r#"
game.on("join", function(p)
    game.box({3, 0, -1}, {5, 0.1, 3}, "rock")
    for i, on in {true, false} do
        local cat = game.spawn{kind = "cat", name = "cat" .. i, pos = {x = 2.95, y = 0, z = i - 1}, rig = "cat"}
        game.feet(cat, on)
    end
end)
"#;
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(dir.path(), main, "voxels");
    for _ in 0..10 {
        core.tick();
    }
    let info = logs(&mut core);
    let at = |who: &str, part: &str| joint(&core, who, part);
    println!("{info:?} {} {}", at("cat1", "paw_fr"), at("cat2", "paw_fr"));
    for p in ["paw_fr", "paw_fl"] {
        assert!((at("cat1", p).y - at("cat2", p).y - 0.1).abs() < 0.03, "{p} is up on the step");
    }
    for p in ["paw_br", "paw_bl"] {
        assert!((at("cat1", p).y - at("cat2", p).y).abs() < 0.005, "{p} stays down");
    }
}
