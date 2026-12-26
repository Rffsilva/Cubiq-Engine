//! The examples and the kit build, keep their counts, and come through a
//! copy and a file unharmed.

use voxel_clay::compare::{Ready, compare};
use voxel_clay::matcher::{Options, copy};
use voxel_clay::model::Model;
use voxel_clay::report::report;
use voxel_clay::{EXAMPLES, Field, Fine, Mesh, glb, lang, mesh, original, parse, parse_with, smooth, styles};

use glam::Vec3;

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
        // Fewer hairs and feathers: they only take time here.
        let text = text.replace("locks=800", "locks=80").replace("locks=500", "locks=50");
        let m = read(&text.replace("is=wing_angel", "feathers=0.2 is=wing_angel")).posed();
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
        // Print needs something to be printed on.
        let under = if line.contains("barcode") || line.contains("small_print") {
            "box size=0.01,0.1,0.1 color=#ffffff\n"
        } else if line.starts_with("use tack") {
            "animal horse height=1.5\n"
        } else if line.contains("_armour") {
            "person man\n"
        } else if line.starts_with("use beret") || line.starts_with("use cap ") {
            "person man\npart hat on head\n"
        } else {
            ""
        };
        match parse(&format!("model test\n{colors}{under}{line}")) {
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
    // The ones without a description are parts of others and are built there.
    let whole: Vec<_> = lang::kit().iter().filter(|d| !d.about.is_empty()).collect();
    together(&whole, |d| {
        let has = |n: &str| d.params.iter().any(|p| p.0 == n);
        let few = if has("locks") {
            "locks=40"
        } else if has("feathers") {
            "feathers=0.3"
        } else {
            ""
        };
        let m = piece(&format!("use {} {few}", d.name));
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

#[test]
fn things_are_strewn_where_they_are_told() {
    let m = read(
        "model t\nbox base size=4,1,4\nball size=0.1 copies=300 at=0,5,0 over=6,0,6 round land vary=0.2\nball size=0.02 copies=200 at=0,9,0 over=2 shell",
    );
    let at: Vec<glam::Vec3> = m.items[1..].iter().map(|i| i.frame.translation.into()).collect();
    assert_eq!(at.len(), 500);
    for p in &at[..300] {
        assert!(p.x.hypot(p.z) < 3.05, "{p}");
        // On the box, or on the floor beside it.
        let want = if p.x.abs() < 1.98 && p.z.abs() < 1.98 { 1.0 } else { 0.0 };
        let edge = (p.x.abs().max(p.z.abs()) - 2.0).abs() < 0.03;
        assert!(edge || (p.y - want).abs() < 0.02, "{p}");
    }
    // Evenly: each quarter gets its share.
    let n = at[..300].iter().filter(|p| p.x > 0.0 && p.z > 0.0).count();
    assert!((55..95).contains(&n), "{n}");
    for p in &at[300..] {
        assert!(((*p - glam::Vec3::Y * 9.0).length() - 1.0).abs() < 1e-3);
    }
}

#[test]
fn leaves_grow_on_twigs_and_twins_are_true() {
    let text = "model t\nbranches height=3 twigs=20\nplate 0,0 0.03,0.05 0,0.1 -0.03,0.05 plane=side thick=0.01 copies=90 over=twigs vary=0.3 color=#408030";
    let m = read(text);
    let leaf = |i: &voxel_clay::model::Item| i.word == "plate";
    let first = m.items.iter().position(leaf).unwrap();
    for l in &m.items[first..] {
        let p: glam::Vec3 = l.frame.translation.into();
        let d = m.items[..first].iter().map(|b| b.distance(p)).fold(f32::MAX, f32::min);
        assert!(d < 0.1, "a leaf hangs {d} from the wood");
    }
    // Worked out once and copied, or each by itself: the same surface.
    let area = |me: &Mesh| (0..me.faces.len()).map(|f| me.normal(f).length() * 0.5).sum::<f32>();
    let many = quick(&m);
    let mut alone = m.clone();
    alone.items.truncate(first);
    let mut sum = area(&quick(&alone));
    for k in 0..90 {
        let mut one = m.clone();
        one.items = vec![m.items[first + k].clone()];
        sum += area(&quick(&one));
    }
    assert!((area(&many) / sum - 1.0).abs() < 0.03, "{} {sum}", area(&many));
    assert!(parse("model t\nball size=1 copies=3 over=twigs").is_err());
}

#[test]
fn a_wide_soft_colour_has_no_straight_edge() {
    // Paint used to stop at the box around its ball.
    let m = read("model t\nbox size=2,0.2,2 color=#000000\npaint ball at=0,0.1,0 size=0.2 blend=1 color=#ffffff");
    let f = voxel_clay::Field::new(&m);
    let g = &f.groups[0];
    let mut last = f.paint(g, glam::Vec3::new(0.0, 0.1, 0.0)).0.rgb.x;
    for i in 1..90 {
        let v = f.paint(g, glam::Vec3::new(i as f32 * 0.01, 0.1, 0.0)).0.rgb.x;
        assert!((last - v).abs() < 0.03, "a step of {} at {i} cm", last - v);
        last = v;
    }
    assert!(last < 0.01);
}

#[test]
fn a_rounded_hull_is_round() {
    let c = "0,0,0 1,0,0 0,1,0 1,1,0 0,0,1 1,0,1 0,1,1 1,1,1";
    let area = |t: String| {
        let me = quick(&read(&t));
        (0..me.faces.len()).map(|f| me.normal(f).length() * 0.5).sum::<f32>()
    };
    let (sharp, soft) = (area(format!("model t\nhull {c}")), area(format!("model t\nhull {c} round=0.3")));
    // 6 sides of 0.4, 12 quarter edges and a ball's worth of corners.
    let want = 6.0 * 0.16 + 12.0 * 0.4 * 0.3 * std::f32::consts::FRAC_PI_2 + 4.0 * std::f32::consts::PI * 0.09;
    assert!((sharp - 6.0).abs() < 0.1 && (soft - want).abs() < 0.15, "{sharp} {soft} {want}");
}

/// Cloth made of shapes: the same text as cubes and as one skin that bends.
#[test]
fn a_person_wears_what_the_text_puts_on() {
    let m = read(include_str!("skirt.clay"));
    let body = m.body.as_ref().unwrap();
    assert!(m.smooth && body.check.problems.is_empty());
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&quick(&m), &names, Some(&m));
    assert_eq!(r.wrong(), 0, "{}", r.text(false, false));

    // Every joint of the body is a part, where the figure has it.
    for (j, p) in body.figure.joints.iter().zip(&body.part) {
        assert_eq!(m.parts[p.unwrap()].name, j.name);
    }
    // The body in cubes is solid, and its joints lie inside.
    let f = Field::new(&m);
    let deep = body.depths(&m);
    for (n, up) in [("chest", 0.06), ("head", 0.06), ("leg_l", -0.1), ("elbow_r", -0.06)] {
        let i = m.parts.iter().position(|p| p.name == n).unwrap();
        assert!(f.whole(m.parts[i].joint() + Vec3::Y * up, 1.0) < -0.01, "{n} is hollow");
        assert!(deep[i] > 0.005, "{n}: {}", deep[i]);
    }

    let care = smooth::Care {
        faces: 4000,
        dots: 256,
        copies: 4,
    };
    let s = smooth::smooth(&m, care).unwrap();
    assert_eq!(s.joints.len(), m.parts.len());
    for c in &s.corners {
        assert!((c.weight.iter().sum::<f32>() - 1.0).abs() < 1e-3);
    }
    // At rest every corner is where Clay made it; the skirt goes with a leg.
    let rest = s.posed(&s.moves(&m, &m));
    let made = mesh(&m, Fine::default()).bounds();
    assert!(
        rest.iter()
            .all(|(p, _)| p.cmpge(made.0 - 0.03).all() && p.cmple(made.1 + 0.03).all())
    );
    let mut kick = m.clone();
    let leg = m.parts.iter().position(|p| p.name == "leg_r").unwrap();
    kick.poses.push((leg, glam::Affine3A::from_rotation_z(1.0)));
    let kicked = s.posed(&s.moves(&m, &kick.posed()));
    let far = |a: &[(Vec3, Vec3)], side: f32| {
        rest.iter()
            .zip(a)
            .filter(|(r, _)| r.0.y > 0.5 && r.0.y < 0.75 && r.0.z * side > 0.08)
            .map(|(r, k)| r.0.distance(k.0))
            .fold(0.0, f32::max)
    };
    assert!(far(&kicked, 1.0) > 0.15, "{}", far(&kicked, 1.0));
    assert!(far(&kicked, -1.0) < 0.12, "{}", far(&kicked, -1.0));

    // The file for other programs opens and has it all.
    let bytes = smooth::glb(&m, &s, true, None);
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.glb");
    std::fs::write(&p, bytes).unwrap();
    let o = original::load(&p).unwrap();
    assert!(o.faces > 10_000, "{}", o.faces);
}

#[test]
fn a_body_nobody_has_is_refused() {
    let e = parse("person man hand_size=1").unwrap_err().to_string();
    assert!(e.contains("line 1") && e.contains("hand"), "{e}");
    assert!(parse("person man hand_size=1 unreal").is_ok());
    let e = parse("person man nose=1").unwrap_err().to_string();
    assert!(e.contains("nose_width"), "{e}");
    assert!(parse("person man\nperson woman").is_err());
    // A leg taken off is gone, with all below it.
    let m = read("person man\ndrop leg_l\npart peg on hips at=0,-0.05,-0.1\n  cyl 0,0,0 0,-0.85,0 r=0.03");
    let lo = mesh(&m, Fine::default());
    let left = (0..lo.faces.len())
        .filter(|f| lo.part[*f] < m.parts.len() as u32 - 1)
        .flat_map(|f| lo.corners(f));
    assert!(left.filter(|p| p.z < -0.02).all(|p| p.y > 0.5));
}

#[test]
fn a_bent_finger_does_not_take_the_place_of_the_palm() {
    // Pressed flat, the hook would lie over itself; no two faces may share
    // a dot of the picture.
    let m = read(
        "model t\ncolor a #808080\ntube 0,0,0 0.5,0,0 0.8,0.1,0.25 0.5,0.15,0.4 0,0.2,0.4 r=0.1 color=a\nbox at=0,-0.1,0.2 size=0.6,0.2,0.8 blend=0.1 color=a",
    );
    let b = voxel_clay::bake::bake(&m, Fine::default(), 3000, 512);
    let mut mine = vec![0u8; 512 * 512];
    for t in &b.uv {
        let q = t.map(|p| p * 512.0);
        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
        if area.abs() < 1e-6 {
            continue;
        }
        let (a, b) = (q[0].min(q[1]).min(q[2]).as_uvec2(), q[0].max(q[1]).max(q[2]).as_uvec2());
        for y in a.y..=b.y.min(511) {
            for x in a.x..=b.x.min(511) {
                let s = glam::Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w = [
                    (q[2] - q[1]).perp_dot(s - q[1]) / area,
                    (q[0] - q[2]).perp_dot(s - q[2]) / area,
                    (q[1] - q[0]).perp_dot(s - q[0]) / area,
                ];
                if w.iter().all(|w| *w > 0.03) {
                    mine[(y * 512 + x) as usize] += 1;
                }
            }
        }
    }
    let twice = mine.iter().filter(|n| **n > 1).count();
    assert!(twice < 5, "{twice} dots belong to two faces");
}

/// A peg through a ball: where one hides the other, both are there.
#[test]
fn parts_stay_whole_where_they_touch() {
    let m = read("model t\npart ball\n  ball size=0.4 color=#ff0000\npart peg on ball\n  box size=0.11,0.8,0.11 color=#0000ff");
    let v = voxel_clay::voxels::voxels_in(&m, 0.02, false, &[], true);
    let peg = |c: &&(glam::IVec3, voxel_clay::Paint, u32)| c.2 == 1;
    let (shown, under): (Vec<_>, Vec<_>) = (v.cells.iter().filter(peg).collect(), v.under.iter().filter(peg).collect());
    // 6 x 6 x 40 cells in all.
    assert_eq!(shown.len() + under.len(), 1440);
    assert!(under.len() > 400, "{}", under.len());
    assert!(under.iter().any(|c| c.1.rgb.z > 0.9), "its own colour, not the ball's");
    let alone = voxel_clay::voxels::voxels(&m, 0.02, false);
    assert!(alone.under.is_empty() && alone.cells.len() == v.cells.len());
}

/// Melting many shapes together moves no colour from one onto the next.
#[test]
fn a_melted_part_keeps_its_colour() {
    let m = read(
        "model t\npart a\n  ball size=0.4 color=#ff0000\n  ball size=0.4 at=0.1,0,0 blend=0.2 color=#ff0000\npart b on a melt=0.2\n  ball size=0.4 at=0.4,0,0 color=#0000ff",
    );
    let f = Field::new(&m);
    let g = &f.groups[0];
    // Halfway between the middles of the last red ball and the blue one.
    let at = |x: f32| f.paint(g, Vec3::new(x, 0.17, 0.0));
    assert!(at(0.22).0.rgb.x > 0.95 && at(0.28).0.rgb.z > 0.95, "{:?} {:?}", at(0.22), at(0.28));
    assert_eq!((at(0.22).1, at(0.28).1), (1, 2));
    assert_eq!(f.part_at(0, Vec3::new(0.28, 0.17, 0.0)), 1);
}

#[test]
fn the_links_of_a_chain_are_counted_both_ways() {
    let wrong = |n: usize| {
        let m = read(&format!(
            "model t\nmeant link={n}\nball size=0.2\npart link on main at=0,0.1,0\n  ball size=0.1\npart link2 on link at=0,0.08,0\n  ball size=0.1\npart link3 on link2 at=0,0.08,0\n  ball size=0.1"
        ));
        let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
        report(&quick(&m), &names, Some(&m)).wrong()
    };
    assert_eq!([1, 2, 3, 4].map(wrong), [0, 1, 0, 1]);
}

/// A painted plate with the same bend lies on the sheet all over.
#[test]
fn paint_follows_a_curved_plate() {
    let m = read(
        "model t\nplate -0.5,0 0.5,0 0.5,1 -0.5,1 plane=front thick=0.04 curve=0.3 color=#ffffff\npaint plate -0.1,-0.1 0.1,-0.1 0.1,0.1 -0.1,0.1 at=0,0.5,0.25 plane=front thick=0.06 curve=0.3 color=#ff0000",
    );
    let f = Field::new(&m);
    let red = |z: f32| f.paint(&f.groups[0], Vec3::new(0.3 * (1.0 - 4.0 * z * z) + 0.02, 0.5, z)).0.rgb.y < 0.1;
    assert!(red(0.16) && red(0.25) && red(0.34) && !red(0.1) && !red(0.4));
}

#[test]
fn an_arm_that_lies_on_the_hip_comes_off_whole() {
    let text = "model t\noutput smooth\ncolor a #808080\npart hips at=0,0.9,0\n  box size=0.3,0.5,0.4 round=0.03 color=a\n  box at=0,0.1,0 size=0.14,0.2,0.6 round=0.01 color=a\npart arm_r on hips at=0,0.45,0.29\n  tube 0,0,0 0,-0.25,0 r=0.05 color=a\npart elbow_r on arm_r at=0,-0.25,0\n  tube 0,0,0 0,-0.3,0 r=0.05 color=a";
    // How much skin the arm has.
    let area = |text: &str| {
        let m = read(text);
        let s = smooth::smooth(
            &m,
            smooth::Care {
                faces: 6000,
                dots: 256,
                copies: 4,
            },
        )
        .unwrap();
        let arm = |i: u32| m.parts[s.corners[i as usize].joint[0] as usize].name != "hips";
        s.pieces
            .iter()
            .flat_map(|p| &p.levels[0])
            .filter(|f| f.iter().all(|i| arm(*i)))
            .map(|f| {
                let p = f.map(|i| s.corners[i as usize].at);
                (p[1] - p[0]).cross(p[2] - p[0]).length() / 2.0
            })
            .sum::<f32>()
    };
    let (lies, free) = (area(text), area(&text.replace("0,0.45,0.29", "0,0.45,0.6")));
    assert!((lies / free - 1.0).abs() < 0.03, "{lies} m2 of {free}");
}

#[test]
fn light_in_the_middle_of_a_wide_face_stays_there() {
    let m = read(
        "model t\noutput smooth\ncolor a #808080\ncolor lamp #ffcc44 glow=1\nplate -1,-1 -1,1 1,1 1,-1 plane=side thick=0.1 color=a\npaint ball size=0.6,0.6,1 color=lamp",
    );
    let s = smooth::smooth(
        &m,
        smooth::Care {
            faces: 200,
            dots: 512,
            copies: 4,
        },
    )
    .unwrap();
    let area = |glow: bool| {
        s.pieces
            .iter()
            .filter(|p| (p.look.glow > 0.5) == glow)
            .flat_map(|p| &p.levels[0])
            .map(|f| {
                let p = f.map(|i| s.corners[i as usize].at);
                (p[1] - p[0]).cross(p[2] - p[0]).length() / 2.0
            })
            .sum::<f32>()
    };
    // Two round spots, 0.6 m across.
    assert!((0.4..0.75).contains(&area(true)), "{}", area(true));
    assert!(area(false) > 7.5, "{}", area(false));
}

/// What a text is refused with.
fn refused(text: &str) -> String {
    match parse(text) {
        Ok(_) => panic!("taken: {text}"),
        Err(e) => e.to_string(),
    }
}

/// Shares of white seen from one side, in `n` upright strips from the left.
fn strips(m: &Mesh, yaw: f32, n: usize) -> Vec<f32> {
    let v = voxel_clay::draw::View {
        width: 40 * n,
        height: 200,
        yaw,
        pitch: 0.0,
        ground: false,
        ..Default::default()
    };
    let seen = voxel_clay::draw::seen(m, &v);
    (0..n)
        .map(|k| {
            let here = (0..200).flat_map(|y| (k * 40..(k + 1) * 40).map(move |x| y * 40 * n + x));
            let white = here
                .filter(|i| {
                    let f = seen[*i];
                    f != u32::MAX && m.paint[m.faces[f as usize][0] as usize].rgb.min_element() > 0.6
                })
                .count();
            white as f32 / 8000.0
        })
        .collect()
}

#[test]
fn letters_read_the_right_way_round_on_every_side() {
    // An L, wide on its left: raised, painted, and on both sides of a pair.
    let box_ = "model t\nstyle clay\ncolor k #101010\ncolor w #ffffff\nbox size=1,1,1 at=0,0.5,0 color=k\n";
    for (line, yaw) in [
        ("text \"L\" at=0.5,0.5,0 height=0.8 thick=0.1 color=w", 0.0),
        ("paint text \"L\" at=0.5,0.5,0 height=0.8 thick=0.1 color=w", 0.0),
        ("text \"L\" at=0,0.5,0.5 face=right height=0.8 thick=0.1 pair color=w", 90.0),
        ("text \"L\" at=0,0.5,0.5 face=right height=0.8 thick=0.1 pair color=w", -90.0),
        ("text \"L\" at=-0.5,0.5,0 face=back height=0.8 thick=0.1 color=w", 180.0),
    ] {
        let m = mesh(&read(&format!("{box_}{line}")), Fine::default());
        let s = strips(&m, yaw, 8);
        let (left, right) = (s[..4].iter().sum::<f32>(), s[4..].iter().sum::<f32>());
        assert!(left > 0.3 && left > right * 2.0, "{line}: {s:?}");
    }
    // Two numbers one after the other, worked out.
    let m = read("model t\ntext \"NO {i+1}\" height=0.2 copies=2 step=0,0.5,0");
    assert_eq!(m.items.len(), 2);
    let (lo, hi) = m.items[0].bounds();
    assert!((hi.y - lo.y - 0.2).abs() < 0.02, "{lo} {hi}");
    let e = refused("model t\ntext \"CAFÉ\" height=0.2");
    assert!(e.contains("line 2") && e.contains('É'), "{e}");
    let e = refused("model t\ntext height=0.2");
    assert!(e.contains("line 2") && e.contains("quotes"), "{e}");
}

#[test]
fn grain_runs_along_the_piece() {
    // How much the colour changes along a board and across it.
    let change = |text: &str, a: Vec3, b: Vec3| {
        let m = read(text);
        let f = Field::new(&m);
        let at = |p: Vec3| f.paint(&f.groups[0], p).0.rgb;
        let n = 400;
        let v: Vec<Vec3> = (0..=n).map(|i| at(a.lerp(b, i as f32 / n as f32))).collect();
        v.windows(2).map(|w| (w[1] - w[0]).length()).sum::<f32>()
    };
    for (surface, long) in [("wood", 1.0f32), ("planks", 1.0)] {
        for (size, a, b, c, d) in [
            (
                "0.05,1,0.3",
                (0.0, -0.4, 0.05),
                (0.0, -0.1, 0.05),
                (0.0, 0.05, -0.14),
                (0.0, 0.05, 0.14),
            ),
            (
                "0.05,0.3,1",
                (0.0, 0.05, -0.4),
                (0.0, 0.05, -0.1),
                (0.0, -0.14, 0.05),
                (0.0, 0.14, 0.05),
            ),
        ] {
            let text = format!("model t\ncolor w #8a5a33 surface={surface}\nbox size={size} color=w");
            let p = |v: (f32, f32, f32)| Vec3::new(0.0251, v.1, v.2);
            let (along, over) = (change(&text, p(a), p(b)), change(&text, p(c), p(d)));
            assert!(over > along * 2.0 * long, "{surface} {size}: along {along}, across {over}");
        }
    }
    // The veins of marble and the stitches show too; a plain colour does not.
    let line = |s: &str| {
        let text = format!("model t\ncolor w #8a8a8a{s}\nbox size=0.5 color=w");
        change(&text, Vec3::new(0.25, -0.2, 0.03), Vec3::new(0.25, 0.2, 0.03))
    };
    assert_eq!(line(""), 0.0);
    assert!(line(" surface=marble") > 0.05);
    // Stitches stand out of the wool.
    let m = read("model t\ncolor w #8a8a8a surface=knit\nbox size=0.5 color=w");
    let f = Field::new(&m);
    let d: Vec<f32> = (0..200)
        .map(|i| f.at(&f.groups[0], Vec3::new(0.25, -0.2 + i as f32 * 0.002, 0.033)).d)
        .collect();
    let (lo, hi) = d.iter().fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(*d), b.max(*d)));
    assert!(hi - lo > 0.0005, "{lo} {hi}");
}

