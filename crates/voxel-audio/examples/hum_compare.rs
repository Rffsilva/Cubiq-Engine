//! Compare two recordings with the twelve measures (all printed, each
//! with both values, the error and its 0-100 score) and the realism
//! measures' match %:
//! `cargo run --release -p voxel-audio --example hum_compare -- a.wav b.wav [KIND]`.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let load = |p: &str| voxel_audio::decode_audio(&std::fs::read(p).expect("read")).expect("decode");
    let (a, b) = (load(&args[1]), load(&args[2]));
    let mut c = voxel_audio::hum::compare::compare(&a, &b);
    let kind = args.get(3).and_then(|k| voxel_audio::hum::real::kind_for(k));
    c.real = Some(voxel_audio::hum::real::compare(&a, &b, kind));
    println!("{}", serde_json::to_string(&c).unwrap());
}
