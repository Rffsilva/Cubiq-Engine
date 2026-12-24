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
    assert!(v.starts_with("Sounds good") || v.starts_with("Sounds okay"), "{v}");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn match_a_recording_and_compare() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    // A "recording": a decaying 660 Hz ring over a noise burst.
    let rate = voxel_audio::RATE as f32;
    let mut seed = 1u32;
    let x: Vec<f32> = (0..(0.6 * rate) as usize)
        .map(|i| {
            let t = i as f32 / rate;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0;
            0.4 * (std::f32::consts::TAU * 660.0 * t).sin() * (-t * 6.0).exp() + 0.2 * n * (-t * 30.0).exp()
        })
        .collect();
    std::fs::create_dir_all(tmp.path().join("game/refs")).unwrap();
    let st: Vec<f32> = x.iter().flat_map(|v| [*v, *v]).collect();
    voxel_audio::write_wav(&tmp.path().join("game/refs/ring.wav"), &st, voxel_audio::RATE).unwrap();

    let m = ok(&mut c, "sound_match", json!({"file": "refs/ring.wav", "save_as": "ring"})).await;
    let sim = m["comparison"]["similarity"].as_f64().unwrap();
    assert!(sim > 75.0, "{m}");
    assert!(m["tones"].as_u64().unwrap() >= 1, "{m}");
    assert_eq!(m["comparison"]["measures"].as_array().unwrap().len(), 12);
    assert!(tmp.path().join("game/assets/sounds/ring.hum").exists());
    let src = ok(&mut c, "sound_source", json!({"name": "ring"})).await;
    assert!(src["source"].as_str().unwrap().contains("tone:"));

    let cmp = ok(
        &mut c,
        "sound_compare",
        json!({"a": {"file": "refs/ring.wav"}, "b": {"name": "ring"}}),
    )
    .await;
    assert!(cmp["similarity"].as_f64().unwrap() > 70.0, "{cmp}");
    let other = ok(
        &mut c,
        "sound_compare",
        json!({"a": {"file": "refs/ring.wav"}, "b": {"source": "voice z = zap\nat 0 z C3 0.5"}}),
    )
    .await;
    assert!(
        other["similarity"].as_f64().unwrap() < cmp["similarity"].as_f64().unwrap(),
        "{other}"
    );
    // Outside the project is refused.
    let bad = c.call("sound_match", json!({"file": "../../etc/passwd"})).await.unwrap();
    assert!(!bad.ok);
}

/// A hand-written hit with long ringing modes above 1 kHz: the realism
/// judge calls it glassy, as a sword clash and through `meant`.
const GLASS_HIT: &str = "meant hit
length 2
voice bite
  noise 1 hp=2600 lp=12000
  amp 0.001 0.04 0 0.03
at 0 bite x 0.2
ring: 0:929:-14:1500:90 0:2153:-16:1087:90 0:2954:-18:852:90 0:4092:-20:701:90
";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn realism_judge_catches_glassy_hits() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    // From the source's `meant hit`: judged as a punch, and glassy.
    let h = ok(&mut c, "sound_listen", json!({"source": GLASS_HIT})).await;
    let real = &h["listening"]["real"];
    assert_eq!(real["kind"], "punch", "{h}");
    assert_eq!(real["glassy"], true, "{real}");
    // ... and says whether it sounds synthesized (a "synthetic" problem if so).
    assert!(real["p_synth"].is_number() && real["synthetic"].is_boolean(), "{real}");
    if real["synthetic"] == true {
        assert!(
            h["listening"]["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["kind"] == "synthetic")
        );
    }
    assert!(h["listening"]["problems"].as_array().unwrap().iter().any(|p| p["kind"] == "glassy"));

    // `meant` picks the kind.
    let h = ok(&mut c, "sound_listen", json!({"source": GLASS_HIT, "meant": "sword clash"})).await;
    assert_eq!(h["listening"]["real"]["kind"], "blade_clash");
    assert_eq!(h["listening"]["real"]["real_like"], false);
    let bad = c
        .call("sound_listen", json!({"source": GLASS_HIT, "meant": "menu music"}))
        .await
        .unwrap();
    assert!(!bad.ok);

    // Compare: the glassy hit against a plain noise hit, judged as punch.
    let noise = "length 0.6\nvoice n\n  noise 1 lp=3000\n  amp 0.001 0.15 0 0.05\nat 0 n x 0.3\n";
    let cmp = ok(
        &mut c,
        "sound_compare",
        json!({"a": {"source": noise}, "b": {"source": GLASS_HIT}, "meant": "punch"}),
    )
    .await;
    assert!(cmp["real"]["match_percent"].as_f64().unwrap() < 30.0, "{cmp}");
    assert_eq!(cmp["real"]["b_realism"]["glassy"], true, "{cmp}");
    let same = ok(&mut c, "sound_compare", json!({"a": {"source": noise}, "b": {"source": noise}})).await;
    assert!(same["real"]["match_percent"].as_f64().unwrap() > 99.0, "{same}");
    // Kind or not, each side's synthetic verdict.
    assert!(same["real"]["b_synth"]["p_synth"].is_number(), "{same}");
}
