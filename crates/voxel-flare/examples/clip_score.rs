//! Scores videos against each other, for testing the score itself:
//! `cargo run --release -p voxel-flare --example clip_score -- PAIRS.tsv`
//! where each line holds two files (needs ffmpeg). Prints one line a pair:
//! the files, the score and its parts. `--say` prints what differs too.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use voxel_flare::{Behind, Clip, Cutout, alike, cutout};

fn read(path: &str) -> Result<Cutout, String> {
    // "file@1.5-3" is a piece of it.
    let (file, piece) = path.rsplit_once('@').map_or((path, None), |(f, p)| (f, p.split_once('-')));
    let side = 448;
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-threads", "1"]);
    if let Some((a, b)) = piece {
        c.args(["-ss", a, "-to", b]);
    }
    let out = c
        .args(["-i", file, "-an", "-t", "6", "-vf"])
        .arg(format!(
            "fps=30,scale={side}:{side}:force_original_aspect_ratio=decrease,pad={side}:{side}:-1:-1"
        ))
        .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .output()
        .map_err(|e| e.to_string())?;
    let frames: Vec<Vec<u8>> = out.stdout.chunks_exact(side * side * 3).map(<[u8]>::to_vec).collect();
    let clip = Clip {
        width: side,
        height: side,
        fps: 30.0,
        frames,
    };
    let c = cutout(&clip, &Behind::Find);
    if let (Ok(c), Some(dir)) = (&c, std::env::var_os("CUT_DIR")) {
        // What was taken for the effect, eight pictures side by side.
        let n = 8;
        let mut out = format!("P5 {} {} 255\n", c.width * n, c.height).into_bytes();
        for y in 0..c.height {
            for k in 0..n {
                let f = &c.cover[k * (c.cover.len() - 1) / (n - 1)];
                out.extend(f[y * c.width..(y + 1) * c.width].iter().map(|v| (v * 255.0) as u8));
            }
        }
        let name = path.replace('/', "_");
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.pgm")), out).map_err(|e| e.to_string())?;
    }
    c
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let say = args.iter().any(|a| a == "--say");
    args.retain(|a| a != "--say");
    let text = std::fs::read_to_string(&args[0]).expect("a list of pairs");
    let pairs: Vec<(&str, &str)> = text.lines().filter_map(|l| l.split_once('\t')).collect();
    let mut files: Vec<&str> = pairs.iter().flat_map(|p| [p.0, p.1]).collect();
    files.sort_unstable();
    files.dedup();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(BTreeMap::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let c = read(f);
                    done.lock().unwrap().insert(*f, c);
                }
            });
        }
    });
    let cut = done.into_inner().unwrap();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some((a, b)) = pairs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match (&cut[a], &cut[b]) {
                        (Ok(x), Ok(y)) => {
                            let r = alike(x, y);
                            let p = r.parts;
                            let mut line = format!(
                                "{a}\t{b}\t{}\t{}\t{}\t{}\t{}\t{}",
                                r.score, p.colour, p.shape, p.timing, p.motion, p.look
                            );
                            if say {
                                for d in x.notes.iter().chain(&y.notes).chain(&r.differences) {
                                    line += &format!("\n    {d}");
                                }
                            }
                            println!("{line}");
                        }
                        (Err(e), _) | (_, Err(e)) => println!("{a}\t{b}\terror\t{e}"),
                    }
                }
            });
        }
    });
}
