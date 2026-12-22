//! The examples and the kit build, keep their counts, and come through a
//! copy and a file unharmed.

use voxel_clay::compare::{Ready, compare};
use voxel_clay::matcher::{Options, copy};
use voxel_clay::model::Model;
use voxel_clay::report::report;
use voxel_clay::{EXAMPLES, Fine, Mesh, glb, lang, mesh, original, parse, parse_with, styles};

fn quick(m: &Model) -> Mesh {
    mesh(
        m,
        Fine {
            cells: 36.0,
            ..Fine::default()
        },
    )
}

fn read(text: &str) -> Model {
    parse(text).unwrap_or_else(|e| panic!("{e}\n{}", &text[..text.len().min(200)]))
}

/// Builds each on its own thread, since the big ones take a while.
fn together<T: Sync>(all: &[T], one: impl Fn(&T) + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(t) = all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    one(t);
                }
            });
        }
    });
}

#[test]
fn the_examples_have_what_they_mean() {
    together(EXAMPLES, |(name, text)| {
        let m = read(text).posed();
        let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
        let r = report(&quick(&m), &names, Some(&m));
        assert_eq!(r.wrong(), 0, "{name}:\n{}", r.text(false, false));
    });
}

/// A model of one kit piece, given each colour the messages ask for. The
/// advice in a message is followed as written, so it is tested too.
fn piece(line: &str) -> Model {
    let mut colors = String::new();
    for _ in 0..20 {
        match parse(&format!("model test\n{colors}{line}")) {
            Ok(m) => return m,
            Err(e) => {
                let e = e.to_string();
                let advice = e.split("add a line: ").nth(1).and_then(|a| a.split(" (").next());
                let advice = advice.unwrap_or_else(|| panic!("{line}: {e}"));
                colors += &format!("{advice}\n");
            }
        }
    }
    panic!("{line}: still asks for colours after\n{colors}");
}

#[test]
fn every_piece_of_the_kit_builds() {
    together(lang::kit(), |d| {
        let m = piece(&format!("use {}", d.name));
        assert!(!quick(&m).faces.is_empty(), "{} is empty", d.name);
    });
}

#[test]
fn every_style_builds() {
    together(styles(), |s| {
        let m = parse_with("model test\ncolor skin #d0a080\nbody human", Some(s)).unwrap();
        assert!(!quick(&m).faces.is_empty(), "nothing in style {}", s.name);
    });
}

#[test]
fn the_guide_is_filled_in() {
    let g = voxel_clay::language();
    assert!(!g.contains("STYLES_TABLE") && !g.contains("STYLE_KEYS") && !g.contains("KIT_TABLE"));
}

#[test]
fn a_file_comes_back_the_same_and_copies_well() {
    let m = read(
        "model chair\nbox at=0,0.45,0 size=0.45,0.05,0.45 color=#8a5a30\nbox at=-0.2,0.75,0 size=0.05,0.6,0.45 color=#703018\ncyl r=0.025 height=0.45 base at=0.19,0,0.19 color=#8a5a30\ncyl r=0.025 height=0.45 base at=0.19,0,-0.19 color=#8a5a30\ncyl r=0.025 height=0.45 base at=-0.19,0,0.19 color=#8a5a30\ncyl r=0.025 height=0.45 base at=-0.19,0,-0.19 color=#8a5a30",
    );
    let me = mesh(&m, Fine::default());
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("chair.glb");
    std::fs::write(&p, glb::glb(&me, &m)).unwrap();
    let o = original::load(&p).unwrap();
    let same = compare(&Ready::new(me), &Ready::new(o.mesh.clone()));
    assert!(same.score > 95.0, "the file changed it: {}", same.score);
    let c = copy(&o, "chair", Options::default());
    let again = compare(&Ready::new(mesh(&read(&c.text), Fine::default())), &Ready::new(o.mesh));
    assert!(again.score > 90.0, "the copy is off: {}", again.score);
}

#[test]
fn the_report_finds_a_loose_and_a_missing_part() {
    let m = read(
        "model t\nmeant wheel=4\nbox size=2,0.5,1 at=0,0.6,0\npart wheel at=0.7,0.3,0.5 pair\n  cyl r=0.3 height=0.15 aim=right\npart moon at=0,3,0\n  ball size=0.4",
    );
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&quick(&m), &names, Some(&m));
    assert!(r.problems.iter().any(|p| p.kind == "count" && p.text.contains("there are 2")));
    assert!(r.problems.iter().any(|p| p.kind == "floating" && p.text.contains("'moon'")));
}

#[test]
fn a_model_is_just_like_itself() {
    // A thin sheet too, which all but vanishes when seen from the side.
    for text in ["model t\nball size=1", "model t\nbox size=1,0.004,1"] {
        let make = || Ready::new(mesh(&read(text), Fine::default()));
        let l = compare(&make(), &make());
        assert!(l.score > 99.5, "{text}: {l:?}");
    }
}
