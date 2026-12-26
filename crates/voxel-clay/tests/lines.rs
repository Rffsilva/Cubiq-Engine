//! Lines, inlays, things along a curve, and what goes with them.

use glam::Vec3;
use voxel_clay::model::Model;
use voxel_clay::report::report;
use voxel_clay::{Fine, Mesh, mesh, parse, smooth};

fn read(text: &str) -> Model {
    parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn refused(text: &str) -> String {
    match parse(text) {
        Ok(_) => panic!("taken: {text}"),
        Err(e) => e.to_string(),
    }
}

fn problems(text: &str) -> Vec<(String, usize)> {
    let m = read(text);
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&mesh(&m, Fine::default()), &names, Some(&m));
    r.problems.into_iter().map(|p| (p.kind.to_string(), p.line)).collect()
}

/// The colour and the place where a ray meets the faces first.
fn hit(m: &Mesh, from: Vec3, way: Vec3) -> Option<(Vec3, Vec3)> {
    let mut best: Option<(f32, Vec3)> = None;
    for f in 0..m.faces.len() {
        let [a, b, c] = m.corners(f);
        let n = (b - a).cross(c - a).normalize_or_zero();
        if n == Vec3::ZERO {
            continue;
        }
        let t = (a - from).dot(n) / way.dot(n);
        let p = from + way * t;
        let inside = [(a, b), (b, c), (c, a)]
            .iter()
            .all(|(a, b)| (*b - *a).cross(p - *a).dot(n) >= -1e-9);
        if t > 0.0 && inside && best.is_none_or(|b| t < b.0) {
            let paint = m.faces[f].map(|i| m.paint[i as usize].rgb);
            best = Some((t, (paint[0] + paint[1] + paint[2]) / 3.0));
        }
    }
    best.map(|(t, rgb)| (from + way * t, rgb))
}

const BALL: &str = "model t\nstyle realistic\ncolor w #ffffff\ncolor k #ff0000\nball size=1 at=0,0.5,0 color=w\n";

fn red(c: Vec3) -> bool {
    c.x > 0.3 && c.y < c.x * 0.4
}

#[test]
fn a_thin_line_is_whole_and_as_wide_as_it_says() {
    // Its places are 3 cm off the ball; it is far thinner than a face.
    let m = read(&format!("{BALL}line 0,0.5,-0.53 0.53,0.5,0 0,0.5,0.53 width=0.006 color=k"));
    let made = mesh(&m, Fine::default());
    for deg in -80..=80 {
        let (s, c) = (deg as f32).to_radians().sin_cos();
        let look = |up: f32| hit(&made, Vec3::new(c, 0.5 + up, s), Vec3::new(-c, 0.0, -s)).unwrap().1;
        assert!(red(look(0.0)), "broken at {deg}: {}", look(0.0));
        assert!(!red(look(0.005)) && !red(look(-0.005)), "too wide at {deg}");
    }
}

#[test]
fn faces_cut_by_lines_stay_closed() {
    for line in [
        "",
        "line 0,0.5,-0.53 0.53,0.5,0 0,0.5,0.53 width=0.006 color=k",
        "line 0,0.5,-0.53 0.53,0.5,0 0,0.5,0.53 width=0.006 color=k by=0.004",
        "seam 0.4,0.2,0 0.4,0.9,0 width=0.01",
        "inlay ball size=0.2 at=0.4,0.6,0.3 color=k by=0.01",
    ] {
        let made = mesh(&read(&format!("{BALL}{line}")), Fine::default());
        let mut edges = std::collections::HashMap::new();
        for f in &made.faces {
            for k in 0..3 {
                let key = |i: u32| made.at[i as usize].to_array().map(|x| (x + 0.0).to_bits());
                let (a, b) = (key(f[k]), key(f[(k + 1) % 3]));
                if a != b {
                    *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
                }
            }
        }
        // Sides without a twin lie along another such side: no gap to see.
        let open: Vec<[Vec3; 2]> = edges
            .iter()
            .filter(|e| *e.1 != 0)
            .map(|((a, b), _)| [a, b].map(|p| Vec3::from(p.map(f32::from_bits))))
            .collect();
        for (i, [a, b]) in open.iter().enumerate() {
            let mid = (*a + *b) * 0.5;
            let near = |(j, [p, q]): (usize, &[Vec3; 2])| {
                let t = ((mid - *p).dot(*q - *p) / (*q - *p).length_squared()).clamp(0.0, 1.0);
                if i == j { f32::MAX } else { p.lerp(*q, t).distance(mid) }
            };
            let gap = open.iter().enumerate().map(near).fold(f32::MAX, f32::min);
            assert!(gap < 2e-5, "{line}: a gap of {gap} at {mid}, {} open sides", open.len());
        }
    }
}

