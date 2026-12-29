//! Writing a Clay model again, and cleaning a project: colours and model
//! files nothing uses go, whatever anything still uses stays.

use std::path::Path;

use serde_json::json;
use voxel_api::clean::Clean;
use voxel_api::ops::EditOp;
use voxel_api::session::clay::{self, ClaySaved};
use voxel_api::{Session, SessionConfig};

fn session(root: &Path) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s
}

fn write(s: &mut Session, name: &str, text: &str) -> ClaySaved {
    let b = clay::build(text, Default::default(), true).unwrap();
    s.clay_save(name, &b, 40, true).unwrap()
}

fn ball(colour: &str) -> String {
    format!("model ball\nball size=0.8 at=0,0.4,0 color={colour}")
}

fn count(s: &Session) -> usize {
    s.materials().project().len()
}

fn files(root: &Path) -> usize {
    std::fs::read_dir(root.join("g/assets/models")).map_or(0, |d| d.count())
}

/// The colours of the voxels the prefab has.
fn colours(s: &Session, prefab: &str) -> Vec<String> {
    let m = s.prefab_model(prefab).unwrap();
    let mut ids: Vec<u16> = m.voxels().iter().copied().filter(|v| *v != 0).collect();
    ids.sort_unstable();
    ids.dedup();
    let all = s.materials().project();
    ids.iter().map(|i| all.iter().find(|m| m.id == *i).unwrap().color.clone()).collect()
}

/// Which of red, green and blue is strongest in every colour.
fn mostly(s: &Session, prefab: &str, channel: usize) -> bool {
    colours(s, prefab).iter().all(|c| {
        let v: Vec<u8> = (0..3).map(|i| u8::from_str_radix(&c[1 + i * 2..3 + i * 2], 16).unwrap()).collect();
        v[channel] == *v.iter().max().unwrap()
    })
}

fn ops(v: serde_json::Value) -> Vec<EditOp> {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_model_written_again_takes_its_old_colours_and_files_with_it() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let first = write(&mut s, "ball", &ball("#c03030"));
    let (n, f) = (count(&s), files(d.path()));
    assert!(n > 1 && first.new_materials == n);
    for (colour, channel) in [("#30a040", 1), ("#3040c0", 2), ("#c03030", 0)] {
        write(&mut s, "ball", &ball(colour));
        // No more colours than in a project that never had another one.
        let fresh = tempfile::tempdir().unwrap();
        let mut alone = session(fresh.path());
        write(&mut alone, "ball", &ball(colour));
        assert_eq!(count(&s), count(&alone), "{colour}");
        assert_eq!(files(d.path()), f, "{colour}");
        assert!(mostly(&s, "ball", channel), "{colour}: {:?}", colours(&s, "ball"));
    }
    // Written again as it is, nothing changes.
    let before = s.materials().clone();
    assert_eq!(write(&mut s, "ball", &ball("#c03030")).new_materials, 0);
    assert_eq!(*s.materials(), before);

    // A model that looks the same shares them; and then keeps them when the
    // first one changes.
    assert_eq!(write(&mut s, "twin", &ball("#c03030")).new_materials, 0);
    let twin = colours(&s, "twin");
    write(&mut s, "ball", &ball("#30a040"));
    assert_eq!(colours(&s, "twin"), twin);
    assert!(mostly(&s, "ball", 1));
}

#[test]
fn what_worlds_and_scripts_use_keeps_its_colour() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    write(&mut s, "ball", &ball("#c03030"));
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    s.edit("t", &ops(json!([{"op": "stamp", "prefab": "ball", "at": [2, 0, 2]}])), None)
        .unwrap();
    // Undone, but it can be redone.
    s.undo("t").unwrap();
    let in_ball = colours(&s, "ball");
    let red: Vec<_> = s
        .materials()
        .project()
        .iter()
        .filter(|m| in_ball.contains(&m.color))
        .cloned()
        .collect();
    let f = files(d.path());
    write(&mut s, "ball", &ball("#3040c0"));
    assert!(red.iter().all(|m| s.materials().project().contains(m)));
    assert_eq!(files(d.path()), f + 1);

    // The blue ones are free but for the one a script names.
    let blue = s.materials().project().iter().find(|m| !red.contains(m)).unwrap().clone();
    s.script_write("main", &format!("local m = \"{}\"\n", blue.name)).unwrap();
    write(&mut s, "ball", &ball("#30a040"));
    assert!(s.materials().project().contains(&blue));
    s.redo("t").unwrap();
    assert!(red.iter().all(|m| s.materials().project().contains(m)));
}

