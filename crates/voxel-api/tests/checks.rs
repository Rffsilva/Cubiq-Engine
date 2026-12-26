//! World checks and saved tests.

use serde_json::json;
use voxel_api::checks::{self, CheckSpec, TestSpec};
use voxel_api::ops::{EditOp, ShapeSpec};
use voxel_api::{Cancel, ErrorCode, Session, SessionConfig};

fn world() -> (tempfile::TempDir, Session) {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("game", None, "").unwrap();
    s.world_create("main", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    // A 4 m rock hut with a doorway on +x, and a brick roof slab.
    s.edit(
        "t",
        &[
            EditOp::Fill {
                shape: ShapeSpec::Box {
                    min: [0.0, 0.0, 0.0],
                    max: [4.0, 3.0, 4.0],
                },
                material: "rock".into(),
            },
            EditOp::Carve {
                shape: ShapeSpec::Box {
                    min: [0.5, 0.0, 0.5],
                    max: [3.5, 2.5, 3.5],
                },
            },
            EditOp::Carve {
                shape: ShapeSpec::Box {
                    min: [3.4, 0.0, 1.5],
                    max: [4.1, 2.0, 2.5],
                },
            },
            EditOp::Fill {
                shape: ShapeSpec::Box {
                    min: [0.0, 3.0, 0.0],
                    max: [4.0, 3.25, 4.0],
                },
                material: "brick_red".into(),
            },
        ],
        Some("hut"),
    )
    .unwrap();
    (d, s)
}

fn specs(v: serde_json::Value) -> Vec<CheckSpec> {
    serde_json::from_value(v).unwrap()
}

#[test]
fn passing_and_failing_checks() {
    let (_d, s) = world();
    let c = specs(json!([
        {"check": "voxel", "at": [0.2, 1.0, 0.2], "expect": "rock", "label": "wall"},
        {"check": "voxel", "at": [2.0, 1.0, 2.0], "expect": "empty", "label": "inside"},
        {"check": "voxel", "at": [2.0, 3.1, 2.0], "expect": "brick_red"},
        {"check": "region", "min": [0.6, 0.1, 0.6], "max": [3.4, 2.4, 3.4], "solid_fraction": {"max": 0.0}, "label": "room empty"},
        {"check": "region", "min": [0, 0, 0], "max": [4, 3.25, 4], "contains": ["rock", "brick_red"], "excludes": ["snow"]},
        {"check": "ray", "from": [8, 1, 2], "to": [2, 1, 2], "hit": false, "label": "door is open"},
        {"check": "ray", "from": [8, 1, 0.25], "direction": [-1, 0, 0], "distance": {"min": 3.9, "max": 4.1}, "material": "rock"},
        {"check": "ground", "at": [10, 10], "height": {"min": -0.1, "max": 0.1}, "material": "grass"},
        {"check": "ground", "at": [2, 2], "height": {"min": 3.0}},
        {"check": "standable", "at": [2, 2], "label": "on the roof"},
        {"check": "standable", "at": [10, 10]},
        {"check": "standable", "at": [2, 2], "below": 2.2, "ground": {"max": 0.1}, "label": "inside on the floor"},
        // These fail.
        {"check": "standable", "at": [2, 2], "below": 3.1, "label": "should fail 0 (inside the roof)"},
        {"check": "voxel", "at": [2.0, 1.0, 2.0], "expect": "solid", "label": "should fail 1"},
        {"check": "ray", "from": [8, 1, 0.25], "direction": [-1, 0, 0], "hit": false, "label": "should fail 2"},
        {"check": "region", "min": [0, 0, 0], "max": [4, 3.25, 4], "excludes": ["rock"], "label": "should fail 3"},
    ]));
    let r = checks::run(&s, &c, &Cancel::new(None)).unwrap();
    assert_eq!(r.total, 16);
    assert_eq!(r.failed, 4, "{:#?}", r.results);
    assert!(!r.passed);
    // Failures come first, labelled.
    for f in &r.results[..4] {
        assert!(!f.passed);
        assert!(f.label.as_deref().unwrap().starts_with("should fail"), "{f:?}");
    }
    assert!(r.results.iter().any(|f| f.detail.contains("has rock")), "{:#?}", r.results);
}

#[test]
fn blocked_spot_is_not_standable() {
    let (_d, mut s) = world();
    // Low ceiling: a slab 1 m above the ground outside the hut.
    s.edit(
        "t",
        &[EditOp::Fill {
            shape: ShapeSpec::Box {
                min: [9.0, 1.0, 9.0],
                max: [11.0, 1.25, 11.0],
            },
            material: "concrete".into(),
        }],
        None,
    )
    .unwrap();
    let c = specs(json!([{"check": "standable", "at": [10, 10]}]));
    let r = checks::run(&s, &c, &Cancel::new(None)).unwrap();
    // Ground is now the top of the slab, which is clear above: standable.
    assert!(r.passed, "{:?}", r.results);
    assert!(r.results[0].detail.contains("concrete"));
    // Under the slab, from the side: a ray hits the slab underside.
    let c =
        specs(json!([{"check": "ray", "from": [10, 0.5, 10], "direction": [0, 1, 0], "distance": {"max": 0.6}, "material": "concrete"}]));
    assert!(checks::run(&s, &c, &Cancel::new(None)).unwrap().passed);
    // A 0.5 m tall gap is not standable for a 1.8 m person.
    let c = specs(json!([{"check": "standable", "at": [2, 2], "ground": {"max": 1.0}}]));
    let r = checks::run(&s, &c, &Cancel::new(None)).unwrap();
    assert!(!r.passed);
}

#[test]
fn bad_checks_are_argument_errors() {
    let (_d, s) = world();
    for (bad, field) in [
        (
            json!([{"check": "voxel", "at": [0, 0, 0], "expect": "unobtainium"}]),
            "checks[0].expect",
        ),
        (json!([{"check": "ray", "from": [0, 0, 0]}]), "checks[0].to"),
        (json!([{"check": "region", "min": [0, 0, 0], "max": [1, 0, 1]}]), "checks[0].max"),
        (
            json!([{"check": "ground", "at": [0, 0], "height": {"min": 2, "max": 1}}]),
            "checks[0].height",
        ),
    ] {
        let e = checks::run(&s, &specs(bad), &Cancel::new(None)).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidArgument);
        assert_eq!(e.field.as_deref(), Some(field), "{e:?}");
    }
    assert!(serde_json::from_value::<Vec<CheckSpec>>(json!([{"check": "voxel", "at": [0, 0, 0], "expect": "rock", "typo": 1}])).is_err());
}

