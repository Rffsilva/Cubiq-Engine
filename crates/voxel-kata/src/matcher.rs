//! Recordings written as Kata: the fewest smooth keys per joint that
//! follow the recording, measured on the finished movement and refined.

use std::fmt::Write;

use glam::{DQuat, DVec3};

use crate::body::{Body, log, numbers};
use crate::compare::{Comparison, compare};
use crate::curve::{Key, fit};
use crate::lang;
use crate::motion::{Motion, heading};

/// How close a copy to make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchOptions {
    /// How far a joint's turn may put the end of its limb from the
    /// recording, metres. 0.004 is close to exact; 0.03 a readable sketch.
    pub within: f64,
    /// Tighten until the copy scores at least this (0-100), up to three times.
    pub aim: f64,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self { within: 0.004, aim: 97.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Matched {
    pub source: String,
    pub comparison: Comparison,
    /// Keys written, over all joints.
    pub keys: usize,
    pub within: f64,
}

/// `x` with at most `d` decimals and no trailing zeros.
fn short(x: f64, d: usize) -> String {
    let s = format!("{x:.d$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if s == "-0" || s.is_empty() { "0".into() } else { s.into() }
}

fn three(v: DVec3, d: usize) -> String {
    let p = [short(v.x, d), short(v.y, d), short(v.z, d)];
    // Zeros at the end are left out.
    if p[2] == "0" && p[1] == "0" {
        p[0].clone()
    } else if p[2] == "0" {
        format!("{},{}", p[0], p[1])
    } else {
        p.join(",")
    }
}

/// The `body` and `bone` lines that make exactly this body.
pub fn body_lines(body: &Body) -> String {
    let mut out = String::new();
    let base = if matches!(body.kind.as_str(), "human" | "dog") {
        let probe = Body::named(&body.kind, Some(1.0)).map_or(1.0, |b| b.height());
        let h = (body.height() / probe * 100.0).round() / 100.0;
        let _ = writeln!(out, "body {} height={}", body.kind, short(h, 2));
        Body::named(&body.kind, Some(h))
    } else {
        let _ = writeln!(out, "body custom");
        None
    };
    // The built-in body only helps when its bones come in the same order.
    let same = base.filter(|b| {
        b.bones.len() == body.bones.len()
            && b.bones
                .iter()
                .zip(&body.bones)
                .all(|(a, b)| a.name == b.name && a.parent == b.parent)
    });
    if same.is_none() {
        out = "body custom\n".into();
        if body.kind == "human" {
            out = "body custom human\n".into();
        }
    }
    for (i, b) in body.bones.iter().enumerate() {
        let was = same.as_ref().map(|s| &s.bones[i]);
        let near = |a: DVec3, b: DVec3| a.distance(b) < 0.0005;
        if was.is_some_and(|w| near(w.at, b.at) && near(w.tip.unwrap_or_default(), b.tip.unwrap_or_default())) {
            continue;
        }
        let v = |v: DVec3| format!("{},{},{}", short(v.x, 4), short(v.y, 4), short(v.z, 4));
        let _ = write!(out, "bone {}", b.name);
        if was.is_none()
            && let Some(p) = b.parent
        {
            let _ = write!(out, " parent={}", body.bones[p].name);
        }
        let _ = write!(out, " at={}", v(b.at));
        if let Some(t) = b.tip {
            let _ = write!(out, " tip={}", v(t));
        }
        out.push('\n');
    }
    out
}

/// The facing (degrees, unwrapped) that keeps the rest of a root turn small.
fn facings(q: &[DQuat]) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::with_capacity(q.len());
    for q in q {
        // Upside down the way it faces is not clear: carry on as before.
        let clear = q.y * q.y + q.w * q.w > 0.1;
        let mut a = heading(*q).to_degrees();
        if let Some(&p) = out.last() {
            if clear {
                a += 360.0 * ((p - a) / 360.0).round();
            } else {
                a = p;
            }
        }
        out.push(a);
    }
    out
}

/// Write `m` as Kata with one tolerance.
pub fn write(m: &Motion, within: f64) -> (String, usize) {
    let body = &m.body;
    let n = body.bones.len();
    let reach = body.reach();
    let mut out = body_lines(body);
    let _ = writeln!(out, "length {}", short(m.length(), 4));
    if m.looped {
        out.push_str("loop\n");
    }
    let mut count = 0;
    let time = |t: f64| short(t, 4);
    // The hips' path, from the standing place.
    let stand = body.bones[0].at;
    let path: Vec<DVec3> = m.root.iter().map(|p| *p - stand).collect();
    let fine = if within <= 0.0025 { 4 } else { 3 };
    let ten = 10f64.powi(fine as i32);
    let mm = |v: DVec3| (v * ten).round() / ten;
    let keys = fit(&path, m.fps, (within * 0.6).max(0.0006), 5.0, mm);
    count += keys.len();
    let _ = write!(out, "path");
    for k in &keys {
        let _ = write!(out, " {}:{}", time(k.t), three(k.v, fine));
    }
    out.push('\n');
    let digits = if within <= 0.0025 {
        2
    } else if within <= 0.035 {
        1
    } else {
        0
    };
    let d = digits as usize;
    for i in 0..n {
        let q: Vec<DQuat> = (0..m.frames()).map(|f| m.turns[f * n + i]).collect();
        let tol = (within / reach[i].max(0.05)).clamp(0.0012, 0.35);
        let name = &body.bones[i].name;
        let grid = 10f64.powi(digits);
        let round = |v: DVec3| (v * grid).round() / grid;
        let snap = |q: DQuat| crate::body::turn(name, round(numbers(name, q)));
        let keys: Vec<Key<DQuat>> = fit(&q, m.fps, tol, 2.4, snap);
        if keys.iter().all(|k| log(k.v).length() < 0.001) {
            continue;
        }
        count += keys.len();
        let _ = write!(out, "track {name}");
        if i == 0 {
            let all = facings(&q);
            for k in &keys {
                let f = (k.t * m.fps).round() as usize;
                let turn = (all[f.min(all.len() - 1)] * grid).round() / grid;
                let rest = DQuat::from_rotation_y(turn.to_radians()) * q[f.min(q.len() - 1)];
                let v = round(numbers(name, rest));
                let _ = write!(
                    out,
                    " {}:{},{},{},{}",
                    time(k.t),
                    short(v.x, d),
                    short(v.y, d),
                    short(v.z, d),
                    short(turn, d)
                );
            }
        } else {
            for k in &keys {
                let _ = write!(out, " {}:{}", time(k.t), three(round(numbers(name, k.v)), d));
            }
        }
        out.push('\n');
    }
    (out, count)
}

/// Write a recording as Kata, play it back, measure it, and go finer
/// until it is close enough.
pub fn match_motion(m: &Motion, o: &MatchOptions) -> Result<Matched, String> {
    let mut within = o.within;
    let mut best: Option<Matched> = None;
    for _ in 0..3 {
        let (source, keys) = write(m, within);
        let kata = lang::parse(&source).map_err(|e| format!("line {}: {}", e[0].line, e[0].message))?;
        let copy = kata.motion(m.fps);
        let comparison = compare(m, &copy);
        let score = comparison.similarity;
        if best.as_ref().is_none_or(|b| score > b.comparison.similarity) {
            best = Some(Matched {
                source,
                comparison,
                keys,
                within,
            });
        }
        if score >= o.aim {
            break;
        }
        within *= 0.5;
    }
    best.ok_or_else(|| "nothing to match".into())
}