#[test]
fn a_line_is_whole_in_voxels_and_pictures() {
    let m = read(&format!("{BALL}line 0.3,0.2,-0.4 0.5,0.55,0 0.3,0.8,0.4 width=0.004 color=k"));
    let cell = 0.02;
    let v = voxel_clay::voxels::voxels(&m, cell, false);
    let on: Vec<_> = v.cells.iter().filter(|c| red(c.1.rgb)).map(|c| c.0).collect();
    assert!(on.len() > 40, "{}", on.len());
    // From any one of them you get to all others, cell by cell.
    let (mut seen, mut next) = (std::collections::HashSet::from([on[0]]), vec![on[0]]);
    while let Some(p) = next.pop() {
        for q in &on {
            if (*q - p).abs().max_element() <= 1 && seen.insert(*q) {
                next.push(*q);
            }
        }
    }
    assert_eq!(seen.len(), on.len());
    // In a baked picture every column of a band the line crosses has it.
    let m = read(&format!("{BALL}line 0,0.5,-0.53 0.53,0.5,0 0,0.5,0.53 width=0.004 color=k"));
    let b = voxel_clay::bake::bake(&m, Fine::default(), 2000, 1024);
    let mut found = [false; 30];
    for f in 0..b.mesh.faces.len() {
        let c = b.mesh.corners(f);
        for i in 0..=60 {
            for j in 0..=60 - i {
                let w = [i as f32 / 60.0, j as f32 / 60.0, (60 - i - j) as f32 / 60.0];
                let p = c[0] * w[0] + c[1] * w[1] + c[2] * w[2];
                let deg = p.z.atan2(p.x).to_degrees() + 75.0;
                if (p.y - 0.5).abs() < 0.006 && (0.0..150.0).contains(&deg) && red(b.look(f, w).0.rgb) {
                    found[(deg / 5.0) as usize] = true;
                }
            }
        }
    }
    assert!(found.iter().all(|f| *f), "{found:?}");
}

#[test]
fn a_line_stands_out_or_lies_in_as_far_as_it_says() {
    let up = |by: &str| {
        let m = read(&format!("{BALL}line 0.5,0.5,-0.2 0.52,0.5,0 0.5,0.5,0.2 width=0.02 color=k {by}"));
        let made = mesh(&m, Fine::default());
        hit(&made, Vec3::new(2.0, 0.5, 0.01), -Vec3::X).unwrap().0.x - 0.5
    };
    assert!(up("").abs() < 0.0015, "{}", up(""));
    assert!((up("by=0.01") - 0.01).abs() < 0.003, "{}", up("by=0.01"));
    assert!((up("by=-0.01") + 0.01).abs() < 0.003, "{}", up("by=-0.01"));
    // A seam needs no colour and is pressed in.
    let m = read(&format!("{BALL}seam 0.5,0.5,-0.2 0.52,0.5,0 0.5,0.5,0.2 width=0.02"));
    let made = mesh(&m, Fine::default());
    let (p, _) = hit(&made, Vec3::new(2.0, 0.5, 0.01), -Vec3::X).unwrap();
    assert!((-0.012..-0.005).contains(&(p.x - 0.5)), "{p}");
}

#[test]
fn an_inlay_follows_the_curve() {
    let text = format!(
        "{BALL}color g #a0d0ff clear=0.7\ninlay plate -0.1,0.4 0.1,0.4 0.1,0.6 -0.1,0.6 plane=front at=0.45,0,0 color=k by=0.01\n\
         inlay ball size=0.2 at=0,0.5,0.5 color=g"
    );
    let m = read(&text);
    let made = mesh(&m, Fine::default());
    let look = |up: f32, right: f32| hit(&made, Vec3::new(2.0, up, right), -Vec3::X).unwrap();
    for (u, r) in [(0.5, 0.0), (0.42, 0.08), (0.58, -0.08), (0.42, -0.08)] {
        let (p, c) = look(u, r);
        let far = (p - Vec3::Y * 0.5).length() - 0.5;
        assert!(red(c) && (0.005..0.014).contains(&far), "{u},{r}: {c} {far}");
    }
    assert!(!red(look(0.5, 0.13).1) && !red(look(0.37, 0.0).1));
    // Nothing of it comes out on the far side.
    assert!(!red(hit(&made, Vec3::new(-2.0, 0.5, 0.0), Vec3::X).unwrap().1));
    // Glass on a solid body is not a hole, and shines.
    let i = (0..made.at.len()).min_by(|a, b| {
        let d = |i: usize| made.at[i].distance(Vec3::new(0.0, 0.5, 0.5));
        d(*a).total_cmp(&d(*b))
    });
    let p = &made.paint[i.unwrap()];
    assert!(p.clear == 0.0 && p.rough <= 0.08, "{p:?}");
}

