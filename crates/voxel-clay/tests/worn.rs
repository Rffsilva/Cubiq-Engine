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
    let young = m(0.3);
    let (seam, wall) = (rusty(&young, inner), rusty(&young, open));
    assert!(seam > wall * 2.0 && seam > 0.3, "{seam} {wall}");
    assert!(
        rusty(&some, inner) > rusty(&some, open) + 0.15,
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
    // Only a thin line of it, and not all along.
    assert!(red(&m, &rim) > red(&m, &flat) + 0.1, "{} {}", red(&m, &rim), red(&m, &flat));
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

/// The model as a picture with dots of `dot` metres shows a place.
fn seen(text: &str, dot: f32, at: &[(Vec3, Vec3)]) -> Vec<voxel_clay::Paint> {
    let m = parse(text).unwrap().flat();
    let f = voxel_clay::Field::shown(&m, |_| (dot * 1.3, dot));
    at.iter()
        .map(|(p, n)| {
            let near = f.near(*p, 0.05);
            f.dot(&near, *p, *n, dot, f.around(&near, *p, *n)).0
        })
        .collect()
}

#[test]
fn camouflage_lies_on_any_shape_part_and_piece() {
    let base = "style plain\ncolor c #808080\ncolor k #101010\ncolor g #cfe6ff clear=0.7\n";
    let kinds = |m: &Mesh, on: &dyn Fn(Vec3) -> bool| {
        let mut all: Vec<[u8; 3]> = vec![];
        for (p, c) in m.at.iter().zip(&m.paint).filter(|x| on(*x.0)) {
            let _ = p;
            let c = (c.rgb * 20.0).round().to_array().map(|v| v as u8);
            if !all.contains(&c) {
                all.push(c);
            }
        }
        all.len()
    };
    let every = |_: Vec3| true;
    for line in [
        "box size=1 color=c camo=woodland",
        "box size=1 color=c camo=#ff0000,#00ff00,#0000ff camo_size=0.3",
        "part a camo=desert\n  box size=1 color=c",
        "def crate\n  box size=1 color=c\nend\nuse crate camo=urban camo_pixels=0.04",
        "color d #707a50 camo=digital camo_size=0.4\nbox size=1 color=d",
    ] {
        let n = kinds(&made(&format!("{base}{line}")), &every);
        assert!(n >= 4, "{line}: {n} colours");
    }
    // Glass and black things keep their colour, unless they are named.
    let two = "part a camo=desert MORE\n  box size=1 color=c\npart b on a at=0,0,2\n  box size=1 color=k\n  box size=1 at=2,0,0 color=g";
    let takes = |more: &str| -> Vec<bool> {
        let m = parse(&format!("{base}{}", two.replace("MORE", more))).unwrap();
        m.items.iter().map(|i| i.camo.is_some()).collect()
    };
    assert_eq!(takes(""), [true, false, false]);
    assert_eq!(takes("camo_only=k,g"), [false, true, true]);
    assert_eq!(takes("camo_not=c"), [false, false, false]);
    wrong("part a camo=snow camo_only=nobody\n  box size=1", 1, "nobody");
    // Large patches with many small bits at their edges: far more changes
    // of colour along a line than there are patches.
    let m = parse(&format!("{base}box size=4 color=c camo=#000000,#ffffff camo_size=1")).unwrap();
    let f = voxel_clay::Field::new(&m);
    let at = |i: i32, j: i32| {
        f.paint(&f.groups[0], Vec3::new(i as f32 * 0.004 - 2.0, j as f32 * 0.4 - 1.8, 2.0))
            .0
            .rgb
    };
    let turns: usize = (0..10).map(|j| (1..1000).filter(|i| at(*i, j) != at(i - 1, j)).count()).sum();
    assert!((80..1500).contains(&turns), "{turns}");
    // Voxels wear it too.
    let v = voxel_clay::voxels::voxels(&parse("box size=2 camo=snow camo_size=0.6").unwrap(), 0.05, false);
    let mut all: Vec<[u8; 3]> = v.cells.iter().map(|c| (c.1.rgb * 20.0).to_array().map(|v| v as u8)).collect();
    all.sort_unstable();
    all.dedup();
    assert!(all.len() >= 4, "{all:?}");
    wrong("box size=1 camo=tiger", 1, "woodland");
    wrong("box size=1 camo_size=0.2", 1, "goes with camo=");
    wrong(
        "part a camo=snow\n  box size=1 camo=#ff0000,#00ff00,#0000ff,#ffffff,#000000,#111111",
        2,
        "at most",
    );
}

#[test]
fn rubbed_edges_are_thin_crisp_and_broken() {
    let text = |more: &str| {
        format!("style plain patina=0\ncolor c #2050a0 rough=0.5\nbox size=1 color=c\nweather edges amount=0.45 color=#ff0000 {more}")
    };
    // Beside an upright edge, `off` metres from it.
    let row = |more: &str, off: f32| {
        let at: Vec<(Vec3, Vec3)> = (0..300)
            .map(|i| (Vec3::new(0.5, i as f32 * 0.003 - 0.45, 0.5 - off), Vec3::X))
            .collect();
        let all = seen(&text(more), 0.0008, &at);
        all.iter().filter(|c| c.rgb.x > 0.6).count() as f32 / 300.0
    };
    let (rim, near, far) = (row("", 0.0006), row("", 0.007), row("", 0.03));
    assert!(rim > 0.35 && rim < 0.97, "{rim} on the edge");
    assert!(near < rim * 0.5, "{near} beside it, {rim} on it");
    assert_eq!(far, 0.0);
    // A width of its own, and no chips.
    assert!(row("size=0.012", 0.007) > near + 0.15);
    assert!(row("chips=0", 0.009) <= row("chips=3", 0.009));
    wrong("box size=1\nweather edges chips=9", 2, "chips");
}

#[test]
fn old_metal_is_dark_in_its_grooves_and_keeps_its_hue() {
    let text = |more: &str| {
        format!(
            "color gold #d9a441 rough=0.3 metal=1\ncolor wood #6b4226\nbox size=1 color=gold\nseam -0.4,0.5,0 0.4,0.5,0 width=0.03\nbox size=1 at=0,0,2 color=wood\n{more}"
        )
    };
    let at = [
        (Vec3::new(0.1, 0.49, 0.0), Vec3::Y),
        (Vec3::new(0.1, 0.5, 0.25), Vec3::Y),
        (Vec3::new(0.1, 0.5, 2.0), Vec3::Y),
    ];
    let (new, old) = (seen(&text(""), 0.001, &at), seen(&text("weather antique amount=0.7"), 0.001, &at));
    let light = |c: &voxel_clay::Paint| c.rgb.element_sum();
    assert!(light(&old[0]) < light(&new[0]) * 0.75, "{:?} {:?}", new[0].rgb, old[0].rgb);
    assert!(light(&old[1]) > light(&old[0]) * 1.5);
    assert!(old[1].rgb.x > old[1].rgb.z * 1.5 && old[1].metal > 0.9);
    // Only metal ages so.
    assert_eq!(new[2].rgb, old[2].rgb);
}

#[test]
fn polished_metal_has_a_sky_and_a_ground_in_it() {
    let look = |mirror: &str| {
        let text = format!("color chrome #e8eaee rough=0.05 metal=1 {mirror}\nball size=1 color=chrome");
        let way = Vec3::new(1.0, -0.35, 0.0).normalize();
        let c = seen(&text, 0.002, &[(Vec3::Y * 0.5, Vec3::Y), (way * 0.5, way)]);
        c[1].rgb.y / c[0].rgb.y
    };
    assert!(look("") < 0.75, "{}", look(""));
    assert!(look("mirror=0") > 0.85, "{}", look("mirror=0"));
    wrong("color c #ffffff mirror=0.5\nball size=1 color=c", 1, "metal=1");
}

#[test]
fn a_figure_may_have_wear_of_its_own() {
    let text = |inside: &str, outside: &str| {
        format!(
            "color steel #8d9196\nbox size=0.4 at=0,0.2,0 color=steel\nfigure a at=0,0,1\n  ball size=0.4 at=0,0.3,0 color=steel\n  {inside}\nend\n{outside}"
        )
    };
    let there = |p: Vec3| p.z > 0.6;
    let of = |inside: &str, outside: &str| {
        let m = made(&text(inside, outside));
        (rusty(&m, there), rusty(&m, |p| !there(p)))
    };
    let (own, other) = of("weather rust amount=1 only=steel", "");
    assert!(own > 0.7 && other == 0.0, "{own} {other}");
    let (own, other) = of("", "weather rust amount=1");
    assert!(own == 0.0 && other > 0.7, "{own} {other}");
    assert!(of("", "weather rust amount=1 only=a").0 > 0.7);
    // The same where all is one, as in voxels.
    let all = parse(&text("weather rust amount=1 only=steel", "")).unwrap().flat();
    assert!(all.weather[0].takes(all.items[1].colour, all.items[1].part) && !all.weather[0].takes(all.items[0].colour, all.items[0].part));
}

#[test]
fn rust_in_a_picture_comes_in_stages() {
    let at: Vec<_> = (0..900)
        .map(|i| {
            (
                Vec3::new(0.5, (i % 30) as f32 * 0.03 + 0.06, (i / 30) as f32 * 0.03 - 0.44),
                Vec3::X,
            )
        })
        .collect();
    // How far each place is on the way from grey to brown.
    let of = |amount: f32| -> Vec<f32> {
        let text = format!("style plain patina=0\ncolor steel #8d9196\nbox size=1 base color=steel\nweather rust amount={amount}");
        seen(&text, 0.002, &at).iter().map(|c| (c.rgb.x - c.rgb.z) / 0.3).collect()
    };
    let all = [0.0, 0.3, 0.5, 0.8].map(of);
    let mean = |v: &Vec<f32>| v.iter().sum::<f32>() / v.len() as f32;
    for w in all.windows(2) {
        assert!(mean(&w[1]) > mean(&w[0]) + 0.05, "{} {}", mean(&w[0]), mean(&w[1]));
    }
    // Not two flat colours: a good part of it is a film or thin.
    let between = all[2].iter().filter(|v| **v > 0.15 && **v < 0.75).count();
    assert!(between > at.len() / 5, "{between}");
}

#[test]
fn polished_metal_shows_a_light() {
    let ways: Vec<_> = (0..24)
        .flat_map(|i| (0..12).map(move |k| (i as f32 * 0.2618, k as f32 * 0.13)))
        .map(|(a, h)| Vec3::new(a.cos() * h.cos(), h.sin(), a.sin() * h.cos()))
        .map(|d| (d * 0.5, d))
        .collect();
    let span = |rough: f32| {
        let c = seen(
            &format!("style plain patina=1\ncolor copper #a85a30 rough={rough} metal=1\nball size=1 color=copper"),
            0.002,
            &ways,
        );
        let l: Vec<f32> = c.iter().map(|c| c.rgb.y).collect();
        l.iter().cloned().fold(0.0, f32::max) / l.iter().cloned().fold(9.0, f32::min)
    };
    let (polished, dull) = (span(0.15), span(0.8));
    assert!(polished > 1.6 && polished > dull * 1.2, "{polished} {dull}");
}

#[test]
fn glass_shows_windows_and_is_denser_where_it_is_thick() {
    let ways: Vec<_> = (0..120)
        .map(|i| i as f32 * 0.05236)
        .map(|a| Vec3::new(a.cos(), 0.0, a.sin()))
        .map(|d| (d * 0.5, d))
        .collect();
    let span = |clear: f32, glass: &str, thin: bool| {
        let cut = if thin { "\ncut ball size=0.98" } else { "" };
        let c = seen(
            &format!("style plain\ncolor g #a0c8d0 clear={clear} {glass}\nball size=1 color=g{cut}"),
            0.002,
            &ways,
        );
        let l: Vec<f32> = c.iter().map(|c| c.clear).collect();
        (l.iter().cloned().fold(9.0, f32::min), l.iter().cloned().fold(0.0, f32::max))
    };
    let (window, plain) = span(0.8, "rough=0.05", true);
    assert!(window < 0.4 && plain > 0.75, "{window} {plain}");
    let deep = |clear| span(clear, "rough=0.05", true).1 - span(clear, "rough=0.05", false).1;
    let (green, water) = (deep(0.4), deep(0.8));
    assert!(green > 0.15 && water < 0.08, "{green} {water}");
    // Gauze and wings mirror nothing, and `mirror=0` leaves it all out.
    for g in ["rough=0.6", "rough=0.05 mirror=0"] {
        let (a, b) = span(0.8, g, true);
        assert!((a - 0.8).abs() < 0.01 && (b - 0.8).abs() < 0.01, "{g}: {a} {b}");
    }
}
