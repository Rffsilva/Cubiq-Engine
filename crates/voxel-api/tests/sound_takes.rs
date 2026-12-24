//! Hum takes through the session: a game's sound library (indexed from a
//! folder of tiny generated recordings), finding recordings by words,
//! writing sounds that play them, credits for CC-BY recordings, refusals
//! for unknown licences, and errors that say what to do.

use std::path::Path;

use voxel_api::Session;
use voxel_api::session::sound_takes::LibraryChange;

const SR: f32 = 48000.0;

fn wav(path: &Path, x: &[f32]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let st: Vec<f32> = x.iter().flat_map(|v| [*v, *v]).collect();
    voxel_audio::write_wav(path, &st, 48000).unwrap();
}

/// A ringing metal hit, a dull thump and a hiss.
fn clang(secs: f32) -> Vec<f32> {
    clang_at(secs, 2300.0)
}

fn clang_at(secs: f32, hz: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            ((std::f32::consts::TAU * hz * t).sin() + 0.5 * (std::f32::consts::TAU * hz * 1.6 * t).sin()) * 0.4 * (-t / 0.15).exp()
        })
        .collect()
}

fn thump() -> Vec<f32> {
    (0..(0.4 * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            (std::f32::consts::TAU * 60.0 * t).sin() * 0.8 * (-t / 0.08).exp()
        })
        .collect()
}

fn hiss() -> Vec<f32> {
    let mut s = 12345u32;
    (0..(2.5 * SR) as usize)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32 - 0.5) * 0.3
        })
        .collect()
}

fn library(dir: &Path) {
    wav(&dir.join("metal/sword_clash_01.wav"), &clang(0.6));
    wav(&dir.join("metal/sword_clash_02.wav"), &clang_at(0.5, 3100.0));
    wav(&dir.join("body/punch_heavy.wav"), &thump());
    wav(&dir.join("air/wind_loop.wav"), &hiss());
    wav(&dir.join("odd/mystery.wav"), &thump());
    std::fs::write(
        dir.join("index.tsv"),
        "path\tsource\tlicence\tauthor\ttags\n\
         metal/sword_clash_01.wav\tTest Blades\tCC-BY-4.0\tAda Smith\tsword clash steel\n\
         metal/sword_clash_02.wav\tTest Blades\tCC-BY-4.0\tAda Smith\tsword clash steel\n\
         body/punch_heavy.wav\tTest Bodies\tCC0-1.0\tBob\tpunch impact body\n\
         air/wind_loop.wav\tTest Air\tCC0-1.0\tBob\twind ambience\n",
    )
    .unwrap();
}

fn session(d: &Path) -> Session {
    let mut s = Session::new(voxel_api::SessionConfig::default());
    s.project_create(&d.join("game").to_string_lossy(), None, "test").unwrap();
    s
}

