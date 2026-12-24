//! Films: a scene file is built, its actor moves, and its cloth hangs on it.

use std::path::Path;

use voxel_api::film::{Film, Set, crisp};

const FILM: &str = r##"{"seconds": 1, "fps": 10, "width": 64, "height": 64,
 "camera": {"fov": 45, "keys": [{"t": 0, "pos": [4, 1, 0], "look_at": [0, 1, 0]}, {"t": 1, "pos": [6, 1, 0], "look_at": [0, 1, 0]}]},
 "models": {"ball": {"clay": "ball.clay", "voxel": 0.05}},
 "props": [{"model": "ball", "pos": [-2, 0, 0]}, {"model": "ball", "pos": [-3, 0, 0], "from": 0.5}],
 "falling": [{"model": "ball", "count": 3, "min": [0, 5, 0], "max": [1, 6, 1], "velocity": [0, -1, 0], "to": 1}],
 "actors": [{"clay": "hero.clay", "motion": "hero.kata", "voxel": 0.04, "finer": {"head": 0.02},
   "held": [{"model": "ball", "bone": "hand_r"}],
   "cloth": [{"kind": "skirt", "bone": "hips", "colour": "#a02030", "length": 0.6, "top": [0.13, 0.15], "hem": [0.3, 0.4], "points": [32, 12]},
             {"kind": "sleeve", "bone": "arm_r", "colour": "#ffffff", "length": 0.5, "top": [0.05, 0.05], "hem": [0.06, 0.3], "points": [20, 12]}]}]}"##;

fn write(dir: &Path, film: &str) -> std::path::PathBuf {
    std::fs::write(dir.join("ball.clay"), "model ball\nball size=0.3 at=0,0.15,0\n").unwrap();
    std::fs::write(dir.join("hero.clay"), "model hero\nbody human height=1.75\n").unwrap();
    std::fs::write(dir.join("hero.kata"), "at 0 stand\nat 1 stand: arm_r spread=90; hips fwd=0.5\n").unwrap();
    let p = dir.join("film.json");
    std::fs::write(&p, film).unwrap();
    p
}

#[test]
fn an_actor_moves_and_wears_cloth() {
    let dir = tempfile::tempdir().unwrap();
    let mut set = Set::load(&write(dir.path(), FILM)).unwrap();
    assert_eq!(set.frames(), 10);
    let (a, b) = (set.scene(0.0).unwrap(), set.scene(1.0).unwrap());
    // One ball, three falling, the head, the body, the ball held; later one more ball.
    assert_eq!((a.objects.len(), b.objects.len()), (7, 8));
    let body = |w: &voxel_api::render::WorldRef| {
        let o = w.objects[w.objects.len() - 2].clone();
        let size = o.model.size().as_dvec3() * o.voxel_size;
        (o.position, size)
    };
    let ((p0, s0), (p1, s1)) = (body(&a), body(&b));
    assert!(p1.x - p0.x > 0.35, "the body walked: {p0} {p1}");
    assert!(s1.z > s0.z + 0.2, "the arm went up to the side: {s0} {s1}");
    assert!(s0.x > 0.35 && s0.x < 1.2, "the skirt is wider than the legs and stays on: {s0}");
    let red = |w: &voxel_api::render::WorldRef| {
        let o = &w.objects[w.objects.len() - 2];
        let is = |m: u16| m > 0 && w.palette.get(m as usize).is_some_and(|c| c.albedo[0] > 4.0 * c.albedo[1]);
        o.model.voxels().iter().filter(|m| is(**m)).count()
    };
    assert!(red(&a) > 200, "{}", red(&a));
    // The same film gives the same cloth.
    let mut again = Set::load(&dir.path().join("film.json")).unwrap();
    assert_eq!(again.scene(1.0).unwrap().objects.last().unwrap().key, b.objects.last().unwrap().key);
    assert_eq!(set.camera(0.5).position[0], 5.0);
}

