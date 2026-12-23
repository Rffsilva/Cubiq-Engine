//! Real people from words, over MCP.

use serde_json::json;
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_person_is_made_and_a_wrong_one_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(c.call("project_create", json!({"path": "game"})).await.unwrap().ok);
    let w = c.call("person_words", json!({})).await.unwrap();
    assert!(w.structured["reference"].as_str().unwrap().contains("`nose_width`"));

    let words = "woman athletic age=30 height=1.68";
    let a = c.call("person_write", json!({"name": "akemi", "words": words})).await.unwrap();
    assert!(a.ok, "{}", a.text);
    assert_eq!(a.structured["real"], true, "{}", a.structured["problems"]);
    let game = tmp.path().join("game");
    assert!(game.join("assets/people/akemi.glb").metadata().unwrap().len() > 500_000);
    assert!(game.join(a.structured["picture"].as_str().unwrap()).exists());
    let again = c.call("person_look", json!({"name": "akemi"})).await.unwrap();
    assert_eq!(again.structured["words"], words, "{}", again.text);

    let bad = c
        .call("person_write", json!({"name": "claw", "words": "man hand_size=1"}))
        .await
        .unwrap();
    assert!(!bad.ok && bad.text.contains("hand"), "{}", bad.text);
    assert!(!game.join("assets/people/claw.glb").exists());
    let meant = c
        .call("person_write", json!({"name": "claw", "words": "man hand_size=1", "unreal": true}))
        .await
        .unwrap();
    assert!(meant.ok && meant.structured["real"] == false, "{}", meant.text);
    let typo = c.call("person_look", json!({"words": "man nose=1"})).await.unwrap();
    assert!(!typo.ok && typo.text.contains("nose_width"), "{}", typo.text);
    if let Ok(to) = std::env::var("KEEP") {
        std::fs::copy(game.join(a.structured["picture"].as_str().unwrap()), to).unwrap();
    }
}
