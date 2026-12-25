//! Movement sounds from words: steps, swings, cloth, paper, wings, zips.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use voxel_audio::foley::{Designed, classes_for, design_or_explain};
use voxel_audio::library::{Entry, INDEX_FILE, Shelf, write_index};

const RATE: u32 = 48_000;

/// A library folder of its own for one test, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let at = std::env::temp_dir().join(format!("cubiq-foley-moves-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        Folder(at)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Noise that comes up over `rise` seconds and lasts `seconds`.
fn write_noise(at: &Path, seconds: f32, rise: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(at, spec).unwrap();
    let mut x = 0x1234_5678u32;
    for i in 0..(seconds * RATE as f32) as usize {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let t = i as f32 / RATE as f32;
        let level = (t / rise).min(1.0) * 0.5;
        w.write_sample(((x as f32 / u32::MAX as f32 * 2.0 - 1.0) * level * 32767.0) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
}

/// A shelf of these recordings: (id, tags, heard as, seconds).
fn shelf(folder: &Folder, recordings: &[(&str, &str, &str, f32)]) -> Shelf {
    let entries: Vec<Entry> = recordings
        .iter()
        .map(|(id, tags, heard, seconds)| {
            write_noise(&folder.0.join(format!("{id}.wav")), *seconds, 0.2);
            Entry {
                id: id.to_string(),
                path: format!("{id}.wav"),
                licence: "CC0-1.0".into(),
                author: "A".into(),
                source: "Pack".into(),
                seconds: *seconds,
                tags: tags.split_whitespace().map(str::to_string).collect(),
                measures: Default::default(),
                bytes: 10,
                classes: vec![(heard.to_string(), 0.8)],
                synth_p: Some(0.01),
                recorded: Some(true),
            }
        })
        .collect();
    std::fs::write(folder.0.join(INDEX_FILE), write_index(&entries)).unwrap();
    let s = Shelf::new(None, std::slice::from_ref(&folder.0), false);
    assert!(s.problems.is_empty(), "{:?}", s.problems);
    s
}

fn chosen(d: &Designed) -> &str {
    &d.candidates.iter().find(|c| c.chosen).expect("a version is chosen").plays[0]
}

/// One recording of each kind of movement.
const EVERYTHING: &[(&str, &str, &str, f32)] = &[
    ("walk-a", "footsteps gravel", "Walk, footsteps", 0.6),
    ("air-a", "stick swish", "Whoosh, swoosh, swish", 0.4),
    ("rip-a", "sheet ripped", "Tearing", 0.45),
    ("crumple-a", "ball of paper", "Crumpling, crinkling", 0.45),
    ("zip-a", "jacket", "Zipper (clothing)", 0.42),
    ("deck-a", "table game", "Shuffling cards", 0.45),
    ("pigeon-a", "pigeon takes off", "Bird flight, flapping wings", 0.45),
    ("tree-a", "autumn tree", "Rustling leaves", 0.6),
    ("song-a", "robin", "Bird", 0.5),
    ("clink-a", "blade", "Chink, clink", 0.36),
];

#[test]
fn each_movement_plays_a_recording_heard_as_it() {
    let folder = Folder::new();
    let s = shelf(&folder, EVERYTHING);
    for (words, recipe, id) in [
        ("footsteps on gravel", "footstep", "walk-a"),
        ("someone running", "running step", "walk-a"),
        ("quick staff swing", "whoosh", "air-a"),
        ("cloth being ripped, tearing", "cloth and paper", "rip-a"),
        ("crumpling paper", "cloth and paper", "crumple-a"),
        ("zipping up a zipper", "zipper", "zip-a"),
        ("shuffling a deck of cards", "cards", "deck-a"),
        ("bird wings flapping", "flapping", "pigeon-a"),
        ("leaves rustling", "leaves", "tree-a"),
    ] {
        let d = design_or_explain(words, &s, 0).unwrap_or_else(|e| panic!("'{words}': {}", e.message));
        assert!(d.used[0].starts_with(&format!("recipe {recipe}: ")), "'{words}': {}", d.used[0]);
        assert_eq!(chosen(&d), id, "'{words}': {:?}", d.candidates);
    }
}

#[test]
fn a_sound_that_comes_up_slowly_keeps_its_beginning() {
    // Starting on the loudest moment would cut most of a zip's rise.
    let folder = Folder::new();
    let s = shelf(&folder, EVERYTHING);
    for words in ["zipper", "leaves rustling", "bird wings flapping", "crumpling paper"] {
        let d = design_or_explain(words, &s, 0).unwrap();
        let take = d.source.lines().find(|l| l.starts_with("take ")).unwrap();
        assert!(!take.contains("onset"), "'{words}': {take}");
    }
    // A step is heard the moment the foot lands.
    let d = design_or_explain("footsteps on gravel", &s, 0).unwrap();
    assert!(d.source.contains("onset"), "{}", d.source);
}

#[test]
fn movement_words_name_what_they_are_heard_as() {
    for (words, class) in [
        ("sprint", "Run"),
        ("boots", "Walk, footsteps"),
        ("spear thrust", "Whoosh, swoosh, swish"),
        ("a cape in the wind", "Flap"),
        ("zipper", "Zipper (clothing)"),
    ] {
        assert!(classes_for(words).contains(&class), "'{words}': {:?}", classes_for(words));
    }
}
