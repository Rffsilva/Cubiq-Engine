//! The MCP server as a client sees it, over an in-memory transport.

use std::time::Duration;

use rmcp::model::{CallToolRequestParams, CallToolResult, ClientRequest, ReadResourceRequestParams, Request};
use rmcp::service::{PeerRequestOptions, RunningService};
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

#[tokio::test(flavor = "multi_thread")]
async fn tools_are_listed_with_schemas() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let tools = c.list_all_tools().await.unwrap();
    let names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
    for want in [
        "engine_info",
        "project_create",
        "project_open",
        "world_create",
        "edit",
        "undo",
        "redo",
        "raycast",
        "ground_height",
        "region_stats",
        "history_revert_to",
        "render_view",
        "render_views",
        "render_map",
        "image_compare",
        "golden_check",
        "viewport_capture",
        "world_check",
        "test_save",
        "test_run",
        "material_define",
        "material_strands",
        "world_compact",
        "bench_run",
        "selftest_run",
        "steady_run",
        "job_status",
        "bench_compare",
        "pin_list",
        "pin_view",
        "pin_add",
        "pin_get",
        "pin_reply",
        "pin_resolve",
        "pin_update",
        "pin_delete",
        "pin_show",
        "world_copy",
        "world_rename",
        "world_delete",
        "world_restore",
        "checkpoint_save",
        "checkpoint_list",
        "revert",
        "world_diff",
        "project_snapshot",
        "project_snapshot_list",
        "project_restore",
        "project_clean",
        "project_merge",
        "project_look",
    ] {
        assert!(names.contains(&want.to_string()), "missing {want}");
    }
    for t in &tools {
        assert!(
            t.description.as_ref().is_some_and(|d| d.len() > 20),
            "{} needs a description",
            t.name
        );
        assert!(t.output_schema.is_some(), "{} needs an output schema", t.name);
    }
    // Without the engine program, runs are refused with a readable error.
    let r = call(&c, "selftest_run", json!({})).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(r.structured_content.unwrap()["code"], "failed_precondition");
    // The order is stable, so clients can cache the list.
    let again: Vec<_> = c.list_all_tools().await.unwrap().iter().map(|t| t.name.to_string()).collect();
    assert_eq!(names, again);
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn build_a_level_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let info = ok(&c, "engine_info", json!({})).await;
    assert_eq!(info["limits"]["voxel_size_m"], 0.0625);

    ok(&c, "project_create", json!({"path": "test-game", "description": "protocol test"})).await;
    let w = ok(
        &c,
        "world_create",
        json!({"name": "level-1", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    assert_eq!(w["generator"], "flat");

    let e = ok(
        &c,
        "edit",
        json!({"label": "hut", "ops": [
            {"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [4, 3, 4]}, "material": "bark"},
            {"op": "carve", "shape": {"kind": "box", "min": [0.25, 0, 0.25], "max": [3.75, 2.75, 3.75]}},
            {"op": "carve", "shape": {"kind": "box", "min": [1.5, 0, -0.1], "max": [2.5, 2.1, 0.5]}}
        ]}),
    )
    .await;
    assert_eq!(e["ops_applied"], 3);

    // Inside is hollow, the wall is wood, the roof is at 3 m.
    let v = ok(&c, "voxel_get", json!({"points": [[2, 1, 2], [0.1, 1, 2], [2, 1, 0.1]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "air");
    assert_eq!(v["voxels"][1]["material_name"], "bark");
    assert_eq!(v["voxels"][2]["material_name"], "air", "door");
    let g = ok(&c, "ground_height", json!({"points": [[2, 2], [10, 10]]})).await;
    assert!((g["samples"][0]["height"].as_f64().unwrap() - 3.0).abs() < 0.07);
    assert!(g["samples"][1]["height"].as_f64().unwrap().abs() < 0.07);
    let r = ok(&c, "raycast", json!({"origin": [2, 1.5, -5], "direction": [0, 0, 1]})).await;
    assert!(
        (r["hit"]["point"][2].as_f64().unwrap() - 3.75).abs() < 0.07,
        "through the door to the inside of the back wall: {r}"
    );

    ok(&c, "undo", json!({})).await;
    let v = ok(&c, "voxel_get", json!({"points": [[0.1, 1, 2]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "air");
    ok(&c, "redo", json!({})).await;
    let h = ok(&c, "history_list", json!({})).await;
    assert_eq!(h["total"], 1);

    // Compaction keeps the hut and leaves one journal entry.
    let k = ok(&c, "world_compact", json!({})).await;
    assert_eq!(k["entries_after"], 1, "{k}");
    assert_eq!(k["ops_baked"], 3, "{k}");
    let v = ok(&c, "voxel_get", json!({"points": [[2, 1, 2], [0.1, 1, 2], [2, 1, 0.1]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "air");
    assert_eq!(v["voxels"][1]["material_name"], "bark");
    assert_eq!(v["voxels"][2]["material_name"], "air", "door");
    assert_eq!(
        call(&c, "undo", json!({})).await.is_error,
        Some(true),
        "the compacted base can't be undone"
    );

    // Resources.
    let guide = c.read_resource(ReadResourceRequestParams::new("voxel://guide")).await.unwrap();
    assert!(format!("{guide:?}").contains("0.0625"));
    let proj = c.read_resource(ReadResourceRequestParams::new("voxel://project")).await.unwrap();
    assert!(format!("{proj:?}").contains("test-game"));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_are_readable_tool_results() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    // No project yet.
    let r = call(
        &c,
        "edit",
        json!({"ops": [{"op": "carve", "shape": {"kind": "sphere", "center": [0, 0, 0], "radius": 1}}]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    let err = r.structured_content.unwrap();
    assert_eq!(err["code"], "failed_precondition");
    assert!(err["hint"].as_str().unwrap().contains("project_open"));

    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(&c, "world_create", json!({"name": "w", "generator": "flat"})).await;
    let r = call(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "lava"}]}),
    )
    .await;
    let err = r.structured_content.unwrap();
    assert_eq!(err["code"], "invalid_argument");
    assert_eq!(err["field"], "ops[0].material");
    // Once defined, the project material can be used and is listed.
    let m = ok(&c, "material_define", json!({"name": "lava", "color": "#ff5a1f", "emission": 0.8})).await;
    assert_eq!(m["id"], 256);
    assert_eq!(m["project"], true);
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "lava"}]}),
    )
    .await;
    let v = ok(&c, "voxel_get", json!({"points": [[0.5, 0.5, 0.5]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "lava", "{v}");
    let l = ok(&c, "material_list", json!({})).await;
    assert!(l["materials"].as_array().unwrap().iter().any(|m| m["name"] == "lava"), "{l}");
    let r = call(&c, "material_define", json!({"name": "rock", "color": "#000000"})).await;
    assert_eq!(r.is_error, Some(true), "built-in names are refused");
    // Escaping the projects folder is refused.
    let r = call(&c, "project_create", json!({"path": "../outside"})).await;
    assert_eq!(r.is_error, Some(true));
    // Malformed arguments are refused before reaching the engine.
    let r = c
        .call_tool(CallToolRequestParams::new("edit").with_arguments(json!({"ops": "lots"}).as_object().unwrap().clone()))
        .await;
    assert!(r.is_err() || r.unwrap().is_error == Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_request_leaves_the_server_usable() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(&c, "world_create", json!({"name": "w", "generator": "terrain"})).await;
    let mut p = CallToolRequestParams::new("region_stats");
    p = p.with_arguments(
        json!({"min": [-500, -100, -500], "max": [500, 400, 500]})
            .as_object()
            .unwrap()
            .clone(),
    );
    let h = c
        .send_request_with_option(
            ClientRequest::CallToolRequest(Request::new(p)),
            PeerRequestOptions::with_timeout(Duration::from_millis(20)),
        )
        .await
        .unwrap();
    let _ = h.await_response().await;
    let t = std::time::Instant::now();
    ok(&c, "world_info", json!({})).await;
    assert!(t.elapsed() < Duration::from_secs(30));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_and_saved_tests_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(&c, "world_create", json!({"name": "a", "generator": "flat"})).await;
    ok(&c, "world_create", json!({"name": "b", "generator": "flat"})).await;
    ok(&c, "world_open", json!({"name": "a"})).await;
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [2, 2, 2]}, "material": "rock"}]}),
    )
    .await;
    let checks = json!([
        {"check": "voxel", "at": [1, 1, 1], "expect": "rock", "label": "cube"},
        {"check": "standable", "at": [1, 1], "ground": {"min": 1.9, "max": 2.1}, "label": "on the cube"},
    ]);
    let r = ok(&c, "world_check", json!({"checks": checks})).await;
    assert_eq!(r["passed"], true, "{r}");
    assert_eq!(r["total"], 2);

    ok(
        &c,
        "test_save",
        json!({"name": "cube", "world": "a", "description": "the cube", "checks": checks}),
    )
    .await;
    ok(&c, "test_save", json!({"name": "cube-on-b", "world": "b", "checks": checks})).await;
    let l = ok(&c, "test_list", json!({})).await;
    assert_eq!(l["tests"].as_array().unwrap().len(), 2);

    // Run from world b: "cube" passes on a, "cube-on-b" fails on b, and
    // b is open again afterwards.
    ok(&c, "world_open", json!({"name": "b"})).await;
    let r = ok(&c, "test_run", json!({})).await;
    assert_eq!(r["total"], 2);
    assert_eq!(r["failed"], 1, "{r}");
    let fails = r["failures"].as_array().unwrap();
    assert!(fails.iter().all(|f| f.as_str().unwrap().starts_with("cube-on-b: ")), "{r}");
    assert_eq!(ok(&c, "world_info", json!({})).await["name"], "b");

    // A missing golden: the test reports why it could not run.
    ok(&c, "test_save", json!({"name": "pic", "goldens": ["front"]})).await;
    let r = ok(&c, "test_run", json!({"names": ["pic"]})).await;
    assert_eq!(r["passed"], false);
    assert_eq!(r["tests"][0]["error"]["code"], "not_found", "{r}");

    // Render tools without a GPU are readable errors, not crashes.
    let e = call(&c, "render_view", json!({"camera": {"position": [5, 5, 5], "look_at": [0, 0, 0]}})).await;
    assert_eq!(e.is_error, Some(true));
    ok(&c, "test_delete", json!({"name": "pic"})).await;
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn camera_bookmarks_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(&c, "world_create", json!({"name": "a", "generator": "flat"})).await;
    let cam = json!({"position": [10, 5, 0], "look_at": [0, 0, 0]});
    ok(&c, "camera_bookmark_save", json!({"name": "front", "camera": cam})).await;
    ok(
        &c,
        "camera_bookmark_save",
        json!({"name": "front", "camera": {"position": [1, 2, 3], "yaw": 90, "pitch": 0}}),
    )
    .await;
    let l = ok(&c, "camera_bookmark_list", json!({})).await;
    let b = l["bookmarks"].as_array().unwrap();
    assert_eq!(b.len(), 1, "{l}");
    assert_eq!(b[0]["camera"]["position"], json!([1.0, 2.0, 3.0]));
    assert_eq!(b[0]["camera"]["yaw"], 90.0);
    // Bookmarks belong to their world.
    ok(&c, "world_create", json!({"name": "b", "generator": "flat"})).await;
    ok(&c, "world_open", json!({"name": "b"})).await;
    assert_eq!(ok(&c, "camera_bookmark_list", json!({})).await["bookmarks"], json!([]));
    let e = call(&c, "camera_bookmark_save", json!({"name": "Bad Name", "camera": cam})).await;
    assert_eq!(e.is_error, Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn prefabs_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(&c, "world_create", json!({"name": "a", "generator": "flat"})).await;
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 2, 1]}, "material": "bark"}]}),
    )
    .await;
    let p = ok(
        &c,
        "prefab_from_region",
        json!({"name": "post", "min": [-1, 0, -1], "max": [2, 3, 2]}),
    )
    .await;
    assert_eq!(p["size"], json!([16, 32, 16]), "{p}");
    ok(&c, "edit", json!({"ops": [{"op": "stamp", "prefab": "post", "at": [10, 0, 10]}]})).await;
    let v = ok(&c, "voxel_get", json!({"points": [[10, 1, 10]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "bark", "{v}");
    assert_eq!(ok(&c, "prefab_list", json!({})).await["prefabs"].as_array().unwrap().len(), 1);
    ok(&c, "prefab_delete", json!({"name": "post"})).await;
    let e = call(&c, "edit", json!({"ops": [{"op": "stamp", "prefab": "post", "at": [0, 0, 0]}]})).await;
    assert_eq!(e.is_error, Some(true));
    // No GPU here: previews are a readable error.
    assert_eq!(call(&c, "prefab_preview", json!({"name": "post"})).await.is_error, Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn playtest_with_bots() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 3]})).await;
    ok(
        &c,
        "entity_place",
        json!({"kind": "trigger", "name": "goal", "pos": [8, 0, 0], "size": [2, 2, 2]}),
    )
    .await;
    // A wall the bot can't pass, far from the path.
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 10], "max": [10, 3, 11]}, "material": "rock"}]}),
    )
    .await;

    ok(
        &c,
        "script_write",
        json!({"name": "main", "source": "game.on(\"enter\", function(t, who, name)\n  if name == \"goal\" then game.hud(who, \"you win\"); game.set_prop(who, \"score\", 1); game.play(who, \"jump\"); game.sound(\"coin\", {x = 8, y = 1, z = 0}, 1); game.effect(\"sparks\", {x = 8, y = 1, z = 0}); game.cutscene(who, \"win\") end\nend)\n"}),
    )
    .await;
    ok(
        &c,
        "cutscene_save",
        json!({"name": "win", "cutscene": {"keys": [{"t": 0, "pos": [0, 5, -5], "look_at": [8, 1, 0]}, {"t": 2, "pos": [8, 3, -4], "look_at": [8, 1, 0]}]}}),
    )
    .await;
    let r = call(&c, "play_step", json!({"ticks": 10})).await;
    assert_eq!(r.is_error, Some(true), "no game yet");
    let s = ok(&c, "play_start", json!({"bots": ["ana", "ben"]})).await;
    assert_eq!(s["state"]["bots"].as_array().unwrap().len(), 2, "{s}");
    assert_eq!(s["events"].as_array().unwrap().len(), 2, "two joins: {s}");

    // Ana walks to the goal; the step stops when she enters it.
    let st = ok(
        &c,
        "play_step",
        json!({"ticks": 900, "inputs": [{"bot": "ana", "toward": [8, 0, 0]}], "until": {"trigger_enter": "goal", "bot": "ana"}}),
    )
    .await;
    assert_eq!(st["stopped_because"], "trigger_enter goal", "{st}");
    assert!(st["ticks_run"].as_u64().unwrap() < 900);
    assert!(
        st["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "trigger_enter" && e["who"] == "ana"),
        "{st}"
    );

    // Ben walks into the wall and stays in front of it.
    ok(&c, "play_step", json!({"ticks": 150, "inputs": [{"bot": "ben", "move": [0, 1]}]})).await;
    let x = ok(
        &c,
        "play_expect",
        json!({"expect": [
            {"expect": "event", "event": "trigger_enter", "trigger": "goal", "bot": "ana"},
            {"expect": "no_event", "event": "trigger_enter", "bot": "ben"},
            {"expect": "near", "bot": "ana", "at": [8, 0, 0], "within": 1.5},
            {"expect": "hud", "bot": "ana", "contains": "you win"},
            {"expect": "prop", "bot": "ana", "prop": "score", "equals": 1},
            {"expect": "playing", "bot": "ana", "clip": "jump"},
            {"expect": "heard", "sound": "coin", "bot": "ben"},
            {"expect": "effect", "effect": "sparks"},
            {"expect": "cutscene", "cutscene": "win", "bot": "ana"},
            {"expect": "above", "bot": "ben", "y": -1},
            {"expect": "on_ground", "bot": "ben"},
            {"expect": "in_sync"},
            {"expect": "no_errors"},
            {"expect": "entity_count", "kind": "trigger", "count": 1}
        ]}),
    )
    .await;
    assert_eq!(x["passed"], true, "{x}");
    let ben_z = ok(&c, "play_state", json!({})).await["bots"][1]["pos"][2].as_f64().unwrap();
    assert!(ben_z < 10.0, "ben went through the wall: {ben_z}");
    let x = ok(
        &c,
        "play_expect",
        json!({"expect": [{"expect": "near", "bot": "ben", "at": [8, 0, 0], "within": 1}]}),
    )
    .await;
    assert_eq!(x["passed"], false, "{x}");
    let r = call(
        &c,
        "play_expect",
        json!({"expect": [{"expect": "near", "bot": "eve", "at": [0, 0, 0], "within": 1}]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true), "unknown bot");
    let ev = ok(&c, "play_events", json!({})).await;
    assert!(ev["events"].as_array().unwrap().len() >= 3, "{ev}");

    // The same script as a saved test, twice: deterministic.
    let test = json!({"world": "lvl", "bots": ["ana"], "steps": [
        {"ticks": 900, "inputs": [{"bot": "ana", "toward": [8, 0, 0]}], "until": {"trigger_enter": "goal"}}
    ], "expect": [{"expect": "event", "event": "trigger_enter", "trigger": "goal", "bot": "ana"}]});
    let saved = ok(&c, "play_test_save", json!({"name": "reach-goal", "test": test})).await;
    assert_eq!(saved["dry_run"]["passed"], true, "{saved}");
    let r1 = ok(&c, "play_test_run", json!({})).await;
    let r2 = ok(&c, "play_test_run", json!({"names": ["reach-goal"]})).await;
    assert_eq!(r1["passed"], 1, "{r1}");
    assert_eq!(r1["tests"][0]["tick"], r2["tests"][0]["tick"], "same script, same tick");
    // The project is unchanged by playing, and the open world is back.
    let w = ok(&c, "world_info", json!({})).await;
    assert_eq!(w["name"], "lvl");
    assert_eq!(
        ok(&c, "play_stop", json!({})).await["stopped"],
        false,
        "play_test_run stopped the game"
    );
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn npc_walks_round_a_wall() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, -10]})).await;
    // A wall between the guard and its goal, with a way round at x > 4.
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [-6, 0, 4], "max": [4, 3, 5]}, "material": "rock"}]}),
    )
    .await;
    ok(
        &c,
        "script_write",
        json!({"name": "main", "source": "local started = false\ngame.on(\"tick\", function()\n  if started then return end\n  started = true\n  local g = game.spawn{kind = \"guard\", name = \"guard\", pos = {x = 0, y = 0, z = 0}, rig = \"player\"}\n  game.walk_to(g, {x = 0, y = 0, z = 9})\nend)\n"}),
    )
    .await;
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&c, "play_step", json!({"ticks": 15})).await;
    let s = ok(&c, "play_state", json!({})).await;
    let guard = s["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "guard")
        .unwrap_or_else(|| panic!("guard spawned: {s}"))
        .clone();
    assert_eq!(guard["walking"]["arrived"], false, "{guard}");
    assert_eq!(guard["walking"]["goal"][2].as_f64().unwrap().round(), 9.0, "{guard}");
    ok(&c, "play_step", json!({"ticks": 600})).await;
    let x = ok(
        &c,
        "play_expect",
        json!({"expect": [
            {"expect": "event", "event": "arrived", "bot": "guard"},
            {"expect": "no_event", "event": "stuck"},
            {"expect": "near", "bot": "guard", "at": [0, 0, 9], "within": 1},
            {"expect": "no_errors"}
        ]}),
    )
    .await;
    assert_eq!(x["passed"], true, "{x}");
}

