//! Print the YIN pitch track of a recording (one value per 512 samples).
fn main() {
    let p = std::env::args().nth(1).expect("file");
    let x = voxel_audio::decode_audio(&std::fs::read(p).unwrap()).unwrap();
    let t = voxel_audio::hum::compare::yin_track(&voxel_audio::hum::compare::audible(&x));
    let s: Vec<String> = t
        .iter()
        .step_by(2)
        .take(40)
        .map(|v| v.map(|f| format!("{f:.0}")).unwrap_or("-".into()))
        .collect();
    println!("{}", s.join(" "));
}