#[test]
fn glass_lets_what_is_behind_it_through() {
    let text = "model t\ncolor glass #a0d0ff clear=0.7\ncolor red #ff0000\n\
        part jar\n  box size=1 at=0,0.5,0 color=glass\npart ball at=0,0.5,0\n  ball size=0.4 color=red";
    let m = read(text);
    let made = mesh(&m, Fine::default());
    let v = voxel_clay::draw::View {
        width: 90,
        height: 90,
        pitch: 0.0,
        ground: false,
        ..Default::default()
    };
    let i = 45 * 90 + 45;
    let (front, solid) = (voxel_clay::draw::seen(&made, &v)[i], voxel_clay::draw::seen_solid(&made, &v)[i]);
    assert_eq!(made.part[front as usize], 0);
    assert_eq!(made.part[solid as usize], 1);
    // Both files say how it blends, and give it back.
    let dir = tempfile::tempdir().unwrap();
    let care = smooth::Care {
        faces: 2000,
        dots: 256,
        copies: 4,
    };
    let s = smooth::smooth(&m, care).unwrap();
    for (name, bytes) in [
        ("a.glb", voxel_clay::glb::glb(&made, &m)),
        ("b.glb", smooth::glb(&m, &s, true, None)),
    ] {
        let said = String::from_utf8_lossy(&bytes);
        assert!(said.contains("\"BLEND\""), "{name}");
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let o = original::load(&path).unwrap();
        let mut clear: Vec<i32> = o.mesh.paint.iter().map(|p| (p.clear * 10.0).round() as i32).collect();
        clear.sort_unstable();
        clear.dedup();
        assert_eq!(clear, [0, 7], "{name}");
    }
    // In voxels too, and the ball is not lost in it.
    let v = voxel_clay::voxels::voxels(&m, 0.05, false);
    assert!(v.cells.iter().any(|c| c.1.clear > 0.6) && v.cells.iter().any(|c| c.1.clear == 0.0 && c.1.rgb.x > 0.9));
    let e = refused("model t\ncolor g #ffffff clear=2\nball size=1 color=g");
    assert!(e.contains("line 2") && e.contains("clear"), "{e}");
    let e = refused("model t\ncolor g #ffffff clear=0.5 metal=1\nball size=1 color=g");
    assert!(e.contains("line 2") && e.contains("metal"), "{e}");
}

