//! Dev team issue #184, item 5: a whole scene checked for parts that go
//! into other models, as the studio's man with his hand in a bowl.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

/// The bowl's top is at 1.15 m; "in" reaches into it, "above" well over it.
const GAME: &str = r##"
game.on("chat", function(p, text)
    local y = if text == "in" then 1.10 else 1.30
    game.log("there", tostring(game.reach(p, "hand_r", {x = 0.42, y = y, z = 0})))
end)
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hand_in_a_bowl_is_found_and_a_hand_above_it_is_not() {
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
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    // A full bowl as a block, 24 cm on a side.
    let bowl = "model bowl\ncolor a #d8d0c0\nbox size=0.24,0.24,0.24 at=0,0.12,0 color=a";
    ok(&mut c, "model_write", json!({"name": "bowl", "source": bowl})).await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(
        &mut c,
        "entity_place",
        json!({"kind": "prop", "name": "bowl", "model": "bowl", "pos": [0.42, 0.91, 0]}),
    )
    .await;
    ok(&mut c, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["man"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10, "inputs": [{"bot": "man", "yaw": 0}]})).await;
    let check = json!({"seconds": 0.5, "step": 0.25, "pairs": [["man.hand_r", "bowl"]]});

    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 12, "inputs": [{"bot": "man", "chat": "in", "yaw": 0}]}),
    )
    .await;
    assert!(s.to_string().contains("there true"), "{s}");
    let r = ok(&mut c, "play_clipping", check.clone()).await;
    let hand = r["clipping"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["part"] == "man.hand_r" && c["into"] == "bowl")
        .unwrap_or_else(|| panic!("the hand is in the bowl: {r}"));
    let depth = hand["depth"].as_f64().unwrap();
    assert!((0.03..0.12).contains(&depth), "centimetres deep: {r}");
    // The deepest point is in the bowl, and the bowl reaches up to 1.15 m.
    let at = &hand["at"];
    assert!(
        at[1].as_f64().unwrap() < 1.15 && (at[0].as_f64().unwrap() - 0.42).abs() < 0.12,
        "{r}"
    );
    assert_eq!(hand["from_s"], 0.0, "{r}");
    assert_eq!(hand["to_s"], 0.5, "{r}");
    assert!(r["pairs"][0]["nearest"].as_f64().unwrap() < -0.03, "{r}");

    let s = ok(
        &mut c,
        "play_step",
        json!({"ticks": 12, "inputs": [{"bot": "man", "chat": "above", "yaw": 0}]}),
    )
    .await;
    assert!(s.to_string().contains("there true"), "{s}");
    let r = ok(&mut c, "play_clipping", check).await;
    assert_eq!(r["clipping"], json!([]), "{r}");
    let gap = r["pairs"][0]["nearest"].as_f64().unwrap();
    assert!((0.0..0.3).contains(&gap), "a little apart: {r}");
}
