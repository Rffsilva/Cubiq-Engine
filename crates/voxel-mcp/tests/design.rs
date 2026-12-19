//! design.toml: get an example, save a design, check the project against
//! it (built things only, then with play).

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn design_then_build_then_check() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    // No design yet: an example to start from.
    let got = ok(&mut c, "design_get", json!({})).await;
    assert_eq!(got["exists"], json!(false));
    let none = c.call("design_check", json!({})).await.unwrap();
    assert!(!none.ok && none.text.contains("design_save"), "{}", none.text);

    // A bad design names the field.
    let mut d = got["design"].clone();
    d["level"][0]["has"][0]["min"] = Value::Null;
    let bad = c.call("design_save", json!({"design": d})).await.unwrap();
    assert!(!bad.ok);
    assert_eq!(bad.structured["field"], json!("design.level[0].has[0]"), "{}", bad.text);

    let design = json!({
        "title": "Tiny Coins",
        "pitch": "Grab six coins.",
        "level": [{
            "world": "main",
            "generator": "flat",
            "has": [{"kind": "coin", "min": 6}, {"prefab": "cottage", "min": 1}],
            "pacing": {"novices_win": true}
        }],
        "assets": {"screens": ["coin_hunt_hud"]}
    });
    let saved = ok(&mut c, "design_save", json!({"design": design})).await;
    assert_eq!(saved["lines"], json!(7));
    assert!(tmp.path().join("game/design.toml").exists());
    assert_eq!(ok(&mut c, "design_get", json!({})).await["exists"], json!(true));

    // Nothing built yet.
    let r = ok(&mut c, "design_check", json!({"play": false})).await;
    assert_eq!(r["done"], json!(0), "{r}");
    assert!(r["next"].as_str().unwrap().contains("world_create"), "{r}");

    // Build most of it.
    ok(
        &mut c,
        "template_apply",
        json!({"template": "coin_hunt", "world": "main", "options": {"coins": 6, "size": 40, "intro": false}}),
    )
    .await;
    let r = ok(&mut c, "design_check", json!({"play": false})).await;
    assert_eq!(r["total"], json!(5), "{r}");
    assert_eq!(r["done"], json!(4), "{r}");
    assert!(r["next"].as_str().unwrap().contains("cottage"), "{r}");

    // The rest, then play it.
    ok(&mut c, "library_add", json!({"names": ["cottage"]})).await;
    ok(
        &mut c,
        "edit",
        json!({"ops": [{"op": "stamp", "prefab": "cottage", "at": [30, 0, 30]}]}),
    )
    .await;
    let r = ok(&mut c, "design_check", json!({})).await;
    assert_eq!(r["complete"], json!(true), "{r}");
    assert_eq!(r["percent"], json!(100));
}
