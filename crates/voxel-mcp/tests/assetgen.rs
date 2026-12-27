//! Assets from words: a sound effect, a looping tune and a model, each
//! saved into the project and described back in numbers and text.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sounds_music_and_models_from_words() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    let kinds = ok(&mut c, "model_kinds", json!({})).await;
    assert!(kinds["models"].as_array().unwrap().len() >= 15);
    assert!(kinds["sounds"]["coin"].is_string());
    assert!(kinds["moods"]["spooky"].is_string());

    // A sound effect from words, then tweaked through its exact settings.
    let s = ok(&mut c, "sound_design", json!({"name": "pickup", "words": "short high retro coin"})).await;
    assert_eq!(s["sound"]["name"], json!("pickup"));
    assert!(s["used"].as_array().unwrap().iter().any(|u| u == "kind: coin"), "{s}");
    assert!(s["heard"]["stats"]["seconds"].as_f64().unwrap() < 1.0, "{s}");
    assert!(tmp.path().join("game/assets/sounds/pickup.wav").exists());
    let mut p = s["params"].clone();
    p["freq"] = json!(220.0);
    let again = c.call("sound_design", json!({"name": "pickup", "params": p})).await.unwrap();
    assert!(!again.ok && again.text.contains("overwrite"), "{}", again.text);
    ok(&mut c, "sound_design", json!({"name": "pickup", "params": p, "overwrite": true})).await;
    let bad = c
        .call("sound_design", json!({"name": "x", "params": {"freq": 99999.0}}))
        .await
        .unwrap();
    assert!(!bad.ok);
    assert_eq!(bad.structured["field"], json!("params.freq"), "{}", bad.text);
    let list = ok(&mut c, "sound_list", json!({})).await;
    assert!(list["sounds"].as_array().unwrap().iter().any(|x| x["name"] == "pickup"));

    // Words that name no sound it can make are refused, not turned into a
    // menu blip that is said to sound good.
    let no = c
        .call("sound_design", json!({"name": "creak", "words": "slow wooden creak soft"}))
        .await
        .unwrap();
    assert!(!no.ok && no.text.contains("creak"), "{}", no.text);

    // A tune: what was written comes back as text.
    let m = ok(&mut c, "music_compose", json!({"name": "theme", "words": "spooky cave music in E"})).await;
    assert_eq!(m["tune"]["mood"], json!("spooky"));
    assert_eq!(m["tune"]["key"], json!("E"));
    assert_eq!(m["tune"]["chords"][0], json!("Em"));
    assert!(!m["tune"]["parts"].as_array().unwrap().iter().any(|p| p == "drums"), "{m}");
    assert!(m["tune"]["seconds"].as_f64().unwrap() <= 60.0);
    assert!(m["play_it"].as_str().unwrap().contains("game.loop(\"music\", \"theme\""));
    assert!(tmp.path().join("game/assets/sounds/theme.wav").exists());
    let bad = c.call("music_compose", json!({"name": "y", "spec": {"key": "H"}})).await.unwrap();
    assert_eq!(bad.structured["field"], json!("spec.key"), "{}", bad.text);

    // A model from words; the shapes come back for prefab_from_shapes.
    let t = ok(&mut c, "model_design", json!({"name": "snowpine", "words": "big snowy pine"})).await;
    assert_eq!(t["model"]["kind"], json!("pine"));
    assert!(t["prefab"]["size_m"][1].as_f64().unwrap() > 8.0, "{t}");
    assert_eq!(t["spec"]["materials"]["leaves"], json!("snow"));
    let shapes = t["model"]["parts"].clone();
    ok(&mut c, "prefab_from_shapes", json!({"name": "snowpine2", "parts": shapes})).await;
    let h = ok(
        &mut c,
        "model_design",
        json!({"name": "home", "words": "small house", "spec": {"materials": {"roof": "lattice_b"}}, "seed": 3}),
    )
    .await;
    assert_eq!(h["model"]["kind"], json!("house"));
    assert_eq!(h["model"]["materials"]["roof"], json!("lattice_b"));
    let bad = c
        .call(
            "model_design",
            json!({"name": "z", "spec": {"kind": "tree", "materials": {"wheels": "rock"}}}),
        )
        .await
        .unwrap();
    assert_eq!(bad.structured["field"], json!("spec.materials.wheels"), "{}", bad.text);
    let prefabs = ok(&mut c, "prefab_list", json!({})).await;
    assert_eq!(prefabs["prefabs"].as_array().unwrap().len(), 3, "{prefabs}");
}
