//! Every game template, stamped into a fresh project and run on a real
//! game server core with a player.

use std::path::Path;

use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::ScriptRules;
use voxel_sim::EntityId;

/// Script time allowed per tick here. These tests are about what the
/// scripts do; with the game's 50 ms (wall clock) a busy test machine
/// now and then stopped an innocent script as "an endless loop". The
/// limit itself is tested in scripts.rs.
const PATIENT: std::time::Duration = std::time::Duration::from_secs(20);

fn project(dir: &Path) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.join("src")),
    });
    std::fs::create_dir_all(dir.join("src")).unwrap();
    s.project_create("g", None, "").unwrap();
    s
}

/// A server running the session's open world with the project's scripts,
/// as the game and the playtest tools start it, and one player.
fn serve(s: &Session, dir: &Path, game: &str) -> ServerCore {
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join(game), &world, files, "test").unwrap();
    let root = s.project_root().unwrap();
    let problems = voxel_script::check(&voxel_script::load_dir(&root).unwrap());
    assert!(problems.is_empty(), "{problems:?}");
    core.rules = Some(Box::new(ScriptRules::from_project(&root).unwrap().with_tick_budget(PATIENT)));
    core.connect(1, VERSION, "ann", true).unwrap();
    core
}

/// Run ticks; script errors fail the test. Returns the messages players got.
fn run(core: &mut ServerCore, ticks: u32) -> Vec<String> {
    let mut said = Vec::new();
    for _ in 0..ticks {
        core.tick();
        for l in core.log.drain(..) {
            if let LogLine::Error(e) = l {
                panic!("script error: {e}");
            }
        }
        for o in core.take_outgoing() {
            if let voxel_net::proto::ServerMsg::Message { text, from } = o.msg
                && from == "game"
            {
                said.push(text);
            }
        }
    }
    said
}

fn player(core: &ServerCore) -> EntityId {
    core.clients[&1].entity
}

fn teleport(core: &mut ServerCore, to: [f64; 3]) {
    let p = player(core);
    let e = core.sim.entities.get_mut(&p).unwrap();
    e.pos = to;
    let c = e.character.as_mut().unwrap();
    c.pos = to;
    c.vel = [0.0; 3];
}

fn value(core: &ServerCore, key: &str) -> Value {
    core.clients[&1].ui.values.get(key).cloned().unwrap_or(Value::Null)
}

fn prop(core: &ServerCore, key: &str) -> Value {
    core.sim.entities[&player(core)].props.get(key).cloned().unwrap_or(Value::Null)
}

#[test]
fn every_template_runs_without_script_errors() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    // All the games in one project: each script only acts in its own world.
    let names: Vec<String> = s.template_list().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["coin_hunt", "race", "arena_survival", "parkour", "village"]);
    for name in &names {
        s.template_apply(name, &format!("{name}-world").replace('_', "-"), &Value::Null)
            .unwrap();
    }
    for name in &names {
        s.world_open(&format!("{name}-world").replace('_', "-")).unwrap();
        let mut core = serve(&s, dir.path(), name);
        let said = run(&mut core, 120);
        assert_eq!(core.clients[&1].ui.screen.as_deref(), Some(format!("{name}_hud").as_str()));
        assert_eq!(said.len(), 1, "one welcome message, from this world's game only: {said:?}");
        assert!(value(&core, "info").is_string(), "{name}: {:?}", core.clients[&1].ui.values);
        assert!(core.clients[&1].hud.is_none(), "{name}: with a screen there is no text line");
    }
}

