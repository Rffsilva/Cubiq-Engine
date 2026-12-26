//! The starter library, MagicaVoxel scenes, OGG sounds, free pack import
//! with licence checks, and credits.

use serde_json::json;
use voxel_api::ops::EditOp;
use voxel_api::packs::{CreditAdd, Licence, PackImport};
use voxel_api::session::library::{LibraryAdd, LibrarySearch};
use voxel_api::{ErrorCode, Session, SessionConfig};

fn session(root: &std::path::Path) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("main", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    s
}

fn add(s: &mut Session, names: &[&str]) -> voxel_api::session::library::LibraryAdded {
    s.library_add(&LibraryAdd {
        names: names.iter().map(|n| n.to_string()).collect(),
        overwrite: false,
    })
    .unwrap()
}

#[test]
fn library_lists_and_finds() {
    let d = tempfile::tempdir().unwrap();
    let s = session(d.path());
    let all = s.library_list(&LibrarySearch::default()).unwrap();
    assert!(all.items.len() >= 100, "{}", all.items.len());
    assert!(all.totals["character"] >= 10 && all.totals["sound"] >= 20 && all.totals["effect"] >= 10);
    let trees = s
        .library_list(&LibrarySearch {
            kind: Some("prop".into()),
            tag: Some("tree".into()),
            search: None,
        })
        .unwrap();
    assert!(trees.items.iter().all(|i| i.kind == "prop" && i.size_m.is_some()));
    assert!(trees.items.iter().any(|i| i.name == "tree_oak"));
    let e = s
        .library_list(&LibrarySearch {
            kind: Some("spaceship".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("kind"));
}

#[test]
fn library_items_become_the_games_own_files() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let r = add(&mut s, &["barrel", "coin", "wolf", "bell", "fire"]);
    assert_eq!(r.added.len(), 5, "{:?}", r.skipped);
    assert!(r.materials_created.contains(&"lib_iron".to_string()));
    assert!(r.materials_created.contains(&"lib_flame".to_string()), "the fire effect's colours");

    // A prop is a prefab; a 3 cm item keeps its fine voxels.
    let barrel = s.prefab_info("barrel").unwrap();
    assert_eq!(barrel.detail, 1);
    assert!(barrel.materials.iter().any(|m| m.name == "lib_iron"));
    assert_eq!(s.prefab_info("coin").unwrap().detail, 2);
    // A character is a rig with its part prefabs, and it checks out.
    let rig = s.rig_get("wolf").unwrap();
    assert!(s.rig_problems(&rig).is_empty());
    assert!(rig.clips.contains_key("walk") && rig.clips.contains_key("attack"));
    assert!(s.prefab_info("wolf_head").is_ok());
    // Sounds and effects too.
    assert!(s.sound_exists("bell"));
    assert!(s.sound_samples("bell").unwrap().len() > 48_000);
    assert!(s.effect_get("fire").unwrap().materials.contains(&"lib_flame".to_string()));
    let listed = s.library_list(&LibrarySearch {
        search: Some("barrel".into()),
        ..Default::default()
    });
    assert!(listed.unwrap().items.iter().any(|i| i.name == "barrel" && i.in_game));

    // Stamp the barrel into the world.
    let op: Vec<EditOp> = serde_json::from_value(json!([{"op": "stamp", "prefab": "barrel", "at": [0, 0, 0]}])).unwrap();
    s.edit("t", &op, Some("barrel")).unwrap();

    // Again: skipped, unless overwrite; a recoloured material is kept.
    let again = add(&mut s, &["barrel"]);
    assert!(again.added.is_empty() && again.skipped.len() == 1);
    s.material_define("lib_iron", "#ff0000", 0.5, 0.0, "red iron").unwrap();
    let over = s
        .library_add(&LibraryAdd {
            names: vec!["barrel".into()],
            overwrite: true,
        })
        .unwrap();
    assert_eq!(over.added.len(), 1);
    assert!(over.materials_created.is_empty());
    let iron = s.materials().list().into_iter().find(|m| m.name == "lib_iron").unwrap();
    assert_eq!(iron.color, "#ff0000");

    // Unknown names say what is close.
    let e = s
        .library_add(&LibraryAdd {
            names: vec!["barel".into()],
            overwrite: false,
        })
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
}

#[test]
fn library_pictures_need_no_changes() {
    let d = tempfile::tempdir().unwrap();
    let s = session(d.path());
    let before = s.materials().list().len();
    let p = s.library_picture("knight").unwrap();
    assert!(p.model.size().y > 80, "a 1.75 m person in 1.6 cm voxels");
    assert!((p.voxel_size - 0.015625).abs() < 1e-9);
    let p = s.library_picture("cottage").unwrap();
    assert!(p.model.size().x > 70);
    assert_eq!(s.materials().list().len(), before, "nothing was added to the game");
    assert!(s.library_picture("bell").is_err());
}

// ------------------------------------------------------------ .vox

fn chunk(id: &[u8; 4], body: Vec<u8>) -> Vec<u8> {
    let mut c = id.to_vec();
    c.extend((body.len() as u32).to_le_bytes());
    c.extend(0u32.to_le_bytes());
    c.extend(body);
    c
}

fn st(v: &str) -> Vec<u8> {
    let mut o = (v.len() as i32).to_le_bytes().to_vec();
    o.extend(v.as_bytes());
    o
}

fn dict(pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut o = (pairs.len() as i32).to_le_bytes().to_vec();
    for (k, v) in pairs {
        o.extend(st(k));
        o.extend(st(v));
    }
    o
}

/// Two 3x3x3 cubes, the second moved 20 voxels along x and named "lamp"
/// with a glowing colour; no palette (MagicaVoxel's default).
fn scene_vox() -> Vec<u8> {
    let mut c = Vec::new();
    for colour in [1u8, 216] {
        let mut size = Vec::new();
        for d in [3u32, 3, 3] {
            size.extend(d.to_le_bytes());
        }
        c.extend(chunk(b"SIZE", size));
        let mut xyzi = 27u32.to_le_bytes().to_vec();
        for z in 0..3u8 {
            for y in 0..3u8 {
                for x in 0..3u8 {
                    xyzi.extend([x, y, z, colour]);
                }
            }
        }
        c.extend(chunk(b"XYZI", xyzi));
    }
    let i = |v: i32| v.to_le_bytes().to_vec();
    let trn = |id: i32, child: i32, attrs: &[(&str, &str)], t: &str| {
        let mut b = i(id);
        b.extend(dict(attrs));
        b.extend(i(child));
        b.extend(i(-1));
        b.extend(i(0));
        b.extend(i(1));
        b.extend(dict(&[("_t", t)]));
        chunk(b"nTRN", b)
    };
    let shp = |id: i32, model: i32| {
        let mut b = i(id);
        b.extend(dict(&[]));
        b.extend(i(1));
        b.extend(i(model));
        b.extend(dict(&[]));
        chunk(b"nSHP", b)
    };
    c.extend(trn(0, 1, &[], "0 0 0"));
    let mut g = i(1);
    g.extend(dict(&[]));
    g.extend(i(2));
    g.extend(i(2));
    g.extend(i(4));
    c.extend(chunk(b"nGRP", g));
    c.extend(trn(2, 3, &[("_name", "Post")], "0 0 1"));
    c.extend(shp(3, 0));
    c.extend(trn(4, 5, &[("_name", "Lamp")], "20 0 1"));
    c.extend(shp(5, 1));
    let mut m = i(216);
    m.extend(dict(&[("_type", "_emit"), ("_emit", "1")]));
    c.extend(chunk(b"MATL", m));
    let mut f = b"VOX ".to_vec();
    f.extend(200u32.to_le_bytes());
    f.extend(b"MAIN");
    f.extend(0u32.to_le_bytes());
    f.extend((c.len() as u32).to_le_bytes());
    f.extend(c);
    f
}

#[test]
fn vox_scenes_import_whole_or_by_object() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let dir = d.path().join("g/assets/import");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("street.vox"), scene_vox()).unwrap();
    let r = s.prefab_import_vox("street", "assets/import/street.vox", "", false, true).unwrap();
    // Both cubes, 20 voxels apart along x.
    assert_eq!(r.prefab.size, [23, 3, 3]);
    assert!(r.notes.iter().any(|n| n.contains("default palette")), "{:?}", r.notes);
    // The lamp's colour glows.
    let glow = s
        .materials()
        .list()
        .into_iter()
        .filter(|m| m.name.starts_with("street_"))
        .any(|m| m.emission > 0.5);
    assert!(glow);
    let r = s
        .prefab_import_vox_with("st", "assets/import/street.vox", "", false, true, true)
        .unwrap();
    assert_eq!(r.prefab.name, "st_post");
    assert_eq!(r.more.len(), 1);
    assert_eq!(r.more[0].name, "st_lamp");
    assert_eq!(r.more[0].size, [3, 3, 3]);
}

