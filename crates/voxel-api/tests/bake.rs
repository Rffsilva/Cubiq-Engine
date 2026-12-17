//! Texture painting and scattering: baked into stamps, exact on replay.

use serde_json::json;
use voxel_api::{Cancel, EditOp, Session, SessionConfig};

fn op(v: serde_json::Value) -> EditOp {
    serde_json::from_value(v).unwrap()
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

#[test]
fn texture_patterns_and_scatter() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    // A rock wall on the grass.
    s.edit(
        "me",
        &[op(
            json!({"op": "fill", "shape": {"kind": "box", "min": [10, 0, 0], "max": [12, 4, 4]}, "material": "concrete"}),
        )],
        None,
    )
    .unwrap();
    // Slope: the wall's sides (steep) become rock, the top and the ground stay grass/flat material.
    s.edit(
        "me",
        &[op(
            json!({"op": "texture", "shape": {"kind": "box", "min": [8, -1, -1], "max": [14, 5, 5]},
            "materials": [{"material": "grass"}, {"material": "rock"}], "pattern": "slope", "depth": 0.2}),
        )],
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [10.03, 2.0, 2.0]), "rock", "steep side");
    assert_eq!(mat(&s, [11.0, 3.97, 2.0]), "grass", "flat top");
    assert_eq!(mat(&s, [11.0, 2.0, 2.0]), "concrete", "inside is deeper than depth");

    // Patches mix both materials.
    s.edit(
        "me",
        &[op(
            json!({"op": "texture", "shape": {"kind": "box", "min": [-20, -0.5, -20], "max": [0, 0, 0]},
            "materials": [{"material": "sand"}, {"material": "dirt"}], "pattern": "patches", "scale": 2}),
        )],
        None,
    )
    .unwrap();
    let names: Vec<String> = (0..40).map(|i| mat(&s, [-19.5 + i as f64 * 0.45, -0.1, -10.0])).collect();
    assert!(
        names.contains(&"sand".to_string()) && names.contains(&"dirt".to_string()),
        "{names:?}"
    );

    // Scatter a small prefab on the grass only.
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
    let before = s.journal_seq().unwrap();
    let r = s
        .edit(
            "me",
            &[op(
                json!({"op": "scatter", "prefabs": [{"prefab": "post"}], "min": [40, 40], "max": [60, 60],
                "density": 4, "spacing": 2, "on": ["grass"]}),
            )],
            None,
        )
        .unwrap();
    assert!(s.journal_seq().unwrap() > before);
    let posts = (0..20 * 20)
        .filter(|i| {
            let (x, z) = (40.0 + (i % 20) as f64 + 0.1, 40.0 + (i / 20) as f64 + 0.1);
            // Count voxels of bark at 0.5 m height near each 1 m cell corner.
            mat(&s, [x, 0.5, z]) == "bark"
        })
        .count();
    let _ = r;
    assert!(posts > 0, "some posts were placed");
}
