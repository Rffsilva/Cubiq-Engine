//! Feedback pins: add, list, update, resolve, delete; saved per world.

use serde_json::json;
use voxel_api::render::CameraPose;
use voxel_api::session::pins::{PinAdd, PinStatus, PinUpdate};
use voxel_api::{EditOp, ErrorCode, Event, Session, SessionConfig, ShapeSpec};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn add(v: serde_json::Value) -> PinAdd {
    serde_json::from_value(v).unwrap()
}

#[test]
fn pins_round_trip_through_the_world_folder() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    s.subscribe(tx);
    assert!(s.pin_list().unwrap().is_empty());

    let cam = CameraPose {
        position: [6.0, 4.0, 2.0],
        yaw_deg: 200.0,
        pitch_deg: -30.0,
        fov_deg: 70.0,
    };
    let a = s
        .pin_add(
            "sam",
            &PinAdd {
                pos: [1.0, 0.0, 2.0],
                normal: Some([0.0, 2.0, 0.0]),
                text: "  put a door here  ".into(),
                camera: Some(cam),
                // Corners in any order are stored as [min, max].
                selection: Some([[2.0, 3.0, 1.0], [0.0, 0.0, 3.0]]),
                entity: None,
                tags: vec!["Door".into()],
            },
        )
        .unwrap();
    assert_eq!((a.id, a.text.as_str(), a.author.as_str()), (1, "put a door here", "sam"));
    assert_eq!(a.normal, [0.0, 1.0, 0.0]);
    assert_eq!(a.camera, cam);
    assert_eq!(a.selection, Some([[0.0, 0.0, 1.0], [2.0, 3.0, 3.0]]));
    assert_eq!(a.status, PinStatus::Open);
    assert_eq!(a.tags, ["door"]);
    assert!(a.added_ms > 0);
    assert!(rx.try_iter().any(|e| matches!(e, Event::PinsChanged { world } if world == "lvl")));

    // `created` is the journal entry number: later edits have higher ones.
    let edit = s
        .edit(
            "agent",
            &[EditOp::Fill {
                shape: ShapeSpec::Box {
                    min: [0.0, 0.0, 0.0],
                    max: [1.0, 1.0, 1.0],
                },
                material: voxel_api::MaterialRef::Name("rock".into()),
            }],
            None,
        )
        .unwrap();
    assert!(edit.seq > a.created);
    // An agent's note gets a camera that looks at its point.
    let b = s
        .pin_add("agent", &add(json!({"pos": [5, 0, 5], "text": "is this the right spot?"})))
        .unwrap();
    assert_eq!(b.id, 2);
    assert!(b.created >= edit.seq);
    let to = glam::DVec3::from_array(b.pos) - glam::DVec3::from_array(b.camera.position);
    assert!(to.normalize().dot(voxel_api::render::forward(&b.camera)) > 0.999);

    // Bad input names the field.
    let mut bad = |v| s.pin_add("agent", &add(v)).unwrap_err();
    assert_eq!(bad(json!({"pos": [0, 0, 0], "text": "   "})).field.as_deref(), Some("text"));
    assert_eq!(bad(json!({"pos": [0, 1e9, 0], "text": "x"})).field.as_deref(), Some("pos[1]"));
    assert_eq!(
        bad(json!({"pos": [0, 0, 0], "text": "x", "normal": [0, 0, 0]})).field.as_deref(),
        Some("normal")
    );
    assert_eq!(bad(json!({"pos": [0, 0, 0], "text": "x", "entity": 99})).code, ErrorCode::NotFound);

    // Resolve with a reply; the owner reopens; the reply stays.
    let r = s.pin_resolve("agent", 1, "door added, 1 m wide").unwrap();
    assert_eq!(
        (r.status, r.reply.as_str(), r.reply_author.as_str()),
        (PinStatus::Done, "door added, 1 m wide", "agent")
    );
    let r = s
        .pin_update(
            "sam",
            &PinUpdate {
                id: 1,
                status: Some(PinStatus::Open),
                text: Some("make the door wider".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        (r.status, r.text.as_str(), r.reply.as_str()),
        (PinStatus::Open, "make the door wider", "door added, 1 m wide")
    );
    // Resolving with no reply keeps the earlier one.
    assert_eq!(s.pin_resolve("agent", 1, " ").unwrap().reply, "door added, 1 m wide");
    // Replies make a thread; `reply` is the latest; a retried reply is
    // not written twice.
    let ask = |t: &str| PinUpdate {
        id: 1,
        reply: Some(t.into()),
        ..Default::default()
    };
    s.pin_update("sam", &ask("wider please")).unwrap();
    s.pin_update("sam", &ask("wider please")).unwrap();
    let r = s.pin_update("agent", &ask("how wide?")).unwrap();
    assert_eq!(
        r.replies.iter().map(|r| (r.author.as_str(), r.text.as_str())).collect::<Vec<_>>(),
        [("agent", "door added, 1 m wide"), ("sam", "wider please"), ("agent", "how wide?")]
    );
    assert_eq!((r.reply.as_str(), r.reply_author.as_str()), ("how wide?", "agent"));
    assert_eq!(r.thread_text().lines().count(), 3);
    // Tags, a move and a bad picture path; a bad field changes nothing.
    let r = s
        .pin_update(
            "agent",
            &PinUpdate {
                id: 1,
                tags: Some(vec!["question".into(), "door".into()]),
                pos: Some([1.0, 0.5, 2.0]),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!((r.tags.len(), r.pos), (2, [1.0, 0.5, 2.0]));
    let e = s
        .pin_update(
            "agent",
            &PinUpdate {
                id: 1,
                text: Some("changed".into()),
                image: Some("nope.png".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("image"));
    assert_eq!(s.pin_get(1).unwrap().text, "make the door wider");
    // Filters: status, tag, near.
    let find = |s: &Session, f: serde_json::Value| -> Vec<u32> {
        s.pin_find(&serde_json::from_value(f).unwrap())
            .unwrap()
            .iter()
            .map(|p| p.id)
            .collect()
    };
    assert_eq!(find(&s, json!({})), [1, 2]);
    assert_eq!(find(&s, json!({"tag": "Question"})), [1]);
    assert_eq!(find(&s, json!({"near": [5, 0, 6], "radius": 2})), [2]);
    assert_eq!(find(&s, json!({"status": "done"})), [1]);
    assert!(
        s.pin_find(&serde_json::from_value(json!({"near": [0, 0, 0], "radius": -1})).unwrap())
            .is_err()
    );
    // A picture is saved in the world's folder and goes with the pin.
    let p = s.pin_attach_png("agent", 2, b"\x89PNG fake").unwrap();
    assert_eq!(p.image.as_deref(), Some("worlds/lvl/pins/2.png"));
    let png = d.path().join("g/worlds/lvl/pins/2.png");
    assert!(png.exists());
    assert_eq!(s.pin_resolve("agent", 77, "x").unwrap_err().code, ErrorCode::NotFound);

    // Saved in the world's folder, and read back after a reopen.
    let file = d.path().join("g").join("worlds").join("lvl").join("pins.toml");
    assert!(std::fs::read_to_string(&file).unwrap().contains("make the door wider"));
    let before = s.pin_list().unwrap();
    s.close();
    let mut s = session(d.path());
    s.project_open("g").unwrap();
    assert_eq!(s.pin_list().unwrap(), before);
    assert_eq!(s.pin_get(2).unwrap().text, "is this the right spot?");

    // Deleted numbers are not given out again; pins belong to one world.
    s.pin_delete(2).unwrap();
    assert!(!png.exists(), "the pin's picture goes with it");
    assert_eq!(s.pin_delete(2).unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(s.pin_add("sam", &add(json!({"pos": [0, 0, 0], "text": "third"}))).unwrap().id, 3);
    s.world_create("other", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    assert!(s.pin_list().unwrap().is_empty());
    s.world_open("lvl").unwrap();
    assert_eq!(s.pin_list().unwrap().iter().map(|p| p.id).collect::<Vec<_>>(), vec![1, 3]);
    assert_eq!(s.pins_of_world("other").unwrap().len(), 0);
    assert_eq!(s.pins_of_world("lvl").unwrap().len(), 2);

    // Pins and their pictures follow a world through a rename.
    s.pin_attach_png("sam", 3, b"\x89PNG fake").unwrap();
    let r = s.world_rename("lvl", "level-1").unwrap();
    assert_eq!(r.pins_moved, 2);
    let p = s.pin_get(3).unwrap();
    assert_eq!(p.image.as_deref(), Some("worlds/level-1/pins/3.png"));
    assert!(d.path().join("g").join(p.image.unwrap()).exists());
}
