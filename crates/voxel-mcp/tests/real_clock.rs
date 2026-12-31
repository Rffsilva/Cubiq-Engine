//! Dev team issue #307: scripts read the real time (`game.now`,
//! `game.date`), and a play test sets it, so a weekly reset can be tried
//! without waiting for Sunday night.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r#"
local function check()
    local d = game.date()
    if game.world_data("week") ~= d.week_start then
        game.set_world_data("week", d.week_start)
        game.log(string.format("new week %d of %d, weekday %d %02d:%02d", d.week, d.week_year, d.weekday, d.hour, d.minute))
    end
end
game.every(1, check)
"#;

fn step(play: &mut PlaySession, ticks: u64, clock: Option<f64>) {
    play.step(
        &StepSpec {
            ticks,
            inputs: vec![],
            until: None,
            clock,
        },
        &Default::default(),
    )
    .unwrap();
}

fn weeks(play: &PlaySession) -> Vec<String> {
    play.log_tail(200).into_iter().filter(|l| l.contains("new week")).collect()
}

#[test]
fn a_weekly_reset_comes_on_monday_at_midnight() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/main.luau"), SCRIPT).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    // Sunday 27 December 2026, 23:59 UTC.
    let sunday = voxel_net::calendar::parse("2026-12-27T23:59:00Z").unwrap();
    play.set_clock(sunday);
    step(&mut play, 45, None);
    assert_eq!(weeks(&play).len(), 1, "{:?}", play.log_tail(20));
    assert!(weeks(&play)[0].contains("week 52 of 2026, weekday 7 23:59"), "{:?}", weeks(&play));
    // Half a minute later: still Sunday.
    step(&mut play, 900, None);
    assert_eq!(weeks(&play).len(), 1);
    // Thirty seconds more, played tick by tick: Monday, a new week.
    step(&mut play, 960, None);
    let w = weeks(&play);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[1].contains("week 53 of 2026, weekday 1 00:00"), "{w:?}");
    // A week on in one step.
    step(&mut play, 45, Some(7.0 * 86_400.0));
    let w = weeks(&play);
    assert_eq!(w.len(), 3, "{w:?}");
    assert!(w[2].contains("week 1 of 2027, weekday 1 00:00"), "{w:?}");
    // The clock goes on across a restart.
    let before = play.now_utc();
    let play = play.reopen(None).unwrap();
    assert!((play.now_utc() - before).abs() < 1.0, "{} {before}", play.now_utc());
}
