//! Voxels from the agent's own program over MCP: a NumPy array put into
//! the world and saved as a prefab, and arrays that do not fit.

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

/// What `numpy.save` writes for a uint8 array in C order.
fn npy(size: [usize; 3], at: impl Fn(usize, usize, usize) -> u8) -> Vec<u8> {
    let mut head = format!(
        "{{'descr': '|u1', 'fortran_order': False, 'shape': ({}, {}, {}), }}",
        size[0], size[1], size[2]
    );
    while (10 + head.len() + 1) % 64 != 0 {
        head.push(' ');
    }
    head.push('\n');
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    out.extend((head.len() as u16).to_le_bytes());
    out.extend(head.as_bytes());
    for x in 0..size[0] {
        for y in 0..size[1] {
            for z in 0..size[2] {
                out.push(at(x, y, z));
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn an_array_becomes_land_and_a_prefab() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "lvl", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    let dir = d.path().join("g/assets/import");
    std::fs::create_dir_all(&dir).unwrap();
    // 80 x 40 x 64 voxels: 1 m of rock, grass on it, a hole through both.
    let land = npy([80, 40, 64], |x, y, z| match (x, y, z) {
        (32..48, 0..17, 16..32) => 1,
        (_, 0..16, _) => 2,
        (_, 16, _) => 3,
        _ => 0,
    });
    std::fs::write(dir.join("land.npy"), &land).unwrap();
    let r = ok(
        &c,
        "voxels_import",
        json!({"path": "assets/import/land.npy", "materials": ["keep", "air", "stone", "grass"], "at": [4, 0, 8]}),
    )
    .await;
    assert_eq!(r["size"], json!([80, 40, 64]));
    assert_eq!(r["emptied"], json!(16 * 17 * 16));
    let r = ok(&c, "ground_height", json!({"points": [[4.5, 8.5], [6.5, 9.5]]})).await;
    let h = |i: usize| r["samples"][i]["height"].as_f64().unwrap_or_else(|| panic!("{r}"));
    assert!((h(0) - 1.0625).abs() < 1e-6, "{r}");
    assert!(h(1).abs() < 1e-6, "the hole: {r}");
    // As a prefab of fine voxels.
    let r = ok(
        &c,
        "voxels_import",
        json!({"path": "assets/import/land.npy", "materials": ["keep", "air", "stone", "grass"], "prefab": "slab", "detail": 16}),
    )
    .await;
    assert_eq!(r["prefab"]["detail"], json!(16), "{r}");
    // A number without a name, and a file that is no array.
    let r = call(
        &c,
        "voxels_import",
        json!({"path": "assets/import/land.npy", "materials": ["keep", "air"], "at": [0, 0, 0]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    std::fs::write(dir.join("bad.npy"), &land[..200]).unwrap();
    let r = call(
        &c,
        "voxels_import",
        json!({"path": "assets/import/bad.npy", "materials": ["keep", "air", "stone", "grass"], "at": [0, 0, 0]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
}
