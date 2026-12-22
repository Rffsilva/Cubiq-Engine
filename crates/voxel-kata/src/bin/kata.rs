//! `kata`: the language on the command line.
//!
//!   kata match IN.bvh OUT.kata [--within MM] [--from S] [--to S]
//!   kata bvh IN.kata OUT.bvh
//!   kata compare A B            (each a .kata or .bvh)
//!   kata video A B OUT.rgb W H FPS   (raw RGB frames, A left, B right)

use std::io::Write;

use voxel_kata::{Motion, bvh, compare, draw, matcher, parse};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn arg(a: &[String], k: &str) -> Option<f64> {
    let i = a.iter().position(|x| x == k)?;
    a.get(i + 1)?.parse().ok()
}

fn load(path: &str, a: &[String]) -> Res<Motion> {
    let text = std::fs::read_to_string(path)?;
    if path.ends_with(".kata") {
        let k = parse(&text).map_err(|e| e.iter().map(|p| format!("line {}: {}", p.line, p.message)).collect::<Vec<_>>().join("\n"))?;
        return Ok(k.motion(60.0));
    }
    let o = bvh::Options {
        skip: arg(a, "--skip").unwrap_or(0.0) as usize,
        scale: arg(a, "--scale"),
        max_fps: Some(60.0),
    };
    let m = bvh::read(&text, &o)?;
    let from = (arg(a, "--from").unwrap_or(0.0) * m.fps) as usize;
    let to = arg(a, "--to").map_or(m.frames(), |t| (t * m.fps) as usize + 1);
    Ok(m.cut(from, to).from_origin().on_floor())
}

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let s = |i: usize| a.get(i).map(String::as_str).ok_or("missing argument: see the top of kata.rs");
    match s(0)? {
        "match" => {
            let m = load(s(1)?, &a)?;
            let mut o = matcher::MatchOptions::default();
            if let Some(w) = arg(&a, "--within") {
                o.within = w / 1000.0;
                o.aim = 0.0;
            }
            let r = matcher::match_motion(&m, &o)?;
            std::fs::write(s(2)?, &r.source)?;
            println!(
                "{:.1} of 100, {:.2} s, {} keys ({:.1} per joint per second), {} bytes; {}",
                r.comparison.similarity,
                m.length(),
                r.keys,
                r.keys as f64 / m.body.bones.len() as f64 / m.length().max(0.01),
                r.source.len(),
                r.comparison.weakest
            );
            for x in &r.comparison.measures {
                println!("  {:14} {:6.1}  {} {}", x.name, x.score, x.error, x.unit);
            }
        }
        "bvh" => std::fs::write(s(2)?, bvh::write(&load(s(1)?, &a)?))?,
        "compare" => println!("{}", serde_json::to_string_pretty(&compare::compare(&load(s(1)?, &a)?, &load(s(2)?, &a)?))?),
        "video" => {
            let (l, r) = (load(s(1)?, &a)?, load(s(2)?, &a)?);
            let (w, h, fps): (usize, usize, f64) = (s(4)?.parse()?, s(5)?.parse()?, s(6)?.parse()?);
            let (l, r) = (l.resampled(fps), r.resampled(fps));
            let half = w / 2;
            let cams = draw::cameras(&r, half as f64 / h as f64);
            let mut out = std::io::BufWriter::new(std::fs::File::create(s(3)?)?);
            let n = l.frames().min(r.frames());
            let one = &|f: usize| {
                let mut c = draw::Canvas::new(w, h);
                draw::frame(&mut c, 0, half, &l.body, &l.placed(f), &cams[f], &draw::OURS);
                draw::frame(&mut c, half, w - half, &r.body, &r.placed(f), &cams[f], &draw::ORIGINAL);
                c.rgb
            };
            let step = 32;
            for a in (0..n).step_by(step) {
                let frames: Vec<Vec<u8>> = std::thread::scope(|sc| {
                    let hs: Vec<_> = (0..4).map(|k| sc.spawn(move || (a..(a + step).min(n)).filter(|f| f % 4 == k).map(|f| (f, one(f))).collect::<Vec<_>>())).collect();
                    let mut v: Vec<(usize, Vec<u8>)> = hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect();
                    v.sort_by_key(|x| x.0);
                    v.into_iter().map(|x| x.1).collect()
                });
                for f in frames {
                    out.write_all(&f)?;
                }
            }
            eprintln!("{n} frames");
        }
        c => return Err(format!("there is no command '{c}'").into()),
    }
    Ok(())
}
