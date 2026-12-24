//! Voices, crowds and body sounds: the words name the right classes, and a
//! library with one recording of each gives the one that was asked for.

use std::sync::Arc;

use voxel_audio::foley::{class_weights, classes_for, design_or_explain};
use voxel_audio::library::{Entry, Library, Shelf};

/// The surest class the words name.
fn surest(words: &str, main: &[&str]) -> &'static str {
    let main: Vec<String> = main.iter().map(|s| s.to_string()).collect();
    class_weights(words, &main)
        .into_iter()
        .fold(("", 0.0f32), |b, (c, w, _)| if w > b.1 { (c, w) } else { b })
        .0
}

#[test]
fn voice_words_name_what_they_are_heard_as() {
    assert_eq!(surest("person sneezing", &["sneezing"]), "Sneeze");
    assert_eq!(surest("children playing", &["children"]), "Children playing");
    assert_eq!(surest("crowd murmur", &["crowd", "murmur"]), "Crowd");
    assert!(classes_for("a whisper").contains(&"Whispering"));
    assert!(classes_for("loud belch").contains(&"Burping, eructation"));
    assert!(classes_for("war cry").contains(&"Yell"));
    // Body words in other families' sounds name no body sound.
    assert!(classes_for("stomach rumbling").contains(&"Stomach rumble"));
    assert!(!classes_for("knee to the stomach").contains(&"Stomach rumble"));
    assert!(classes_for("hands clapping").contains(&"Clapping"));
    assert!(!classes_for("thunder clap").contains(&"Clapping"));
}

/// A library folder with a short burst of noise per (file, class).
fn shelf(name: &str, files: &[(&str, &str)]) -> Shelf {
    let root = std::env::temp_dir().join(format!("foley-voices-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let rate = voxel_audio::RATE;
    let entries = files
        .iter()
        .enumerate()
        .map(|(k, (file, class))| {
            let mut x = 1u32 + k as u32;
            let samples: Vec<f32> = (0..rate)
                .map(|i| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (x as f32 / u32::MAX as f32 - 0.5) * (-4.0 * i as f32 / rate as f32).exp()
                })
                .collect();
            let path = format!("{file}.wav");
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(root.join(&path), spec).unwrap();
            for s in &samples {
                w.write_sample((s * 30_000.0) as i16).unwrap();
            }
            w.finalize().unwrap();
            Entry {
                id: file.to_string(),
                path,
                licence: "CC0-1.0".into(),
                author: "test".into(),
                source: "test".into(),
                seconds: 1.0,
                tags: vec![],
                measures: voxel_audio::library::measure(&samples, rate),
                bytes: 0,
                classes: vec![(class.to_string(), 0.8)],
                synth_p: Some(0.0),
                recorded: Some(true),
            }
        })
        .collect::<Vec<_>>();
    std::fs::write(root.join("cubiq-sounds.tsv"), voxel_audio::library::write_index(&entries)).unwrap();
    let lib: Arc<Library> = Library::open(&root).unwrap();
    Shelf {
        libraries: vec![lib],
        ..Default::default()
    }
}

#[test]
fn each_voice_is_found_among_clear_speech() {
    let s = shelf(
        "each",
        &[
            ("take-a", "Speech"),
            ("take-b", "Sneeze"),
            ("take-c", "Laughter"),
            ("take-d", "Baby cry, infant cry"),
            ("take-e", "Cheering"),
            ("take-f", "Children playing"),
            ("take-g", "Shout"),
            ("take-h", "Breathing"),
        ],
    );
    for (words, id, recipe) in [
        ("person sneezing", "take-b", "breath and throat"),
        ("man laughing", "take-c", "laughing voices"),
        ("baby crying", "take-d", "weeping voices"),
        ("audience cheering", "take-e", "crowd"),
        ("children playing outside", "take-f", "children"),
        ("war cry", "take-g", "shouting voices"),
        ("heavy breathing", "take-h", "breath and throat"),
        ("a man's voice", "take-a", "speaking voices"),
    ] {
        let d = design_or_explain(words, &s, 0).unwrap_or_else(|e| panic!("{words}: {}", e.message));
        assert!(d.used[0].starts_with(&format!("recipe {recipe}")), "{words}: {}", d.used[0]);
        let c = d.candidates.iter().find(|c| c.chosen).expect("a version was chosen");
        assert_eq!(c.plays, [id], "{words}: {:?}", d.used);
    }
}
