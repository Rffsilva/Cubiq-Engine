//! Render a Hum file to raw little-endian f32 mono at RATE, and compare
//! it with a recording when one is given:
//! `cargo run --release -p voxel-audio --example hum_raw -- in.hum out.f32 [recording]`.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let song = voxel_audio::hum::parse(&std::fs::read_to_string(&args[1]).expect("read")).expect("parse");
    let r = voxel_audio::hum::render(&song).expect("render");
    let raw: Vec<u8> = r.samples.iter().flat_map(|f| f.to_le_bytes()).collect();
    std::fs::write(&args[2], raw).expect("write");
    if let Some(p) = args.get(3) {
        let x = voxel_audio::decode_audio(&std::fs::read(p).expect("read")).expect("decode");
        let max = (voxel_audio::hum::MAX_SECONDS * voxel_audio::RATE as f32) as usize;
        let x = &x[..x.len().min(max)];
        let c = voxel_audio::hum::compare::compare(x, &r.samples);
        println!("{:.2} peak_before {:.3} {}", c.similarity, r.peak_before, c.summary);
    }
}
