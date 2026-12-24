//! `kata`: the language on the command line.
//!
//!   kata match IN.bvh OUT.kata [--within MM] [--from S] [--to S] [--keep-place]
//!   kata flat JOINTS.json OUT.kata [--within MM]   (joints seen in a flat video)
//!   kata bvh IN.kata OUT.bvh
//!   kata compare A B            (each a .kata, a .bvh, or a .json of flat joints)
//!   kata video A B OUT.rgb W H FPS   (raw RGB frames, A left, B right)

use std::io::Write;

use voxel_kata::{Motion, bvh, change, compare, draw, eyes, flat, known, matcher, parse};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn arg(a: &[String], k: &str) -> Option<f64> {
    let i = a.iter().position(|x| x == k)?;
    a.get(i + 1)?.parse().ok()
}

fn load(path: &str, a: &[String]) -> Res<Motion> {
    let text = std::fs::read_to_string(path)?;
    if path.ends_with(".kata") {
        let k = parse(&text).map_err(|e| {
            e.iter()
                .map(|p| format!("line {}: {}", p.line, p.message))
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        return Ok(k.motion(60.0));
    }
    if path.ends_with(".json") {
        return Ok(flat::lift(&flat::Flat::read(&text)?)?.motion);
    }
    let o = bvh::Options {
        skip: arg(a, "--skip").unwrap_or(0.0) as usize,
        scale: arg(a, "--scale"),
        max_fps: Some(60.0),
        fps: arg(a, "--fps"),
    };
    let m = bvh::read(&text, &o)?;
    if arg(a, "--from").unwrap_or(0.0) > m.length() - 0.05 {
        return Err(format!("{path} is only {:.2} s long", m.length()).into());
    }
    let from = (arg(a, "--from").unwrap_or(0.0) * m.fps) as usize;
    let to = arg(a, "--to").map_or(m.frames(), |t| (t * m.fps) as usize + 1);
    let m = m.cut(from, to);
    Ok(if a.iter().any(|x| x == "--keep-place") {
        m
    } else {
        m.from_origin().on_floor()
    })
}

/// Every movement of a list (path, first frame, from s, to s, label,
/// tab-separated): matched, measured and described, one JSON line each.
fn corpus(list: &str, out: &str) -> Res<()> {
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    let text = std::fs::read_to_string(list)?;
    let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    let next = AtomicUsize::new(0);
    let file = Mutex::new(std::io::BufWriter::new(std::fs::File::create(out)?));
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| {
                let mut kept: (String, Option<Motion>) = Default::default();
                loop {
                    // Stretches of one file stay together: it is read once.
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(r) = rows.get(i) else { break };
                    let n = |k: usize| r.get(k).and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
                    if kept.0 != r[0] {
                        let o = bvh::Options { skip: n(1) as usize, scale: None, max_fps: Some(60.0), fps: r.get(5).and_then(|x| x.parse().ok()) };
                        let m = std::fs::read_to_string(r[0]).map_err(|e| e.to_string()).and_then(|t| bvh::read(&t, &o));
                        if let Err(e) = &m {
                            eprintln!("{}: {e}", r[0]);
                        }
                        kept = (r[0].to_string(), m.ok().map(Motion::on_floor));
                    }
                    let Some(m) = &kept.1 else { continue };
                    let to = if n(3) > 0.0 { (n(3) * m.fps) as usize } else { m.frames() };
                    let m = m.cut((n(2) * m.fps) as usize, to).from_origin();
                    if m.frames() < 10 {
                        continue;
                    }
                    if std::env::var_os("KATA_LOOK_ONLY").is_some() {
                        let s = eyes::Sight::new(&m);
                        let f = eyes::facts(&s);
                        let l = serde_json::json!({"file": r[0], "from": n(2), "to": n(3), "label": r.get(4), "seconds": m.length(), "facts": f,
                            "gauges": eyes::gauges(&s), "d": known::describe(&s, &f).to_vec(), "range": ranges(&s),
                            "kinds": eyes::look(&m, None).problems.iter().map(|p| format!("{} {}", p.level, p.kind)).collect::<Vec<_>>()});
                        if let Ok(mut f) = file.lock() {
                            let _ = writeln!(f, "{l}");
                        }
                        continue;
                    }
                    let line = match matcher::match_motion(&m, &Default::default()) {
                        Ok(x) => {
                            let s = eyes::Sight::new(&m);
                            let f = eyes::facts(&s);
                            serde_json::json!({"file": r[0], "from": n(2), "to": n(3), "label": r.get(4), "score": x.comparison.similarity,
                                "measures": x.comparison.measures.iter().map(|m| (m.name.clone(), serde_json::json!([m.error, m.score]))).collect::<serde_json::Map<_, _>>(),
                                "keys": x.keys, "bytes": x.source.len(), "seconds": m.length(), "bones": m.body.bones.len(), "step": bvh::worst_step(&m),
                                "facts": f, "gauges": eyes::gauges(&s), "d": known::describe(&s, &f).to_vec(), "range": ranges(&s)})
                        }
                        Err(e) => serde_json::json!({"file": r[0], "from": n(2), "label": r.get(4), "error": e}),
                    };
                    if let Ok(mut f) = file.lock() {
                        let _ = writeln!(f, "{line}");
                    }
                }
            });
        }
    });
    Ok(())
}

