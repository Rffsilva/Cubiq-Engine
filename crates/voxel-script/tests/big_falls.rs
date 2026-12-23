//! Big pieces of the world that break off: another thread works on them
//! while the game keeps running, and they fall a few ticks after the cut,
//! always the same number.

use std::path::Path;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::falling::LATE_TICKS;
use voxel_script::{Script, ScriptRules};

/// A hollow brick tower, 8 x 8 m and 16 m tall with 1 m walls, on flat
/// ground. Its bottom metre goes in tick 6. `more` runs in every tick,
/// with its number in `n`.
fn tower(dir: &Path, more: &str) -> ServerCore {
    let root = dir.join("src");
    std::fs::create_dir_all(&root).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(root) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let files = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join("game"), &files.0, files.1, "test").unwrap();
    let source = format!(
        r#"
game.set_fall_limit(1024)
local n = 0
game.on("tick", function()
    n += 1
    if n == 2 then
        game.edits{{
            {{min = {{20, 0, 20}}, max = {{28, 16, 28}}, material = "brick_red"}},
            {{min = {{21, 0, 21}}, max = {{27, 16, 27}}}},
        }}
    elseif n == 6 then
        game.edits{{{{min = {{20, 0, 20}}, max = {{28, 1, 28}}}}}}
    end
    {more}
end)
"#
    );
    let script = Script { name: "t".into(), source };
    core.rules = Some(Box::new(ScriptRules::new(vec![script]).unwrap()));
    core
}

/// Voxels in the tower without its bottom metre.
const LOOSE: usize = (8 * 8 - 6 * 6) * 15 * 4096;

fn tick(core: &mut ServerCore, n: u64) {
    for _ in 0..n {
        core.tick();
    }
    for l in core.log.drain(..) {
        assert!(!matches!(l, LogLine::Error(_)), "{l:?}");
    }
}

fn solid(core: &ServerCore, p: [f64; 3]) -> bool {
    core.session.voxel_get(&[p]).unwrap()[0].solid
}

/// Voxels of the pieces that fell.
fn fallen(core: &ServerCore) -> Vec<usize> {
    let debris = core.sim.entities.values().filter(|e| e.kind == "debris");
    debris
        .map(|e| {
            let (_, m, _) = core.session.prefab_object(e.model.as_deref().unwrap()).unwrap();
            m.voxels().iter().filter(|v| **v != 0).count()
        })
        .collect()
}

/// Ticks until a cut in the script of one tick is handed to the other
/// thread: at the start of the next.
const HANDED: u64 = 1;

#[test]
fn a_tower_falls_a_few_ticks_after_it_is_cut() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = tower(dir.path(), "");
    // Building it kept the other thread busy from tick 3 to 9 (the walls
    // could have come loose), then the cut is looked at.
    tick(&mut core, 6);
    assert!(solid(&core, [20.5, 15.5, 20.5]) && !solid(&core, [20.5, 0.5, 20.5]));
    let mut waited = 0;
    while fallen(&core).is_empty() {
        assert!(solid(&core, [20.5, 15.5, 20.5]), "whole until it falls");
        tick(&mut core, 1);
        waited += 1;
        assert!(waited < 30, "it never fell");
    }
    assert!(waited <= HANDED + 2 * LATE_TICKS, "{waited}");
    assert_eq!(fallen(&core), [LOOSE]);
    assert!(!solid(&core, [20.5, 15.5, 20.5]));
    // The world it falls through has forgotten it: it comes down flat.
    let y = |c: &ServerCore| c.sim.entities.values().find(|e| e.kind == "debris").unwrap().pos().y;
    let top = y(&core);
    tick(&mut core, 60);
    assert!((0.8..1.3).contains(&(top - y(&core))), "fell {}", top - y(&core));
}

#[test]
fn changes_meanwhile_count() {
    // A pillar put under it in time holds it up.
    let dir = tempfile::tempdir().unwrap();
    let mut core = tower(dir.path(), r#"if n == 11 then game.box({20, 0, 20}, {21, 1, 21}, "rock") end"#);
    tick(&mut core, 40);
    assert!(fallen(&core).is_empty());
    assert!(solid(&core, [27.5, 15.5, 27.5]));

    // A window cut into it is in the piece that falls.
    let dir = tempfile::tempdir().unwrap();
    let mut core = tower(dir.path(), "if n == 11 then game.box({23, 8, 20}, {25, 10, 21}, nil) end");
    tick(&mut core, 40);
    assert_eq!(fallen(&core), [LOOSE - 2 * 2 * 4096]);

    // Someone who never stops digging at it does not keep it up.
    let dir = tempfile::tempdir().unwrap();
    let mut core = tower(
        dir.path(),
        "if n > 6 and n < 60 then local y = 2 + (n - 6) * 0.25; game.box({20, y, 20}, {20.25, y + 0.125, 20.25}, nil) end",
    );
    tick(&mut core, 6 + HANDED + 5 * LATE_TICKS);
    assert_eq!(fallen(&core).len(), 1);
    assert!(!solid(&core, [27.5, 15.5, 27.5]));
}

#[test]
fn the_same_game_goes_the_same_way() {
    let run = || {
        let dir = tempfile::tempdir().unwrap();
        let mut core = tower(dir.path(), "");
        let mut seen = Vec::new();
        for _ in 0..60 {
            tick(&mut core, 1);
            seen.push(core.sim.entities.values().map(|e| (e.id, e.pos().to_array())).collect::<Vec<_>>());
        }
        seen
    };
    assert_eq!(run(), run());
}
