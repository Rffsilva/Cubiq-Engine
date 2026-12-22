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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rig_names_a_dressed_person() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(c.call("project_create", json!({"path": "game"})).await.unwrap().ok);
    let mut rig = c.call("rig_get", json!({"name": "human"})).await.unwrap().structured["rig"].clone();
    rig["smooth"] = json!("ronin");
    let r = c.call("rig_save", json!({"name": "ronin", "rig": rig})).await.unwrap();
    assert!(!r.ok && r.text.contains("no smooth person 'ronin'"), "{}", r.text);

    let person = |colour: &str| {
        json!({"name": "ronin", "person": {"body": "man athletic height=1.75", "hair": "topknot",
            "wear": [{"kind": "trousers", "colour": colour}]}})
    };
    let bad = c.call("person_save", person("black")).await.unwrap();
    assert!(!bad.ok && bad.text.contains("wear[0].colour"), "{}", bad.text);
    let a = c.call("person_save", person("#14141a")).await.unwrap();
    assert!(a.ok, "{}", a.text);
    let r = c.call("rig_save", json!({"name": "ronin", "rig": rig})).await.unwrap();
    assert!(r.ok, "{}", r.text);
    let r = c.call("rig_get", json!({"name": "ronin"})).await.unwrap();
    assert_eq!(r.structured["rig"]["smooth"], "ronin", "{}", r.text);
    // A change is seen at once.
    assert!(c.call("person_save", person("#202028")).await.unwrap().ok);
    let f = c.call("person_file", json!({"name": "ronin"})).await.unwrap();
    assert_eq!(f.structured["names"], json!(["ronin"]), "{}", f.text);
    assert_eq!(f.structured["person"]["wear"][0]["colour"], "#202028", "{}", f.text);
}
