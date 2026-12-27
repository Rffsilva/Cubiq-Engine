//! Two sessions sharing a world: the host runs commands, the joiner
//! mirrors its journal.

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

/// Materials along a line through everything the test builds.
fn probe(s: &Session) -> Vec<String> {
    let pts: Vec<[f64; 3]> = (0..60)
        .flat_map(|i| [[i as f64 * 0.1 - 1.0, 0.3, 0.2], [i as f64 * 0.1 - 1.0, 1.1, 0.0]])
        .collect();
    s.voxel_get(&pts).unwrap().into_iter().map(|v| v.material_name).collect()
}

fn join(host: &Session, dir: &std::path::Path) -> Session {
    let (world, files) = host.snapshot_files().unwrap();
    for (path, bytes) in files {
        let p = dir.join("copy").join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    let mut j = session(dir);
    j.project_open("copy").unwrap();
    j.world_open(&world).unwrap();
    j.set_replica(Some("host:1".into()));
    j
}

fn sync(host: &Session, j: &mut Session) -> bool {
    let tail = host.journal_since(j.journal_seq().unwrap()).unwrap();
    if tail.reset {
        return false;
    }
    for h in j.missing_models(&tail.entries).unwrap() {
        j.store_model_blob(&h, &host.model_blob(&h).unwrap()).unwrap();
    }
    j.apply_remote(&tail.entries).unwrap();
    true
}

#[test]
fn joiner_mirrors_the_host() {
    let d = tempfile::tempdir().unwrap();
    let mut host = session(d.path());
    host.project_create("g", None, "").unwrap();
    host.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    host.edit(
        "h",
        &ops(json!([{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "rock"}])),
        None,
    )
    .unwrap();

    let jd = tempfile::tempdir().unwrap();
    let mut j = join(&host, jd.path());
    assert_eq!(probe(&j), probe(&host));
    let events = {
        let (tx, rx) = crossbeam_channel::unbounded();
        j.subscribe(tx);
        rx
    };

    // The joiner's changes run on the host under the joiner's name; a
    // sculpt stroke makes a new model blob the joiner fetches.
    host.edit(
        "j",
        &ops(json!([{"op": "carve", "shape": {"kind": "sphere", "center": [0, 1, 0], "radius": 0.5}}])),
        None,
    )
    .unwrap();
    host.edit(
        "h",
        &ops(json!([{"op": "sculpt", "brush": "raise", "path": [[3, 0, 0]], "radius": 1.5, "strength": 0.7}])),
        None,
    )
    .unwrap();
    host.undo("j").unwrap();
    host.checkpoint("h", "cp").unwrap();
    assert!(sync(&host, &mut j));
    assert_eq!(probe(&j), probe(&host));
    assert_eq!(j.journal_seq().unwrap(), host.journal_seq().unwrap());
    assert!(events.try_iter().count() >= 3, "the joiner's view redraws");
    host.redo("j").unwrap();
    assert!(sync(&host, &mut j));
    assert_eq!(probe(&j), probe(&host));

    // New edits are added to the list, not a reason to build it again.
    let edits = j.world_source().unwrap().2;
    let mark = edits.mark();
    for i in 0..3 {
        let fill = json!([{"op": "fill", "shape": {"kind": "box", "min": [i, 0, 0], "max": [i + 1, 2, 1]}, "material": "sand"}]);
        host.edit("h", &ops(fill), None).unwrap();
    }
    assert!(sync(&host, &mut j));
    assert_eq!(edits.since(mark).map(|v| v.len()), Some(3));
    assert_eq!(probe(&j), probe(&host));

    // The replica refuses local changes and never touches its journal.
    let e = j
        .edit(
            "j",
            &ops(json!([{"op": "carve", "shape": {"kind": "sphere", "center": [0, 0, 0], "radius": 1}}])),
            None,
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::ReadOnly);
    assert!(!j.project_info().unwrap().writable);
    let journal = std::fs::read_to_string(jd.path().join("copy/worlds/w/journal.jsonl")).unwrap();
    assert_eq!(journal.lines().count(), 1, "only the snapshot's entry is on disk");

    // Out-of-order entries are refused.
    let tail = host.journal_since(0).unwrap();
    assert!(j.apply_remote(&tail.entries[..1]).is_err());
}

#[test]
fn compaction_makes_joiners_start_over() {
    let d = tempfile::tempdir().unwrap();
    let mut host = session(d.path());
    host.project_create("g", None, "").unwrap();
    host.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    for i in 0..4 {
        let x = i as f64 * 0.5;
        host.edit(
            "h",
            &ops(json!([{"op": "fill", "shape": {"kind": "box", "min": [x, 0, 0], "max": [x + 0.25, 1.5, 0.25]}, "material": "rock"}])),
            None,
        )
        .unwrap();
    }
    let jd = tempfile::tempdir().unwrap();
    let mut j = join(&host, jd.path());
    host.world_compact("h", true, None, &voxel_api::Cancel::default()).unwrap();
    // The host's journal restarted below the joiner: a fresh snapshot.
    assert!(!sync(&host, &mut j));
    drop(j);
    let jd2 = tempfile::tempdir().unwrap();
    let j = join(&host, jd2.path());
    assert_eq!(probe(&j), probe(&host));
}

/// The newest entries come from memory, older ones from the journal; both
/// say the same.
#[test]
fn the_newest_entries_match_the_journal() {
    let d = tempfile::tempdir().unwrap();
    let mut host = session(d.path());
    host.set_durable(false);
    host.project_create("g", None, "").unwrap();
    host.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    for i in 0..600 {
        let op = json!([{"op": "carve", "shape": {"kind": "sphere", "center": [i as f64 * 0.1, 0, 0], "radius": 0.2}}]);
        host.edit("h", &ops(op), None).unwrap();
    }
    let all = host.journal_since(0).unwrap().entries;
    assert_eq!(all.len(), 600);
    for since in [1, 87, 88, 300, 599, 600] {
        let tail = host.journal_since(since).unwrap();
        assert!(!tail.reset);
        assert_eq!(tail.entries, all[since as usize..], "since {since}");
    }
}

/// Villages come from the rules and the prefabs a joiner is sent, so both
/// see the same ones without a single edit going over.
#[test]
fn joiner_has_the_same_villages() {
    let d = tempfile::tempdir().unwrap();
    let mut host = session(d.path());
    host.project_create("g", None, "").unwrap();
    let add = serde_json::from_value(json!({"names": ["cottage", "well"]})).unwrap();
    host.library_add(&add).unwrap();
    let params = json!({"height": 0, "places": {
        "rivers": {},
        "roads": {"material": "dirt"},
        "sites": [{"kind": "village", "at": [[10, 10]], "spacing_m": 200, "square": "concrete", "square_m": 6,
                   "pieces": [{"prefabs": ["well"], "area": "centre"}, {"prefabs": ["cottage"], "count": 4}]}]
    }});
    host.world_create("w", "flat", &params, 1, "", true).unwrap();

    let jd = tempfile::tempdir().unwrap();
    let j = join(&host, jd.path());
    let find = voxel_api::places::FindPlaces {
        at: [10.0, 10.0],
        detail: true,
        ..Default::default()
    };
    let [a, b] = [&host, &j].map(|s| serde_json::to_value(s.places_find(&find).unwrap().found).unwrap());
    assert_eq!(a, b);
    assert_eq!(a[0]["pieces"].as_array().unwrap().len(), 5, "{a}");
    let mut kinds = std::collections::BTreeSet::new();
    for p in a[0]["pieces"].as_array().unwrap() {
        let at: [f64; 3] = serde_json::from_value(p["pos"].clone()).unwrap();
        let pts: Vec<[f64; 3]> = (0..200)
            .map(|i| {
                [
                    at[0] - 3.0 + (i % 20) as f64 * 0.3,
                    at[1] + 0.3 + (i / 20) as f64 * 0.3,
                    at[2] + 0.1,
                ]
            })
            .collect();
        let [x, y] = [&host, &j].map(|s| {
            let v = s.voxel_get(&pts).unwrap();
            v.into_iter().map(|v| v.material_name).collect::<Vec<_>>()
        });
        assert_eq!(x, y);
        kinds.extend(x);
    }
    assert!(kinds.len() > 4, "houses are there: {kinds:?}");
}

/// A game that writes the same places again and again, as moving water
/// does, never fills the world: what is written over is forgotten. An
/// editor keeps it all, to undo.
#[test]
fn a_game_can_redraw_the_same_places_for_ever() {
    let board = |s: &mut Session, turn: usize| {
        let ops: Vec<_> = (0..900)
            .map(|i| {
                let (x, z) = ((i % 30) as f64, (i / 30) as f64);
                let top = 0.25 * (1 + (turn + i) % 4) as f64;
                let wet =
                    json!({"op": "fill", "shape": {"kind": "box", "min": [x, 0, z], "max": [x + 1.0, top, z + 1.0]}, "material": "water"});
                let dry = json!({"op": "carve", "shape": {"kind": "box", "min": [x, 0, z], "max": [x + 1.0, 1, z + 1.0]}});
                [dry, wet]
            })
            .collect::<Vec<_>>()
            .concat();
        s.edit("agent", &ops_of(ops[..900].to_vec()), None).unwrap();
        s.edit("agent", &ops_of(ops[900..].to_vec()), None).unwrap().active_ops_in_world
    };
    fn ops_of(v: Vec<serde_json::Value>) -> Vec<voxel_api::ops::EditOp> {
        ops(serde_json::Value::Array(v))
    }
    let d = tempfile::tempdir().unwrap();
    let mut game = session(d.path());
    game.set_durable(false);
    game.project_create("g", None, "").unwrap();
    game.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let jd = tempfile::tempdir().unwrap();
    let mut j = join(&game, jd.path());
    let mut most = 0;
    for turn in 0..130 {
        most = most.max(board(&mut game, turn));
        if turn % 40 == 0 {
            assert!(sync(&game, &mut j));
        }
    }
    assert!((15_000..25_000).contains(&most), "{most}");
    assert!(sync(&game, &mut j));
    assert_eq!(probe(&j), probe(&game));
    // Opened again, it is as short, and saved the same.
    let saved = game.edits_after(0).unwrap();
    assert!(saved.ops.len() < 25_000, "{}", saved.ops.len());
    let e = tempfile::tempdir().unwrap();
    let mut editor = session(e.path());
    editor.project_create("g", None, "").unwrap();
    editor.world_create("w", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    for turn in 0..14 {
        board(&mut editor, turn);
    }
    assert_eq!(board(&mut editor, 14), 15 * 1800);
}
