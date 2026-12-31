//! Smooth Clay models in the engine: read back from their file, moved by the
//! rig made from the same text, in games and in films.

use glam::{DAffine3, DQuat, DVec3, Vec3};
use voxel_api::people::ScenePerson;
use voxel_api::session::clay;
use voxel_api::{Session, SessionConfig};

const HERO: &str = "model hero\noutput smooth\ncolor a #a04030\ncolor lamp #ffcc44 glow=1\npart hips at=0,0.9,0\n  box size=0.25,0.5,0.35 round=0.04 color=a\npart arm_r on hips at=0,0.2,0.2\n  tube 0,0,0 0,0,0.5 r=0.05 color=a\npart lamp on arm_r at=0,0,0.5\n  ball size=0.16 color=lamp\npart leg_r on hips at=0,-0.2,0.08\n  tube 0,0,0 0,-0.7,0 r=0.06 color=a";

/// Where the corners are in the world.
fn corners(p: &ScenePerson) -> Vec<DVec3> {
    let mut out = Vec::new();
    for v in p.meshes.iter().flat_map(|m| &m.is.vertices) {
        let at = Vec3::from(v.at);
        let to: Vec3 = (0..4)
            .map(|k| p.joints[v.joint[k] as usize].transform_point3(at) * v.weight[k] as f32 / 255.0)
            .sum();
        out.push(p.place.transform_point3(to.as_dvec3()));
    }
    out
}

fn bounds(p: &ScenePerson) -> (DVec3, DVec3) {
    let all = corners(p);
    all.iter().fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)))
}

#[test]
fn a_rig_moves_the_smooth_model_and_things_stand_where_voxels_would() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    let make = |s: &mut Session, name: &str, text: &str| {
        let b = clay::build(text, Default::default(), true).unwrap();
        s.clay_save(name, &b, 16, true).unwrap()
    };
    make(&mut s, "hero", HERO);
    let rig = s.rig_get("hero").unwrap();
    assert_eq!(rig.smooth.as_deref(), Some("clay/hero"));
    let m = s.rig_person(&rig).unwrap().unwrap();
    assert!((m.height() - 1.2).abs() < 0.15, "{}", m.height());

    // It stands on the ground, as its voxels do.
    let place = DAffine3::from_translation(DVec3::new(10.0, 5.0, 0.0));
    let rest = m.posed(&rig, &rig.rest(), place, []);
    let (lo, hi) = bounds(&rest);
    assert!((lo.y - 5.0).abs() < 0.05 && (lo.x - 9.87).abs() < 0.05, "{lo} {hi}");
    assert!((hi.z - 0.78).abs() < 0.05, "{hi}");
    // The ball round it holds it all; light finds a simple body.
    let c = rest.place.transform_point3(rest.ball.0.as_dvec3());
    assert!(corners(&rest).iter().all(|p| p.distance(c) <= rest.ball.1 as f64));
    assert!(rest.rods.len() >= 3);
    let looks: Vec<_> = rest.meshes.iter().flat_map(|m| &m.is.parts).map(|p| p.look).collect();
    assert!(looks.iter().any(|l| l.glow > 0.5) && looks.iter().any(|l| l.glow == 0.0));
    assert!(looks.iter().all(|l| l.picture.is_some() && l.relief.is_some()));

    // Pictures of a level show it instead of its voxels, turned and sized
    // as the entity is.
    let hero = voxel_api::session::figures::Figure {
        id: 0,
        acting: None,
        drawn: None,
        colours: None,
        own: None,
        pos: DVec3::new(3.0, 0.0, 0.0),
        yaw: 90.0,
        rot: None,
        scale: 2.0,
        model: None,
        rig: Some("hero"),
        clip: None,
        motion: voxel_api::session::figures::STILL,
        attached: &[],
        collapse: None,
    };
    let (objects, people) = s.scene(&[hero], 0.0);
    assert_eq!((objects.len(), people.len()), (0, 1));
    let (low, _) = bounds(&people[0]);
    assert!(low.y.abs() < 0.1 && (low.x - (3.0 - 1.56)).abs() < 0.1, "{low}");

    // A joining player gets the smooth model, not the text.
    s.world_create("w", "flat", &serde_json::json!({"height": 0}), 1, "", true).unwrap();
    let files: Vec<String> = s.snapshot_files().unwrap().1.into_iter().map(|f| f.0).collect();
    assert!(files.contains(&"assets/clay/hero.glb".to_string()), "{files:?}");
    assert!(files.iter().all(|f| !f.ends_with(".clay")));

    // An arm that goes up takes its lamp along.
    let mut up = rig.rest();
    up.0[rig.part_index("arm_r").unwrap()].0 = DQuat::from_rotation_x(-1.5);
    let (_, high) = bounds(&m.posed(&rig, &up, place, []));
    assert!(high.y > hi.y + 0.3 && high.z < hi.z - 0.3, "{hi} {high}");

    // A person chosen for the rig stays when the model is written again;
    // without `output smooth` its own smooth look goes.
    make(&mut s, "hero", &HERO.replace("output smooth\n", ""));
    let plain = s.rig_get("hero").unwrap();
    assert_eq!(plain.smooth, None);
    assert!(s.rig_person(&plain).unwrap().is_none());
    assert!(s.rig_problems(&rig).iter().any(|p| p.contains("no smooth Clay model 'hero'")));

    // A thing without joints: its middle is where its voxels' middle is.
    make(&mut s, "cup", "model cup\noutput smooth\nball at=0,0.4,0 size=0.3 color=#808080");
    let cup = voxel_api::people::mould::get(&s.clay_smooth("cup").unwrap()).unwrap();
    let (lo, hi) = bounds(&cup.still(DAffine3::from_translation(DVec3::Y * 2.0)));
    assert!(((lo + hi) * 0.5).distance(DVec3::Y * 2.0) < 0.03, "{lo} {hi}");
    assert!(((hi - lo).y - 0.3).abs() < 0.03);
    let hero = voxel_api::session::figures::Figure {
        rig: None,
        model: Some("cup"),
        yaw: 0.0,
        ..hero
    };
    let (objects, people) = s.scene(&[hero], 0.0);
    assert_eq!((objects.len(), people.len()), (0, 1));
    let (lo, hi) = bounds(&people[0]);
    assert!(lo.y.abs() < 0.06 && ((hi - lo).y - 0.6).abs() < 0.06, "{lo} {hi}");
}

