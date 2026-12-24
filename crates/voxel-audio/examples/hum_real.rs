//! Judge recordings against real ones of a kind (the realism judge in
//! `hum::real`): `cargo run --release -p voxel-audio --example hum_real --
//! KIND a.wav [b.wav ...]`. KIND is blade_clash, metal_clang, punch,
//! bodyfall, footstep, explosion, whoosh, fire, electricity, wind or words
//! naming one ("sword clash"). Prints one JSON line per file.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let kind = voxel_audio::hum::real::kind_for(&args[1]).expect("unknown kind");
    for p in &args[2..] {
        let x = voxel_audio::decode_audio(&std::fs::read(p).expect("read")).expect("decode");
        let m = voxel_audio::hum::real::measure(&x);
        let r = voxel_audio::hum::real::judge_measures(&m, kind);
        println!("{}", serde_json::json!({"file": p, "measures": m, "realism": r}));
    }
}
