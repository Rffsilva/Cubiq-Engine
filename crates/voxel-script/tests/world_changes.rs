//! Games that change their world: many blocks at once (`game.edits`),
//! worlds that are saved between sessions (`save_world`), slow script
//! steps that are cut short instead of stopping the game, and pieces too
//! big to fall.

use std::path::Path;
use std::time::Instant;

use serde_json::json;
use voxel_api::session::playsave::WorldSettingsArgs;
use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};

/// A flat world (ground top at y = 0) with a spawn point; `save` turns
/// on `save_world`.
fn project(root: &Path, save: bool) -> (String, Vec<(String, Vec<u8>)>) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let info = s
        .world_settings(&WorldSettingsArgs {
            save_world: Some(save),
            description: None,
        })
        .unwrap();
    assert_eq!(info.save_world, save);
    s.snapshot_files().unwrap()
}

fn start(game: &Path, files: &(String, Vec<(String, Vec<u8>)>), scripts: &[(&str, &str)]) -> ServerCore {
    let mut core = ServerCore::new(game, &files.0, files.1.clone(), "test").unwrap();
    let list = scripts
        .iter()
        .map(|(n, s)| Script {
            name: n.to_string(),
            source: s.to_string(),
        })
        .collect();
    core.rules = Some(Box::new(ScriptRules::new(list).unwrap()));
    core
}

fn logs(core: &mut ServerCore) -> (Vec<String>, Vec<String>) {
    let mut info = Vec::new();
    let mut err = Vec::new();
    for l in core.log.drain(..) {
        match l {
            LogLine::Info(s) => info.push(s),
            LogLine::Error(s) => err.push(s),
        }
    }
    (info, err)
}

fn solid(core: &ServerCore, p: [f64; 3]) -> bool {
    core.session.voxel_get(&[p]).unwrap()[0].solid
}

/// 1000 blocks of 0.5 m in a 10 x 10 x 10 cube above the ground at
/// x, z = 20..25, placed by one call on the first tick, and a hole dug.
const BUILD: &str = r#"
local done = false
game.on("tick", function()
    if done then return end
    done = true
    local list = {}
    for x = 0, 9 do for y = 0, 9 do for z = 0, 9 do
        local lo = {20 + x * 0.5, 1 + y * 0.5, 20 + z * 0.5}
        table.insert(list, {min = lo, max = {lo[1] + 0.5, lo[2] + 0.5, lo[3] + 0.5}, material = "rock"})
    end end end
    game.log("placed", game.edits(list))
    -- and dig a ball out of the ground
    game.edits{{pos = {-10, 0, -10}, radius = 1}}
end)
"#;

#[test]
fn a_thousand_blocks_in_one_call() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), false);
    let mut core = start(&dir.path().join("game"), &files, &[("build", BUILD)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    let t = Instant::now();
    for _ in 0..3 {
        core.tick();
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l == "[build] placed 1000"), "{info:?}");
    assert!(solid(&core, [20.25, 1.25, 20.25]) && solid(&core, [24.75, 5.75, 24.75]));
    assert!(!solid(&core, [-10.0, -0.5, -10.0]), "the ball was dug");
    eprintln!("1000 changes in one game.edits call: {ms:.0} ms for 3 ticks");
    assert!(ms < 2000.0, "{ms} ms");
}