#[test]
fn saved_tests_round_trip() {
    let (d, s) = world();
    let root = s.project_root().unwrap();
    let spec: TestSpec = serde_json::from_value(json!({
        "description": "hut basics",
        "world": "main",
        "checks": [{"check": "voxel", "at": [0.2, 1.0, 0.2], "expect": "rock"}],
        "goldens": ["hut-front"],
    }))
    .unwrap();
    checks::test_save(&root, "hut", &spec, s.materials()).unwrap();
    let l = checks::test_list(&root, s.materials()).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].name, "hut");
    assert_eq!(l[0].checks, 1);
    let back = checks::test_load(&root, "hut", s.materials()).unwrap();
    assert_eq!(back.goldens, vec!["hut-front".to_string()]);
    assert!(checks::run(&s, &back.checks, &Cancel::new(None)).unwrap().passed);

    // A world's game_check settings share the folder and are no test.
    std::fs::write(root.join("tests/checks/main.json"), r#"{"win": "all", "run": true}"#).unwrap();
    assert_eq!(checks::test_list(&root, s.materials()).unwrap().len(), 1);

    // A broken file is listed as broken, not hidden; loading it is `corrupt`.
    std::fs::write(root.join("tests/checks/broken.json"), "{ nope").unwrap();
    let l = checks::test_list(&root, s.materials()).unwrap();
    assert!(l.iter().any(|t| t.name == "broken" && t.description.starts_with("BROKEN")));
    assert_eq!(
        checks::test_load(&root, "broken", s.materials()).unwrap_err().code,
        ErrorCode::Corrupt
    );

    assert_eq!(
        checks::test_load(&root, "../x", s.materials()).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    checks::test_delete(&root, "hut").unwrap();
    assert_eq!(
        checks::test_load(&root, "hut", s.materials()).unwrap_err().code,
        ErrorCode::NotFound
    );
    drop(d);
}
