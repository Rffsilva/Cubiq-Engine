//! The gym: an episode over MCP earns the reward it should, environments
//! reset to the same start, and a game runs much faster than real time.

use serde_json::{Value, json};
use voxel_api::Cancel;
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;
use voxel_mcp::gym::{Env, RewardSpec};
use voxel_mcp::play::StepSpec;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_episode_earns_its_reward() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    ok(
        &mut c,
        "template_apply",
        json!({"template": "coin_hunt", "world": "main", "options": {"coins": 1, "size": 10, "intro": false}}),
    )
    .await;
    let coin = ok(&mut c, "entity_list", json!({})).await["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == json!("coin"))
        .unwrap()["pos"]
        .clone();
    let info = ok(&mut c, "gym_info", json!({})).await;
    assert!(info["protocol"].as_str().unwrap().contains("step_all"));

    // (The round starts after a 3 s countdown: wait for it first.)
    // A game running meanwhile is left alone.
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10})).await;

    let r = ok(
        &mut c,
        "gym_episode",
        json!({
            "reward": {"win": {"hud_contains": "wins with"}, "tick_reward": -0.001},
            "steps": [
                {"ticks": 150},
                {"ticks": 600, "inputs": [{"bot": "p1", "toward": coin, "run": true}], "until": {"arrived": true}},
                {"ticks": 300},
                {"ticks": 300}
            ]
        }),
    )
    .await;
    assert_eq!(r["done"], json!(true), "taking the only coin wins: {r}");
    let total = r["total_reward"].as_f64().unwrap();
    // 1 point of score + 10 for the win, less a little per tick.
    assert!(total > 10.0 && total < 11.0, "{r}");
    let whys: Vec<String> = r["steps"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["why"].as_array().cloned().unwrap_or_default())
        .map(|w| w.as_str().unwrap().to_string())
        .collect();
    assert!(whys.iter().any(|w| w.contains("scored")), "{whys:?}");
    assert!(whys.iter().any(|w| w == "won"), "{whys:?}");
    assert_eq!(ok(&mut c, "play_state", json!({})).await["tick"].as_u64().unwrap(), 11);

    let bad = c.call("gym_episode", json!({"steps": []})).await.unwrap();
    assert!(!bad.ok);
}

#[test]
fn environments_reset_to_the_same_start_and_run_fast() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut c = InProcess::start(ServerOptions {
            projects_root: Some(tmp.path().to_path_buf()),
            ..Default::default()
        })
        .await
        .unwrap();
        ok(&mut c, "project_create", json!({"path": "game"})).await;
        ok(
            &mut c,
            "template_apply",
            json!({"template": "coin_hunt", "world": "main", "options": {"coins": 5}}),
        )
        .await;
        ok(&mut c, "project_close", json!({})).await;
    });
    let start = Env::start_from_project(&tmp.path().join("game"), None, &["p1".to_string()]).unwrap();
    let spec = RewardSpec {
        max_ticks: 600,
        ..Default::default()
    };
    let mut env = Env::new(start, tmp.path().join("env"), spec).unwrap();
    let first = env.reset().unwrap();
    let step: StepSpec = serde_json::from_value(json!({"ticks": 300, "inputs": [{"bot": "p1", "move": [1, 0], "run": true}]})).unwrap();
    let t0 = std::time::Instant::now();
    let a = env.step(&step, &Cancel::new(None)).unwrap();
    let b = env.step(&step, &Cancel::new(None)).unwrap();
    let secs = t0.elapsed().as_secs_f64();
    assert!(b.truncated, "max_ticks ends it: {:?}", b.episode_ticks);
    assert!(env.step(&step, &Cancel::new(None)).is_err(), "the episode is over");
    // 20 game seconds in well under 20 real ones, even in a debug build.
    assert!(secs < 10.0, "{secs} s");
    let again = env.reset().unwrap();
    assert_eq!(serde_json::to_value(&first).unwrap(), serde_json::to_value(&again).unwrap());
    let a2 = env.step(&step, &Cancel::new(None)).unwrap();
    assert_eq!(a.obs.bots[0].pos, a2.obs.bots[0].pos, "same inputs, same result");
}