#[test]
fn a_loft_runs_through_its_outlines() {
    // Square below, half as wide above: a cut-off pyramid.
    let m = read("model t\nloft 0,0,0 -1,-1 1,-1 1,1 -1,1 0,2,0 size=1,0.5");
    let f = |x, y, z| m.items[0].distance(Vec3::new(x, y, z));
    assert!(f(0.9, 0.05, 0.9) < 0.0 && f(0.9, 1.9, 0.0) > 0.2 && f(0.45, 1.95, 0.45) < 0.0);
    // Twisted by 90 degrees, a flat bar has turned.
    let m = read("model t\nloft 0,0,0 -1,-0.1 1,-0.1 1,0.1 -1,0.1 0,0.5,0 0,1,0 0,1.5,0 0,2,0 twist=0,90");
    let f = |x, y, z| m.items[0].distance(Vec3::new(x, y, z));
    assert!(f(0.9, 0.02, 0.0) < 0.0 && f(0.0, 0.02, 0.9) > 0.5);
    assert!(f(0.9, 1.98, 0.0) > 0.5 && f(0.0, 1.98, 0.9) < 0.0);
    let e = refused("model t\nloft 0,0,0 -1,-1 1,-1 0,2,0");
    assert!(e.contains("line 2") && e.contains("three or more points"), "{e}");
    let e = refused("model t\nloft 0,0,0 -1,-1 1,-1 1,1");
    assert!(e.contains("line 2") && e.contains("two or more places"), "{e}");
    // An oval ring and an oval bowl.
    let m = read("model t\nring r=0.5,0.3 thick=0.1\nlathe 0,0 0.5,0 0.5,1 0,1 oval=0.6");
    for i in &m.items {
        let (lo, hi) = i.bounds();
        assert!((hi.x - lo.x) > 0.95 && (hi.z - lo.z) < 0.75, "{lo} {hi}");
    }
    let e = refused("model t\nring r=0.5,0.3,0.1");
    assert!(e.contains("line 2") && e.contains("oval"), "{e}");
}

