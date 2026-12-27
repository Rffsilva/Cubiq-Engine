//! Server and clients in memory (no sockets), then over TCP.

use std::path::Path;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::client::{ClientCore, Controls, GameClient};
use voxel_net::core::{CoreAccess, GameRules, ServerCore};
use voxel_net::proto::{Action, ClientMsg};
use voxel_net::server::{GameServer, ServerConfig};
use voxel_sim::{DT, SimEvent};

fn project(root: &Path) -> (String, Vec<(String, Vec<u8>)>) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let place = |s: &mut Session, v: serde_json::Value| {
        s.entity_place(&serde_json::from_value(v).unwrap()).unwrap();
    };
    place(&mut s, json!({"kind": "spawn", "pos": [0, 0, 0]}));
    place(&mut s, json!({"kind": "spawn", "pos": [0, 0, 3]}));
    place(
        &mut s,
        json!({"kind": "trigger", "name": "goal", "pos": [6, 0, 0], "size": [1, 2, 2]}),
    );
    s.snapshot_files().unwrap()
}

/// Deliver everything queued, both ways, until quiet.
fn pump(core: &mut ServerCore, clients: &mut [(u64, &mut ClientCore)], now: f64) {
    for _ in 0..4 {
        for (id, c) in clients.iter_mut() {
            for m in c.take_out() {
                match m {
                    ClientMsg::Hello { version, name, .. } => {
                        if let Err(e) = core.connect(*id, version, &name, true) {
                            panic!("refused: {e}");
                        }
                    }
                    m => core.handle(*id, m),
                }
            }
        }
        for o in core.take_outgoing() {
            let c = clients.iter_mut().find(|(id, _)| *id == o.to).unwrap();
            c.1.receive(o.msg, o.blob, now).unwrap();
        }
    }
}

struct Goal {
    entered: Vec<String>,
}

impl GameRules for Goal {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        for e in events {
            if let SimEvent::TriggerEnter { trigger_name, entity, .. } = e {
                let who = core.sim.entities[entity].name.clone();
                self.entered.push(format!("{who}:{trigger_name}"));
                core.set_hud(*entity, Some("You reached the goal!".into()));
                core.broadcast("rules", &format!("{who} wins"));
            }
        }
    }
}

#[test]
fn two_players_in_memory() {
    let d = tempfile::tempdir().unwrap();
    let (world, files) = project(d.path());
    let mut core = ServerCore::new(&d.path().join("server"), &world, files, "test").unwrap();
    core.rules = Some(Box::new(Goal { entered: Vec::new() }));
    let mut a = ClientCore::new(&d.path().join("ca"), "ana");
    let mut b = ClientCore::new(&d.path().join("cb"), "ben");
    a.hello("");
    b.hello("");
    let mut now = 0.0;
    pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
    assert!(a.ready && b.ready);
    assert_ne!(a.entity, b.entity);

    // Ana walks +x into the goal; each client tick is one server tick.
    for _ in 0..60 {
        now += DT;
        a.update(
            DT,
            Controls {
                dir_xz: [1.0, 0.0],
                ..Default::default()
            },
        );
        b.update(DT, Controls::default());
        pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
        core.tick();
        pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
    }
    let server_pos = core.sim.entities[&voxel_sim::EntityId(a.entity)].pos;
    // Prediction uses the same controller on the same inputs: no error.
    assert!(
        (a.predicted.pos[0] - server_pos[0]).abs() < 1e-9,
        "{:?} vs {server_pos:?}",
        a.predicted.pos
    );
    assert_eq!(a.stats.corrections, 0);
    assert!(server_pos[0] > 6.0, "{server_pos:?}");
    assert_eq!(a.hud.as_deref(), Some("You reached the goal!"));
    assert!(b.messages.iter().any(|(_, t)| t == "ana wins"));
    // Ben sees Ana, close to where she is (interpolated a little behind).
    let seen = b.view(now);
    let ana = seen.iter().find(|e| e.id == a.entity).unwrap();
    assert!((ana.pos[0] - server_pos[0]).abs() < 1.0, "{ana:?}");

    // Ana digs; Ben's copy of the world gets the hole.
    let eye = a.eye();
    a.act(Action::Dig {
        at: [eye.x + 2.0, 0.0, eye.z],
        radius: 0.5,
    });
    pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
    core.tick();
    pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
    let p = [eye.x + 2.0, -0.2, eye.z];
    assert_eq!(b.session.voxel_get(&[p]).unwrap()[0].material_name, "air");
    // Out of reach is refused with a message.
    a.act(Action::Dig {
        at: [100.0, 0.0, 0.0],
        radius: 0.5,
    });
    pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
    assert!(a.messages.iter().any(|(_, t)| t == "too far away"));
}

