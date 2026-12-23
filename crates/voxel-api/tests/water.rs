//! Water: liquid materials are not solid for anything that walks, flies or
//! asks for the ground; `fill_water` floods a hollow inside a box and
//! refuses to leak; rivers hold water.

use glam::{DVec3, IVec3};
use serde_json::json;
use voxel_api::materials::MaterialSpec;
use voxel_api::spline::{SplineKind, SplineRun};
use voxel_api::water::FillWater;
use voxel_api::{Cancel, EditOp, ErrorCode, Session, SessionConfig};
use voxel_sim::controller::{self, CharacterParams, CharacterState, Input};
use voxel_sim::{NavParams, VoxelWorld, nav};

const VOXEL: f64 = 0.0625;

fn op(v: serde_json::Value) -> EditOp {
    serde_json::from_value(v).unwrap()
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

/// Flat ground with its top at y = 0 and a 6 x 6 m pit, 2 m deep, from
/// (10, 10) to (16, 16).
fn pit(d: &tempfile::TempDir) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.edit(
        "me",
        &[op(
            json!({"op": "carve", "shape": {"kind": "box", "min": [10, -2, 10], "max": [16, 0, 16]}}),
        )],
        None,
    )
    .unwrap();
    s
}

fn pond(at: [f64; 3], level: f64) -> FillWater {
    FillWater {
        at,
        level: Some(level),
        ..Default::default()
    }
}

#[test]
fn a_fill_floods_the_hollow_up_to_the_level_and_undoes() {
    let d = tempfile::tempdir().unwrap();
    let mut s = pit(&d);
    // A rock pillar in the pit stays rock.
    s.edit(
        "me",
        &[op(
            json!({"op": "fill", "shape": {"kind": "box", "min": [12, -2, 12], "max": [13, 0, 13]}, "material": "rock"}),
        )],
        None,
    )
    .unwrap();
    let fill = pond([14.5, 3.0, 14.5], -0.25);

    // The dry run counts without changing anything.
    let plan = s.water_plan("op", &fill, &Cancel::default()).unwrap();
    assert!(plan.fits && plan.leak.is_none());
    // 6 x 6 m less the 1 x 1 m pillar, 1.75 m deep, in 1/16 m voxels.
    assert_eq!(plan.voxels, (96 * 96 - 16 * 16) * 28);
    assert!((plan.volume_m3 - 35.0 * 1.75).abs() < 1e-9);
    assert!((plan.surface_m2 - 35.0).abs() < 1e-9);
    assert_eq!((plan.level, plan.deepest_m, plan.material.as_str()), (-0.25, 1.75, "water"));
    assert_eq!((plan.min, plan.max), ([10.0, -2.0, 10.0], [16.0, -0.25, 16.0]));
    assert_eq!(mat(&s, [14.5, -1.0, 14.5]), "air");

    let r = s.edit("me", &[EditOp::FillWater(fill.clone())], Some("pond")).unwrap();
    assert_eq!(r.ops_applied, 1);
    for p in [[14.5, -1.0, 14.5], [10.1, -1.9, 10.1], [15.9, -0.3, 15.9]] {
        assert_eq!(mat(&s, p), "water", "{p:?}");
    }
    assert_eq!(mat(&s, [14.5, -0.2, 14.5]), "air", "above the level");
    assert_eq!(mat(&s, [12.5, -1.0, 12.5]), "rock", "the pillar");
    assert_eq!(mat(&s, [9.9, -1.0, 12.0]), "dirt", "the bank");

    // Filling again changes nothing and says so; a higher level tops up
    // only what is missing.
    let e = s.edit("me", &[EditOp::FillWater(fill.clone())], None).unwrap_err();
    assert_eq!(e.code, ErrorCode::FailedPrecondition);
    assert!(e.message.contains("already full"), "{e:?}");
    let more = s.water_plan("op", &pond([14.5, 0.0, 14.5], -0.125), &Cancel::default()).unwrap();
    assert_eq!(more.voxels, (96 * 96 - 16 * 16) * 2);
    assert_eq!(more.already_liquid, plan.voxels);

    // One undo step takes the whole pond away.
    s.undo("me").unwrap();
    assert_eq!(mat(&s, [14.5, -1.0, 14.5]), "air");
}

