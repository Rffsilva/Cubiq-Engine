//! Games made by old releases, with what a player saved in them, still
//! open and still have everything (`compat/games/<version>`, made by the
//! real old program with `scripts/keep-game.sh`). They are never edited to
//! make this test pass: they stand for what people have on their disks.

use std::path::{Path, PathBuf};

use voxel_api::{Session, SessionConfig};
use voxel_net::VERSION;
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::ScriptRules;

fn kept() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/games");
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    v.retain(|p| p.is_dir());
    v.sort();
    v
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

/// Files that could not be read are moved aside; here there must be none.
fn set_aside(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(set_aside(&p));
        } else if p.extension().is_some_and(|x| x == "bad") {
            out.push(p);
        }
    }
    out
}

/// A player comes back to the game; what the game says about its saves.
fn play(s: &Session, dir: &Path, what: &str) -> String {
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(dir, &world, files, "test").unwrap();
    let root = s.project_root().unwrap();
    let rules = ScriptRules::from_project(&root).unwrap();
    // A busy test machine must not cut a script short.
    core.rules = Some(Box::new(rules.with_tick_budget(std::time::Duration::from_secs(20))));
    core.connect(1, VERSION, "bot1", true).unwrap();
    let mut said = None;
    for _ in 0..90 {
        core.tick();
        core.take_outgoing();
        for l in core.log.drain(..) {
            if let LogLine::Error(e) = l {
                panic!("{what}: {e}");
            }
            let text = format!("{l:?}");
            if let Some(i) = text.find("kept: ") {
                said = Some(text[i..].trim_end_matches([')', '"', '}', ' ']).to_string());
            }
        }
    }
    core.save_all();
    said.unwrap_or_else(|| panic!("{what}: the script did not run"))
}

#[test]
fn games_and_saves_of_old_releases_still_work() {
    let games = kept();
    assert!(games.len() >= 2, "{games:?}");
    for kept in games {
        let what = format!("the game kept from {}", kept.file_name().unwrap().to_string_lossy());
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("projects/game");
        copy(&kept.join("game"), &root);
        let server = tmp.path().join("server");
        copy(&kept.join("saves"), &server.join("saves"));

        let mut s = Session::new(SessionConfig {
            projects_root: Some(tmp.path().join("projects")),
        });
        s.project_open(root.to_str().unwrap()).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let report = s.project_validate().unwrap();
        assert!(report.ok, "{what}: {:?}", report.issues);
        let world = s.project_info().unwrap().default_world.unwrap();
        s.world_open(&world).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let problems = voxel_script::check(&voxel_script::load_dir(&s.project_root().unwrap()).unwrap());
        assert!(problems.is_empty(), "{what}: {problems:?}");

        // What it said when it was made, on the player's first visit. The
        // second time round, what this engine saved is read back.
        let first = std::fs::read_to_string(kept.join("said.txt")).unwrap();
        for visit in 2..=3 {
            let want = first.trim().replace("visit 1,", &format!("visit {visit},"));
            assert_eq!(play(&s, &server, &what), want, "{what}");
            assert_eq!(set_aside(&server), Vec::<PathBuf>::new(), "{what}");
        }
    }
}