#[test]
fn coin_hunt_counts_coins_and_starts_a_new_round() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    s.template_apply("coin_hunt", "lvl", &json!({"coins": 3, "size": 20, "time": 20, "intro": false}))
        .unwrap();
    let mut core = serve(&s, dir.path(), "game");
    run(&mut core, 110);
    assert_eq!(value(&core, "state"), json!("playing"));
    assert_eq!(value(&core, "info"), json!("3 coins to find"));
    assert!(value(&core, "time").is_string());
    let coins = |core: &ServerCore| -> Vec<[f64; 3]> { core.sim.entities.values().filter(|e| e.kind == "coin").map(|e| e.pos).collect() };
    let all = coins(&core);
    assert_eq!(all.len(), 3);
    for (i, c) in all.iter().enumerate() {
        teleport(&mut core, [c[0], c[1] - 0.5, c[2]]);
        run(&mut core, 4);
        assert_eq!(prop(&core, "score"), json!(i + 1));
    }
    assert_eq!(value(&core, "state"), json!("ended"));
    assert_eq!(value(&core, "message"), json!("ann wins with 3 coins!"));
    assert_eq!(value(&core, "ended"), json!(true));
    assert!(coins(&core).is_empty());
    // The "Play again" button starts the next round at once.
    core.handle(
        1,
        voxel_net::proto::ClientMsg::UiClick {
            element: "kit_restart".into(),
            right: false,
            shift: false,
        },
    );
    run(&mut core, 5);
    assert_eq!(value(&core, "state"), json!("countdown"));
    assert_eq!(coins(&core).len(), 3, "the coins are back");
    assert_eq!(prop(&core, "score"), json!(0));
    assert_eq!(value(&core, "round"), json!(2));
}

#[test]
fn race_times_a_run_through_the_gates() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    s.template_apply("race", "lvl", &json!({"length": 30, "gates": 2, "intro": false}))
        .unwrap();
    let marks: Vec<[f64; 3]> = ["start", "gate_1", "gate_2", "finish"]
        .iter()
        .map(|n| s.entity_list().unwrap().into_iter().find(|e| e.name == *n).unwrap().pos)
        .collect();
    let mut core = serve(&s, dir.path(), "game");
    run(&mut core, 10);
    let mut said = Vec::new();
    for m in &marks {
        teleport(&mut core, [m[0], 0.0, m[2]]);
        said.extend(run(&mut core, 15));
    }
    assert!(said.iter().any(|t| t.starts_with("ann finished in 0:01.5")), "{said:?}");
    assert_eq!(value(&core, "best"), json!("0:01.5"));
    assert_eq!(value(&core, "top"), json!("ann 0:01.5"));
    run(&mut core, 120);
    let pos = core.sim.entities[&player(&core)].pos;
    assert!(pos[0].abs() < 1.0, "put back at the start after finishing: {pos:?}");
}

#[test]
fn arena_survival_sends_waves_of_enemies_that_hurt() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    s.template_apply("arena_survival", "lvl", &json!({"size": 20, "waves": 2, "intro": false}))
        .unwrap();
    let rules = s.entity_list().unwrap().into_iter().find(|e| e.name == "arena_survival").unwrap();
    let mut props = rules.props.clone();
    props.insert("wave_time".into(), json!(8));
    props.insert("rest".into(), json!(1));
    props.insert("enemy_damage".into(), json!(2));
    s.entity_update(&voxel_api::session::entities::EntityUpdate {
        id: rules.id,
        props: Some(props),
        ..Default::default()
    })
    .unwrap();
    let mut core = serve(&s, dir.path(), "game");
    run(&mut core, 80);
    assert_eq!(
        core.sim.entities.values().filter(|e| e.kind == "enemy").count(),
        0,
        "nothing before the first wave"
    );
    assert_eq!(value(&core, "health"), json!(100));
    run(&mut core, 130);
    assert_eq!(value(&core, "info"), json!("Wave 1 of 2"));
    let enemies = core.sim.entities.values().filter(|e| e.kind == "enemy").count();
    assert_eq!(enemies, 3, "wave 1 has three enemies at once");
    run(&mut core, 130);
    let hp = value(&core, "health").as_f64().unwrap();
    assert!(hp < 100.0, "the enemies reached the player: {hp}");
    // Wave 1 ends (enemies gone, 10 points for surviving), wave 2 is bigger.
    run(&mut core, 150);
    assert_eq!(value(&core, "info"), json!("Wave 2 of 2"));
    assert!(prop(&core, "score").as_f64().unwrap() >= 10.0, "{:?}", prop(&core, "score"));
    let enemies = core.sim.entities.values().filter(|e| e.kind == "enemy").count();
    assert_eq!(enemies, 5);
}