#[test]
fn a_library_is_indexed_searched_and_played_with_credits() {
    let d = tempfile::tempdir().unwrap();
    let lib = d.path().join("lib");
    library(&lib);
    let s = session(d.path());

    // Added: indexed first, written to sound_library.toml.
    let st = s
        .sound_library(&LibraryChange {
            add: Some(lib.to_string_lossy().into()),
            shared: Some(false),
            ..Default::default()
        })
        .unwrap();
    let ix = st.indexed.as_ref().expect("indexed on add");
    assert_eq!(ix.recordings, 5);
    assert_eq!(ix.licences.get("unknown"), Some(&1), "{ix:?}");
    assert!(lib.join(voxel_audio::library::INDEX_FILE).is_file());
    assert!(d.path().join("game/sound_library.toml").is_file());
    let game_lib = st.libraries.iter().find(|l| l.from == "game").unwrap();
    assert_eq!(game_lib.recordings, 5);

    // Words find the right recordings, best first; measures describe them.
    let f = s.sound_find("sword clash", 5, None).unwrap();
    assert!(f.recordings[0].id.starts_with("sword-clash"), "{:?}", f.recordings);
    assert_eq!(f.recordings[0].licence, "CC-BY-4.0");
    assert!(f.recordings[0].description.contains("tonal"), "{}", f.recordings[0].description);
    let low = s.sound_find("heavy punch", 3, None).unwrap();
    assert_eq!(low.recordings[0].id, "punch-heavy");
    assert!(low.recordings[0].measures.low > 0.5);
    assert!(
        s.sound_find("wind", 3, Some(1.0))
            .unwrap()
            .recordings
            .iter()
            .all(|r| r.id != "wind-loop")
    );
    assert!(s.sound_find("", 3, None).is_err());

    // A sound from two takes and a voice: rendered, saved, credited.
    let src = "take steel = sword-clash-01 sword-clash-02: trim 0 0.3; onset\n  filter hp cut=300\n\
               take body = punch-heavy: speed 0.8; level -4\nvoice crack = crack\n\
               at 0 steel x\nat 0 body x\nat 0 crack x 0.1\n";
    let (info, _, r, heard, names) = s.sound_write_hum_variants("clash", src, false, 3).unwrap();
    assert_eq!(info.name, "clash");
    assert_eq!(names, vec!["clash", "clash_1", "clash_2"]);
    assert!(r.takes.iter().any(|t| t.credit.author == "Ada Smith"));
    assert!(!heard.listening.verdict.is_empty());
    let sounds = d.path().join("game/assets/sounds");
    for n in &names {
        assert!(sounds.join(format!("{n}.wav")).is_file(), "{n}");
    }
    // The variants are the same text with another seed: another
    // recording of the pool.
    let v1 = std::fs::read_to_string(sounds.join("clash_1.hum")).unwrap();
    assert!(v1.starts_with("seed 1\n"), "{v1}");
    assert!(std::fs::read(sounds.join("clash.wav")).unwrap() != std::fs::read(sounds.join("clash_1.wav")).unwrap());
    let credits = std::fs::read_to_string(d.path().join("game/CREDITS.md")).unwrap();
    assert!(
        credits.contains("Test Blades") && credits.contains("Ada Smith") && credits.contains("CC-BY"),
        "{credits}"
    );
    assert!(credits.contains("Test Bodies"), "{credits}");
    let list = s.credits_list().unwrap();
    let blades = list.credits.iter().find(|c| c.pack == "Test Blades").unwrap();
    assert!(blades.items.iter().any(|i| i.starts_with("sound clash")), "{:?}", blades.items);

    // A recording with no known licence is refused, saying what to do.
    let e = s.sound_write_hum("odd", "take t = mystery\nat 0 t x\n", false).unwrap_err();
    assert!(e.message.contains("not CC0 or CC-BY"), "{e:?}");
    assert!(e.hint.as_deref().unwrap_or("").contains("confirmed_by_person"), "{e:?}");
    assert!(!sounds.join("odd.wav").exists());

    // A name nobody has: close ones are named.
    let e = s.sound_hum_render("take t = sword-clsh\nat 0 t x\n").unwrap_err();
    assert!(e.message.contains("sword-clash"), "{}", e.message);
    // A file the game does not have.
    let e = s.sound_hum_render("take t = sfx/none.wav\nat 0 t x\n").unwrap_err();
    assert!(
        e.message.contains("assets/sounds") || e.message.contains("sounds folder"),
        "{}",
        e.message
    );
    // A file it has (any WAV/OGG/FLAC in assets/sounds).
    wav(&sounds.join("sfx/own.wav"), &clang(0.3));
    let (_, r, _) = s.sound_hum_render("take t = sfx/own.wav: semi -5\nat 0 t x\n").unwrap();
    assert!(r.samples.iter().any(|v| v.abs() > 0.05));
    assert_eq!(r.takes[0].credit.library, "game");

    // Removed again: the takes no longer find it.
    s.sound_library(&LibraryChange {
        remove: Some(lib.to_string_lossy().into()),
        ..Default::default()
    })
    .unwrap();
    let e = s.sound_hum_render("take t = punch-heavy\nat 0 t x\n").unwrap_err();
    assert!(e.message.contains("sound_library"), "{}", e.message);
}

#[test]
fn an_index_refresh_keeps_ids_and_measures_only_what_changed() {
    let d = tempfile::tempdir().unwrap();
    let lib = d.path().join("lib");
    library(&lib);
    let o = voxel_audio::library::IndexOptions::default();
    let first = voxel_audio::library::build_index(&lib, &o).unwrap();
    assert_eq!(first.measured, 5);
    wav(&lib.join("metal/sword_clash_03.wav"), &clang(0.4));
    std::fs::remove_file(lib.join("odd/mystery.wav")).unwrap();
    let again = voxel_audio::library::build_index(&lib, &o).unwrap();
    assert_eq!((again.measured, again.kept, again.removed, again.recordings), (1, 4, 1, 5));
    // Kept outside the folder: the folder is untouched.
    let ext = d.path().join("elsewhere.tsv");
    let o2 = voxel_audio::library::IndexOptions {
        index_file: Some(ext.clone()),
        ..Default::default()
    };
    voxel_audio::library::build_index(&lib, &o2).unwrap();
    let l = voxel_audio::library::Library::open(&ext).unwrap();
    assert_eq!(l.entries.len(), 5);
    assert!(l.get("sword-clash-03").is_some());
    assert_eq!(l.root.canonicalize().unwrap(), lib.canonicalize().unwrap());
}
