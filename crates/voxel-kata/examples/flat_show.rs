//! What `flat::lift` found, seen by the camera of the video:
//! `flat_show JOINTS.json OUT.rgb SIZE FPS [side]` writes raw RGB frames
//! (`side`: seen from the camera's right instead, where the depth shows).
use std::io::Write;

use glam::DVec3;
use voxel_kata::{draw, flat};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = flat::Flat::read(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let l = flat::lift(&f).unwrap();
    let (h, fps): (usize, f64) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let w = (h as f64 * f.size.x / f.size.y) as usize;
    let mut out = std::fs::File::create(&a[2]).unwrap();
    let m = l.motion.resampled(fps);
    for i in 0..m.frames() {
        let e = f.camera.as_ref().map_or(l.eye, |c| f.eye(c, i as f64 / fps));
        let (y, p) = (e.yaw.to_radians(), e.pitch.to_radians());
        let look = DVec3::new(y.cos() * p.cos(), p.sin(), y.sin() * p.cos());
        let mut cam = draw::Camera {
            eye: e.at,
            look: e.at + look,
            fov_deg: f.fov,
        };
        if a.get(5).is_some() {
            let hips = m.root[i];
            cam.look = hips;
            cam.eye = hips + DVec3::Y.cross(-look).normalize() * 3.6 + DVec3::Y * 0.3;
            cam.fov_deg = 38.0;
        }
        let mut c = draw::Canvas::new(w, h);
        draw::frame(&mut c, 0, w, &m.body, &m.placed(i), &cam, &draw::OURS);
        out.write_all(&c.rgb).unwrap();
    }
}