#[test]
fn lines_say_what_is_wrong_and_where() {
    for (line, says) in [
        ("line 0,0,0 1,0,0 color=k", "width"),
        ("line 0,0,0 1,0,0 width=0.01", "color"),
        ("line 0,0,0 width=0.01 color=k", "two"),
        ("paint line 0,0,0 1,0,0 width=0.01 color=k", "line"),
        ("tube nowhere r=0.1", "name of a path"),
        ("path back 0,0,0 1,0,0", "back"),
        ("path p helix height=1", "r"),
        ("ball size=0.1 copies=3 along=0,0,0", "along"),
        ("ball size=0.1 copies=3 along=0,0,0 1,0,0 step=1,0,0", "step"),
    ] {
        let e = refused(&format!("{BALL}{line}"));
        assert!(e.contains("line 6") && e.contains(says), "{line}: {e}");
    }
}

#[test]
fn copies_stand_along_a_curve_and_turn_with_it() {
    // From the first place to the last, evenly, looking along it.
    let m = read("model t\nbox size=0.1 at=0,0.2,0 copies=5 along=0,1,0 2,1,0");
    let at: Vec<Vec3> = m.items.iter().map(|i| i.frame.translation.into()).collect();
    for (i, p) in at.iter().enumerate() {
        assert!(p.distance(Vec3::new(i as f32 * 0.5, 1.2, 0.0)) < 1e-3, "{p}");
    }
    let front = |m: &Model, i: usize| m.items[i].frame.transform_vector3(Vec3::X).normalize();
    // Up a slope: turned with it, or level.
    let m = read("model t\nbox size=0.1 copies=3 along=0,0,0 1,1,0");
    assert!((front(&m, 1).y - 0.707).abs() < 0.01, "{}", front(&m, 1));
    let m = read("model t\nbox size=0.1 copies=3 along=0,0,0 1,1,0 level");
    assert!(front(&m, 1).distance(Vec3::X) < 1e-3, "{}", front(&m, 1));
    // A named helix: half a turn on, it is on the other side, half as high.
    let m = read("model t\npath coil helix r=1 height=2 turns=1\nbox size=0.1 copies=5 along=coil level");
    let p = |i: usize| Vec3::from(m.items[i].frame.translation);
    assert!(
        p(0).distance(Vec3::X) < 0.01 && p(1).distance(Vec3::new(0.0, 0.5, 1.0)) < 0.02,
        "{} {}",
        p(0),
        p(1)
    );
    assert!(p(2).distance(Vec3::new(-1.0, 1.0, 0.0)) < 0.02 && p(4).distance(Vec3::new(1.0, 2.0, 0.0)) < 0.01);
    assert!(front(&m, 2).distance(-Vec3::Z) < 0.05, "{}", front(&m, 2));
    // A tube takes the same name and is as long as the way.
    let m = read("model t\npath coil helix r=1 height=2 turns=1\ntube coil r=0.05");
    let d = |x: f32, y: f32, z: f32| m.items[0].distance(Vec3::new(x, y, z));
    assert!(d(-1.0, 1.0, 0.0) < -0.04 && d(0.0, 1.0, 0.0) > 0.8);
}

