//! How alike two movements are, 0 to 100, on twelve measures used in
//! motion research. The first movement is the reference.

use glam::DVec3;
use schemars::JsonSchema;
use serde::Serialize;

use crate::body::{Body, Side, log, side, stem};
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
    /// What a body standing still would score against the original: a copy
    /// is worth what it scores above that. Left out for close copies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing_still: Option<f64>,
    /// What was taken out before measuring (start place and direction, a
    /// start a little early or late, another build), or joints missing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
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
/// by name. A close copy is measured as it is. Anything else (another
/// person, a movement written by hand) is first given the build of `a`, and
/// started where, when and in the direction it fits best, so the movement is
/// measured and not the skeleton or the cut.
pub fn compare(a: &Motion, b: &Motion) -> Comparison {
    let b = &b.resampled(a.fps);
    let shared = a.body.bones.iter().filter(|x| b.body.index(&x.name).is_some()).count();
    let lengths = (a.length(), b.length());
    let few = if shared * 2 < a.body.bones.len().min(b.body.bones.len()) {
        format!(
            "only {shared} joints have the same names on both bodies (of {} and {}): the score says little",
            a.body.bones.len(),
            b.body.bones.len()
        )
    } else {
        String::new()
    };
    let direct = measure(a, b, lengths);
    if direct.similarity >= 90.0 || a.frames() < 4 || b.frames() < 4 {
        return Comparison { note: few, ..direct };
    }
    let mut notes: Vec<String> = Vec::new();
    let same_build = built_alike(&a.body, &b.body);
    let built = if same_build { b.clone() } else { rebuilt(a, b) };
    let (x, y, shift, turn) = fitted(a, &built);
    let best = measure(&x, &y, lengths);
    let mut best = if best.similarity > direct.similarity {
        if !same_build {
            notes.push("the second movement was put on the first one's skeleton".into());
        }
        if shift != 0 {
            let t = shift as f64 / a.fps;
            notes.push(format!(
                "the second starts {:.2} s {}",
                t.abs(),
                if t > 0.0 {
                    "earlier in the move, cut to fit"
                } else {
                    "later in the move, cut to fit"
                }
            ));
        }
        if turn.abs() > 3.0 {
            notes.push(format!("turned by {turn:.0} degrees to fit"));
        }
        best
    } else {
        direct
    };
    // The first pose of the original, held.
    let mut still = a.clone();
    let n = a.body.bones.len();
    for f in 1..still.frames() {
        still.root[f] = still.root[0];
        still.turns.copy_within(0..n, f * n);
    }
    best.standing_still = Some(measure(a, &still, (lengths.0, lengths.0)).similarity);
    if !few.is_empty() {
        notes.push(few);
    }
    best.note = notes.join("; ");
    best
}

/// The same bones in the same places, sizes aside.
fn built_alike(a: &Body, b: &Body) -> bool {
    let k = a.height() / b.height();
    a.bones.iter().all(|x| {
        b.index(&x.name)
            .is_none_or(|j| x.at.distance(b.bones[j].at * k) < 0.012 * a.height())
    })
}

/// `b` as the body of `a` would do it: the same turns of every joint.
fn rebuilt(a: &Motion, b: &Motion) -> Motion {
    let map: Vec<Option<usize>> = a.body.bones.iter().map(|x| b.body.index(&x.name)).collect();
    let n = b.body.bones.len();
    let k = a.body.bones[0].at.y / b.body.bones[0].at.y.max(1e-6);
    // Joints `b` does not have are not to be measured.
    let mut body = a.body.clone();
    for (x, j) in body.bones.iter_mut().zip(&map).skip(1) {
        if j.is_none() {
            x.name = format!("({})", x.name);
        }
    }
    Motion {
        body,
        fps: b.fps,
        root: b.root.iter().map(|p| *p * k).collect(),
        turns: (0..b.frames())
            .flat_map(|f| map.iter().enumerate().map(move |(i, j)| (f, if i == 0 { Some(0) } else { *j })))
            .map(|(f, j)| j.map_or(glam::DQuat::IDENTITY, |j| b.turns[f * n + j]))
            .collect(),
        looped: b.looped,
    }
}