#[test]
fn mistakes_say_where() {
    let dir = tempfile::tempdir().unwrap();
    let e = |f: String| Set::load(&write(dir.path(), &f)).err().unwrap();
    let bad = e(FILM.replacen("\"model\": \"ball\", \"pos\"", "\"model\": \"bell\", \"pos\"", 1));
    assert_eq!(bad.field.as_deref(), Some("props[0].model"));
    assert!(e(FILM.replace("\"bone\": \"hips\"", "\"bone\": \"tail\"")).message.contains("tail"));
    assert!(e(FILM.replace("\"seconds\": 1,", "\"seconds\": 0,")).field.as_deref() == Some("seconds"));
    assert!(serde_json::from_str::<Film>("{}").is_err());
}

#[test]
fn effects_play_in_a_film() {
    let dir = tempfile::tempdir().unwrap();
    let ready = voxel_flare::BUILTIN.first().map_or("flare boom", |b| b.1);
    // Beside the film, and in the project it lies in.
    let films = dir.path().join("films");
    let own = dir.path().join("assets/flares");
    std::fs::create_dir_all(&films).unwrap();
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(films.join("near.flare"), ready).unwrap();
    std::fs::write(own.join("far.flare"), ready).unwrap();
    std::fs::write(own.join("fighter.set"), voxel_flare::SETS.first().map_or("set fighter", |b| b.1)).unwrap();
    // Nothing to sew: cloth takes its time.
    let mut film: serde_json::Value = serde_json::from_str(FILM).unwrap();
    film["actors"][0]["cloth"] = serde_json::json!([]);
    let with = |list: &str| {
        let mut film = film.clone();
        film["flares"] = serde_json::from_str(&format!("[{list}]")).unwrap();
        film.to_string()
    };
    let load = |list: &str| Set::load(&write(&films, &with(list)));
    let set = load(
        r##"{"name": "near", "pos": [1, 1, 0], "at": 0.2, "colors": {"main": "#40a0ff"}},
            {"name": "far", "actor": 0, "part": "hand_r", "target": 0, "at": 0.1, "until": 0.8},
            {"name": "far", "actor": 0, "part": "ball", "target": [3, 1, 0]},
            {"set": "fighter", "actor": 0}"##,
    )
    .unwrap();
    // Any moment by itself, in any order, gives the same picture.
    let at = |t: f64| set.flares(t, &set.camera(t), 1.6);
    let late = at(0.5);
    at(0.1);
    assert_eq!(at(0.5), late);

    let field = |list: &str| load(list).err().unwrap().field.unwrap();
    assert_eq!(field(r#"{"name": "none", "pos": [0, 0, 0]}"#), "flares[0].name");
    assert_eq!(field(r#"{"name": "near"}"#), "flares[0].pos");
    assert_eq!(field(r#"{"name": "near", "actor": 3}"#), "flares[0].actor");
    assert_eq!(field(r#"{"name": "near", "actor": 0, "part": "tail"}"#), "flares[0].part");
    assert_eq!(field(r#"{"name": "near", "actor": 0, "at": 9}"#), "flares[0].at");
    assert_eq!(field(r#"{"set": "fighter"}"#), "flares[0].actor");
    assert_eq!(field(r#"{"name": "../near", "actor": 0}"#), "flares[0].name");
    assert_eq!(
        field(r#"{"name": "near", "actor": 0, "colors": {"main": "blue"}}"#),
        "flares[0].colors.main"
    );
}

#[test]
fn effects_stay_sharp_in_a_blurred_picture() {
    let img = |px: [[u8; 3]; 3]| voxel_api::render::Image {
        width: 3,
        height: 1,
        rgba: px.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
    };
    let (plain, blurred) = ([[100, 100, 100]; 3], [[140, 140, 140]; 3]);
    // Nothing, an effect's shape, and nothing.
    let shown = [[100, 100, 100], [250, 200, 0], [100, 100, 100]];
    let out = crisp(&img(blurred), &img(plain), &img(shown), None);
    assert_eq!(out.rgba[..8], [140, 140, 140, 255, 250, 200, 0, 255]);
}
