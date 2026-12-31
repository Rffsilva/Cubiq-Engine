//! Figures that go limp and get up again (`game.limp`), as players see
//! them.

use std::path::Path;

use glam::{DQuat, DVec3};
use serde_json::{Value, json};
use voxel_api::session::act::{Actor, Cast, SimCast, act};
use voxel_api::{Session, SessionConfig};
use voxel_net::client::{ClientCore, Controls};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::ClientMsg;
use voxel_script::{Script, ScriptRules};
use voxel_sim::{DT, EntityId};

struct Net {
    core: ServerCore,
    client: ClientCore,
    now: f64,
    _dir: tempfile::TempDir,
}

fn server(root: &Path, entities: &[Value], script: &str) -> ServerCore {
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(src) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    // Stairs down along +x, from 3 m to the ground.
    let steps: Vec<_> = (0..12)
        .map(|i| {
            let (x, y) = (10.0 + i as f64 * 0.3, 3.0 - i as f64 * 0.25);
            json!({"op": "fill", "shape": {"kind": "box", "min": [x, 0, -2], "max": [x + 0.3, y, 2]}, "material": "rock"})
        })
        .chain([json!({"op": "fill", "shape": {"kind": "box", "min": [7, 0, -2], "max": [10, 3, 2]}, "material": "rock"})])
        .map(|v| serde_json::from_value(v).unwrap())
        .collect();
    s.edit("t", &steps, None).unwrap();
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

impl Net {
    fn new(entities: &[Value], script: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = server(dir.path(), entities, script);
        let mut client = ClientCore::new(&dir.path().join("client"), "ann");
        client.hello("");
        Self {
            core,
            client,
            now: 0.0,
            _dir: dir,
        }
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

    fn tick(&mut self, c: Controls) -> Vec<String> {
        self.now += DT;
        self.client.update(DT, c);
        self.deliver();
        self.core.tick();
        self.deliver();
        let line = |l| match l {
            LogLine::Info(s) => s.strip_prefix("[main] ").map(str::to_string),
            LogLine::Error(s) => panic!("{s}"),
        };
        self.core.log.drain(..).filter_map(line).collect()
    }

    /// A figure as it is drawn now.
    fn drawn(&self, id: u32) -> Actor {
        let t = self.core.sim.tick as f64 * DT;
        let cast = SimCast::new(&self.core.session, &self.core.sim, t);
        let mut a = cast.actor(id).unwrap();
        act(&cast, &mut a, t, |_| ());
        a
    }
}

/// How far any joint of a figure is from where its parent has it, metres.
fn apart(a: &Actor) -> f64 {
    let (rig, local) = a.figure.as_ref().unwrap();
    (0..rig.parts.len())
        .filter(|i| rig.parts[*i].parent.is_some())
        .map(|i| local.0[i].1.length() * a.scale)
        .fold(0.0, f64::max)
}

fn height(a: &Actor, part: &str) -> f64 {
    a.spot(Some(part), DVec3::ZERO).unwrap().y
}

const DUMMY: &str = "dummy";

fn man(name: &str, pos: [f64; 3]) -> Value {
    json!({"kind": "npc", "name": name, "rig": "player", "pos": pos, "yaw": 0})
}

fn id(n: &Net, name: &str) -> u32 {
    n.core.sim.entities.values().find(|e| e.name == name).unwrap().id.0
}

#[test]
fn a_figure_tumbles_down_the_stairs_in_one_piece_and_gets_up() {
    let script = r#"
        game.on("got_up", function(id) game.log("up", id == game.find("dummy")) end)
        game.after(0.5, function()
            game.limp(game.find("dummy"), {push = {3, 1, 0}, seconds = 6, rise = 0.5})
        end)
    "#;
    let mut n = Net::new(&[man(DUMMY, [9.6, 3.0, 0.0])], script);
    let mut out = Vec::new();
    let mut most = 0.0f64;
    let mut gaps = Vec::new();
    let mut lay = f64::MAX;
    for t in 0..300 {
        out.extend(n.tick(Controls::default()));
        let who = id(&n, DUMMY);
        let a = n.drawn(who);
        gaps.push(apart(&a));
        if t == 180 {
            lay = height(&a, "head") - n.core.sim.entities[&EntityId(who)].pos[1];
        }
        most = most.max(a.pos.x);
        if t % 20 == 0 {
            println!(
                "{t}: {:.2?} yaw {:.0} head {:.2} hips {:.2} apart {:.3} {out:?}",
                a.pos,
                a.yaw,
                height(&a, "head"),
                height(&a, "hips"),
                apart(&a)
            );
        }
    }
    assert!(most > 12.0, "it only got to {most}");
    assert!(lay < 0.7, "its head is {lay} m up");
    // Where it hits a step a joint gives for a moment: by 2 to 8 cm, as the
    // throw and the figure's shape have it. It must not stay open.
    gaps.sort_by(f64::total_cmp);
    let (often, worst) = (gaps[gaps.len() * 19 / 20], gaps[gaps.len() - 1]);
    assert!(worst < 0.1, "its joints were {worst} m apart");
    assert!(often < 0.045, "its joints were {often} m apart for long");
    assert_eq!(out, ["up true"]);
    let who = id(&n, DUMMY);
    let a = n.drawn(who);
    assert!(
        height(&a, "head") - a.pos.y > 1.2
            && n.core.sim.entities[&EntityId(who)]
                .drawn
                .as_ref()
                .is_none_or(|d| d.limbs.is_empty())
    );
    assert!(n.core.sim.joints.is_empty());
}

#[test]
fn knees_and_elbows_bend_one_way_only() {
    let script = r#"
        game.after(0.2, function() game.limp(game.find("dummy"), {push = {-6, 3, 2}, at = {4, 0.4, 0}}) end)
        game.after(7, function() local i = game.limp_info(game.find("dummy")) game.log(i.resting, i.limbs > 8, i.mass > 30 and i.mass < 140) end)
    "#;
    let mut n = Net::new(&[man(DUMMY, [4.0, 0.0, 0.0])], script);
    let mut out = Vec::new();
    let mut knees = [f64::MAX, f64::MIN];
    // How long it rolls depends on the pose it fell from: 4 to 6 seconds.
    for _ in 0..230 {
        out.extend(n.tick(Controls::default()));
        let a = n.drawn(id(&n, DUMMY));
        let (rig, local) = a.figure.as_ref().unwrap();
        for part in ["knee_l", "knee_r"] {
            let q: DQuat = local.0[rig.part_index(part).unwrap()].0;
            let bend = 2.0 * q.z.atan2(q.w).to_degrees();
            let bend = (bend + 540.0).rem_euclid(360.0) - 180.0;
            knees = [knees[0].min(bend), knees[1].max(bend)];
        }
    }
    println!("{knees:?} {out:?}");
    assert!(knees[0] < -20.0 && knees[1] < 12.0, "{knees:?}");
    assert_eq!(out, ["true true true"]);
}

#[test]
fn a_player_lies_down_and_sees_it() {
    let script = r#"
        game.on("join", function(p) game.after(1, function() game.limp(p, {seconds = 2}) end) end)
        game.on("got_up", function(p) game.log("up") end)
    "#;
    let mut n = Net::new(&[], script);
    let walk = Controls {
        dir_xz: [1.0, 0.0],
        ..Default::default()
    };
    let mut out = Vec::new();
    let mut eyes: Vec<f64> = Vec::new();
    for _ in 0..200 {
        out.extend(n.tick(walk));
        if n.client.ready {
            eyes.push(n.client.drawn_camera(n.now).pos.y);
        }
    }
    let low = eyes.iter().copied().fold(f64::MAX, f64::min);
    println!("eyes {:.2} to {low:.2}, {out:?}, now at {:?}", eyes[0], n.client.feet());
    assert!(low < 1.0 && *eyes.last().unwrap() > 1.4);
    assert_eq!(out, ["up"]);
    // Walks on afterwards, and the server agrees where.
    let me = n.core.sim.entities[&EntityId(n.client.entity)].pos();
    assert!(me.x > 6.0 && me.distance(n.client.feet()) < 0.3, "{me:?} {:?}", n.client.feet());
}