#[test]
fn i_and_seed_and_land_do_what_they_say() {
    // One copy has an i as well.
    assert_eq!(read("model t\nball size=0.1+i copies=1").items.len(), 1);
    assert_eq!(read("model t\npart a at=0,i,0 copies=1\n  ball size=0.1+0.1*i").parts.len(), 1);
    // Strewn anew.
    let at = |seed: &str| {
        let m = read(&format!(
            "model t\ndef dot\n  ball size=0.1\nend\npart a\nuse dot copies=5 over=2,0,2 {seed}"
        ));
        m.items.iter().map(|i| i.frame.translation).collect::<Vec<_>>()
    };
    assert_eq!(at("seed=3"), at("seed=3"));
    assert_ne!(at("seed=3"), at("seed=4"));
    // Down to the ground under the tree, not onto it.
    let top = |land: &str| {
        let m = read(&format!(
            "model t\npart ground\n  box size=4,0.2,4 at=0,0.1,0\npart tree\n  ball size=2 at=0,2,0\npart grass\n  ball size=0.02 at=0,4,0 copies=30 over=2,1,2 {land}"
        ));
        let v = m.items[2..].iter().map(|i| i.frame.translation.y);
        v.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)))
    };
    assert!(top("land").1 > 2.0);
    let (lo, hi) = top("land=ground");
    assert!((lo - 0.2).abs() < 0.01 && (hi - 0.2).abs() < 0.01, "{lo} {hi}");
    let (lo, hi) = top("land=floor");
    assert!(lo.abs() < 0.01 && hi.abs() < 0.01, "{lo} {hi}");
    let e = refused("model t\npart a\n  ball size=1\n  ball size=0.1 copies=3 over=1,0,1 land=soil");
    assert!(e.contains("line 4") && e.contains("soil") && e.contains("land=floor"), "{e}");
    // Six flat sides: a corner half a step off the front.
    let m = read("model t\ncyl r=1 height=1 sides=6");
    let d = |deg: f32| m.items[0].distance(Vec3::new(deg.to_radians().cos(), 0.0, deg.to_radians().sin()));
    assert!(d(30.0).abs() < 0.01 && d(0.0) > 0.1, "{} {}", d(30.0), d(0.0));
}

