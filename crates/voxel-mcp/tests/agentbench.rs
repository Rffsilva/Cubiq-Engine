//! The agent benchmark: reference solutions score full marks, a starting
//! project does not, the call log records calls, and agent_bench_score
//! works over MCP.

use serde_json::json;
use voxel_mcp::agentbench;
use voxel_mcp::client::InProcess;
use voxel_mcp::{ServerOptions, calllog};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quick_tasks_replay_to_full_marks() {
    let tmp = tempfile::tempdir().unwrap();
    for id in ["dusk-town", "fix-the-win"] {
        let t = agentbench::task(id).unwrap();
        let s = agentbench::replay(&t, &tmp.path().join(id)).await.unwrap();
        assert!(s.passed, "{}", s.table());
        assert_eq!(s.points, s.max_points);
        assert_eq!(s.effort.as_ref().unwrap().calls, t.solution.len());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn score_over_mcp_with_a_call_log() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("calls.jsonl");
    // This test binary has only this test that reads the variable.
    unsafe { std::env::set_var(calllog::ENV, &log) };
    let task = agentbench::task("dusk-town").unwrap();
    let dir = tmp.path().join("game");
    agentbench::setup(&task, &dir).await.unwrap();

    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        open: Some("game".into()),
        ..Default::default()
    })
    .await
    .unwrap();
    let list = c.call("agent_bench_list", json!({})).await.unwrap();
    assert!(list.ok, "{}", list.text);
    assert!(list.structured["tasks"].as_array().unwrap().len() >= 6);
    // An agent at work on a task must not read its answers here.
    for t in list.structured["tasks"].as_array().unwrap() {
        assert!(t["brief"].is_string() && t.get("checks").is_none(), "{t}");
    }
    let bad = c.call("world_open", json!({"name": "no-such-world"})).await.unwrap();
    assert!(!bad.ok);
    c.call("world_create", json!({"name": "town", "generator": "flat", "make_default": true}))
        .await
        .unwrap();
    c.call("lighting_set", json!({"time": 18})).await.unwrap();

    let s = c.call("agent_bench_score", json!({"task": "dusk-town"})).await.unwrap();
    assert!(s.ok, "{}", s.text);
    let points = s.structured["points"].as_u64().unwrap();
    assert_eq!(points, 30, "only the evening light is done: {}", s.text);
    assert_eq!(s.structured["passed"], json!(false));
    let effort = &s.structured["effort"];
    assert!(effort["calls"].as_u64().unwrap() >= 4, "{effort}");
    assert!(effort["failed_calls"].as_u64().unwrap() >= 1, "{effort}");

    let records = calllog::read(&log).unwrap();
    assert!(records.iter().any(|r| r.tool == "world_open" && !r.ok && r.error.is_some()));
    assert!(records.iter().any(|r| r.tool == "lighting_set" && r.ok && r.out_bytes > 0));

    let bad_task = c.call("agent_bench_score", json!({"task": "nope"})).await.unwrap();
    assert!(!bad_task.ok);
    assert!(bad_task.text.contains("coin-hunt"), "{}", bad_task.text);
}
