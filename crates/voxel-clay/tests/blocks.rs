//! Voxels as someone who builds with blocks would place them.

use std::collections::{HashMap, HashSet};

use glam::{IVec3, Vec3};
use voxel_clay::voxels::{Voxels, voxels};
use voxel_clay::{Model, parse};

fn read(text: &str) -> Model {
    parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn made(text: &str, cell: f32) -> Voxels {
    voxels(
        &read(&format!("model t\ncolor a #808080\ncolor r #ff0000\ncolor b #0000ff\n{text}")),
        cell,
        false,
    )
}

/// Each voxel's place in the world, in voxels, and its colour.
fn at(v: &Voxels) -> HashMap<IVec3, Vec3> {
    let from = (v.origin / v.cell).round().as_ivec3();
    v.cells.iter().map(|c| (c.0 + from, c.1.rgb)).collect()
}

fn red(c: Vec3) -> bool {
    c.x > 0.8 && c.y < 0.2
}

fn whole(cells: &HashSet<IVec3>) -> bool {
    let Some(first) = cells.iter().next() else { return false };
    let (mut seen, mut next) = (HashSet::from([*first]), vec![*first]);
    while let Some(p) = next.pop() {
        for k in 0..27 {
            let q = p + IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1);
            if cells.contains(&q) && seen.insert(q) {
                next.push(q);
            }
        }
    }
    seen.len() == cells.len()
}

#[test]
fn a_string_and_a_blade_are_one_voxel_thick_and_whole() {
    for cell in [1.0 / 16.0, 1.0 / 64.0, 1.0 / 256.0] {
        let r = cell * 0.1;
        let v = made(&format!("tube 0,0,0 0.3,0.7,0.2 -0.1,1.1,0.5 r={r} color=a"), cell);
        let all: HashSet<IVec3> = at(&v).into_keys().collect();
        let long = 1.1 / cell;
        assert!(
            whole(&all) && all.len() as f32 > long * 0.9 && (all.len() as f32) < long * 2.0,
            "{cell}: {}",
            all.len()
        );
        // Right between the middles of voxels, where it once vanished.
        let v = made(&format!("box size=1,{},{} at=0,0.5,0 color=a", cell * 6.0, cell * 0.4), cell);
        let wide: HashSet<i32> = at(&v).keys().map(|p| p.z).collect();
        assert_eq!(wide.len(), 1, "{cell}");
        assert_eq!(v.cells.len(), 6 * (1.0 / cell) as usize, "{cell}");
    }
}

#[test]
fn stripes_too_close_for_voxels_lose_every_second_one() {
    // One stripe every 1.4 voxels.
    let v = made(
        "box size=1,1.4,1 at=0,0.7,0 color=a\npaint box size=2,0.03,2 at=0,0.07*(i+0.5),0 copies=20 color=r",
        0.05,
    );
    let side: Vec<bool> = (0..28)
        .map(|y| at(&v).get(&IVec3::new(9, y, 0)).copied().is_some_and(red))
        .collect();
    let n = side.iter().filter(|r| **r).count();
    assert!((9..=10).contains(&n), "{side:?}");
    assert!(side.windows(2).all(|w| !(w[0] && w[1])), "{side:?}");
}

#[test]
fn small_paint_is_clean_and_ornament_too_small_goes() {
    // A button of one voxel, off the grid: one voxel.
    let v = made("box size=1 at=0,0.5,0 color=a\npaint ball size=0.06 at=0.5,0.52,0.13 color=r", 0.05);
    assert_eq!(at(&v).values().filter(|c| red(**c)).count(), 1);
    // Twenty crumbs a fifth of a voxel big: none.
    let v = made(
        "box size=1 at=0,0.5,0 color=a\npaint ball size=0.01 at=0.5,0.1+0.04*i,0.13 copies=20 color=r",
        0.05,
    );
    assert!(!at(&v).values().any(|c| red(*c)));
}

#[test]
fn what_stands_proud_shows() {
    // A sill stands out by a tenth of a voxel; the wall was drawn first.
    let v = made("box size=1 at=0,0.5,0 color=a\nbox size=0.3,0.2,0.6 at=0.355,0.5,0 color=r", 0.05);
    let v = at(&v);
    let n = (0..20).filter(|y| v.get(&IVec3::new(9, *y, 0)).copied().is_some_and(red)).count();
    assert_eq!(n, 4);
}

#[test]
fn two_halves_come_out_alike() {
    let text = "ball size=0.8 at=0,0.5,0 color=a\ncyl r=0.013 height=0.5 at=0.1,0.7,0.23 aim=up+right pair color=b\n\
        paint ball size=0.12 at=0.36,0.6,0.17 pair color=r\npaint box size=1,0.02,0.09 at=0.4,0.35,0.11 pair color=b\n\
        tube 0,0.2,0.3 0.3,0.1,0.5 r=0.03,0.005 pair color=a\nbox size=0.013,0.4,0.2 at=0.2,0.9,0.31 pair color=r";
    for cell in [0.05, 1.0 / 32.0, 1.0 / 64.0] {
        let v = at(&made(text, cell));
        for (p, c) in &v {
            let twin = v.get(&IVec3::new(p.x, p.y, -1 - p.z));
            assert!(
                twin.is_some_and(|t| (*t - *c).abs().max_element() < 1e-3),
                "{cell}: {p} {c} {twin:?}"
            );
        }
    }
}