fn problems(text: &str) -> Vec<(String, usize, String)> {
    let m = read(text);
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&mesh(&m, Fine::default()), &names, Some(&m));
    r.problems.into_iter().map(|p| (p.kind.to_string(), p.line, p.text)).collect()
}

#[test]
fn the_report_finds_loose_shapes_in_a_part_and_a_pair_too_many() {
    let p = problems(
        "model t\npart desk\n  box size=1,0.1,1 at=0,0.5,0\n  cyl r=0.05 height=0.5 at=0.4,0.25,0.4 pair\n  ball size=0.1 at=0.3*i,0.55+0.2*i,0 copies=3",
    );
    let loose: Vec<_> = p.iter().filter(|p| p.0 == "floating").collect();
    assert_eq!(loose.len(), 1, "{p:?}");
    assert!(loose[0].1 == 5 && loose[0].2.contains("2 of the 3 shapes"), "{loose:?}");
    // Side by side, sunk in, or on the ground: nothing to say.
    let p = problems(
        "model t\nbox size=1,0.1,1 at=0,0.05,0\nball size=0.3 at=0,0.25,0\nball size=0.2 at=2,0.1,0\nring r=0.5 thick=0.05 at=0,0.12,0",
    );
    assert!(p.iter().all(|p| p.0 != "floating"), "{p:?}");
    let two = "model t\npart arm at=0,1,0.2 pair\n  ball size=0.3\npart cuff on arm at=0,-0.1,0";
    let p = problems(&format!("{two} pair\n  ball size=0.2"));
    let said = p.iter().find(|p| p.0 == "note").unwrap();
    assert!(said.2.contains("line 4") && said.2.contains("4 x 'cuff'"), "{said:?}");
    let p = problems(&format!("{two}\n  ball size=0.2"));
    assert!(p.iter().all(|p| p.0 != "note"), "{p:?}");
}

