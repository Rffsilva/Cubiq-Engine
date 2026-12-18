//! Experimenting safely: world copy, rename, delete to the trash and
//! restore; undoable reverts; diffs; whole-project snapshots.

use serde_json::json;
use voxel_api::ops::{EditOp, ShapeSpec};
use voxel_api::session::entities::EntityPlace;
use voxel_api::session::worlds::StatePoint;
use voxel_api::{Cancel, ErrorCode, Event, Session, SessionConfig};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn fill_box(min: [f64; 3], max: [f64; 3], m: &str) -> EditOp {
    EditOp::Fill {
        shape: ShapeSpec::Box { min, max },
        material: m.into(),
    }
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

fn place(v: serde_json::Value) -> EntityPlace {
    serde_json::from_value(v).unwrap()
}

fn new_project(root: &std::path::Path) -> Session {
    let mut s = session(root);
    s.project_create("g", None, "").unwrap();
    s.world_create("main", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s
}

#[test]
fn copy_up_to_a_checkpoint_has_the_old_voxels() {
    let d = tempfile::tempdir().unwrap();
    let mut s = new_project(d.path());
    s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [2.0, 2.0, 2.0], "rock")], Some("cube"))
        .unwrap();
    s.entity_place(&place(json!({"kind": "spawn", "pos": [5, 0, 5]}))).unwrap();
    let cp = s.checkpoint_with_note("ai", "cube", Some("just the cube")).unwrap();
    assert_eq!(cp.note.as_deref(), Some("just the cube"));
    s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [2.0, 2.0, 2.0], "brick_red")], Some("paint"))
        .unwrap();
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "brick_red");

    // Whole copy, then a branch from the checkpoint.
    let full = s.world_copy("main", "main-copy", None, None, false).unwrap();
    assert_eq!(full.entries_left_out, 0);
    let r = s.world_copy("main", "main-old", Some("cube"), None, true).unwrap();
    assert!(r.opened);
    assert_eq!(r.upto_seq, cp.seq);
    assert_eq!(r.entries_left_out, 1);
    assert_eq!(s.world_name().unwrap(), "main-old");
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "rock");
    assert_eq!(s.entity_list().unwrap().len(), 1, "entities come along");
    // The checkpoint travelled with the journal.
    assert_eq!(s.checkpoint_list().unwrap().checkpoints[0].note.as_deref(), Some("just the cube"));
    s.world_open("main-copy").unwrap();
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "brick_red");
    s.world_open("main").unwrap();
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "brick_red", "the source is untouched");

    // Names are checked.
    assert_eq!(
        s.world_copy("main", "main-old", None, None, false).unwrap_err().code,
        ErrorCode::AlreadyExists
    );
    assert_eq!(s.world_copy("nope", "x", None, None, false).unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(
        s.world_copy("main", "y", Some("no-such"), None, false).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        s.world_copy("main", "z", None, Some(999), false).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    assert!(s.project_validate().unwrap().ok);
}

#[test]
fn rename_delete_restore() {
    let d = tempfile::tempdir().unwrap();
    let mut s = new_project(d.path());
    let (tx, rx) = crossbeam_channel::unbounded();
    s.subscribe(tx);
    s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], "rock")], None).unwrap();
    s.world_create("other", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    s.world_open("main").unwrap();
    rx.try_iter().count();

    // Rename the open, default world: it stays open and default.
    let r = s.world_rename("main", "castle").unwrap();
    assert!(r.was_open);
    assert_eq!(r.default_world.as_deref(), Some("castle"));
    assert_eq!(s.world_name().unwrap(), "castle");
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "rock");
    assert!(
        rx.try_iter()
            .any(|e| matches!(e, Event::WorldOpened { ref world } if world == "castle"))
    );
    assert_eq!(s.world_rename("castle", "other").unwrap_err().code, ErrorCode::AlreadyExists);

    // Delete the open world: it goes to the trash and another one opens.
    let del = s.world_delete("ai", "castle").unwrap();
    assert_eq!(del.trash_id, "castle-1");
    assert_eq!(del.opened_instead.as_deref(), Some("other"));
    assert_eq!(s.world_name().unwrap(), "other");
    assert!(s.world_list().unwrap().iter().all(|w| w.name != "castle"));
    let trash = s.world_trash_list().unwrap();
    assert_eq!(trash.len(), 1);
    assert!(trash[0].deleted_world && trash[0].was_default);
    assert!(d.path().join("g/.voxel/trash/castle-1/world/journal.jsonl").is_file());

    // A new world takes the name; the old one comes back under another.
    s.world_create("castle", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    assert_eq!(s.world_restore("castle-1", None, false).unwrap_err().code, ErrorCode::AlreadyExists);
    let back = s.world_restore("castle", Some("castle-old"), true).unwrap();
    assert_eq!(back.name, "castle-old");
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "rock");
    assert!(s.world_trash_list().unwrap().is_empty());

    // Deleting the last world leaves nothing open, and restore still works.
    for w in ["castle", "castle-old", "other"] {
        s.world_delete("ai", w).unwrap();
    }
    assert!(s.world_name().is_err());
    assert_eq!(s.world_trash_list().unwrap().len(), 3);
    s.world_restore("other", None, true).unwrap();
    assert_eq!(s.world_name().unwrap(), "other");
    assert!(s.project_validate().unwrap().ok);
}

