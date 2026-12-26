//! Problems found by building real games through MCP, kept fixed: kit
//! behaviours are not "missing", entities by name, buried entities, plain
//! messages for bad arguments, and game_check bots that fight.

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

fn text(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn building_a_coin_hunt_by_hand() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "hill", "generator": "flat", "params": {"height": 0, "top": "grass"}}),
    )
    .await;
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "sphere", "center": [0, -6, 20], "radius": 12}, "material": "dirt"}]}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, -4]})).await;
    // One coin on the ground, one inside the hill.
    ok(
        &c,
        "entity_place",
        json!({"kind": "coin", "name": "coin1", "pos": [6, 0.5, -4], "script": "kit/pickup"}),
    )
    .await;
    ok(
        &c,
        "entity_place",
        json!({"kind": "coin", "name": "coin2", "pos": [0, 0.5, 20], "script": "kit/pickup"}),
    )
    .await;

    // Kit behaviours are built in: not reported missing.
    let w = ok(&c, "world_describe", json!({})).await;
    let notes = w["notes"].to_string();
    assert!(!notes.contains("does not exist"), "{notes}");
    // The buried coin is, with the height to move it to.
    assert!(notes.contains("'coin2' is buried inside dirt"), "{notes}");
    // Neither are stamped prefabs, nor the world's game_check settings.
    ok(&c, "library_add", json!({"names": ["lamp_post"]})).await;
    ok(
        &c,
        "edit",
        json!({"ops": [{"op": "stamp", "prefab": "lamp_post", "at": [30, 0, 30]}]}),
    )
    .await;
    std::fs::create_dir_all(d.path().join("g/tests/checks")).unwrap();
    std::fs::write(d.path().join("g/tests/checks/hill.json"), r#"{"win": {"score": 3}, "run": true}"#).unwrap();
    let o = ok(&c, "project_overview", json!({})).await;
    assert!(!o["warnings"].to_string().contains("kit/pickup"), "{o}");
    assert!(
        !o["warnings"].to_string().contains("stamp") && !o.to_string().contains("BROKEN"),
        "{o}"
    );

    // Entities are changed and deleted by name.
    let e = ok(&c, "entity_update", json!({"entity": "coin2", "pos": [0, 6.5, 20]})).await;
    assert_eq!(e["pos"], json!([0.0, 6.5, 20.0]));
    let r = call(&c, "entity_update", json!({"entity": "coin9"})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("coin1, coin2"), "{}", text(&r));
    let r = call(&c, "entity_update", json!({"pos": [0, 0, 0]})).await;
    assert!(text(&r).contains("give its id or its name"), "{}", text(&r));
    ok(&c, "entity_delete", json!({"entity": "coin1"})).await;
    let list = ok(&c, "entity_list", json!({})).await;
    assert!(!list.to_string().contains("coin1"), "{list}");

    // Arguments that do not fit get a plain message with a call to copy.
    let r = call(&c, "ground_height", json!({})).await;
    assert!(text(&r).contains("missing field `points`"), "{}", text(&r));
    // A setting a tool does not have is refused, not ignored, and named
    // with the one that was meant, also deep inside.
    let r = call(&c, "entity_list", json!({"knd": "coin"})).await;
    assert_eq!(r.is_error, Some(true));
    let r = call(
        &c,
        "edit",
        json!({"ops": [{"op": "stamp", "prefab": "lamp_post", "at": [0, 0, 0], "rotate": 90}]}),
    )
    .await;
    assert!(text(&r).contains("did you mean `rotation`"), "{}", text(&r));
    let r = call(&c, "ground_height", json!({"x": 1})).await;
    assert_eq!(r.is_error, Some(true));
    let t = text(&r);
    assert!(
        t.contains("unknown setting `x`")
            && t.contains("Nothing was done")
            && t.contains("Required: points")
            && t.contains("ground_height {"),
        "{t}"
    );
    // Examples have the right shapes, also for tools without one written out.
    // Help tells what goes into the types the inputs name.
    let h = ok(&c, "tool_help", json!({"tool": "play_step"})).await;
    assert!(h["tool"]["types"].to_string().contains("click ("), "{h}");
    let h = ok(&c, "tool_help", json!({"tool": "world_check"})).await;
    assert_eq!(h["tool"]["example"]["checks"][0]["at"], json!([0, 0, 0]), "{h}");
}