#[test]
fn only_what_breaks_up_is_called_thin() {
    // A chain of 6 mm on a lamp of 2 m draws fine.
    let lamp = |r: f32| {
        problems(&format!(
            "model t\npart lamp\n  cyl r=0.3 height=0.1 at=0,2,0\n  tube 0,2,0 0.3,0.3,0.3 r={r}\n  ball size=0.4 at=0.3,0.2,0.3"
        ))
    };
    assert!(lamp(0.003).iter().all(|p| p.0 != "thin"), "{:?}", lamp(0.003));
    let p = lamp(0.0004);
    assert!(p.iter().any(|p| p.0 == "thin" && p.1 == 4 && p.2.contains("0.8 mm")), "{p:?}");
}

#[test]
fn paint_on_a_forearm_stays_there() {
    let m = read("model t\noutput smooth\nperson man\ncolor red #ff0000\nto elbow_r\n  paint box size=2 color=red");
    let v = voxel_clay::voxels::voxels(&m, 0.02, false);
    let elbow = m.parts.iter().position(|p| p.name == "elbow_r").unwrap();
    let red: Vec<&str> = v
        .cells
        .iter()
        .filter(|c| c.1.rgb.x > 0.9 && c.1.rgb.y < 0.1)
        .map(|c| m.parts[c.2 as usize].name.as_str())
        .collect();
    assert!(red.len() > 40, "{}", red.len());
    assert!(red.iter().all(|n| *n == "elbow_r" || *n == "elbow_twist_r"), "{red:?} {elbow}");
}

