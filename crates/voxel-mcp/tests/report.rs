//! report_make over MCP: one self-contained HTML page for the owner.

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

/// A plain 1600 x 800 PNG, wider than a report keeps.
fn wide_png() -> Vec<u8> {
    let img = voxel_api::render::Image {
        width: 1600,
        height: 800,
        rgba: [30u8, 120, 220, 255].repeat(1600 * 800),
    };
    voxel_mcp::image::encode_png(&img).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn report_make_builds_one_self_contained_page() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    ok(&c, "project_create", json!({"path": "g", "description": "report test"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "a", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(
        &c,
        "edit",
        json!({"label": "red tower", "ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [2, 6, 2]}, "material": "rock"}]}),
    )
    .await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [5, 1, 5]})).await;
    let shot = d.path().join("g/.voxel/renders/shot.png");
    std::fs::create_dir_all(shot.parent().unwrap()).unwrap();
    std::fs::write(&shot, wide_png()).unwrap();

    let r = ok(
        &c,
        "report_make",
        json!({
            "title": "Tower <built> & tested",
            "summary": "I built a stone tower next to the spawn.\n\nHave a look at the picture below.",
            "sections": [
                {"heading": "The tower", "text": "- six metres tall\n- made of rock", "images": [".voxel/renders/shot.png", ".voxel/renders/missing.png"]},
                {"heading": "Numbers", "table": [["thing", "value", "ok"], ["height", 6, true], ["width", 2, false]]}
            ],
            "include": {"overview": true, "changes_since": 0, "pins": true, "map": true}
        }),
    )
    .await;
    assert_eq!(r["path"], ".voxel/reports/tower-built-tested.html");
    let sections: Vec<&str> = r["sections"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    assert_eq!(
        sections,
        [
            "Summary",
            "The tower",
            "Numbers",
            "The project at a glance",
            "What changed",
            "Your pins"
        ]
    );
    assert_eq!(r["images"], 1);
    let notes = r["notes"].to_string();
    assert!(notes.contains("map: skipped"), "{notes}");
    assert!(notes.contains("missing.png"), "{notes}");
    assert!(notes.contains("scaled from 1600x800 to 1000x500"), "{notes}");

    let html = std::fs::read_to_string(d.path().join("g").join(r["path"].as_str().unwrap())).unwrap();
    assert_eq!(html.len() as u64, r["bytes"].as_u64().unwrap());
    assert!(html.len() < 15 * 1024 * 1024);
    // Self-contained: nothing loaded from outside the file.
    let lower = html.to_ascii_lowercase();
    for bad in [
        "src=\"http",
        "href=\"http",
        "src='http",
        "href='http",
        "<link",
        "<script",
        "url(http",
        "@import",
    ] {
        assert!(!lower.contains(bad), "page loads something from outside: {bad}");
    }
    assert!(html.contains("<title>Tower &lt;built&gt; &amp; tested</title>"));
    assert!(html.contains("width=device-width"));
    assert!(html.contains("prefers-color-scheme:dark"));
    assert!(html.contains("src=\"data:image/png;base64,"));
    assert!(html.contains("<li>six metres tall</li>"));
    assert!(html.contains("<td>6</td>"));
    assert!(html.contains("red tower"), "the changes list names the edit");
    assert!(html.contains("No pins in this world."));
    for h in &sections {
        assert!(html.contains(&format!("{}</h2>", h)), "missing section {h}");
    }

    // Bad input is refused with the field named.
    let bad = call(&c, "report_make", json!({"title": "x", "summary": "y", "name": "Not OK!"})).await;
    assert_eq!(bad.is_error, Some(true));
    let bad = call(
        &c,
        "report_make",
        json!({"title": "x", "summary": "y", "sections": [{"heading": "t", "images": ["../../etc/passwd"]}]}),
    )
    .await;
    assert_ne!(
        bad.is_error,
        Some(true),
        "a path outside the project is left out with a note, not an error"
    );
    assert!(bad.structured_content.unwrap()["notes"].to_string().contains("left out"));

    let l = ok(&c, "report_list", json!({})).await;
    let names: Vec<&str> = l["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"tower-built-tested") && names.contains(&"x"), "{names:?}");
    let t = l["reports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "tower-built-tested")
        .unwrap();
    assert_eq!(t["title"], "Tower <built> & tested");
}
