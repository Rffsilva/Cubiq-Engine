//! `room NAME apart=...`: things packed into a shape without touching.

use glam::Vec3;
use voxel_clay::model::Model;
use voxel_clay::parse;

fn read(text: &str) -> Model {
    parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn middles(m: &Model, colour: &str) -> Vec<Vec3> {
    let of = |i: &&voxel_clay::model::Item| m.colours[i.colour].name == colour;
    m.items.iter().filter(of).map(|i| i.frame.translation.into()).collect()
}

const FRUIT: &str =
    "color red #ff0000\npart fruit at=0,1,0 turn=0,0,30\n  room pulp apart=0.1\n    ball size=1\n    cut box size=0.2,2,2\n  end\n";

#[test]
fn packed_things_fill_the_room_and_do_not_touch() {
    let m = read(&format!("{FRUIT}  ball size=0.1 over=pulp color=red\n"));
    let p = middles(&m, "red");
    // The room itself is not seen.
    assert_eq!(p.len(), m.items.len());
    assert!((200..600).contains(&p.len()), "{}", p.len());
    let back = m.parts[0].frame.inverse();
    for (i, a) in p.iter().enumerate() {
        assert!(p[..i].iter().all(|b| a.distance(*b) > 0.0999));
        let q = back.transform_point3(*a);
        assert!(q.length() < 0.4501 && q.x.abs() > 0.1499, "{q}");
    }
    assert_eq!(p, middles(&read(&format!("{FRUIT}  ball size=0.1 over=pulp color=red\n")), "red"));
}

#[test]
fn some_of_them_are_spread_and_each_knows_its_place() {
    let m = read(&format!(
        "{FRUIT}  ball size=0.05,0.1,0.05 over=pulp copies=12 aim=px,py,pz color=red\n"
    ));
    assert_eq!(m.items.len(), 12);
    let back = m.parts[0].frame.inverse();
    for i in &m.items {
        let f = back * i.frame;
        let out = Vec3::from(f.translation).normalize();
        assert!(Vec3::from(f.matrix3.y_axis).normalize().dot(out) > 0.999);
    }
}

#[test]
fn mistakes_name_their_line() {
    for (text, says) in [
        ("part a\n  room\n  end\n", ["line 2", "needs a name"]),
        ("part a\n  room b\n    ball size=1\n  end\n", ["line 2", "apart"]),
        ("part a\n  room b apart=0.1\n  end\n", ["line 2", "no shape in it"]),
        ("part a\n  room b apart=9\n    ball size=1\n  end\n", ["line 2", "nothing fits"]),
        ("part a\n  room b apart=0.001\n    ball size=1\n  end\n", ["line 2", "more than"]),
        (
            "part a\n  room b apart=0.1\n    paint ball size=1\n  end\n",
            ["line 2", "`cut` and `keep`"],
        ),
        ("part a\n  ball size=1 over=b\n", ["line 2", "no room of that name"]),
        (
            "part a\n  room b apart=0.5\n    ball size=1\n  end\n  ball size=0.1 over=b copies=99\n",
            ["line 5", "holds"],
        ),
    ] {
        let e = parse(text).err().unwrap_or_else(|| panic!("taken: {text}")).to_string();
        assert!(says.iter().all(|s| e.contains(s)), "{text}: {e}");
    }
}
