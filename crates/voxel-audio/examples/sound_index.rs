//! Make or refresh a sound library's index (cubiq-sounds.tsv):
//! `cargo run --release -p voxel-audio --example sound_index -- FOLDER [THREADS] [INDEX_FILE]`
//! (an index file elsewhere keeps the folder untouched).
//! The same as `cubiq sound-index FOLDER`.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(folder) = args.get(1) else {
        eprintln!("usage: sound_index FOLDER [THREADS]");
        std::process::exit(2);
    };
    let o = voxel_audio::library::IndexOptions {
        threads: args.get(2).and_then(|t| t.parse().ok()).unwrap_or(2),
        index_file: args.get(3).map(std::path::PathBuf::from),
        ..Default::default()
    };
    let t = std::time::Instant::now();
    match voxel_audio::library::build_index(std::path::Path::new(folder), &o) {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
            eprintln!("in {:.1} s", t.elapsed().as_secs_f32());
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
