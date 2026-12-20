//! The command layer end to end, on real project folders.

use proptest::prelude::*;
use serde_json::json;
use voxel_api::ops::{EditOp, ShapeSpec};
use voxel_api::{Cancel, ErrorCode, Session, SessionConfig, SessionHandle};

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

fn carve_sphere(c: [f64; 3], r: f64) -> EditOp {
    EditOp::Carve {
        shape: ShapeSpec::Sphere { center: c, radius: r },
    }
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

#[test]
fn build_undo_redo_reopen() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let info = s.project_create("castle", None, "a test game").unwrap();
    assert_eq!(info.name, "castle");
    assert!(info.writable);
    let w = s.world_create("main", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    assert_eq!(w.active_ops, 0);

    // A 2 m rock cube on the ground.
    let r = s
        .edit("alice", &[fill_box([0.0, 0.0, 0.0], [2.0, 2.0, 2.0], "rock")], Some("cube"))
        .unwrap();
    assert_eq!(r.ops_applied, 1);
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "rock");
    assert_eq!(mat(&s, [1.0, 3.0, 1.0]), "air");
    assert_eq!(mat(&s, [5.0, -1.0, 5.0]), "dirt");

    s.checkpoint("alice", "cube-done").unwrap();
    s.edit("alice", &[carve_sphere([1.0, 1.0, 1.0], 0.5)], Some("hole")).unwrap();
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "air");

    let u = s.undo("alice").unwrap();
    assert_eq!(u.label.as_deref(), Some("hole"));
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "rock");
    s.redo("alice").unwrap();
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "air");
    assert_eq!(s.redo("alice").unwrap_err().code, ErrorCode::FailedPrecondition);

    // Close and reopen: the journal rebuilds the same world.
    drop(s);
    let mut s = session(d.path());
    let info = s.project_open("castle").unwrap();
    assert_eq!(info.open_world.as_deref(), Some("main"));
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "air");
    assert_eq!(mat(&s, [1.8, 1.0, 1.0]), "rock");

    // Revert to the checkpoint turns the hole off, for anyone.
    let rv = s.revert_to("bob", Some("cube-done"), None).unwrap();
    assert_eq!(rv.entries_turned_off, 1);
    assert_eq!(mat(&s, [1.0, 1.0, 1.0]), "rock");
    let h = s.history(10, 0).unwrap();
    assert_eq!(h.total, 2);
    assert!(!h.items[0].active && h.items[1].active);
    assert!(s.project_validate().unwrap().ok);
}

#[test]
fn undo_is_per_author() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "empty", &json!({}), 0, "", true).unwrap();
    s.edit("alice", &[fill_box([0.0; 3], [1.0; 3], "rock")], None).unwrap();
    s.edit("bob", &[fill_box([5.0, 0.0, 0.0], [6.0, 1.0, 1.0], "sand")], None).unwrap();
    // Alice's undo removes her cube, not Bob's later one.
    s.undo("alice").unwrap();
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "air");
    assert_eq!(mat(&s, [5.5, 0.5, 0.5]), "sand");
    assert_eq!(s.undo("alice").unwrap_err().code, ErrorCode::FailedPrecondition);
}

#[test]
fn bad_batches_change_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({}), 0, "", true).unwrap();
    let ops = vec![
        fill_box([0.0; 3], [1.0; 3], "rock"),
        EditOp::Fill {
            shape: ShapeSpec::Sphere {
                center: [0.0; 3],
                radius: 1.0,
            },
            material: "lava".into(),
        },
    ];
    let e = s.edit("a", &ops, None).unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument);
    assert_eq!(e.field.as_deref(), Some("ops[1].material"));
    let info = s.world_info("a").unwrap();
    assert_eq!((info.journal_entries, info.active_ops), (0, 0));
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "air");
    let too_many: Vec<_> = (0..1001)
        .map(|i| fill_box([i as f64, 0.0, 0.0], [i as f64 + 1.0, 1.0, 1.0], "rock"))
        .collect();
    assert_eq!(s.edit("a", &too_many, None).unwrap_err().code, ErrorCode::LimitExceeded);
}

#[test]
fn paths_stay_in_the_projects_folder() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    for bad in ["../evil", "/tmp/x", "a/../../b", ""] {
        assert!(s.project_create(bad, Some("x"), "").is_err(), "{bad}");
    }
    let mut none = Session::new(SessionConfig::default());
    assert_eq!(
        none.project_create("relative", None, "").unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn second_session_is_read_only() {
    let d = tempfile::tempdir().unwrap();
    let mut a = session(d.path());
    a.project_create("g", None, "").unwrap();
    a.world_create("w", "flat", &json!({}), 0, "", true).unwrap();
    a.edit("a", &[fill_box([0.0; 3], [1.0; 3], "rock")], None).unwrap();
    let mut b = session(d.path());
    let info = b.project_open("g").unwrap();
    assert!(!info.writable);
    assert!(info.notes.iter().any(|n| n.contains("read-only")));
    assert_eq!(mat(&b, [0.5, 0.5, 0.5]), "rock");
    assert_eq!(
        b.edit("b", &[carve_sphere([0.0; 3], 1.0)], None).unwrap_err().code,
        ErrorCode::ReadOnly
    );
}

#[test]
fn queries() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 2.0, "top": "sand"}), 0, "", true)
        .unwrap();
    let c = Cancel::new(None);
    let hit = s.raycast([0.0, 10.0, 0.0], [0.0, -1.0, 0.0], 100.0, &c).unwrap().unwrap();
    assert!((hit.point[1] - 2.0).abs() < 0.07, "{:?}", hit.point);
    assert_eq!(hit.normal, [0.0, 1.0, 0.0]);
    assert_eq!(hit.material_name, "sand");
    assert!(s.raycast([0.0, 10.0, 0.0], [0.0, 1.0, 0.0], 100.0, &c).unwrap().is_none());
    s.edit("a", &[fill_box([-1.0, 2.0, -1.0], [1.0, 6.0, 1.0], "rock")], None).unwrap();
    let g = s.ground_height(&[[0.0, 0.0], [10.0, 10.0]], &c).unwrap();
    assert!((g[0].height.unwrap() - 6.0).abs() < 0.07, "{:?}", g[0]);
    assert!((g[1].height.unwrap() - 2.0).abs() < 0.07, "{:?}", g[1]);
    let st = s.region_stats([-1.0, 2.5, -1.0], [1.0, 5.5, 1.0], &c).unwrap();
    assert_eq!(st.level, 0);
    assert!(st.solid_fraction > 0.99, "{st:?}");
    assert_eq!(st.materials[0].name, "rock");
    // A huge region coarsens instead of failing.
    let big = s.region_stats([-200.0, -10.0, -200.0], [200.0, 10.0, 200.0], &c).unwrap();
    assert!(big.level > 0);
    assert!((big.solid_fraction - 0.6).abs() < 0.05, "{}", big.solid_fraction);
    // Cancellation is honoured.
    let stop = Cancel::new(None);
    stop.cancel();
    assert_eq!(
        s.region_stats([-200.0, -10.0, -200.0], [200.0, 10.0, 200.0], &stop)
            .unwrap_err()
            .code,
        ErrorCode::Cancelled
    );
}

