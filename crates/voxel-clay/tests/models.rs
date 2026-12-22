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
            cells: 22.0,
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
        let make = || Ready::new(quick(&read(text)));
        let l = compare(&make(), &make());
        assert!(l.score > 99.5, "{text}: {l:?}");
    }
}

#[test]
fn a_stroke_lands_on_the_skin_and_works_it() {
    // Placed 3 cm above the ball, it still raises or dents the top.
    let top = |line: &str| {
        let m = read(&format!("model t\nball size=1\n{line}"));
        mesh(&m, Fine::default()).bounds().1.y
    };
    let plain = top("");
    let stroke = "tube -0.2,0.5,0 0,0.53,0 0.2,0.5,0 r=0.06 by=0.02";
    let up = top(&format!("raise {stroke}")) - plain;
    assert!((up - 0.02).abs() < 0.005, "raised by {up}");
    let m = read(&format!("model t\nball size=1\ndent {stroke}"));
    let f = voxel_clay::field::Field::new(&m);
    let d = f.whole(glam::Vec3::new(0.0, 0.49, 0.0), 1.0);
    assert!((0.005..0.02).contains(&d), "dented to {d}");
}

#[test]
fn many_shapes_feel_the_same_with_and_without_the_grid() {
    // One group of 40 balls, against the same balls in pieces too small
    // to get a grid.
    let ball = |i: i32| format!("ball at={},{},0 size=0.2 blend=0", i % 8, i / 8);
    let all: Vec<String> = (0..40).map(ball).collect();
    let big = read(&format!("model t\n{}\npaint ball at=0,0,0 size=0.05", all.join("\n")));
    let f = voxel_clay::field::Field::new(&big);
    for i in 0..500 {
        let p = glam::Vec3::new((i * 37 % 80) as f32 * 0.1 - 0.4, (i * 13 % 50) as f32 * 0.1 - 0.3, 0.03);
        let near = (0..40)
            .map(|i| (p - glam::Vec3::new((i % 8) as f32, (i / 8) as f32, 0.0)).length() - 0.1)
            .fold(f32::MAX, f32::min);
        let d = f.whole(p, 10.0);
        assert!((d - near).abs() < 0.01, "{p}: {d} is not {near}");
    }
}

#[test]
fn a_baked_ball_faces_outward_everywhere() {
    let m = read("model t\nstyle realistic\ncolor s #a05040 surface=skin\nball size=1 color=s");
    let b = voxel_clay::bake::bake(
        &m,
        Fine {
            cells: 24.0,
            ..Fine::default()
        },
        600,
        256,
    );
    assert!(b.mesh.faces.len() <= 600 && !b.mesh.faces.is_empty());
    for f in 0..b.mesh.faces.len() {
        let c = b.mesh.corners(f);
        let mid = (c[0] + c[1] + c[2]) / 3.0;
        let (paint, n, open) = b.look(f, [1.0 / 3.0; 3]);
        assert!(n.dot(mid.normalize()) > 0.6, "face {f} looks {n}");
        assert!(paint.rgb.x > 0.15 && open > 0.3, "face {f}: {paint:?} {open}");
    }
}

#[test]
fn a_wide_thin_floor_does_not_vanish() {
    // It once fell between two rows of the grid it is felt on.
    let me = quick(&read("model lot\nbox size=36,0.02,36 at=0,0.24,0"));
    let area: f32 = (0..me.faces.len()).map(|f| me.normal(f).length() * 0.5).sum();
    assert!((area - 2.0 * 36.0 * 36.0).abs() < 30.0, "{area}");
}

#[test]
fn a_copy_does_not_close_what_is_open() {
    // A flat ring is no disc, a tray without a bottom no box.
    let square = |s: f32| [[-s, -s], [-s, s], [s, s], [s, -s]];
    let mut ring = Mesh::default();
    for s in [1.0, 0.8] {
        for y in [0.0, 0.05] {
            ring.at.extend(square(s).map(|p| glam::Vec3::new(p[0], y, p[1])));
        }
    }
    for k in 0..4u32 {
        let j = (k + 1) % 4;
        let mut quad = |a: u32, b: u32, c: u32, d: u32| ring.faces.extend([[a, b, c], [a, c, d]]);
        quad(4 + k, 4 + j, 12 + j, 12 + k); // top
        quad(j, k, 8 + k, 8 + j); // bottom
        quad(k, j, 4 + j, 4 + k); // outside
        quad(8 + j, 8 + k, 12 + k, 12 + j); // inside
    }
    ring.paint = vec![Default::default(); ring.at.len()];
    ring.part = vec![0; ring.faces.len()];
    ring.crease = vec![1.0; ring.faces.len()];
    let area = |m: &Mesh| (0..m.faces.len()).map(|f| m.normal(f).length() * 0.5).sum::<f32>();
    let o = original::Original {
        faces: ring.faces.len(),
        mesh: ring,
        names: vec!["ring".into()],
    };
    let c = copy(&o, "ring", Options::default());
    let k = area(&mesh(&read(&c.text), Fine::default())) / area(&o.mesh);
    assert!((k - 1.0).abs() < 0.05, "{k}\n{}", c.text);
}
