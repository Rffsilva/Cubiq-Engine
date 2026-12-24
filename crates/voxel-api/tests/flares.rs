//! Effects written in Flare in a project: saved, listed, found, replaced.

use voxel_api::{ErrorCode, Session, SessionConfig};

fn effect() -> &'static str {
    voxel_flare::BUILTIN.first().map_or("flare boom", |b| b.1)
}

fn set() -> &'static str {
    voxel_flare::SETS.first().map_or("set fighter", |b| b.1)
}

#[test]
fn effects_and_sets_are_files_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    assert_eq!(s.flare_write("boom", effect(), false).unwrap_err().code, ErrorCode::NoProject);
    s.project_create("g", None, "").unwrap();
    let ready = s.flare_list().unwrap().len();
    assert_eq!(ready, voxel_flare::BUILTIN.len());

    s.flare_write("boom", effect(), false).unwrap();
    s.flare_set_write("fighter", set(), false).unwrap();
    let file = s.project_root().unwrap().join("assets/flares/boom.flare");
    assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), effect().trim());
    let list = s.flare_list().unwrap();
    assert_eq!((list.len(), list[0].name.as_str()), (ready + 1, "boom"), "its own come first");
    assert!(s.flare_set_list().unwrap().iter().any(|x| x.name == "fighter"));
    assert_eq!(s.flare_source("boom", false).unwrap().trim(), effect().trim());

    // Only on purpose.
    assert_eq!(s.flare_write("boom", effect(), false).unwrap_err().code, ErrorCode::AlreadyExists);
    s.flare_write("boom", effect(), true).unwrap();
    for bad in ["", "../boom", "a/b"] {
        assert!(s.flare_write(bad, effect(), false).is_err(), "{bad}");
        assert!(s.flare(bad).is_err(), "{bad}");
    }

    // Read once, and again only when the file changed.
    let first = s.flare("boom").unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &s.flare("boom").unwrap()));
    std::fs::write(&file, format!("{}\n\n", effect())).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first, &s.flare("boom").unwrap()));

    s.flare_delete("boom", false).unwrap();
    s.flare_delete("fighter", true).unwrap();
    assert!(!file.exists());
    let e = s.flare("boom").unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert!(s.flare_delete("boom", false).is_err());
}
