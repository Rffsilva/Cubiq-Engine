//! Two git branches of a game that both make materials, put together again.

use std::path::Path;
use std::process::Command;

use serde_json::json;
use voxel_api::merge::{Merge, Merged};
use voxel_api::ops::EditOp;
use voxel_api::session::clay;
use voxel_api::{Session, SessionConfig};

fn try_git(root: &Path, args: &[&str]) -> bool {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    out.status.success()
}

fn git(root: &Path, args: &[&str]) {
    assert!(try_git(root, args), "git {args:?}");
}

fn commit(root: &Path, m: &str) {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", m]);
}

fn session(d: &Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(d.to_path_buf()),
    })
}

fn open(d: &Path) -> Session {
    let mut s = session(d);
    s.project_open("g").unwrap();
    s
}

fn write(s: &mut Session, name: &str, colour: &str) {
    let text = format!("model {name}\nball size=0.8 at=0,0.4,0 color={colour}");
    let b = clay::build(&text, Default::default(), true).unwrap();
    s.clay_save(name, &b, 40, true).unwrap();
}

/// The colour of every voxel of a prefab, coarse and fine.
fn seen(s: &Session, prefab: &str) -> Vec<String> {
    let all = s.materials().project();
    let colour = |v: &u16| match v {
        0 => String::new(),
        v => all
            .iter()
            .find(|m| m.id == *v)
            .unwrap_or_else(|| panic!("no material {v}"))
            .color
            .clone(),
    };
    let coarse = s.prefab_model(prefab).unwrap();
    let fine = s.prefab_object(prefab).unwrap().1;
    coarse.voxels().iter().chain(fine.voxels().iter()).map(colour).collect()
}

/// A game in the folder `at` of a repository, with one model, a material and
/// two branches from there: `other` and the one checked out.
fn start(d: &Path) {
    let mut s = session(d);
    s.project_create("g", None, "").unwrap();
    write(&mut s, "ball", "#c03030");
    s.material_define("moss", "#4a7a30", 0.8, 0.0, "").unwrap();
    s.material_define("lava", "#ff5a1f", 0.8, 0.5, "").unwrap();
    s.close();
    std::fs::write(d.join(".gitignore"), ".voxel/\n").unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    commit(d, "start");
    git(d, &["branch", "other"]);
}

fn merge(d: &Path) -> Merged {
    let mut s = session(d);
    s.project_merge(&Merge {
        path: Some("g".into()),
        ..Merge::default()
    })
    .unwrap()
}

#[test]
fn models_of_two_branches_keep_their_colours() {
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    start(d);

    let mut s = open(d);
    write(&mut s, "tree", "#30a040");
    s.material_define("lava", "#ff2000", 0.8, 0.5, "").unwrap();
    let tree = seen(&s, "tree");
    let ball = seen(&s, "ball");
    let numbers = std::fs::read(d.join("g/assets/prefabs/tree.toml")).unwrap();
    s.close();
    commit(d, "a tree");

    git(d, &["checkout", "-q", "other"]);
    let mut s = open(d);
    s.material_define("steel", "#a0a0b0", 0.3, 0.0, "").unwrap();
    write(&mut s, "sky", "#3040c0");
    s.material_define("moss", "#5a9a40", 0.8, 0.0, "").unwrap();
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    let ops: Vec<EditOp> = serde_json::from_value(json!([
        {"op": "stamp", "prefab": "sky", "at": [2, 0, 2]},
        {"op": "fill", "shape": {"kind": "sphere", "center": [0, 1, 0], "radius": 1}, "material": "steel"},
    ]))
    .unwrap();
    s.edit("t", &ops, None).unwrap();
    let sky = seen(&s, "sky");
    s.close();
    commit(d, "the sky");

    git(d, &["checkout", "-q", "main"]);
    assert!(!try_git(d, &["merge", "-q", "other"]), "no conflict");
    assert!(session(d).project_open("g").is_err());
    let r = merge(d);
    assert_eq!(r.prefabs, ["sky"]);
    assert_eq!(r.worlds, ["w"]);
    assert!(r.moved.iter().any(|m| m.name == "steel"), "{r:?}");

    let check = |s: &Session| {
        assert_eq!(seen(s, "tree"), tree);
        assert_eq!(seen(s, "ball"), ball);
        assert_eq!(seen(s, "sky"), sky);
        let colour = |n: &str| s.materials().project().iter().find(|m| m.name == n).unwrap().color.clone();
        // Each side changed one of them.
        assert_eq!((colour("moss"), colour("lava")), ("#5a9a40".into(), "#ff2000".into()));
    };
    let mut s = open(d);
    check(&s);
    assert_eq!(std::fs::read(d.join("g/assets/prefabs/tree.toml")).unwrap(), numbers);
    let steel = s.materials().project().iter().find(|m| m.name == "steel").unwrap().id;
    s.world_open("w").unwrap();
    let log = std::fs::read_to_string(d.join("g/worlds/w/journal.jsonl")).unwrap();
    assert!(log.contains(&format!("\"material\":{steel}")), "{log}");
    let placed = s.project_clean(&Default::default()).unwrap();
    assert_eq!(placed.model_files, 0, "{placed:?}");
    s.close();

    // Again: nothing to do. And once it is committed, too.
    let table = std::fs::read(d.join("g/materials.toml")).unwrap();
    for _ in 0..2 {
        let r = merge(d);
        assert!(r.prefabs.is_empty() && r.worlds.is_empty() && r.added == 0, "{r:?}");
        assert_eq!(std::fs::read(d.join("g/materials.toml")).unwrap(), table);
        git(d, &["add", "-A"]);
        try_git(d, &["commit", "-qm", "together"]);
    }
    check(&open(d));
}

