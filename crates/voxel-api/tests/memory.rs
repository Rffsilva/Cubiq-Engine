//! Memory of a world with many models: it follows what is in use, not what
//! the world places. See docs/performance.md.

use std::path::Path;

use glam::IVec3;
use serde_json::json;
use voxel_api::models::{ModelStore, Prefab};
use voxel_api::{EditOp, Session, SessionConfig};
use voxel_gen::{VoxelModel, models_awake, set_model_room};

fn session(root: &Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

/// A lump of land, unlike that of any other `i`.
fn lump(i: i32, edge: i32) -> VoxelModel {
    let mut v = vec![0u16; (edge * edge * edge) as usize];
    for z in 0..edge {
        for x in 0..edge {
            let (fx, fz) = (x as f64 / edge as f64, z as f64 / edge as f64);
            let wave = ((fx * 9.0 + i as f64).sin() + (fz * 7.0 + i as f64 * 0.7).cos()) * 0.12;
            let top = ((0.5 + wave) * edge as f64) as i32;
            for y in 0..top {
                let speck = voxel_core::hash::hash3(x / 2, y / 2, z / 2, i as u32) % 7;
                v[(x + edge * (y + edge * z)) as usize] = if y + 3 > top { 1 + speck as u16 } else { 3 };
            }
        }
    }
    VoxelModel::new(IVec3::splat(edge), v).unwrap()
}

/// Project "g" whose flat world stamps `n` different models, `gap` metres
/// apart on a square grid round the middle.
fn many(root: &Path, n: i32, edge: i32, gap: f64) {
    std::fs::create_dir_all(root).unwrap();
    let mut s = session(root);
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let store = ModelStore::new(Some(&root.join("g")));
    let side = (n as f64).sqrt().ceil() as i32;
    let mut ops: Vec<EditOp> = Vec::new();
    for i in 0..n {
        let m = lump(i, edge);
        let p = Prefab::describe(&m, voxel_api::models::hash(&m), "", "test".into());
        store.put(m).unwrap();
        store.prefab_save(&format!("m{i}"), &p).unwrap();
        let at = |k: i32| (k - side / 2) as f64 * gap;
        ops.push(serde_json::from_value(json!({"op": "stamp", "prefab": format!("m{i}"), "at": [at(i % side), 0, at(i / side)]})).unwrap());
    }
    for part in ops.chunks(200) {
        s.edit("t", part, None).unwrap();
    }
}

/// One test, as the room for models is the whole program's.
#[test]
fn models_are_in_memory_while_they_are_used() {
    let d = tempfile::tempdir().unwrap();
    // Two kinds of storage: lists (32) and bricks (64).
    for edge in [32, 64] {
        let root = d.path().join(edge.to_string());
        many(&root, 36, edge, 20.0);
        let points: Vec<[f64; 2]> = (0..36)
            .map(|i| [(i % 6 - 3) as f64 * 20.0 + 0.3, (i / 6 - 3) as f64 * 20.0])
            .collect();
        let look = |s: &Session| {
            let g = s.ground_height(&points, &Default::default()).unwrap();
            g.iter().map(|p| (p.height, p.material_name.clone())).collect::<Vec<_>>()
        };
        set_model_room(usize::MAX);
        let mut s = session(&root);
        s.project_open("g").unwrap();
        assert_eq!(models_awake(), 0, "opening a world unpacks nothing");
        let all = look(&s);
        let whole = models_awake();
        assert!(all.iter().all(|h| h.0.unwrap() > 0.1), "every point is on a model: {all:?}");
        // Too little room for them all: the same world, in less memory.
        let room = whole / 4;
        set_model_room(room);
        assert!(models_awake() <= room);
        assert_eq!(look(&s), all);
        let now = models_awake();
        assert!(now > 0 && now <= room, "{now} of {room}");
        // None at all: every look reads the file again.
        set_model_room(0);
        assert_eq!(look(&s), all);
        assert_eq!(models_awake(), 0);
        // A model that was just made is in the same boat.
        let store = ModelStore::new(Some(&root.join("g")));
        let (_, m) = store.put(lump(99, edge)).unwrap();
        assert_eq!(models_awake(), 0);
        assert_eq!(*m, lump(99, edge));
        // Closing the world leaves nothing behind.
        set_model_room(usize::MAX);
        look(&s);
        assert!(models_awake() > 0);
        drop((s, store, m));
        assert_eq!(models_awake(), 0);

        // A missing or damaged file is told when the world is opened.
        let dir = root.join("g/assets/models");
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        let bytes = std::fs::read(&file).unwrap();
        for bad in [None, Some(&bytes[..bytes.len() / 2])] {
            match bad {
                None => std::fs::remove_file(&file).unwrap(),
                Some(b) => std::fs::write(&file, b).unwrap(),
            }
            let mut s = session(&root);
            let opened = s.project_open("g");
            let failed = opened.is_err() || opened.unwrap().open_world.is_none();
            assert!(failed, "a world without one of its models does not open");
        }
    }
    set_model_room(128 << 20);
}

fn resident_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb = s
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    kb.parse::<f64>().unwrap() / 1024.0
}

/// `MODELS=2000 EDGE=128 GAP=90 cargo test --release -p voxel-api --test
/// memory -- --ignored --nocapture` (Linux). `KEEP=<folder>` makes the
/// project there, or uses the one already there.
#[test]
#[ignore]
fn bench_opening_many_models() {
    let env = |k: &str, d: i32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let d = tempfile::tempdir().unwrap();
    let root = std::env::var("KEEP").map_or(d.path().to_path_buf(), Into::into);
    if !root.join("g").exists() {
        many(&root, env("MODELS", 2000), env("EDGE", 128), env("GAP", 90) as f64);
        println!("made; run again with KEEP for clean numbers");
    }
    println!("before opening {:.0} MB", resident_mb());
    let t = std::time::Instant::now();
    let mut s = session(&root);
    s.project_open("g").unwrap();
    println!("opened in {:.2} s: {:.0} MB", t.elapsed().as_secs_f64(), resident_mb());
    let t = std::time::Instant::now();
    let _ = s.ground_height(&[[0.5, 0.5]], &Default::default()).unwrap();
    println!(
        "ground at the middle in {:.1} ms: {:.0} MB",
        t.elapsed().as_secs_f64() * 1e3,
        resident_mb()
    );
    let t = std::time::Instant::now();
    let far: Vec<[f64; 2]> = (0..45 * 45)
        .map(|i| [(i % 45 - 22) as f64 * 90.0 + 1.0, (i / 45 - 22) as f64 * 90.0])
        .collect();
    for part in far.chunks(256) {
        let _ = s.ground_height(part, &Default::default()).unwrap();
    }
    println!(
        "ground everywhere in {:.0} ms: {:.0} MB",
        t.elapsed().as_secs_f64() * 1e3,
        resident_mb()
    );
}
