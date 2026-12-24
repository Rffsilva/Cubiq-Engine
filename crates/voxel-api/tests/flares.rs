//! Effects written in Flare in a project: saved, listed, found, replaced.

use voxel_api::{ErrorCode, Session, SessionConfig};

/// A hit.
const BOOM: &str = r##"flare boom "a heavy blow lands"
color main #ffb020
at 0 star size=2.2>3:out life=0.14
at 0 ring size=0.4>4.5:out life=0.35 width=0.5>0.08 face=dir
at 0 spark count=24 speed=6..16 size=0.06 life=0.2..0.4
at 0 light size=8 amount=3>0 life=0.25
"##;

/// Who hits with it.
const FIGHTER: &str = r##"set fighter "yellow and heavy"
color main #ffb020
on hit: boom
"##;

#[test]
fn effects_and_sets_are_files_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    assert!(s.flare_write("boom", BOOM, false).is_err(), "no project is open");
    s.project_create("g", None, "").unwrap();
    let ready = s.flare_list().unwrap().len();
    assert_eq!(ready, voxel_flare::BUILTIN.len());

    s.flare_write("boom", BOOM, false).unwrap();
    s.flare_set_write("fighter", FIGHTER, false).unwrap();
    let file = s.project_root().unwrap().join("assets/flares/boom.flare");
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), BOOM.trim());
    let list = s.flare_list().unwrap();
    assert_eq!((list.len(), list[0].name.as_str()), (ready + 1, "boom"), "its own come first");
    assert!(s.flare_set_list().unwrap().iter().any(|x| x.name == "fighter"));
    assert_eq!(s.flare_source("boom", false).unwrap().trim(), BOOM.trim());

    // Only on purpose.
    assert_eq!(s.flare_write("boom", BOOM, false).unwrap_err().code, ErrorCode::AlreadyExists);
    s.flare_write("boom", BOOM, true).unwrap();
    for bad in ["", "../boom", "a/b"] {
        assert!(s.flare_write(bad, BOOM, false).is_err(), "{bad}");
        assert!(s.flare(bad).is_err(), "{bad}");
    }

    // Read once, and again only when the file changed.
    let first = s.flare("boom").unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &s.flare("boom").unwrap()));
    std::fs::write(&file, format!("{}\n\n", BOOM)).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first, &s.flare("boom").unwrap()));

    let e = s.flare_delete("boom", false).unwrap_err();
    assert!(e.message.contains("fighter"), "a set starts it: {}", e.message);
    s.flare_delete("fighter", true).unwrap();
    s.flare_delete("boom", false).unwrap();
    assert!(!file.exists());
    let e = s.flare("boom").unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert!(s.flare_delete("boom", false).is_err());
}

#[test]
fn an_effect_may_use_others_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.flare_write("boom", BOOM, false).unwrap();
    let twice = "flare twice\nat 0 use boom\nat 0.2 use boom scale=2\n";
    let one = s.flare("boom").unwrap().lines.len();
    s.flare_write("twice", twice, false).unwrap();
    assert_eq!(s.flare("twice").unwrap().lines.len(), 2 * one);
    assert_eq!(s.flare_read(twice).unwrap().lines.len(), 2 * one, "not saved");
    assert!(s.flare_read("flare x\nat 0 use nothing\n").is_err());

    // What it uses changes: so does it.
    s.flare_write("boom", "flare boom\nat 0 star size=1 life=0.1\n", true).unwrap();
    assert_eq!(s.flare("twice").unwrap().lines.len(), 2);
    let e = s.flare_delete("boom", false).unwrap_err();
    assert!(e.message.contains("twice"), "{}", e.message);
    assert!(s.flare_write("boom", "flare boom\nat 0 use boom\n", true).is_err(), "itself");
    assert_eq!(s.flare("boom").unwrap().lines.len(), 1, "the good one is still there");
    s.flare_delete("twice", false).unwrap();
    s.flare_delete("boom", false).unwrap();
}

#[test]
fn a_blade_s_trail_is_judged_on_something_that_moves() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    let cut = "flare cut\nloop 0.5\nat 0 slash on=here size=0.1 long=0.16 life=0.2\n";
    let (_, r) = s.flare_write("cut", cut, false).unwrap();
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}
