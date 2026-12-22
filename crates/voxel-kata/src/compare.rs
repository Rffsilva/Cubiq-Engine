//! How alike two movements are, 0 to 100, on twelve measures used in
//! motion research. The first movement is the reference.

use glam::DVec3;
use schemars::JsonSchema;
use serde::Serialize;

use crate::body::{Side, log, side, stem};
use crate::motion::{Motion, Placed, heading};

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Measure {
    pub name: String,
    /// What it is, in words.
    pub what: String,
    /// The difference, in `unit`.
    pub error: f64,
    pub unit: String,
    /// 0 to 100.
    pub score: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Comparison {
    /// 0 to 100 over all measures.
    pub similarity: f64,
    /// The weakest measures, in words.
    pub weakest: String,
    pub measures: Vec<Measure>,
}

/// Points of a body followed over time.
pub(crate) struct Paths {
    /// Per bone name, positions per frame.
    pub names: Vec<String>,
    pub at: Vec<Vec<DVec3>>,
    /// Ends of hands, toes and head.
    pub ends: Vec<Vec<DVec3>>,
    pub end_names: Vec<String>,
}

pub(crate) fn paths(m: &Motion, placed: &[Placed]) -> Paths {
    let n = m.body.bones.len();
    let leaf: Vec<usize> = (0..n).filter(|&i| m.body.children(i).next().is_none()).collect();
    Paths {
        names: m.body.bones.iter().map(|b| b.name.clone()).collect(),
        at: (0..n).map(|i| placed.iter().map(|p| p.at[i]).collect()).collect(),
        ends: leaf.iter().map(|&i| placed.iter().map(|p| p.end(&m.body, i)).collect()).collect(),
        end_names: leaf.iter().map(|&i| m.body.bones[i].name.clone()).collect(),
    }
}

/// Central-difference speed vectors.
pub(crate) fn rate(p: &[DVec3], fps: f64) -> Vec<DVec3> {
    let n = p.len();
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n - 1));
            if b == a {
                DVec3::ZERO
            } else {
                (p[b] - p[a]) * fps / (b - a) as f64
            }
        })
        .collect()
}

/// A moving average over `w` seconds: recordings shake by a millimetre or
/// two, which would swamp speed changes.
pub(crate) fn smooth(p: &[DVec3], fps: f64, w: f64) -> Vec<DVec3> {
    let h = (w * fps / 2.0).round() as usize;
    if h == 0 {
        return p.to_vec();
    }
    (0..p.len())
        .map(|i| {
            let r = h.min(i).min(p.len() - 1 - i);
            let s = &p[i - r..=i + r];
            s.iter().copied().sum::<DVec3>() / s.len() as f64
        })
        .collect()
}

/// Frames each foot is on the ground: low and slow.
pub(crate) fn contacts(m: &Motion, placed: &[Placed]) -> Vec<(usize, Vec<bool>)> {
    let h = m.body.height();
    m.body
        .feet()
        .into_iter()
        .map(|i| {
            let a: Vec<DVec3> = placed.iter().map(|p| p.at[i]).collect();
            let b: Vec<DVec3> = placed.iter().map(|p| p.end(&m.body, i)).collect();
            let v = rate(&smooth(&a, m.fps, 0.05), m.fps);
            let on = (0..a.len())
                .map(|f| a[f].y.min(b[f].y) < 0.035 * h && v[f].length() < 0.4 * h)
                .collect();
            (i, on)
        })
        .collect()
}

/// Times of the speed peaks of the hands and feet: the hits.
pub(crate) fn hits(p: &[DVec3], fps: f64, over: f64) -> Vec<f64> {
    let v: Vec<f64> = rate(&smooth(p, fps, 0.08), fps).iter().map(|v| v.length()).collect();
    let top = v.iter().copied().fold(0.0, f64::max);
    let min = over.max(top * 0.35);
    let gap = (0.12 * fps) as usize;
    let mut out: Vec<usize> = Vec::new();
    for i in 1..v.len().saturating_sub(1) {
        if v[i] >= min && v[i] >= v[i - 1] && v[i] > v[i + 1] {
            match out.last() {
                Some(&l) if i - l < gap => {
                    if v[i] > v[l] {
                        *out.last_mut().unwrap() = i;
                    }
                }
                _ => out.push(i),
            }
        }
    }
    out.into_iter().map(|i| i as f64 / fps).collect()
}

