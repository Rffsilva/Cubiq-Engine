//! Lighting saved per world (and travelling with a snapshot), and the
//! material editor's metal and speckle settings reaching the GPU table.

use serde_json::json;
use voxel_api::lighting::Lighting;
use voxel_api::materials::MaterialSpec;
use voxel_api::{Event, Session, SessionConfig};

#[test]
fn lighting_and_materials() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let (tx, events) = crossbeam_channel::unbounded();
    s.subscribe(tx);

    // No file: the classic light.
    assert_eq!(s.lighting().unwrap(), Lighting::default());
    assert_eq!(s.world_ref().unwrap().light, voxel_api::lighting::LightParams::classic());

    let dusk = Lighting {
        time: Some(18.0),
        fog_m: 600.0,
        ..Default::default()
    };
    let p = s.lighting_set(&dusk).unwrap();
    assert!(p.sun_elevation.abs() < 2.0, "{}", p.sun_elevation);
    assert_eq!(s.lighting().unwrap(), dusk);
    assert_eq!(s.world_ref().unwrap().light, p);
    assert!(events.try_iter().any(|e| matches!(e, Event::LightingChanged { .. })));
    let (_, files) = s.snapshot_files().unwrap();
    assert!(
        files.iter().any(|(f, _)| f.ends_with("lighting.toml")),
        "lighting travels with the world"
    );

    // The stylised look: off by default, keeps fields already set, and
    // reaches the renderer's params.
    let st = Lighting {
        bloom: 0.8,
        ..Default::default()
    }
    .stylised();
    assert_eq!(st.bloom, 0.8);
    assert!(st.fog_height > 0.0 && st.vignette > 0.0 && st.saturation != 1.0);
    let sp = st.params().unwrap();
    assert_eq!((sp.bloom, sp.fog_height as f64), (0.8, st.fog_height));
    assert_eq!(sp.water_waves, 1.0);
    let c = voxel_api::lighting::LightParams::classic();
    assert_eq!((c.bloom, c.fog_height, c.saturation, c.vignette), (0.0, 0.0, 1.0, 0.0));
    let e = s
        .lighting_set(&Lighting {
            vignette: 2.0,
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("vignette"));

    // Bad settings are refused and nothing changes.
    let e = s
        .lighting_set(&Lighting {
            fog_m: 0.0,
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("fog_m"));
    assert_eq!(s.lighting().unwrap(), dusk);

    // Materials: metal and speckle, kept when only the colour changes.
    let gold = s
        .material_define_full(&MaterialSpec {
            surface: None,
            name: "gold".into(),
            color: "#e0b040".into(),
            roughness: 0.15,
            emission: 0.0,
            metal: true,
            liquid: false,
            transparency: 0.0,
            strands: None,
            variation: 0.0,
            description: String::new(),
        })
        .unwrap();
    assert!(gold.metal && gold.variation == 0.0);
    let again = s.material_define("gold", "#f0c050", 0.2, 0.0, "").unwrap();
    assert!(again.metal && again.variation == 0.0 && again.id == gold.id);
    let g = s.palette()[gold.id as usize];
    assert_eq!(g.packed, voxel_core::materials::pack(51, 0, true, 0));
    // Built-ins with a texture have little speckle on top.
    let rock = s.palette()[voxel_core::materials::id::ROCK as usize];
    assert_eq!(rock.packed >> 24, voxel_core::materials::TEXTURED_VARIATION as u32);
}
