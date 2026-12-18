//! A client riding a moving platform, and the facing a spawn point gives.
//! The network is simulated with a delay each way, so the client really
//! predicts ahead of what it has heard.

use std::collections::VecDeque;
use std::path::Path;

use glam::DVec3;
use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::client::{ClientCore, Controls};
use voxel_net::core::{CoreAccess, GameRules, Outgoing, ServerCore};
use voxel_net::proto::ClientMsg;
use voxel_sim::{DT, EntityId, SimEvent};

const HOME: DVec3 = DVec3::new(0.0, 0.0, 0.0);
const FAR: DVec3 = DVec3::new(6.0, 2.0, 3.0);

fn project(root: &Path) -> (String, Vec<(String, Vec<u8>)>) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let place = |s: &mut Session, v: serde_json::Value| {
        s.entity_place(&serde_json::from_value(v).unwrap()).unwrap();
    };
    // The player appears above the platform, facing +z.
    place(&mut s, json!({"kind": "spawn", "pos": [0, 1, 0], "yaw": 90}));
    place(
        &mut s,
        json!({"kind": "platform", "name": "lift", "pos": HOME.to_array(), "size": [3, 0.5, 3]}),
    );
    s.snapshot_files().unwrap()
}

/// Moves the platform the way kit/platform does: straight to a point at
/// a fixed speed, a rest there, then back.
struct Mover {
    id: EntityId,
    to_far: bool,
    rest: u32,
}

impl GameRules for Mover {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, _: &[SimEvent]) {
        if self.rest > 0 {
            self.rest -= 1;
            return;
        }
        let e = core.sim.entities.get_mut(&self.id).unwrap();
        let to = if self.to_far { FAR } else { HOME };
        let (left, step) = (to - e.pos(), 2.0 * DT);
        if left.length() <= step {
            e.pos = to.to_array();
            self.to_far = !self.to_far;
            self.rest = 30;
        } else {
            e.pos = (e.pos() + left.normalize() * step).to_array();
        }
    }
}

/// A server and one client with `delay` ticks of network each way.
struct Net {
    core: ServerCore,
    client: ClientCore,
    up: VecDeque<(u64, ClientMsg)>,
    down: VecDeque<(u64, Outgoing)>,
    delay: u64,
    tick: u64,
}

impl Net {
    fn deliver(&mut self) {
        for m in self.client.take_out() {
            self.up.push_back((self.tick + self.delay, m));
        }
        while self.up.front().is_some_and(|(t, _)| *t <= self.tick) {
            match self.up.pop_front().unwrap().1 {
                ClientMsg::Hello { version, name, .. } => self.core.connect(1, version, &name, true).unwrap(),
                m => self.core.handle(1, m),
            }
        }
        for o in self.core.take_outgoing() {
            self.down.push_back((self.tick + self.delay, o));
        }
        let now = self.tick as f64 * DT;
        while self.down.front().is_some_and(|(t, _)| *t <= self.tick) {
            let o = self.down.pop_front().unwrap().1;
            self.client.receive(o.msg, o.blob, now).unwrap();
        }
    }

    /// One tick of the client and of the server.
    fn step(&mut self, c: Controls) {
        self.tick += 1;
        self.client.update(DT, c);
        self.deliver();
        self.core.tick();
        self.deliver();
    }
}

fn start(delay: u64) -> (tempfile::TempDir, Net) {
    let d = tempfile::tempdir().unwrap();
    let (world, files) = project(d.path());
    let mut core = ServerCore::new(&d.path().join("server"), &world, files, "test").unwrap();
    let id = *core.sim.entities.iter().find(|(_, e)| e.kind == "platform").unwrap().0;
    core.rules = Some(Box::new(Mover {
        id,
        to_far: true,
        rest: 45,
    }));
    let mut client = ClientCore::new(&d.path().join("client"), "ana");
    client.hello("");
    let mut net = Net {
        core,
        client,
        up: VecDeque::new(),
        down: VecDeque::new(),
        delay,
        tick: 0,
    };
    for _ in 0..(4 * delay + 4) {
        net.tick += 1;
        net.deliver();
    }
    assert!(net.client.ready);
    (d, net)
}

