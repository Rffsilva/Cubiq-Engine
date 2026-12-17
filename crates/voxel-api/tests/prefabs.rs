//! Prefabs: copy, stamp, rotate, undo, replay, import.

use serde_json::json;
use voxel_api::ops::EditOp;
use voxel_api::{Cancel, ErrorCode, Session, SessionConfig};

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

/// An L-shaped thing: a 2 m rock bar along +x with a 1 m brick post at its +x end.
fn build_l(s: &mut Session) {
    s.edit(
        "t",
        &ops(json!([
            {"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [2, 0.5, 0.5]}, "material": "rock"},
            {"op": "fill", "shape": {"kind": "box", "min": [1.5, 0.5, 0], "max": [2, 1.5, 0.5]}, "material": "brick_red"},
        ])),
        Some("L"),
    )
    .unwrap();
}

#[test]
fn copy_stamp_rotate_undo_replay() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("src", "empty", &json!({}), 1, "", false).unwrap();
    build_l(&mut s);
    let c = Cancel::new(None);
    let p = s
        .prefab_from_region("ell", [-1.0, -1.0, -1.0], [3.0, 3.0, 3.0], "an L", true, false, &c)
        .unwrap();
    // Trimmed to the solid voxels: 2 m x 1.5 m x 0.5 m = 32 x 24 x 8.
    assert_eq!(p.size, [32, 24, 8]);
    assert_eq!(p.materials[0].name, "rock");
    assert_eq!(
        s.prefab_from_region("ell", [0.0; 3], [1.0; 3], "", true, false, &c)
            .unwrap_err()
            .code,
        ErrorCode::AlreadyExists
    );

    s.world_create("dst", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    s.world_open("dst").unwrap();
    // Unturned at (10, 0, 10): bar along +x, post at the +x end.
    s.edit("t", &ops(json!([{"op": "stamp", "prefab": "ell", "at": [10, 0, 10]}])), Some("one"))
        .unwrap();
    assert_eq!(mat(&s, [9.2, 0.2, 10.0]), "rock");
    assert_eq!(mat(&s, [10.8, 1.0, 10.0]), "brick_red");
    assert_eq!(mat(&s, [9.2, 1.0, 10.0]), "air");
    // Turned 90: the bar runs along +z, the post at the +z end.
    s.edit(
        "t",
        &ops(json!([{"op": "stamp", "prefab": "ell", "at": [20, 0, 20], "rotation": 90}])),
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [20.0, 0.2, 19.2]), "rock");
    assert_eq!(mat(&s, [20.0, 1.0, 20.8]), "brick_red");
    assert_eq!(mat(&s, [20.0, 1.0, 19.2]), "air");
    // Mirrored: the post moves to the -x end.
    s.edit(
        "t",
        &ops(json!([{"op": "stamp", "prefab": "ell", "at": [30, 0, 30], "mirror": true}])),
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [29.2, 1.0, 30.0]), "brick_red");
    s.undo("t").unwrap();
    assert_eq!(mat(&s, [29.2, 1.0, 30.0]), "air");

    // Replacing and deleting the prefab does not change placed copies,
    // and a reopened world replays from the stored model.
    build_l(&mut s); // into dst, at the origin
    s.prefab_from_region("ell", [-5.0, -5.0, -5.0], [-4.0, -4.0, -4.0], "", false, true, &c)
        .unwrap();
    s.prefab_delete("ell").unwrap();
    s.world_open("src").unwrap();
    s.world_open("dst").unwrap();
    assert_eq!(mat(&s, [10.8, 1.0, 10.0]), "brick_red");
    assert_eq!(mat(&s, [20.0, 1.0, 20.8]), "brick_red");
    let e = s
        .edit("t", &ops(json!([{"op": "stamp", "prefab": "ell", "at": [0, 0, 0]}])), None)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert_eq!(e.field.as_deref(), Some("ops[0].prefab"));
    let e = s
        .edit(
            "t",
            &ops(json!([{"op": "stamp", "prefab": "ell", "at": [0, 0, 0], "rotation": 45}])),
            None,
        )
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("ops[0].rotation"));
    assert!(s.project_validate().unwrap().issues.is_empty());

    // A missing model blob is reported, not hidden.
    let models = d.path().join("g/assets/models");
    for f in std::fs::read_dir(&models).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let mut s2 = session(d.path());
    let r = s2.project_open("g");
    assert!(r.is_ok());
    assert_eq!(s2.world_open("dst").unwrap_err().code, ErrorCode::Corrupt);
    assert!(!s2.project_validate().unwrap().issues.is_empty());
}

