//! Dressed people on rigs, over MCP.

use serde_json::json;
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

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