// ------------------------------------------------------------ packs

#[test]
fn ogg_sounds_import() {
    let d = tempfile::tempdir().unwrap();
    let s = session(d.path());
    let dir = d.path().join("g/assets/import");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone.ogg"), dir.join("tone.ogg")).unwrap();
    let info = s.sound_import("tone", "assets/import/tone.ogg", false).unwrap();
    let secs = info.seconds.unwrap();
    assert!((secs - 0.3).abs() < 0.05, "{secs}");
    // Dev team issue #144: an Ogg sound stays Ogg, and is listed, played
    // and deleted like a WAV.
    let sounds = s.project_root().unwrap().join("assets/sounds");
    assert!(sounds.join("tone.ogg").is_file() && !sounds.join("tone.wav").exists());
    let listed = s.sound_list().unwrap().into_iter().find(|i| i.name == "tone").unwrap();
    assert!((listed.seconds.unwrap() - 0.3).abs() < 0.05, "{listed:?}");
    assert!(s.sound_exists("tone"));
    let n = s.sound_samples("tone").unwrap().len();
    assert!((n as f32 / 48000.0 - 0.3).abs() < 0.05, "{n}");
    assert_eq!(s.sound_takes("tone", "stone").len(), 1);
    s.sound_delete("tone").unwrap();
    assert!(!s.sound_exists("tone"));
}

