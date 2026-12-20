//! Project sounds: import a WAV, list, play by name, travel with games.

use serde_json::json;
use voxel_api::{Session, SessionConfig};

#[test]
fn import_list_and_snapshot() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let root = s.project_root().unwrap();
    std::fs::create_dir_all(root.join("assets/import")).unwrap();
    // A stereo 22 kHz tone.
    let stereo: Vec<f32> = (0..22050).flat_map(|i| [(i as f32 * 0.1).sin() * 0.5; 2]).collect();
    voxel_audio::write_wav(&root.join("assets/import/door.wav"), &stereo, 22050).unwrap();

    let info = s.sound_import("door", "assets/import/door.wav", false).unwrap();
    assert!((info.seconds.unwrap() - 1.0).abs() < 0.01, "{info:?}");
    assert!(
        s.sound_import("door", "assets/import/door.wav", false).is_err(),
        "no silent overwrite"
    );
    s.sound_import("coin", "assets/import/door.wav", false).unwrap();
    assert_eq!(s.sound_takes("coin", "stone").len(), 1, "a recording replaces the built-in sound");
    s.sound_delete("coin").unwrap();
    assert!(
        s.sound_takes("coin", "stone").is_empty() && s.sound_exists("coin"),
        "and it comes back"
    );
    let list = s.sound_list().unwrap();
    assert!(list.iter().any(|x| x.name == "door" && !x.builtin));
    assert!(list.iter().any(|x| x.name == "step" && x.builtin && x.uses_material));
    assert!(s.sound_exists("door") && s.sound_exists("break") && !s.sound_exists("nope"));
    assert_eq!(s.sound_samples("door").unwrap().len(), 48000, "resampled to 48 kHz mono");
    let (_, files) = s.snapshot_files().unwrap();
    assert!(files.iter().any(|f| f.0 == "assets/sounds/door.wav"));
    s.sound_delete("door").unwrap();
    assert!(!s.sound_exists("door"));
}