#[test]
fn several_people_stand_in_one_model() {
    let text = "model t\ncolor cloth #3355aa\nmeant lamp=1 guard=2\n\
        part lamp at=0,0,0\n  box size=0.2,1,0.2 at=0,0.5,0 color=cloth\n\
        figure guard at=0,0,0.9-1.8*i copies=2\n  person man height=1.8\n  wear top cloth arms=0.9\n  \
        wear trousers #222222 legs=0.9\n  pose arm_r swing=90\nend";
    let m = read(text);
    assert_eq!(m.figures.len(), 2);
    let made = quick(&m);
    let (lo, hi) = made.bounds();
    assert!((hi.y - 1.8).abs() < 0.1 && lo.z < -1.0 && hi.z > 1.0, "{lo} {hi}");
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&made, &names, Some(&m));
    assert_eq!(r.wrong(), 0, "{}", r.text(false, false));
    assert!(r.problems.iter().all(|p| p.kind != "floating"), "{}", r.text(false, false));
    let v = voxel_clay::voxels::voxels(&m, 0.05, false);
    for k in 0..3 {
        assert!(v.cells.iter().filter(|c| c.2 == k).count() > 100);
    }
    let e = refused("model t\nperson man\nperson woman");
    assert!(e.contains("line 3") && e.contains("figure guard"), "{e}");
    let e = refused("model t\nfigure a\n  meant arm=2\n  person man\nend");
    assert!(e.contains("line 2") && e.contains("outside of the figure"), "{e}");
    let e = refused("model t\nfigure a\nend");
    assert!(e.contains("line 2") && e.contains("nobody"), "{e}");
}

#[test]
fn smooth_pictures_are_sized_by_the_thing() {
    let cup = read("model cup\noutput smooth\ncolor a #808080\nball size=0.1 color=a");
    let c = smooth::Care::fit(&cup);
    assert_eq!((c.dots, c.faces), (1024, 10_000));
    let table = read("model table\noutput smooth\ncolor a #808080\nbox size=1.5,0.8,0.9 color=a");
    assert_eq!(smooth::Care::fit(&table).dots, 1024);
    let house = read("model house\noutput smooth\ncolor a #808080\nbox size=8 color=a");
    assert_eq!(smooth::Care::fit(&house).dots, 2048);
    let own = read("model cup\noutput smooth size=256 faces=2000\ncolor a #808080\nball size=0.1 color=a");
    let c = smooth::Care::fit(&own);
    assert_eq!((c.dots, c.faces), (256, 2000));
    for bad in [
        "output smooth size=300",
        "output smooth faces=10",
        "output voxels size=512",
        "output smooth colour=1",
    ] {
        assert!(parse(&format!("model x\n{bad}\nball size=0.1")).is_err(), "{bad}");
    }
}

/// How far a person's finger bends in the poses of a text, degrees.
fn bends(m: &voxel_clay::Model, part: &str) -> f32 {
    let i = m.parts.iter().position(|p| p.name == part).expect(part);
    let all = m.poses.iter().filter(|p| p.0 == i);
    all.map(|p| {
        glam::Quat::from_affine3(&p.1.into())
            .angle_between(glam::Quat::IDENTITY)
            .to_degrees()
    })
    .sum()
}

#[test]
fn a_hand_closes_as_far_as_the_text_says() {
    let of = |line: &str| bends(&read(&format!("model a\nperson man\n{line}")), "index2_r");
    let (rest, fist, open, point) = (of(""), of("hand_r fist"), of("hand_r open"), of("hands point"));
    assert!(fist > 60.0 && rest > 3.0 && rest < 40.0, "{rest} {fist}");
    assert!(open < rest + 1.0 && point < 15.0, "{open} {point}");
    for (line, says) in [
        ("hand_r claw", "rest fist grip"),
        ("hand_r fist\nhand_r open", "does something already"),
        ("hold staff in hand_r", "no part 'staff'"),
        ("part staff in hand_x", "is no hand"),
        ("part staff in hand_r", "none of its shapes"),
        ("pose sit seat=3", "seat is how high"),
    ] {
        let e = refused(&format!("model a\nperson man\n{line}"));
        let last = 3 + line.matches('\n').count();
        assert!(e.contains(says) && e.contains(&format!("line {last}")), "{line}: {e}");
    }
    assert!(refused("model a\nball size=1\nhand_r fist").contains("only a person"));
}

#[test]
fn a_held_thing_goes_with_the_hand() {
    let pole = "cyl r=0.015 height=1.4 color=#864";
    let m = read(&format!("model a\nperson man\npart staff in hand_r\n{pole}"));
    let find = |n: &str| m.parts.iter().position(|p| p.name.starts_with(n)).expect(n);
    let (staff, hand) = (find("staff"), find("hand_r"));
    assert_eq!(m.parts[staff].parent, Some(hand));
    let gap = (m.parts[staff].frame.translation - m.parts[hand].frame.translation).length();
    assert!((0.05..0.13).contains(&gap), "in the palm: {gap}");
    assert_eq!(m.body.as_ref().unwrap().hands[1].as_deref(), Some("grip thick=0.03"));
    // Made first and put there after, it is the same.
    let n = read(&format!("model a\nperson man\npart staff on hips\n{pole}\nhold staff in hand_r"));
    assert!(n.parts[staff].frame.abs_diff_eq(m.parts[staff].frame, 1e-3));
}

#[test]
fn who_sits_has_the_thighs_on_the_seat_and_the_feet_on_the_floor() {
    let hips = |t: &str| {
        let m = read(&format!("model a\nperson man\n{t}"));
        let i = m.parts.iter().position(|p| p.name == "hips").unwrap();
        m.poses.iter().filter(|p| p.0 == i).map(|p| p.1.translation.y).sum::<f32>()
    };
    let (low, high) = (hips("pose sit seat=0.40"), hips("pose sit seat=0.50"));
    assert!((high - low - 0.10).abs() < 0.002, "{low} {high}");
    assert!(low < -0.35 && hips("") == 0.0);
}

