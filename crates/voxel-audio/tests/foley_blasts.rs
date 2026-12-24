//! Blasts (explosions, fire, electricity, guns): the words name the right
//! sounds, and each recipe plays the right recording from a small library.

use voxel_audio::foley::{class_weights, classes_for, design_or_explain};
use voxel_audio::library::Shelf;

/// A library of short decaying noises. Each row: id, tags, seconds, what
/// it was heard as.
fn library(name: &str, rows: &[(&str, &str, f32, &str)]) -> (std::path::PathBuf, Shelf) {
    let dir = std::env::temp_dir().join(format!("foley_blasts_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut index = format!(
        "# root: {}\nid\tpath\tlicence\tauthor\tsource\tseconds\ttags\tpeak_db\tloud_db\tbright_hz\tattack_ms\tring_s\tnoise\tlow\tbytes\tyamnet_top3\tsynth_p\trecorded\n",
        dir.display()
    );
    for (k, (id, tags, seconds, heard)) in rows.iter().enumerate() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(dir.join(format!("{id}.wav")), spec).unwrap();
        let mut x = 0x9e37_79b9u32.wrapping_mul(k as u32 + 1) | 1;
        for i in 0..(seconds * 48000.0) as usize {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let t = i as f32 / 48000.0;
            let n = x as f32 / u32::MAX as f32 * 2.0 - 1.0;
            w.write_sample((n * 0.8 * (-t * 3.0 / seconds).exp() * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        index.push_str(&format!(
            "{id}\t{id}.wav\tCC0-1.0\ttest\ttest\t{seconds}\t{tags}\t-2\t-15\t1500\t5\t0.1\t1\t0.4\t1000\t{heard}\t0.05\tyes\n"
        ));
    }
    std::fs::write(dir.join("cubiq-sounds.tsv"), index).unwrap();
    let shelf = Shelf::new(None, std::slice::from_ref(&dir), false);
    assert!(shelf.problems.is_empty(), "{:?}", shelf.problems);
    (dir, shelf)
}

#[test]
fn words_name_what_is_heard() {
    let first = |w: &str| classes_for(w).first().copied();
    assert_eq!(first("explodes"), Some("Explosion"));
    assert_eq!(first("volcano"), Some("Eruption"));
    assert_eq!(first("razor"), Some("Electric shaver, electric razor"));
    assert_eq!(first("static"), Some("Static"));
    assert_eq!(first("fireball"), Some("Whoosh, swoosh, swish"));
    let w = class_weights("machine gun burst", &["machine".into(), "gun".into()]);
    let best = w.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    assert_eq!(best.0, "Machine gun");
}

#[test]
fn each_blast_has_its_own_recipe_and_recording() {
    let (dir, shelf) = library(
        "recipes",
        &[
            ("blast", "explosion", 1.5, "Explosion:0.9;Boom:0.5"),
            ("pistol", "gun gunshot shot", 0.5, "Gunshot, gunfire:0.9;Cap gun:0.5"),
            ("volley", "machine gun", 5.2, "Machine gun:0.95;Gunshot, gunfire:0.95"),
            ("howitzer", "cannon artillery", 1.5, "Artillery fire:0.8;Boom:0.4"),
            ("logs", "campfire fire crackling", 5.2, "Fire:0.8;Crackle:0.7"),
            ("trimmer", "electric shaver razor", 5.2, "Electric shaver, electric razor:0.8"),
            ("untuned", "radio static", 5.2, "Static:0.7;White noise:0.5"),
            ("etna", "volcano rumble", 5.2, "Eruption:0.7;Rumble:0.5"),
            ("sky", "fireworks", 5.2, "Fireworks:0.9;Firecracker:0.5"),
        ],
    );
    for (words, recipe, plays) in [
        ("explosion far away", "recipe far explosion", "blast"),
        ("gunshot", "recipe gun:", "pistol"),
        ("machine gun", "recipe machine gun", "volley"),
        ("cannon", "recipe cannon", "howitzer"),
        ("torch burning", "recipe burning fire", "logs"),
        ("electric shaver", "recipe electric shaver", "trimmer"),
        ("volcano eruption", "recipe volcano", "etna"),
    ] {
        let d = design_or_explain(words, &shelf, 0).unwrap_or_else(|e| panic!("{words}: {}", e.message));
        assert!(d.used[0].starts_with(recipe), "{words}: {}", d.used[0]);
        assert_eq!(d.layers[0].ids[0], plays, "{words}: {:?}", d.layers[0].ids);
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_single_shot_is_never_a_burst_of_fire() {
    let (dir, shelf) = library(
        "single",
        &[
            ("volley", "machine gun gunshot", 6.0, "Machine gun:0.99;Gunshot, gunfire:0.99"),
            ("pistol", "gunshot", 0.9, "Gunshot, gunfire:0.4"),
        ],
    );
    let d = design_or_explain("gunshot", &shelf, 0).unwrap();
    assert_eq!(d.layers[0].ids, ["pistol"]);
    std::fs::remove_dir_all(dir).ok();
}