#[test]
fn two_players_over_tcp() {
    let d = tempfile::tempdir().unwrap();
    let (world, files) = project(d.path());
    let core = ServerCore::new(&d.path().join("server"), &world, files, "tcp").unwrap();
    let mut server = GameServer::start(
        core,
        ServerConfig {
            bind: "127.0.0.1:0".into(),
            key: Some("k".into()),
        },
    )
    .unwrap();
    let addr = server.addr.to_string();
    let mut a = GameClient::connect(&addr, "ana", "k", &d.path().join("ca")).unwrap();
    let mut b = GameClient::connect(&addr, "ben", "k", &d.path().join("cb")).unwrap();
    let mut bad = GameClient::connect(&addr, "eve", "wrong", &d.path().join("ce")).unwrap();
    let t0 = std::time::Instant::now();
    let mut errs = Vec::new();
    let mut last = 0.0;
    while t0.elapsed().as_secs_f64() < 2.0 {
        let now = t0.elapsed().as_secs_f64();
        // As a game does: a busy machine sleeps longer than asked.
        let dt = now - last;
        last = now;
        a.core.update(
            dt,
            Controls {
                dir_xz: [0.0, 1.0],
                ..Default::default()
            },
        );
        b.core.update(dt, Controls::default());
        a.poll(now);
        b.poll(now);
        errs.extend(bad.poll(now));
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    assert!(a.core.ready && b.core.ready);
    assert!(errs.iter().any(|e| e.contains("wrong key")), "{errs:?}");
    // Ana walked about 2 s at 4.5 m/s along +z; Ben sees her moving.
    assert!(a.core.predicted.pos[2] > 5.0, "{:?}", a.core.predicted.pos);
    let seen = b.core.view(t0.elapsed().as_secs_f64());
    assert!(seen.iter().any(|e| e.id == a.core.entity && e.pos[2] > 3.0), "{seen:?}");
    assert!(a.core.stats.bytes_in > 0 && a.core.stats.bytes_out > 0);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let st = server.stats.lock().unwrap().clone();
    assert_eq!(st.players.len(), 2);
    server.stop();
}

#[test]
fn digging_out_a_pillar_drops_the_slab_as_debris() {
    let d = tempfile::tempdir().unwrap();
    let (world, files) = {
        let mut s = Session::new(SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
        s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
            .unwrap();
        let op = |v: serde_json::Value| -> voxel_api::EditOp { serde_json::from_value(v).unwrap() };
        s.edit(
            "me",
            &[
                op(json!({"op": "fill", "shape": {"kind": "box", "min": [3, 0, 0], "max": [3.5, 2, 0.5]}, "material": "rock"})),
                op(json!({"op": "fill", "shape": {"kind": "box", "min": [2.5, 2, -0.5], "max": [4, 2.25, 1]}, "material": "brick_red"})),
            ],
            None,
        )
        .unwrap();
        s.snapshot_files().unwrap()
    };
    let mut core = ServerCore::new(&d.path().join("server"), &world, files, "test").unwrap();
    let mut a = ClientCore::new(&d.path().join("ca"), "ana");
    a.hello("");
    let mut now = 0.0;
    pump(&mut core, &mut [(1, &mut a)], now);
    assert!(a.ready);
    // Cut the pillar through (within reach of the spawn).
    a.act(Action::Dig {
        at: [3.25, 1.0, 0.25],
        radius: 0.5,
    });
    let mut events = Vec::new();
    for _ in 0..240 {
        now += DT;
        a.update(DT, Controls::default());
        pump(&mut core, &mut [(1, &mut a)], now);
        core.tick();
        pump(&mut core, &mut [(1, &mut a)], now);
        events.extend(core.sim.entities.values().filter(|e| e.kind == "debris").map(|e| e.pos[1]));
    }
    let debris: Vec<_> = core.sim.entities.values().filter(|e| e.kind == "debris").collect();
    assert!(!debris.is_empty(), "the slab (and the pillar's top) broke off");
    let top = debris.iter().map(|e| e.pos[1]).fold(f64::MIN, f64::max);
    assert!(top < 1.6, "it fell: {top}");
    assert!(
        core.sim.entities.values().all(|e| e.body.as_ref().is_none_or(|b| b.sleeping)),
        "and came to rest"
    );
    // The slab left the world on the client too, and the client can draw it.
    assert!(!a.session.voxel_get(&[[3.75, 2.1, 0.75]]).unwrap()[0].solid);
    let seen = a.view(now);
    let d0 = seen.iter().find(|e| e.kind == "debris").expect("client sees the debris");
    assert!(d0.rot.is_some());
    let name = d0.model.clone().unwrap();
    assert!(a.session.prefab_object(&name).is_ok(), "model {name} arrived");
    // And heard it: the dig (on rock), the break and the landing.
    let heard: Vec<(String, Option<String>)> = a.sounds.iter().map(|s| (s.name.clone(), s.material.clone())).collect();
    assert!(heard.contains(&("dig".into(), Some("rock".into()))), "{heard:?}");
    assert!(heard.iter().any(|h| h.0 == "break"), "{heard:?}");
    assert!(heard.iter().any(|h| h.0 == "impact" && h.1.is_some()), "{heard:?}");
    // And saw it: rock dust where it dug, debris where the slab broke off.
    let seen: Vec<(String, Option<String>)> = a.effects.iter().map(|e| (e.name.clone(), e.material.clone())).collect();
    assert!(seen.contains(&("dust".into(), Some("rock".into()))), "{seen:?}");
    assert!(seen.iter().any(|e| e.0 == "debris"), "{seen:?}");
}

/// Rules that answer the primary action with a shot along the aim.
struct Shooter {
    actions: Vec<(String, [f64; 3])>,
    hits: Vec<Option<voxel_sim::EntityId>>,
}

impl GameRules for Shooter {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        for e in events {
            match e {
                SimEvent::Action { entity, which, aim, .. } => {
                    self.actions.push((which.name().to_string(), *aim));
                    if *which != voxel_sim::ActionKind::Primary {
                        continue;
                    }
                    let eye = core.sim.entities[entity].pos() + glam::DVec3::Y * 1.5;
                    core.sim.shoot(voxel_sim::projectile::Shot {
                        from: eye,
                        vel: glam::DVec3::from_array(*aim) * 12.0,
                        gravity: 6.0,
                        owner: Some(*entity),
                        ..Default::default()
                    });
                }
                SimEvent::ProjectileHit { target, .. } => self.hits.push(*target),
                _ => {}
            }
        }
    }
}

#[test]
fn actions_are_rate_limited_and_projectiles_fly_on_clients_without_updates() {
    use std::sync::{Arc, Mutex};
    struct Shared(Arc<Mutex<Shooter>>);
    impl GameRules for Shared {
        fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
            self.0.lock().unwrap().on_tick(core, events);
        }
    }
    let d = tempfile::tempdir().unwrap();
    let (world, files) = project(d.path());
    let mut core = ServerCore::new(&d.path().join("server"), &world, files, "test").unwrap();
    let rules = Arc::new(Mutex::new(Shooter {
        actions: Vec::new(),
        hits: Vec::new(),
    }));
    core.rules = Some(Box::new(Shared(rules.clone())));
    let mut a = ClientCore::new(&d.path().join("ca"), "ana");
    let mut b = ClientCore::new(&d.path().join("cb"), "ben");
    a.hello("");
    b.hello("");
    let mut now = 0.0;
    pump(&mut core, &mut [(1, &mut a), (2, &mut b)], now);
    let step = |core: &mut ServerCore, a: &mut ClientCore, b: &mut ClientCore, now: &mut f64| {
        *now += DT;
        a.update(DT, Controls::default());
        b.update(DT, Controls::default());
        pump(core, &mut [(1, &mut *a), (2, &mut *b)], *now);
        core.tick();
        pump(core, &mut [(1, &mut *a), (2, &mut *b)], *now);
    };
    for _ in 0..10 {
        step(&mut core, &mut a, &mut b, &mut now);
    }
    // Ana holds the button down: a press every tick for a second. Ten a
    // second get through. Her aim is sent as given; without one it is
    // where her character looks (+x).
    for i in 0..30 {
        let aim = (i > 0).then_some(glam::DVec3::new(1.0, 1.0, 0.0));
        a.press(voxel_sim::ActionKind::Primary, aim);
        a.press(voxel_sim::ActionKind::Interact, None);
        step(&mut core, &mut a, &mut b, &mut now);
    }
    {
        let r = rules.lock().unwrap();
        let primary: Vec<_> = r.actions.iter().filter(|x| x.0 == "primary").collect();
        assert_eq!(primary.len(), voxel_net::ACTIONS_PER_SECOND as usize, "{:?}", r.actions);
        assert_eq!(r.actions.iter().filter(|x| x.0 == "interact").count(), 10);
        assert_eq!(primary[0].1, [1.0, 0.0, 0.0]);
        let h = std::f64::consts::FRAC_1_SQRT_2;
        assert!(
            (primary[1].1[0] - h).abs() < 1e-3 && (primary[1].1[1] - h).abs() < 1e-3,
            "{:?}",
            primary[1]
        );
    }
    // Ben sees the projectiles arc through the air, though the server
    // never sends him a move for them.
    let shots = |c: &ClientCore, now: f64| -> Vec<voxel_net::proto::EntityView> {
        c.view(now).into_iter().filter(|e| e.kind == "projectile").collect()
    };
    let first = shots(&b, now);
    assert!(first.len() >= 5, "{}", first.len());
    for _ in 0..3 {
        step(&mut core, &mut a, &mut b, &mut now);
    }
    let later = shots(&b, now);
    let moved = later
        .iter()
        .filter_map(|l| Some((first.iter().find(|f| f.id == l.id)?, l)))
        .filter(|(f, l)| l.pos[0] > f.pos[0] + 0.5 && l.pitch < f.pitch)
        .count();
    assert!(moved >= 4, "they fly and tip over: {first:?} {later:?}");
    // What the client draws is where the server has it (the view runs
    // 0.1 s behind, so compare at the server's own time).
    let on_server: Vec<_> = core.sim.entities.values().filter(|e| e.projectile.is_some()).collect();
    assert!(!on_server.is_empty());
    for e in &on_server {
        let v = voxel_net::proto::EntityView::of(e).rounded();
        let (pos, _, _) = v.flight.as_ref().unwrap().at(v.pos, core.sim.tick as f64 * DT);
        let d = (glam::DVec3::from_array(pos) - e.pos()).length();
        assert!(d < 0.01, "client curve and server path agree: {d}");
    }
    // They come down on the ground and are gone everywhere.
    for _ in 0..120 {
        step(&mut core, &mut a, &mut b, &mut now);
    }
    assert_eq!(core.sim.projectile_count(), 0);
    assert!(shots(&b, now).is_empty() && shots(&a, now).is_empty());
    let r = rules.lock().unwrap();
    assert_eq!(r.hits.len(), 10);
    assert!(r.hits.iter().all(|t| t.is_none()), "all hit the ground: {:?}", r.hits);
}