#[test]
fn a_word_makes_an_outline_and_a_half_gets_its_twin() {
    let m = read("model t\nloft 0,0,0 rect=2,1 0,1,0 ellipse=1,1");
    let d = |m: &Model, x, y, z| m.items[0].distance(Vec3::new(x, y, z));
    assert!(d(&m, 0.95, 0.02, 0.45) < 0.0 && d(&m, 0.95, 0.02, 0.55) > 0.0);
    assert!(d(&m, 0.47, 0.98, 0.0) < 0.0 && d(&m, 0.4, 0.98, 0.4) > 0.02);
    // Half of a roof, drawn from its ridge.
    let m = read("model t\nplate 0,1 1,0 0,0 plane=front thick=0.2 mirror");
    assert!(d(&m, 0.0, 0.1, 0.8) < 0.0 && d(&m, 0.0, 0.1, -0.8) < 0.0 && d(&m, 0.0, 0.5, -0.7) > 0.05);
    // Bent by a quarter, the end stands square to the way there.
    let m = read("model t\nloft 0,0,0 ellipse=0.2,0.2 0,1,0 1,1,0 straight follow");
    assert!(d(&m, 0.9, 1.08, 0.0) < 0.0 && d(&m, 0.9, 1.12, 0.0) > 0.0 && d(&m, 0.0, 0.3, 0.12) > 0.0);
    // A pipe with round corners cuts the corner.
    let pipe = |w: &str| d(&read(&format!("model t\ntube 0,0,0 0,1,0 1,1,0 r=0.05 {w}")), 0.0, 1.0, 0.0);
    assert!(pipe("straight") < -0.04 && pipe("round=0.3") > 0.05, "{}", pipe("round=0.3"));
}

#[test]
fn colours_by_number_and_for_anywhere() {
    let names = "model t\ncolor a #ff0000\ncolor b #00ff00\ncolor c #0000ff\n";
    let of = |m: &Model| m.items.iter().map(|i| m.colours[i.colour].name.clone()).collect::<Vec<_>>();
    let m = read(&format!("{names}ball size=0.1 copies=5 step=1,0,0 color=a,b,c"));
    assert_eq!(of(&m), ["a", "b", "c", "a", "b"]);
    let m = read(&format!("{names}for k 1..3\nball size=0.1 at=k,0,0 color=pick(k,a,b,c)\nend"));
    assert_eq!(of(&m), ["b", "c", "a"]);
    let e = refused(&format!("{names}ball size=0.1 color=pick(1,a,zz)"));
    assert!(e.contains("line 5") && e.contains("zz"), "{e}");
}

#[test]
fn the_report_finds_what_is_buried_and_what_misses() {
    let p = problems(&format!(
        "{BALL}ball size=0.1 at=0.3,0.6,0.1 color=k pair\nball size=0.1 at=0.47,0.6,0.1 color=k pair\n\
         dent tube 0,3,0 0,3,1 r=0.02\npaint ball size=0.1 at=0,2,0 color=k\npaint ball size=0.1 at=0.5,0.5,0 color=k\n\
         line 0.5,0.5,-0.1 0.5,0.5,0.1 width=0.01 color=k"
    ));
    let of = |kind: &str| p.iter().filter(|p| p.0 == kind).map(|p| p.1).collect::<Vec<_>>();
    assert_eq!(of("buried"), [6], "{p:?}");
    assert_eq!(of("misses"), [8, 9], "{p:?}");
}

#[test]
fn the_files_say_how_polished_it_is() {
    let m = read(
        "model t\ncolor c #e8eaee metal=1 rough=0.05\ncolor p #a01420 rough=0.1\nball size=1 color=c\npart b at=2,0,0\nball size=1 color=p",
    );
    let file = voxel_clay::glb::glb(&mesh(&m, Fine::default()), &m);
    let said = String::from_utf8_lossy(&file);
    for v in [
        r#""metallicFactor":1,"roughnessFactor":0.05"#,
        r#""metallicFactor":0,"roughnessFactor":0.1"#,
    ] {
        assert!(said.contains(v), "{v}");
    }
    let s = smooth::smooth(
        &m,
        smooth::Care {
            faces: 2000,
            dots: 256,
            copies: 4,
        },
    )
    .unwrap();
    let share = |rough: u8, metal: u8| {
        let near = |d: &&[u8]| d[1].abs_diff(rough) < 4 && d[2].abs_diff(metal) < 4;
        s.shine.chunks(3).filter(near).count() * 3 * 5 > s.shine.len()
    };
    assert!(share(13, 255) && share(26, 0));
    // Drawn, the upper half of a chrome ball shows the sky, the lower the ground.
    let m = read("model t\nstyle realistic\ncolor c #e8eaee metal=1 rough=0.05\nball size=1 color=c");
    let v = voxel_clay::draw::View {
        width: 100,
        height: 100,
        pitch: 0.0,
        ground: false,
        ..Default::default()
    };
    let made = mesh(&m, Fine::default());
    let pic = voxel_clay::draw::draw(&made, &v, &m.style);
    let sum = |y: usize| pic.rgb[(y * 100 + 50) * 3..][..3].iter().map(|c| *c as i32).sum::<i32>();
    assert!(sum(35) > sum(60) + 120, "{} {}", sum(35), sum(60));
}