#[test]
fn a_fill_that_would_leak_is_refused_and_says_where() {
    let d = tempfile::tempdir().unwrap();
    let mut s = pit(&d);
    let c = Cancel::default();

    // Above the banks the water would spread over the flat ground.
    let over = pond([13.0, -1.0, 13.0], 0.5);
    let plan = s.water_plan("op", &over, &c).unwrap();
    assert!(!plan.fits);
    let leak = plan.leak.unwrap();
    assert!(["+x", "-x", "+z", "-z"].contains(&leak.side.as_str()), "{leak:?}");
    assert!(leak.fix.contains("lower `level`"), "{leak:?}");
    let e = s.edit("me", &[EditOp::FillWater(over)], None).unwrap_err();
    assert_eq!(e.code, ErrorCode::FailedPrecondition);
    assert_eq!(e.field.as_deref(), Some("ops[0].level"));
    assert!(
        e.message.contains("leak") && e.hint.unwrap().contains("water_preview"),
        "{}",
        e.message
    );
    assert_eq!(mat(&s, [13.0, -1.0, 13.0]), "air", "nothing was placed");

    // A box smaller than the hollow leaks out of its side.
    let small = FillWater {
        size: Some([4.0, 4.0]),
        ..pond([13.0, -1.0, 13.0], -0.25)
    };
    let plan = s.water_plan("op", &small, &c).unwrap();
    assert!(!plan.fits && plan.leak.unwrap().fix.contains("larger `size`"));

    // A box shallower than the hollow leaks out of its bottom.
    let shallow = FillWater {
        depth: Some(1.0),
        ..pond([13.0, -0.5, 13.0], -0.25)
    };
    let plan = s.water_plan("op", &shallow, &c).unwrap();
    assert_eq!(plan.leak.unwrap().side, "bottom");

    // A hole in the bank lets it out too; closing it makes the fill fit.
    s.edit(
        "me",
        &[op(
            json!({"op": "carve", "shape": {"kind": "box", "min": [16, -1, 12.5], "max": [40, 0, 13.5]}}),
        )],
        None,
    )
    .unwrap();
    let fill = pond([13.0, -1.0, 13.0], -0.25);
    let leak = s.water_plan("op", &fill, &c).unwrap().leak.unwrap();
    assert_eq!(leak.side, "+x");
    assert!((12.5..13.5).contains(&leak.point[2]) && leak.point[0] >= 29.0, "{leak:?}");
    // In one batch: the dam first, then the water (ops see earlier ops).
    s.edit(
        "me",
        &[
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [16, -1, 12.5], "max": [17, 0, 13.5]}, "material": "rock"})),
            EditOp::FillWater(fill),
        ],
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [15.5, -0.5, 13.0]), "water");
    assert_eq!(mat(&s, [18.0, -0.5, 13.0]), "air", "the channel behind the dam is dry");
}

#[test]
fn bad_fills_name_the_field() {
    let d = tempfile::tempdir().unwrap();
    let s = pit(&d);
    let c = Cancel::default();
    let field = |f: FillWater| s.water_plan("ops[2]", &f, &c).unwrap_err().field.unwrap();
    let ok = pond([13.0, -1.0, 13.0], -0.25);
    assert_eq!(
        field(FillWater {
            size: Some([100.0, 8.0]),
            ..ok.clone()
        }),
        "ops[2].size[0]"
    );
    assert_eq!(
        field(FillWater {
            depth: Some(64.0),
            ..ok.clone()
        }),
        "ops[2].depth"
    );
    // Solid ground at the point, and a point over ground above the level.
    assert_eq!(field(pond([5.0, -1.0, 5.0], -0.25)), "ops[2].at");
    let e = s.water_plan("op", &pond([5.0, 2.0, 5.0], -0.25), &c).unwrap_err();
    assert!(e.message.contains("no hollow"), "{}", e.message);
    // Only liquids can be poured.
    let e = s
        .water_plan(
            "op",
            &FillWater {
                material: Some("rock".into()),
                ..ok.clone()
            },
            &c,
        )
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("op.material"));
    assert!(e.hint.unwrap().contains("liquid = true"));
    // JSON: unknown fields are refused, the short form works.
    assert!(serde_json::from_value::<EditOp>(json!({"op": "fill_water", "at": [1, 2, 3], "colour": 1})).is_err());
    assert!(matches!(op(json!({"op": "fill_water", "at": [1, 2, 3]})), EditOp::FillWater(_)));
}

