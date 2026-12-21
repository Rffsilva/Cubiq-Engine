//! Engine team feedback: biomes a script can ask for, a warning when a
//! world never makes some of its biomes, and big figures drawn big in
//! pictures.

use glam::DVec3;
use voxel_api::session::figures::{Figure, STILL};
use voxel_api::session::{Session, SessionConfig};

fn session(d: &tempfile::TempDir) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s
}

#[test]
fn biomes_are_named_and_missing_ones_are_warned_about() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d);
    // The ready-made example reaches every biome: no warning.
    let info = s.world_create("new", "layered", &serde_json::Value::Null, 7, "", true).unwrap();
    assert!(!info.notes.iter().any(|n| n.contains("biomes")), "{:?}", info.notes);
    assert_eq!(info.params["climate_spread"], 2.5);
    let mut names = std::collections::BTreeSet::new();
    for i in 0..400 {
        let (x, z) = (i as f64 * 211.0 - 40000.0, (i * 37 % 400) as f64 * 173.0 - 35000.0);
        names.insert(s.biome_at(x, z).unwrap().unwrap());
    }
    for b in ["plains", "forest", "mountains", "desert", "tundra"] {
        assert!(names.contains(b), "{b} never found: {names:?}");
    }
    let g = s.ground_height(&[[0.0, 0.0]], &voxel_api::session::Cancel::new(None)).unwrap();
    assert!(g[0].biome.is_some(), "{g:?}");

    // A world saved before climate_spread existed: the example's desert
    // is (almost) never made, and opening it says so.
    let mut old = info.params.clone();
    old.as_object_mut().unwrap().remove("climate_spread");
    let info = s.world_create("old", "layered", &old, 7, "", false).unwrap();
    assert!(
        info.notes
            .iter()
            .any(|n| n.starts_with("warning:") && n.contains("desert") && n.contains("climate_spread")),
        "{:?}",
        info.notes
    );

    // Worlds without biomes: none, and no warning.
    let info = s.world_create("flat", "flat", &serde_json::json!({}), 1, "", false).unwrap();
    assert!(info.notes.is_empty(), "{:?}", info.notes);
    assert_eq!(s.biome_at(3.0, 4.0).unwrap(), None);
}

#[test]
fn scaled_figures_are_drawn_bigger_from_their_feet() {
    let d = tempfile::tempdir().unwrap();
    let s = session(&d);
    let fig = |scale| Figure {
        pos: DVec3::new(10.0, 2.0, -3.0),
        yaw: 30.0,
        rot: None,
        scale,
        model: None,
        rig: Some("player"),
        clip: None,
        motion: STILL,
    };
    let one = s.scene_objects(&[fig(1.0)], 0.0);
    let three = s.scene_objects(&[fig(3.0)], 0.0);
    assert!(!one.is_empty());
    assert_eq!(one.len(), three.len());
    let top = |objs: &[voxel_api::render::SceneObject]| objs.iter().map(|o| o.position.y).fold(f64::MIN, f64::max);
    let rise1 = top(&one) - 2.0;
    let rise3 = top(&three) - 2.0;
    assert!((rise3 - 3.0 * rise1).abs() < 1e-6, "{rise1} vs {rise3}");
    for (a, b) in one.iter().zip(&three) {
        assert!((b.voxel_size - 3.0 * a.voxel_size).abs() < 1e-12);
    }
}
