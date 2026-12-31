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
        id: 0,
        acting: None,
        drawn: None,
        colours: None,
        own: None,
        pos: DVec3::new(10.0, 2.0, -3.0),
        yaw: 30.0,
        rot: None,
        scale,
        model: None,
        rig: Some("player"),
        clip: None,
        motion: STILL,
        attached: &[],
        collapse: None,
    };
    let one = s.scene(&[fig(1.0)], 0.0).0;
    let three = s.scene(&[fig(3.0)], 0.0).0;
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

/// A sword: a thin blade 1 m long.
fn sword(s: &mut Session) {
    let parts: Vec<voxel_api::prefabs::ShapePart> = serde_json::from_value(serde_json::json!([
        {"shape": {"kind": "box", "min": [0, 0, 0], "max": [0.125, 1.0, 0.0625]}, "material": "rock"}
    ]))
    .unwrap();
    s.prefab_from_shapes("sword", "", &parts, false, &voxel_api::session::Cancel::new(None))
        .unwrap();
}

#[test]
fn carried_models_follow_their_part_and_the_figure_scale() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d);
    sword(&mut s);
    let hand = [voxel_sim::Attachment {
        part: "arm_r".into(),
        model: "sword".into(),
        offset: Some([0.0, -0.3, 0.0]),
        turn: None,
        scale: Some(2.0),
        colours: Default::default(),
    }];
    let fig = |scale, attached| Figure {
        id: 0,
        acting: None,
        drawn: None,
        colours: None,
        own: None,
        pos: DVec3::new(10.0, 2.0, -3.0),
        yaw: 0.0,
        rot: None,
        scale,
        model: None,
        rig: Some("player"),
        clip: None,
        motion: STILL,
        attached,
        collapse: None,
    };
    let bare = s.scene(&[fig(1.0, &[])], 0.0).0;
    let armed = s.scene(&[fig(1.0, &hand)], 0.0).0;
    assert_eq!(armed.len(), bare.len() + 1);
    let sword = armed.iter().find(|o| !bare.iter().any(|b| b.key == o.key)).unwrap();
    // On the right (+z when facing +x), below the shoulder, at about hand
    // height, twice its own size.
    assert!(sword.position.z > -3.0 + 0.2, "{:?}", sword.position);
    assert!(sword.position.y > 2.0 + 0.3 && sword.position.y < 2.0 + 1.2, "{:?}", sword.position);
    let own = s.prefab_object("sword").unwrap().2;
    assert!((sword.voxel_size - 2.0 * own).abs() < 1e-12);
    // A giant carries it at the same place on its body, three times as big.
    let giant = s.scene(&[fig(3.0, &hand)], 0.0).0;
    let big = giant.iter().find(|o| o.key == sword.key).unwrap();
    assert!((big.voxel_size - 6.0 * own).abs() < 1e-12);
    let rise = |p: DVec3| p.y - 2.0;
    assert!((rise(big.position) - 3.0 * rise(sword.position)).abs() < 1e-6);
}

#[test]
fn effects_are_drawn_as_particles_the_same_each_time() {
    use voxel_api::session::effects::EffectShot;
    let d = tempfile::tempdir().unwrap();
    let s = session(&d);
    let shot = EffectShot {
        name: "sparks".into(),
        pos: DVec3::new(0.0, 5.0, 0.0),
        dir: None,
        material: None,
        start: 10.0,
    };
    let a = s.effect_objects(std::slice::from_ref(&shot), 10.1, DVec3::ZERO);
    let b = s.effect_objects(std::slice::from_ref(&shot), 10.1, DVec3::ZERO);
    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.position, y.position);
        assert_eq!(x.model.size(), glam::IVec3::ONE);
    }
    // Before it starts and long after, nothing.
    assert!(s.effect_objects(std::slice::from_ref(&shot), 9.0, DVec3::ZERO).is_empty());
    assert!(s.effect_objects(&[shot], 100.0, DVec3::ZERO).is_empty());
    // An unknown effect is left out.
    let none = EffectShot {
        name: "no_such".into(),
        pos: DVec3::ZERO,
        dir: None,
        material: None,
        start: 0.0,
    };
    assert!(s.effect_objects(&[none], 0.1, DVec3::ZERO).is_empty());
}

#[test]
fn world_describe_lists_the_biomes_with_a_point_in_each() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d);
    s.world_create("new", "layered", &serde_json::Value::Null, 7, "", true).unwrap();
    let args: voxel_api::session::digest::DescribeArgs =
        serde_json::from_value(serde_json::json!({"area": {"min": [-3000, -3000], "max": [3000, 3000]}, "detail": "low"})).unwrap();
    let w = s.world_describe(&args, &voxel_api::session::Cancel::new(None)).unwrap();
    assert!(w.biomes.len() >= 3, "{:?}", w.biomes);
    let total: f64 = w.biomes.iter().map(|b| b.share).sum();
    assert!((total - 1.0).abs() < 0.05, "{total}");
    for b in &w.biomes {
        assert_eq!(s.biome_at(b.at[0], b.at[1]).unwrap().as_deref(), Some(b.biome.as_str()));
    }
    // A flat world has none.
    s.world_create("flat", "flat", &serde_json::json!({}), 1, "", true).unwrap();
    let w = s
        .world_describe(
            &serde_json::from_value(serde_json::json!({})).unwrap(),
            &voxel_api::session::Cancel::new(None),
        )
        .unwrap();
    assert!(w.biomes.is_empty());
}

