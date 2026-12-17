//! Sculpt strokes: baked on apply, one undo step, exact on replay.

use serde_json::json;
use voxel_api::ops::EditOp;
use voxel_api::{ErrorCode, Session, SessionConfig};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn ops(v: serde_json::Value) -> Vec<EditOp> {
    serde_json::from_value(v).unwrap()
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

#[test]
fn raise_undo_redo_and_replay() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    assert_eq!(mat(&s, [0.0, 1.0, 0.0]), "air");
    let r = s
        .edit(
            "t",
            &ops(json!([{"op": "sculpt", "brush": "raise", "path": [[0, 0, 0], [3, 0, 0]], "radius": 2, "strength": 0.8}])),
            Some("hill"),
        )
        .unwrap();
    assert!(r.changed_max[1] > 1.0);
    // A ridge about 1.6 m high along the path, grass on top, dirt inside.
    assert_eq!(mat(&s, [1.5, 1.0, 0.0]), "dirt");
    assert_eq!(mat(&s, [1.5, 1.55, 0.0]), "grass");
    assert_eq!(mat(&s, [1.5, 1.0, 5.0]), "air");
    s.undo("t").unwrap();
    assert_eq!(mat(&s, [1.5, 1.0, 0.0]), "air");
    s.redo("t").unwrap();
    assert_eq!(mat(&s, [1.5, 1.0, 0.0]), "dirt");

    // A second stroke on top of the first sees the ridge: smooth it.
    s.edit(
        "t",
        &ops(json!([{"op": "sculpt", "brush": "smooth", "path": [[1.5, 1.5, 0]], "radius": 3, "strength": 1}])),
        None,
    )
    .unwrap();
    let after: Vec<String> = (0..20).map(|i| mat(&s, [i as f64 * 0.2 - 2.0, 1.2, 0.3])).collect();

    // Reopen: the journal replays the baked strokes exactly.
    drop(s);
    let mut s = session(d.path());
    s.project_open("g").unwrap();
    s.world_open("w").unwrap();
    let again: Vec<String> = (0..20).map(|i| mat(&s, [i as f64 * 0.2 - 2.0, 1.2, 0.3])).collect();
    assert_eq!(after, again);

    // A stroke in the sky finds no ground.
    let e = s
        .edit(
            "t",
            &ops(json!([{"op": "sculpt", "brush": "lower", "path": [[0, 500, 0]], "radius": 1}])),
            None,
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::FailedPrecondition);
}

#[test]
fn long_strokes_split_without_seams() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    // 60 m long: far over one part's voxel budget.
    let path: Vec<[f64; 3]> = (0..=30).map(|i| [i as f64 * 2.0, 0.0, 0.0]).collect();
    s.edit(
        "t",
        &ops(json!([{"op": "sculpt", "brush": "raise", "path": path, "radius": 3, "strength": 0.5}])),
        Some("long ridge"),
    )
    .unwrap();
    // Even height along the ridge: same top everywhere along the middle.
    let top = |x: f64| {
        let mut y = 3.0;
        while y > -1.0 && mat(&s, [x, y, 0.0]) == "air" {
            y -= 0.0625;
        }
        y
    };
    let tops: Vec<f64> = (3..57).step_by(2).map(|x| top(x as f64 + 0.3)).collect();
    let (lo, hi) = tops.iter().fold((f64::MAX, f64::MIN), |(a, b), &t| (a.min(t), b.max(t)));
    assert!(hi - lo <= 0.0625 + 1e-9, "ridge top varies {lo}..{hi}: {tops:?}");
    assert!(lo > 1.3, "raised about 1.5 m: {lo}");
    // One undo removes all of it.
    s.undo("t").unwrap();
    assert_eq!(mat(&s, [30.0, 0.5, 0.0]), "air");
}

/// Ops before a brush in the same batch are part of the world the brush
/// reads: fill a block and smooth it in one batch.
#[test]
fn brush_sees_earlier_ops_in_its_batch() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let fill = json!({"op": "fill", "shape": {"kind": "box", "min": [-1, 0, -1], "max": [1, 1.5, 1]}, "material": "dirt"});
    let smooth = json!({"op": "sculpt", "brush": "smooth", "path": [[0, 1.5, 0]], "radius": 3, "strength": 1});
    s.edit("t", &ops(json!([fill, smooth])), None).unwrap();
    // The block's sharp top corner was smoothed away, its middle kept.
    assert_eq!(mat(&s, [0.95, 1.45, 0.95]), "air");
    assert_ne!(mat(&s, [0.0, 0.5, 0.0]), "air");
    // One undo step for the batch, and replay gives the same world.
    let probe = |s: &Session| -> Vec<String> { (0..16).map(|i| mat(s, [i as f64 * 0.15 - 1.2, 1.0, 0.4])).collect() };
    let before = probe(&s);
    drop(s);
    let mut s = session(d.path());
    s.project_open("g").unwrap();
    s.world_open("w").unwrap();
    assert_eq!(probe(&s), before);
    s.undo("t").unwrap();
    assert_eq!(mat(&s, [0.0, 0.5, 0.0]), "air");
}

/// A stroke only stores the voxels it changed: undoing another author's
/// older edit under the stroke still removes that edit's voxels.
#[test]
fn undo_under_a_later_stroke() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let stroke = ops(json!([{"op": "sculpt", "brush": "raise", "path": [[0, 0, 0]], "radius": 2, "strength": 0.6}]));
    // Where the stroke's stamp box ends: its corner is outside the brush.
    let r = s.edit("b", &stroke, None).unwrap();
    let (lo, hi) = (r.changed_min, r.changed_max);
    s.undo("b").unwrap();
    assert!(lo[1] <= 0.0);
    // Author a puts one voxel in that corner, then b strokes again.
    let v = 0.0625;
    let corner = json!({"op": "fill", "shape": {"kind": "box", "min": [hi[0] - v, 0, hi[2] - v], "max": [hi[0], v, hi[2]]}, "material": "brick_red"});
    s.edit("a", &ops(json!([corner])), None).unwrap();
    let r2 = s.edit("b", &stroke, None).unwrap();
    assert_eq!((r2.changed_min, r2.changed_max), (lo, hi), "same stamp box");
    let probe = [hi[0] - v / 2.0, v / 2.0, hi[2] - v / 2.0];
    assert_eq!(mat(&s, probe), "brick_red");
    // Undoing a's older edit removes its voxel even under b's stroke.
    s.undo("a").unwrap();
    assert_eq!(mat(&s, probe), "air");
}
