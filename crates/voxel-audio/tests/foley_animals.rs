//! The animals' words: what a recording of them must be heard as, and that
//! an animal is never replaced by another when the library lacks it.

use voxel_audio::foley::{class_weights, classes_for, design_or_explain, is_abstract};
use voxel_audio::library::{IndexOptions, Shelf, build_index};

fn weight(words: &str, main: &[&str], class: &str) -> f32 {
    let main: Vec<String> = main.iter().map(|w| w.to_string()).collect();
    class_weights(words, &main)
        .iter()
        .find(|x| x.0 == class)
        .map(|x| x.1)
        .unwrap_or(0.0)
}

#[test]
fn everyday_animal_words_name_their_own_class_first() {
    for (words, class) in [
        ("geese flying over", "Goose"),
        ("turkey gobbling", "Turkey"),
        ("toad in a pond", "Croak"),
        ("raven", "Caw"),
        ("dove", "Coo"),
        ("wolves at night", "Canidae, dogs, wolves"),
        ("whale song", "Whale vocalization"),
        ("mosquito whine", "Mosquito"),
        ("chicken coop", "Cluck"),
        ("horse trotting on cobblestones", "Clip-clop"),
        ("hooves on stone", "Clip-clop"),
    ] {
        assert!(classes_for(words).contains(&class), "{words}: {:?}", classes_for(words));
        assert!(!is_abstract(words), "{words}");
    }
    // A mosquito is nearer to a fly than to a cricket.
    let m = ["mosquito"];
    assert!(weight("mosquito whine", &m, "Fly, housefly") > weight("mosquito whine", &m, "Cricket"));
}

#[test]
fn what_the_animal_does_counts_fully() {
    // "hissing" is one of the words that chose the recipe, so a hiss is
    // worth as much as a cat.
    assert!(weight("cat hissing", &["cat", "hissing"], "Hiss") >= weight("cat hissing", &["cat", "hissing"], "Meow"));
}

/// A library of one recording heard as an animal.
fn library(name: &str, file: &str, classes: &str) -> (std::path::PathBuf, Shelf) {
    let dir = std::env::temp_dir().join(format!("cubiq-animals-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(dir.join(file), spec).unwrap();
    for i in 0..22_050 {
        let t = i as f32 / 44_100.0;
        let x = (t * 900.0 * std::f32::consts::TAU).sin() * (1.0 - 2.0 * t) * 0.5;
        w.write_sample((x * 32_000.0) as i16).unwrap();
    }
    w.finalize().unwrap();
    std::fs::write(
        dir.join("index.tsv"),
        format!("path\tlicence\tyamnet_top3\trecorded\n{file}\tCC0-1.0\t{classes}\tyes\n"),
    )
    .unwrap();
    build_index(&dir, &IndexOptions::default()).unwrap();
    let shelf = Shelf::new(None, std::slice::from_ref(&dir), false);
    (dir, shelf)
}

#[test]
fn another_animal_never_stands_in_for_one_without_a_class() {
    let (dir, shelf) = library("duck", "duck-quack-1.wav", "Animal:0.990;Duck:0.980;Quack:0.900");
    assert!(design_or_explain("duck quacking", &shelf, 0).is_ok());
    for words in ["monkeys screeching", "woodpecker", "seagulls", "elephant trumpeting", "cicadas"] {
        let e = design_or_explain(words, &shelf, 0).unwrap_err();
        assert!(e.message.contains("nothing in the sound library fits"), "{words}: {}", e.message);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_animal_call_keeps_its_natural_start() {
    let (dir, shelf) = library("woodpecker", "woodpecker-1.wav", "Bird:0.900;Animal:0.800");
    let d = design_or_explain("woodpecker", &shelf, 0).unwrap();
    assert!(!d.source.contains("onset"), "{}", d.source);
    let _ = std::fs::remove_dir_all(dir);
}
