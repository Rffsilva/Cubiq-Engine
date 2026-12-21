//! Render a Hum file and print what the ears hear:
//! `cargo run -p voxel-audio --example hum -- song.hum [out.wav]`.
//! With a .wav instead, only listens.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = &args[1];
    let (x, hints) = if path.ends_with(".wav") {
        let bytes = std::fs::read(path).unwrap();
        (voxel_audio::decode_wav(&bytes).unwrap(), voxel_audio::hum::listen::Hints::default())
    } else {
        let src = std::fs::read_to_string(path).unwrap();
        let song = match voxel_audio::hum::parse(&src) {
            Ok(s) => s,
            Err(e) => {
                for e in e {
                    eprintln!("{e}");
                }
                std::process::exit(1);
            }
        };
        let r = voxel_audio::hum::render(&song).unwrap_or_else(|e| {
            for e in e {
                eprintln!("{e}");
            }
            std::process::exit(1);
        });
        if let Some(out) = args.get(2) {
            let st: Vec<f32> = r.samples.iter().flat_map(|v| [*v, *v]).collect();
            voxel_audio::write_wav(std::path::Path::new(out), &st, voxel_audio::RATE).unwrap();
        }
        let hints = voxel_audio::hum::listen::Hints {
            kind: voxel_audio::hum::listen::Kind::Auto,
            tempo: if song.bars() > 0 { Some(song.tempo) } else { None },
            bar_beats: Some(song.bar_beats() as f32),
            looped: song.looped,
        };
        (r.samples, hints)
    };
    let t = std::time::Instant::now();
    if !path.ends_with(".wav") {
        let src = std::fs::read_to_string(path).unwrap();
        let (_, _, heard) = voxel_audio::hum::hear(&src).unwrap();
        eprintln!("heard in {:?}", t.elapsed());
        let mut v = serde_json::to_value(&heard.listening).unwrap();
        v["score"] = serde_json::to_value(&heard.score).unwrap();
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        let _ = (x, hints);
        return;
    }
    let l = voxel_audio::hum::listen::listen(&x, &hints);
    eprintln!("listened in {:?}", t.elapsed());
    println!("{}", serde_json::to_string_pretty(&l).unwrap());
}