#[test]
fn a_bust_has_no_legs_and_stands_on_the_floor() {
    let m = read("model a\nperson woman bust");
    let has = |n: &str| m.parts.iter().any(|p| p.name == n);
    assert!(has("head") && has("jaw") && !has("leg_r") && !has("hand_l"));
    let all = mesh(&m, Fine::default());
    let (lo, hi) = all.bounds();
    assert!(lo.y.abs() < 0.01 && (0.4..0.75).contains(&hi.y), "{lo} {hi}");
}

#[test]
fn a_picture_of_squares_is_made_of_boxes() {
    let m = read("model bee\ncolor y #f2c12e\ncolor k #22201e\npixels \".yy. kyyk\" y=y k=k size=0.1 at=0,0.5,0");
    assert_eq!(m.items.len(), 3, "a block of one colour is one box");
    let (lo, hi) = m
        .items
        .iter()
        .map(|i| i.bounds())
        .fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0.z), a.1.max(b.1.z)));
    assert!((lo + 0.2).abs() < 1e-4 && (hi - 0.2).abs() < 1e-4, "{lo} {hi}");
    let wrong = parse("model bee\ncolor y #f2c12e\npixels \"yx\" y=y").unwrap_err().to_string();
    assert!(wrong.contains("no colour is given for 'x'"), "{wrong}");
}

#[test]
fn print_on_a_thin_wall_shows_in_voxels() {
    let m = read(
        "model box\ncolor card #c1935f\ncolor ink #1d3f78\nbox size=0.36,0.34,0.5 base color=card\n\
         cut box size=0.346,0.34,0.486 at=0,0.177,0 color=card\n\
         paint box size=0.006,0.1,0.4 at=0.18,0.2,0 color=ink",
    );
    let v = voxel_clay::voxels::voxels(&m, 0.0075, false);
    let blue = v.cells.iter().filter(|c| c.1.rgb.z > c.1.rgb.x).count();
    assert!(blue > 500, "{blue} voxels of the print are left");
}

#[test]
fn a_gun_is_held_where_the_text_says_and_points_where_it_says() {
    let m = read(
        "model a\nperson man\npart rifle in hand_r\nuse modern_gun\n\
         aim hand_r at=1.2,0.75,-1.6 with=front from=0.24,1.12,0.12\ngrab rifle with hand_l at=0.26,0.07,0",
    );
    let rifle = m.parts.iter().position(|p| p.name.starts_with("rifle")).unwrap();
    // Where a part stands as posed.
    fn posed(m: &Model, i: usize) -> glam::Affine3A {
        let own = m.poses.iter().filter(|p| p.0 == i).fold(glam::Affine3A::IDENTITY, |a, p| a * p.1);
        match m.parts[i].parent {
            Some(u) => posed(m, u) * m.parts[u].frame.inverse() * m.parts[i].frame * own,
            None => m.parts[i].frame * own,
        }
    }
    let gun = posed(&m, rifle);
    let to = (glam::Vec3::new(1.2, 0.75, -1.6) - glam::Vec3::from(gun.translation)).normalize();
    assert!(gun.transform_vector3(glam::Vec3::X).dot(to) > 0.99, "it points there");
    assert!(
        gun.translation.distance(glam::Vec3A::new(0.24, 1.12, 0.12)) < 0.03,
        "{}",
        gun.translation
    );
}

#[test]
fn a_suit_without_its_helmet_leaves_the_hair_to_the_text() {
    for suit in ["knight", "space", "samurai", "roman"] {
        let m = read(&format!("model a\nperson man\nuse {suit}_armour helmet=0\nhair crop #2a1c12"));
        assert_eq!(m.dress.unwrap().hair.unwrap().words, ["crop", "#2a1c12"]);
    }
}

#[test]
fn a_word_goes_on_to_the_pieces_inside_a_piece() {
    let m = read(
        "model a\ndef sign word=\"A 1\"\ntext word height=0.1 color=#222222\nend\ndef two say=\"B 2\"\nuse sign word=say\nend\nuse two say=\"HI YOU\"",
    );
    assert!(!m.items.is_empty());
}

#[test]
fn every_kind_of_the_modern_things_is_whole() {
    let lines = [
        "use modern_gun kind=smg suppressor=1 foregrip=1 light=1 stock=wire",
        "use modern_gun kind=marksman sight=scope stock=solid bipod=1 irons=0",
        "use bolt_rifle scope=0 sling=1 bipod=1 brake=1",
        "use office_chair kind=task",
        "use office_chair kind=gaming arms=0 head=0",
        "part car is=sports_car roof=0 wing=2 stripe=#ffffff",
        "part car is=sports_car wing=0 vents=0",
        "use roadster top=up lamps=up wheels=7",
        "use roadster top=hard",
        "use armoured_vehicle kind=carrier camo=1 mark=12",
        "use armoured_vehicle kind=scout skirts=0 stow=0 tubes=0",
        "part m is=robot kind=trooper pose=stride",
        "part m is=robot kind=worker pose=guard helmet=0 pack=0",
        "use tree_frog pose=climb pattern=stripes",
        "use tree_frog pose=leap pattern=plain lid=1",
        "use carved_figure pose=standing hands=bowl",
    ];
    together(&lines, |l| assert!(!quick(&piece(l)).faces.is_empty(), "{l}"));
}
