//! Compare two recordings with the twelve measures (all printed, each
//! with both values, the error and its 0-100 score):
//! `cargo run --release -p voxel-audio --example hum_compare -- a.wav b.wav`.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let load = |p: &str| voxel_audio::decode_audio(&std::fs::read(p).expect("read")).expect("decode");
    let c = voxel_audio::hum::compare::compare(&load(&args[1]), &load(&args[2]));
    println!("{}", serde_json::to_string(&c).unwrap());
}
