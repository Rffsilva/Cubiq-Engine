//! Cars, sheet metal, pipes, cracks and drawings laid onto a bent skin.

use glam::Vec3;
use voxel_clay::model::Model;
use voxel_clay::report::report;
use voxel_clay::{Fine, Mesh, mesh, parse};

fn read(text: &str) -> Model {
    parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn refused(text: &str) -> String {
    match parse(text) {
        Ok(_) => panic!("taken: {text}"),
        Err(e) => e.to_string(),
    }
}

fn made(text: &str) -> Mesh {
    mesh(&read(text), Fine::default())
}

fn kinds(text: &str) -> Vec<(String, usize)> {
    let m = read(text);
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&mesh(&m, Fine::default()), &names, Some(&m));
    r.problems.into_iter().map(|p| (p.kind.to_string(), p.line)).collect()
}

/// Where rays meet the faces, nearest first: distance and colour.
fn hits(m: &Mesh, from: Vec3, way: Vec3) -> Vec<(f32, Vec3)> {
    let mut out = Vec::new();
    for f in 0..m.faces.len() {
        let [a, b, c] = m.corners(f);
        let n = (b - a).cross(c - a).normalize_or_zero();
        let t = (a - from).dot(n) / way.dot(n);
        if n == Vec3::ZERO || !t.is_finite() || t <= 0.0 {
            continue;
        }
        let p = from + way * t;
        if [(a, b), (b, c), (c, a)]
            .iter()
            .all(|(a, b)| (*b - *a).cross(p - *a).dot(n) >= -1e-9)
        {
            let paint = m.faces[f].map(|i| m.paint[i as usize].rgb);
            out.push((t, (paint[0] + paint[1] + paint[2]) / 3.0));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn red(c: Vec3) -> bool {
    c.x > 0.3 && c.y < c.x * 0.4
}

const TOP: &str = "model t\nstyle realistic\ncolor w #ffffff\ncolor k #ff0000\n";

#[test]
fn every_kind_of_car_stands_on_four_wheels_with_its_own_measures() {
    for (kind, long, high) in [
        ("sports", 4.4, 1.17),
        ("saloon", 4.75, 1.45),
        ("wagon", 4.8, 1.48),
        ("van", 5.0, 1.98),
        ("offroad", 4.5, 1.84),
    ] {
        let m = read(&format!("model t\npart c is=car kind={kind}"));
        let of = |what: &str| m.parts.iter().filter(|p| p.name.contains(what)).count();
        assert!(
            of("mirror") == 2,
            "{kind}: {:?}",
            m.parts.iter().map(|p| &p.name).collect::<Vec<_>>()
        );
        assert!(of("tyre") == 4, "{kind}: {}", of("tyre"));
        let (lo, hi) = m
            .items
            .iter()
            .filter(|i| i.op == voxel_clay::model::Op::Add)
            .map(|i| i.bounds())
            .fold((Vec3::MAX, Vec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        assert!(lo.y.abs() < 0.03, "{kind} stands at {}", lo.y);
        assert!((hi.x - lo.x - long).abs() < 0.35, "{kind} is {} long", hi.x - lo.x);
        assert!((hi.y - high).abs() < 0.12, "{kind} is {} high", hi.y);
    }
}

#[test]
fn a_car_takes_other_numbers_and_refuses_an_unknown_kind() {
    let long = |text: &str| {
        let m = read(text);
        let b = m.items.iter().filter(|i| i.op == voxel_clay::model::Op::Add).map(|i| i.bounds());
        b.map(|b| b.1.x).fold(f32::MIN, f32::max) * 2.0
    };
    let more = long("model t\npart c is=car length=5.6") - long("model t\npart c is=car");
    assert!((more - 0.85).abs() < 0.02, "{more}");
    let e = refused("model t\npart c is=car kind=boat");
    assert!(e.contains("line 2") && e.contains("'boat' is no kind of car"), "{e}");
}

#[test]
fn a_line_runs_out_to_a_point_and_grows_branches() {
    let wide = |m: &Mesh, x: f32| {
        // How much of a cut across the line is red, in metres.
        (-200..=200)
            .filter(|k| {
                hits(m, Vec3::new(x, 1.0, *k as f32 * 2e-4), Vec3::NEG_Y)
                    .first()
                    .is_some_and(|h| red(h.1))
            })
            .count() as f32
            * 2e-4
    };
    let plate = format!("{TOP}box size=1,0.1,1 at=0,0.05,0 color=w\n");
    let m = made(&format!("{plate}line -0.4,0.1,0 0.4,0.1,0 straight width=0.02 taper=0,0.4 color=k"));
    let (full, half) = (wide(&m, -0.2), wide(&m, 0.2));
    assert!((full - 0.02).abs() < 0.0015, "{full}");
    assert!((half - 0.01).abs() < 0.0015, "{half}");
    let m = made(&format!("{plate}line -0.4,0.1,0 0.4,0.1,0 straight width=0.004,0.02,0.004 color=k"));
    assert!((wide(&m, 0.0) - 0.02).abs() < 0.0015 && wide(&m, -0.39) < 0.006);
    // Branches are lines of their own.
    let n = |forks: &str| {
        read(&format!("{plate}line -0.4,0.1,0 0.4,0.1,0 width=0.02 {forks} color=k"))
            .items
            .len()
    };
    assert!(n("forks=5") >= n("") + 5, "{} {}", n("forks=5"), n(""));
    assert!(
        refused(&format!(
            "{plate}line 0,0.1,0 0.2,0.1,0 0,0.1,0.2 closed taper=0.1 width=0.01 color=k"
        ))
        .contains("no ends")
    );
    assert!(refused(&format!("{plate}line 0,0.1,0 0.2,0.1,0 width=-0.1 color=k")).contains("line 6"));
}

#[test]
fn crossing_grooves_are_as_deep_as_one() {
    let m = made(&format!(
        "{TOP}box size=1,0.2,1 at=0,0.1,0 color=w\nline -0.3,0.2,0 0.3,0.2,0 straight width=0.04 by=-0.01 color=k\nline 0,0.2,-0.3 0,0.2,0.3 straight width=0.04 by=-0.01 color=k"
    ));
    let deep = |x: f32, z: f32| hits(&m, Vec3::new(x, 1.0, z), Vec3::NEG_Y)[0].0 - 0.8;
    assert!((deep(0.15, 0.0) - 0.01).abs() < 0.0015, "{}", deep(0.15, 0.0));
    assert!((deep(0.0, 0.0) - 0.01).abs() < 0.0015, "{}", deep(0.0, 0.0));
}

#[test]
fn a_pipe_is_open_right_through_with_the_wall_it_says() {
    let m = made(&format!("{TOP}cyl -0.5,0.3,0 0.5,0.3,0 r=0.1 open=0.01 inside=k color=w"));
    // Along the middle nothing is in the way; across there are two walls.
    assert!(hits(&m, Vec3::new(-2.0, 0.3, 0.001), Vec3::X).is_empty());
    let h = hits(&m, Vec3::new(0.013, 2.0, 0.0017), Vec3::NEG_Y);
    assert_eq!(h.len(), 4, "{h:?}");
    assert!((h[1].0 - h[0].0 - 0.01).abs() < 0.002, "{h:?}");
    assert!(red(h[1].1) && !red(h[0].1), "{h:?}");
    assert!(refused(&format!("{TOP}cyl r=0.1 height=1 open=0.2")).contains("open"));
    assert!(refused(&format!("{TOP}ball r=1\ncut cyl r=0.1 height=1 open=0.02")).contains("added"));
}

#[test]
fn corrugated_sheet_waves_on_both_sides_alike() {
    let m = made(
        "model t\nstyle realistic\ncolor s #c0c4c8 surface=corrugated size=0.1 depth=0.02 run=front\nplate rect=1,1 plane=top thick=0.004 at=0,0.5,0 color=s",
    );
    let both: Vec<(f32, f32)> = (-30..30)
        .filter_map(|k| {
            let at = k as f32 * 0.0101 + 0.0003;
            let along = |v: Vec3| {
                let h = hits(&m, v, Vec3::NEG_Y);
                (h.len() == 2).then(|| (h[0].0, h[1].0))
            };
            along(Vec3::new(0.0123, 2.0, at))
        })
        .collect();
    assert!(both.len() > 50, "{}", both.len());
    let high = both.iter().map(|b| b.0).fold(f32::MIN, f32::max) - both.iter().map(|b| b.0).fold(f32::MAX, f32::min);
    // `depth` to each side.
    assert!((high - 0.04).abs() < 0.003, "waves {high} high");
    for (a, b) in both {
        assert!((b - a) < 0.008, "thick {}", b - a);
    }
}

#[test]
fn a_drawing_lies_on_a_bent_skin() {
    let star = "def badge\n  plate 0.05,0.05 -0.05,0.05 -0.05,-0.05 0.05,-0.05 plane=front thick=0.01 color=k\nend\n";
    let ball = format!("{TOP}{star}ball size=1 at=0,0.5,0 color=w\n");
    // Raised by 1 cm, on the front and on the right, no farther than it is wide.
    for (put, from, side) in [
        ("at=0.5,0.5,0", Vec3::new(2.0, 0.5, 0.0), Vec3::Z),
        ("at=0,0.5,0.5 turn=0,0,90", Vec3::new(0.0, 0.5, 2.0), Vec3::X),
    ] {
        let m = made(&format!("{ball}inlay use badge {put} by=0.01"));
        let way = -(from - Vec3::Y * 0.5).normalize();
        let on = hits(&m, from + side * 0.013 + Vec3::Y * 0.011, way)[0];
        let off = hits(&m, from + side * 0.08, way)[0];
        assert!(red(on.1) && !red(off.1), "{put}: {on:?} {off:?}");
        assert!((on.0 - 1.49).abs() < 0.003, "{put}: {}", on.0);
    }
    let plain = made(&format!("{ball}inlay use badge at=0.5,0.5,0 by=0.01 plain"));
    let h = hits(&plain, Vec3::new(2.0, 0.51, 0.01), Vec3::NEG_X)[0];
    assert!(!red(h.1) && (h.0 - 1.49).abs() < 0.003, "{h:?}");
    let e = refused(&format!("{ball}inlay use badge at=0.5,0.5,0 plain"));
    assert!(e.contains("line 9") && e.contains("nothing would show"), "{e}");
    let cut = format!("{TOP}def hole\n  ball size=0.1\n  cut ball size=0.05\nend\nball size=1\ninlay use hole at=0.5,0,0 by=0.01");
    assert!(refused(&cut).contains("without parts, cuts and lines"));
}

#[test]
fn a_sheet_runs_softly_through_many_lines() {
    let m = made(&format!(
        "{TOP}fin 0,1,-0.5 0,1,0 0,1,0.5 to 0.3,1,-0.5 0.3,1,0 0.3,1,0.5 to 0.4,0.5,-0.5 0.4,0.5,0 0.4,0.5,0.5 thick=0.01 color=w"
    ));
    let top = hits(&m, Vec3::new(0.3, 2.0, 0.003), Vec3::NEG_Y);
    assert!((top[0].0 - 1.0).abs() < 0.012, "{top:?}");
    // A fin with one `to` would be nowhere near this place.
    let side = hits(&m, Vec3::new(2.0, 0.501, 0.003), Vec3::NEG_X);
    assert!((side[0].0 - 1.6).abs() < 0.012, "{side:?}");
    let e = refused(&format!("{TOP}fin 0,1,0 0,1,1 to 1,1,0 1,1,1 to 1,0,0 1,0,1 rays=5"));
    assert!(e.contains("rays") && e.contains("line 5"), "{e}");
    let e = refused(&format!("{TOP}fin 0,1,0 0,1,1 to 1,1,0 to 1,0,0 1,0,1"));
    assert!(e.contains("line 2 of this sheet"), "{e}");
}

#[test]
fn taut_forms_and_round_corners_know_their_words() {
    let form = "loft 0,0,0 rect=0.2,0.2 1,0,0 rect=0.4,0.4 plane=front";
    assert!(refused(&format!("{TOP}{form} taut straight")).contains("taut"));
    assert!(refused(&format!("{TOP}loft 0,0,0 0,0 0.2,0 0.2,0.2 1,0,0 plane=front round=0.1,0.1")).contains("3 points"));
    // Pulled sheet does not swing out past the widest outline, a soft one does.
    let wide = |way: &str| {
        let m = read(&format!(
            "{TOP}loft 0,0,0 rect=0.2,0.2 0.3,0,0 rect=1,1 0.6,0,0 rect=1,1 1.6,0,0 rect=0.2,0.2 plane=front {way}"
        ));
        m.items[0].bounds().1.y
    };
    assert!((wide("taut") - 0.5).abs() < 1e-3, "{}", wide("taut"));
    assert!(wide("") > 0.51, "{}", wide(""));
}

#[test]
fn a_cut_that_tears_a_second_wall_is_told() {
    let cup = format!("{TOP}lathe 0.2,0 0.2,0.4 0.18,0.4 0.18,0.02 0,0.02 0,0 color=w\n");
    let torn = |cut: &str| kinds(&format!("{cup}{cut}")).iter().any(|k| k.0 == "torn" && k.1 == 6);
    assert!(torn("cut cyl 0.1,0.2,0 -0.3,0.2,0 r=0.04") || torn("cut cyl 0.3,0.2,0 -0.3,0.2,0 r=0.04"));
    assert!(!torn("cut cyl 0.3,0.2,0 0.1,0.2,0 r=0.04"));
}

#[test]
fn an_indented_part_without_on_is_noted() {
    let note = |text: &str| read(text).notes.iter().any(|n| n.contains("has no `on`") && n.contains("'lid'"));
    assert!(note(
        "model t\npart pot at=0,0,0\n  ball r=0.2\n  part lid at=0,0.2,0\n    ball r=0.1"
    ));
    assert!(!note(
        "model t\npart pot at=0,0,0\n  ball r=0.2\n  part lid on pot at=0,0.2,0\n    ball r=0.1"
    ));
    assert!(!note("model t\npart pot at=0,0,0\n  ball r=0.2\npart lid at=0,0.2,0\n  ball r=0.1"));
}

#[test]
fn a_copy_knows_its_number_in_let_and_in_use() {
    let m = read(
        "model t\ndef knob s=1\n  ball r=s\nend\npart leg copies=3 step=1,0,0\n  let q = 0.1+0.1*i\n  ball r=q\n  use knob s=0.01*(i+1) at=0,1,0",
    );
    let mut r: Vec<f32> = m.items.iter().map(|i| (i.bounds().1.y - i.bounds().0.y) * 0.5).collect();
    r.sort_by(f32::total_cmp);
    let want = [0.01, 0.02, 0.03, 0.1, 0.2, 0.3];
    assert_eq!(r.len(), 6);
    assert!(r.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{r:?}");
}

#[test]
fn a_piece_stops_with_its_own_words() {
    let e = refused(
        "model t\ndef gear teeth=8\n  if teeth<3\n    refuse \"{teeth} teeth are too few\"\n  end\n  ball r=1\nend\nball r=1\nuse gear teeth=2",
    );
    assert!(e.contains("line 9") && e.contains("2 teeth are too few"), "{e}");
}

#[test]
fn a_scroll_curls_both_ways() {
    for (kind, turned) in [("s", true), ("c", false)] {
        let m = read(&format!("model t\nuse scroll height=0.4 kind={kind}"));
        // The end balls: across from each other for an s, on one side for a c.
        let mids: Vec<Vec3> = m
            .items
            .iter()
            .filter(|i| i.word == "ball")
            .map(|i| (i.bounds().0 + i.bounds().1) * 0.5)
            .collect();
        assert_eq!(mids.len(), 2);
        assert!((mids[0].y + mids[1].y).abs() < 1e-3);
        let across = if turned { mids[0].z + mids[1].z } else { mids[0].z - mids[1].z };
        assert!(across.abs() < 1e-3 && mids[0].z.abs() > 1e-3, "{kind}: {mids:?}");
    }
}
