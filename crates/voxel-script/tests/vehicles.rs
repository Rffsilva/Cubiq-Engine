//! Vehicles of a game: made from a figure whose parts are wheels, driven by
//! scripts and by players.

use std::path::Path;

use serde_json::{Value, json};
use voxel_api::session::clay;
use voxel_api::{Session, SessionConfig};
use voxel_net::client::{ClientCore, Controls};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::ClientMsg;
use voxel_script::{Script, ScriptRules};
use voxel_sim::DT;

const VAN: &str = "model van \"a delivery van\"
color paint #f5b21a
color dark #2b2f38
part base at=0,0.36,0
  box at=0,0,0 size=2.2,0.12,0.5 color=dark
part body on base at=0,0.14,0
  box at=-0.45,0,0 size=2.7,1.55,1.8 base color=paint
  box at=1.1,0,0 size=1.1,0.72,1.76 base color=paint
part wheel_fr on base at=1.1,0,0.78
  cyl 0,0,-0.12 0,0,0.14 r=0.36 color=dark
part wheel_fl on base at=1.1,0,-0.78
  cyl 0,0,-0.14 0,0,0.12 r=0.36 color=dark
part wheel_rr on base at=-1.15,0,0.78
  cyl 0,0,-0.12 0,0,0.14 r=0.36 color=dark
part wheel_rl on base at=-1.15,0,-0.78
  cyl 0,0,-0.14 0,0,0.12 r=0.36 color=dark
part arrow at=0,3.0,0
  box at=0,0,0 size=0.6,0.16,0.24 color=paint
";

struct Net {
    core: ServerCore,
    client: ClientCore,
    now: f64,
    _dir: tempfile::TempDir,
}

impl Net {
    fn new(entities: &[Value], script: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = server(dir.path(), entities, script);
        let mut client = ClientCore::new(&dir.path().join("client"), "ann");
        client.hello("");
        let mut n = Self {
            core,
            client,
            now: 0.0,
            _dir: dir,
        };
        n.run(5, [0.0, 0.0], 0.0);
        n
    }

    fn deliver(&mut self) {
        for m in self.client.take_out() {
            match m {
                ClientMsg::Hello { version, name, .. } => self.core.connect(1, version, &name, true).unwrap(),
                m => self.core.handle(1, m),
            }
        }
        for o in self.core.take_outgoing() {
            self.client.receive(o.msg, o.blob, self.now).unwrap();
        }
    }

    /// Ticks with these controls; what the script logged.
    fn run(&mut self, ticks: usize, dir_xz: [f64; 2], yaw_deg: f64) -> Vec<String> {
        let mut out = Vec::new();
        let c = Controls {
            dir_xz,
            yaw_deg,
            ..Default::default()
        };
        for _ in 0..ticks {
            self.now += DT;
            self.client.update(DT, c);
            self.deliver();
            self.core.tick();
            self.deliver();
            for l in self.core.log.drain(..) {
                match l {
                    LogLine::Info(s) => out.extend(s.strip_prefix("[main] ").map(str::to_string)),
                    LogLine::Error(s) => panic!("{s}"),
                }
            }
        }
        out
    }
}

fn server(root: &Path, entities: &[Value], script: &str) -> ServerCore {
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(src) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let coarse = clay::Fineness {
        detail: Some(2),
        ..Default::default()
    };
    s.clay_save("van", &clay::build(VAN, coarse, true).unwrap(), 16, true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    // A thick tree of the world in the way.
    let tree = json!({"op": "fill", "shape": {"kind": "box", "min": [30, 0, 9.6], "max": [30.8, 4, 10.4]}, "material": "rock"});
    s.edit("t", &[serde_json::from_value(tree).unwrap()], None).unwrap();
    for e in entities {
        s.entity_place(&serde_json::from_value(e.clone()).unwrap()).unwrap();
    }
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&root.join("game"), &world, files, "test").unwrap();
    let main = Script {
        name: "main".into(),
        source: script.into(),
    };
    core.rules = Some(Box::new(
        ScriptRules::new(vec![main])
            .unwrap()
            .with_tick_budget(std::time::Duration::from_secs(20)),
    ));
    core
}