#[tokio::test(flavor = "multi_thread")]
async fn understand_a_world_in_three_calls() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "a", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(
        &c,
        "edit",
        json!({"label": "wall", "ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [8, 2, 0.5]}, "material": "brick_red"}]}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [4, 0, 4]})).await;
    ok(&c, "entity_place", json!({"kind": "trigger", "name": "exit", "pos": [7, 0, 6]})).await;

    let dg = ok(&c, "world_describe", json!({})).await;
    assert!(dg.to_string().len() < 8 * 1024, "{dg}");
    assert_eq!(dg["world"], "a");
    assert_eq!(dg["entities"]["by_kind"]["spawn"]["count"], 1);
    assert_eq!(dg["ops"]["fill"], 1);
    assert!(
        dg["grid"]["shape"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains('^')),
        "{dg}"
    );
    assert!(dg["notes"].to_string().contains("'exit'"), "trigger nothing uses: {dg}");
    assert!(dg["next"][0].as_str().unwrap().starts_with("world_text_map"));

    let m = ok(&c, "world_text_map", json!({"min": [-2, -2], "max": [10, 8], "cell": 1})).await;
    let rows: Vec<&str> = m["map"].as_array().unwrap().iter().map(|r| r.as_str().unwrap()).collect();
    assert_eq!(rows.len(), 10);
    assert_eq!(rows[6].as_bytes()[6] as char, 'S', "{rows:?}");
    assert_eq!(rows[2].as_bytes()[4] as char, 'B', "raised brick wall: {rows:?}");
    let side = ok(
        &c,
        "world_text_map",
        json!({"mode": "side", "axis": "x", "at": 0.25, "min": [-2, -2], "max": [10, 8]}),
    )
    .await;
    assert!(side["axes"].as_str().unwrap().contains("side view"));
    let bad = call(&c, "world_text_map", json!({"min": [0, 0], "max": [5, 5], "cell": 1000})).await;
    assert_eq!(bad.is_error, Some(true));

    ok(&c, "undo", json!({})).await;
    let ch = ok(&c, "world_changes", json!({"since": 0})).await;
    assert_eq!(ch["total"], 2);
    assert_eq!(ch["entries"][0]["kind"], "undo");
    assert_eq!(ch["entries"][1]["materials"], json!(["brick_red"]));
    assert_eq!(ch["by_author"][0]["author"], "claude");
    let next = ch["next_since"].as_u64().unwrap();
    assert_eq!(ok(&c, "world_changes", json!({"since": next})).await["total"], 0);
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn pins_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "w", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "prop", "name": "door", "pos": [20, 0, 0]})).await;

    let a = ok(
        &c,
        "pin_add",
        json!({"text": "door too small", "pos": [20, 1, 0], "entity": 1, "tags": ["bug"]}),
    )
    .await;
    assert_eq!((a["id"].as_u64(), a["author"].as_str()), (Some(1), Some("claude")), "{a}");
    assert!(a.get("picture").is_none());
    let b = ok(
        &c,
        "pin_add",
        json!({"text": "Is this wall right?\nIt looks thin.", "pos": [1, 2, 3],
               "camera": {"position": [0, 10, -10], "look_at": [1, 2, 3]}, "tags": ["question"]}),
    )
    .await;
    assert_eq!(b["id"], 2);
    assert!(b["camera"]["yaw_deg"].is_number());

    let l = ok(&c, "pin_list", json!({})).await;
    assert_eq!((l["open"].as_u64(), l["world"].as_str()), (Some(2), Some("w")), "{l}");
    let line = l["lines"][0].as_str().unwrap();
    assert!(
        line.starts_with("#1 open [20.0 1.0 0.0] entity 1 claude: \"door too small\""),
        "{line}"
    );
    assert!(line.contains("tags bug"), "{line}");
    assert!(l["lines"][1].as_str().unwrap().contains("\"Is this wall right?...\""), "{l}");
    assert_eq!(l["pins"].as_array().unwrap().len(), 2);
    let near = ok(&c, "pin_list", json!({"near": [0, 0, 0], "radius": 5, "brief": true})).await;
    assert_eq!(
        (near["lines"].as_array().unwrap().len(), near["pins"].as_array().unwrap().len()),
        (1, 0),
        "{near}"
    );
    assert_eq!(
        ok(&c, "pin_list", json!({"tag": "question"})).await["lines"][0].as_str().unwrap()[..2],
        *"#2"
    );

    let r = ok(&c, "pin_reply", json!({"id": 2, "text": "which side?"})).await;
    assert_eq!(
        (r["replies"][0]["author"].as_str(), r["status"].as_str()),
        (Some("claude"), Some("open"))
    );
    let r = ok(&c, "pin_resolve", json!({"id": 1, "reply": "made it 3 m wide"})).await;
    assert_eq!(r["status"], "done");
    assert_eq!(ok(&c, "pin_list", json!({})).await["lines"].as_array().unwrap().len(), 1);
    assert_eq!(
        ok(&c, "pin_list", json!({"status": "all"})).await["lines"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let line = ok(&c, "pin_list", json!({"status": "done"})).await["lines"][0]
        .as_str()
        .unwrap()
        .to_string();
    assert!(line.contains("1 reply, last claude: \"made it 3 m wide\""), "{line}");
    let all = ok(&c, "pin_list", json!({"all_worlds": true})).await;
    assert!(all["lines"][0].as_str().unwrap().starts_with("#2 open world w "), "{all}");

    let u = ok(
        &c,
        "pin_update",
        json!({"id": 1, "status": "open", "pos": [5, 0, 5], "tags": ["bug", "door"]}),
    )
    .await;
    assert_eq!((u["pos"].clone(), u["status"].clone()), (json!([5.0, 0.0, 5.0]), json!("open")));
    assert_eq!(u["tags"], json!(["bug", "door"]));
    let g = ok(&c, "pin_get", json!({"id": 2})).await;
    assert_eq!(g["text"], "Is this wall right?\nIt looks thin.");
    assert_eq!(g["replies"][0]["text"], "which side?");

    // Pictures need a renderer: refused before anything is saved.
    let r = call(&c, "pin_add", json!({"text": "x", "pos": [0, 0, 0], "capture": true})).await;
    assert_eq!(r.is_error, Some(true));
    assert_eq!(r.structured_content.unwrap()["code"], "gpu_unavailable");
    let r = call(&c, "pin_show", json!({})).await;
    assert_eq!(r.is_error, Some(true));
    let r = call(&c, "pin_show", json!({"live": true})).await;
    assert_eq!(r.structured_content.unwrap()["code"], "failed_precondition");

    ok(&c, "pin_delete", json!({"id": 2})).await;
    let r = call(&c, "pin_get", json!({"id": 2})).await;
    assert_eq!(r.structured_content.unwrap()["code"], "not_found");
    assert_eq!(ok(&c, "pin_add", json!({"text": "next", "pos": [0, 0, 0]})).await["id"], 3);
    c.cancel().await.unwrap();
}

/// A flat level with a spawn and a goal trigger whose script shows "you win".
async fn goal_level(c: &RunningService<RoleClient, ()>, goal: [f64; 3]) {
    ok(c, "project_create", json!({"path": "g"})).await;
    ok(
        c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(c, "entity_place", json!({"kind": "spawn", "pos": [1, 0, 0]})).await;
    ok(
        c,
        "entity_place",
        json!({"kind": "trigger", "name": "goal", "pos": goal, "size": [1.5, 2, 1.5]}),
    )
    .await;
    ok(
        c,
        "script_write",
        json!({"name": "main", "source": "game.on(\"enter\", function(t, who, name)\n  if name == \"goal\" then game.hud(who, \"you win\") end\nend)\n"}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn game_check_sends_one_bot_into_a_game_for_one() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    goal_level(&c, [0.0, 0.0, 12.0]).await;
    ok(
        &c,
        "script_write",
        json!({"name": "alone", "source": "game.set_limits{players = 1}\n"}),
    )
    .await;
    let r = ok(&c, "game_check", json!({"time_limit_s": 30})).await;
    assert_eq!(r["passed"], true, "{r:#}");
    assert_eq!(r["players"].as_array().unwrap().len(), 1, "{r}");
    // Who asks for two is told why that does not work.
    let r = ok(&c, "game_check", json!({"time_limit_s": 30, "players": 2})).await;
    assert_eq!(r["passed"], false, "{r:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn game_check_passes_a_beatable_level() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    goal_level(&c, [0.0, 0.0, 12.0]).await;
    // A wall across the way with a 2 m gap off to the side.
    ok(
        &c,
        "edit",
        json!({"ops": [
            {"op": "fill", "shape": {"kind": "box", "min": [-14, 0, 5], "max": [14, 3, 6]}, "material": "rock"},
            {"op": "carve", "shape": {"kind": "box", "min": [4, 0, 4.9], "max": [6, 2.5, 6.1]}}
        ]}),
    )
    .await;
    let r = ok(
        &c,
        "game_check",
        json!({"win": {"hud_contains": "you win"}, "save_as": "beat-lvl", "time_limit_s": 60}),
    )
    .await;
    assert_eq!(r["passed"], true, "{r:#}");
    assert!(r["summary"].as_str().unwrap().starts_with("PASS"), "{r}");
    let g = &r["goals"][0];
    assert_eq!(g["name"], "goal", "{r}");
    assert_eq!(g["reached"], true, "{r}");
    assert!(g["auto"].as_bool().unwrap());
    for p in g["paths"].as_array().unwrap() {
        assert_eq!(p["reachable"], true, "{r}");
        assert!(p["length"].as_f64().unwrap() > 12.0, "round the wall: {r}");
    }
    assert_eq!(r["win"]["met"], true, "{r}");
    assert_eq!(r["players"].as_array().unwrap().len(), 2);
    for name in [
        "beatable",
        "win",
        "stays in the world",
        "script errors",
        "server tick time",
        "multiplayer sync",
    ] {
        assert!(r["checks"].as_array().unwrap().iter().any(|c| c["name"] == name), "{name}: {r}");
    }
    assert!(r["perf"]["server_tick"]["ticks"].as_u64().unwrap() > 0, "{r}");
    assert!(r["perf"]["down_kb_per_s_per_player"].as_f64().unwrap() > 0.0, "{r}");
    assert!(r["perf"]["measured_on"].as_str().unwrap().contains("this machine"));
    assert_eq!(r["saved_test"]["replay_passed"], true, "{r:#}");

    // Deterministic: the same world plays out the same way.
    let r2 = ok(&c, "game_check", json!({"win": {"hud_contains": "you win"}, "time_limit_s": 60})).await;
    assert_eq!(r["goals"], r2["goals"], "same goals result");
    assert_eq!(r["ticks"], r2["ticks"]);

    let all = ok(&c, "game_check_all", json!({"time_limit_s": 60})).await;
    assert_eq!(all["worlds_passed"], 1, "{all:#}");
    assert_eq!(all["tests_passed"], 1, "{all:#}");
    assert!(all["table"].as_str().unwrap().contains("beat-lvl"), "{all}");
    // The open world is still open.
    assert_eq!(ok(&c, "world_info", json!({})).await["name"], "lvl");
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn game_check_fails_a_sealed_goal() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    goal_level(&c, [8.0, 0.0, 0.0]).await;
    // The goal is shut in a hollow rock box.
    ok(
        &c,
        "edit",
        json!({"ops": [
            {"op": "fill", "shape": {"kind": "box", "min": [6, 0, -2], "max": [10, 4, 2]}, "material": "rock"},
            {"op": "carve", "shape": {"kind": "box", "min": [6.5, 0, -1.5], "max": [9.5, 3, 1.5]}}
        ]}),
    )
    .await;
    let r = ok(&c, "game_check", json!({"time_limit_s": 15, "players": 1})).await;
    assert_eq!(r["passed"], false, "{r:#}");
    assert!(r["summary"].as_str().unwrap().starts_with("FAIL"), "{r}");
    let g = &r["goals"][0];
    assert_eq!(g["reached"], false, "{r}");
    let stuck = g["stuck_at"].as_array().unwrap_or_else(|| panic!("stuck position: {r:#}"));
    assert!(stuck[0].as_f64().unwrap() < 6.5, "stopped outside the box: {r}");
    assert_eq!(g["paths"][0]["reachable"], false, "{r}");
    let beatable = r["checks"].as_array().unwrap().iter().find(|c| c["name"] == "beatable").unwrap();
    assert_eq!(beatable["passed"], false);
    assert!(!r["suggestions"].as_array().unwrap().is_empty(), "{r}");
    c.cancel().await.unwrap();
}

/// A world too large for the time given: the check stops and says what it
/// saw instead of failing with nothing.
#[tokio::test(flavor = "multi_thread")]
async fn game_check_reports_when_time_is_up() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    goal_level(&c, [0.0, 0.0, 6.0]).await;
    for i in 1..=20 {
        ok(
            &c,
            "entity_place",
            json!({"kind": "coin", "name": format!("coin{i}"), "pos": [0, 0, 300 * i]}),
        )
        .await;
    }
    let line = |r: &Value, name: &str| r["checks"].as_array().unwrap().iter().find(|c| c["name"] == name).cloned();
    let r = ok(&c, "game_check", json!({"max_minutes": 0.01})).await;
    // Goals it found by itself and never got to are no fault of the game.
    assert_eq!(r["passed"], true, "{r:#}");
    assert_eq!(line(&r, "finished in time").unwrap()["passed"], false, "{r:#}");
    assert_eq!(line(&r, "beatable").unwrap()["level"], "warning", "{r:#}");
    let goals = r["goals"].as_array().unwrap();
    assert_eq!(goals.len(), 21);
    assert_eq!(goals[20]["out_of_time"], true, "{r:#}");
    assert!(r["perf"]["server_tick"]["ticks"].as_u64().unwrap() > 0);

    // Named goals must be reached. The limit is kept for later checks.
    let named = json!({"goals": ["goal", "coin20"], "time_limit_s": 600, "max_minutes": 0.01, "remember": true});
    assert_eq!(ok(&c, "game_check", named).await["passed"], false);
    let all = ok(&c, "game_check_all", json!({})).await;
    assert_eq!(all["worlds_failed"], 1, "{all:#}");
    assert!(all["failures"][0].as_str().unwrap().contains("max_minutes"), "{all:#}");
    assert_eq!(call(&c, "game_check", json!({"max_minutes": 0})).await.is_error, Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn game_check_reports_a_broken_script() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    goal_level(&c, [6.0, 0.0, 0.0]).await;
    ok(
        &c,
        "script_write",
        json!({"name": "main", "source": "local state = nil\ngame.on(\"tick\", function()\n  state.count = 1\nend)\n"}),
    )
    .await;
    let r = ok(&c, "game_check", json!({"time_limit_s": 20})).await;
    assert_eq!(r["passed"], false, "{r:#}");
    assert_eq!(r["goals"][0]["reached"], true, "the level itself is fine: {r}");
    let e = &r["errors"][0];
    assert!(e["at"].as_str().unwrap_or_default().ends_with("main.luau:3"), "{r:#}");
    let s = r["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "script errors")
        .unwrap();
    assert_eq!(s["passed"], false);
    assert!(s["detail"].as_str().unwrap().contains("main.luau:3"), "{s}");
    assert!(r["summary"].as_str().unwrap().contains("script errors"), "{r}");
    // Bad arguments are tool errors.
    assert_eq!(call(&c, "game_check", json!({"players": 0})).await.is_error, Some(true));
    assert_eq!(call(&c, "game_check", json!({"win": {"at_least": 3}})).await.is_error, Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn experiment_safely_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "a", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    let cube = json!({"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "rock"});
    ok(&c, "edit", json!({"label": "cube", "ops": [cube]})).await;
    let cp = ok(&c, "checkpoint_save", json!({"name": "cube", "note": "one rock cube"})).await;
    assert_eq!(cp["note"], "one rock cube");
    let wall = json!({"op": "fill", "shape": {"kind": "box", "min": [2, 0, 0], "max": [3, 1, 1]}, "material": "brick_red"});
    ok(&c, "edit", json!({"label": "wall", "ops": [wall]})).await;

    let list = ok(&c, "checkpoint_list", json!({})).await;
    assert_eq!(list["checkpoints"][0]["edits_after"], 1);
    let diff = ok(&c, "world_diff", json!({"from": "cube"})).await;
    assert_eq!(diff["added"]["batches"], 1);
    assert_eq!(diff["added"]["materials"], json!(["brick_red"]));
    assert!(diff["voxels"]["solid_delta"].as_i64().unwrap() > 0, "{diff}");

    // Revert, then take the revert back.
    let rv = ok(&c, "revert", json!({"checkpoint": "cube"})).await;
    assert_eq!(rv["entries_turned_off"], 1);
    let probe = json!({"points": [[2.5, 0.5, 0.5]]});
    assert_eq!(ok(&c, "voxel_get", probe.clone()).await["voxels"][0]["material_name"], "air");
    let u = ok(&c, "undo", json!({})).await;
    assert_eq!(u["target"], rv["seq"]);
    assert_eq!(ok(&c, "voxel_get", probe.clone()).await["voxels"][0]["material_name"], "brick_red");

    // Branch from the checkpoint, rename it, delete and restore it.
    let cp = ok(&c, "world_copy", json!({"to": "a-try", "checkpoint": "cube", "open": true})).await;
    assert_eq!(cp["opened"], true);
    assert_eq!(ok(&c, "voxel_get", probe.clone()).await["voxels"][0]["material_name"], "air");
    ok(&c, "world_rename", json!({"from": "a-try", "to": "b"})).await;
    let del = ok(&c, "world_delete", json!({"name": "b"})).await;
    assert_eq!(del["opened_instead"], "a");
    let wl = ok(&c, "world_list", json!({})).await;
    assert_eq!(wl["worlds"].as_array().unwrap().len(), 1);
    assert_eq!(wl["trash"][0]["world"], "b");
    assert_eq!(wl["trash"][0]["deleted_world"], true);
    let id = wl["trash"][0]["id"].as_str().unwrap().to_string();
    ok(&c, "world_restore", json!({"id": id})).await;
    let wl = ok(&c, "world_list", json!({})).await;
    assert_eq!(wl["worlds"].as_array().unwrap().len(), 2);
    assert!(wl.get("trash").is_none(), "{wl}");

    // Whole-project snapshot and restore.
    ok(&c, "project_snapshot", json!({"name": "good"})).await;
    ok(&c, "world_delete", json!({"name": "b"})).await;
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "carve", "shape": {"kind": "box", "min": [0, 0, 0], "max": [4, 1, 1]}}]}),
    )
    .await;
    let r = ok(&c, "project_restore", json!({"name": "good"})).await;
    assert_eq!(r["backup"], "before-restore-1");
    assert_eq!(r["worlds"], json!(["a", "b"]));
    assert_eq!(ok(&c, "voxel_get", probe).await["voxels"][0]["material_name"], "brick_red");
    let snaps = ok(&c, "project_snapshot_list", json!({})).await;
    assert_eq!(snaps["snapshots"].as_array().unwrap().len(), 2);

    // Mistakes come back as readable errors.
    let bad = call(&c, "world_restore", json!({"id": "nothing"})).await;
    assert_eq!(bad.is_error, Some(true));
    assert_eq!(bad.structured_content.unwrap()["code"], "not_found");
    let bad = call(&c, "world_diff", json!({"from": "no-such-checkpoint"})).await;
    assert_eq!(bad.is_error, Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn script_problems_are_precise_enough_to_fix_in_one_try() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(
        &c,
        "entity_place",
        json!({"kind": "trigger", "name": "goal", "pos": [6, 0, 0], "size": [2, 2, 2]}),
    )
    .await;

    // A typo: script_write answers with the line, column and the real name.
    let w = ok(
        &c,
        "script_write",
        json!({"name": "main", "source": "game.on(\"join\", function(p)\n  game.hdu(p, \"hi\")\nend)\n"}),
    )
    .await;
    assert_eq!(w["errors"], 1, "{w}");
    assert_eq!(
        w["lines"][0],
        "scripts/main.luau:2:8: error[unknown-function] game.hdu does not exist; did you mean game.hud? (hint: the game functions are listed in the scripting reference (script_reference))",
        "{w}"
    );
    let p = &w["problems"][0];
    assert_eq!((p["line"].as_u64(), p["col"].as_u64()), (Some(2), Some(8)), "{p}");
    assert_eq!(p["code"], "unknown-function");
    assert_eq!(p["snippet"], "2 |   game.hdu(p, \"hi\")\n  |        ^^^");

    // Try a fix before saving it; names are checked against the world.
    let fixed = "game.on(\"enter\", function(t, who, name)\n  if name == \"gaol\" then game.hud(who, \"win\") end\nend)\n";
    let chk = ok(&c, "script_check", json!({"name": "main", "source": fixed})).await;
    assert_eq!((chk["errors"].as_u64(), chk["warnings"].as_u64()), (Some(0), Some(1)), "{chk}");
    assert!(
        chk["lines"][0].as_str().unwrap().starts_with(
            "scripts/main.luau:2:14: warning[unknown-trigger] there is no trigger named 'gaol' in world 'lvl'; did you mean 'goal'?"
        ),
        "{chk}"
    );
    // Not saved: the whole project still has the typo.
    let all = ok(&c, "script_check", json!({})).await;
    assert_eq!(all["errors"], 1, "{all}");

    // A runtime error in play: plain words, the event and its arguments, a
    // trace of game-script lines; play_expect no_errors shows it.
    let broken = "local function award(who)\n  local e = game.entity(999)\n  game.hud(who, e.name)\nend\ngame.on(\"enter\", function(t, who, name)\n  award(who)\nend)\n";
    let w = ok(&c, "script_write", json!({"name": "main", "source": broken})).await;
    assert_eq!(w["errors"], 0, "{w}");
    ok(&c, "play_start", json!({"bots": ["ana"]})).await;
    ok(
        &c,
        "play_step",
        json!({"ticks": 600, "inputs": [{"bot": "ana", "toward": [6, 0, 0]}], "until": {"trigger_enter": "goal"}}),
    )
    .await;
    ok(&c, "play_step", json!({"ticks": 2})).await;
    let x = ok(&c, "play_expect", json!({"expect": [{"expect": "no_errors"}]})).await;
    assert_eq!(x["passed"], false, "{x}");
    let detail = x["results"][0]["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("ERROR scripts/main.luau:3: attempt to index nil with 'name'"),
        "{detail}"
    );
    assert!(detail.contains("\n  while handling 'enter' for trigger 'goal' with ("), "{detail}");
    assert!(detail.contains("(player 'ana'), \"goal\")"), "{detail}");
    assert!(detail.contains("\n  line 3: game.hud(who, e.name)"), "{detail}");
    assert!(
        detail.contains("\n    scripts/main.luau:3 in function 'award'\n    scripts/main.luau:6 in a function"),
        "{detail}"
    );
    let ev = ok(&c, "play_events", json!({})).await;
    assert!(
        ev["log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("while handling 'enter' for trigger 'goal'")),
        "{ev}"
    );
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn feedback_pins_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "a", "generator": "flat", "params": {"height": 0, "top": "grass"}}),
    )
    .await;
    let l = ok(&c, "pin_list", json!({})).await;
    assert_eq!((l["open"].as_u64(), l["pins"].as_array().map(Vec::len)), (Some(0), Some(0)), "{l}");
    assert!(l["notes"][0].as_str().unwrap().contains("Pin tool"), "{l}");

    ok(&c, "entity_place", json!({"kind": "coin", "name": "first", "pos": [2, 0, 1]})).await;
    let p = ok(
        &c,
        "pin_add",
        json!({"pos": [1, 0, 1], "text": "Should the coin sit higher?", "camera": {"position": [5, 3, 1], "look_at": [1, 0, 1]}, "entity": 1}),
    )
    .await;
    assert_eq!(
        (p["id"].as_u64(), p["author"].as_str(), p["status"].as_str()),
        (Some(1), Some("claude"), Some("open")),
        "{p}"
    );
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [8, 0, 8], "max": [9, 1, 9]}, "material": "rock"}]}),
    )
    .await;

    let l = ok(&c, "pin_list", json!({})).await;
    let e = &l["pins"][0];
    assert_eq!(e["text"], "Should the coin sit higher?");
    assert_eq!(e["on_material"], "grass", "{l}");
    let near: Vec<&str> = e["materials_nearby"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(near[0].starts_with("dirt") && near.iter().any(|m| m.starts_with("grass")), "{l}");
    assert_eq!(
        (
            e["entities_nearby"][0]["id"].as_u64(),
            e["entities_nearby"][0]["attached"].as_bool()
        ),
        (Some(1), Some(true)),
        "{l}"
    );
    assert_eq!(e["edits_since"], 1, "{l}");
    assert_eq!(e["camera"]["position"], json!([5.0, 3.0, 1.0]));

    // Without a GPU the picture is refused with a readable error.
    let v = call(&c, "pin_view", json!({"id": 1})).await;
    assert_eq!(v.is_error, Some(true));
    assert_eq!(v.structured_content.unwrap()["code"], "gpu_unavailable");
    let v = call(&c, "pin_view", json!({"id": 9})).await;
    assert_eq!(v.structured_content.unwrap()["code"], "not_found");

    // A question back keeps it open; resolving closes it.
    let q = ok(
        &c,
        "pin_resolve",
        json!({"id": 1, "reply": "Half a metre or a full one?", "done": false}),
    )
    .await;
    assert_eq!(
        (q["status"].as_str(), q["reply_author"].as_str()),
        (Some("open"), Some("claude")),
        "{q}"
    );
    let r = ok(&c, "pin_resolve", json!({"id": 1, "reply": "Raised the coin by half a metre."})).await;
    assert_eq!(
        (r["status"].as_str(), r["reply"].as_str()),
        (Some("done"), Some("Raised the coin by half a metre.")),
        "{r}"
    );
    let e = call(&c, "pin_resolve", json!({"id": 1, "reply": "  "})).await;
    assert_eq!(e.structured_content.unwrap()["field"], "reply");
    let l = ok(&c, "pin_list", json!({})).await;
    assert_eq!(
        (l["open"].as_u64(), l["done"].as_u64(), l["pins"].as_array().map(Vec::len)),
        (Some(0), Some(1), Some(0)),
        "{l}"
    );
    let l = ok(&c, "pin_list", json!({"include_done": true})).await;
    assert_eq!(l["pins"][0]["reply"], "Raised the coin by half a metre.");
    assert_eq!(l["pins"][0]["replies"].as_array().map(Vec::len), Some(2), "{l}");
    c.cancel().await.unwrap();
}