#[test]
fn feathers_are_a_surface() {
    let m = read("model t\nstyle realistic\ncolor f #808080 surface=feathers size=0.1\nball size=1 color=f");
    let made = mesh(&m, Fine::default());
    let light = made.paint.iter().map(|p| p.rgb.x);
    let (lo, hi) = light.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    assert!(hi > lo * 1.3, "{lo} {hi}");
    assert!(refused("model t\ncolor f #808080 surface=fethers\nball size=1").contains("feathers"));
}

#[test]
fn pictures_show_use_where_the_style_wants_it() {
    // How much the brightness changes from dot to dot of the same colour.
    let uneven = |text: &str| {
        let care = smooth::Care {
            faces: 500,
            dots: 256,
            copies: 1,
        };
        let s = smooth::smooth(&read(text), care).unwrap();
        let dots: Vec<f32> = s.colour.chunks(3).map(|c| c[1] as f32).collect();
        let near: Vec<f32> = dots.windows(2).map(|w| (w[0] - w[1]).abs()).filter(|d| *d < 40.0).collect();
        near.iter().sum::<f32>() / near.len() as f32
    };
    let made = |patina: &str, rough: &str| {
        uneven(&format!(
            "model t\nstyle realistic {patina}\ncolor c #6a5a50 rough={rough}\nbox size=1 color=c"
        ))
    };
    let (used, new) = (made("", "0.9"), made("patina=0", "0.9"));
    assert!(used > new * 1.3, "{used} {new}");
    // Paint that shines stays clean.
    let shiny = made("", "0.2");
    assert!(shiny < used * 0.7, "{shiny} {used}");
}

#[test]
fn a_still_file_has_a_figure_and_no_joints() {
    let m = read("model t\nperson man\nwear shirt\npose on_hip");
    let care = smooth::Care {
        faces: 2000,
        dots: 256,
        copies: 1,
    };
    let s = smooth::smooth(&m, care).unwrap();
    let said = String::from_utf8_lossy(&smooth::still(&m, &s)).into_owned();
    assert!(said.contains("\"meshes\"") && !said.contains("\"skins\""));
}

#[test]
fn every_stance_keeps_the_feet_on_the_floor() {
    for word in ["heroic", "strike", "crouch", "kneel", "cheer"] {
        let m = read(&format!("model t\nperson man\npose {word}"));
        let low = |m: &Model| mesh(m, Fine::default()).bounds().0.y;
        let y = low(&m.posed());
        assert!((-0.06..0.03).contains(&y), "{word} {y}");
    }
}

#[test]
fn small_parts_face_the_front_and_stay_whole() {
    for part in [
        "rivets",
        "hatch",
        "vent",
        "latch",
        "pull",
        "knob",
        "lamp_round",
        "panel",
        "key_band",
        "glyph seed=1",
        "glyph seed=2",
        "glyph seed=5",
    ] {
        let m = read(&format!("model t\nuse {part}"));
        let (lo, hi) = mesh(&m, Fine::default()).bounds();
        assert!(hi.x > 0.0 && hi.x + lo.x >= -1e-3, "{part} {lo} {hi}");
    }
}

#[test]
fn a_drawing_is_cut_in_with_a_dark_ground() {
    let art = "def art\n  box size=0.02,0.2,0.05 color=w\n  ball size=0.12 at=0,0,0.12 color=w\nend\n";
    let text =
        |more: &str| format!("model t\nstyle realistic\ncolor w #ffffff\ncolor k #ff0000\n{art}ball size=1 at=0,0.5,0 color=w\n{more}");
    for line in [
        "inlay use art at=0.5,0.5,0 carve=0.01 fill=k",
        "inlay box size=0.2,0.2,0.05 at=0.5,0.5,0 carve=0.01 fill=k",
        "line 0.5,0.4,0 0.5,0.6,0 width=0.04 carve=0.01 fill=k",
    ] {
        let made = mesh(&read(&text(line)), Fine::default());
        let look = |z: f32| hit(&made, Vec3::new(2.0, 0.5, z), Vec3::NEG_X).unwrap();
        let (p, c) = look(0.0);
        assert!(red(c), "{line}: {c}");
        assert!((0.485..0.493).contains(&p.x), "{line}: {}", p.x);
        let (p, c) = look(-0.06);
        assert!(!red(c) && p.x > 0.494, "{line}: {p} {c}");
    }
    assert!(refused(&text("inlay use art at=0.5,0.5,0 carve=0")).contains("carve"));
    assert!(refused(&text("inlay ball size=0.1 at=0.5,0.5,0 carve=0.01 by=0.01 color=k")).contains("by="));
}

