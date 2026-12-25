//! What real things measure, and a model held against it.

use voxel_clay::report::{Weight, report};
use voxel_clay::typical::{kind, kinds, measure, near};
use voxel_clay::{Fine, mesh, parse};

const CHAIR: &str = "model seat
meant kind=wooden_chair
box size=0.45,0.04,0.45 at=0,0.45,0 color=#8a5a30
box size=0.04,0.45,0.04 at=0.2,0.225,0.2 color=#8a5a30
box size=0.04,0.45,0.04 at=-0.2,0.225,0.2 color=#8a5a30
box size=0.04,0.45,0.04 at=0.2,0.225,-0.2 color=#8a5a30
box size=0.04,0.45,0.04 at=-0.2,0.225,-0.2 color=#8a5a30
box size=0.04,0.5,0.45 at=-0.2,0.7,0 color=#8a5a30
";

fn look(text: &str) -> voxel_clay::report::Report {
    let m = parse(text).unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    report(&mesh(&m, Fine::default()), &names, Some(&m))
}

#[test]
fn every_kind_reads_and_is_in_order() {
    let all = kinds();
    let rows = include_str!("../src/typical.tsv").lines().filter(|l| !l.starts_with('#')).count();
    assert_eq!(all.len(), rows, "a row that does not read");
    assert!(all.len() > 300);
    for k in all {
        assert!(k.models >= 150, "{}", k.name);
        for r in [k.tall, k.deep, k.full, k.colours, k.parts].iter().chain(&k.layers) {
            assert!(r[0] <= r[1] && r[1] <= r[2], "{}: {r:?}", k.name);
        }
    }
}

#[test]
fn a_kind_is_found_by_plain_words() {
    assert_eq!(kind("office_chair").unwrap().name, "office chair");
    assert_eq!(kind("an old oak Chair").unwrap().name, "chair");
    assert_eq!(kind("chairs").unwrap().name, "chair");
    assert!(kind("gizmo").is_none());
    assert!(near("chair leg").contains(&"office chair"));
}

#[test]
fn real_numbers_make_sense() {
    let k = |w| kind(w).unwrap();
    assert!(k("lighthouse").tall[1] > k("car").tall[1]);
    assert!(k("table lamp").tall[1] > 1.0 && k("sports car").tall[1] < 0.5);
}

#[test]
fn a_box_measures_as_a_box() {
    let m = parse("model b\nbox size=0.5,1,0.25 color=#808080\n").unwrap();
    let r = measure(&mesh(&m, Fine::default())).unwrap();
    assert!((r.tall - 2.0).abs() < 0.03 && (r.deep - 0.5).abs() < 0.03, "{r:?}");
    assert!(r.full > 0.97, "{r:?}");
    assert!((r.layers.iter().sum::<f32>() - 1.0).abs() < 1e-3);
}

#[test]
fn a_true_chair_passes_and_a_flat_one_is_told() {
    let good = look(CHAIR);
    assert!(good.problems.iter().all(|p| p.kind != "proportions"), "{:?}", good.problems);
    assert!(good.facts.iter().any(|f| f.contains("real models of: wooden chair")));
    let low = look(
        &CHAIR
            .replace(",0.5,0.45 at=-0.2,0.7,0", ",0.02,0.45 at=-0.2,0.48,0")
            .replace("0.45,0.04,0.45", "1.6,0.04,1.6"),
    );
    let p = low.problems.iter().find(|p| p.kind == "proportions").expect("nothing said");
    assert!(p.weight == Weight::Check && p.text.contains("low and wide"), "{}", p.text);
}

#[test]
fn an_unknown_kind_is_refused_with_a_hint() {
    let e = parse("model x\nmeant kind=blorp_chairs_x\nball 1\n").unwrap_err().to_string();
    assert!(e.contains("was measured"), "{e}");
}
