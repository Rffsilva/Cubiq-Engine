//! `game.collapse`: buildings that come down in a running game.

use std::path::Path;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};
use voxel_sim::EntityId;

/// A hut of brick with a rock corner, a plank that leans on nothing but its
/// roof, and what the script does.
const HUT: &str = r#"
game.edits{
  {min = {10, 0, 10}, max = {16, 5, 16}, material = "brick_red"},
  {min = {10.25, 0, 10.25}, max = {15.75, 4.75, 15.75}},
  {min = {10, 0, 10}, max = {10.5, 3, 10.5}, material = "rock"},
  {min = {16, 4, 12}, max = {19, 4.25, 13}, material = "bark"},
}
game.on("collapse", function(b)
  game.log((b.down and "down " or "falls ") .. b.name .. " " .. game.tick())
end)
"#;

fn server(dir: &Path, more: &str) -> ServerCore {
    let root = dir.join("src");
    std::fs::create_dir_all(&root).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(root) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [13, 0, 13]})).unwrap())
        .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    let source = format!("{HUT}\n{more}");
    core.rules = Some(Box::new(ScriptRules::new(vec![Script { name: "t".into(), source }]).unwrap()));
    core
}

/// Runs the game; what was logged and what went wrong.
fn run(core: &mut ServerCore, ticks: u32) -> (Vec<String>, Vec<String>) {
    let (mut said, mut wrong) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        core.tick();
        for l in core.log.drain(..) {
            match l {
                LogLine::Info(s) => said.push(s),
                LogLine::Error(s) => wrong.push(s),
            }
        }
    }
    (said, wrong)
}

fn falling(core: &ServerCore) -> Vec<EntityId> {
    let all = core.sim.entities.iter();
    all.filter(|(_, e)| e.collapse.is_some()).map(|(id, _)| *id).collect()
}

/// Whether something solid is there, asked from a script.
fn probe(points: &[(&str, [f64; 3])]) -> String {
    let list: Vec<String> = points
        .iter()
        .map(|(n, p)| format!("game.log('{n} ' .. tostring(game.voxel{{{}, {}, {}}}))", p[0], p[1], p[2]))
        .collect();
    list.join("\n")
}

#[test]
fn a_building_falls_and_leaves_rubble() {
    let dir = tempfile::tempdir().unwrap();
    let look = probe(&[
        ("wall", [15.9, 3.0, 11.0]),
        ("rock", [10.2, 2.0, 10.2]),
        ("heap", [13.0, 0.1, 13.0]),
        ("ground", [13.0, -0.2, 13.0]),
    ]);
    let mut core = server(
        dir.path(),
        &format!(
            r#"
game.set_breaking{{materials = {{rock = "never"}}}}
game.after(1, function()
  local t = game.collapse_check{{min = {{10, 0, 10}}, max = {{16, 5, 16}}}}
  assert(t.falls.brick_red > 10000 and t.held.rock > 2000 and t.rubble_m > 0.1, "check")
  assert(game.voxel{{15.9, 3, 11}} ~= nil, "the check changed the world")
  local c = game.collapse{{name = "hut", min = {{10, 0, 10}}, max = {{16, 5, 16}}, toward = {{1, 0, 0}}}}
  assert(c.falls > 0 and c.down > c.falls and c.id > 0, "times")
  game.after(c.down + 0.1, function()
    {look}
  end)
end)"#
        ),
    );
    core.connect(1, voxel_net::VERSION, "ann", true).unwrap();
    let who = *core.sim.entities.iter().find(|(_, e)| e.character.is_some()).unwrap().0;
    let (said, wrong) = run(&mut core, 38);
    assert!(wrong.is_empty() && said == ["ann joined"], "{said:?} {wrong:?}");
    // Players hear of it while it still stands.
    let ids = falling(&core);
    assert_eq!(ids.len(), 1);
    let e = &core.sim.entities[&ids[0]];
    let c = e.collapse.clone().unwrap();
    assert!(c.start > core.sim.tick && e.model.is_some() && e.name == "hut", "{e:?}");
    let (said, wrong) = run(&mut core, 90);
    assert!(wrong.is_empty(), "{wrong:?}");
    let said = said.join("\n");
    assert!(
        said.contains(&format!("falls hut {}", c.start + 1)) && said.contains("down hut"),
        "{said}"
    );
    assert!(said.contains("wall nil") && said.contains("rock rock"), "{said}");
    assert!(!said.contains("heap nil") && !said.contains("ground nil"), "{said}");
    // The plank leaned on its wall.
    let loose = core.sim.entities.values().filter(|e| e.kind == "debris").count();
    assert!(loose >= 1, "the plank should fall");
    // Who stood inside stands on the rubble.
    let feet = core.sim.entities[&who].pos[1];
    assert!((0.05..2.0).contains(&feet), "{feet}");
    run(&mut core, 200);
    assert!(falling(&core).is_empty(), "the entity goes when the dust has settled");
}

#[test]
fn it_goes_the_same_way_again() {
    let play = || {
        let dir = tempfile::tempdir().unwrap();
        let mut core = server(
            dir.path(),
            "game.after(0.5, function() for i = 0, 2 do game.collapse{name = 'c' .. i, min = {10 + i * 2, 0, 10}, max = {12 + i * 2, 5, 16}} end end)",
        );
        let (said, wrong) = run(&mut core, 120);
        assert!(wrong.is_empty(), "{wrong:?}");
        let (_, source, _) = core.session.world_source().unwrap();
        let mut bricks = Vec::new();
        for (x, z) in (18..34).flat_map(|x| (18..34).map(move |z| (x, z))) {
            let mut b = [0u16; 512];
            source.sample_brick(0, glam::IVec3::new(x, 0, z) * 8, &mut b);
            bricks.extend_from_slice(&b);
        }
        (said, bricks)
    };
    let (a, b) = (play(), play());
    assert_eq!(a.0.len(), 6, "{:?}", a.0);
    assert!(a == b, "two runs of one game differ");
}

#[test]
fn what_cannot_fall_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(
        dir.path(),
        r#"
game.after(0.2, function()
  game.collapse{name = "air", min = {40, 0, 40}, max = {44, 5, 44}}
  for _, bad in ipairs{
    {min = {0, 0, 0}, max = {0, 5, 5}},
    {min = {0, 0, 0}, max = {90, 90, 90}},
    {min = {0, 0, 0}, max = {5, 5, 5}, rubble = 2},
    {min = {0, 0, 0}, max = {5, 5, 5}, dust_material = "fog"},
    {min = {0, 0, 0}, max = {5, 5, 5}, colour = "red"},
  } do
    local ok, e = pcall(game.collapse, bad)
    assert(not ok, "taken")
    game.log(e)
  end
end)"#,
    );
    let (said, wrong) = run(&mut core, 40);
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(wrong[0].contains("air") && wrong[0].contains("nothing solid"), "{wrong:?}");
    for (line, word) in said.iter().zip(["min must be", "several boxes", "rubble", "fog", "colour"]) {
        assert!(line.contains(word), "{line}");
    }
    assert_eq!(said.len(), 5, "{said:?}");
    assert!(falling(&core).is_empty() && core.sim.entities.values().all(|e| e.kind != "collapse"));
}
