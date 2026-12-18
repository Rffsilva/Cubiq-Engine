//! World digests: world_describe, world_text_map and world_changes on a
//! small flat world with a hut, a wall, prefab stamps and entities.

use serde_json::json;
use voxel_api::digest::{ChangesArgs, DESCRIBE_BUDGET, DescribeArgs, MapMode, TextMapArgs};
use voxel_api::ops::EditOp;
use voxel_api::session::entities::EntityPlace;
use voxel_api::{Cancel, Session, SessionConfig};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn ops(v: serde_json::Value) -> Vec<EditOp> {
    serde_json::from_value(v).unwrap()
}

fn place(s: &mut Session, v: serde_json::Value) {
    let p: EntityPlace = serde_json::from_value(v).unwrap();
    s.entity_place(&p).unwrap();
}

/// Flat ground at 0; a hollow 4 x 3 x 4 m bark hut at (0..4, 0..4); a
/// concrete wall along x = 10 .. 20 at z = 10; a pillar prefab stamped three
/// times; a spawn on the ground, one in the air, a trigger nothing uses,
/// a scripted trigger and a named coin.
fn build(s: &mut Session) {
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "test level", true).unwrap();
    s.edit(
        "alice",
        &ops(json!([
            {"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [4, 3, 4]}, "material": "bark"},
            {"op": "carve", "shape": {"kind": "box", "min": [0.25, 0, 0.25], "max": [3.75, 2.75, 3.75]}},
        ])),
        Some("hut"),
    )
    .unwrap();
    s.edit(
        "bob",
        &ops(json!([
            {"op": "fill", "shape": {"kind": "box", "min": [10, 0, 10], "max": [20, 2, 10.5]}, "material": "concrete"},
        ])),
        Some("wall"),
    )
    .unwrap();
    // A pillar prefab, copied from a temporary build that is then undone.
    s.edit(
        "alice",
        &ops(json!([
            {"op": "fill", "shape": {"kind": "box", "min": [-20, 0, -20], "max": [-19.5, 1.5, -19.5]}, "material": "brick_red"},
        ])),
        Some("pillar source"),
    )
    .unwrap();
    let c = Cancel::new(None);
    s.prefab_from_region("pillar", [-21.0, 0.0, -21.0], [-18.0, 3.0, -18.0], "a pillar", true, false, &c)
        .unwrap();
    s.undo("alice").unwrap();
    s.edit(
        "alice",
        &ops(json!([
            {"op": "stamp", "prefab": "pillar", "at": [6, 0, 2]},
            {"op": "stamp", "prefab": "pillar", "at": [8, 0, 2]},
            {"op": "stamp", "prefab": "pillar", "at": [10, 0, 2]},
        ])),
        Some("pillars"),
    )
    .unwrap();
    s.script_write("door", "return { enter = function(self, who) end }").unwrap();
    place(s, json!({"kind": "spawn", "name": "start", "pos": [6, 0, 6]}));
    place(s, json!({"kind": "spawn", "name": "floating", "pos": [14, 5, 4]}));
    place(
        s,
        json!({"kind": "trigger", "name": "nowhere", "pos": [16, 0, 16], "size": [2, 2, 2]}),
    );
    place(
        s,
        json!({"kind": "trigger", "name": "hut_door", "pos": [2, 0, 5], "script": "door"}),
    );
    place(s, json!({"kind": "coin", "name": "gold", "pos": [12, 0, 4]}));
}