#[test]
fn a_film_shows_a_smooth_body() {
    let dir = tempfile::tempdir().unwrap();
    let film = r##"{"seconds": 1, "fps": 10, "width": 64, "height": 64,
     "camera": {"fov": 45, "keys": [{"t": 0, "pos": [4, 1, 0], "look_at": [0, 1, 0]}]},
     "models": {"ball": {"clay": "ball.clay", "voxel": 0.05}},
     "actors": [{"clay": "hero.clay", "motion": "hero.kata", "held": [{"model": "ball", "bone": "hand_r"}],
       "cloth": [{"kind": "skirt", "bone": "hips", "colour": "#a02030", "length": 0.6, "top": [0.13, 0.15], "hem": [0.3, 0.4], "points": [32, 12]}]}]}"##;
    std::fs::write(dir.path().join("ball.clay"), "model ball\nball size=0.3 at=0,0.15,0\n").unwrap();
    std::fs::write(dir.path().join("hero.clay"), "model hero\noutput smooth\nbody human height=1.75\n").unwrap();
    std::fs::write(
        dir.path().join("hero.kata"),
        "at 0 stand\nat 1 stand: arm_r spread=90; hips fwd=0.5\n",
    )
    .unwrap();
    let p = dir.path().join("film.json");
    std::fs::write(&p, film).unwrap();
    let mut set = voxel_api::film::Set::load(&p).unwrap();
    let (a, b) = (set.scene(0.0).unwrap(), set.scene(1.0).unwrap());
    // The body with its skirt, and the ball it holds; nothing in voxels.
    assert_eq!((a.objects.len(), a.people.len()), (0, 2));
    let hero = |w: &voxel_api::render::WorldRef| w.people.iter().find(|p| p.meshes.len() > 1).unwrap().clone();
    let ((lo0, hi0), (lo1, hi1)) = (bounds(&hero(&a)), bounds(&hero(&b)));
    assert!((hi0.y - lo0.y - 1.75).abs() < 0.12, "{lo0} {hi0}");
    assert!(((lo1 + hi1) - (lo0 + hi0)).x > 0.7, "it walked: {lo0} {hi0} {lo1} {hi1}");
    assert!(hi1.z > hi0.z + 0.3, "the arm went up: {hi0} {hi1}");
}

#[test]
fn people_who_stand_in_a_smooth_model_come_with_it() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    let text = "model g\noutput smooth\ncolor a #a04030\npart plinth\n  box size=0.6,0.3,0.6 at=0,0.15,0 color=a\n\
        figure guard on plinth at=0,0.3,0\n  person man height=1.8\n  wear top #35503a\n  wear trousers #333333\nend";
    let b = clay::build(text, Default::default(), true).unwrap();
    s.clay_save("g", &b, 16, true).unwrap();
    let rig = s.rig_get("g").unwrap();
    let m = s.rig_person(&rig).unwrap().unwrap();
    let (lo, hi) = bounds(&m.posed(&rig, &rig.rest(), DAffine3::IDENTITY, []));
    assert!((hi.y - lo.y - 2.1).abs() < 0.1, "{lo} {hi}");
}

#[test]
fn a_big_model_with_a_moving_part_is_saved() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    // A flat chest 4 m wide with a lid that opens: at 8 mm voxels, the
    // finest a rig of 4 m gets, it is more voxels than one prefab holds.
    let text = "model chest\noutput smooth size=256 faces=2000\ncolor a #8a5a30\npart body at=0,0,0\n  box size=4,0.8,4 at=0,0.4,0 color=a\npart lid on body at=0,0.8,-2\n  box size=4,0.2,4 at=0,0.1,2 color=a";
    let b = clay::build(text, Default::default(), true).unwrap();
    let saved = s.clay_save("chest", &b, 16, true).unwrap();
    assert!(saved.rig.is_some(), "{saved:?}");
}

#[test]
fn glass_of_a_smooth_model_is_see_through_in_a_game() {
    let text = "model jar\noutput smooth\ncolor glass #a0d0d8 clear=0.75 rough=0.05\ncolor red #c02020\npart jar\n  \
                cyl r=0.1 height=0.3 at=0,0.15,0 color=glass\n  cut cyl r=0.09 height=0.3 at=0,0.16,0\npart ball at=0,0.1,0\n  \
                ball size=0.1 color=red";
    let b = clay::build(text, Default::default(), true).unwrap();
    let bytes = clay::smooth_glb(&b.model, None).unwrap().0;
    let m = voxel_api::people::mould::Mould::read(&bytes).unwrap();
    let p = m.still(DAffine3::IDENTITY);
    let looks: Vec<_> = p.meshes.iter().flat_map(|m| &m.is.parts).map(|p| p.look).collect();
    assert!(looks.iter().any(|l| l.glass > 0.0) && looks.iter().any(|l| l.glass == 0.0));
    // The picture says how solid each dot is: thin walls little, the rest all.
    let solid: Vec<u8> = p.pictures[0].is.rgba.chunks(4).map(|c| c[3]).collect();
    assert!(solid.iter().any(|a| *a < 90) && solid.contains(&255));
}
