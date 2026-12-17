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
    while t0.elapsed().as_secs_f64() < 2.0 {
        let now = t0.elapsed().as_secs_f64();
        a.core.update(
            1.0 / 60.0,
            Controls {
                dir_xz: [0.0, 1.0],
                ..Default::default()
            },
        );
        b.core.update(1.0 / 60.0, Controls::default());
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
