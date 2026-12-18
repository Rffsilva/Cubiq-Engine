//! Packaging a game for players over MCP.

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use voxel_mcp::{ServerOptions, VoxelServer};

async fn connect(root: &std::path::Path, engine_exe: Option<std::path::PathBuf>) -> RunningService<RoleClient, ()> {
    let (server, thread) = VoxelServer::new(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        engine_exe,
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

async fn err(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> String {
    let r = call(c, name, args).await;
    assert_eq!(r.is_error, Some(true), "{name} should have failed: {r:?}");
    format!("{r:?}")
}

#[tokio::test(flavor = "multi_thread")]
async fn game_package_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("games");
    std::fs::create_dir(&root).unwrap();
    let engine = d.path().join("engine-stand-in");
    std::fs::write(&engine, b"engine").unwrap();
    let c = connect(&root, Some(engine.clone())).await;

    // Needs a project, and a world to play.
    let e = err(&c, "game_package", json!({})).await;
    assert!(e.contains("failed_precondition"), "{e}");
    ok(&c, "project_create", json!({"path": "coins"})).await;
    let e = err(&c, "game_package", json!({})).await;
    assert!(e.contains("no world") && e.contains("template_apply"), "{e}");
    ok(&c, "template_apply", json!({"template": "coin_hunt", "world": "level-1"})).await;

    // By default the package goes to packages/<project> in the projects folder.
    let p = ok(&c, "game_package", json!({})).await;
    let folder = std::path::PathBuf::from(p["folder"].as_str().unwrap());
    assert_eq!(folder, root.canonicalize().unwrap().join("packages").join("coins"));
    assert_eq!(p["game"], "coins");
    assert_eq!(p["world"], "level-1");
    let script = p["start_script"].as_str().unwrap();
    assert!(["play.sh", "play.command", "play.bat"].contains(&script), "{script}");
    let program = p["program"].as_str().unwrap();
    assert_eq!(program, if cfg!(windows) { "cubiq.exe" } else { "cubiq" });
    for f in [
        script,
        program,
        "README.txt",
        "game/voxel.project.toml",
        "game/scripts/coin_hunt.luau",
    ] {
        assert!(folder.join(f).is_file(), "{f} is missing");
    }
    assert!(!folder.join("game/.voxel").exists());
    assert_eq!(std::fs::read(folder.join(program)).unwrap(), b"engine");
    let start = if cfg!(windows) {
        "play .\\game --world \"level-1\""
    } else {
        "play ./game --world 'level-1'"
    };
    let text = std::fs::read_to_string(folder.join(script)).unwrap();
    assert!(text.contains(start), "{text}");
    assert!(p["files"].as_u64().unwrap() > 5);

    // Again to the same folder, and to a named one.
    ok(&c, "game_package", json!({})).await;
    let p = ok(&c, "game_package", json!({"out": "for-sam", "world": "level-1"})).await;
    assert!(p["folder"].as_str().unwrap().ends_with("for-sam"));

    // Errors name the argument and say what to do.
    let e = err(&c, "game_package", json!({"out": d.path().join("elsewhere")})).await;
    assert!(e.contains("(argument out)") && e.contains("packages/coins"), "{e}");
    assert!(e.contains("inside the projects folder"), "{e}");
    let e = err(&c, "game_package", json!({"out": "coins/inside"})).await;
    assert!(e.contains("folder of its own"), "{e}");
    let e = err(&c, "game_package", json!({"world": "level-9"})).await;
    assert!(e.contains("level-9") && e.contains("worlds: level-1"), "{e}");

    // A server that does not know its engine program says how to do it.
    let c2 = connect(&d.path().join("other"), None).await;
    let e = err(&c2, "game_package", json!({})).await;
    assert!(e.contains("cubiq package"), "{e}");
}
