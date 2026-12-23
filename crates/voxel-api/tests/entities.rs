//! Level entities: place, update, delete, validation, simulation on a world.

use serde_json::json;
use voxel_api::session::entities::{EntityPlace, EntityUpdate};
use voxel_api::{ErrorCode, Event, Session, SessionConfig};
use voxel_sim::{Input, Sim, SimEvent};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn place(v: serde_json::Value) -> EntityPlace {
    serde_json::from_value(v).unwrap()
}

#[test]
fn place_update_delete_and_validate() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    s.subscribe(tx);

    let a = s.entity_place(&place(json!({"kind": "spawn", "pos": [0, 0, 0]}))).unwrap();
    let b = s
        .entity_place(&place(
            json!({"kind": "trigger", "name": "goal", "pos": [5, 0, 0], "size": [2, 2, 4]}),
        ))
        .unwrap();
    let c = s.entity_place(&place(json!({"kind": "trigger", "pos": [9, 0, 0]}))).unwrap();
    assert_eq!((a.id, b.id, c.id), (1, 2, 3));
    assert_eq!(c.size, Some([2.0, 2.0, 2.0]));
    assert!(rx.try_iter().any(|e| matches!(e, Event::EntitiesChanged { .. })));

    let mut s2 = |v| s.entity_place(&place(v)).unwrap_err().code;
    assert_eq!(s2(json!({"kind": "Bad", "pos": [0, 0, 0]})), ErrorCode::InvalidArgument);
    assert_eq!(s2(json!({"kind": "player", "pos": [0, 0, 0]})), ErrorCode::InvalidArgument);
    assert_eq!(s2(json!({"kind": "prop", "model": "nope", "pos": [0, 0, 0]})), ErrorCode::NotFound);
    assert_eq!(
        s2(json!({"kind": "coin", "name": "goal", "pos": [0, 0, 0]})),
        ErrorCode::AlreadyExists
    );
    assert_eq!(s2(json!({"kind": "coin", "pos": [0, 1e9, 0]})), ErrorCode::InvalidArgument);

    let u = s
        .entity_update(&EntityUpdate {
            id: 3,
            name: Some("bonus".into()),
            props: Some([("points".to_string(), json!(10))].into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(u.name, "bonus");
    s.entity_delete(1).unwrap();
    assert_eq!(s.entity_delete(1).unwrap_err().code, ErrorCode::NotFound);
    let list = s.entity_list().unwrap();
    assert_eq!(list.iter().map(|e| e.id).collect::<Vec<_>>(), vec![2, 3]);
    // New ids never reuse a deleted one below the highest.
    assert_eq!(s.entity_place(&place(json!({"kind": "spawn", "pos": [1, 0, 1]}))).unwrap().id, 4);

    // Saved with the world.
    s.close();
    let mut s = session(d.path());
    s.project_open("g").unwrap();
    s.world_open("lvl").unwrap();
    assert_eq!(s.entity_list().unwrap().len(), 3);
}

#[test]
fn players_walk_on_the_world_and_hit_triggers() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 2}), 1, "", true).unwrap();
    // A wall at x = 8 .. 9 m.
    s.edit(
        "t",
        &serde_json::from_value::<Vec<voxel_api::EditOp>>(json!([
            {"op": "fill", "shape": {"kind": "box", "min": [8, 2, -5], "max": [9, 5, 5]}, "material": "rock"}
        ]))
        .unwrap(),
        None,
    )
    .unwrap();
    s.entity_place(&place(json!({"kind": "spawn", "pos": [0, 2, 0]}))).unwrap();
    s.entity_place(&place(
        json!({"kind": "trigger", "name": "goal", "pos": [5, 2, 0], "size": [1, 2, 4]}),
    ))
    .unwrap();
    let mut w = s.sim_world().unwrap();
    let mut sim = Sim::new(&s.entity_list().unwrap(), glam::DVec3::ZERO);
    let (p, e, _) = sim.join("ana", &mut w);
    let mut events = Vec::new();
    for i in 1..=90 {
        sim.push_input(p, Input::new(i, [1.0, 0.0], 0.0, 0.0, false, false));
        events.extend(sim.step(&mut w));
    }
    let pos = sim.entities[&e].pos;
    // Stood on the ground at 2 m and stopped against the wall.
    assert!((pos[1] - 2.0).abs() < 0.01, "{pos:?}");
    assert!((pos[0] - 7.7).abs() < 0.01, "{pos:?}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SimEvent::TriggerEnter { trigger_name, .. } if trigger_name == "goal"))
    );
}

/// The collision world remembers every brick it looked at: far apart, after
/// others took its place in the small cache, and until told of a change.
#[test]
fn the_sim_world_remembers_and_forgets() {
    use voxel_sim::VoxelWorld;
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let mut w = s.sim_world().unwrap();
    let vs = w.voxel_size();
    let voxel = |p: [f64; 3]| (glam::DVec3::from_array(p) / vs).floor().as_ivec3();
    let look = |w: &mut voxel_api::session::entities::SimWorld| {
        let mut out = Vec::new();
        // Steps of 16 m share a place in the small cache.
        for x in (-160..=160).step_by(8) {
            for y in [-1.0, 0.0, 1.0] {
                out.push(w.solid(voxel([x as f64 + 0.03, y + 0.03, 0.03])));
            }
        }
        out
    };
    let before = look(&mut w);
    assert_eq!(before, [true, false, false].repeat(41));
    assert_eq!(look(&mut w), before);
    let mut change = |op: &str, y: f64| {
        let ops = json!([{"op": op, "shape": {"kind": "box", "min": [-1, y, -1], "max": [1, y + 1.0, 1]}, "material": "rock"}]);
        let mut ops: Vec<serde_json::Value> = serde_json::from_value(ops).unwrap();
        if op == "carve" {
            ops[0].as_object_mut().unwrap().remove("material");
        }
        s.edit("t", &serde_json::from_value::<Vec<voxel_api::EditOp>>(json!(ops)).unwrap(), None)
            .unwrap();
        (glam::DVec3::new(-1.0, y, -1.0), glam::DVec3::new(1.0, y + 1.0, 1.0))
    };
    // Again and again, so freed places are used again.
    for _ in 0..3 {
        let (lo, hi) = change("fill", 1.0);
        w.forget(lo, hi);
        let mut want = before.clone();
        want[20 * 3 + 2] = true;
        assert_eq!(look(&mut w), want);
        let (lo, hi) = change("carve", 1.0);
        w.forget(lo, hi);
        assert_eq!(look(&mut w), before);
    }
}