#[test]
fn parkour_catches_falls_and_keeps_checkpoints() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    let made = s
        .template_apply(
            "parkour",
            "lvl",
            &json!({"platforms": 6, "moving": 1, "checkpoint_every": 2, "intro": false}),
        )
        .unwrap();
    let list = s.entity_list().unwrap();
    let find = |n: &str| list.iter().find(|e| e.name == n).unwrap_or_else(|| panic!("no {n}")).pos;
    let (start, cp, finish) = (find("start"), find("checkpoint_2"), find("finish"));
    let mut core = serve(&s, dir.path(), "game");
    run(&mut core, 20);
    let p = player(&core);
    let at = core.sim.entities[&p].pos;
    assert!((at[1] - made.start[1]).abs() < 0.05, "standing on the start platform: {at:?}");
    // Step off the edge: caught below, back at the start.
    teleport(&mut core, [start[0] + 6.0, start[1] + 2.0, start[2] + 30.0]);
    run(&mut core, 60);
    let at = core.sim.entities[&p].pos;
    assert!(
        (at[0] - made.start[0]).abs() < 0.1 && (at[1] - made.start[1]).abs() < 0.2,
        "back at the start: {at:?}"
    );
    // Cross the start line, reach a flag, fall again: back at the flag.
    teleport(&mut core, start);
    run(&mut core, 5);
    assert_eq!(value(&core, "falls"), json!(0));
    teleport(&mut core, [cp[0], cp[1] + 0.1, cp[2]]);
    run(&mut core, 5);
    assert_eq!(value(&core, "message"), json!("Checkpoint!"));
    teleport(&mut core, [cp[0], cp[1] - 5.0, cp[2] + 40.0]);
    run(&mut core, 40);
    let at = core.sim.entities[&p].pos;
    assert!(
        (at[0] - cp[0]).abs() < 0.1 && (at[1] - cp[1]).abs() < 0.2,
        "back at the flag: {at:?}"
    );
    assert_eq!(value(&core, "falls"), json!(1));
    // The moving platform is solid and moves.
    let mover = core.sim.entities.values().find(|e| e.kind == "platform").unwrap();
    let (mover_id, m0) = (mover.id, mover.pos);
    teleport(&mut core, [m0[0], m0[1] + 0.6, m0[2]]);
    let mut far: f64 = 0.0;
    for _ in 0..90 {
        run(&mut core, 1);
        let m = core.sim.entities[&mover_id].pos;
        far = far.max((m[0] - m0[0]).hypot(m[2] - m0[2]));
    }
    let m1 = core.sim.entities[&mover_id].pos;
    let rider = core.sim.entities[&p].pos;
    assert!(far > 2.0, "it moved: {far} m from {m0:?}");
    assert!(
        (rider[0] - m1[0]).abs() < 0.3 && (rider[2] - m1[2]).abs() < 0.3 && (rider[1] - m1[1] - 0.5).abs() < 0.1,
        "riding it: {rider:?} on {m1:?}"
    );
    // Reach the goal.
    teleport(&mut core, [finish[0], finish[1] + 0.1, finish[2]]);
    let said = run(&mut core, 10);
    assert!(
        said.iter()
            .any(|t| t.starts_with("ann reached the top in") && t.ends_with("with 1 fall")),
        "{said:?}"
    );
    assert!(value(&core, "best").is_string());
}

