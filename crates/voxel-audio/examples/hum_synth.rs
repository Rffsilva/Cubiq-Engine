//! Does a sound sound synthesized rather than recorded? (the synthetic
//! detector in `hum::synth`): `cargo run --release -p voxel-audio
//! --example hum_synth -- a.wav [b.ogg ...]`. A `.f32` file is read as raw
//! mono float32 at 32 kHz (the Python judge's rate, for checking the two
//! agree). Prints one JSON line per file.

fn main() {
    for p in std::env::args().skip(1) {
        let bytes = std::fs::read(&p).expect("read");
        let m = if p.ends_with(".f32") {
            let x: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            voxel_audio::hum::real::measure_32k(&x)
        } else {
            voxel_audio::hum::real::measure(&voxel_audio::decode_audio(&bytes).expect("decode"))
        };
        let v = voxel_audio::hum::synth::verdict(|n| m.get(n));
        println!(
            "{}",
            serde_json::json!({"file": p, "p_synth": v.p_synth, "synthetic": v.synthetic, "measures": m, "cues": v.cues})
        );
    }
}
