//! Joints, vehicles and limp figures over MCP: tried with physics_test and
//! played by a bot.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const VAN: &str = "model van
color paint #f5b21a
color dark #2b2f38
part body at=0,0.5,0
  box at=0,0,0 size=3.4,1.3,1.8 base color=paint
part wheel_fr on body at=1.1,-0.14,0.78
  cyl 0,0,-0.12 0,0,0.14 r=0.36 color=dark
part wheel_fl on body at=1.1,-0.14,-0.78
  cyl 0,0,-0.14 0,0,0.12 r=0.36 color=dark
part wheel_rr on body at=-1.1,-0.14,0.78
  cyl 0,0,-0.12 0,0,0.14 r=0.36 color=dark
part wheel_rl on body at=-1.1,-0.14,-0.78
  cyl 0,0,-0.14 0,0,0.12 r=0.36 color=dark
";

async fn start(root: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    let flat = json!({"name": "lvl", "generator": "flat", "params": {"height": 0}});
    ok(&mut c, "world_create", flat).await;
    let plank = json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [40, 0, 40], "max": [41, 2, 40.125]}, "material": "bark"}]});
    ok(&mut c, "edit", plank).await;
    let door = json!({"name": "door", "min": [40, 0, 40], "max": [41, 2, 40.125], "overwrite": true});
    ok(&mut c, "prefab_from_region", door).await;
    c
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_door_a_crane_and_a_figure_are_tried() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let door = json!({"kind": "door", "name": "door", "model": "door", "pos": [3, 0, 0], "props": {
        "body": {"mass": 30},
        "joints": {"kind": "hinge", "name": "hinge", "at": [-0.5, 0, 0], "limits": [0, 100], "friction": 2}}});
    let load = json!({"kind": "prop", "name": "load", "model": "door", "pos": [0, 3, 6], "props": {"body": {"mass": 200}}});
    let man = json!({"kind": "npc", "name": "man", "rig": "player", "pos": [-5, 0, 0]});
    let script = "
        local rope = game.joint{kind = 'rope', name = 'cable', a = game.find('load'), at = {0, 5, 6}, to = {0, 9, 6}}
        game.set_joint(rope, {motor = {speed = 1, to = 2}})
        game.set_joint(game.joints(game.find('door'))[1] or 0, {motor = {speed = 60, to = 90}})
        game.limp(game.find('man'), {push = {-3, 1, 0}})
    ";
    let late = format!("game.after(0.5, function() {script} end)");
    let r = ok(
        &mut c,
        "physics_test",
        json!({"things": [door, load, man], "script": late, "seconds": 6, "every": 1}),
    )
    .await;
    println!("{r:#}");
    assert!(r.get("errors").is_none(), "{r}");
    let joint = |n: &str| {
        let list = r["joints"].as_array().unwrap();
        list.iter().find(|j| j["what"].as_str().unwrap().contains(n)).unwrap().clone()
    };
    assert!((joint("hinge")["now"].as_f64().unwrap() - 90.0).abs() < 2.0);
    let cable = joint("cable");
    // It holds the 200 kg, and a little more when it starts to lift.
    let pull = cable["hardest_pull"].as_f64().unwrap();
    assert!((cable["now"].as_f64().unwrap() - 2.0).abs() < 0.05 && pull > 1900.0, "{cable}");
    let words = r["summary"].to_string();
    assert!(words.contains("man went") && words.contains("load went"), "{words}");

    // Mistakes are told where they are.
    let wrong = json!({"things": [{"kind": "prop", "name": "x", "model": "door", "pos": [0, 0, 0], "props": {"body": {"weight": 3}}}], "seconds": 1});
    let r = ok(&mut c, "physics_test", wrong).await;
    assert!(r["errors"].to_string().contains("unknown field `weight`"), "{r}");
    let bad = c
        .call(
            "physics_test",
            json!({"things": [{"kind": "prop", "model": "dor", "pos": [0, 0, 0]}]}),
        )
        .await
        .unwrap();
    assert!(!bad.ok && bad.text.contains("things[0].model"), "{}", bad.text);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bot_drives_a_van_and_knocks_a_man_down() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    ok(
        &mut c,
        "model_write",
        json!({"name": "van", "source": VAN, "detail": 2, "rig": true}),
    )
    .await;
    for e in [
        json!({"kind": "spawn", "pos": [0, 0, 3]}),
        json!({"kind": "car", "name": "van", "rig": "van", "pos": [0, 0, 0], "props": {"vehicle": {"top_speed": 12}}}),
        json!({"kind": "npc", "name": "man", "rig": "player", "pos": [14, 0, 0]}),
    ] {
        ok(&mut c, "entity_place", e).await;
    }
    let main = "
        game.walk_to(game.find('man'), {x = 14, y = 0, z = 0.3})
        game.on('action', function(p) if not game.seat(p) then game.sit(p, game.find('van')) else game.stand(p) end end)
        game.on('run_into', function(who, by, speed) game.limp(who, {push = {speed, 2, 0}}) end)
    ";
    ok(&mut c, "script_write", json!({"name": "main", "source": main})).await;
    ok(&mut c, "play_start", json!({"bots": ["ann"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 20})).await;
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 5, "inputs": [{"bot": "ann", "act": "interact"}]}),
    )
    .await;
    // Through the man, then round to the other side.
    for to in [[22, 0, 0], [25, 0, 14]] {
        let drive = json!({"ticks": 400, "inputs": [{"bot": "ann", "toward": to}], "until": {"arrived": true}});
        let r = ok(&mut c, "play_step", drive).await;
        println!("{}", r["events"]);
        let van = ok(&mut c, "play_state", json!({})).await["entities"].clone();
        let at = van.as_array().unwrap().iter().find(|e| e["name"] == "van").unwrap()["pos"].clone();
        let off = |i: usize| at[i].as_f64().unwrap() - to[i] as f64;
        assert!(off(0).hypot(off(2)) < 3.5, "{at}");
    }
    let s = ok(&mut c, "play_state", json!({})).await;
    let entity = |n: &str| s["entities"].as_array().unwrap().iter().find(|e| e["name"] == n).unwrap().clone();
    println!("{:#} {:#}", entity("van"), entity("man"));
    assert!(entity("man")["physics"].to_string().contains("lies limp"));
    assert!(entity("van")["physics"].to_string().contains("driven by ann"));
    let seen = ok(&mut c, "play_observe", json!({"bot": "ann"})).await;
    assert!(seen.to_string().contains("drives van"), "{seen}");
    let out = ok(
        &mut c,
        "play_step",
        json!({"ticks": 5, "inputs": [{"bot": "ann", "act": "interact"}]}),
    )
    .await;
    assert!(!out.to_string().contains("error"), "{out}");
}
