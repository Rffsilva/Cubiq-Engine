//! Wear, natural surfaces, broken stone and things wrapped around others.

use glam::Vec3;
use voxel_clay::mesh::{Fine, mesh};
use voxel_clay::{Mesh, parse};

fn made(text: &str) -> Mesh {
    mesh(&parse(text).unwrap(), Fine::default())
}

fn wrong(text: &str, line: usize, says: &str) {
    let e = parse(text).unwrap_err();
    let all = format!("{} {}", e.message, e.hint);
    assert!(e.line == line && all.contains(says), "line {}: {all}", e.line);
}

/// The mean of something over the surface of a place: large faces count more.
fn mean(m: &Mesh, on: &dyn Fn(Vec3) -> bool, of: &dyn Fn(Vec3) -> f32) -> f32 {
    let (mut sum, mut all) = (0.0, 0.0);
    for f in &m.faces {
        let c = f.map(|i| m.at[i as usize]);
        if on((c[0] + c[1] + c[2]) / 3.0) {
            let area = (c[1] - c[0]).cross(c[2] - c[0]).length();
            sum += area * f.iter().map(|i| of(m.paint[*i as usize].rgb)).sum::<f32>() / 3.0;
            all += area;
        }
    }
    assert!(all > 0.0, "nothing there");
    sum / all
}

/// How much of a place is redder than blue: rust on grey.
fn rusty(m: &Mesh, on: impl Fn(Vec3) -> bool) -> f32 {
    mean(m, &on, &|c| if c.x > c.z + 0.08 { 1.0 } else { 0.0 })
}

const STEP: &str = "color steel #8d9196
box size=1,0.2,1 base color=steel
box at=-0.25,0.2,0 size=0.5,0.6,1 base color=steel
";

#[test]
fn rust_gathers_in_corners_and_grows_with_the_amount() {
    let m = |amount: f32| made(&format!("{STEP}weather rust amount={amount} up=0"));
    let inner = |p: Vec3| p.z.abs() < 0.45 && p.x > -0.001 && p.x < 0.06 && (p.y - 0.2).abs() < 0.06;
    let open = |p: Vec3| p.z.abs() < 0.45 && p.x < 0.01 && p.y > 0.45 && p.y < 0.75;
    assert_eq!(rusty(&m(0.0), |_| true), 0.0);
    let some = m(0.45);
    assert!(
        rusty(&some, inner) > rusty(&some, open) + 0.3,
        "{} {}",
        rusty(&some, inner),
        rusty(&some, open)
    );
    let much = m(1.0);
    assert!(rusty(&much, |_| true) > 0.8, "{}", rusty(&much, |_| true));
    // Another chance, other places.
    let other = made(&format!("{STEP}weather rust amount=0.45 up=0 seed=2"));
    assert!(other.at.len() != some.at.len());
}

#[test]
fn paint_wears_off_at_edges_and_dust_lies_on_top() {
    let box_ = "color c #2050a0\nbox size=1 color=c\n";
    let m = made(&format!("{box_}weather edges amount=0.6 color=#ff0000"));
    let red = |m: &Mesh, on: &dyn Fn(Vec3) -> bool| mean(m, on, &|c| c.x);
    let rim = |p: Vec3| p.abs().cmpgt(Vec3::splat(0.485)).bitmask().count_ones() >= 2;
    let flat = |p: Vec3| p.abs().cmpgt(Vec3::splat(0.4)).bitmask().count_ones() == 1;
    assert!(red(&m, &rim) > red(&m, &flat) + 0.3, "{} {}", red(&m, &rim), red(&m, &flat));
    let m = made(&format!("{box_}weather dust amount=0.9 color=#ff0000"));
    let (top, side) = (red(&m, &|p| p.y > 0.499), red(&m, &|p| p.y.abs() < 0.3));
    assert!(top > side + 0.3, "{top} {side}");
}

#[test]
fn wear_keeps_to_what_it_names() {
    let text = "color steel #8d9196
color grip #707070
part a at=0,0,0
  box size=0.4 color=steel
part b at=0,0,1
  box size=0.4 color=grip
part c at=0,0,2
  box size=0.4 color=steel
weather rust amount=1 only=steel not=c";
    let m = made(text);
    let of = |z: f32| rusty(&m, |p| (p.z - z).abs() < 0.3);
    assert!(of(0.0) > 0.8);
    assert_eq!((of(1.0), of(2.0)), (0.0, 0.0));
}