#[test]
fn small_letters_are_squares_and_smaller_ones_bars() {
    let count = |h: f32, cell: f32| {
        let v = made(&format!("text \"HI\" height={h} thick=0.01 at=0.003,0.5,0.001 color=r"), cell);
        let all: HashSet<IVec3> = at(&v).into_keys().collect();
        let (lo, hi) = all.iter().fold((IVec3::MAX, IVec3::MIN), |a, p| (a.0.min(*p), a.1.max(*p)));
        (all.len(), hi - lo + IVec3::ONE)
    };
    // H is 11 squares, I is 5, on a field of 5 by 5.
    assert_eq!(count(0.1, 0.02), (16, IVec3::new(1, 5, 5)));
    let (n, size) = count(0.04, 0.02);
    assert!(size.y == 1 && n as i32 == size.z, "{n} {size}");
}

#[test]
fn a_text_chooses_how_tidy_and_how_many_colours() {
    let lines = "color a #20c040 to=#c02040 along=up\nball size=1 at=0,0.5,0 color=a";
    let count = |out: &str| {
        let v = voxels(&read(&format!("model t\n{out}\n{lines}")), 0.05, false);
        let all: HashSet<[u32; 3]> = v.cells.iter().map(|c| c.1.rgb.to_array().map(f32::to_bits)).collect();
        all.len()
    };
    assert!(count("output voxels") > 6);
    assert_eq!(count("output voxels colours=6"), 6);
    assert_eq!(count("output voxels clean=0 colours=3"), 3);
    // Left as they fall, stripes this close are a mess again.
    let stripes = "color a #808080\ncolor r #ff0000\nbox size=1,1.4,1 at=0,0.7,0 color=a\n\
        paint box size=2,0.03,2 at=0,0.07*(i+0.5),0 copies=20 color=r";
    let v = voxels(&read(&format!("model t\noutput voxels clean=0\n{stripes}")), 0.05, false);
    let n = (0..28)
        .filter(|y| at(&v).get(&IVec3::new(9, *y, 0)).copied().is_some_and(red))
        .count();
    assert!(n > 15, "{n}");
    for (bad, says) in [
        ("output voxels clean=2", "clean is 0"),
        ("output voxels colours=1", "colours is 2 to 128"),
        ("output voxels size=512", "are for output smooth"),
        ("output voxels tidy=1", "clean= and colours="),
        ("output smooth clean=1", "for output voxels"),
    ] {
        let e = parse(&format!("model t\n{bad}\nball size=1")).unwrap_err().to_string();
        assert!(e.contains("line 2") && e.contains(says), "{bad}: {e}");
    }
}

#[test]
fn a_thin_wall_round_a_hollow_stays_closed() {
    // The walls are a quarter of a voxel thick and miss the middles of all.
    let text = "box size=0.82,0.6,0.82 at=0,0.5,0 color=a\ncut box size=0.77,1,0.77 at=0,0.8,0 color=b";
    let v = at(&made(text, 0.1));
    for y in 3..7 {
        for k in -3..3 {
            // A wall lies in one of two voxels, on each of the four sides.
            for way in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                let along = if way.x == 0 { IVec3::X } else { IVec3::Z };
                let from = way.min(IVec3::ZERO) + IVec3::new(0, y, 0) + along * k;
                assert!((3..=4).any(|n| v.contains_key(&(from + way * n))), "a gap at height {y}, {way} {k}");
            }
        }
    }
}

#[test]
fn fine_lines_do_not_swallow_what_they_are_drawn_on() {
    let text = "ball size=0.1 at=0,0.5,0 color=a\n\
        line 0.05*cos(i*30),0.47,0.05*sin(i*30) 0.05*cos(i*30),0.53,0.05*sin(i*30) copies=12 width=0.004 color=r";
    let v = made(text, 0.03);
    assert!(!v.cells.is_empty() && v.cells.iter().all(|c| !red(c.1.rgb)), "{:?}", v.cells.len());
}

/// How many cells each slice of a model along an axis has.
fn slices(text: &str, cell: f32, axis: usize) -> Vec<usize> {
    let v = voxels(&parse(text).unwrap(), cell, true);
    let mut out = std::collections::BTreeMap::new();
    for c in &v.cells {
        *out.entry(c.0[axis]).or_insert(0) += 1;
    }
    out.into_values().collect()
}

#[test]
fn a_slight_taper_makes_no_steps() {
    for (text, axis) in [
        ("cyl 0,0.203,0.01 0.4,0.203,0.01 r=0.02,0.016 color=#808080", 0),
        ("box size=0.045,0.2,0.04 top=0.8 color=#808080", 1),
        (
            "loft 0,0.2,0.1 ellipse=0.036,0.027 0,0.1,0.1 ellipse=0.034,0.028 0,0,0.1 ellipse=0.04,0.032 plane=top color=#808080",
            1,
        ),
        ("tube 0.1,0.2,0.1 0.1,0.1,0.1 0.1,0,0.1 r=0.013,0.017,0.014 flat color=#808080", 1),
    ] {
        let all = slices(text, 0.0151, axis);
        assert!(all.len() > 10 && all.iter().all(|n| *n == all[0]), "{text}: {all:?}");
    }
    // A cone stays one.
    let cone = slices("cyl r=0.04,0.005 height=0.2 color=#808080", 0.0151, 1);
    assert!(cone[0] > cone[cone.len() - 1] * 3, "{cone:?}");
}

#[test]
fn a_tiny_bolt_is_no_white_speck() {
    let bright = |size: f32| {
        let text = format!("box size=0.4,0.2,0.1 color=#303030\nball size={size} at=0,0,0.05 color=bolt\n",);
        let v = voxels(&parse(&format!("color bolt #f0f0f0 metal=0.9\n{text}")).unwrap(), 0.02, false);
        v.cells.iter().map(|c| c.1.rgb.y).fold(0.0, f32::max)
    };
    assert!(bright(0.01) < 0.55, "{}", bright(0.01));
    assert!(bright(0.05) > 0.85, "{}", bright(0.05));
}