#[test]
fn describe_a_small_world() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    build(&mut s);
    let c = Cancel::new(None);
    let dg = s.world_describe(&DescribeArgs::default(), &c).unwrap();
    let text = serde_json::to_string(&dg).unwrap();
    println!("{}", serde_json::to_string_pretty(&dg).unwrap());
    println!("{} bytes", text.len());
    assert!(text.len() < DESCRIBE_BUDGET, "digest is {} bytes", text.len());
    // Deterministic.
    let again = serde_json::to_string(&s.world_describe(&DescribeArgs::default(), &c).unwrap()).unwrap();
    assert_eq!(text, again);

    assert_eq!(dg.world, "lvl");
    assert_eq!(dg.generator, "flat");
    assert_eq!(dg.area.from, "content");
    // Content box: the hut, the wall and the pillars (the undone source is gone).
    let b = dg.content.as_ref().unwrap();
    assert!(b.min[0] >= -0.5 && b.max[0] >= 20.0, "{b:?}");
    assert!(b.min[2] >= -0.5, "the undone pillar source is not content: {b:?}");
    let g = dg.ground.as_ref().unwrap();
    assert!(g.min.abs() < 0.1 && (g.max - 3.0).abs() < 0.1, "{g:?}");
    // Grid: roofed cells (the hut), raised cells (wall), plain ground.
    let shape = dg.grid.shape.join("");
    assert!(shape.contains('R'), "hut is roofed: {:?}", dg.grid.shape);
    assert!(shape.contains('^'), "wall is raised: {:?}", dg.grid.shape);
    assert!(shape.contains('.'));
    assert!(dg.grid.legend.iter().any(|l| l.ends_with(" bark")), "{:?}", dg.grid.legend);
    assert!(dg.materials.iter().any(|m| m.name == "concrete"));
    assert!(dg.materials.iter().any(|m| m.name == "bark"));
    assert_eq!(dg.ops.get("stamp"), Some(&3));
    assert_eq!(dg.ops.get("carve"), Some(&1));
    assert_eq!(dg.stamps.len(), 1);
    assert_eq!(dg.stamps[0].prefab.as_deref(), Some("pillar"));
    assert_eq!(dg.stamps[0].count, 3);
    let at = &dg.stamps[0].at[0];
    assert!(
        (at[0] - 6.0).abs() < 0.2 && at[1].abs() < 0.1 && (at[2] - 2.0).abs() < 0.2,
        "{at:?}"
    );
    // Entities by kind, spawns first.
    assert_eq!(dg.entities.total, 5);
    assert_eq!(dg.entities.by_kind["spawn"].count, 2);
    assert_eq!(dg.entities.by_kind["trigger"].count, 2);
    assert_eq!(dg.entities.by_kind["coin"].items[0].name, "gold");
    assert_eq!(dg.assets.scripts.names, vec!["door"]);
    assert_eq!(dg.assets.prefabs.names, vec!["pillar"]);
    // Journal: four edits (one undone), last change by alice.
    assert_eq!(dg.journal.edit_batches, 4);
    assert_eq!(dg.journal.active_batches, 3);
    assert_eq!(dg.journal.last_change.as_ref().unwrap().author, "alice");
    assert_eq!(dg.journal.authors[0].author, "alice");
    // Notes: the floating spawn and the trigger nothing uses; not the good ones.
    let notes = dg.notes.join("\n");
    assert!(notes.contains("'floating' is not standable"), "{notes}");
    assert!(!notes.contains("'start' is not standable"), "{notes}");
    assert!(notes.contains("'nowhere'"), "{notes}");
    assert!(!notes.contains("hut_door"), "{notes}");
    assert!(!notes.contains("no spawn entity"), "{notes}");

    // Low detail is smaller; a tight entity limit is honoured.
    let low = s
        .world_describe(
            &DescribeArgs {
                detail: Some(voxel_api::digest::Detail::Low),
                max_entities: Some(2),
                ..Default::default()
            },
            &c,
        )
        .unwrap();
    assert_eq!(low.grid.cols, 8.min(low.grid.cols));
    assert_eq!(low.entities.listed, 2);
    assert!(low.entities.by_kind["spawn"].items.len() == 2, "spawns are listed first");
    assert!(serde_json::to_string(&low).unwrap().len() < text.len());
}

#[test]
fn text_maps_top_shape_height_and_side() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    build(&mut s);
    let c = Cancel::new(None);
    let args = |v: serde_json::Value| -> TextMapArgs { serde_json::from_value(v).unwrap() };
    let m = s
        .world_text_map(&args(json!({"min": [-2, -2], "max": [22, 18], "cell": 1})), &c)
        .unwrap();
    println!("{}\n{:?}\n{}", m.map.join("\n"), m.legend, m.axes);
    assert_eq!((m.cols, m.rows), (24, 20));
    assert_eq!(m.origin, [-2.0, -2.0]);
    // The cell holding (x, z) is column x + 2, row z + 2.
    let at = |x: usize, z: usize| m.map[z + 2].as_bytes()[x + 2] as char;
    assert_eq!(at(6, 6), 'S', "spawn");
    assert_eq!(at(16, 16), 'T', "trigger");
    assert_eq!(at(12, 4), '@', "named coin");
    // The wall is raised concrete: uppercase letter.
    let conc = m.legend.iter().find(|l| l.ends_with(" concrete")).unwrap().chars().next().unwrap();
    assert_eq!(at(15, 10), conc.to_ascii_uppercase(), "{:?}", m.map);
    // Ground far from anything is the flat world's top material, lowercase.
    assert!(at(20, 0).is_ascii_lowercase());
    assert!(m.marks.iter().any(|k| k.name == "gold" && k.col == 14 && k.row == 6));

    let sh = s
        .world_text_map(
            &args(json!({"min": [-2, -2], "max": [22, 18], "cell": 1, "mode": "shape", "entities": false})),
            &c,
        )
        .unwrap();
    let at = |x: usize, z: usize| sh.map[z + 2].as_bytes()[x + 2] as char;
    assert_eq!(at(2, 2), 'R', "inside the hut: roofed");
    assert_eq!(at(15, 10), '^', "the wall");
    assert_eq!(at(20, 0), '.');

    let h = s
        .world_text_map(&args(json!({"min": [-2, -2], "max": [22, 18], "cell": 2, "mode": "height"})), &c)
        .unwrap();
    assert_eq!(h.mode, MapMode::Height);
    assert!(h.map.join("").contains('9'), "the hut roof is the highest band");
    assert!(h.map.join("").contains('0'));

    // Side view through the hut: roof, hollow inside, ground below.
    let side = s
        .world_text_map(
            &args(json!({"mode": "side", "axis": "x", "at": 2, "min": [-2, -2], "max": [8, 8], "cell": 0.25, "y": [-1, 4]})),
            &c,
        )
        .unwrap();
    println!("{}\n{}", side.map.join("\n"), side.axes);
    assert_eq!(side.origin, [-2.0, 4.0]);
    // Row for y in [2.0, 2.25) (row 7), column for x in [2, 2.25) (col 16): air inside.
    assert_eq!(side.map[7].as_bytes()[16] as char, '.');
    // y in [2.75, 3) is the roof: bark.
    let bark = side.legend.iter().find(|l| l.ends_with(" bark")).unwrap().chars().next().unwrap();
    assert_eq!(side.map[4].as_bytes()[16] as char, bark);
    // Below 0 is ground, solid.
    assert_ne!(side.map[18].as_bytes()[16] as char, '.');

    // Limits.
    assert!(
        s.world_text_map(&args(json!({"min": [0, 0], "max": [10, 10], "cell": 0.01})), &c)
            .is_err()
    );
    assert!(s.world_text_map(&args(json!({"min": [0, 0]})), &c).is_err());
    let big = s
        .world_text_map(&args(json!({"min": [-500, -500], "max": [500, 500]})), &c)
        .unwrap();
    assert!(big.cols <= 120 && big.rows <= 60);
}

