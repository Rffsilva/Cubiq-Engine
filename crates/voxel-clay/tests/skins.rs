//! Fur, scales, thin skins, clean edges, and paint that keeps to its place.

use glam::Vec3;
use voxel_clay::field::Field;
use voxel_clay::mesh::{Fine, mesh};
use voxel_clay::model::{Lay, Op, Surface};
use voxel_clay::{Mesh, parse};

fn made(text: &str) -> Mesh {
    mesh(&parse(text).unwrap(), Fine::default())
}

fn wrong(text: &str, line: usize, says: &str) {
    let e = parse(text).unwrap_err();
    assert!(e.line == line && e.message.contains(says), "line {}: {}", e.line, e.message);
}

/// The colour at a place on the first group that comes near it.
fn colour(text: &str, p: Vec3) -> Vec3 {
    let m = parse(text).unwrap();
    let f = Field::new(&m);
    let near = f.near(p, 0.05);
    f.paint(&f.groups[near[0]], p).0.rgb
}

#[test]
fn hair_lies_along_the_body_away_from_the_nose() {
    let dog = "color coat #ad6c38 surface=fur size=0.004 LIE
part body at=0,0.5,0
  tube 0.3,0,0 -0.3,0,0 r=0.12 color=coat
part head on body at=0.35,0.1,0
  ball size=0.16 color=#ad6c38
part leg on body at=0.2,-0.05,0
  tube 0,0,0 0,-0.4,0 r=0.04 color=coat";
    let m = made(&dog.replace("LIE", ""));
    let hair: Vec<usize> = (0..m.faces.len())
        .filter(|t| m.way.get(*t).is_some_and(|w| *w != Vec3::ZERO))
        .collect();
    assert!(hair.len() > 4000, "{} hairs", hair.len() / 2);
    // Two faces a lock: from its root over its side to the tip.
    let along = |part: u32, way: Vec3| {
        let v: Vec<f32> = hair
            .iter()
            .step_by(2)
            .filter(|t| m.part[**t] == part)
            .map(|t| {
                let c = m.corners(*t);
                (c[2] - c[0]).normalize().dot(way)
            })
            .collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    assert!(along(0, Vec3::NEG_X) > 0.75, "back: {}", along(0, Vec3::NEG_X));
    assert!(along(2, Vec3::NEG_Y) > 0.75, "leg: {}", along(2, Vec3::NEG_Y));
    // Longer hair stands farther off.
    let wide = |t: &str| made(&dog.replace("LIE", t)).bounds().1.z;
    assert!(wide("length=0.06 lie=0.4") > wide("length=0.01") + 0.008);
    wrong("color a #ffffff surface=cloth length=0.1\nball size=1 color=a", 1, "surface=fur");
    wrong("color a #ffffff surface=fur lie=2\nball size=1 color=a", 1, "lie");
}

#[test]
fn a_blade_keeps_its_thin_straight_edge_with_paint_on_it_and_parts_around() {
    let m = made(
        "color steel #c0c4c8
color red #b01010
part sword
  box size=0.05,0.05,0.2 color=red
  loft 0,0.02,0 0.02,0 0,0.002 -0.02,0 0,-0.002 0,1,0 0.02,0 0,0.002 -0.02,0 0,-0.002 color=steel straight
  paint box at=0.02,0.5,0 size=0.02,0.8,1 color=red
  ball size=0.06 at=0,-0.1,0 color=red",
    );
    // Seen from the side its edge is one straight line at 0.02.
    for k in 1..40 {
        let y = 0.0503 + k as f32 * 0.0231;
        let far = (0..m.faces.len())
            .flat_map(|t| {
                let c = m.corners(t);
                (0..3).filter_map(move |i| {
                    let (a, b) = (c[i], c[(i + 1) % 3]);
                    ((a.y - y) * (b.y - y) < 0.0).then(|| a.lerp(b, (y - a.y) / (b.y - a.y)).x)
                })
            })
            .fold(0.0, f32::max);
        assert!((far - 0.02).abs() < 2e-5, "{far} at height {y}");
    }
}

#[test]
fn a_fin_is_a_closed_skin_with_a_ray_to_every_tip() {
    let text =
        "part wing\n  fin 0,0,0 to 0,0.3,0.1 0,0.2,0.3 0,-0.1,0.3 rays=tips ray=0.01 notch=0.3 thick=0.004 color=#aa5533 ray_color=#332211";
    let m = parse(text).unwrap();
    assert_eq!(m.items.len(), 2);
    let at = |i: usize, p: [f32; 3]| m.items[i].distance(Vec3::from_array(p));
    // On a ray the skin goes to its tip; between two it draws in by 0.3.
    assert!(at(1, [0.0, 0.19, 0.285]) < 0.0 && at(0, [0.0, 0.19, 0.285]) < 0.0);
    let mid = Vec3::new(0.0, 0.05, 0.3);
    assert!(at(1, (mid * 0.66).to_array()) < 0.0 && at(1, (mid * 0.74).to_array()) > 0.005);
    // As voxels it has no holes: every place on it is in a full cell.
    let v = voxel_clay::voxels::voxels(&m, 0.0156, true);
    let full: std::collections::HashSet<_> = v.cells.iter().map(|c| c.0).collect();
    for k in 1..60 {
        let p = mid * 0.6 * (k as f32 / 60.0);
        let c = (p - v.origin) / 0.0156;
        let near = (0..27).any(|i| {
            full.contains(
                &(c + Vec3::new((i % 3) as f32, (i / 3 % 3) as f32, (i / 9) as f32) * 0.5 - 0.5)
                    .floor()
                    .as_ivec3(),
            )
        });
        assert!(near, "a hole at {p}");
    }
    wrong("fin 0,0,0 0,1,0 color=#ffffff", 1, "`to`");
    wrong("fin 0,0,0 to 0,1,0 0,1,1 sag=0.1,0,0 color=#ffffff", 1, "rays=");
    wrong("fin 0,0,0 to 0,1,0 0,1,1 belly=0.1 color=#ffffff", 1, "forward,up,right");
}

#[test]
fn a_sail_bellies_the_way_the_text_says() {
    let m = made("fin 0,1,-0.5 0,1,0.5 to 0,0,-0.5 0,0,0.5 belly=0.3,0,0 color=#ffffff");
    let (lo, hi) = m.bounds();
    assert!(lo.x > -0.02 && hi.x > 0.2 && hi.x < 0.32, "{lo} {hi}");
}

#[test]
fn a_pattern_without_a_size_fits_its_piece() {
    for s in [
        "wood",
        "rough",
        "rock",
        "hammered",
        "cloth",
        "planks",
        "scales",
        "bark",
        "driftwood",
        "layers",
        "husk",
        "rings",
        "leather",
    ] {
        // How far a small slab strays from its flat top.
        let m = made(&format!("color a #8a6a4a surface={s}\nbox size=0.1,0.02,0.1 color=a"));
        let top = m.bounds().1.y;
        assert!(top < 0.0115, "{s} makes a slab of 2 cm {top} high");
    }
}

#[test]
fn paint_may_keep_to_one_colour_or_part() {
    let text = "color fur #804020
color horn #202020
color white #ffffff
part head
  ball size=0.4 color=fur
  ball size=0.2 at=0.2,0,0 color=horn
  paint box at=0.2,0,0 size=0.4,1,1 color=white ONLY";
    let on = |only: &str, p: [f32; 3]| colour(&text.replace("ONLY", only), Vec3::from_array(p)).y;
    let (horn, fur) = ([0.3, 0.0, 0.0], [0.1, 0.17, 0.0]);
    assert!(on("", horn) > 0.9 && on("", fur) > 0.9);
    assert!(on("only=fur", horn) < 0.2 && on("only=fur", fur) > 0.9);
    let parts = "part body\n  ball size=0.4 color=#804020
part ear on body at=0,0.2,0 melt=0.01
  ball size=0.2 color=#804020
  paint box size=2 color=#ffffff only=ear";
    let y = |p| colour(parts, Vec3::from_array(p)).y;
    assert!(y([0.0, 0.3, 0.0]) > 0.9 && y([0.0, -0.2, 0.0]) < 0.4);
    wrong(
        "ball size=1\npaint ball size=1 color=#ffffff only=nose",
        2,
        "neither a colour nor a part",
    );
    wrong(
        "part a\nball size=1\npart b at=2,0,0\nball size=1\npaint ball size=1 color=#ffffff only=a",
        5,
        "does not come to",
    );
    wrong("part a\nball size=1\ncut ball size=0.5 only=a", 3, "what colours");
}

#[test]
fn strokes_in_a_piece_without_shapes_reach_the_part_that_uses_it() {
    let text = "def spot\n  paint ball size=0.3 color=#ffffff\nend\npart a\n  ball size=1 color=#101010\n  use spot at=0.5,0,0";
    assert!(colour(text, Vec3::new(0.5, 0.0, 0.0)).x > 0.9);
    // With a shape of its own it works on that, and says so when it misses.
    let text = "def lamp\n  ball size=0.1 color=#ff0000\n  paint ball at=0.5,0,0 size=0.1 color=#ffffff\nend\npart a\n  ball size=1 color=#101010\n  use lamp";
    let m = parse(text).unwrap();
    assert!(
        m.notes.iter().any(|n| n.starts_with("line 3:") && n.contains("lamp")),
        "{:?}",
        m.notes
    );
    let m = parse(
        "def trim\n  line 0.5,0,-0.1 0.5,0,0.1 width=0.02 color=#ffffff\n  ball size=0.1 at=0,1,0\nend\npart a\n  ball size=1\n  use trim",
    )
    .unwrap();
    let line = m.items.iter().find(|i| i.lay == Lay::Line).unwrap();
    assert!(line.op == Op::Paint && line.within.is_empty());
}

#[test]
fn a_number_named_like_the_number_of_a_copy_is_a_mistake() {
    wrong("let n = 5\npart a copies=3 at=0,n,0\n  ball size=1", 2, "let n");
    wrong("let i = 5\nball size=1 copies=3 at=0,i,0", 2, "let i");
    // How many there are may be called n.
    let m = parse("let n = 3\npart a copies=n step=0,1,0\n  ball size=n*0.1").unwrap();
    assert_eq!(m.parts.len(), 3);
    assert!(m.items.iter().all(|i| (i.bounds().1.x - 0.15).abs() < 1e-5));
}

#[test]
fn scales_are_rows_that_point_to_the_tail() {
    let m = parse("color a #406080 surface=scales size=0.05 depth=0.01\npart head at=1,0,0\n  ball size=0.1\npart body on head at=-0.1,0,0\n  tube 0,0,0 -1,0,0 r=0.15 color=a").unwrap();
    assert!(m.colours.iter().any(|c| c.surface == Surface::Scales));
    let f = Field::new(&m);
    let g = f.groups.iter().find(|g| g.items.contains(&1)).unwrap();
    // Going to the tail the skin rises slowly and falls at once.
    let (mut up, mut down) = (0.0f32, 0.0f32);
    for u in 0..20 {
        let a = u as f32 * 0.31;
        let high = |k: i32| {
            let x = 0.7 - k as f32 * 0.002;
            -f.at(g, Vec3::new(x, a.cos() * 0.15, a.sin() * 0.15)).d
        };
        for k in 0..200 {
            let d = high(k + 1) - high(k);
            up = up.max(d);
            down = down.min(d);
        }
    }
    assert!(-down > up * 2.0, "up {up}, down {down}");
}

/// How the light falls on a roof: rows of shingles lie level down its slope,
/// so a scale further along the ridge it looks the same.
#[test]
fn shingles_lie_level_down_a_roof() {
    let text = "model roof\ncolor r #808080 surface=scales size=0.2 depth=0.02\n\
        hull 2,0,2 -2,0,2 2,0.2,2 -2,0.2,2 2,1.6,0 -2,1.6,0 2,1.8,0 -2,1.8,0 color=r";
    let m = parse(text).unwrap();
    let f = Field::new(&m);
    let g = &f.groups[0];
    let at = |x: f32, down: f32| Vec3::new(x, 1.8, 0.0).lerp(Vec3::new(x, 0.2, 2.0), down);
    let (mut same, mut other) = (0.0f32, 0.0f32);
    for k in 0..400 {
        let (x, down) = ((k % 20) as f32 * 0.031 - 0.8, 0.2 + (k / 20) as f32 * 0.03);
        let d = |x: f32| f.at(g, at(x, down)).d;
        same = same.max((d(x) - d(x + 0.2)).abs());
        other = other.max((d(x) - d(x + 0.1)).abs());
    }
    assert!(same < 0.002, "{same}");
    assert!(other > 0.01, "{other}");
}