#[test]
fn revert_then_undo_the_revert() {
    let d = tempfile::tempdir().unwrap();
    let mut s = new_project(d.path());
    s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], "rock")], Some("a"))
        .unwrap();
    s.checkpoint_with_note("ai", "base", None).unwrap();
    s.edit("ai", &[fill_box([2.0, 0.0, 0.0], [3.0, 1.0, 1.0], "rock")], Some("b"))
        .unwrap();
    s.edit("bob", &[fill_box([4.0, 0.0, 0.0], [5.0, 1.0, 1.0], "rock")], Some("c"))
        .unwrap();

    let diff = s
        .world_diff(&StatePoint::Name("base".into()), &StatePoint::now(), true, &Cancel::new(None))
        .unwrap();
    assert_eq!(diff.added.batches, 2);
    assert_eq!(diff.removed.batches, 0);
    assert_eq!(diff.added.materials, vec!["rock".to_string()]);
    let v = diff.voxels.as_ref().unwrap();
    assert_eq!(v.level, 0);
    assert_eq!(v.solid_delta, 2 * 16 * 16 * 16, "two 1 m cubes of 16^3 voxels");
    assert!(diff.changed_box.is_some());

    let rv = s.revert_to("ai", Some("base"), None).unwrap();
    assert_eq!(rv.entries_turned_off, 2);
    assert_eq!(mat(&s, [2.5, 0.5, 0.5]), "air");
    assert_eq!(mat(&s, [4.5, 0.5, 0.5]), "air");
    assert_eq!(s.checkpoint_list().unwrap().checkpoints[0].edits_after, 0);
    let same = s
        .world_diff(&StatePoint::Name("base".into()), &StatePoint::now(), false, &Cancel::new(None))
        .unwrap();
    assert_eq!(same.batches_total, 0, "{}", same.summary);

    // The revert is undoable by its author, and redoable.
    let u = s.undo("ai").unwrap();
    assert_eq!(u.target, rv.seq);
    assert_eq!(mat(&s, [2.5, 0.5, 0.5]), "rock");
    assert_eq!(mat(&s, [4.5, 0.5, 0.5]), "rock", "bob's edit comes back too");
    s.redo("ai").unwrap();
    assert_eq!(mat(&s, [4.5, 0.5, 0.5]), "air");
    s.undo("ai").unwrap();
    assert_eq!(mat(&s, [4.5, 0.5, 0.5]), "rock");
    // Bob cannot undo ai's revert; his own undo takes his edit.
    assert_eq!(s.undo("bob").unwrap().target, rv.seq - 1);

    // A diff back to a seq before the revert.
    let back = s
        .world_diff(&StatePoint::Seq(rv.seq), &StatePoint::now(), false, &Cancel::new(None))
        .unwrap();
    assert_eq!(back.added.batches, 1);
    assert_eq!(back.removed.batches, 0);

    // The journal replays to the same state.
    drop(s);
    let mut s = session(d.path());
    s.project_open("g").unwrap();
    assert_eq!(mat(&s, [2.5, 0.5, 0.5]), "rock");
    assert_eq!(mat(&s, [4.5, 0.5, 0.5]), "air");
    assert_eq!(s.checkpoint_list().unwrap().checkpoints.len(), 1);
}

