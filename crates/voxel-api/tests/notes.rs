//! Notes: pins with comments on places, areas and entities.

use serde_json::json;
use voxel_api::session::entities::EntityPlace;
use voxel_api::session::notes::{NoteAdd, NoteFilter, NoteStatus, NoteUpdate};
use voxel_api::{ErrorCode, Event, Session, SessionConfig};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn add(v: serde_json::Value) -> NoteAdd {
    serde_json::from_value(v).unwrap()
}

#[test]
fn add_list_reply_resolve_delete() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.world_create("other", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    s.world_open("lvl").unwrap();
    let door: EntityPlace = serde_json::from_value(json!({"kind": "prop", "name": "door", "pos": [40, 0, 0]})).unwrap();
    s.entity_place(&door).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    s.subscribe(tx);

    let a = s
        .note_add("ricardo", add(json!({"text": "door too small", "pos": [1, 2, 3]})))
        .unwrap();
    let b = s
        .note_add(
            "claude",
            add(json!({"text": "is this wall right?", "area": {"min": [10, 0, 0], "max": [12, 4, 2]}, "tags": ["question"]})),
        )
        .unwrap();
    let c = s
        .note_add("ricardo", add(json!({"text": "make it red", "entity": "door"})))
        .unwrap();
    let o = s
        .note_add("ricardo", add(json!({"text": "elsewhere", "world": "other", "pos": [0, 0, 0]})))
        .unwrap();
    assert_eq!((a.id, b.id, c.id, o.id), (1, 2, 3, 4));
    assert_eq!(a.world, "lvl");
    assert_eq!(a.status, NoteStatus::Open);
    assert!(rx.try_iter().any(|e| e == Event::NotesChanged { world: "lvl".into() }));

    // Where each note points: pin, middle of the area, the entity.
    assert_eq!(s.note_point(&b), Some([11.0, 2.0, 1.0]));
    assert_eq!(s.note_point(&c), Some([40.0, 0.0, 0.0]));

    fn ids(s: &Session, f: NoteFilter) -> Vec<u32> {
        s.notes_list(&f).unwrap().iter().map(|n| n.id).collect()
    }
    assert_eq!(ids(&s, NoteFilter::default()), vec![1, 2, 3, 4]);
    let lvl = || NoteFilter {
        world: Some("lvl".into()),
        ..Default::default()
    };
    assert_eq!(ids(&s, lvl()), vec![1, 2, 3]);
    assert_eq!(
        ids(
            &s,
            NoteFilter {
                near: Some([0.0, 0.0, 0.0]),
                radius: Some(5.0),
                ..lvl()
            }
        ),
        vec![1]
    );
    assert_eq!(
        ids(
            &s,
            NoteFilter {
                near: Some([38.0, 0.0, 0.0]),
                ..lvl()
            }
        ),
        vec![3]
    );
    assert_eq!(
        ids(
            &s,
            NoteFilter {
                tag: Some("question".into()),
                ..Default::default()
            }
        ),
        vec![2]
    );

    // Reply, then resolve with a reply.
    let n = s
        .note_update(
            1,
            "claude",
            NoteUpdate {
                reply: Some("widened it to 2 m".into()),
                status: Some(NoteStatus::Done),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(n.status, NoteStatus::Done);
    assert_eq!(n.replies.len(), 1);
    assert_eq!(n.replies[0].author, "claude");
    assert_eq!(
        ids(
            &s,
            NoteFilter {
                status: Some(NoteStatus::Open),
                ..lvl()
            }
        ),
        vec![2, 3]
    );
    // Move a note.
    let n = s
        .note_update(
            2,
            "claude",
            NoteUpdate {
                pos: Some([5.0, 0.0, 5.0]),
                clear_place: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!((n.pos, n.area), (Some([5.0, 0.0, 5.0]), None));

    // Bad input is refused with the field named.
    let e = s.note_add("x", add(json!({"text": "  "}))).unwrap_err();
    assert_eq!((e.code, e.field.as_deref()), (ErrorCode::InvalidArgument, Some("text")));
    let e = s.note_add("x", add(json!({"text": "t", "entity": "nope"}))).unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    let e = s
        .note_add("x", add(json!({"text": "t", "area": {"min": [1, 0, 0], "max": [0, 1, 1]}})))
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("area"));
    let e = s.note_add("x", add(json!({"text": "t", "tags": ["Bad Tag"]}))).unwrap_err();
    assert_eq!(e.field.as_deref(), Some("tags"));
    let e = s.note_update(99, "x", NoteUpdate::default()).unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    let e = s
        .note_update(
            3,
            "x",
            NoteUpdate {
                image: Some("notes/missing.png".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("image"));

    // A picture is saved next to the note and removed with it.
    let n = s.note_attach_png(3, "claude", b"not really a png").unwrap();
    assert_eq!(n.image.as_deref(), Some("notes/3.png"));
    assert!(d.path().join("g/notes/3.png").exists());

    // Delete: the id is not reused, even for the highest one.
    s.note_delete(4).unwrap();
    s.note_delete(3).unwrap();
    assert!(!d.path().join("g/notes/3.png").exists());
    assert_eq!(s.note_get(3).unwrap_err().code, ErrorCode::NotFound);
    let e = s.note_add("ricardo", add(json!({"text": "again"}))).unwrap();
    assert_eq!(e.id, 5);
}

#[test]
fn notes_survive_a_reopen_and_reach_joiners() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.note_add("ricardo", add(json!({"text": "first", "pos": [1, 0, 1]}))).unwrap();
    let cam = json!({"position": [0, 5, -10], "yaw_deg": 90, "pitch_deg": -20, "fov_deg": 70});
    s.note_add("ricardo", add(json!({"text": "second\nline", "camera": cam}))).unwrap();
    s.note_update(
        1,
        "claude",
        NoteUpdate {
            reply: Some("done".into()),
            ..Default::default()
        },
    )
    .unwrap();
    // Files are plain TOML, one per note.
    let text = std::fs::read_to_string(d.path().join("g/notes/1.toml")).unwrap();
    assert!(text.contains("first") && text.contains("[[replies]]"), "{text}");
    let (_, files) = s.snapshot_files().unwrap();
    assert!(files.iter().any(|(p, _)| p == "notes/2.toml"));
    drop(s);

    let mut s = session(d.path());
    s.project_open("g").unwrap();
    s.world_open("lvl").unwrap();
    let all = s.notes_list(&NoteFilter::default()).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].replies[0].text, "done");
    assert_eq!(all[1].text, "second\nline");
    assert_eq!(all[1].camera.unwrap().yaw_deg, 90.0);
    assert_eq!(s.note_add("x", add(json!({"text": "third"}))).unwrap().id, 3);

    // A joined editor refuses local notes: they go through the host.
    s.set_replica(Some("host".into()));
    assert_eq!(s.note_add("x", add(json!({"text": "no"}))).unwrap_err().code, ErrorCode::ReadOnly);
}