fn van() -> Value {
    json!({"kind": "car", "name": "van", "rig": "van", "pos": [0, 0, 10],
        "props": {"vehicle": {"top_speed": 12, "body": {"without": ["arrow"]}}}})
}

#[test]
fn a_van_finds_its_wheels_and_crashes_into_a_tree() {
    let script = r#"
        game.on("impact", function(id, speed) if speed > 3 then game.log("crash", id == game.find("van")) end end)
        game.after(0.2, function()
            local v = game.find("van")
            local i, b = game.vehicle(v), game.body(v)
            game.log(i.wheels, i.on_ground, math.round(i.settings.wheels[1].radius * 100), b.mass > 900 and b.mass < 2000)
            game.drive(v, {throttle = 1})
        end)
        game.after(7, function()
            local v = game.find("van")
            game.log(game.entity(v).pos.x < 30, math.abs(game.body(v).speed) < 1)
            game.set_vehicle(v, {top_speed = 30})
            local s = game.vehicle(v).settings
            game.log(s.top_speed, s.accel, #s.wheels)
        end)
    "#;
    let mut n = Net::new(&[van()], script);
    let out = n.run(240, [0.0, 0.0], 0.0);
    println!("{out:?}");
    assert_eq!(out[0], "4 4 36 true");
    assert!(out.contains(&"crash true".to_string()));
    assert_eq!(&out[out.len() - 2..], ["true true", "30 7 4"]);
    let e = n.core.sim.entities.values().find(|e| e.name == "van").unwrap();
    assert_eq!(e.drawn.as_ref().unwrap().limbs.len(), 4);
}

#[test]
fn a_van_drives_itself_from_place_to_place() {
    let script = r#"
        local stops = {vector.create(20, 0, 25), vector.create(-5, 0, 30), vector.create(-10, 0, 10), vector.create(-7, 0, 13)}
        local n = 1
        game.on("tick", function()
            local v = game.find("van")
            if stops[n] and v and game.vehicle(v) and game.drive(v, {to = stops[n]}) then
                game.log("there", n)
                n += 1
            end
        end)
    "#;
    let mut n = Net::new(&[van()], script);
    let mut out = Vec::new();
    for _ in 0..60 {
        out.extend(n.run(30, [0.0, 0.0], 0.0));
        let e = n.core.sim.entities.values().find(|e| e.name == "van").unwrap();
        println!("{:?} {:.0} {out:?}", e.pos, e.yaw);
        if out.len() == 4 {
            break;
        }
    }
    assert_eq!(out.len(), 4, "{out:?}");
}

#[test]
fn a_player_drives_and_sees_from_the_seat() {
    let script = r#"
        game.after(0.5, function()
            local p, v = game.players()[1], game.find("van")
            game.sit(p, v, {at = {0.5, 0.6, -0.4}, eye = 1})
            game.log(game.vehicle(v).driver == p, game.seat(p).on == v)
        end)
        game.after(6, function()
            local p = game.players()[1]
            local at = game.stand(p)
            game.log("out", game.seat(p), math.abs(game.entity(game.find("van")).pos.x - at.x) < 3)
        end)
    "#;
    let mut n = Net::new(&[van()], script);
    let out = n.run(15, [0.0, 0.0], 0.0);
    assert_eq!(out, ["true true"]);
    let mut yaw: f64 = 90.0;
    n.run(4, [0.0, 0.0], yaw);
    let mut furthest = 0.0f64;
    for k in 0..90 {
        yaw += n.client.seat_turn(n.now);
        let (s, c) = yaw.to_radians().sin_cos();
        // Forward, and to the right for the second half.
        let right = if k > 45 { 1.0 } else { 0.0 };
        let d = glam::DVec2::new(c - s * right, s + c * right).normalize();
        n.run(1, d.to_array(), yaw);
        let e = n.client.view(n.now).into_iter().find(|e| e.name == "van").unwrap();
        let own = n.client.own_view(n.now).unwrap();
        let apart = glam::DVec3::from_array(own.pos).distance(glam::DVec3::from_array(e.pos));
        assert!((0.8..1.0).contains(&apart), "{k}: {:?} {:?}", own.pos, e.pos);
        let eye = n.client.drawn_camera(n.now).pos;
        assert!((eye.y - own.pos[1] - 1.0).abs() < 1e-6);
        furthest = furthest.max(e.pos[0]);
        if k % 15 == 0 {
            println!("{:?} yaw {:.0}, looks {yaw:.0}", e.pos, e.yaw);
        }
    }
    let e = n.client.view(n.now).into_iter().find(|e| e.name == "van").unwrap();
    assert!(furthest > 10.0 && e.yaw > 30.0, "{furthest} {}", e.yaw);
    assert!((e.yaw - yaw).abs() < 6.0, "{} {yaw}", e.yaw);
    let out = n.run(90, [0.0, 0.0], yaw);
    assert_eq!(out, ["out nil true"]);
    assert!(n.client.params.seat.is_none());
}

/// A camera the script moves every tick (dev team issue #279: a strategy
/// view circling at 30 m/s) is drawn between the places heard, so each
/// frame at 60 a second moves it nearly the same 0.5 m, not 1 m and then
/// nothing.
#[test]
fn a_camera_moved_every_tick_glides() {
    let script = r#"
        game.on("tick", function()
            local p = game.players()[1]
            if not p then return end
            local t = game.time() * 3
            game.set_camera({at = {x = 10 * math.cos(t), y = 20, z = 10 * math.sin(t)}, look_at = {x = 0, y = 0, z = 0}, ease = 0}, p)
        end)
    "#;
    let mut n = Net::new(&[], script);
    n.run(60, [0.0, 0.0], 0.0);
    let mut last: Option<glam::DVec3> = None;
    let (mut least, mut most) = (f64::MAX, 0.0f64);
    for _ in 0..60 {
        n.run(1, [0.0, 0.0], 0.0);
        // Two frames a tick: one at the tick, one half way to the next.
        for half in [0.0, DT / 2.0] {
            let at = n.client.drawn_camera(n.now + half).pos;
            if let Some(l) = last {
                let d = at.distance(l);
                least = least.min(d);
                most = most.max(d);
            }
            last = Some(at);
        }
    }
    assert!(least > 0.4 && most < 0.6, "a frame moves the camera {least:.2} to {most:.2} m");
}

/// How late things come in [`fly_with`].
#[derive(Clone, Copy, PartialEq)]
enum Late {
    /// The server's ticks, which then catch up.
    Ticks,
    /// The player's inputs, on the way to the server.
    Inputs,
    /// The player's window, which stands still and then catches up.
    Window,
}

/// A player flown along at 25 m/s by `game.set_motion` for ten seconds
/// at 60 frames a second, with something 90 ms late every 0.75 s: how
/// far the drawn player moves a frame (least, most) and the corrections.
fn fly_with(late: Late) -> (f64, f64, u64, f64) {
    let script = r#"
        game.on("join", function(p)
            game.set_motion(p, {mode = "fly", velocity = {x = 25, y = 0, z = 0}, gravity = 0})
        end)
    "#;
    let mut n = Net::new(&[], script);
    n.run(30, [0.0, 0.0], 0.0);
    let frame = 1.0 / 60.0;
    let mut server_t = n.now;
    let mut late_until = 0.0;
    let mut last: Option<glam::DVec3> = None;
    let (mut least, mut most) = (f64::MAX, 0.0f64);
    let mut held = 0.0;
    for f in 0..600 {
        n.now += frame;
        if f % 45 == 20 {
            late_until = n.now + 0.09;
        }
        let waiting = n.now < late_until;
        if late == Late::Window && waiting {
            held += frame;
        } else {
            n.client.update(frame + held, Controls::default());
            held = 0.0;
        }
        if !(late == Late::Inputs && waiting) {
            for m in n.client.take_out() {
                n.core.handle(1, m);
            }
        }
        while server_t + DT <= n.now && !(late == Late::Ticks && waiting) {
            server_t += DT;
            n.core.tick();
            for o in n.core.take_outgoing() {
                n.client.receive(o.msg, o.blob, n.now).unwrap();
            }
        }
        if late == Late::Window && waiting {
            continue;
        }
        let at = n.client.drawn_feet();
        if f > 60
            && let Some(l) = last
        {
            let d = (at - l).length();
            least = least.min(d);
            most = most.max(d);
        }
        last = Some(at);
    }
    let s = &n.client.stats;
    (least, most, s.corrections, s.last_correction_m)
}

/// A player flown along by `game.set_motion` moves evenly in their window
/// when the server's ticks or their inputs come late now and then, and a
/// window that stands still is not corrected afterwards (dev team issue
/// #279, part 2: leaps of 3 m).
#[test]
fn flying_stays_smooth_when_something_comes_late() {
    for late in [Late::Ticks, Late::Inputs] {
        let (least, most, corrections, last) = fly_with(late);
        assert!(
            least > 0.4 && most < 0.45 && corrections == 0,
            "a frame moves them {least:.2} to {most:.2} m (25 m/s is 0.42 m a frame); {corrections} corrections, the last {last:.2} m"
        );
    }
    let (_, _, corrections, last) = fly_with(Late::Window);
    assert_eq!(corrections, 0, "the last {last:.2} m");
}

/// A creature that has walked by itself is ridden: the rider's keys walk
/// it with its own movement, and it walks by itself again after (dev team
/// issue #306). `game.move` on one that sits stands them up there.
#[test]
fn a_player_rides_a_creature_that_walks() {
    let script = r#"
        local h = game.find("horse")
        game.set_movement({walk = 6}, h)
        game.after(0.2, function() game.walk_to(h, {x = 3, y = 0, z = 5}) end)
        game.after(2.5, function()
            local p = game.players()[1]
            game.stop(h)
            local ok, err = pcall(game.sit, p, h)
            game.log("sit", ok, err, game.seat(p).on == h, game.seat(p).drive)
            game.log("at", game.entity(h).pos.x > 2)
        end)
        game.after(5.5, function()
            local p = game.players()[1]
            local at = game.stand(p)
            local hp = game.entity(h).pos
            game.log("off", game.seat(p), math.abs(hp.x - at.x) + math.abs(hp.z - at.z) < 3, hp.x > 8)
            game.walk_to(h, {x = hp.x - 6, y = 0, z = 5})
        end)
        game.after(9, function()
            game.log("walks", game.entity(h).pos.x)
            local p = game.players()[1]
            game.sit(p, h)
            game.move(p, {x = -20, y = 0, z = -20})
            game.log("moved", game.seat(p), game.entity(p).pos.x)
        end)
    "#;
    let horse = json!({"kind": "horse", "name": "horse", "rig": "player", "pos": [0, 0, 5]});
    let mut n = Net::new(&[horse], script);
    let out = n.run(80, [0.0, 0.0], 0.0);
    assert_eq!(out, ["sit true nil true true", "at true"], "{out:?}");
    let x0 = n.client.view(n.now).into_iter().find(|e| e.name == "horse").unwrap().pos[0];
    // Forward along +x for two seconds: the horse walks, the rider with it.
    n.run(60, [1.0, 0.0], 0.0);
    let h = n.client.view(n.now).into_iter().find(|e| e.name == "horse").unwrap();
    let own = n.client.own_view(n.now).unwrap();
    assert!(h.pos[0] - x0 > 8.0, "ridden from {x0} to {:?}", h.pos);
    assert!(
        (own.pos[0] - h.pos[0]).abs() < 0.5 && own.pos[1] > h.pos[1] + 1.0,
        "{:?} {:?}",
        own.pos,
        h.pos
    );
    assert!(h.yaw.abs() < 10.0, "it faces the way it goes: {}", h.yaw);
    let out = n.run(40, [0.0, 0.0], 0.0);
    assert_eq!(out, ["off nil true true"], "{out:?}");
    let out = n.run(110, [0.0, 0.0], 0.0);
    let walked: f64 = out[0].strip_prefix("walks ").unwrap().parse().unwrap();
    assert!(walked < h.pos[0] - 3.0, "it walked by itself again: {} to {walked}", h.pos[0]);
    assert_eq!(out[1], "moved nil -20");
}
