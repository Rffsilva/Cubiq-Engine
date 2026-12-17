//! Splines over MCP: preview a road without changing the world, then
//! build it with the edit tool.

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

#[tokio::test(flavor = "multi_thread")]
async fn preview_then_build_a_road() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    let road = json!({"kind": "road", "points": [[0, 0, 0], [12, 0, 4], [24, 0, 0]], "width": 4});

    let p = ok(&c, "spline_preview", json!({"spline": road})).await;
    assert_eq!(p["kind"], "road");
    let len = p["length_m"].as_f64().unwrap();
    assert!(len > 24.0 && len < 30.0, "{p}");
    assert_eq!(p["steepest_slope_percent"], 0.0);
    assert!(p["area_m2"].as_f64().unwrap() > 90.0);
    assert!(p["area_changed_m2"].as_f64().unwrap() > p["area_m2"].as_f64().unwrap());
    assert!(p["warnings"].as_array().unwrap().is_empty(), "{p}");
    assert!(d.path().join("g").join(p["path"].as_str().unwrap()).exists());
    // The preview built nothing.
    let v = ok(&c, "voxel_get", json!({"points": [[12, -0.05, 4]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "grass", "{v}");

    // A ramp far steeper than a road should be is flagged.
    let steep = ok(
        &c,
        "spline_preview",
        json!({"spline": {"points": [[0, 0, 0], [20, 8, 0]], "follow_ground": false}}),
    )
    .await;
    assert!(steep["steepest_slope_percent"].as_f64().unwrap() > 30.0);
    assert_eq!(steep["warnings"].as_array().unwrap().len(), 2, "{steep}");
    // A river with no water material says so.
    let river = ok(
        &c,
        "spline_preview",
        json!({"spline": {"kind": "river", "points": [[0, 0, 0], [20, 0, 0]]}}),
    )
    .await;
    assert!(river["notes"][0].as_str().unwrap().contains("water"), "{river}");
    // Bad input is a readable error.
    let bad = call(&c, "spline_preview", json!({"spline": {"points": [[0, 0, 0]]}})).await;
    assert_eq!(bad.is_error, Some(true));

    // Build it: the same object with "op" added.
    let mut op = road.clone();
    op["op"] = json!("spline");
    ok(&c, "edit", json!({"ops": [op], "label": "road"})).await;
    let v = ok(&c, "voxel_get", json!({"points": [[12, -0.05, 4]]})).await;
    assert_eq!(v["voxels"][0]["material_name"], "asphalt", "{v}");
}
