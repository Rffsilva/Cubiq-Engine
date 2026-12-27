//! Water over MCP: the dry run, the fill through the edit tool, liquid
//! materials, and a bot that falls into a pond, swims and climbs out.

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use voxel_mcp::{ServerOptions, VoxelServer};

async fn connect(root: &std::path::Path) -> RunningService<RoleClient, ()> {
    let (server, thread) = VoxelServer::new(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    });
    let (a, b) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        let s = server.serve(a).await.unwrap();
        let _ = s.waiting().await;
        drop(thread);
    });
    ().serve(b).await.unwrap()
}

async fn call(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> CallToolResult {
    let mut p = CallToolRequestParams::new(name);
    if let Value::Object(m) = args {
        p = p.with_arguments(m);
    }
    c.call_tool(p).await.unwrap()
}

async fn ok(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> Value {
    let r = call(c, name, args).await;
    assert_ne!(r.is_error, Some(true), "{name} failed: {r:?}");
    r.structured_content.unwrap_or(Value::Null)
}

async fn pit(c: &RunningService<RoleClient, ()>) {
    ok(c, "project_create", json!({"path": "g"})).await;
    ok(
        c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(
        c,
        "edit",
        json!({"ops": [{"op": "carve", "shape": {"kind": "box", "min": [10, -2, 10], "max": [16, 0, 16]}}]}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dry_run_then_fill_through_the_edit_tool() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    pit(&c).await;
    let tools = c.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "water_preview"));

    // The dry run reports the water and changes nothing.
    let fill = json!({"at": [13, 1, 13], "level": -0.25});
    let p = ok(&c, "water_preview", json!({"fill": fill})).await;
    assert_eq!(p["fits"], true, "{p}");
    assert_eq!(p["voxels"], 96 * 96 * 28, "{p}");
    assert_eq!((p["volume_m3"].as_f64(), p["surface_m2"].as_f64()), (Some(63.0), Some(36.0)), "{p}");
    assert_eq!((&p["deepest_m"], &p["material"]), (&json!(1.75), &json!("water")));
    assert!(p.get("leak").is_none());
    let v = ok(&c, "voxel_get", json!({"points": [[13, -1, 13]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "air", "{v}");

    // A leak is a report in the dry run, and a refusal in the edit tool
    // that names the field and says how to fix it.
    let over = json!({"at": [13, 1, 13], "level": 0.5});
    let p = ok(&c, "water_preview", json!({"fill": over})).await;
    assert_eq!(p["fits"], false, "{p}");
    assert!(p["leak"]["fix"].as_str().unwrap().contains("lower `level`"), "{p}");
    let r = call(&c, "edit", json!({"ops": [{"op": "fill_water", "at": [13, 1, 13], "level": 0.5}]})).await;
    let text = format!("{r:?}");
    assert!(
        r.is_error == Some(true) && text.contains("ops[0].level") && text.contains("leak"),
        "{text}"
    );
    // Bad arguments name their field in the dry run too.
    let r = call(&c, "water_preview", json!({"fill": {"at": [13, 1, 13], "size": [500, 8]}})).await;
    assert!(r.is_error == Some(true) && format!("{r:?}").contains("fill.size[0]"), "{r:?}");

    // The same object with "op" builds it; one undo removes it.
    let e = ok(
        &c,
        "edit",
        json!({"label": "pond", "ops": [{"op": "fill_water", "at": [13, 1, 13], "level": -0.25}]}),
    )
    .await;
    assert_eq!(e["ops_applied"], 1, "{e}");
    let v = ok(&c, "voxel_get", json!({"points": [[13, -1, 13]]})).await;
    assert_eq!(
        (
            &v["voxels"][0]["material_name"],
            &v["voxels"][0]["solid"],
            &v["voxels"][0]["liquid"]
        ),
        (&json!("water"), &json!(false), &json!(true)),
        "{v}"
    );
    let g = ok(&c, "ground_height", json!({"points": [[13, 13]]})).await;
    assert_eq!(
        (&g["samples"][0]["height"], &g["samples"][0]["water"]),
        (&json!(-2.0), &json!(-0.25)),
        "{g}"
    );
    ok(&c, "undo", json!({})).await;
    let v = ok(&c, "voxel_get", json!({"points": [[13, -1, 13]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "air");

    // Materials: water is listed as a liquid, and a project material can
    // be one.
    let m = ok(&c, "material_list", json!({})).await;
    let water = m["materials"].as_array().unwrap().iter().find(|m| m["name"] == "water").unwrap();
    assert_eq!(water["liquid"], true, "{water}");
    let lava = ok(
        &c,
        "material_define",
        json!({"name": "lava", "color": "#ff5a1f", "emission": 0.8, "liquid": true}),
    )
    .await;
    assert_eq!(lava["liquid"], true, "{lava}");
    let lava = ok(&c, "material_define", json!({"name": "lava", "color": "#ff6a2f", "emission": 0.8})).await;
    assert_eq!(lava["liquid"], true, "a colour change keeps it liquid: {lava}");
    let p = ok(
        &c,
        "water_preview",
        json!({"fill": {"at": [13, 1, 13], "level": -0.25, "material": "lava"}}),
    )
    .await;
    assert_eq!((&p["fits"], &p["material"]), (&json!(true), &json!("lava")));
    let r = call(
        &c,
        "water_preview",
        json!({"fill": {"at": [13, 1, 13], "level": -0.25, "material": "rock"}}),
    )
    .await;
    assert!(r.is_error == Some(true) && format!("{r:?}").contains("not a liquid"), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_falls_in_swims_and_climbs_out_and_scripts_hear_of_it() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    pit(&c).await;
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill_water", "at": [13, 1, 13], "level": -0.25}]}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [13, 1, 13]})).await;
    ok(
        &c,
        "script_write",
        json!({"name": "main", "source": "game.on(\"enter_water\", function(who) game.log(\"wet \" .. tostring(game.in_water(who))) end)\ngame.on(\"leave_water\", function(who) game.log(\"dry \" .. tostring(game.in_water(who))) end)\n"}),
    )
    .await;
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;

    // Dropped over the pond the bot ends up floating, head out.
    let st = ok(&c, "play_step", json!({"ticks": 240})).await;
    let bot = &st["bots"][0];
    assert_eq!((&bot["in_water"], &bot["on_ground"]), (&json!(true), &json!(false)), "{st}");
    let y = bot["pos"][1].as_f64().unwrap();
    assert!(y > -1.9 && y < -1.2, "floating: {y}");

    // Holding jump swims up.
    let st = ok(&c, "play_step", json!({"ticks": 20, "inputs": [{"bot": "ana", "jump": true}]})).await;
    let up = st["bots"][0]["pos"][1].as_f64().unwrap();
    assert!(up > y + 0.3, "{up} from {y}");

    // Swimming to the bank climbs out on to the ground.
    let st = ok(
        &c,
        "play_step",
        json!({"ticks": 90, "inputs": [{"bot": "ana", "toward": [19, 0, 13]}]}),
    )
    .await;
    let bot = &st["bots"][0];
    assert_eq!(bot["on_ground"], true, "{st}");
    assert!(bot.get("in_water").is_none(), "{st}");
    assert!(
        bot["pos"][0].as_f64().unwrap() > 16.5 && bot["pos"][1].as_f64().unwrap().abs() < 1e-3,
        "{st}"
    );
    // The bot's own client predicted the swim the same way the server
    // simulated it.
    assert_eq!(bot["corrections"], 0, "{st}");

    let checked = ok(
        &c,
        "play_expect",
        json!({"expect": [
            {"expect": "event", "event": "enter_water", "bot": "ana"},
            {"expect": "event", "event": "leave_water", "bot": "ana"},
            {"expect": "no_errors"},
        ]}),
    )
    .await;
    assert_eq!(checked["passed"], true, "{checked}");
    let ev = ok(&c, "play_events", json!({"log_lines": 50})).await;
    let log = ev["log"].to_string();
    assert!(log.contains("wet true") && log.contains("dry false"), "{log}");
    ok(&c, "play_stop", json!({})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_dives_to_a_point_and_comes_up_and_scripts_can_change_it() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    pit(&c).await;
    // A pool 8 m deep.
    ok(
        &c,
        "edit",
        json!({"ops": [
            {"op": "carve", "shape": {"kind": "box", "min": [8, -8, 8], "max": [20, 1, 20]}},
            {"op": "fill_water", "at": [13, 1, 13], "level": -0.25, "depth": 10},
        ]}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [10, 1, 13]})).await;
    ok(
        &c,
        "script_write",
        json!({"name": "main", "source": "function down(p) local m = game.motion(p) return tostring(m.under_water) .. ' ' .. tostring(m.diving) .. ' ' .. tostring(game.held(p, 'dive')) end\ngame.on('chat', function(p, t) if t == 'stay up' then game.set_movement{dive = 0} else game.log(down(p)) end end)\n"}),
    )
    .await;
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    let st = ok(&c, "play_step", json!({"ticks": 200})).await;
    assert!(st["bots"][0].get("under_water").is_none(), "{st}");

    // To a point near the bed.
    let st = ok(
        &c,
        "play_step",
        json!({"ticks": 300, "inputs": [{"bot": "ana", "toward": [17, -7, 13]}], "until": {"arrived": true}}),
    )
    .await;
    let bot = &st["bots"][0];
    let y = bot["pos"][1].as_f64().unwrap();
    assert!((-8.01..-6.5).contains(&y), "{st}");
    assert_eq!((&bot["under_water"], &bot["arrived"]), (&json!(true), &json!(true)), "{st}");
    assert_eq!(bot["corrections"], 0, "the client predicts the dive as the server makes it: {st}");

    // The button, as a script sees it.
    ok(
        &c,
        "play_step",
        json!({"ticks": 5, "inputs": [{"bot": "ana", "dive": true, "chat": "how"}]}),
    )
    .await;
    let ev = ok(&c, "play_events", json!({"log_lines": 50})).await;
    assert!(ev["log"].to_string().contains("true "), "{ev}");

    // Up again, and with diving switched off nobody goes under.
    ok(
        &c,
        "play_step",
        json!({"ticks": 150, "inputs": [{"bot": "ana", "jump": true, "chat": "stay up"}]}),
    )
    .await;
    let st = ok(
        &c,
        "play_step",
        json!({"ticks": 120, "inputs": [{"bot": "ana", "dive": true, "pitch": -80, "move": [-1, 0]}]}),
    )
    .await;
    assert!(st["bots"][0].get("under_water").is_none(), "{st}");
    ok(&c, "play_stop", json!({})).await;
}