/// A simple player: walk at the next platform and jump at the edge.
#[test]
fn parkour_courses_can_be_jumped_from_start_to_goal() {
    for seed in [1, 2, 3, 4, 5] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = project(dir.path());
        let opts = json!({"platforms": 9, "moving": 0, "checkpoint_every": 1, "intro": false, "seed": seed});
        s.template_apply("parkour", "lvl", &opts).unwrap();
        let list = s.entity_list().unwrap();
        let mut stops: Vec<[f64; 3]> = (1..9)
            .map(|n| list.iter().find(|e| e.name == format!("checkpoint_{n}")).unwrap().pos)
            .collect();
        stops.push(list.iter().find(|e| e.name == "finish").unwrap().pos);
        let mut core = serve(&s, dir.path(), "game");
        run(&mut core, 15);
        let p = player(&core);
        let (mut next, mut seq, mut said) = (0, 0, Vec::new());
        for _ in 0..30 * 60 {
            let e = &core.sim.entities[&p];
            let c = e.character.unwrap();
            let to = stops[next];
            let (dx, dz) = (to[0] - c.pos[0], to[2] - c.pos[2]);
            let d = dx.hypot(dz);
            if d < 0.5 && c.on_ground && (c.pos[1] - to[1]).abs() < 0.1 {
                next += 1;
                if next == stops.len() {
                    break;
                }
                continue;
            }
            let wish = [dx / d.max(1e-6), dz / d.max(1e-6)];
            let ahead = [c.pos[0] + wish[0] * 0.45, c.pos[1] - 0.2, c.pos[2] + wish[1] * 0.45];
            let edge = !core.session.voxel_get(&[ahead]).unwrap()[0].solid;
            seq += 1;
            let input = voxel_sim::Input::new(seq, wish, 0.0, 0.0, edge && c.on_ground, false);
            core.handle(1, voxel_net::proto::ClientMsg::Input(input));
            said.extend(run(&mut core, 1));
        }
        assert_eq!(next, stops.len(), "seed {seed}: stopped before platform {}", next + 1);
        assert_eq!(value(&core, "falls"), json!(0), "seed {seed}");
        assert!(said.iter().any(|t| t.contains("reached the top")), "seed {seed}: {said:?}");
    }
}

/// Live QA saw "Wave 1 cleared" and 10 points 8 s after joining, with no
/// fighting at all: the wave of a player who had left was still running
/// (its timers were never stopped), and ended on the newcomer.
#[test]
fn arena_survival_starts_again_for_whoever_joins_an_empty_arena() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    // Harmless enemies: this is about the waves, not the fight.
    s.template_apply("arena_survival", "lvl", &json!({"size": 20, "intro": false}))
        .unwrap();
    let rules = s.entity_list().unwrap().into_iter().find(|e| e.name == "arena_survival").unwrap();
    let mut props = rules.props.clone();
    props.insert("enemy_damage".into(), json!(0));
    s.entity_update(&voxel_api::session::entities::EntityUpdate {
        id: rules.id,
        props: Some(props),
        ..Default::default()
    })
    .unwrap();
    let mut core = serve(&s, dir.path(), "game");
    // Ann's wave 1 starts after 3 s and would end at 28 s. She leaves at 18 s.
    run(&mut core, 18 * 30);
    assert_eq!(value(&core, "info"), json!("Wave 1 of 5"));
    assert_eq!(core.sim.entities.values().filter(|e| e.kind == "enemy").count(), 3);
    core.disconnect(1);
    run(&mut core, 30);
    assert_eq!(
        core.sim.entities.values().filter(|e| e.kind == "enemy").count(),
        0,
        "an empty arena is put back"
    );
    // She is back at 20 s, and walks about for 12 s.
    core.connect(1, VERSION, "ann", true).unwrap();
    let said = run(&mut core, 2 * 30);
    assert!(!said.iter().any(|m| m.contains("cleared")), "{said:?}");
    assert_eq!(value(&core, "info"), json!("Get ready!"));
    run(&mut core, 10 * 30);
    // No wave was "cleared" for her, and there are no points for nothing.
    assert_eq!(
        value(&core, "info"),
        json!("Wave 1 of 5"),
        "her own wave 1, started 3 s after she came"
    );
    assert_ne!(value(&core, "message").as_str().map(|m| m.contains("cleared")), Some(true));
    assert_eq!(prop(&core, "score").as_f64().unwrap_or(0.0), 0.0);
    // Her wave lasts its 25 s: it ends 28 s after she joined, not before.
    run(&mut core, 14 * 30);
    assert_eq!(prop(&core, "score").as_f64().unwrap_or(0.0), 0.0, "26 s in: still wave 1");
    run(&mut core, 3 * 30);
    assert_eq!(value(&core, "message"), json!("Wave 1 cleared! Next wave in 6 seconds."));
    assert_eq!(prop(&core, "score"), json!(10));
}

