//! Procedural graphs: saved, run over an area as one baked edit (raise,
//! paint and scatter by rules), undone in one step.

use serde_json::json;
use voxel_api::graph::Graph;
use voxel_api::{Cancel, EditOp, Session, SessionConfig};

fn op(v: serde_json::Value) -> EditOp {
    serde_json::from_value(v).unwrap()
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

#[test]
fn a_sunken_sandy_road_through_posts() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.edit(
        "me",
        &[op(
            json!({"op": "fill", "shape": {"kind": "box", "min": [30, 0, 30], "max": [30.25, 1, 30.25]}, "material": "bark"}),
        )],
        None,
    )
    .unwrap();
    s.prefab_from_region("post", [29.9, 0.0, 29.9], [30.4, 1.1, 30.4], "", true, false, &Cancel::default())
        .unwrap();

    let g: Graph = serde_json::from_value(json!({
        "description": "a road 3 m wide, sunk 0.5 m, sand on it, posts away from it",
        "nodes": {
            "road": {"type": "distance", "points": [[0, 8], [16, 8]]},
            "far": {"type": "threshold", "in": "road", "at": 1.5},
            "near": {"type": "invert", "in": "far"},
            "dig": {"type": "mul", "a": "near", "b": -0.5},
            "edge": {"type": "threshold", "in": "road", "at": 4}
        },
        "outputs": [
            {"type": "raise", "amount": "dig"},
            {"type": "paint", "mask": "near", "materials": [{"material": "sand"}], "depth": 0.3},
            {"type": "scatter", "mask": "edge", "prefabs": [{"prefab": "post"}], "density": 20, "spacing": 1}
        ]
    }))
    .unwrap();
    let info = s.graph_save("road", &g).unwrap();
    assert_eq!(info.outputs, vec!["raise", "paint", "scatter"]);
    assert_eq!(s.graph_list().unwrap().len(), 1);
    assert_eq!(s.graph_get("road").unwrap(), g);

    let r = s
        .edit(
            "me",
            &[op(json!({"op": "graph", "graph": "road", "min": [0, 0], "max": [16, 16]}))],
            None,
        )
        .unwrap();
    // The road is sunk and sandy; the grass beside it is untouched.
    assert_eq!(mat(&s, [8.0, -0.2, 8.0]), "air");
    assert_eq!(mat(&s, [8.0, -0.6, 8.0]), "sand");
    assert_eq!(mat(&s, [8.0, -0.1, 2.0]), "grass");
    // Posts stand only well away from the road.
    let mut posts = 0;
    for i in 0..16 * 16 {
        let (x, z) = ((i % 16) as f64 + 0.1, (i / 16) as f64 + 0.1);
        if mat(&s, [x, 0.5, z]) == "bark" {
            posts += 1;
            assert!((z - 8.0).abs() > 2.5, "post on the road at {x} {z}");
        }
    }
    assert!(posts > 0, "posts were placed");
    // One undo removes it all.
    s.undo("me").unwrap();
    assert_eq!(mat(&s, [8.0, -0.2, 8.0]), "grass");
    let _ = r;

    // Mistakes name the field.
    let e = s
        .edit(
            "me",
            &[op(json!({"op": "graph", "graph": "nope", "min": [0, 0], "max": [16, 16]}))],
            None,
        )
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("ops[0].graph"), "{e:?}");
    let bad: Graph = serde_json::from_value(json!({
        "nodes": {"a": {"type": "noise"}},
        "outputs": [{"type": "scatter", "mask": "a", "prefabs": [{"prefab": "ghost"}], "density": 1}]
    }))
    .unwrap();
    let e = s.graph_save("bad", &bad).unwrap_err();
    assert_eq!(e.field.as_deref(), Some("outputs[0].prefabs[0].prefab"), "{e:?}");

    // A node sampled over the area, for pictures.
    let run = serde_json::from_value(json!({"graph": "road", "min": [0, 0], "max": [16, 16]})).unwrap();
    let (v, nx, nz, lo, hi) = s.graph_sample(&run, Some("road"), 16).unwrap();
    assert_eq!(v.len(), nx * nz);
    assert!(lo < 1.0 && hi > 7.0, "{lo} {hi}");
}

/// A large area in one call: hills over 200 m, and a cliff that makes a
/// block of the ground too tall for one model.
#[test]
fn a_large_area_in_one_go() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(tmp.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("main", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let r = s.edit(
        "me",
        &[op(json!({"op": "graph", "min": [-100, 0], "max": [100, 6], "graph": {
            "nodes": {"x": {"type": "x"}, "hill": {"type": "remap", "in": "x", "from": [-100, 100], "to": [0, 30]}},
            "outputs": [{"type": "raise", "amount": "hill"}, {"type": "paint", "mask": 1, "materials": [{"material": "sand"}], "depth": 0.3}]
        }}))],
        None,
    );
    r.unwrap();
    for (x, h) in [(-80.0, 3.0), (0.0, 15.0), (29.0, 19.35), (90.0, 28.5)] {
        assert_eq!(mat(&s, [x, h - 0.2, 3.0]), "sand", "at {x}");
        assert_eq!(mat(&s, [x, h + 0.2, 3.0]), "air", "at {x}");
    }
    // A tall wall across the area, then raised again.
    s.edit(
        "me",
        &[op(
            json!({"op": "fill", "shape": {"kind": "box", "min": [40, 0, 0], "max": [60, 200, 6]}, "material": "rock"}),
        )],
        None,
    )
    .unwrap();
    s.edit(
        "me",
        &[op(
            json!({"op": "graph", "min": [38, 0], "max": [46, 6], "graph": {"nodes": {}, "outputs": [{"type": "raise", "amount": 1}]}}),
        )],
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [45.0, 200.5, 5.0]), "rock");
}
