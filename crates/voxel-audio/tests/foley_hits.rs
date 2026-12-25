//! Hits (punches, falls, bone, ball games) from words: the recipe the
//! words pick, and that a layer which must be named as a thing only plays
//! recordings of that thing.

use std::path::{Path, PathBuf};

use voxel_audio::foley::{classes_for, design_or_explain};
use voxel_audio::library::Shelf;

/// A folder of its own under the system's temporary one, removed at the end.
struct Library(PathBuf);

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A short decaying noise as a 16-bit mono WAV.
fn write_hit(path: &Path, seed: u32) {
    let rate = 48_000u32;
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    let data: Vec<u8> = (0..rate / 4)
        .flat_map(|i| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let noise = x as f32 / u32::MAX as f32 * 2.0 - 1.0;
            let v = noise * (-(i as f32) / 2_000.0).exp() * 0.8;
            ((v * 32_767.0) as i16).to_le_bytes()
        })
        .collect();
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    std::fs::write(path, wav).unwrap();
}

/// A library of recordings (id, what a listening model heard).
fn library(name: &str, recordings: &[(&str, &str)]) -> (Library, Shelf) {
    let dir = std::env::temp_dir().join(format!("cubiq-foley-hits-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut index = String::from("id\tpath\tlicence\tauthor\tsource\tseconds\ttags\tyamnet_top3\tsynth_p\trecorded\n");
    for (i, (id, heard)) in recordings.iter().enumerate() {
        write_hit(&dir.join(format!("{id}.wav")), i as u32 + 1);
        index.push_str(&format!("{id}\t{id}.wav\tCC0-1.0\ttest\ttest\t0.25\t\t{heard}\t0.05\tyes\n"));
    }
    std::fs::write(dir.join("cubiq-sounds.tsv"), index).unwrap();
    let shelf = Shelf::new(None, std::slice::from_ref(&dir), false);
    assert!(shelf.problems.is_empty(), "{:?}", shelf.problems);
    (Library(dir), shelf)
}

#[test]
fn a_punch_plays_a_punch_not_a_pipe_that_sounds_like_one() {
    let (_dir, shelf) = library(
        "punch",
        &[
            ("metal-pipe", "Whack, thwack:0.900;Thump, thud:0.600"),
            ("fist-punch", "Whack, thwack:0.300;Knock:0.200"),
        ],
    );
    let d = design_or_explain("punch to the face", &shelf, 0).unwrap();
    assert_eq!(d.layers[0].ids, ["fist-punch"], "{:?}", d.used);
}

#[test]
fn without_a_recording_named_so_what_it_was_heard_as_decides() {
    let (_dir, shelf) = library("fallback", &[("metal-pipe", "Whack, thwack:0.900;Thump, thud:0.600")]);
    let d = design_or_explain("punch to the face", &shelf, 0).unwrap();
    assert_eq!(d.layers[0].ids, ["metal-pipe"], "{:?}", d.used);
}

#[test]
fn a_fall_in_mud_has_mud_in_it() {
    let (_dir, shelf) = library(
        "mud",
        &[
            ("fist-punch", "Thump, thud:0.900;Thunk:0.800"),
            ("mud-squelch", "Liquid:0.300;Slosh:0.200"),
            ("body-fall", "Thump, thud:0.400;Knock:0.200"),
        ],
    );
    let d = design_or_explain("fall into mud", &shelf, 0).unwrap();
    assert_eq!(d.layers[0].ids, ["mud-squelch"], "{:?}", d.used);
}

#[test]
fn the_words_pick_the_hit_they_name() {
    let (_dir, shelf) = library("recipes", &[("thing", "Knock:0.500")]);
    for (words, recipe) in [
        ("punch to the face", "punch"),
        ("block a punch with the palm", "punch"),
        ("slap in the face", "slap"),
        ("sword stabs flesh", "stab"),
        ("body falls on a wooden floor", "landing"),
        ("knocked down onto gravel", "fall on gravel"),
        ("fall into mud", "fall in mud"),
        ("dropping a stone on concrete", "stone dropped"),
        ("bone crack", "bone break"),
        ("dribbling a basketball", "bouncing ball"),
        ("bowling strike", "bowling"),
        ("tennis ball hit", "tennis"),
        ("golf swing hit", "golf"),
        ("baseball bat hits ball", "baseball"),
    ] {
        let said = match design_or_explain(words, &shelf, 0) {
            Ok(d) => d.used[0].trim_start_matches("recipe ").to_string(),
            Err(e) => e.recipe.unwrap_or_default(),
        };
        assert_eq!(said.split(':').next(), Some(recipe), "{words}: {said}");
    }
}

#[test]
fn hit_words_name_what_they_are_heard_as() {
    assert!(classes_for("dribbling a basketball").contains(&"Basketball bounce"));
    assert!(classes_for("fist hits a jaw").contains(&"Whack, thwack"));
    assert!(classes_for("someone collapses").contains(&"Thump, thud"));
}
