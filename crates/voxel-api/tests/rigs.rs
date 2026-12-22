//! Rigs: the built-in player, saving a copy, problems, posing to a model,
//! and rigs travelling with a game snapshot.

use serde_json::json;
use voxel_api::{ErrorCode, Session, SessionConfig};

#[test]
fn rigs_save_check_pose_and_travel() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();

    let list = s.rig_list().unwrap();
    assert!(list.iter().any(|r| r.name == "player" && r.builtin), "{list:?}");
    let player = s.rig_get("player").unwrap();
    assert!(s.rig_problems(&player).is_empty());

    // A copy with a new clip.
    let mut hero = player.clone();
    hero.clips.remove("run");
    s.rig_save("hero", &hero).unwrap();
    let wave: voxel_anim::Clip = serde_json::from_value(json!({
        "length": 1.0, "looping": false,
        "tracks": {"arm_r": [{"t": 0, "rot": [0, 0, 0]}, {"t": 0.5, "rot": [-150, 0, 0]}]}
    }))
    .unwrap();
    // Read once and kept, and read again when the file changes.
    assert!(!s.rig_shared("hero").unwrap().clips.contains_key("wave"));
    std::thread::sleep(std::time::Duration::from_millis(120));
    let kept = s.rig_shared("hero").unwrap();
    assert!(std::sync::Arc::ptr_eq(&kept, &s.rig_shared("hero").unwrap()));
    let info = s.clip_save("hero", "wave", &wave).unwrap();
    assert!(s.rig_shared("hero").unwrap().clips.contains_key("wave"));
    assert!(info.clips.contains(&"wave".to_string()) && !info.builtin);
    assert_eq!(s.rig_get("hero").unwrap().clips["wave"], wave);

    // Problems are refused with the reason.
    let mut bad = hero.clone();
    bad.parts[0].model = "nothing".into();
    let e = s.rig_save("bad", &bad).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument, "{e:?}");
    assert!(e.message.contains("nothing"), "{}", e.message);

    // Posed as one model: about 1.75 m tall at 3.125 cm voxels, feet at y 0.
    let (m, v, feet) = s.rig_pose_model(&player, &player.rest()).unwrap();
    let h = m.size().y as f64 * v;
    assert!((1.6..1.9).contains(&h), "{h}");
    assert!(feet.y.abs() < 1.0, "{feet}");
    assert!(m.voxels().iter().filter(|&&x| x != 0).count() > 4000);

    // With something in the hand, held out in front; a wrong part is named.
    let mut carry: voxel_sim::Attachment =
        serde_json::from_value(json!({"part": "hand_r", "model": "@player_head", "offset": [0.8, 0, 0]})).unwrap();
    let (c, _, _) = s.rig_pose_carrying(&player, &player.rest(), std::slice::from_ref(&carry)).unwrap();
    assert!(c.size().x as f64 * v > m.size().x as f64 * v + 0.4, "{} {}", c.size(), m.size());
    carry.part = "tentacle".into();
    let e = s.rig_pose_carrying(&player, &player.rest(), &[carry]).unwrap_err();
    assert!(e.message.contains("tentacle") && e.message.contains("hand_r"), "{e:?}");

    // Entities can use rigs; a missing rig is refused.
    let e = s
        .entity_place(&serde_json::from_value(json!({"kind": "npc", "pos": [0, 0, 0], "rig": "hero"})).unwrap())
        .unwrap();
    assert_eq!(e.rig.as_deref(), Some("hero"));
    assert!(
        s.entity_place(&serde_json::from_value(json!({"kind": "npc", "pos": [0, 0, 0], "rig": "ghost"})).unwrap())
            .is_err()
    );

    // Game snapshots carry the rig files.
    let (_, files) = s.snapshot_files().unwrap();
    assert!(
        files.iter().any(|f| f.0 == "assets/rigs/hero.toml"),
        "{:?}",
        files.iter().map(|f| &f.0).collect::<Vec<_>>()
    );

    s.rig_delete("hero").unwrap();
    assert!(s.rig_get("hero").is_err());
}

/// Level entities reach pictures as objects: a rigged one as its parts,
/// the same every time.
#[test]
fn level_entities_become_objects() {
    let d = tempfile::tempdir().unwrap();
    let mut s = voxel_api::Session::new(voxel_api::SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &serde_json::json!({"height": 0}), 1, "", true)
        .unwrap();
    assert!(s.world_ref().unwrap().objects.is_empty());
    let place: voxel_api::session::entities::EntityPlace =
        serde_json::from_value(serde_json::json!({"kind": "guard", "pos": [3, 0, -2], "rig": "player", "yaw": 90})).unwrap();
    s.entity_place(&place).unwrap();
    let parts = voxel_anim::builtin_rig("player").unwrap().parts.len();
    let a = s.world_ref().unwrap().objects;
    assert_eq!(a.len(), parts);
    let b = s.world_ref().unwrap().objects;
    for (x, y) in a.iter().zip(b.iter()) {
        assert_eq!((&x.key, x.position, x.rotation), (&y.key, y.position, y.rotation));
    }
    // Standing at its feet: every part is above the ground, near (3, -2).
    for o in a.iter() {
        assert!(
            o.position.y > 0.0 && (o.position.x - 3.0).abs() < 1.0 && (o.position.z + 2.0).abs() < 1.0,
            "{o:?}"
        );
    }
    // Voxels only, on request.
    assert!(s.world_terrain_ref().unwrap().objects.is_empty());
}