fn vox_bytes() -> Vec<u8> {
    let chunk = |id: &[u8; 4], body: Vec<u8>| {
        let mut c = id.to_vec();
        c.extend((body.len() as u32).to_le_bytes());
        c.extend(0u32.to_le_bytes());
        c.extend(body);
        c
    };
    let mut kids = Vec::new();
    kids.extend(chunk(b"SIZE", [4u32, 4, 8].iter().flat_map(|d| d.to_le_bytes()).collect()));
    // A 1-voxel column 8 high, red at the bottom, grey above.
    let mut xyzi = 8u32.to_le_bytes().to_vec();
    for z in 0..8u8 {
        xyzi.extend([1, 2, z, if z == 0 { 1 } else { 2 }]);
    }
    kids.extend(chunk(b"XYZI", xyzi));
    let mut rgba = vec![0u8; 1024];
    rgba[0..4].copy_from_slice(&[170, 40, 35, 255]);
    rgba[4..8].copy_from_slice(&[128, 128, 128, 255]);
    kids.extend(chunk(b"RGBA", rgba));
    let mut f = b"VOX ".to_vec();
    f.extend(150u32.to_le_bytes());
    f.extend(b"MAIN");
    f.extend(0u32.to_le_bytes());
    f.extend((kids.len() as u32).to_le_bytes());
    f.extend(kids);
    f
}

#[test]
fn import_vox() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    std::fs::create_dir_all(d.path().join("g/assets/import")).unwrap();
    std::fs::write(d.path().join("g/assets/import/pole.vox"), vox_bytes()).unwrap();
    let r = s
        .prefab_import_vox("pole", "assets/import/pole.vox", "a pole", false, false)
        .unwrap();
    // z-up 4x4x8 becomes y-up 4x8x4.
    assert_eq!(r.prefab.size, [4, 8, 4]);
    assert_eq!(r.prefab.solid_voxels, 8);
    assert_eq!(r.colours.len(), 2);
    assert_eq!(r.colours.iter().find(|c| c.colour == "#aa2823").unwrap().material, "brick_red");
    // Outside the project or not a .vox: argument errors.
    assert_eq!(
        s.prefab_import_vox("x", "../escape.vox", "", false, false).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    std::fs::write(d.path().join("g/assets/import/bad.vox"), b"nope").unwrap();
    assert_eq!(
        s.prefab_import_vox("x", "assets/import/bad.vox", "", false, false)
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(s.prefab_list().unwrap().len(), 1);
}

#[test]
fn project_materials_and_exact_vox_colours() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({}), 1, "", false).unwrap();
    let lava = s.material_define("lava", "#ff4010", 0.3, 1.0, "hot rock").unwrap();
    assert!(lava.project && lava.id >= 256);
    s.edit(
        "t",
        &ops(json!([{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "lava"}])),
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "lava");
    let checks: Vec<voxel_api::checks::CheckSpec> =
        serde_json::from_value(json!([{"check": "voxel", "at": [0.5, 0.5, 0.5], "expect": "lava"}])).unwrap();
    assert!(voxel_api::checks::run(&s, &checks, &Cancel::new(None)).unwrap().passed);

    // Exact colours: each .vox colour becomes a project material.
    std::fs::create_dir_all(d.path().join("g/assets/import")).unwrap();
    std::fs::write(d.path().join("g/assets/import/pole.vox"), vox_bytes()).unwrap();
    let r = s.prefab_import_vox("pole", "assets/import/pole.vox", "", false, true).unwrap();
    assert_eq!(r.colours.len(), 2);
    let names: Vec<_> = r.colours.iter().map(|c| c.material.clone()).collect();
    assert!(names.iter().all(|n| n.starts_with("pole_")), "{names:?}");
    let list = s.materials().list();
    assert!(list.iter().any(|m| m.project && m.color == "#aa2823"));
    // Importing again reuses the same materials.
    s.prefab_import_vox("pole2", "assets/import/pole.vox", "", false, true).unwrap();
    assert_eq!(s.materials().project().len(), 3);

    // Everything survives a reopen.
    drop(s);
    let mut s = session(d.path());
    s.project_open("g").unwrap();
    s.world_open("w").unwrap();
    assert_eq!(mat(&s, [0.5, 0.5, 0.5]), "lava");
    assert_eq!(s.materials().project().len(), 3);
    assert_eq!(s.world_ref().unwrap().palette.len(), 259);
}