/// `a` and `b` cut to the start that fits best (within 0.3 s and a quarter
/// of the move), with `b` moved and turned on the floor to lie on `a`. Also
/// the frames shifted and the degrees turned.
fn fitted(a: &Motion, b: &Motion) -> (Motion, Motion, isize, f64) {
    let (pa, pb) = (a.all_placed(), b.all_placed());
    let pairs: Vec<(usize, usize)> = a
        .body
        .bones
        .iter()
        .enumerate()
        .filter_map(|(i, x)| Some((i, b.body.index(&x.name)?)))
        .collect();
    let k = a.body.height() / b.body.height();
    let short = pa.len().min(pb.len());
    let most = ((0.3 * a.fps) as usize).min(short / 4) as isize;
    // Turn, move and what is left between them for a start `s` frames on.
    let fit = |s: isize| -> (f64, DVec3, f64) {
        let (oa, ob) = (s.max(0) as usize, (-s).max(0) as usize);
        let frames = (pa.len() - oa).min(pb.len() - ob);
        let every = (frames / 60).max(1);
        let points: Vec<(DVec3, DVec3)> = (0..frames)
            .step_by(every)
            .flat_map(|f| pairs.iter().map(move |&(i, j)| (f, i, j)))
            .map(|(f, i, j)| (pa[oa + f].at[i], pb[ob + f].at[j] * k))
            .collect();
        let m = points.len().max(1) as f64;
        let (ca, cb) = points.iter().fold((DVec3::ZERO, DVec3::ZERO), |c, p| (c.0 + p.0, c.1 + p.1));
        let (ca, cb) = (ca / m, cb / m);
        let (mut c, mut d) = (0.0, 0.0);
        for (p, q) in &points {
            let (p, q) = (*p - ca, *q - cb);
            c += q.x * p.x + q.z * p.z;
            d += q.z * p.x - q.x * p.z;
        }
        let turn = d.atan2(c);
        let q = glam::DQuat::from_rotation_y(turn);
        let mut by = ca - q * cb;
        by.y = 0.0;
        (turn, by, points.iter().map(|(x, y)| x.distance(q * *y + by)).sum::<f64>() / m)
    };
    let step = ((0.03 * a.fps) as isize).max(1);
    let tries = (-most..=most).filter(|s| s % step == 0);
    let (shift, (turn, by, _)) = tries
        .map(|s| (s, fit(s)))
        .min_by(|x, y| (x.1.2 + 1e-6 * x.0.abs() as f64).total_cmp(&(y.1.2 + 1e-6 * y.0.abs() as f64)))
        .unwrap_or((0, (0.0, DVec3::ZERO, 0.0)));
    let (oa, ob) = (shift.max(0) as usize, (-shift).max(0) as usize);
    let (x, mut y) = (a.cut(oa, a.frames()), b.cut(ob, b.frames()));
    let q = glam::DQuat::from_rotation_y(turn);
    let n = y.body.bones.len();
    for f in 0..y.frames() {
        y.root[f] = q * y.root[f] + by / k;
        y.turns[f * n] = q * y.turns[f * n];
    }
    (x, y, shift, -turn.to_degrees())
}

fn measure(a: &Motion, b: &Motion, lengths: (f64, f64)) -> Comparison {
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
    let (la, lb) = lengths;
    add(
        "length",
        "difference of length",
        100.0 * (la - lb).abs() / la.max(1.0 / fps),
        "%",
        25.0,
    );

    // What cannot be measured is left out, not perfect.
    let nothing = |name: &str| match name {
        "pose" | "turns" => pairs.len() < 2,
        "hands_and_feet" => ends.is_empty(),
        "foot_contacts" => !ca.iter().any(|(i, _)| b.body.index(&a.body.bones[*i].name).is_some()),
        "timing" => limbs.is_empty(),
        _ => false,
    };
    out.retain(|m| !nothing(&m.name));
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
        standing_still: None,
        note: String::new(),
        measures: out,
    }
}