#[test]
fn no_two_stones_are_alike_and_each_fills_its_size() {
    let s = Vec3::new(1.0, 0.6, 0.8);
    let m = parse("stone size=1,0.6,0.8 base at=0,0,i*2 copies=6 steps=i%3 color=#808080").unwrap();
    let corner: Vec<Vec3> = m
        .items
        .iter()
        .map(|i| {
            let (lo, hi) = i.bounds();
            assert!((hi - lo - s).abs().max_element() < 0.07 && lo.y.abs() < 0.04, "{lo} {hi}");
            // How far it is broken off at one corner of its box.
            let mid = (lo + hi) * 0.5;
            Vec3::new(
                i.distance(mid + s * 0.5),
                i.distance(mid + s * Vec3::new(-0.5, 0.5, 0.5)),
                i.distance(lo),
            )
        })
        .collect();
    assert_eq!(corner.len(), 6);
    for a in 0..6 {
        for b in 0..a {
            assert!((corner[a] - corner[b]).length() > 0.02, "{a} and {b} are alike");
        }
    }
    // The same text gives the same stone, another seed another.
    let at = |seed: &str| parse(&format!("stone size=1 {seed}\n")).unwrap().items[0].distance(Vec3::splat(0.5));
    assert_eq!(at("seed=1"), at(""));
    assert!((at("seed=2") - at("seed=1")).abs() > 1e-3);
    // The heap from the kit stands on the ground, in the size asked for.
    let (lo, hi) = parse("use rock_pile size=2 height=1")
        .unwrap()
        .items
        .iter()
        .map(|i| i.bounds())
        .fold((Vec3::MAX, Vec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    assert!(lo.y > -0.15 && hi.y > 0.9 && hi.y < 1.1 && (hi - lo).x < 2.4, "{lo} {hi}");
    wrong("ball size=1\nstone seed=2", 2, "size");
    wrong("ball size=1\nstone size=1 blocky=2", 2, "from 0");
    wrong("ball size=1\nstone size=1 steps=30", 2, "0 to 8");
}

#[test]
fn a_label_follows_the_round_of_a_bottle() {
    let can = "color tin #808080\ncyl r=0.1 height=0.4 base color=tin\n";
    let on = |line: &str, turn: f32, y: f32| {
        let m = parse(&format!("{can}{line}")).unwrap();
        let f = voxel_clay::field::Field::new(&m);
        let (s, c) = turn.to_radians().sin_cos();
        f.paint(&f.groups[0], Vec3::new(0.1 * c, y, 0.1 * s)).0.rgb
    };
    // 0.3 m around a radius of 0.1 is 172 degrees: 86 to each side.
    let label = "paint plate rect=0.3,0.1 plane=front thick=0.002 at=0,0.2,0 wrap=0.1 color=#ff0000";
    for (turn, y, red) in [
        (0.0, 0.2, true),
        (80.0, 0.2, true),
        (-80.0, 0.24, true),
        (92.0, 0.2, false),
        (180.0, 0.2, false),
        (0.0, 0.27, false),
    ] {
        assert_eq!(on(label, turn, y).x > 0.9, red, "{turn} degrees, {y} up");
    }
    // A piece bends as a whole, its lines too; one that goes all around closes.
    let piece = "def ring\n  line 0,0,-0.32 0,0,0.32 width=0.02 color=#ff0000\nend\nuse ring at=0,0.3,0 wrap=0.1";
    for turn in [0.0, 90.0, 175.0, -100.0] {
        assert!(on(piece, turn, 0.3).x > 0.9, "{turn}");
        assert!(on(piece, turn, 0.33).x < 0.6, "{turn}");
    }
    // Raised letters stand out all along the round.
    let m = made(&format!(
        "{can}text \"IIIII\" height=0.05 thick=0.02 at=0,0.2,0 wrap=0.1 color=#ff0000"
    ));
    let far =
        m.at.iter()
            .filter(|p| p.y > 0.18 && p.y < 0.22)
            .map(|p| p.x.hypot(p.z))
            .fold(0.0, f32::max);
    assert!((far - 0.11).abs() < 0.002, "{far}");
    wrong(&format!("{can}paint ball size=0.1 wrap=0 color=tin"), 3, "radius");
    wrong("def a\n  ball size=1 wrap=1\nend\nuse a wrap=1", 2, "wrapped already");
}

#[test]
fn mistakes_in_wear_name_the_line() {
    let w = |s: &str, says: &str| wrong(&format!("ball size=1\nweather {s}"), 2, says);
    w("", "needs a kind");
    w("rusty", "there is no weather 'rusty'");
    w("rust amount=2", "from 0 to 1");
    w("rust size=0", "more than 0");
    w("rust only=nose", "neither a colour nor a part");
    w("rust colr=#ffffff", "colr");
    wrong("def a\n  ball size=1\n  weather rust\nend\nuse a", 3, "whole model");
}

#[test]
fn grown_surfaces_stand_out_in_shape_and_colour() {
    for s in ["bark", "rock", "driftwood", "layers", "husk", "rings", "leather"] {
        let m = made(&format!("color a #a08060 surface={s}\ncyl r=0.2 height=1 color=a"));
        let side: Vec<usize> = (0..m.at.len()).filter(|i| m.at[*i].y.abs() < 0.35).collect();
        let r: Vec<f32> = side.iter().map(|i| m.at[*i].x.hypot(m.at[*i].z)).collect();
        let deep = r.iter().fold(0.0f32, |a, b| a.max(*b)) - r.iter().fold(1.0f32, |a, b| a.min(*b));
        assert!(deep > 0.0015 && deep < 0.09, "{s} is {deep} deep");
        let g: Vec<f32> = side.iter().map(|i| m.paint[*i].rgb.y).collect();
        let mean = g.iter().sum::<f32>() / g.len() as f32;
        let var = (g.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / g.len() as f32).sqrt();
        assert!(var > 0.02, "{s} varies by {var}");
    }
}

#[test]
fn numbers_can_be_picked_and_angles_found() {
    let high = |sum: &str| {
        let m = parse(&format!("box size=1,{sum},1")).unwrap();
        let (lo, hi) = m.items[0].bounds();
        hi.y - lo.y
    };
    for (sum, is) in [
        ("pick(0,1,2,3)", 1.0),
        ("pick(4,1,2,3)", 2.0),
        ("pick(-1,1,2,3)", 3.0),
        ("asin(0.5)", 30.0),
        ("acos(0)", 90.0),
        ("atan(1)", 45.0),
        ("atan(1,-1)", 135.0),
    ] {
        assert!((high(sum) - is).abs() < 1e-3, "{sum} is {}", high(sum));
    }
    wrong("box size=pick(1)", 1, "a list");
    wrong("box size=1,asin(2),1", 1, "from -1 to 1");
    wrong("path a spiral r=1 turns=2", 1, "a spiral needs r");
    // A flat spiral runs from one distance to the other, all in one height.
    let (lo, hi) = parse("path a spiral r=0.1,0.5 turns=3 at=0,1,0\ntube a r=0.01").unwrap().items[0].bounds();
    assert!(
        (hi.x - 0.51).abs() < 0.01 && (lo.y - 0.99).abs() < 1e-3 && (hi.y - 1.01).abs() < 1e-3,
        "{lo} {hi}"
    );
}

#[test]
fn a_melted_joint_keeps_its_colours_apart() {
    let m = parse("part a\n  ball size=0.4 color=#ff0000\npart b on a at=0.3,0,0 melt=0.1\n  ball size=0.4 color=#0000ff").unwrap();
    let f = voxel_clay::field::Field::new(&m);
    // Nearer to one ball by 8 mm is wholly its colour.
    let at = |x: f32| f.paint(&f.groups[0], Vec3::new(0.15 + x, 0.13, 0.0)).0.rgb;
    assert!(at(-0.008).x > 0.95 && at(0.008).z > 0.95, "{} {}", at(-0.008), at(0.008));
}

#[test]
fn the_new_pieces_of_the_kit_fill_the_size_asked_for() {
    for (text, size) in [
        ("shingles wide=2 long=1 size=0.2", [1.04, 0.07, 2.0]),
        ("weatherboards wide=2 height=1 board=0.1", [0.05, 1.05, 2.0]),
        ("bow size=0.4 band=0.1", [0.17, 0.45, 0.5]),
        ("rose size=0.2 stem=0", [0.22, 0.12, 0.22]),
        ("flame height=1 wide=0.4", [0.4, 1.1, 0.4]),
        ("barcode", [0.0; 3]),
        ("small_print", [0.0; 3]),
    ] {
        let m = made(&format!("box size=0.001 color=#ffffff\nuse {text}"));
        let (lo, hi) = m.bounds();
        let got = hi - lo;
        for k in 0..3 {
            assert!(size[k] == 0.0 || got[k] < size[k] * 1.3 && got[k] > size[k] * 0.6, "{text}: {got}");
        }
    }
}
