//! Grass, leaves and fur over MCP: which materials have strands, giving
//! them to one, changing and removing them, and the wind.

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

async fn material(c: &RunningService<RoleClient, ()>, name: &str) -> Value {
    let l = ok(c, "material_list", json!({})).await;
    let all = l["materials"].as_array().unwrap();
    all.iter()
        .find(|m| m["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("no {name}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn strands_are_given_changed_and_taken_away() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    let world = json!({"name": "lvl", "generator": "flat", "params": {"height": 0}});
    ok(&c, "world_create", world).await;

    // Built-in ones.
    assert_eq!(material(&c, "grass").await["strands"]["kind"], "grass");
    assert_eq!(material(&c, "leaves").await["strands"]["kind"], "leaves");
    assert!(material(&c, "rock").await["strands"].is_null());

    // A new material with fur; changing its colour keeps the fur.
    let fur = json!({"name": "bear", "color": "#6b4a2f", "strands": {"kind": "fur", "length": 0.09}});
    let m = ok(&c, "material_define", fur).await;
    assert_eq!(m["strands"]["kind"], "fur", "{m}");
    let m = ok(&c, "material_define", json!({"name": "bear", "color": "#222222"})).await;
    assert_eq!(m["strands"]["kind"], "fur", "{m}");

    // A built-in one, bare and back.
    let bare = json!({"material": "grass", "strands": {"kind": "none"}});
    assert!(ok(&c, "material_strands", bare).await["strands"].is_null());
    assert!(material(&c, "grass").await["strands"].is_null());
    ok(&c, "project_close", json!({})).await;
    ok(&c, "project_open", json!({"path": "g"})).await;
    assert!(material(&c, "grass").await["strands"].is_null(), "saved with the project");
    assert_eq!(material(&c, "bear").await["strands"]["kind"], "fur");
    let m = ok(&c, "material_strands", json!({"material": "grass"})).await;
    assert_eq!(m["strands"]["kind"], "grass", "{m}");

    // Mistakes say what is wrong.
    let bad = json!({"material": "grass", "strands": {"kind": "grass", "length": 40}});
    let r = call(&c, "material_strands", bad).await;
    assert_eq!(r.is_error, Some(true));
    assert!(format!("{r:?}").contains("length"), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn wind_is_part_of_the_lighting() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    let world = json!({"name": "lvl", "generator": "flat", "params": {"height": 0}});
    ok(&c, "world_create", world).await;
    ok(&c, "lighting_set", json!({"wind": 3, "wind_heading": 90})).await;
    let l = ok(&c, "lighting_get", json!({})).await;
    assert!(l.to_string().contains("\"wind\":3"), "{l}");
}
