//! Loose pieces: cutting a pillar drops the slab it held up.

use serde_json::json;
use voxel_api::session::destruction::PieceSearch;
use voxel_api::{EditOp, Session, SessionConfig};

fn op(v: serde_json::Value) -> EditOp {
    serde_json::from_value(v).unwrap()
}

#[test]
fn cutting_a_pillar_frees_the_slab() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    // A 0.5 m pillar 2 m tall with a 1.5 m slab on top.
    s.edit(
        "me",
        &[
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [0.5, 2, 0.5]}, "material": "rock"})),
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [-0.5, 2, -0.5], "max": [1, 2.25, 1]}, "material": "brick_red"})),
        ],
        None,
    )
    .unwrap();
    let cut = PieceSearch {
        min: [-0.1, 0.9, -0.1],
        max: [0.6, 1.1, 0.6],
        margin_m: None,
        max_piece_voxels: None,
    };
    // Still held up: nothing loose.
    assert!(s.find_pieces(&cut).unwrap().is_empty());
    s.edit(
        "me",
        &[op(
            json!({"op": "carve", "shape": {"kind": "box", "min": [-0.1, 0.9, -0.1], "max": [0.6, 1.1, 0.6]}}),
        )],
        None,
    )
    .unwrap();
    let loose = s.find_pieces(&cut).unwrap();
    assert_eq!(loose.len(), 1, "{loose:?}");
    let p = &loose[0];
    assert!(p.min[1] >= 1.0 && p.max[1] <= 2.3, "{p:?}");
    let before = s.voxel_get(&[[0.75, 2.1, 0.75], [0.25, 1.5, 0.25]]).unwrap();
    assert!(before.iter().all(|v| v.solid));
    assert_eq!(p.material, before[0].material, "the slab's brick is the main material");

    let out = s.detach_pieces(&cut).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].piece.voxels, p.voxels);
    let after = s.voxel_get(&[[0.75, 2.1, 0.75], [0.25, 1.5, 0.25], [0.25, 0.5, 0.25]]).unwrap();
    assert!(!after[0].solid && !after[1].solid, "the piece left the world");
    assert!(after[2].solid, "the held-up stub stays");
    assert!(s.find_pieces(&cut).unwrap().is_empty());
    // The model holds the piece's materials.
    let (_, m, _) = s.prefab_object(&format!("#{}", out[0].model)).unwrap();
    assert_eq!(m.voxels().iter().filter(|v| **v != 0).count(), p.voxels);
}

#[test]
fn a_tall_stalk_cut_at_its_foot_comes_loose() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let cut = |margin_m| PieceSearch {
        min: [-0.1, 0.9, -0.1],
        max: [0.35, 1.0, 0.35],
        margin_m,
        max_piece_voxels: None,
    };
    // Far taller than the usual search region reaches.
    let stalk = json!({"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [0.25, 20, 0.25]}, "material": "rock"});
    let slice = json!({"op": "carve", "shape": {"kind": "box", "min": [-0.1, 0.9, -0.1], "max": [0.35, 1.0, 0.35]}});
    s.edit("me", &[op(stalk), op(slice)], None).unwrap();
    let loose = s.find_pieces(&cut(None)).unwrap();
    assert_eq!(loose.len(), 1, "{loose:?}");
    assert!(loose[0].max[1] > 19.9, "{loose:?}");
    // An explicit margin stays a hard edge.
    assert!(s.find_pieces(&cut(Some(3.0))).unwrap().is_empty());
    // Held up by a beam that reaches the ground far above the cut: stays.
    s.edit(
        "me",
        &[
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [0, 15, 0], "max": [3, 15.25, 0.25]}, "material": "rock"})),
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [2.75, 0, 0], "max": [3, 15, 0.25]}, "material": "rock"})),
        ],
        None,
    )
    .unwrap();
    assert!(s.find_pieces(&cut(None)).unwrap().is_empty());
}

/// What the search says is loose is what a plain walk over single voxels
/// says, in worlds of random boxes.
#[test]
fn finds_what_a_plain_walk_finds() {
    use std::collections::HashSet;
    let mut r = 11u64;
    let mut random = move |n: u64| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (r >> 33) % n
    };
    let mut loose_seen = 0;
    for _ in 0..12 {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
        // Boxes in a room of 32 voxels, 2 m, just above the ground.
        let ops: Vec<EditOp> = (0..24)
            .map(|i| {
                let lo = [random(28), random(28), random(28)];
                let hi = lo.map(|v| (v + 1 + random(9)).min(32));
                let m = |v: [u64; 3]| v.map(|v| v as f64 / 16.0);
                let shape = json!({"kind": "box", "min": m(lo), "max": m(hi)});
                if i % 3 == 2 {
                    op(json!({"op": "carve", "shape": shape}))
                } else {
                    op(json!({"op": "fill", "shape": shape, "material": "rock"}))
                }
            })
            .collect();
        s.edit("me", &ops, None).unwrap();
        let q = PieceSearch {
            min: [0.0; 3],
            max: [2.0; 3],
            margin_m: None,
            max_piece_voxels: None,
        };
        let mut got: Vec<_> = s
            .find_pieces(&q)
            .unwrap()
            .iter()
            .map(|p| (p.voxels, p.min.map(|v| (v * 16.0) as i32), p.max.map(|v| (v * 16.0) as i32)))
            .collect();

        let all: Vec<[i32; 3]> = (0..32 * 32 * 32).map(|i| [i % 32, i / 32 % 32, i / 1024]).collect();
        let at: Vec<[f64; 3]> = all.iter().map(|v| v.map(|v| (v as f64 + 0.5) / 16.0)).collect();
        let mut left: HashSet<[i32; 3]> = HashSet::new();
        for (v, p) in all.chunks(512).zip(at.chunks(512)) {
            let solid = s.voxel_get(p).unwrap();
            left.extend(v.iter().zip(solid).filter(|(_, s)| s.solid).map(|(v, _)| *v));
        }
        let mut want = Vec::new();
        for v in &all {
            let mut todo = vec![*v];
            let mut piece = Vec::new();
            while let Some(v) = todo.pop() {
                if left.remove(&v) {
                    piece.push(v);
                    for a in 0..3 {
                        for d in [-1, 1] {
                            let mut n = v;
                            n[a] += d;
                            todo.push(n);
                        }
                    }
                }
            }
            // Nothing of it stands on the ground.
            if !piece.is_empty() && piece.iter().all(|v| v[1] > 0) {
                let of = |f: fn(i32, i32) -> i32| piece.iter().copied().reduce(|a, b| std::array::from_fn(|i| f(a[i], b[i]))).unwrap();
                want.push((piece.len(), of(i32::min), of(i32::max).map(|v| v + 1)));
            }
        }
        got.sort();
        want.sort();
        loose_seen += want.len();
        assert_eq!(got, want);
    }
    assert!(loose_seen > 12, "{loose_seen}");
}
