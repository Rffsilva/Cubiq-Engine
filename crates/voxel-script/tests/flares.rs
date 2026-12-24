//! Effects written in Flare, started by scripts (`game.flare`).

use std::path::Path;

use serde_json::json;
use voxel_api::flare_run::{Cue, SetOn, Stop, Target};
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::{ServerMsg, State};
use voxel_script::{Script, ScriptRules};

/// An effect that ends by itself.
const BOOM: &str = r##"flare boom "a heavy blow lands"
color main #ffb020
at 0 star size=2.2>3:out life=0.14
at 0 ring size=0.4>4.5:out life=0.35 width=0.5>0.08 face=dir
at 0 spark count=24 speed=6..16 size=0.06 life=0.2..0.4
at 0 light size=8 amount=3>0 life=0.25
"##;
const NINJA: &str = "set ninja\ncolor main #ffb020\non hit: boom\n";

fn server(dir: &Path, script: &str) -> ServerCore {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.join("src")),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    s.flare_write("boom", BOOM, false).unwrap();
    s.flare_set_write("ninja", NINJA, false).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    assert!(files.iter().any(|f| f.0 == "assets/flares/boom.flare"));
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    let script = Script {
        name: "s".into(),
        source: script.into(),
    };
    core.rules = Some(Box::new(ScriptRules::new(vec![script]).unwrap()));
    core
}

fn states(core: &mut ServerCore, client: u64) -> Vec<State> {
    core.take_outgoing()
        .into_iter()
        .filter(|o| o.to == client)
        .filter_map(|o| match o.msg {
            ServerMsg::State(s) => Some(s),
            _ => None,
        })
        .collect()
}

fn told(states: &[State]) -> (Vec<Cue>, Vec<Stop>, Option<Vec<SetOn>>) {
    (
        states.iter().flat_map(|s| s.flares.clone()).collect(),
        states.iter().flat_map(|s| s.flare_stops.clone()).collect(),
        states.iter().rev().find_map(|s| s.flare_sets.clone()),
    )
}

fn lines(core: &mut ServerCore) -> Vec<String> {
    core.log
        .drain(..)
        .map(|l| match l {
            LogLine::Info(s) => s,
            LogLine::Error(e) => panic!("{e}"),
        })
        .collect()
}

#[test]
fn a_flare_is_sent_once_with_everything_a_viewer_needs() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(
        dir.path(),
        r##"
local foe
game.on("join", function(p)
    foe = foe or game.spawn{kind = "npc", name = "foe", pos = {x = 3, y = 0, z = 0}, rig = "player"}
    game.after(0.2, function()
        local id = game.flare("boom", p, {part = "hand_r", target = foe, scale = 2, color = "#ff8020",
            colors = {rim = "ffffff"}, dir = {x = 0, y = 0, z = 5}, seconds = 2})
        game.log("id", id)
        game.flare("boom", {x = 1, y = 2, z = 3}, {target = {x = 9, y = 1, z = 0}, player = p})
        game.flare("boom", {x = 900, y = 0, z = 0})
        game.flare_set(foe, "ninja", {colors = {main = "#4080ff"}})
        for _, bad in ipairs{
            {"nope", p}, {"boom", 999}, {"boom", p, {part = "tail"}}, {"boom", {x = 0, y = 0, z = 0}, {part = "hand_r"}},
            {"boom", p, {color = "red"}}, {"boom", p, {colour = "#fff"}}, {"boom", p, {size = 2}}, {"boom", p, {scale = 0}},
            {"boom", p, {target = p, target_part = "wing"}}, {"boom", p, {target_part = "head"}}, {"boom", p, {dir = "part"}},
            {"boom", p, {with = 3}},
        } do
            local ok, err = pcall(game.flare, bad[1], bad[2], bad[3])
            game.log("bad", ok, err)
        end
        game.log("bad", pcall(game.flare_set, p, "nope"))
    end)
end)
"##,
    );
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..20 {
        core.tick();
    }
    let log = lines(&mut core);
    for want in [
        "no effect 'nope'",
        "no entity 999",
        "no part 'tail'",
        "part needs an entity",
        "\"#rrggbb\"",
        "unknown option 'size'",
        "0.05 to 50",
        "no part 'wing'",
        "target_part needs an entity's id",
        "dir = \"part\" needs a part",
        "with must be a list",
        "no set of effects 'nope'",
    ] {
        assert!(log.iter().any(|l| l.contains(want)), "{want}: {log:#?}");
    }
    let (cues, _, sets) = told(&states(&mut core, 1));
    assert_eq!(cues.len(), 2, "once each, the far one not at all: {cues:?}");
    let c = &cues[0];
    assert_eq!((c.name.as_str(), c.part.as_deref(), c.scale), ("boom", Some("hand_r"), Some(2.0)));
    assert_eq!(c.colors["main"], "#ff8020");
    assert_eq!(c.colors["rim"], "#ffffff");
    assert_eq!(c.dir, Some([0.0, 0.0, 1.0]));
    assert!(matches!(c.target, Some(Target::Entity(_))) && c.entity.is_some());
    assert_eq!(cues[1].target, Some(Target::Pos([9.0, 1.0, 0.0])));
    let sets = sets.unwrap();
    assert_eq!((sets[0].set.as_str(), sets[0].colors["main"].as_str()), ("ninja", "#4080ff"));
}