/// Lowest and highest of every joint's three numbers.
fn ranges(s: &eyes::Sight) -> serde_json::Value {
    let n = s.m.body.bones.len();
    let mut out = serde_json::Map::new();
    for (i, b) in s.m.body.bones.iter().enumerate().skip(1) {
        let mut r = [[f64::MAX, f64::MIN]; 3];
        for f in 0..s.frames() {
            let v = voxel_kata::body::numbers(&b.name, s.m.turns[f * n + i]).to_array();
            for c in 0..3 {
                r[c] = [r[c][0].min(v[c]), r[c][1].max(v[c])];
            }
        }
        out.insert(b.name.clone(), serde_json::json!(r.map(|r| r.map(f64::round))));
    }
    out.into()
}

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let s = |i: usize| a.get(i).map(String::as_str).ok_or("missing argument: see the top of kata.rs");
    match s(0)? {
        "match" => {
            let mut m = load(s(1)?, &a)?;
            if let Some(h) = arg(&a, "--onto") {
                m = change::onto(&m, &voxel_kata::Body::human(h));
            }
            if let (Some(lo), Some(hi)) = (arg(&a, "--min"), arg(&a, "--max")) {
                m = change::looped(&m, lo, hi).ok_or("too short to loop")?;
            }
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
        "flat" => {
            let l = flat::lift(&flat::Flat::read(&std::fs::read_to_string(s(1)?)?)?)?;
            let o = matcher::MatchOptions {
                within: arg(&a, "--within").unwrap_or(10.0) / 1000.0,
                aim: 0.0,
            };
            std::fs::write(s(2)?, matcher::match_motion(&l.motion, &o)?.source)?;
            println!(
                "{:.2} s; joints {:.1} cm from where they were seen, worst {:.1} cm at {:.2} s; camera tilted {:.0} degrees",
                l.motion.length(),
                l.off * 100.0,
                l.worst.0 * 100.0,
                l.worst.1,
                l.eye.pitch
            );
            for u in &l.unsure {
                println!(
                    "  {} {:.2}-{:.2} s: how far away it is may be {:.0} cm off",
                    u.joint,
                    u.from,
                    u.to,
                    u.by * 100.0
                );
            }
        }
        "bvh" => std::fs::write(s(2)?, bvh::write(&load(s(1)?, &a)?))?,
        "compare" => println!(
            "{}",
            serde_json::to_string_pretty(&compare::compare(&load(s(1)?, &a)?, &load(s(2)?, &a)?))?
        ),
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
                    let hs: Vec<_> = (0..4)
                        .map(|k| {
                            sc.spawn(move || {
                                (a..(a + step).min(n))
                                    .filter(|f| f % 4 == k)
                                    .map(|f| (f, one(f)))
                                    .collect::<Vec<_>>()
                            })
                        })
                        .collect();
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
        "look" => {
            let text = std::fs::read_to_string(s(1)?)?;
            let l = match parse(&text) {
                Ok(k) if s(1)?.ends_with(".kata") => eyes::look_kata(&k),
                _ => eyes::look(&load(s(1)?, &a)?, None),
            };
            println!("{}\n{:?}\n{:?}\n{:?}", l.verdict, l.scores, l.facts, l.looks_like);
            for p in &l.problems {
                println!("  {} {}: {} -> {}", p.level, p.kind, p.what, p.fix);
            }
            for t in &l.timeline {
                println!("  {:.2}-{:.2}  {}\n             {}", t.from, t.to, t.does, t.stands);
            }
            for h in &l.held {
                println!(
                    "  {} in {}: tip {:.1} m/s at {:.2} s; {}",
                    h.what, h.hands, h.fastest_tip.speed, h.fastest_tip.at, h.cuts
                );
                h.points.iter().for_each(|p| println!("    {p}"));
            }
            for f in &l.figures {
                println!("{f}");
            }
        }
        "corpus" => corpus(s(1)?, s(2)?)?,
        c => return Err(format!("there is no command '{c}'").into()),
    }
    Ok(())
}
