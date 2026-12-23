//! Every built-in texture in one picture: `cargo run -p voxel-grain --example sheet out.png`.
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "grain-sheet.png".into());
    let hue = [
        0x5a8a3a,
        0x7a5a3c,
        0x7d7870,
        0xeef2f6,
        0xcdb68a,
        0x5b4330,
        0x3f7a2c,
        0xa9a59d,
        0x3b3b3e,
        0x9a4a36,
        0x4a4f58,
        0x5f6e4c,
        0x9a6a40,
        0x8a867c,
        0xc08a70,
        0x7b3428,
        0x4a3426,
        0x4a6a4a,
        0x6a4a7a,
        0x8b8f96u32,
    ];
    let side = 360;
    let mut img = image::RgbImage::new(side * 5, side * 4);
    for (i, r) in voxel_grain::builtin().iter().enumerate() {
        let t = std::time::Instant::now();
        let b = voxel_grain::bake(r, 512);
        let took = t.elapsed();
        let c = [16, 8, 0].map(|s| ((hue[i] >> s & 255) as f32 / 255.0).powf(2.2));
        let p = image::RgbImage::from_raw(side, side, voxel_grain::picture(&b, c, side)).unwrap();
        image::imageops::replace(&mut img, &p, (i as u32 % 5 * side) as i64, (i as u32 / 5 * side) as i64);
        let rep = voxel_grain::report(r, &b);
        println!(
            "{} {:?} relief {:.1} mm, steep {:.0}, {:.2}-{:.2}, {:?} {:?}",
            r.name, took, rep.relief_mm, rep.steep_deg, rep.dark, rep.light, rep.feature_mm, rep.notes
        );
    }
    img.save(out).unwrap();
}