#[test]
fn changes_since_an_entry() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    build(&mut s);
    // Entries: 1 hut, 2 wall, 3 pillar source, 4 undo of 3, 5 pillars.
    let ch = s
        .world_changes(&ChangesArgs {
            since: Some(2),
            ..Default::default()
        })
        .unwrap();
    println!("{}", serde_json::to_string_pretty(&ch).unwrap());
    assert_eq!(ch.last_seq, 5);
    assert_eq!(ch.total, 3);
    assert_eq!(ch.next_since, 5);
    let seqs: Vec<u64> = ch.entries.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4, 3]);
    assert_eq!(ch.entries[0].kind, "edit");
    assert_eq!(ch.entries[0].ops.get("stamp"), Some(&3));
    assert_eq!(ch.entries[0].prefabs, vec!["pillar"]);
    assert_eq!(ch.entries[1].kind, "undo");
    assert_eq!(ch.entries[1].target, Some(3));
    assert!(ch.entries[1].bounds.is_some());
    assert_eq!(ch.entries[2].active, Some(false));
    assert_eq!(ch.entries[2].materials, vec!["brick_red"]);
    assert_eq!(ch.by_author.len(), 1);
    assert_eq!(ch.by_author[0].author, "alice");
    assert_eq!((ch.by_author[0].edits, ch.by_author[0].steps), (2, 1));

    // The last two, one author only.
    let ch = s
        .world_changes(&ChangesArgs {
            last: Some(10),
            author: Some("bob".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(ch.total, 1);
    assert_eq!(ch.entries[0].label.as_deref(), Some("wall"));
    assert_eq!(ch.entries[0].materials, vec!["concrete"]);
    let b = ch.bounds.unwrap();
    assert_eq!((b.min[0], b.max[0]), (10.0, 20.0));

    // Nothing new.
    let ch = s
        .world_changes(&ChangesArgs {
            since: Some(5),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(ch.total, 0);
    assert!(ch.notes[0].contains("nothing changed"));
}

#[test]
fn untouched_terrain() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("t", "terrain", &json!({}), 7, "", true).unwrap();
    let c = Cancel::new(None);
    let t = std::time::Instant::now();
    let dg = s.world_describe(&DescribeArgs::default(), &c).unwrap();
    println!("describe: {:?}", t.elapsed());
    assert_eq!(dg.area.from, "spawn");
    assert!(dg.content.is_none());
    assert!(dg.ground.is_some());
    let notes = dg.notes.join("\n");
    assert!(notes.contains("no spawn entity"), "{notes}");
    assert!(notes.contains("no edits in effect"), "{notes}");
    let t = std::time::Instant::now();
    let m = s.world_text_map(&TextMapArgs::default(), &c).unwrap();
    println!("text map: {:?}\n{}", t.elapsed(), m.map.join("\n"));
    assert_eq!(m.map.len(), m.rows);
    assert!(m.map.iter().all(|r| r.chars().count() == m.cols));
    let side = s
        .world_text_map(
            &TextMapArgs {
                mode: Some(MapMode::Side),
                ..Default::default()
            },
            &c,
        )
        .unwrap();
    assert!(side.rows <= 60 && side.cols <= 120);
}