#[tokio::test(flavor = "multi_thread")]
async fn game_check_fights_through_an_arena() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "template_apply",
        json!({"template": "arena_survival", "world": "arena", "options": {"size": 24, "waves": 1, "intro": false}}),
    )
    .await;
    // The template announces the win on its game screen ("You survived!").
    let r = ok(
        &c,
        "game_check",
        json!({"win": {"hud_contains": "you survived"}, "save_as": "survive"}),
    )
    .await;
    assert_eq!(r["passed"], true, "{}", r["summary"]);
    let f = &r["fight"];
    assert!(
        f["attacks"].as_u64().unwrap() > 0 && f["enemies_beaten"].as_u64().unwrap() > 0,
        "{f}"
    );
    assert!(r["summary"].as_str().unwrap().contains("The bots fought"), "{}", r["summary"]);
    // The saved run replays: the HUD check ignores case and reads the screen.
    assert_eq!(r["saved_test"]["replay_passed"], true, "{}", r["saved_test"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn game_check_plays_quests_with_saved_settings() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(&c, "template_apply", json!({"template": "village", "world": "home"})).await;
    // template_apply saved what winning looks like, so no goals or win here.
    assert!(d.path().join("g/tests/checks/home.json").is_file());
    let r = ok(&c, "game_check", json!({})).await;
    assert_eq!(r["passed"], true, "{}", r["summary"]);
    let notes = r["notes"].to_string();
    assert!(notes.contains("saved check settings"), "{notes}");
    let q = &r["quests"];
    assert!(
        q["done"].as_u64().unwrap() >= 1 && q["done"] == q["quests"],
        "the bot should finish every quest: {q}"
    );
    // remember: true writes the settings of this call.
    let r = ok(
        &c,
        "game_check",
        json!({"win": {"message_contains": "drove off"}, "time_limit_s": 150, "remember": true}),
    )
    .await;
    assert_eq!(r["passed"], true, "{}", r["summary"]);
    let saved = std::fs::read_to_string(d.path().join("g/tests/checks/home.json")).unwrap();
    assert!(saved.contains("drove off") && saved.contains("150"), "{saved}");
}

#[tokio::test(flavor = "multi_thread")]
async fn game_check_jumps_gaps_and_rides_platforms() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "template_apply",
        json!({"template": "parkour", "world": "course", "options": {"platforms": 12, "moving": 2, "intro": false}}),
    )
    .await;
    // Paths across gaps are marked, and none goes down past the kill zone.
    let r = ok(&c, "game_check", json!({})).await;
    assert_eq!(r["passed"], true, "{}", r["summary"]);
    let finish = r["goals"].as_array().unwrap().iter().find(|g| g["name"] == "finish").unwrap();
    assert_eq!(finish["reached"], true, "{finish}");
}

#[tokio::test(flavor = "multi_thread")]
async fn prefabs_from_shapes_need_no_world() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    // A tree: a trunk and a crown, with a hole carved through the crown.
    let p = ok(
        &c,
        "prefab_from_shapes",
        json!({"name": "tree", "parts": [
            {"shape": {"kind": "cylinder", "base": [0, 0, 0], "height": 2.0, "radius": 0.125}, "material": "bark"},
            {"shape": {"kind": "sphere", "center": [0, 2.5, 0], "radius": 1.0}, "material": "leaves"},
            {"shape": {"kind": "box", "min": [-0.25, 2.25, -1.5], "max": [0.25, 2.75, 1.5]}, "carve": true}
        ]}),
    )
    .await;
    // 2 m wide (the crown), 3.5 m tall (trunk to the top of the crown);
    // along z the tunnel cut away the crown's outermost voxels.
    assert_eq!(p["size"], json!([32, 56, 30]), "{p}");
    let names: Vec<&str> = p["materials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"bark") && names.contains(&"leaves"), "{names:?}");
    // Mistakes get plain answers.
    let r = call(
        &c,
        "prefab_from_shapes",
        json!({"name": "bad", "parts": [{"shape": {"kind": "sphere", "center": [0, 0, 0], "radius": 1}}]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("material"), "{}", text(&r));
    // Finer voxels for rig parts: detail 2 keeps 3.125 cm voxels.
    let p = ok(
        &c,
        "prefab_from_shapes",
        json!({"name": "sleeve", "detail": 2, "parts": [
            {"shape": {"kind": "box", "min": [0, 0, 0], "max": [0.25, 0.5, 0.25]}, "material": "bark"}
        ]}),
    )
    .await;
    assert_eq!(p["detail"], json!(2), "{p}");
    assert_eq!(p["size"], json!([4, 8, 4]), "world-size copy: {p}");
    let r = call(
        &c,
        "prefab_from_shapes",
        json!({"name": "huge", "detail": 4, "parts": [
            {"shape": {"kind": "box", "min": [0, 0, 0], "max": [3, 1, 1]}, "material": "bark"}
        ]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("detail 4"), "{}", text(&r));
}