/// Dev team issue #95: what a player holds (`game.hold`) is drawn in front
/// of the camera, as the game window draws it, at the game's scale, and
/// moves while the arm swings.
#[test]
fn held_things_are_drawn_in_front_of_the_eye() {
    use voxel_api::hands::{HandMotion, Held};
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d);
    sword(&mut s);
    let eye = DVec3::new(3.0, 10.0, -2.0);
    // Looking along +z, level.
    let draw = |held: &Held<'_>, m: HandMotion| s.hand_objects(held, m, eye, 90.0, 0.0);
    let plain = Held {
        model: Some("sword"),
        ..Default::default()
    };
    let o = draw(&plain, HandMotion::REST);
    assert_eq!(o.len(), 1);
    let (sword_key, _, _) = s.prefab_object("sword").unwrap();
    assert_eq!(o[0].key, sword_key);
    // In front (+z), to the right (-x when looking along +z), below the
    // eye and within 0.4 m of it.
    let d = o[0].position - eye;
    assert!(d.z > 0.05 && d.x < -0.02 && d.y < 0.0 && d.length() < 0.4, "{d}");
    // The game's scale, offset and turn.
    let big = Held {
        scale: Some(1.5),
        offset: Some([0.0, 0.2, 0.0]),
        turn: Some([90.0, 0.0, 0.0]),
        ..plain
    };
    let b = draw(&big, HandMotion::REST);
    assert!((b[0].voxel_size / o[0].voxel_size - 1.5).abs() < 1e-9);
    assert!((b[0].position.y - o[0].position.y - 0.2 * voxel_api::hands::SHRINK).abs() < 1e-9);
    assert!(b[0].rotation.angle_between(o[0].rotation) > 1.0);
    // Mid-swing it has moved.
    let swing = HandMotion {
        swing: Some(0.1),
        ..HandMotion::REST
    };
    assert!(draw(&plain, swing)[0].position.distance(o[0].position) > 0.01);
    // The bare arm is drawn too; a prefab that is not there draws nothing.
    assert_eq!(draw(&Held::default(), HandMotion::REST).len(), 1);
    let missing = Held {
        model: Some("nothing"),
        ..Default::default()
    };
    assert!(draw(&missing, HandMotion::REST).is_empty());
}

/// Dev team issue #283: through its own eyes a figure sees its own body
/// without its head, and a rig in the hand moves with its clip.
#[test]
fn the_own_body_is_seen_from_its_eyes() {
    use voxel_anim::own::OwnBody;
    use voxel_api::hands::{HandMotion, Held, Swing};
    use voxel_api::session::figures::Own;
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d);
    sword(&mut s);
    let body = OwnBody::default();
    let carry = |part: &str| voxel_sim::Attachment {
        part: part.into(),
        model: "sword".into(),
        offset: None,
        turn: None,
        scale: None,
        colours: Default::default(),
    };
    let attached = [carry("hand_r"), carry("head")];
    let fig = |own| Figure {
        id: 0,
        acting: None,
        drawn: None,
        colours: None,
        own,
        pos: DVec3::new(3.0, 1.0, 2.0),
        yaw: 90.0,
        rot: None,
        scale: 1.0,
        model: None,
        rig: Some("human"),
        clip: None,
        motion: STILL,
        attached: &attached,
        collapse: None,
    };
    let own = |pitch| {
        Some(Own {
            body: &body,
            eye: 1.62,
            pitch,
        })
    };
    let (others, _) = s.scene(&[fig(None)], 0.5);
    let (mine, _) = s.scene(&[fig(own(0.0))], 0.5);
    // Head, neck and the hat are gone, the rest is there.
    assert_eq!(others.len() - mine.len(), 3);
    let (key, ..) = s.prefab_object("sword").unwrap();
    assert_eq!(mine.iter().filter(|o| o.key == key).count(), 1);
    // Nothing is in the camera: all of it is behind or below the eyes.
    let eye = DVec3::new(3.0, 1.0 + 1.62, 2.0);
    assert!(mine.iter().all(|o| o.position.distance(eye) > 0.2 && o.position.y < eye.y));

    // The rig in front of the eyes, its hand holding the sword.
    let held = Held {
        model: Some("sword"),
        rig: Some("human"),
        ..Default::default()
    };
    let reload = Swing {
        seconds: 1.0,
        clip: Some("run".into()),
        ..Default::default()
    };
    let at = |swing| {
        let m = HandMotion {
            swing,
            how: Some(&reload),
            ..HandMotion::REST
        };
        let (o, _) = s.hand_scene(&held, m, eye, 90.0, 0.0, 9.0);
        assert!(o.len() > 10);
        let sword = o.iter().find(|o| o.key == key).unwrap().position;
        // Effects are on the same line from the eye, at full size.
        let look = voxel_api::hands::camera_basis(90.0, 0.0);
        let spots = s.hand_spots(&held, m, eye, look, 9.0);
        let on = spots.iter().find(|p| p.name == "sword").unwrap().at;
        assert!((sword - eye).normalize().dot((on - eye).normalize()) > 1.0 - 1e-6);
        assert!(((on - eye) * voxel_api::hands::SHRINK).distance(sword - eye) < 1e-6);
        sword
    };
    assert!(at(Some(0.3)).distance(at(None)) > 0.01);
    assert!(at(Some(0.0)).distance(at(None)) < 1e-9);
}
