//! World compaction keeps every voxel and makes the journal one entry.

use voxel_api::ops::EditOp;
use voxel_api::session::{Cancel, Session, SessionConfig};

fn fill(min: [f64; 3], max: [f64; 3], m: &str) -> EditOp {
    serde_json::from_value(serde_json::json!({"op": "fill", "shape": {"kind": "box", "min": min, "max": max}, "material": m})).unwrap()
}

fn carve(c: [f64; 3], r: f64) -> EditOp {
    serde_json::from_value(serde_json::json!({"op": "carve", "shape": {"kind": "sphere", "center": c, "radius": r}})).unwrap()
}

fn grid(s: &mut Session) -> Vec<String> {
    let mut pts = Vec::new();
    let mut x = -9.97;
    while x < 30.0 {
        let mut z = -9.91;
        while z < 12.0 {
            for y in [-0.47, 0.03, 0.53, 1.03, 2.03, 3.53] {
                pts.push([x, y, z]);
            }
            z += 0.37;
        }
        x += 0.41;
    }
    pts.chunks(1000)
        .flat_map(|c| s.voxel_get(c).unwrap())
        .map(|v| v.material_name)
        .collect()
}

#[test]
fn compaction_keeps_every_voxel() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "terrain", &serde_json::json!({}), 7, "", true).unwrap();
    // Many small edits in many batches, some undone; one big edit kept.
    s.edit("ann", &[fill([-40.0, -2.0, -40.0], [60.0, 0.0, 40.0], "rock")], None)
        .unwrap();
    for i in 0..60 {
        let x = (i % 12) as f64 * 1.7 - 8.0;
        let z = (i / 12) as f64 * 2.3 - 6.0;
        s.edit(
            "ann",
            &[
                fill([x, 0.0, z], [x + 1.0, 1.5 + (i % 3) as f64, z + 0.8], "bark"),
                carve([x + 0.5, 1.0, z], 0.4),
            ],
            None,
        )
        .unwrap();
        if i % 7 == 0 {
            s.undo("ann").unwrap();
        }
    }
    s.edit("bob", &[fill([20.0, 0.0, 0.0], [22.0, 3.0, 2.0], "window")], None).unwrap();
    s.checkpoint("ann", "before").unwrap();
    let before = grid(&mut s);
    let entries = s.world_info("").unwrap().journal_entries;

    let r = s.world_compact("ann", true, None, &Cancel::new(None)).unwrap();
    assert_eq!(r.entries_before, entries);
    assert_eq!(r.entries_after, 1);
    assert!(r.ops_baked > 50, "{r:?}");
    assert!(r.ops_after < r.ops_before, "{r:?}");
    assert!(r.uniform_blocks > 0, "{r:?}");
    assert!(d.path().join("g").join(&r.backup).exists());
    assert_eq!(grid(&mut s), before, "compaction changed voxels");

    // Nobody can undo the compacted base; new edits undo as usual.
    let info = s.world_info("ann").unwrap();
    assert_eq!(info.journal_entries, 1);
    assert!(!info.can_undo);
    assert!(info.checkpoints.is_empty());
    s.edit("ann", &[carve([0.0, 0.5, 0.0], 0.5)], None).unwrap();
    s.undo("ann").unwrap();
    assert!(s.undo("ann").is_err());
    assert_eq!(grid(&mut s), before);

    // Reopening reads the same world from disk.
    s.world_open("w").unwrap();
    assert_eq!(grid(&mut s), before);
    // Compacting again is safe.
    let r2 = s.world_compact("ann", true, None, &Cancel::new(None)).unwrap();
    assert_eq!(grid(&mut s), before);
    assert_eq!(r2.ops_baked, 0, "{r2:?}");
    assert!(r2.ops_after <= r.ops_after, "{r2:?}");
}

#[test]
fn squash_without_baking_and_budget() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &serde_json::json!({}), 1, "", true).unwrap();
    for i in 0..10 {
        let x = i as f64 * 10.0;
        s.edit("ann", &[fill([x, 0.0, 0.0], [x + 1.0, 1.0, 1.0], "rock")], None).unwrap();
    }
    let before = grid(&mut s);
    let r = s.world_compact("ann", true, Some(4), &Cancel::new(None)).unwrap();
    assert!(r.blocks <= 4, "{r:?}");
    assert!(!r.notes.is_empty(), "budget note: {r:?}");
    assert_eq!(grid(&mut s), before);
    s.edit("ann", &[fill([0.0, 3.0, 0.0], [1.0, 4.0, 1.0], "rock")], None).unwrap();
    let r = s.world_compact("ann", false, None, &Cancel::new(None)).unwrap();
    assert_eq!(r.ops_baked, 0);
    assert_eq!(r.entries_after, 1);
    assert!(
        s.edit("(compacted)", &[carve([0.0, 0.0, 0.0], 1.0)], None).is_err(),
        "reserved author"
    );
}