#[test]
fn an_older_revert_cannot_undo_a_newer_one() {
    let d = tempfile::tempdir().unwrap();
    let mut s = new_project(d.path());
    let a = s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], "rock")], None).unwrap();
    let b = s.edit("ai", &[fill_box([2.0, 0.0, 0.0], [3.0, 1.0, 1.0], "rock")], None).unwrap();
    s.edit("ai", &[fill_box([4.0, 0.0, 0.0], [5.0, 1.0, 1.0], "rock")], None).unwrap();
    // bob reverts the last edit, then ai reverts further back.
    s.revert_to("bob", None, Some(b.seq)).unwrap();
    s.revert_to("ai", None, Some(a.seq)).unwrap();
    assert_eq!(mat(&s, [2.5, 0.5, 0.5]), "air");
    // bob undoes his revert: ai's later revert still holds everything after a.
    s.undo("bob").unwrap();
    assert_eq!(mat(&s, [4.5, 0.5, 0.5]), "air");
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "rock");
}

#[test]
fn snapshot_and_restore_the_project() {
    let d = tempfile::tempdir().unwrap();
    let mut s = new_project(d.path());
    s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], "rock")], None).unwrap();
    s.script_write("door", "return { enter = function(self, who) end }").unwrap();
    s.entity_place(&place(json!({"kind": "spawn", "pos": [5, 0, 5]}))).unwrap();
    let snap = s.project_snapshot("good", Some("all fine")).unwrap();
    assert_eq!(snap.worlds, vec!["main".to_string()]);
    assert!(snap.files >= 3);
    assert_eq!(s.project_snapshot("good", None).unwrap_err().code, ErrorCode::AlreadyExists);

    // Break things: new voxels, a changed script, more entities, a new world.
    s.edit("ai", &[fill_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0], "brick_red")], None)
        .unwrap();
    s.script_write("door", "return {}").unwrap();
    s.script_write("extra", "return {}").unwrap();
    s.entity_place(&place(json!({"kind": "spawn", "pos": [8, 0, 8]}))).unwrap();
    s.world_create("junk", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    s.world_open("main").unwrap();

    let (tx, rx) = crossbeam_channel::unbounded();
    s.subscribe(tx);
    let r = s.project_restore("good").unwrap();
    assert_eq!(r.backup, "before-restore-1");
    assert_eq!(r.worlds, vec!["main".to_string()]);
    assert_eq!(r.open_world.as_deref(), Some("main"));
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "rock");
    assert!(s.script_read("door").unwrap().contains("enter"));
    assert!(s.script_read("extra").is_err());
    assert_eq!(s.entity_list().unwrap().len(), 1);
    let ev: Vec<Event> = rx.try_iter().collect();
    assert!(ev.iter().any(|e| matches!(e, Event::ProjectOpened { .. })), "{ev:?}");
    assert!(ev.iter().any(|e| matches!(e, Event::WorldOpened { .. })), "{ev:?}");

    // Snapshots survive their own restore, and the restore can be undone.
    let list = s.project_snapshot_list().unwrap();
    let names: Vec<_> = list.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["good", "before-restore-1"]);
    assert!(list[1].auto);
    let r2 = s.project_restore("before-restore-1").unwrap();
    assert_eq!(r2.backup, "before-restore-2");
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "brick_red");
    assert_eq!(s.script_read("extra").unwrap(), "return {}");
    assert!(s.world_list().unwrap().iter().any(|w| w.name == "junk"));
    assert_eq!(s.project_restore("nope").unwrap_err().code, ErrorCode::NotFound);
    assert!(s.project_validate().unwrap().ok);

    // The lock is still held: a second session opens read-only.
    let mut other = session(d.path());
    assert!(!other.project_open("g").unwrap().writable);
}