fn pack_req(path: &str) -> PackImport {
    serde_json::from_value(json!({ "path": path })).unwrap()
}

fn make_pack(root: &std::path::Path, name: &str, licence: &str) -> String {
    let dir = root.join("g/assets/import").join(name);
    std::fs::create_dir_all(dir.join("Models/VOX")).unwrap();
    std::fs::create_dir_all(dir.join("Audio")).unwrap();
    std::fs::write(dir.join("Models/VOX/Street Lamp.vox"), scene_vox()).unwrap();
    std::fs::write(dir.join("Models/street lamp.fbx"), b"not read").unwrap();
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone.ogg"),
        dir.join("Audio/Bell Ring.ogg"),
    )
    .unwrap();
    if !licence.is_empty() {
        std::fs::write(dir.join("License.txt"), licence).unwrap();
    }
    format!("assets/import/{name}")
}

#[test]
fn cc0_packs_import_and_are_credited() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let path = make_pack(
        d.path(),
        "Town Kit",
        "Town Kit\nLicense: (Creative Commons Zero, CC0)\nhttp://creativecommons.org/publicdomain/zero/1.0/\nCreated/distributed by Example Studio (www.example.org)",
    );
    let mut req = pack_req(&path);
    req.dry_run = true;
    let dry = s.pack_import(&req).unwrap();
    assert_eq!(dry.licence, Licence::Cc0);
    assert_eq!(dry.author, "Example Studio");
    assert_eq!(dry.imported.len(), 2);
    assert!(s.prefab_list().unwrap().is_empty(), "a dry run changes nothing");
    assert!(dry.not_supported.iter().any(|n| n.contains("fbx")));

    req.dry_run = false;
    let r = s.pack_import(&req).unwrap();
    assert_eq!(r.imported.len(), 2, "{:?}", r.failed);
    let names: Vec<&str> = r.imported.iter().map(|f| f.name.as_str()).collect();
    assert!(
        names.contains(&"town_kit_street_lamp") && names.contains(&"town_kit_bell_ring"),
        "{names:?}"
    );
    assert!(s.prefab_info("town_kit_street_lamp").is_ok());
    assert!(s.sound_exists("town_kit_bell_ring"));
    let credits = s.credits_list().unwrap();
    assert_eq!(credits.credits.len(), 1);
    assert!(credits.text.contains("Town Kit") && credits.text.contains("Example Studio"));
    assert!(d.path().join("g/CREDITS.md").is_file());
    // Again: already there, skipped.
    assert_eq!(s.pack_import(&req).unwrap().skipped.len(), 2);
}

#[test]
fn other_licences_need_a_person() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    // Non-commercial: stopped until confirmed.
    let path = make_pack(
        d.path(),
        "nc",
        "Attribution-NonCommercial 4.0 International (CC BY-NC 4.0)\nAuthor: Someone",
    );
    let e = s.pack_import(&pack_req(&path)).unwrap_err();
    assert_eq!(e.code, ErrorCode::FailedPrecondition);
    assert_eq!(e.field.as_deref(), Some("confirmed_by_person"));
    let mut req = pack_req(&path);
    req.confirmed_by_person = true;
    assert_eq!(s.pack_import(&req).unwrap().imported.len(), 2);

    // No licence file: the licence must be given.
    let path = make_pack(d.path(), "bare", "");
    let e = s.pack_import(&pack_req(&path)).unwrap_err();
    assert_eq!(e.field.as_deref(), Some("licence"));
    // CC-BY without an author: one must be given.
    let mut req = pack_req(&path);
    req.licence = Some("CC-BY 4.0".into());
    assert_eq!(s.pack_import(&req).unwrap_err().field.as_deref(), Some("author"));
    req.author = Some("Jane Artist".into());
    let r = s.pack_import(&req).unwrap();
    assert_eq!(r.licence, Licence::CcBy);
    assert!(s.credits_list().unwrap().text.contains("Jane Artist"));

    // Credits by hand.
    let c = s
        .credits_add(&CreditAdd {
            pack: "Door creak".into(),
            licence: "CC0".into(),
            author: String::new(),
            source: "https://example.org/door".into(),
            items: vec!["sound door".into()],
            confirmed_by_person: false,
        })
        .unwrap();
    assert_eq!(c.credits.len(), 3);
}