#[test]
fn water_is_not_solid_for_collision_paths_rays_or_ground_queries() {
    let d = tempfile::tempdir().unwrap();
    let mut s = pit(&d);
    s.edit("me", &[EditOp::FillWater(pond([13.0, -1.0, 13.0], -0.25))], None).unwrap();
    let c = Cancel::default();

    // Queries: the ground under the pond is its bed, with the surface
    // given beside it; voxels say what they are.
    let g = &s.ground_height(&[[13.0, 13.0], [5.0, 5.0]], &c).unwrap();
    assert_eq!((g[0].height, g[0].water), (Some(-2.0), Some(-0.25)));
    assert_eq!((g[1].height, g[1].water), (Some(0.0), None));
    let v = &s.voxel_get(&[[13.0, -1.0, 13.0], [13.0, -2.5, 13.0]]).unwrap();
    assert!(v[0].liquid && !v[0].solid && v[1].solid && !v[1].liquid);
    assert!(s.materials().list().iter().any(|m| m.name == "water" && m.liquid && !m.project));

    // Simulation: boxes, rays and paths pass through.
    let mut w = s.sim_world().unwrap();
    let vox = |p: [f64; 3]| (DVec3::from_array(p) / VOXEL).floor().as_ivec3();
    assert!(w.liquid(vox([13.0, -1.0, 13.0])) && !w.solid(vox([13.0, -1.0, 13.0])));
    assert!(w.solid(vox([13.0, -2.1, 13.0])) && !w.liquid(vox([13.0, -2.1, 13.0])));
    assert!(!w.liquid(vox([13.0, 1.0, 13.0])) && !w.liquid(IVec3::new(0, 100, 0)));
    let (dist, _) = voxel_sim::hit::ray_voxels(&mut w, DVec3::new(13.0, 1.0, 13.0), DVec3::NEG_Y, 10.0).unwrap();
    assert!((dist - 3.0).abs() < 1e-6, "a shot reaches the bed: {dist}");
    assert!(nav::line_of_sight(
        &mut w,
        DVec3::new(11.0, -1.0, 13.0),
        DVec3::new(15.0, -1.0, 13.0)
    ));
    let np = NavParams::default();
    assert_eq!(
        nav::floor_near(&mut w, &np, DVec3::new(13.0, -0.25, 13.0), 0.4, 0.4),
        None,
        "no floor on the water"
    );
    assert!(
        !nav::fits(&mut w, &np, DVec3::new(13.0, -2.0, 13.0)),
        "the deep bed is no floor for walkers"
    );

    // A character dropped in sinks into the water, comes up and floats.
    let p = CharacterParams::default();
    let mut ch = CharacterState::at(DVec3::new(13.0, 1.0, 13.0));
    let mut lowest: f64 = 0.0;
    for _ in 0..240 {
        ch = controller::step(&mut w, &p, &ch, &Input::default());
        lowest = lowest.min(ch.pos[1]);
    }
    assert!(lowest < -1.0, "it went in: {lowest}");
    assert!(!ch.on_ground && ch.pos[1] > -1.9 && ch.pos[1] < -1.2, "{ch:?}");
    let wet = controller::submerged(&mut w, &p, ch.pos());
    assert!((0.6..0.8).contains(&wet), "{wet}");

    // Digging next to the pond does not treat the water as a loose piece
    // or as support.
    let q = voxel_api::session::destruction::PieceSearch {
        min: [9.0, -2.0, 9.0],
        max: [17.0, 0.0, 17.0],
        margin_m: None,
        max_piece_voxels: None,
    };
    assert!(s.detach_pieces(&q).unwrap().is_empty());
}

#[test]
fn project_materials_can_be_liquid() {
    let d = tempfile::tempdir().unwrap();
    let mut s = pit(&d);
    let lava = s
        .material_define_full(&MaterialSpec {
            surface: None,
            name: "lava".into(),
            color: "#ff5a1f".into(),
            roughness: 0.4,
            emission: 0.8,
            metal: false,
            variation: 0.2,
            liquid: true,
            transparency: 0.0,
            strands: None,
            description: String::new(),
        })
        .unwrap()
        .id;
    assert!(s.materials().is_liquid(lava) && s.liquids().is(lava) && !s.liquids().is(3));
    // The flag is saved in materials.toml and survives a colour change.
    let text = std::fs::read_to_string(d.path().join("g/materials.toml")).unwrap();
    assert!(text.contains("liquid = true"), "{text}");
    s.material_define("lava", "#ff6a2f", 0.4, 0.8, "").unwrap();
    assert!(s.materials().list().iter().any(|m| m.name == "lava" && m.liquid));
    // The built-in water cannot be redefined; the hint says what to do.
    let e = s.material_define("water", "#0000ff", 0.1, 0.0, "").unwrap_err();
    assert!(e.hint.unwrap().contains("liquid = true"));

    s.edit(
        "me",
        &[EditOp::FillWater(FillWater {
            material: Some("lava".into()),
            ..pond([13.0, -1.0, 13.0], -0.5)
        })],
        None,
    )
    .unwrap();
    assert_eq!(mat(&s, [13.0, -1.0, 13.0]), "lava");
    let mut w = s.sim_world().unwrap();
    let v = (DVec3::new(13.0, -1.0, 13.0) / VOXEL).floor().as_ivec3();
    assert!(w.liquid(v) && !w.solid(v));
    assert_eq!(s.ground_height(&[[13.0, 13.0]], &Cancel::default()).unwrap()[0].height, Some(-2.0));
}

