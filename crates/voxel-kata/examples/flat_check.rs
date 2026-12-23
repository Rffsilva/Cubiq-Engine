//! How well `flat::lift` finds real movements again: each recording is
//! filmed by a made-up camera, only the flat joints are kept (with errors,
//! and some hidden), and what is found is compared with the recording.
//! `cargo run --release -p voxel-kata --example flat_check -- [--known] FILE.bvh...`
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use voxel_kata::{bvh, compare, flat, motion::Motion};

fn main() {
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    let known = files.iter().position(|f| f == "--known").map(|i| files.remove(i)).is_some();
    let names = [
        "nose",
        "left_ear",
        "right_ear",
        "left_shoulder",
        "right_shoulder",
        "left_elbow",
        "right_elbow",
        "left_wrist",
        "right_wrist",
        "left_hip",
        "right_hip",
        "left_knee",
        "right_knee",
        "left_ankle",
        "right_ankle",
    ];
    let mut scores: Vec<(f64, f64)> = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let Ok(text) = std::fs::read(file) else { continue };
        let kata = std::fs::read_to_string(file).ok().filter(|_| file.ends_with(".kata"));
        let read = match &kata {
            Some(t) => voxel_kata::lang::parse(t).map(|k| k.motion(30.0)).map_err(|_| String::new()),
            None => bvh::read(&String::from_utf8_lossy(&text), &bvh::Options::default()),
        };
        let Ok(m) = read else { continue };
        let mut m: Motion = m.resampled(30.0);
        if kata.is_none() {
            flat::crown(&mut m.body);
        }
        // Four seconds from the middle.
        let from = (m.frames() / 2).saturating_sub(60);
        let m = m.cut(from, (from + 120).min(m.frames()));
        let mut seed = i as u64 * 7919 + 13;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        let yaw = rnd() * 360.0;
        let pitch = -2.0 - rnd() * 14.0;
        let mid = m.root[m.frames() / 2];
        let a = yaw.to_radians();
        let far = 5.0 * m.body.height() / 1.75;
        let look = DVec3::new(a.cos(), pitch.to_radians().tan(), a.sin());
        let eye = flat::Eye {
            t: 0.0,
            at: mid - look * far,
            yaw,
            pitch,
            roll: 0.0,
        };
        let mut v = flat::filmed(&m, &eye, DVec2::new(1280.0, 720.0), 45.0, &names);
        // A program's eye: a few pixels off, and joints hidden now and then.
        for name in names {
            let (mut dx, mut dy, mut gone) = (0.0, 0.0, 0);
            for f in v["frames"].as_array_mut().unwrap() {
                dx = 0.7 * dx + (rnd() + rnd() + rnd() - 1.5) * 4.0;
                dy = 0.7 * dy + (rnd() + rnd() + rnd() - 1.5) * 4.0;
                if gone == 0 && rnd() < 0.006 {
                    gone = 4 + (rnd() * 12.0) as i32;
                }
                gone = (gone - 1).max(0);
                if let Some(p) = f.get_mut(name) {
                    *p = if gone > 0 {
                        Value::Null
                    } else {
                        json!([p[0].as_f64().unwrap() + dx, p[1].as_f64().unwrap() + dy])
                    };
                }
            }
        }
        if known {
            v["camera"] = json!({"pos": [eye.at.x, eye.at.y, eye.at.z], "yaw_deg": yaw, "pitch_deg": pitch});
        }
        if std::env::var("PARTS").is_ok() {
            let own = voxel_kata::body::Body::human(v["height"].as_f64().unwrap());
            for b in [&m.body, &own] {
                let l: Vec<String> = ["neck", "head", "arm_r", "elbow_r", "hand_r", "leg_r", "knee_r", "foot_r"]
                    .iter()
                    .filter_map(|n| Some(format!("{n} {:.0}", b.bones[b.index(n)?].at.length() * 100.0)))
                    .collect();
                println!("{:.2} m: {}", b.height(), l.join(" "));
            }
        }
        let t0 = std::time::Instant::now();
        let f = flat::Flat::from_json(&v).unwrap();
        match flat::lift(&f) {
            Ok(l) => {
                let c = compare::compare(&m, &l.motion);
                // Joints from the hips, metres, both facing as they were filmed.
                let err = error(&m, &l.motion, known, yaw);
                scores.push((c.similarity, err));
                println!(
                    "{:5.1} still {:5.1} joints {:4.1} cm  seen {:.1} cm  pitch {pitch:.0}/{:.0} {:.1}s {file}",
                    c.similarity,
                    c.standing_still.unwrap_or(0.0),
                    err * 100.0,
                    l.off * 100.0,
                    l.eye.pitch,
                    t0.elapsed().as_secs_f64()
                );
            }
            Err(e) => println!("FAILED {file}: {e}"),
        }
    }
    let mid = |k: fn(&(f64, f64)) -> f64| {
        let mut v: Vec<f64> = scores.iter().map(k).collect();
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    println!(
        "median {:.1} of 100, joints {:.1} cm, {} takes",
        mid(|x| x.0),
        100.0 * mid(|x| x.1),
        scores.len()
    );
}

fn error(a: &Motion, b: &Motion, known: bool, yaw: f64) -> f64 {
    let q = glam::DQuat::from_rotation_y(if known { 0.0 } else { -yaw.to_radians() });
    let b = b.resampled(a.fps);
    let k = 1.0;
    let (mut s, mut n) = (0.0, 0.0);
    let toward = glam::DVec3::new(yaw.to_radians().cos(), 0.0, yaw.to_radians().sin());
    let mut parts = std::collections::BTreeMap::<&str, (f64, f64, f64)>::new();
    for f in 0..a.frames().min(b.frames()) {
        let (p, r) = (a.placed(f), b.placed(f));
        for name in [
            "arm_l", "arm_r", "elbow_l", "elbow_r", "hand_l", "hand_r", "leg_l", "leg_r", "knee_l", "knee_r", "foot_l", "foot_r", "head",
        ] {
            let (Some(i), Some(j)) = (a.body.index(name), b.body.index(name)) else {
                continue;
            };
            let e = (p.at[i] - mid(&a.body, &p.at)) - q * (r.at[j] - mid(&b.body, &r.at)) * k;
            let x = parts.entry(name).or_default();
            x.0 += e.dot(toward).abs() * 100.0;
            x.1 += e.dot(toward) * 100.0;
            x.2 += (e - toward * e.dot(toward)).length() * 100.0;
            s += e.length();
            n += 1.0;
        }
    }
    if std::env::var("PARTS").is_ok() {
        for (k, x) in parts {
            let n = a.frames().min(b.frames()) as f64;
            println!("   {k}: depth {:.0} (mean {:.0}) across {:.0}", x.0 / n, x.1 / n, x.2 / n);
        }
    }
    s / f64::max(n, 1.0)
}

/// Between the hip joints.
fn mid(b: &voxel_kata::body::Body, at: &[DVec3]) -> DVec3 {
    let p = |n: &str| b.index(n).map_or(at[0], |i| at[i]);
    (p("leg_l") + p("leg_r")) / 2.0
}