/// Ride for 10 s, strolling about on the platform: returns the number of
/// corrections, the largest one (metres), and how many times the
/// platform started or stopped.
fn ride(delay: u64) -> (u64, f64, u32) {
    let (_d, mut net) = start(delay);
    let (mut worst, mut seen, mut changes, mut last_step) = (0.0f64, 0, 0, DVec3::ZERO);
    let mut last_pos = HOME;
    for t in 0..300u32 {
        // A slow circle, so the walking itself is predicted on the move.
        let a = t as f64 * 0.05;
        let stroll = matches!(t % 90, 20..50);
        net.step(Controls {
            dir_xz: if stroll { [a.cos() * 0.3, a.sin() * 0.3] } else { [0.0, 0.0] },
            yaw_deg: 90.0,
            ..Default::default()
        });
        if net.client.stats.corrections != seen {
            seen = net.client.stats.corrections;
            worst = worst.max(net.client.stats.last_correction_m);
        }
        let plat = net.core.sim.entities.values().find(|e| e.kind == "platform").unwrap().pos();
        let step = plat - last_pos;
        if (step - last_step).length() > 1e-9 {
            changes += 1;
        }
        (last_pos, last_step) = (plat, step);
        // The rider is on it all the time, on the server...
        let me = net.core.sim.entities[&EntityId(net.client.entity)].pos();
        if t > 30 {
            assert!((me.y - (plat.y + 0.5)).abs() < 0.11, "tick {t}: rider {me:?}, platform {plat:?}");
            assert!(
                (me.x - plat.x).abs() < 1.5 && (me.z - plat.z).abs() < 1.5,
                "tick {t}: {me:?} {plat:?}"
            );
            // ...and where the client draws them and the platform.
            let now = net.tick as f64 * DT;
            let drawn = net.client.view(now).into_iter().find(|e| e.kind == "platform").unwrap();
            let feet = net.client.feet();
            assert!(
                (feet.y - (drawn.pos[1] + 0.5)).abs() < 0.25,
                "tick {t}: drawn feet {feet:?} on {:?}",
                drawn.pos
            );
        }
    }
    assert!(changes >= 4, "the platform travelled and rested: {changes}");
    (net.client.stats.corrections, worst, changes)
}

#[test]
fn riding_a_platform_is_predicted_without_corrections() {
    // No delay: the only surprises are arrivals between two updates.
    let (n, worst, changes) = ride(0);
    println!("no delay: {n} corrections (worst {worst:.3} m) over {changes} starts and stops");
    assert!(n <= changes as u64, "{n} corrections for {changes} starts and stops");
    assert!(worst < 0.1, "{worst}");
}

#[test]
fn with_lag_only_starts_and_stops_are_corrected() {
    // 3 ticks each way (200 ms there and back). The platform moves for
    // about 200 of the 300 ticks; unpredicted, every one of the 100
    // updates in that time would be a correction.
    let (n, worst, changes) = ride(3);
    println!("200 ms: {n} corrections (worst {worst:.3} m) over {changes} starts and stops");
    // A start or stop is news for as long as the lag: a few updates each.
    assert!(n <= changes as u64 * 5, "{n} corrections for {changes} starts and stops");
    assert!(worst < 0.6, "{worst}");
}

#[test]
fn the_player_starts_facing_the_way_the_spawn_point_does() {
    let (_d, mut net) = start(1);
    assert_eq!(net.client.spawn_yaw, Some(90.0));
    assert_eq!(net.client.look().0, 90.0);
    // The server shows them that way from the first moment too.
    let e = &net.core.sim.entities[&EntityId(net.client.entity)];
    assert_eq!(e.yaw, 90.0);
    net.step(Controls {
        yaw_deg: 90.0,
        ..Default::default()
    });
}
