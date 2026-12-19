//! Time travel: every step is recorded, play_rewind replays to a tick
//! exactly, play_find finds when a coin was taken and what did it.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rewind_and_find() {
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
        json!({"template": "coin_hunt", "world": "main", "options": {"coins": 3, "size": 20, "intro": false}}),
    )
    .await;
    let ents = ok(&mut c, "entity_list", json!({})).await;
    let coins: Vec<(u64, Value)> = ents["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == json!("coin"))
        .map(|e| (e["id"].as_u64().unwrap(), e["pos"].clone()))
        .collect();
    assert_eq!(coins.len(), 3);

    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    // Walk to the first coin.
    let (first_id, first_pos) = coins[0].clone();
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 900, "inputs": [{"bot": "ana", "toward": first_pos, "run": true}], "until": {"arrived": true}}),
    )
    .await;
    ok(&mut c, "play_step", json!({"ticks": 30})).await;
    let gone = json!([{"expect": "gone", "entity": format!("#{first_id}")}]);
    let now = ok(&mut c, "play_expect", json!({"expect": gone})).await;
    assert_eq!(now["passed"], json!(true), "the coin should be taken: {now}");
    let end = ok(&mut c, "play_state", json!({})).await;
    let end_tick = end["tick"].as_u64().unwrap();

    let h = ok(&mut c, "play_history", json!({})).await;
    assert_eq!(h["steps"], json!(2), "{h}");
    assert_eq!(h["tick"].as_u64().unwrap(), end_tick);

    // When was it taken, and what did it?
    let f = ok(&mut c, "play_find", json!({"expect": gone})).await;
    assert_eq!(f["found"], json!(true), "{f}");
    let t = f["tick"].as_u64().unwrap();
    assert!(t < end_tick, "{t} vs {end_tick}");
    let changes = f["changes"].as_array().unwrap();
    let coin = changes
        .iter()
        .find(|x| x["id"].as_u64() == Some(first_id))
        .expect("the coin's change");
    assert_eq!(coin["change"], json!("gone"));
    assert_eq!(coin["script"], json!("kit/pickup"));
    assert_eq!(f["stayed"], json!(false));
    // Not stayed: the game is still at the end.
    assert_eq!(ok(&mut c, "play_state", json!({})).await["tick"].as_u64().unwrap(), end_tick);

    // Rewinding to the same tick reproduces the game exactly.
    let r = ok(&mut c, "play_rewind", json!({"tick": end_tick})).await;
    assert_eq!(r["tick"].as_u64().unwrap(), end_tick);
    assert_eq!(r["state"]["bots"][0]["pos"], end["bots"][0]["pos"], "replay must match");

    // Back to before the coin was taken: it is there again.
    let r = ok(&mut c, "play_rewind", json!({"tick": t - 1})).await;
    assert_eq!(r["tick"].as_u64().unwrap(), t - 1);
    let back = ok(&mut c, "play_expect", json!({"expect": gone})).await;
    assert_eq!(back["passed"], json!(false), "{back}");
    // One more tick and it goes again.
    ok(
        &mut c,
        "play_step",
        json!({"ticks": 1, "inputs": [{"bot": "ana", "toward": first_pos, "run": true}]}),
    )
    .await;
    let again = ok(&mut c, "play_expect", json!({"expect": gone})).await;
    assert_eq!(again["passed"], json!(true), "{again}");

    // Stay at a found moment.
    let f = ok(&mut c, "play_find", json!({"expect": gone, "stay": true})).await;
    assert_eq!(f["stayed"], json!(true));
    assert_eq!(ok(&mut c, "play_state", json!({})).await["tick"], f["tick"]);

    let bad = c.call("play_rewind", json!({"tick": 999999})).await.unwrap();
    assert!(!bad.ok);
    ok(&mut c, "play_stop", json!({})).await;
}