#[test]
fn village_wolves_fall_to_the_smiths_sword_and_the_quest_pays() {
    use voxel_net::proto::ClientMsg;
    let dir = tempfile::tempdir().unwrap();
    let mut s = project(dir.path());
    s.template_apply("village", "home", &json!({"intro": false, "wolves": 2})).unwrap();
    let mut core = serve(&s, dir.path(), "game");
    run(&mut core, 10);
    let data = |core: &ServerCore, key: &str| core.clients[&1].data.data.get(key).cloned().unwrap_or(Value::Null);
    let smith = core.sim.entities.values().find(|e| e.name == "smith").unwrap().pos;
    let talk = |core: &mut ServerCore, answers: usize| {
        teleport(core, [smith[0] - 1.2, smith[1], smith[2] - 0.8]);
        run(core, 2);
        core.handle(
            1,
            ClientMsg::Act {
                which: voxel_sim::ActionKind::Interact,
                aim: [1.0, 0.0, 0.0],
                from: None,
            },
        );
        run(core, 3);
        for _ in 0..answers {
            let node = core.clients[&1].talk.as_ref().expect("talking to the smith").view.node.clone();
            core.handle(1, ClientMsg::DialogueChoose { node, index: 0 });
            run(core, 3);
        }
        assert!(core.clients[&1].talk.is_none());
        run(core, 10);
    };
    // "Do you have a weapon for me?", "Thank you.": the sword and the quest.
    talk(&mut core, 2);
    assert_eq!(data(&core, "quest_village_wolves"), "active");
    assert_eq!(core.clients[&1].data.count("sword"), 1);
    assert_eq!(value(&core, "weapon"), "sword");
    assert_eq!(
        value(&core, "quest"),
        "Wolves on the road: Drive off the wolves east of the village (0/2)"
    );

    // Fight: stand next to the nearest wolf and swing until none is left.
    let mut swings = 0;
    loop {
        let me = core.sim.entities[&player(&core)].pos;
        let wolf = core
            .sim
            .entities
            .values()
            .filter(|e| e.kind == "wolf")
            .map(|e| e.pos)
            .min_by(|a, b| (a[0] - me[0]).hypot(a[2] - me[2]).total_cmp(&(b[0] - me[0]).hypot(b[2] - me[2])));
        let Some(w) = wolf else { break };
        assert!(swings < 80, "the wolves are still there after {swings} swings");
        teleport(&mut core, [w[0] - 1.4, w[1] + 0.05, w[2]]);
        core.handle(
            1,
            ClientMsg::Act {
                which: voxel_sim::ActionKind::Primary,
                aim: [1.0, 0.0, 0.0],
                from: None,
            },
        );
        run(&mut core, 14);
        swings += 1;
    }
    run(&mut core, 10);
    assert_eq!(data(&core, "quest_village_wolves_step"), 2, "both wolves counted for the player");
    assert_eq!(data(&core, "quest_village_wolves_report"), true);
    // "The wolves are gone.", "Continue": talking to the smith ends the quest.
    talk(&mut core, 2);
    assert_eq!(data(&core, "quest_village_wolves"), "done");
    assert_eq!(data(&core, "village_hero"), true);
    assert_eq!(core.clients[&1].data.count("coin"), 20);
    assert_eq!(value(&core, "score"), 30, "5 for each wolf and 20 for the quest");
}
