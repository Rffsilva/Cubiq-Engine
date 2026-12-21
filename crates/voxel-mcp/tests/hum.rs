//! Hum, the sound language, over MCP: write a sound and a tune as text,
//! hear them back as words, and find what is wrong in a bad one.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GOOD: &str = "tempo 96
key A minor
loop
voice pad = pad
voice bass = bass
voice lead = flute
voice kick = kick
voice hat = hat
pad vol=-6:  | {Am} | {F} | {C} | {G} |
bass vol=-2: | A2 - . A2 | F2 - . F2 | C3 - . C3 | G2 - . G2 |
lead:        | E5 - D5 C5 | A4 - - . | G4 - C5 E5 | D5 - - . |
kick:        | x . . . x . . . |
hat:         | x*8 |
";

const CLASHING: &str = "tempo 96
key A minor
loop
voice pad = pad
voice lead = lead
pad vol=-6: | {Am} | {F} | {C} | {G} |
lead:       | Bb4 - G#4 C5 | E5 F#5 - . | C#5 - Db5 F#4 | G#4 - - . |
";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_and_hear_sound_in_hum() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    let lang = ok(&mut c, "sound_language", json!({})).await;
    assert!(lang["reference"].as_str().unwrap().contains("## Parts"));
    assert!(lang["voices"].as_array().unwrap().iter().any(|v| v["name"] == "kick"));

    // A coin: short, rising, clean.
    let coin = ok(
        &mut c,
        "sound_write",
        json!({"name": "coin2", "source": "tempo 300\nvoice c = chip\nc: | (B5 E6) - - . |"}),
    )
    .await;
    assert!(tmp.path().join("game/assets/sounds/coin2.wav").exists());
    assert!(tmp.path().join("game/assets/sounds/coin2.hum").exists());
    assert_eq!(coin["listening"]["facts"]["kind"], json!("effect"), "{coin}");
    assert!(coin["listening"]["facts"]["pitch_move"].as_f64().unwrap() >= 4.0, "{coin}");
    assert!(coin["listening"]["scores"]["clean"].as_f64().unwrap() >= 9.0, "{coin}");

    // A good loop: in key, no clashes, a good verdict.
    let good = ok(&mut c, "sound_write", json!({"name": "theme", "source": GOOD})).await;
    let v = good["verdict"].as_str().unwrap();
    assert!(v.starts_with("Sounds good") || v.starts_with("Sounds decent"), "{v}");
    assert_eq!(good["score"]["chords"], json!(["Am", "F", "C", "G"]), "{good}");
    assert!(
        !good["listening"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["kind"] == "clash"),
        "{good}"
    );
    assert!(good["play_it"].as_str().unwrap().contains("game.every("));

    // A bad one: the clashes are named by bar and part.
    let bad = ok(&mut c, "sound_listen", json!({"source": CLASHING})).await;
    let probs = bad["listening"]["problems"].as_array().unwrap();
    let clash = probs.iter().find(|p| p["kind"] == "clash").expect("a clash");
    assert!(clash["what"].as_str().unwrap().contains("bar 1 beat 1: Bb4 in lead"), "{clash}");
    assert!(probs.iter().any(|p| p["kind"] == "off_key"));
    assert!(bad["listening"]["scores"]["overall"].as_f64().unwrap() < good["listening"]["scores"]["overall"].as_f64().unwrap());

    // Its source can be read back, and a saved sound heard by name.
    let src = ok(&mut c, "sound_source", json!({"name": "theme"})).await;
    assert_eq!(src["source"], json!(GOOD));
    let heard = ok(&mut c, "sound_listen", json!({"name": "theme"})).await;
    assert!(heard["score"].is_object());
    let builtin = ok(&mut c, "sound_listen", json!({"name": "coin"})).await;
    assert!(builtin["listening"]["facts"]["seconds"].as_f64().unwrap() > 0.0);

    // Mistakes come back together, with line numbers.
    let e = c
        .call(
            "sound_write",
            json!({"name": "x", "source": "tempo 9999\nvoice v = nope\nv: | Q4 |"}),
        )
        .await
        .unwrap();
    assert!(!e.ok);
    assert_eq!(e.structured["field"], json!("source"));
    assert!(
        e.text.contains("line 1") && e.text.contains("line 2") && e.text.contains("line 3"),
        "{}",
        e.text
    );

    // Words still work, and now come with their Hum source.
    let d = ok(&mut c, "sound_design", json!({"name": "zap1", "words": "laser"})).await;
    assert!(d["source"].as_str().unwrap().contains("voice fx"), "{d}");
    let m = ok(&mut c, "music_compose", json!({"name": "calm", "words": "calm village"})).await;
    assert!(m["source"].as_str().unwrap().contains("loop"), "{m}");
    let again = ok(&mut c, "sound_source", json!({"name": "calm"})).await;
    assert_eq!(again["source"], m["source"]);
}