#[test]
fn single_edits_are_quick() {
    // 64 blocks a tick, one game.box call each, for 10 ticks.
    let src = r#"
local n = 0
game.on("tick", function()
    if n >= 640 then return end
    for i = 1, 64 do
        local x = n % 40
        local z = n // 40
        game.box({x * 0.5, 1, z * 0.5}, {x * 0.5 + 0.5, 1.5, z * 0.5 + 0.5}, "rock")
        n += 1
    end
end)
"#;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), false);
    let mut core = start(&dir.path().join("game"), &files, &[("place", src)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    core.tick();
    let t = Instant::now();
    for _ in 0..10 {
        core.tick();
    }
    let per = t.elapsed().as_secs_f64() * 1000.0 / 640.0;
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(!info.iter().any(|l| l.contains("cut short")), "{info:?}");
    eprintln!("one game.box call: {per:.3} ms");
    assert!(solid(&core, [19.75, 1.25, 7.75]), "the last block is there");
}

#[test]
fn edits_name_the_change_at_fault_and_change_nothing() {
    let src = r#"
game.on("join", function()
    local ok, e = pcall(game.edits, {
        {min = {0, 1, 0}, max = {1, 2, 1}, material = "rock"},
        {pos = {0, 3, 0}, material = "rock"},
    })
    game.log(e)
    ok, e = pcall(game.edits, {{min = {0, 1, 0}, max = {1, 2, 1}, material = "no_such"}})
    game.log(e)
end)
"#;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), false);
    let mut core = start(&dir.path().join("game"), &files, &[("bad", src)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    core.tick();
    let (info, _) = logs(&mut core);
    assert!(
        info.iter().any(|l| l.contains("game.edits: change 2 of 2: a ball needs a radius")),
        "{info:?}"
    );
    assert!(info.iter().any(|l| l.contains("game.edits: change 1 of 1")), "{info:?}");
    assert!(!solid(&core, [0.5, 1.5, 0.5]), "nothing changed");
}

#[test]
fn saved_worlds_keep_their_changes_after_closing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), true);
    let game = dir.path().join("game");
    {
        let mut core = start(&game, &files, &[("build", BUILD)]);
        core.connect(1, VERSION, "ann", true).unwrap();
        for _ in 0..3 {
            core.tick();
        }
        assert!(core.saves_world());
        assert!(solid(&core, [24.75, 5.75, 24.75]));
        // Closing the game (dropping the server) saves.
    }
    assert!(voxel_net::worldsave::path(&game, "lvl").is_file());

    // A new game on the same folder, with no script building anything.
    let mut core = start(&game, &files, &[]);
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l.contains("put back 1001 changes")), "{info:?}");
    assert!(solid(&core, [20.25, 1.25, 20.25]) && solid(&core, [24.75, 5.75, 24.75]));
    assert!(!solid(&core, [-10.0, -0.5, -10.0]), "the dug hole is still there");
    // More changes, then save again: both sessions' changes are kept, once.
    core.session
        .edit(
            "ann",
            &[serde_json::from_value(json!({"op": "carve", "shape": {"kind": "sphere", "center": [22, 3, 22], "radius": 0.4}})).unwrap()],
            None,
        )
        .unwrap();
    core.save_all();
    drop(core);
    let mut core = start(&game, &files, &[]);
    let (info, _) = logs(&mut core);
    assert!(info.iter().any(|l| l.contains("put back 1002 changes")), "{info:?}");
    assert!(!solid(&core, [22.0, 3.0, 22.0]));

    // A world that does not save starts as built every time.
    let dir2 = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir2.path().join("src")).unwrap();
    let files2 = project(&dir2.path().join("src"), false);
    let game2 = dir2.path().join("game");
    {
        let mut core = start(&game2, &files2, &[("build", BUILD)]);
        core.connect(1, VERSION, "ann", true).unwrap();
        for _ in 0..3 {
            core.tick();
        }
    }
    let core = start(&game2, &files2, &[]);
    assert!(!solid(&core, [20.25, 1.25, 20.25]));
}