#[test]
fn a_river_holds_water_without_any_setup() {
    let d = tempfile::tempdir().unwrap();
    let mut s = pit(&d);
    let river = SplineRun {
        points: vec![[0.0, 0.0, 40.0], [10.0, 0.0, 42.0], [20.0, 0.0, 40.0]],
        kind: SplineKind::River,
        ..Default::default()
    };
    assert!(s.spline_plan("spline", &river).unwrap().notes.is_empty());
    s.edit("me", &[EditOp::Spline(river)], None).unwrap();
    let v = &s.voxel_get(&[[10.0, -1.0, 42.0], [10.0, -0.3, 42.0], [10.0, -0.1, 42.0]]).unwrap();
    assert_eq!((v[0].material_name.as_str(), v[0].liquid), ("water", true));
    assert_eq!(v[0].material, voxel_core::materials::id::WATER);
    assert_eq!(v[1].material_name, "water");
    assert_eq!(v[2].material_name, "air");
    // The ground there is the river bed, 1.5 m down, under water.
    let g = &s.ground_height(&[[10.0, 42.0]], &Cancel::default()).unwrap()[0];
    assert!(
        (g.height.unwrap() + 1.5).abs() < 0.1 && (g.water.unwrap() + 0.25).abs() < 0.07,
        "{g:?}"
    );
    // Scatter keeps out of the water.
    let mut w = s.sim_world().unwrap();
    let vox = (DVec3::new(10.0, -1.0, 42.0) / VOXEL).floor().as_ivec3();
    assert!(w.liquid(vox) && !w.solid(vox));
}

#[test]
fn glass_stops_bodies_but_not_eyes() {
    let d = tempfile::tempdir().unwrap();
    let mut s = pit(&d);
    let spec = |name: &str, transparency: f32| MaterialSpec {
        name: name.into(),
        color: "#7fd08a".into(),
        roughness: 0.05,
        emission: 0.0,
        metal: false,
        variation: 0.0,
        liquid: false,
        transparency,
        strands: None,
        surface: None,
        description: String::new(),
    };
    s.material_define_full(&spec("green_glass", 0.7)).unwrap();
    s.material_define_full(&spec("milk_glass", 0.1)).unwrap();
    // A colour change keeps it; metal and wrong numbers are refused.
    s.material_define("green_glass", "#80d090", 0.05, 0.0, "").unwrap();
    let green = s.materials().list().into_iter().find(|m| m.name == "green_glass").unwrap();
    assert_eq!((green.transparency, green.color.as_str()), (0.7, "#80d090"));
    let e = s.material_define_full(&spec("x", 1.5)).unwrap_err();
    assert_eq!(e.field.as_deref(), Some("transparency"));
    let e = s
        .material_define_full(&MaterialSpec {
            metal: true,
            ..spec("x", 0.5)
        })
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("transparency"));
    let e = s.material_define("glass", "#ffffff", 0.1, 0.0, "").unwrap_err();
    assert!(e.hint.unwrap().contains("transparency"));
    // The renderer's table carries it.
    let packed = s.palette()[green.id as usize].packed;
    assert!((voxel_core::materials::transparency(packed) - 0.7).abs() < 0.01);

    let (a, b) = (DVec3::new(0.5, 1.5, 0.5), DVec3::new(4.5, 1.5, 0.5));
    for (material, seen) in [("rock", false), ("milk_glass", false), ("glass", true), ("green_glass", true)] {
        s.edit(
            "me",
            &[op(
                json!({"op": "fill", "shape": {"kind": "box", "min": [2, 0, -2], "max": [2.25, 3, 3]}, "material": material}),
            )],
            None,
        )
        .unwrap();
        let mut w = s.sim_world().unwrap();
        assert_eq!(nav::line_of_sight(&mut w, a, b), seen, "{material}");
        // Shots and blasts are stopped by all of them.
        assert!(!nav::line_is_open(&mut w, a, b), "{material}");
        assert!(voxel_sim::hit::ray_voxels(&mut w, a, DVec3::X, 4.0).is_some(), "{material}");
    }
}

#[test]
fn a_project_with_its_own_glass_still_opens() {
    let d = tempfile::tempdir().unwrap();
    let s = pit(&d);
    drop(s);
    std::fs::write(
        d.path().join("g/materials.toml"),
        "format = 1\n[[material]]\nid = 256\nname = \"glass\"\ncolor = \"#aabbcc\"\nroughness = 0.1\n",
    )
    .unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_open("g").unwrap();
    assert_eq!(s.materials().resolve("m", &"glass".into()).unwrap(), 256);
    let id = s.material_define("glass", "#bbccdd", 0.1, 0.0, "").unwrap().id;
    assert_eq!(id, 256, "its own glass can still be changed");
}