#[test]
fn loops_reach_who_joins_later_and_end_with_their_entity() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = server(
        dir.path(),
        r#"
game.on("chat", function(p, text)
    if text == "stop" then game.log("stopped", game.flare_stop(1), game.flare_stop(1), game.flare_stop(77)) end
    if text == "die" then game.remove(game.find("foe")) end
end)
game.on("join", function(p)
    if not game.find("foe") then
        local foe = game.spawn{kind = "npc", name = "foe", pos = {x = 3, y = 0, z = 0}, rig = "player"}
        game.flare_set(foe, "ninja")
    end
end)
"#,
    );
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..4 {
        core.tick();
    }
    let foe = core.sim.entities.values().find(|e| e.name == "foe").unwrap().id.0;
    let cue = |entity, player| Cue {
        id: 0,
        name: "boom".into(),
        start: core.sim.tick,
        pos: [900.0, 0.0, 0.0],
        entity,
        player,
        ..Default::default()
    };
    let me = core.clients[&1].entity.0;
    let all = [cue(None, None), cue(Some(foe), None), cue(None, Some(me))];
    core.access(|a| {
        for c in all {
            a.flares.start(c, 1.0, true).unwrap();
        }
    });
    core.tick();
    core.tick();
    assert_eq!(told(&states(&mut core, 1)).0.len(), 3, "loops go to everyone, however far");
    for _ in 0..60 {
        core.tick();
    }
    assert!(told(&states(&mut core, 1)).0.is_empty(), "nothing is said again");
    core.connect(2, VERSION, "bo", true).unwrap();
    core.tick();
    core.tick();
    let (cues, _, sets) = told(&states(&mut core, 2));
    assert_eq!(cues.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 2], "the third is Ann's alone");
    assert_eq!(sets.unwrap()[0].entity, foe);
    states(&mut core, 1);

    let say = |core: &mut ServerCore, t: &str| {
        core.handle(1, voxel_net::proto::ClientMsg::Chat { text: t.into() });
        for _ in 0..4 {
            core.tick();
        }
    };
    say(&mut core, "stop");
    assert!(lines(&mut core).iter().any(|l| l.contains("stopped true false false")));
    say(&mut core, "die");
    let (cues, stops, sets) = told(&states(&mut core, 2));
    assert!(cues.is_empty());
    assert_eq!(stops.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(sets, Some(Vec::new()));
    // Once faded they are forgotten.
    for _ in 0..40 {
        core.tick();
    }
    assert_eq!(core.flares.running().count(), 1);
}