#[test]
fn parts_a_model_no_longer_has_go() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let two = "model bot\nbox size=0.4 at=0,0.2,0 color=#806040\npart arm at=0,0.4,0.2\n  tube 0,0,0 0,0,0.5 r=0.08 color=#c03030\npart hat at=0,0.4,0\n  ball size=0.3 at=0,0.15,0 color=#3040c0";
    write(&mut s, "bot", two);
    let names = |s: &Session| -> Vec<String> { s.prefab_list().unwrap().into_iter().map(|p| p.name).collect() };
    assert!(names(&s).contains(&"bot--hat".to_string()));
    // The hat is worn by a rig of its own, so only the arm goes.
    let mut rig = s.rig_get("bot").unwrap();
    rig.parts.retain(|p| p.name == "hat");
    rig.parts[0].parent = None;
    s.rig_save("hatstand", &rig).unwrap();
    let hat = colours(&s, "bot--hat");
    write(
        &mut s,
        "bot",
        "model bot\nbox size=0.4 at=0,0.2,0 color=#40a060\npart leg at=0,0,0.1\n  tube 0,0,0 0,-0.4,0 r=0.08 color=#a0a040",
    );
    let left = names(&s);
    assert!(
        !left.contains(&"bot--arm".to_string()) && left.contains(&"bot--hat".to_string()),
        "{left:?}"
    );
    assert_eq!(colours(&s, "bot--hat"), hat);
}

#[test]
fn cleaning_lists_first_and_spares_what_is_used_or_kept() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    for (n, c) in [
        ("lava_1", "#ff5a1f"),
        ("lava_2", "#ff7a3f"),
        ("moss", "#4a7a30"),
        ("paint", "#1050a0"),
    ] {
        s.material_define(n, c, 0.8, 0.0, "").unwrap();
    }
    s.world_create("w", "flat", &json!({"height": 0}), 1, "", false).unwrap();
    let fill = json!([{"op": "fill", "shape": {"kind": "sphere", "center": [0, 1, 0], "radius": 1}, "material": "moss"}]);
    s.edit("t", &ops(fill), None).unwrap();
    write(&mut s, "ball", &ball("#c03030"));
    let n = count(&s);
    write(&mut s, "draft", &ball("#30a040"));
    s.prefab_delete("draft").unwrap();

    let ask = |apply| Clean {
        apply,
        keep: vec!["lava_*".into()],
        share: false,
    };
    let look = s.project_clean(&ask(false)).unwrap();
    assert!(!look.applied && look.names.contains(&"paint".to_string()));
    assert!(
        !look
            .names
            .iter()
            .any(|m| m.starts_with("lava_") || m == "moss" || m.starts_with("ball_")),
        "{:?}",
        look.names
    );
    assert_eq!((look.model_files, look.model_files_left), (2, 2));
    assert!(look.model_bytes > 0 && files(d.path()) == 4);
    assert_eq!(look.materials_left, n - 1);

    let done = s.project_clean(&ask(true)).unwrap();
    assert!(done.applied);
    assert_eq!((done.materials, done.materials_left), (look.materials, n - 1));
    assert_eq!((count(&s), files(d.path())), (n - 1, 2));
    assert!(mostly(&s, "ball", 0));
    let again = s.project_clean(&ask(false)).unwrap();
    assert_eq!((again.materials, again.model_files), (0, 0));
}

