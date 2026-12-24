//! Hum takes over MCP: a sound library, finding recordings by words,
//! writing a sound from takes (with variants and credits) and designing
//! one from words out of real recordings.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const SR: f32 = 48000.0;

fn wav(path: &std::path::Path, x: &[f32]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let st: Vec<f32> = x.iter().flat_map(|v| [*v, *v]).collect();
    voxel_audio::write_wav(path, &st, 48000).unwrap();
}

fn ring(hz: f32, secs: f32, decay: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            (std::f32::consts::TAU * hz * t).sin() * 0.5 * (-t / decay).exp()
        })
        .collect()
}

fn noise(secs: f32, decay: f32) -> Vec<f32> {
    let mut s = 99u32;
    (0..(secs * SR) as usize)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32 - 0.5) * 0.6 * (-(i as f32 / SR) / decay).exp()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn takes_from_a_library() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("recordings");
    wav(&lib.join("blades/sword_clash_1.wav"), &ring(2600.0, 0.6, 0.12));
    wav(&lib.join("blades/sword_clash_2.wav"), &ring(3300.0, 0.5, 0.1));
    wav(&lib.join("bodies/punch_heavy_1.wav"), &ring(70.0, 0.4, 0.07));
    wav(&lib.join("air/swoosh_1.wav"), &noise(0.5, 0.15));
    std::fs::write(
        lib.join("index.tsv"),
        "path\tsource\tlicence\tauthor\ttags\n\
         blades/sword_clash_1.wav\tBlade Pack\tCC-BY-4.0\tAda Smith\tsword clash steel\n\
         blades/sword_clash_2.wav\tBlade Pack\tCC-BY-4.0\tAda Smith\tsword clash steel\n\
         bodies/punch_heavy_1.wav\tBody Pack\tCC0-1.0\tBob\tpunch impact\n\
         air/swoosh_1.wav\tAir Pack\tCC0-1.0\tBob\twhoosh swing\n",
    )
    .unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    // No library yet: the status says how to add one; words still work
    // (by synthesis).
    let st = ok(&mut c, "sound_library", json!({"shared": false})).await;
    assert!(st["notes"].to_string().contains("no sound library"), "{st}");
    let synth = ok(&mut c, "sound_design", json!({"name": "clash0", "words": "sword clash"})).await;
    assert_eq!(synth["made_from"], json!("synthesis"), "{synth}");

    // Added: indexed, and searched by words.
    let st = ok(&mut c, "sound_library", json!({"add": lib.to_string_lossy()})).await;
    assert_eq!(st["indexed"]["recordings"], json!(4), "{st}");
    let found = ok(&mut c, "sound_find", json!({"words": "sword clash", "limit": 3})).await;
    let first = &found["recordings"][0];
    assert!(first["id"].as_str().unwrap().starts_with("sword-clash"), "{found}");
    assert_eq!(first["licence"], json!("CC-BY-4.0"));
    assert!(first["description"].as_str().unwrap().contains("rings"), "{first}");

    // A sound from takes: written, with variants, the recordings listed
    // and the CC-BY author credited.
    let src = "take steel = sword-clash-1 sword-clash-2: trim 0 0.3; onset; vary 20 1\n  filter hp cut=300\n\
               take body = punch-heavy-1: speed 0.8; level -4\nat 0 steel x\nat 0 body x\n";
    let w = ok(&mut c, "sound_write", json!({"name": "clash", "source": src, "variants": 2})).await;
    assert_eq!(w["variants"], json!(["clash", "clash_1"]), "{w}");
    assert!(
        w["takes"].as_array().unwrap().iter().any(|t| t["credit"]["author"] == "Ada Smith"),
        "{w}"
    );
    let credits = ok(&mut c, "credits_list", json!({})).await;
    assert!(credits["text"].as_str().unwrap().contains("Ada Smith"), "{credits}");
    let back = ok(&mut c, "sound_source", json!({"name": "clash"})).await;
    assert_eq!(back["source"], json!(src));

    // A missing recording: the error names close ones.
    let e = c
        .call("sound_write", json!({"name": "x", "source": "take t = sword-clsh-1\nat 0 t x\n"}))
        .await
        .unwrap();
    assert!(!e.ok && e.text.contains("sword-clash"), "{}", e.text);

    // Words, now from real recordings: layered takes, shaped.
    let d = ok(&mut c, "sound_design", json!({"name": "clash2", "words": "sword clash"})).await;
    assert_eq!(d["made_from"], json!("recordings"), "{d}");
    let s = d["source"].as_str().unwrap();
    assert!(s.contains("take steel = sword-clash"), "{s}");
    assert!(d["takes"].as_array().unwrap().len() >= 2, "{d}");
    // The realism judge heard it as a blade clash.
    assert_eq!(d["real"]["kind"], json!("blade_clash"), "{d}");
    assert!(d["real"]["real_like"].is_boolean(), "{d}");
    assert!(d["real"]["p_synth"].is_number() && d["real"]["synthetic"].is_boolean(), "{d}");
    // synth: true keeps the old way.
    let d2 = ok(
        &mut c,
        "sound_design",
        json!({"name": "clash3", "words": "sword clash", "synth": true}),
    )
    .await;
    assert_eq!(d2["made_from"], json!("synthesis"));
    // ... and the judge says it sounds synthesized, pointing at takes.
    assert_eq!(d2["real"]["synthetic"], json!(true), "{d2}");
    assert!(d2["verdict"].as_str().unwrap().contains("synthesized"), "{d2}");
    let lang = ok(&mut c, "sound_language", json!({})).await;
    assert!(lang["reference"].as_str().unwrap().contains("## Real recordings: takes"));
}
