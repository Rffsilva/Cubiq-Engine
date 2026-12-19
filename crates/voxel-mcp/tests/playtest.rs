//! playtest_report: bots of three skills play a game; the report scores
//! it, finds design problems and pins them.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn start(root: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    let a = c.call("project_create", json!({"path": "game"})).await.unwrap();
    assert!(a.ok, "{}", a.text);
    c
}

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_coin_hunt_plays_at_three_skills() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    ok(
        &mut c,
        "template_apply",
        json!({"template": "coin_hunt", "world": "main", "options": {"coins": 6, "size": 40, "intro": false}}),
    )
    .await;
    let r = ok(&mut c, "playtest_report", json!({"pin": true})).await;
    let runs = r["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 3, "{r}");
    let skills: Vec<&str> = runs.iter().map(|x| x["skill"].as_str().unwrap()).collect();
    assert_eq!(skills, ["expert", "casual", "novice"]);
    assert!(runs.iter().all(|x| x["passed"] == json!(true)), "{r}");
    let expert = runs[0]["seconds_to_win"].as_f64().unwrap();
    let novice = runs[2]["seconds_to_win"].as_f64().unwrap();
    assert!(novice > expert, "novices should be slower: {novice} vs {expert}");
    assert_eq!(r["scores"]["completable"], json!(100));
    assert!(r["summary"].as_str().unwrap().contains("overall"));
    assert_eq!(
        r["difficulty_curve"].as_array().unwrap().len(),
        runs[0]["goals"].as_u64().unwrap() as usize
    );
    // Problems with a place got a pin.
    for p in r["problems"].as_array().unwrap() {
        assert_eq!(p["at"].is_null(), p["pin"].is_null(), "{p}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_world_has_nothing_to_do() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    ok(
        &mut c,
        "world_create",
        json!({"name": "main", "generator": "flat", "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    let r = ok(&mut c, "playtest_report", json!({"skills": ["expert"]})).await;
    let first = &r["problems"][0];
    assert_eq!(first["kind"], json!("nothing_to_do"), "{r}");
    assert_eq!(first["severity"], json!("high"));
    assert_eq!(r["scores"]["challenge"], json!(0));
}
