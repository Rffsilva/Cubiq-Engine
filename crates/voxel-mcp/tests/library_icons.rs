//! Starter-library icons over MCP: a sheet of icons, and PNGs saved into
//! the game for its own screens.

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
    let (a, b) = tokio::io::duplex(1 << 22);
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

#[tokio::test(flavor = "multi_thread")]
async fn library_icons_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let r = call(&c, "project_create", json!({"path": "g"})).await;
    assert_ne!(r.is_error, Some(true), "{r:?}");

    let r = call(
        &c,
        "library_icon",
        json!({"names": ["chest", "knight", "bell", "fire"], "size": 64, "save": true}),
    )
    .await;
    assert_ne!(r.is_error, Some(true), "{r:?}");
    assert!(format!("{:?}", r.content).contains("image/png"));
    let data = r.structured_content.unwrap();
    let icons = data["icons"].as_array().unwrap();
    assert_eq!(icons.len(), 4);
    assert_eq!(icons[1]["kind"], "character");
    for i in icons {
        let path = d.path().join("g").join(i["path"].as_str().unwrap());
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[1..4], b"PNG", "{}", path.display());
    }

    let r = call(&c, "library_icon", json!({"names": ["no_such_item"]})).await;
    assert_eq!(r.is_error, Some(true));
    let r = call(&c, "library_icon", json!({"names": ["chest"], "size": 2000})).await;
    assert_eq!(r.is_error, Some(true));
}