#[test]
fn a_model_a_script_names_gives_its_old_colours_back() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let bot = |c: &str| format!("model bot\nbox size=0.4 at=0,0.2,0 color={c}\npart hat at=0,0.4,0\n  ball size=0.3 at=0,0.15,0 color={c}");
    write(&mut s, "bot", &bot("#c03030"));
    s.script_write("main", "game.spawn(\"bot\", 1, 2, 3)\nlocal hat = \"bot--hat\"\n")
        .unwrap();
    let ids = s.materials().project().iter().map(|m| m.id.to_string());
    let hum = ids.collect::<Vec<_>>().join(" ");
    std::fs::create_dir_all(d.path().join("g/assets/sounds")).unwrap();
    std::fs::write(d.path().join("g/assets/sounds/crow.hum"), format!("tone {hum}")).unwrap();
    for colour in ["#30a040", "#3040c0", "#a0a030"] {
        write(&mut s, "bot", &bot(colour));
        let fresh = tempfile::tempdir().unwrap();
        let mut alone = session(fresh.path());
        write(&mut alone, "bot", &bot(colour));
        assert_eq!(count(&s), count(&alone), "{colour}");
        assert_eq!(colours(&s, "bot"), colours(&alone, "bot"), "{colour}");
    }
}

#[test]
fn a_deleted_model_takes_its_colours_with_it() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    write(&mut s, "ball", &ball("#c03030"));
    let n = count(&s);
    write(&mut s, "draft", &ball("#30a040"));
    s.prefab_delete("draft").unwrap();
    assert_eq!(count(&s), n);
    // One with joints keeps them until its rig is gone too.
    let bot = "model bot\nbox size=0.4 at=0,0.2,0 color=#806040\npart hat at=0,0.4,0\n  ball size=0.3 at=0,0.15,0 color=#3040c0";
    write(&mut s, "bot", bot);
    s.prefab_delete("bot").unwrap();
    assert!(!colours(&s, "bot--hat").is_empty() && s.rig_get("bot").is_ok());
    s.rig_delete("bot").unwrap();
    assert_eq!(count(&s), n);
    assert_eq!(s.prefab_list().unwrap().len(), 1);
    assert!(s.clay_source("bot").is_ok());
}

#[test]
fn models_that_look_nearly_the_same_share_their_colours() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    write(&mut s, "ball", &ball("#c03030"));
    let n = count(&s);
    write(&mut s, "twin", &ball("#30a040"));
    // As an older engine wrote them: a set for every model.
    let red: Vec<String> = colours(&s, "ball");
    let twins: Vec<(String, String)> = s
        .materials()
        .project()
        .iter()
        .filter(|m| m.name.starts_with("twin_"))
        .zip(red.iter().cycle())
        .map(|(m, c)| (m.color.clone(), c.clone()))
        .collect();
    let all = n + twins.len();
    s.close();
    let file = d.path().join("g/materials.toml");
    let mut text = std::fs::read_to_string(&file).unwrap();
    for (green, red) in &twins {
        text = text.replace(green, red);
    }
    std::fs::write(&file, text).unwrap();
    s.project_open("g").unwrap();
    let voxels = |s: &Session| -> Vec<String> {
        let m = s.prefab_model("twin").unwrap();
        m.voxels()
            .iter()
            .map(|v| {
                s.materials()
                    .project()
                    .iter()
                    .find(|m| m.id == *v)
                    .map_or(String::new(), |m| m.color.clone())
            })
            .collect()
    };
    let before = voxels(&s);
    let share = |apply| Clean {
        apply,
        share: true,
        keep: Vec::new(),
    };
    let look = s.project_clean(&share(false)).unwrap();
    assert_eq!((look.shared, count(&s)), (twins.len(), all));
    let done = s.project_clean(&share(true)).unwrap();
    assert_eq!((done.shared, count(&s)), (twins.len(), n));
    assert_eq!(voxels(&s), before);
    assert_eq!(s.project_clean(&share(true)).unwrap().shared, 0);
}

#[test]
fn a_nearly_full_table_says_so() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    assert!(s.project_info().unwrap().notes.is_empty());
    s.close();
    let many: String = (0..2900)
        .map(|i| {
            format!(
                "[[material]]\nid = {}\nname = \"paint{i}\"\ncolor = \"#{i:06x}\"\nroughness = 0.8\n",
                256 + i
            )
        })
        .collect();
    std::fs::write(d.path().join("g/materials.toml"), format!("format = 1\n{many}")).unwrap();
    let says = |n: &[String]| n.iter().any(|n| n.contains("of the 3840"));
    assert!(says(&s.project_open("g").unwrap().notes));
    assert!(says(&write(&mut s, "ball", &ball("#c03030")).notes));
}
