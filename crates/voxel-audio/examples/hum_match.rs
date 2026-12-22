//! Write a recording as Hum and say how close it is:
//! `cargo run --release -p voxel-audio --example hum_match -- in.wav out.hum [out.wav]`.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("read the recording");
    let x = voxel_audio::decode_audio(&bytes).expect("decode the recording");
    let t = std::time::Instant::now();
    let mut o = voxel_audio::hum::matcher::MatchOptions::default();
    if let Ok(v) = std::env::var("HUM_TONES") {
        o.max_tones = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_PASSES") {
        o.passes = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_ENV") {
        o.envelope_hop = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_SETTLE") {
        o.settle = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_FFT") {
        o.peak_fft = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_WAVE") {
        o.wave_hz = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_PROM") {
        o.prominence = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_FIT") {
        o.fit = v == "1";
    }
    if let Ok(v) = std::env::var("HUM_HITS") {
        o.max_hits = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_MODES") {
        o.hit_modes = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_REACH") {
        o.hit_reach = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_EXPL") {
        o.hit_explained = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_SPLITS") {
        o.hit_splits = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_HITWIN") {
        o.hit_window = v.parse().unwrap();
    }
    if let Ok(v) = std::env::var("HUM_LAYERS") {
        // "lo,hi,bands,hop;lo,hi,bands,hop"
        o.layers = v
            .split(';')
            .map(|l| {
                let p: Vec<f32> = l.split(',').map(|x| x.parse().unwrap()).collect();
                (p[0], p[1], p[2] as usize, p[3])
            })
            .collect();
    }
    let m = voxel_audio::hum::matcher::match_audio(&x, &o);
    eprintln!("matched in {:?}", t.elapsed());
    std::fs::write(&args[2], &m.source).expect("write the hum");
    if std::env::var("HUM_CHECK").is_ok() {
        let back = voxel_audio::hum::parse(&m.source).expect("parse");
        let a = &m.song;
        eprintln!(
            "tones {} {} shapes {} {} genv {:?} {:?}",
            a.tones.len(),
            back.tones.len(),
            a.shapes.len(),
            back.shapes.len(),
            a.envelope.as_ref().map(|e| e.db.len()),
            back.envelope.as_ref().map(|e| e.db.len())
        );
        for (x, y) in a.shapes.iter().zip(&back.shapes) {
            let d = x
                .rows
                .iter()
                .flatten()
                .zip(y.rows.iter().flatten())
                .map(|(p, q)| (p - q).abs())
                .fold(0.0f32, f32::max);
            let ed = match (&x.envelope, &y.envelope) {
                (Some(e), Some(f)) => format!(
                    "{} {} {}",
                    e.db.len(),
                    f.db.len(),
                    e.db.iter().zip(&f.db).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max)
                ),
                (e, f) => format!("{} {}", e.is_some(), f.is_some()),
            };
            eprintln!(
                "shape rows {} {} maxdiff {d} hop {} {} env {ed}",
                x.rows.len(),
                y.rows.len(),
                x.hop,
                y.hop
            );
        }
    }
    if let Ok(dir) = std::env::var("HUM_RAW") {
        // Raw little-endian f32 of the recording (as matched) and the copy.
        let raw = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        std::fs::write(format!("{dir}/target.f32"), raw(&x)).expect("write raw");
        std::fs::write(format!("{dir}/copy.f32"), raw(&m.rendered)).expect("write raw");
    }
    if let Some(out) = args.get(3) {
        let st: Vec<f32> = m.rendered.iter().flat_map(|v| [*v, *v]).collect();
        voxel_audio::write_wav(std::path::Path::new(out), &st, voxel_audio::RATE).expect("write the wav");
    }
    println!(
        "{}",
        serde_json::to_string(&serde_json::json!({
            "similarity": m.comparison.similarity,
            "summary": m.comparison.summary,
            "tones": m.tones,
            "hum_bytes": m.source.len(),
            "measures": m.comparison.measures,
        }))
        .unwrap()
    );
}
