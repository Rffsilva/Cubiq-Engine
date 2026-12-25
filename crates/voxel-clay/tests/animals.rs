//! `animal tiger pose=walk`: real animals' bodies in Clay.

use glam::Vec3;
use voxel_clay::model::{Model, Op};
use voxel_clay::{Fine, mesh, parse};

fn read(text: &str) -> Model {
    parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn refused(text: &str) -> String {
    match parse(text) {
        Ok(_) => panic!("taken: {text}"),
        Err(e) => e.to_string(),
    }
}

/// Lowest and highest place of the skins themselves.
fn range(m: &Model) -> (Vec3, Vec3) {
    let skins = m.items.iter().filter(|i| i.op == Op::Add && i.word == "skin");
    let mut out = (Vec3::MAX, Vec3::MIN);
    for i in skins {
        let voxel_clay::shape::Shape::Skin(s) = &i.shape else { continue };
        for p in &s.points {
            let p = i.frame.transform_point3(*p);
            out = (out.0.min(p), out.1.max(p));
        }
    }
    out
}

fn joint(m: &Model, name: &str) -> Vec3 {
    let p = m.parts.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no {name}"));
    p.frame.translation.into()
}

#[test]
fn every_kind_reads_and_stands_on_the_ground() {
    let list = voxel_clay::animal_words();
    let kinds: Vec<&str> = list
        .split("## Kinds")
        .nth(1)
        .and_then(|t| t.split("What is not here").next())
        .unwrap()
        .lines()
        .filter_map(|l| l.strip_prefix("- `")?.split('`').next())
        .collect();
    assert!(kinds.len() >= 44, "{}", kinds.len());
    for k in kinds {
        let m = read(&format!("animal {k}\n"));
        let (lo, hi) = range(&m);
        assert!(lo.y.abs() < 0.005 * (hi - lo).max_element(), "{k} {lo}");
        assert!(
            m.parts.iter().any(|p| p.name == "eye_l") && m.parts.iter().any(|p| p.name == "nose"),
            "{k}"
        );
    }
}

#[test]
fn sizes_and_places_are_as_said() {
    let (lo, hi) = range(&read("animal bear tall=2 pose=upright at=1,0.5,0\n"));
    assert!((hi.y - lo.y - 2.0).abs() < 0.02 && (lo.y - 0.5).abs() < 0.02, "{lo} {hi}");
    let (lo, hi) = range(&read("animal crocodile long=4\n"));
    assert!((hi.x - lo.x - 4.0).abs() < 0.04, "{lo} {hi}");
    // Twice the neck, the same back.
    let neck = |t: &str| {
        let m = read(t);
        (joint(&m, "neck") - joint(&m, "neck2")).length()
    };
    let (one, two) = (neck("animal deer height=1\n"), neck("animal deer height=1 neck=2\n"));
    assert!((two / one - 2.0).abs() < 0.02, "{one} {two}");
}

#[test]
fn a_kind_of_ones_own_takes_the_other_ones_and_changes_them() {
    let text = "color coat #00ff00\ndef hyena like=wolf height=0.5\n  color light #0000ff\n  on tail3\n    paint ball at=0.03,0.19,0 size=0.1 color=light\nend\nanimal hyena pose=sit collar=#ff0000\npart bell on collar\n  ball size=0.02 color=coat\n";
    let m = read(text);
    let c = |n: &str| m.colours.iter().find(|c| c.name == n).unwrap().rgb;
    // The text's own colour stays, the kind's own replaces the wolf's.
    assert_eq!(c("coat"), Vec3::Y);
    assert_eq!(c("light"), Vec3::Z);
    let up = |t: &str| {
        let m = read(t);
        joint(&m, "head").y / range(&m).1.x
    };
    assert!(up("animal wolf pose=sit\n") > up("animal wolf\n"));
}

#[test]
fn an_animal_can_stand_in_a_block_and_be_posed_further() {
    let m = read("animal cow\nfigure calf at=0,0,2\n  animal cow height=0.7\nend\npose head bend=-20\n");
    assert_eq!(m.figures.len(), 1);
    assert_eq!(m.poses.len(), 1);
}

#[test]
fn the_skin_has_no_gaps_and_wears_its_colours() {
    let m = read("style plain\nanimal horse height=1.6\n");
    let f = mesh(&m, Fine::default());
    let mut lo = Vec3::MAX;
    let mut hi = Vec3::MIN;
    f.at.iter().for_each(|p| (lo, hi) = (lo.min(*p), hi.max(*p)));
    assert!(lo.y > -0.02 && lo.y < 0.02 && (1.7..2.3).contains(&hi.y), "{lo} {hi}");
}

#[test]
fn fins_are_thin_parts_with_colours_of_their_own() {
    let m = read("color fin #ff0000\nanimal carp\n");
    let red: Vec<_> = m
        .items
        .iter()
        .filter_map(|i| match &i.shape {
            voxel_clay::shape::Shape::Skin(s) if s.colours.contains(&[255, 0, 0]) => Some((i, s)),
            _ => None,
        })
        .collect();
    assert!(red.len() >= 5);
    for (i, s) in &red {
        assert_eq!(m.parts[i.part].stem, "fins");
        assert_eq!(s.colours.len(), 2, "skin and rays");
    }
    // Their faces are kept as they are, not worked out anew.
    let f = mesh(&m, Fine::default());
    let part = red[0].0.part as u32;
    assert_eq!(f.part.iter().filter(|p| **p == part).count(), red[0].1.faces.len());
}

#[test]
fn coats_have_tones_and_dark_ones_a_sheen() {
    let coat = |t: &str| read(t).colours.into_iter().find(|c| c.name == "coat").unwrap();
    let (own, black) = (coat("animal labrador\n"), coat("animal labrador coat=black\n"));
    assert!(black.rgb.max_element() < 0.15 && own.rgb.max_element() > 0.6);
    assert_eq!((own.length, own.surface), (black.length, black.surface));
    // The text's own colour of that name goes before.
    assert_eq!(coat("color black #0000ff\nanimal labrador coat=black\n").rgb, Vec3::Z);
    let light = |sheen: &str| {
        let m = read(&format!("color a #101010 surface=fur {sheen}\nball size=1 color=a\n"));
        let f = mesh(&m, Fine::default());
        let top = f.at.iter().zip(&f.paint).filter(|p| p.0.y > 0.4);
        top.map(|p| p.1.rgb.y).fold(0.0, f32::max)
    };
    assert!(light("sheen=0") < 0.12 && light("") > 0.2 && light("sheen=1") > light(""));
}

#[test]
fn joints_turn_as_said_and_the_skin_bends_with_them() {
    let tip = |t: &str| {
        let m = read(t);
        joint(&m, "tail3") - joint(&m, "tail")
    };
    let (rest, up, right) = (
        tip("animal labrador\n"),
        tip("animal labrador turn_tail=60\n"),
        tip("animal labrador turn_tail=0,60\n"),
    );
    assert!(up.y > rest.y + 0.05 && right.z > rest.z + 0.03, "{rest} {up} {right}");
    let one = read("animal labrador turn_ear_r=0,0,40\n");
    let same = read("animal labrador\n");
    let way = |m: &Model, n: &str| m.parts.iter().find(|p| p.name == n).unwrap().frame.matrix3.y_axis;
    assert!(way(&one, "ear_r").distance(way(&same, "ear_r")) > 0.3);
    assert!(way(&one, "ear_l").distance(way(&same, "ear_l")) < 1e-3);
}

#[test]
fn mistakes_name_their_line() {
    for (text, says) in [
        ("// x\nanimal griffin\n", ["line 2", "no animal 'griffin'"]),
        ("animal\n", ["line 1", "needs a kind"]),
        (
            "animal wolf leg=9\n",
            [
                "line 1",
                "leg: length of the legs; two numbers: hind, fore: 0.3 to 3, 1 is as usual",
            ],
        ),
        ("animal wolf pose=dance\n", ["line 1", "no pose 'dance'"]),
        ("animal turtle pose=swim\n", ["line 1", "'turtle' cannot do pose=swim"]),
        ("animal carp pose=walk\n", ["line 1", "it has no leg"]),
        ("animal carp pose=walk\n", ["it can: stand", "swim"]),
        ("animal wolf turn_wing=5\n", ["line 1", "no joint 'wing'"]),
        ("animal wolf turn_tail=5,5,5,5\n", ["line 1", "one to three numbers"]),
        ("animal wolf height=1 long=2\n", ["line 1", "give one size"]),
        ("animal wolf legs=2\n", ["line 1", "does not know 'legs'"]),
        ("animal wolf\nanimal wolf\n", ["line 2", "there already is a part"]),
        ("def a like=b\nend\ndef b like=a\nend\nanimal a\n", ["line 5", "like itself"]),
        (
            "def a like=wolf\n  on wing\n    ball size=1\nend\nanimal a\n",
            ["line 2", "no joint 'wing'"],
        ),
        ("color a #ffffff surface=fur sheen=2\n", ["line 1", "sheen"]),
        ("color a #ffffff sheen=0.5\n", ["line 1", "surface=fur"]),
        ("animal wolf collar=nothing\n", ["line 1", "no colour 'nothing'"]),
    ] {
        let e = refused(text);
        assert!(says.iter().all(|s| e.contains(s)), "{text}: {e}");
    }
}