fn mean(x: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut n) = (0.0, 0usize);
    for v in x {
        s += v;
        n += 1;
    }
    if n == 0 { 0.0 } else { s / n as f64 }
}

fn f1(a: &[f64], b: &[f64], tol: f64) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut used = vec![false; b.len()];
    let mut hit = 0;
    for x in a {
        if let Some(j) = (0..b.len())
            .filter(|&j| !used[j] && (b[j] - x).abs() <= tol)
            .min_by(|&i, &j| (b[i] - x).abs().total_cmp(&(b[j] - x).abs()))
        {
            used[j] = true;
            hit += 1;
        }
    }
    2.0 * hit as f64 / (a.len() + b.len()) as f64
}

/// Compare `b` with the reference `a`. Bodies may differ: bones are paired
/// by name, and sizes are scaled to the reference.
pub fn compare(a: &Motion, b: &Motion) -> Comparison {
    let b = &b.resampled(a.fps);
    let frames = a.frames().min(b.frames());
    let (pa, pb) = (a.all_placed(), b.all_placed());
    let (xa, xb) = (paths(a, &pa), paths(b, &pb));
    let fps = a.fps;
    let size = a.body.height();
    let scale = size / b.body.height();
    let scale = if (scale - 1.0).abs() < 0.02 { 1.0 } else { scale };
    let pairs: Vec<(usize, usize)> = xa
        .names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((i, xb.names.iter().position(|m| m == n)?)))
        .collect();
    let ends: Vec<(usize, usize)> = xa
        .end_names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((i, xb.end_names.iter().position(|m| m == n)?)))
        .collect();
    // Millimetres on a body of 1.75 m, so a mouse and a giant read alike.
    let mm = 1000.0 * 1.75 / size;
    let mut out: Vec<Measure> = Vec::new();
    // Error at which each measure falls to about a third.
    let mut add = |name: &str, what: &str, error: f64, unit: &str, soft: f64| {
        out.push(Measure {
            name: name.into(),
            what: what.into(),
            error: (error * 1000.0).round() / 1000.0,
            unit: unit.into(),
            score: ((100.0 * (-(error / soft)).exp()) * 10.0).round() / 10.0,
        });
    };
    let d = |f: &dyn Fn(usize, usize, usize) -> f64| {
        mean(
            (0..frames)
                .flat_map(|k| pairs.iter().map(move |&(i, j)| (k, i, j)))
                .map(|(k, i, j)| f(k, i, j)),
        )
    };

    add(
        "position",
        "how far joints are from where they should be (MPJPE)",
        d(&|k, i, j| xa.at[i][k].distance(xb.at[j][k] * scale)) * mm,
        "mm",
        100.0,
    );
    add(
        "pose",
        "the same with the hips on top of each other: the shape of the body",
        d(&|k, i, j| (xa.at[i][k] - xa.at[0][k]).distance((xb.at[j][k] - xb.at[0][k]) * scale)) * mm,
        "mm",
        80.0,
    );
    add(
        "turns",
        "difference of joint angles",
        d(&|k, i, j| {
            let n = (a.body.bones.len(), b.body.bones.len());
            log(a.turns[k * n.0 + i].inverse() * b.turns[k * n.1 + j]).length().to_degrees()
        }),
        "degrees",
        15.0,
    );
    add(
        "hands_and_feet",
        "how far the ends of hands, feet and head are from where they should be",
        mean(
            (0..frames)
                .flat_map(|k| ends.iter().map(move |&(i, j)| (k, i, j)))
                .map(|(k, i, j)| xa.ends[i][k].distance(xb.ends[j][k] * scale)),
        ) * mm,
        "mm",
        120.0,
    );
    add(
        "path",
        "how far the hips are from their path",
        mean((0..frames).map(|k| xa.at[0][k].distance(xb.at[0][k] * scale))) * mm,
        "mm",
        100.0,
    );
    add(
        "facing",
        "difference in the way the body faces",
        mean((0..frames).filter_map(|k| {
            let (p, q) = (pa[k].rot[0], pb[k].rot[0]);
            let clear = |q: glam::DQuat| q.y * q.y + q.w * q.w > 0.1;
            (clear(p) && clear(q)).then(|| {
                let x = (heading(p) - heading(q)).to_degrees();
                (x - 360.0 * (x / 360.0).round()).abs()
            })
        })),
        "degrees",
        20.0,
    );
    // Speeds and accelerations, relative to how much the reference moves.
    let vel = |x: &[DVec3]| rate(&smooth(x, fps, 0.05), fps);
    let (mut dv, mut sv, mut da, mut sa, mut ja, mut jb) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for &(i, j) in &pairs {
        let (va, vb) = (vel(&xa.at[i][..frames]), vel(&xb.at[j][..frames]));
        let (aa, ab) = (rate(&va, fps), rate(&vb, fps));
        let (ka, kb) = (rate(&aa, fps), rate(&ab, fps));
        for k in 0..frames {
            dv += va[k].distance(vb[k] * scale);
            sv += va[k].length();
            da += aa[k].distance(ab[k] * scale);
            sa += aa[k].length();
            ja += ka[k].length_squared();
            jb += kb[k].length_squared() * scale * scale;
        }
    }
    let samples = (frames * pairs.len()).max(1) as f64;
    let floor = |per: f64| samples * per * size / 1.75;
    add(
        "speed",
        "difference of joint speeds, against how fast it moves (MPJVE)",
        100.0 * dv / (sv + floor(0.05)),
        "%",
        60.0,
    );
    add(
        "acceleration",
        "difference of accelerations, against the reference's",
        100.0 * da / (sa + floor(1.0)),
        "%",
        100.0,
    );
    let (ja, jb) = ((ja / samples).sqrt() + 5.0, (jb / samples).sqrt() + 5.0);
    add(
        "smoothness",
        "how much smoother or shakier it is (jerk ratio)",
        100.0 * (jb / ja).ln().abs(),
        "%",
        100.0,
    );
    // Feet on the ground.
    let (ca, cb) = (contacts(a, &pa), contacts(b, &pb));
    let (mut tp, mut miss) = (0.0, 0.0);
    for (i, on) in &ca {
        let Some((_, other)) = cb.iter().find(|(j, _)| a.body.bones[*i].name == b.body.bones[*j].name) else {
            continue;
        };
        for k in 0..frames {
            match (on[k], other[k]) {
                (true, true) => tp += 1.0,
                (true, false) | (false, true) => miss += 0.5,
                _ => {}
            }
        }
    }
    let cf = if tp + miss == 0.0 { 1.0 } else { tp / (tp + miss) };
    add(
        "foot_contacts",
        "moments the feet are on the ground (F-measure)",
        100.0 * (1.0 - cf),
        "% missed",
        50.0,
    );
    // Hits: the peaks of speed of hands and feet.
    let limbs: Vec<(usize, usize)> = ends
        .iter()
        .copied()
        .filter(|&(i, _)| side(&xa.end_names[i]) != Side::Middle || stem(&xa.end_names[i]) == "head")
        .collect();
    let hf = mean(limbs.iter().map(|&(i, j)| {
        let over = 0.5 * size / 1.75;
        f1(
            &hits(&xa.ends[i][..frames], fps, over),
            &hits(&xb.ends[j][..frames], fps, over / scale),
            0.05,
        )
    }));
    let hf = if limbs.is_empty() { 1.0 } else { hf };
    add(
        "timing",
        "moments the hands and feet are fastest, within 50 ms (F-measure)",
        100.0 * (1.0 - hf),
        "% missed",
        50.0,
    );
    let (la, lb) = (a.length(), b.length());
    add(
        "length",
        "difference of length",
        100.0 * (la - lb).abs() / la.max(1.0 / fps),
        "%",
        25.0,
    );

    let similarity = mean(out.iter().map(|m| m.score));
    let mut low: Vec<&Measure> = out.iter().filter(|m| m.score < 90.0).collect();
    low.sort_by(|a, b| a.score.total_cmp(&b.score));
    let weakest = if low.is_empty() {
        "all measures are close".into()
    } else {
        low.iter()
            .take(3)
            .map(|m| format!("{} ({} {} off)", m.name, m.error, m.unit))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Comparison {
        similarity: (similarity * 10.0).round() / 10.0,
        weakest,
        measures: out,
    }
}