#[test]
fn a_merge_committed_with_both_tables_opens_again() {
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    start(d);
    // The same model anew on one side, and its colours in a new one on both.
    let mut s = open(d);
    write(&mut s, "ball", "#30a040");
    let ball = seen(&s, "ball");
    s.close();
    commit(d, "green");
    git(d, &["checkout", "-q", "other"]);
    let mut s = open(d);
    write(&mut s, "twin", "#c03030");
    write(&mut s, "sky", "#3040c0");
    let (twin, sky) = (seen(&s, "twin"), seen(&s, "sky"));
    s.close();
    commit(d, "blue");
    git(d, &["checkout", "-q", "main"]);
    try_git(d, &["merge", "-q", "other"]);
    let file = d.join("g/materials.toml");
    let both: String = std::fs::read_to_string(&file)
        .unwrap()
        .lines()
        .filter(|l| !["<<<<<<<", "=======", ">>>>>>>"].iter().any(|m| l.starts_with(m)))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&file, both).unwrap();
    commit(d, "together");
    let r = merge(d);
    assert!(r.prefabs.contains(&"twin".to_string()), "{r:?}");
    let s = open(d);
    assert_eq!((seen(&s, "ball"), seen(&s, "twin"), seen(&s, "sky")), (ball, twin, sky));
}

#[test]
fn it_says_what_must_come_first() {
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    start(d);
    let ask = |theirs: Option<&str>| {
        let e = session(d).project_merge(&Merge {
            path: Some("g".into()),
            theirs: theirs.map(String::from),
            ours: None,
        });
        e.unwrap_err()
    };
    assert!(ask(None).message.contains("not merging"), "{:?}", ask(None));
    git(d, &["checkout", "-q", "other"]);
    let mut s = open(d);
    write(&mut s, "ball", "#3040c0");
    write(&mut s, "sky", "#3040c0");
    s.close();
    commit(d, "blue");
    git(d, &["checkout", "-q", "main"]);
    assert!(ask(Some("other")).message.contains("not here yet"));
    assert!(ask(Some("nowhere")).message.contains("neither"));
    let mut s = open(d);
    write(&mut s, "ball", "#30a040");
    let ball = seen(&s, "ball");
    s.close();
    commit(d, "green");
    try_git(d, &["merge", "-q", "other"]);
    let e = ask(None);
    assert!(e.message.contains("assets/prefabs/ball.toml"), "{e:?}");
    git(d, &["checkout", "-q", "--ours", "g/assets/prefabs/ball.toml"]);
    merge(d);
    assert_eq!(seen(&open(d), "ball"), ball);
}

#[test]
fn a_picked_and_a_rebased_commit_work_the_same_way() {
    for how in ["cherry-pick", "rebase"] {
        let d = tempfile::tempdir().unwrap();
        let d = d.path();
        start(d);
        let mut s = open(d);
        write(&mut s, "tree", "#30a040");
        let tree = seen(&s, "tree");
        s.close();
        commit(d, "a tree");
        git(d, &["checkout", "-q", "other"]);
        let mut s = open(d);
        write(&mut s, "sky", "#3040c0");
        let sky = seen(&s, "sky");
        s.close();
        commit(d, "the sky");
        if how == "rebase" {
            assert!(!try_git(d, &["rebase", "main"]));
        } else {
            git(d, &["checkout", "-q", "main"]);
            assert!(!try_git(d, &["cherry-pick", "other"]));
        }
        let r = merge(d);
        assert_eq!(r.prefabs, ["sky"], "{how}");
        git(d, &["add", "-A"]);
        git(d, &["-c", "core.editor=true", how, "--continue"]);
        let s = open(d);
        assert_eq!((seen(&s, "tree"), seen(&s, "sky")), (tree, sky), "{how}");
    }
}