/// The game's limit on players counts, and another engine version is told
/// what to do.
#[test]
fn full_servers_and_other_versions_say_so() {
    let d = tempfile::tempdir().unwrap();
    let (world, files) = project(d.path());
    let mut core = ServerCore::new(&d.path().join("server"), &world, files, "test").unwrap();
    core.limits.players = 1;
    let old = core.connect(1, voxel_net::VERSION - 1, "ana", true).unwrap_err();
    assert!(old.contains("same engine version"), "{old}");
    core.connect(1, voxel_net::VERSION, "ana", true).unwrap();
    let full = core.connect(2, voxel_net::VERSION, "ben", true).unwrap_err();
    assert!(full.contains("full (1 players)"), "{full}");
    core.limits.players = 100;
    core.connect(2, voxel_net::VERSION, "ben", true).unwrap();
}

/// Dev team issue #163: on the project's own computer neither the server's
/// copy nor the player's holds the project's models and prefabs; both read
/// them in place, and someone who joins from elsewhere still gets them.
#[test]
fn a_game_at_home_copies_no_models() {
    let d = tempfile::tempdir().unwrap();
    let _ = project(d.path());
    let root = d.path().join("g");
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_open("g").unwrap();
    s.world_open("lvl").unwrap();
    s.prefab_from_region(
        "tile",
        [0.0, -0.5, 0.0],
        [1.0, 0.0, 1.0],
        "",
        true,
        false,
        &voxel_api::Cancel::default(),
    )
    .unwrap();
    let (world, files) = s.snapshot_files_here().unwrap();
    let is_model = |p: &str| p.starts_with("assets/models/") || p.starts_with("assets/prefabs/");
    assert!(!files.iter().any(|f| is_model(&f.0)));

    let server = d.path().join("server");
    let mut core = ServerCore::with_library(&server, &world, files, "test", Some(&root)).unwrap();
    core.at_home = Some("ana".into());
    let mut a = ClientCore::new(&d.path().join("ca"), "ana");
    a.session.set_library(Some(root.clone()));
    let mut b = ClientCore::new(&d.path().join("cb"), "ben");
    a.hello("");
    b.hello("");
    pump(&mut core, &mut [(1, &mut a), (2, &mut b)], 0.0);
    assert!(a.ready && b.ready);

    let (hash, model, _) = s.prefab_object("tile").unwrap();
    for (who, session) in [("server", &core.session), ("ana", &a.session), ("ben", &b.session)] {
        let (h, m, _) = session.prefab_object("tile").unwrap();
        assert_eq!((&h, m.size()), (&hash, model.size()), "{who}");
        assert!(session.model_hashes().unwrap().contains(&hash), "{who}");
    }
    let file = |copy: &str| d.path().join(copy).join("assets/prefabs/tile.toml").exists();
    assert!(!file("server") && !file("ca"), "read in place");
    assert!(file("cb"), "sent to who joins from elsewhere");
}