#[test]
fn a_recess_has_its_floor_so_deep_under_the_skin() {
    let look = |text: &str, z: f32| {
        let made = mesh(&read(text), Fine::default());
        hit(&made, Vec3::new(3.0, 0.0, z), Vec3::NEG_X).unwrap().0.x
    };
    // Flat on a flat side, however deep the shape goes that cuts it.
    let flat = "box size=1\ncut box size=1,0.4,0.4 at=0.5,0,0 depth=0.05";
    for z in [0.0, 0.1, -0.15] {
        assert!((look(flat, z) - 0.45).abs() < 0.003, "{} at {z}", look(flat, z));
    }
    assert!((look(flat, 0.25) - 0.5).abs() < 0.002);
    // Along the bend on a round one.
    let round = "ball size=2\ncut box size=1,0.8,0.8 at=1,0,0 depth=0.1";
    for z in [0.0f32, 0.3] {
        let want = (0.81 - z * z).sqrt();
        assert!((look(round, z) - want).abs() < 0.008, "{} for {want}", look(round, z));
    }
    // Larger parts have deeper ones.
    let grown = "part a scale=2\n  box size=1\n  cut box size=1,0.4,0.4 at=0.5,0,0 depth=0.05";
    assert!((look(grown, 0.0) - 0.9).abs() < 0.005);
    assert!(refused("box size=1\ncut box size=1 at=0.5,0,0 depth=-1").contains("depth"));
    assert!(refused("box size=1 depth=0.1").contains("depth"));
}

#[test]
fn a_tube_may_be_a_rope_or_a_plait() {
    let of = |more: &str| read(&format!("tube 0,0,0 0,1,0 r=0.05 {more}")).items;
    assert_eq!(of("strands=3").len(), 3);
    // Thick ones have a strand in the middle.
    assert_eq!(of("strands=7").len(), 8);
    assert_eq!(of("plait").len(), 3);
    for (more, turns) in [("strands=3 lay=0.25", 4.0), ("strands=3 lay=-0.5", -2.0)] {
        let items = of(more);
        let voxel_clay::shape::Shape::Tube { stops, .. } = &items[0].shape else {
            panic!()
        };
        // How far it goes round the middle, and that it stays within r.
        let mut sum = 0.0;
        for w in stops.windows(2) {
            let (a, b) = (w[0].at, w[1].at);
            sum += (a.z * b.x - a.x * b.z).atan2(a.x * b.x + a.z * b.z);
            assert!((a.x.hypot(a.z) + w[0].wide - 0.05).abs() < 0.004);
        }
        assert!((sum.abs() / std::f32::consts::TAU - f32::abs(turns)).abs() < 0.05, "{sum}");
    }
    let way = |more: &str| {
        let items = of(more);
        let voxel_clay::shape::Shape::Tube { stops, .. } = &items[0].shape else {
            panic!()
        };
        stops[0].at.cross(stops[1].at).y.signum()
    };
    assert_eq!(way("strands=3 lay=0.3"), -way("strands=3 lay=-0.3"));
    // A closed one meets itself.
    let ring = read("tube 0,0,0.5 0.5,0,0 0,0,-0.5 -0.5,0,0 closed r=0.04 strands=3");
    for i in &ring.items {
        let voxel_clay::shape::Shape::Tube { stops, .. } = &i.shape else {
            panic!()
        };
        assert!(stops[0].at.distance(stops[stops.len() - 1].at) < 1e-3);
    }
    assert!(refused("tube 0,0,0 0,1,0 r=0.05 lay=0.1").contains("strands"));
    assert!(refused("tube 0,0,0 0,9,0 r=0.05 strands=3 lay=0.0001").contains("too fine"));
    assert!(refused("tube 0,0,0 0,1,0 r=0.05 strands=40").contains("2 to 12"));
}
