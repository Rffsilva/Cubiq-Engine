//! Model workshop: build a prefab in its own world, mirror, save fine voxels.

use serde_json::json;
use voxel_api::ops::EditOp;
use voxel_api::session::workshop::{MirrorAxis, MirrorFrom, WorkshopMirror, WorkshopOpen, WorkshopSave, downsample, mirror_op};
use voxel_api::{ErrorCode, Session, SessionConfig};
use voxel_gen::VoxelModel;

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
fn build_mirror_save_fine_model() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("level", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let c = voxel_api::Cancel::new(None);

    let open = WorkshopOpen {
        prefab: "chair".into(),
        size: Some([16, 16, 16]),
        detail: Some(2),
    };
    let w = s.workshop_open("t", &open).unwrap();
    assert!(w.created);
    assert_eq!(w.world, "model-chair");
    assert_eq!(w.box_min, [-0.5, 0.0, -0.5]);
    assert_eq!(w.box_max, [0.5, 1.0, 0.5]);
    assert_eq!(w.model_voxel_m, 0.03125);
    assert_eq!(w.real_size_m, [0.5, 0.5, 0.5]);
    assert_eq!(s.world_name().unwrap(), "model-chair");

    // Build the low-x half, then mirror it onto the high half.
    s.edit(
        "t",
        &ops(json!([{"op": "fill", "shape": {"kind": "box", "min": [-0.5, 0, -0.5], "max": [0, 0.25, 0.5]}, "material": "rock"}])),
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [0.3, 0.1, 0.0]), "air");
    let mirror = WorkshopMirror {
        axis: MirrorAxis::X,
        from: MirrorFrom::Low,
    };
    s.workshop_mirror("t", &mirror, &c).unwrap();
    assert_eq!(mat(&s, [0.3, 0.1, 0.0]), "rock");
    // The floor under the box is untouched.
    assert_eq!(mat(&s, [0.3, -0.1, 0.0]), "concrete");
    // Mirroring is one undoable edit.
    s.undo("t").unwrap();
    assert_eq!(mat(&s, [0.3, 0.1, 0.0]), "air");
    s.redo("t").unwrap();

    let p = s.workshop_save(&WorkshopSave::default(), &c).unwrap();
    assert_eq!(p.detail, 2);
    // 16 x 4 x 16 fine voxels shrink to 8 x 2 x 8 world voxels.
    assert_eq!(p.size, [8, 2, 8]);
    let (_, fine, vs) = s.prefab_object("chair").unwrap();
    assert_eq!(fine.size().to_array(), [16, 4, 16]);
    assert_eq!(vs, 0.03125);

    // Reopening finds the same workshop.
    let again = s.workshop_open("t", &open).unwrap();
    assert!(!again.created);
    let worlds = s.world_list().unwrap();
    assert!(worlds.iter().any(|w| w.name == "model-chair" && w.workshop));
    assert!(worlds.iter().any(|w| w.name == "level" && !w.workshop));
    assert_eq!(again.detail, 2);

    // The prefab stamps into a level at world size.
    s.world_open("level").unwrap();
    assert_eq!(
        s.workshop_save(&WorkshopSave::default(), &c).unwrap_err().code,
        ErrorCode::FailedPrecondition
    );
    s.edit("t", &ops(json!([{"op": "stamp", "prefab": "chair", "at": [5, 0, 5]}])), None)
        .unwrap();
    assert_eq!(mat(&s, [5.0, 0.05, 5.0]), "rock");
    assert_eq!(mat(&s, [5.0, 0.2, 5.0]), "air");
}

#[test]
fn existing_prefab_opens_with_room_to_spare() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("src", "empty", &json!({}), 1, "", true).unwrap();
    s.edit(
        "t",
        &ops(json!([{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 0.5, 0.5]}, "material": "brick_red"}])),
        None,
    )
    .unwrap();
    let c = voxel_api::Cancel::new(None);
    s.prefab_from_region("bar", [0.0; 3], [1.0; 3], "a bar", true, false, &c).unwrap();

    let w = s
        .workshop_open(
            "t",
            &WorkshopOpen {
                prefab: "bar".into(),
                ..Default::default()
            },
        )
        .unwrap();
    // 16 x 8 x 8 plus 4 spare at each side and on top.
    assert_eq!(w.size, [24, 12, 16]);
    assert_eq!(w.detail, 1);
    // Centred in the box, on the floor.
    assert_eq!(mat(&s, [0.0, 0.1, 0.0]), "brick_red");
    // Carve a notch and save: the prefab changes, its description stays.
    s.edit(
        "t",
        &ops(json!([{"op": "carve", "shape": {"kind": "box", "min": [-0.5, 0, -0.25], "max": [-0.25, 0.5, 0.25]}}])),
        None,
    )
    .unwrap();
    let p = s.workshop_save(&WorkshopSave::default(), &c).unwrap();
    assert_eq!(p.description, "a bar");
    assert_eq!(p.size, [12, 8, 8]);
    // A copy under another name.
    let copy = s
        .workshop_save(
            &WorkshopSave {
                save_as: Some("bar-short".into()),
                description: Some("shorter".into()),
            },
            &c,
        )
        .unwrap();
    assert_eq!(copy.name, "bar-short");
    assert_eq!(
        s.workshop_open(
            "t",
            &WorkshopOpen {
                prefab: "Bad Name".into(),
                ..Default::default()
            }
        )
        .unwrap_err()
        .code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn downsample_and_mirror_ops() {
    // Half full blocks survive; a lone voxel keeps the model from vanishing.
    let mut v = vec![0u16; 64];
    v[0] = 7;
    let m = VoxelModel::new(glam::IVec3::splat(4), v).unwrap();
    let small = downsample(&m, 2);
    assert_eq!(small.size().to_array(), [2, 2, 2]);
    assert_eq!(small.voxels().iter().filter(|&&x| x != 0).count(), 1);

    let mut v = vec![3u16; 8];
    v[0] = 0;
    v[1] = 5;
    let m = VoxelModel::new(glam::IVec3::splat(2), v).unwrap();
    assert_eq!(downsample(&m, 2).voxels().as_ref(), &[3]);

    let op: EditOp = serde_json::from_value(
        json!({"op": "fill", "shape": {"kind": "sphere", "center": [-0.3, 1, 2], "radius": 0.2}, "material": "rock"}),
    )
    .unwrap();
    let m = mirror_op(&op, MirrorAxis::X, 0.1).unwrap();
    let j = serde_json::to_value(&m).unwrap();
    assert_eq!(j["shape"]["center"], json!([0.5, 1.0, 2.0]));
    let st: EditOp = serde_json::from_value(json!({"op": "stamp", "prefab": "x", "at": [0, 0, 0]})).unwrap();
    assert!(mirror_op(&st, MirrorAxis::Z, 0.0).is_none());
}