#[test]
fn a_slow_step_is_cut_short_and_the_game_goes_on() {
    // Slow on the first tick only; counts ticks after that.
    let slow_once = r#"
local n = 0
game.on("tick", function()
    n += 1
    if n == 1 then
        while true do end
    end
    if n % 10 == 0 then game.log("still here", n, game.time_left() > 0) end
end)
"#;
    // Slow every tick: an endless loop, stopped after a few.
    let endless = r#"game.on("tick", function() while true do end end)"#;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), false);
    let mut core = start(&dir.path().join("game"), &files, &[("endless", endless), ("slow", slow_once)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    // Three rests of two seconds within half a minute: stopped for good.
    for _ in 0..240 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(
        info.iter()
            .any(|l| l.contains("slow.luau ran longer than") && l.contains("cut short")),
        "{info:?}"
    );
    assert!(
        info.iter().any(|l| l == "[slow] still here 20 true"),
        "the slow script runs on: {info:?}"
    );
    assert!(
        err.iter()
            .any(|l| l.contains("endless.luau ran longer than") && l.contains("3 times") && l.contains("rests for 2 seconds")),
        "{err:?}"
    );
    assert!(info.iter().any(|l| l.contains("endless.luau runs again")), "{info:?}");
    assert!(
        err.iter().any(|l| l.contains("endless.luau ran longer than")
            && l.contains("also after resting")
            && l.contains("stopped until the scripts reload")),
        "{err:?}"
    );
    assert!(!err.iter().any(|l| l.contains("slow.luau")), "{err:?}");
}

/// Dev team issue #151: a script that runs out of time three times in a
/// heavy moment rests, then runs again; games hear of it ("overrun"),
/// with the line it was at even inside a pcall.
#[test]
fn a_heavy_moment_does_not_end_the_game() {
    let heavy = r#"
local n = 0
local function grind()
    while true do end
end
game.on("tick", function()
    n += 1
    if n <= 3 then pcall(grind); error("cut") end
    if n % 30 == 0 then game.log("alive", n) end
end)
"#;
    let watch = r#"
game.log("pre", game.preload{rigs = {"player"}})
game.log("missing", (pcall(game.preload, {rigs = {"nope"}})))
local c = game.clips("player")
game.log("clips", c.walk ~= nil and c.walk > 0, c.idle ~= nil, next(game.clips(game.spawn{kind = "prop", name = "box", pos = {3, 0, 3}})) == nil)
game.on("overrun", function(script, at, rest)
    game.log("overrun", script, at, rest)
end)
"#;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), false);
    let mut core = start(&dir.path().join("game"), &files, &[("heavy", heavy), ("watch", watch)]);
    core.connect(1, VERSION, "ann", true).unwrap();
    for _ in 0..150 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(
        err.iter()
            .any(|l| l.contains("heavy.luau ran longer than") && l.contains("rests for 2 seconds")),
        "{err:?}"
    );
    assert!(
        err.iter().any(|l| l.contains("it was at scripts/heavy.luau:4")),
        "the line inside the pcall: {err:?}"
    );
    assert!(info.iter().any(|l| l.contains("heavy.luau runs again")), "{info:?}");
    assert!(info.iter().any(|l| l.starts_with("[heavy] alive")), "it runs again: {info:?}");
    assert!(info.iter().any(|l| l == "[watch] pre 1"), "{info:?}");
    assert!(info.iter().any(|l| l == "[watch] missing false"), "{info:?}");
    // Dev team issue #154: game.clips lists a rig's clips.
    assert!(info.iter().any(|l| l == "[watch] clips true true true"), "{info:?}");
    assert!(
        info.iter()
            .any(|l| l.contains("[watch] overrun heavy scripts/heavy.luau:4") && l.ends_with(" 2")),
        "{info:?}"
    );
}

#[test]
fn pieces_too_big_to_fall_say_so_and_games_can_raise_the_limit() {
    // A 9 x 2 x 9 m slab (162 cubic metres, over the default limit of
    // 128) on one post; the script cuts the post.
    let src = r#"
local n = 0
game.on("tick", function()
    n += 1
    if n == 1 then
        game.edits{
            {min = {30, 0, 30}, max = {31, 4, 31}, material = "rock"},
            {min = {26, 4, 26}, max = {35, 6, 35}, material = "rock"},
        }
    elseif n == 3 then
        game.box({30, 0, 30}, {31, 4, 31}, nil)
    end
end)
"#;
    let run = |src: &str| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        let files = project(&dir.path().join("src"), false);
        let mut core = start(&dir.path().join("game"), &files, &[("cut", src)]);
        core.connect(1, VERSION, "ann", true).unwrap();
        // Big pieces are looked for by another thread, a few ticks long.
        for _ in 0..3 + 1 + voxel_net::falling::LATE_TICKS + 1 {
            core.tick();
        }
        let (info, err) = logs(&mut core);
        assert!(err.is_empty(), "{err:?}");
        let debris = core.sim.entities.values().any(|e| e.kind == "debris");
        (info, debris, solid(&core, [30.5, 5.0, 30.5]))
    };
    let (info, debris, stays) = run(src);
    assert!(
        info.iter()
            .any(|l| l.contains("may be hanging in the air") && l.contains("128 cubic metres")),
        "{info:?}"
    );
    assert!(stays && !debris, "too big: it stays");

    // The same with the limit raised: it falls.
    let (info, debris, stays) = run(&format!("game.set_fall_limit(200)\n{src}"));
    assert!(!info.iter().any(|l| l.contains("may be hanging")), "{info:?}");
    assert!(debris && !stays, "the slab broke off");
}

/// Building a level as the scripts start may take longer than a tick's
/// script time.
#[test]
fn the_tick_that_starts_the_scripts_has_more_time() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let files = project(&dir.path().join("src"), false);
    let src = r#"
local before, n = game.time_left(), 0
while before - game.time_left() < 120 do n += 1 end
game.log("built")
"#;
    let mut core = start(&dir.path().join("game"), &files, &[("level", src)]);
    for _ in 0..3 {
        core.tick();
    }
    let (info, err) = logs(&mut core);
    assert!(err.is_empty(), "{err:?}");
    assert!(info.iter().any(|l| l == "[level] built"), "{info:?}");
}
