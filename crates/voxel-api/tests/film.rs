//! Films: a scene file is built, its actor moves, and its cloth hangs on it.

use std::path::Path;

use voxel_api::film::{Film, Set};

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
    std::fs::write(dir.join("hero.clay"), "model hero\noutput voxels\nbody human height=1.75\n").unwrap();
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
