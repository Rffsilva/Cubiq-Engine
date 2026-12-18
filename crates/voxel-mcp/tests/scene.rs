//! world_summary and scenes over MCP, end to end: the guide's own
//! example scene is checked, built, described, exported and rebuilt.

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

/// The example scene printed in the agent guide.
fn guide_scene() -> Value {
    // A Windows checkout may have CRLF line ends.
    let guide = include_str!("../src/guide.md").replace("\r\n", "\n");
    let section = &guide[guide.find("## Describe a world and write whole levels as scenes").unwrap()..];
    let start = section.find("```json\n").unwrap() + 8;
    let end = start + section[start..].find("```").unwrap();
    serde_json::from_str(&section[start..end]).expect("the guide's example scene is JSON")
}

#[tokio::test(flavor = "multi_thread")]
async fn describe_and_scenes_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let scene = guide_scene();

    let r = call(&c, "world_summary", json!({})).await;
    assert_eq!(r.is_error, Some(true), "no project yet");
    ok(&c, "project_create", json!({"path": "g"})).await;

    // The guide's example is right as written.
    let check = ok(&c, "scene_check", json!({"scene": scene})).await;
    assert_eq!(check["ok"], true, "{check}");
    assert_eq!(check["problems"], json!([]), "{check}");
    assert_eq!(check["ops"]["fill"], 3);

    // Mistakes come back all at once, with step, id, field and hint.
    let mut bad = scene.clone();
    bad["steps"][1]["material"] = json!("marble");
    bad["steps"][11]["script"] = json!("kit/jetpack");
    bad["steps"][9]["on_grund"] = json!(true);
    let check = ok(&c, "scene_check", json!({"scene": bad})).await;
    assert_eq!((check["ok"].clone(), check["errors"].clone()), (json!(false), json!(3)), "{check}");
    let fields: Vec<&str> = check["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["steps[1].material", "steps[9].on_grund", "steps[11].script"]);
    assert_eq!(check["problems"][0]["id"], "hut-walls");
    assert!(
        check["problems"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("project materials: plaster"),
        "{check}"
    );
    let r = call(&c, "scene_apply", json!({"scene": bad, "world": "garden"})).await;
    assert_eq!(r.is_error, Some(true));
    let e = r.structured_content.unwrap();
    assert_eq!(e["code"], "invalid_argument");
    assert!(e["message"].as_str().unwrap().contains("nothing was changed"), "{e}");
    assert_eq!(ok(&c, "world_list", json!({})).await["worlds"], json!([]), "no world was made");

    // Save it, then build it by name into a world that does not exist.
    let saved = ok(&c, "scene_save", json!({"name": "garden", "scene": scene})).await;
    assert_eq!(
        (saved["scene"]["steps"].clone(), saved["check"]["ok"].clone()),
        (json!(13), json!(true))
    );
    assert_eq!(ok(&c, "scene_list", json!({})).await["scenes"][0]["name"], "garden");
    assert_eq!(
        ok(&c, "scene_get", json!({"name": "garden"})).await["scene"]["steps"],
        scene["steps"]
    );
    let made = ok(&c, "scene_apply", json!({"name": "garden", "world": "garden"})).await;
    assert_eq!(
        (made["created_world"].clone(), made["steps_applied"].clone()),
        (json!(true), json!(13)),
        "{made}"
    );
    assert_eq!(made["entity_ids"].as_array().unwrap().len(), 4);
    let start = made["steps"].as_array().unwrap().iter().find(|s| s["id"] == "start").unwrap();
    assert!(start["entity"].is_u64() && start["pos"][1].as_f64().unwrap().abs() < 0.3, "{start}");

    // The world is what the scene says.
    let v = ok(
        &c,
        "voxel_get",
        json!({"points": [[-2.8, 1.5, 11], [0, 1, 8.2], [0, 1, 11], [2.8, 1.5, 11], [0, 3.2, 11]]}),
    )
    .await;
    let mats: Vec<&str> = v["voxels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["material_name"].as_str().unwrap())
        .collect();
    assert_eq!(mats, ["plaster", "air", "air", "window", "roof"]);
    let hist = ok(&c, "history_list", json!({})).await;
    assert_eq!(hist["items"][0]["label"], "scene garden");

    // One call tells an agent what is there.
    let w = ok(&c, "world_summary", json!({})).await;
    assert_eq!((w["world"].clone(), w["generator"].clone()), (json!("garden"), json!("flat")));
    assert!(w["terrain"].as_str().unwrap().starts_with("flat ground at y = 0"));
    assert_eq!(w["entities"]["total"], 4);
    assert_eq!(w["entities"]["kinds"][0]["kind"], "spawn");
    assert_eq!(w["entities"]["kinds"][2]["items"][0]["script"], "kit/pickup");
    assert_eq!(w["assets"]["scenes"]["names"], json!(["garden"]));
    assert_eq!(w["assets"]["materials"]["names"], json!(["plaster"]));
    assert_eq!(w["lighting"]["time"], 18.0);
    assert!(w["edited"][1][1].as_f64().unwrap() >= 3.4, "the roof: {w}");
    let cells = w["grid"]["cells"].as_array().unwrap();
    assert!(
        cells
            .iter()
            .any(|c| c["edits"].as_u64().unwrap_or(0) >= 5 && c["entities"].as_u64().unwrap_or(0) >= 1),
        "{w}"
    );
    assert_eq!(w["problems"], json!([]), "{w}");
    assert!(
        w.to_string().len() < 6000,
        "small enough to read in one go: {} bytes",
        w.to_string().len()
    );

    // Problems: a script with an error, an entity using a script that
    // does not exist, and one buried in the ground.
    ok(&c, "script_write", json!({"name": "broken", "source": "local x = = 1"})).await;
    ok(
        &c,
        "entity_place",
        json!({"kind": "door", "name": "gate", "pos": [5, 0, 0], "script": "opener"}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "prop", "name": "lost", "pos": [8, -4, 0]})).await;
    let w = ok(&c, "world_summary", json!({"detail": 0})).await;
    let kinds: Vec<&str> = w["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["underground", "script", "script"], "{w}");
    assert!(w["problems"][1]["message"].as_str().unwrap().contains("broken"), "{w}");
    assert!(w["problems"][2]["message"].as_str().unwrap().contains("opener"), "{w}");
    assert!(w.get("grid").is_none());
    let r = call(&c, "world_summary", json!({"box": {"min": [0, 0], "max": [1e9, 5]}})).await;
    assert_eq!(r.structured_content.unwrap()["field"], "box");

    // Export, and rebuild the level in another world from the export.
    let x = ok(&c, "scene_export", json!({"save_as": "garden-export"})).await;
    assert_eq!(x["saved"], "assets/scenes/garden-export.json");
    assert_eq!(x["entities"], 6);
    assert!(
        x["skipped_ops"].as_u64().unwrap() >= 1,
        "the path and the lawn texture are raw voxels: {x}"
    );
    assert!(x["notes"][0].as_str().unwrap().contains("left out"));
    let steps = x["scene"]["steps"].as_array().unwrap();
    assert!(steps.iter().any(|s| s["op"] == "fill" && s["material"] == "plaster"), "{x}");
    assert!(d.path().join("g/assets/scenes/garden-export.json").exists());
    let copy = ok(&c, "scene_apply", json!({"name": "garden-export", "world": "garden-2"})).await;
    assert_eq!(copy["created_world"], true);
    assert_eq!(
        copy["warnings"].as_array().unwrap().len(),
        1,
        "the missing script is a warning: {copy}"
    );
    let v = ok(&c, "voxel_get", json!({"points": [[-2.8, 1.5, 11], [0, 1, 11], [0, 3.2, 11]]})).await;
    let mats: Vec<&str> = v["voxels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["material_name"].as_str().unwrap())
        .collect();
    assert_eq!(mats, ["plaster", "air", "roof"]);
    let e2 = ok(&c, "entity_list", json!({})).await;
    ok(&c, "world_open", json!({"name": "garden"})).await;
    assert_eq!(ok(&c, "entity_list", json!({})).await, e2, "the same entities in both worlds");

    // A few steps only, into the open world; then the voxels undone.
    let part = ok(
        &c,
        "scene_apply",
        json!({"scene": {"steps": [
            {"id": "a", "op": "fill", "shape": {"kind": "box", "min": [20, 0, 20], "max": [21, 1, 21]}, "material": "rock"},
            {"id": "b", "op": "fill", "shape": {"kind": "box", "min": [24, 0, 20], "max": [25, 1, 21]}, "material": "rock"}
        ]}, "only": ["b"]}),
    )
    .await;
    assert_eq!((part["scene"].clone(), part["steps_applied"].clone()), (json!("inline"), json!(1)));
    let v = ok(&c, "voxel_get", json!({"points": [[20.5, 0.5, 20.5], [24.5, 0.5, 20.5]]})).await;
    assert_eq!(
        (v["voxels"][0]["solid"].clone(), v["voxels"][1]["solid"].clone()),
        (json!(false), json!(true))
    );
    ok(&c, "undo", json!({})).await;
    let v = ok(&c, "voxel_get", json!({"points": [[24.5, 0.5, 20.5]]})).await;
    assert_eq!(v["voxels"][0]["solid"], false);

    ok(&c, "scene_delete", json!({"name": "garden-export"})).await;
    assert_eq!(call(&c, "scene_get", json!({"name": "garden-export"})).await.is_error, Some(true));
    c.cancel().await.unwrap();
}
