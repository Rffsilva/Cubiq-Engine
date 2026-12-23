//! What the net in `flat` learns from: the joints of recordings, 15 a second.
//! `cargo run --release -p voxel-kata --example flat_poses -- OUT.f32 OUT.tsv < LIST`
//! where LIST has a BVH file a line, and after a tab its true frame rate
//! when the file's is wrong. OUT.f32: for each pose 16 marks x y z, by
//! height; OUT.tsv: file, variant, poses.
use std::io::Write;

use glam::DVec3;
use voxel_kata::{bvh, flat};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[1]).unwrap());
    let mut list = std::io::BufWriter::new(std::fs::File::create(&a[2]).unwrap());
    let mut seed = 77u64;
    let mut rnd = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64
    };
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let mut w = line.split('\t');
        let file = w.next().unwrap_or("");
        let o = bvh::Options {
            fps: w.next().and_then(|x| x.parse().ok()),
            ..Default::default()
        };
        let Ok(text) = std::fs::read(file) else { continue };
        let Ok(m) = bvh::read(&String::from_utf8_lossy(&text), &o) else {
            continue;
        };
        let mut m = m.resampled(15.0);
        let Some(h) = flat::crown(&mut m.body) else { continue };
        // As recorded, and as people of other builds would do it.
        for variant in 0..3 {
            let mut m = m.clone();
            if variant > 0 {
                let k: Vec<f64> = (0..flat::GROUPS).map(|_| 0.85 + 0.3 * rnd()).collect();
                for b in m.body.bones.iter_mut().skip(1) {
                    if let Some(g) = flat::group(&b.name) {
                        b.at *= k[g];
                    }
                }
            }
            let marks: Vec<_> = flat::LEARNED.iter().filter_map(|n| flat::mark(&m.body, h, n)).collect();
            if marks.len() != flat::LEARNED.len() {
                break;
            }
            for f in 0..m.frames() {
                let p = m.placed(f);
                for k in &marks {
                    let v: DVec3 = k.on(&p) / h;
                    for x in v.to_array() {
                        out.write_all(&(x as f32).to_le_bytes()).unwrap();
                    }
                }
            }
            writeln!(list, "{file}\t{variant}\t{}", m.frames()).unwrap();
        }
    }
}