#[test]
fn handle_survives_a_panic() {
    let d = tempfile::tempdir().unwrap();
    let t = SessionHandle::spawn(session(d.path()));
    let h = t.handle.clone();
    h.call(|s| s.project_create("g", None, "").map(|_| ())).unwrap();
    h.call(|s| s.world_create("w", "flat", &json!({}), 0, "", true).map(|_| ()))
        .unwrap();
    h.call(|s| s.edit("a", &[fill_box([0.0; 3], [1.0; 3], "rock")], None).map(|_| ()))
        .unwrap();
    let e = h.call(|_s| -> voxel_api::ApiResult<()> { panic!("boom") }).unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert!(e.message.contains("boom"));
    // Still works, world reloaded intact.
    let m = h.call(|s| Ok(mat(s, [0.5, 0.5, 0.5]))).unwrap();
    assert_eq!(m, "rock");
    drop(h);
    drop(t.handle);
    t.join.join().unwrap();
}

#[derive(Clone, Debug)]
enum Step {
    Edit(u8, i8, i8, u8, bool),
    Undo(u8),
    Redo(u8),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0u8..2, -4i8..4, -4i8..4, 1u8..4, any::<bool>()).prop_map(|(a, x, z, r, c)| Step::Edit(a, x, z, r, c)),
        2 => (0u8..2).prop_map(Step::Undo),
        1 => (0u8..2).prop_map(Step::Redo),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    /// Any mix of edits, undos and redos by two authors: reopening the
    /// project from disk gives exactly the live world.
    #[test]
    fn replay_matches_live(steps in prop::collection::vec(step(), 1..30)) {
        let d = tempfile::tempdir().unwrap();
        let mut s = session(d.path());
        s.project_create("g", None, "").unwrap();
        s.world_create("w", "flat", &json!({}), 0, "", true).unwrap();
        let authors = ["alice", "bob"];
        for st in &steps {
            match *st {
                Step::Edit(a, x, z, r, carve) => {
                    let c = [x as f64 * 0.7, 0.0, z as f64 * 0.7];
                    let op = if carve { carve_sphere(c, r as f64 * 0.4) } else {
                        EditOp::Fill { shape: ShapeSpec::Sphere { center: c, radius: r as f64 * 0.4 }, material: if a == 0 { "rock".into() } else { "sand".into() } }
                    };
                    s.edit(authors[a as usize], &[op], None).unwrap();
                }
                Step::Undo(a) => { let _ = s.undo(authors[a as usize]); }
                Step::Redo(a) => { let _ = s.redo(authors[a as usize]); }
            }
        }
        let probes: Vec<[f64; 3]> = (0..200).map(|i| {
            let f = i as f64;
            [((f * 0.37).sin()) * 3.0, ((f * 0.91).cos()) * 1.5, ((f * 0.53).sin()) * 3.0]
        }).collect();
        let live = s.voxel_get(&probes).unwrap();
        let live_info = s.world_info("").unwrap();
        drop(s);
        let mut s = session(d.path());
        s.project_open("g").unwrap();
        let again = s.voxel_get(&probes).unwrap();
        prop_assert_eq!(live_info.active_ops, s.world_info("").unwrap().active_ops);
        for (a, b) in live.iter().zip(&again) {
            prop_assert_eq!(a.material, b.material);
        }
    }
}

/// A project's recordings replace the built-in sounds, per surface and in
/// several takes.
#[test]
fn recordings_replace_built_in_sounds() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = session(tmp.path());
    s.project_create("game", None, "").unwrap();
    assert!(s.sound_takes("step", "grass").is_empty(), "synthesized until then");
    for (name, v) in [("step", 0.1), ("step_grass", 0.2), ("step_grass_1", 0.3), ("step_grass_3", 0.4)] {
        s.sound_save_samples(name, &[v; 100], false).unwrap();
    }
    let first = |surface: &str| -> Vec<f32> {
        s.sound_takes("step", surface)
            .iter()
            .map(|t| (t[0] * 10.0).round() / 10.0)
            .collect()
    };
    assert_eq!(first("grass"), [0.2, 0.3], "takes are numbered without gaps");
    assert_eq!(first("stone"), [0.1]);
}
