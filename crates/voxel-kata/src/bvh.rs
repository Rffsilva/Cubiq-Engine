//! BVH, the common file format of motion capture: read into a [`Motion`],
//! and written for other programs.

use glam::{DQuat, DVec3};

use crate::body::{Body, Bone, log};
use crate::lang::arc;
use crate::motion::Motion;

struct Joint {
    name: String,
    parent: Option<usize>,
    offset: DVec3,
    channels: Vec<u8>,
    end: Option<DVec3>,
}

/// Names other programs use, to ours. (Part of the name, ours); the first
/// that fits wins.
const NAMES: &[(&str, &str)] = &[
    ("leftupleg", "leg_l"),
    ("rightupleg", "leg_r"),
    ("leftthigh", "leg_l"),
    ("rightthigh", "leg_r"),
    ("leftupperleg", "leg_l"),
    ("rightupperleg", "leg_r"),
    ("leftlowerleg", "knee_l"),
    ("rightlowerleg", "knee_r"),
    ("lefthip", "leg_l"),
    ("righthip", "leg_r"),
    ("leftknee", "knee_l"),
    ("rightknee", "knee_r"),
    ("leftankle", "foot_l"),
    ("rightankle", "foot_r"),
    ("leftcollar", "collar_l"),
    ("rightcollar", "collar_r"),
    ("leftelbow", "elbow_l"),
    ("rightelbow", "elbow_r"),
    ("leftwrist", "hand_l"),
    ("rightwrist", "hand_r"),
    ("leftleg", "knee_l"),
    ("rightleg", "knee_r"),
    ("leftshin", "knee_l"),
    ("rightshin", "knee_r"),
    ("lefttoe", "toe_l"),
    ("righttoe", "toe_r"),
    ("leftfoot", "foot_l"),
    ("rightfoot", "foot_r"),
    ("leftforearm", "elbow_l"),
    ("rightforearm", "elbow_r"),
    ("leftlowerarm", "elbow_l"),
    ("rightlowerarm", "elbow_r"),
    ("leftshoulder", "collar_l"),
    ("rightshoulder", "collar_r"),
    ("leftupperarm", "arm_l"),
    ("rightupperarm", "arm_r"),
    ("leftarm", "arm_l"),
    ("rightarm", "arm_r"),
    ("lefthand", "hand_l"),
    ("righthand", "hand_r"),
];

/// Our name for a joint, or none. With `collars` in the file its shoulders
/// are where the arms begin.
fn known(raw: &str, taken: &[String], collars: bool) -> Option<String> {
    let n: String = raw
        .rsplit(':')
        .next()
        .unwrap_or(raw)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase();
    let n = match (n.strip_suffix('l'), n.strip_suffix('r')) {
        // UpperArm_L, Hand_R: the side at the end.
        _ if n.contains("left") || n.contains("right") => n.clone(),
        (Some(a), _) if raw.ends_with("_L") || raw.ends_with("_l") => format!("left{a}"),
        (_, Some(a)) if raw.ends_with("_R") || raw.ends_with("_r") => format!("right{a}"),
        _ => n.clone(),
    };
    if ["index", "thumb", "middle", "ring", "pinky", "finger"]
        .iter()
        .any(|f| n.contains(f))
    {
        return None;
    }
    let n = if collars { n.replace("shoulder", "arm") } else { n };
    if let Some((_, ours)) = NAMES.iter().find(|(k, _)| n.starts_with(k)) {
        return (!taken.iter().any(|t| t == ours)).then(|| ours.to_string());
    }
    for (keys, ours) in [
        (&["head"][..], "head"),
        (&["neck"][..], "neck"),
        (&["spine", "chest", "back", "torso", "abdomen"][..], "spine"),
        (&["tail"][..], "tail"),
    ] {
        if keys.iter().any(|k| n.contains(k)) {
            let mut name = ours.to_string();
            let mut i = 2;
            while taken.contains(&name) {
                name = format!("{ours}{i}");
                i += 1;
            }
            return Some(name);
        }
    }
    None
}

/// How a file's skeleton is read.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Metres per file unit; none: guessed so the body is a sensible size.
    pub scale: Option<f64>,
    /// How many frames to skip at the start (a T-pose).
    pub skip: usize,
    /// Keep at most this many frames a second (whole steps only).
    pub max_fps: Option<f64>,
    /// The true frame rate, when the file's is wrong (it happens: some
    /// recordings made at 60 say 120).
    pub fps: Option<f64>,
}

pub fn read(text: &str, o: &Options) -> Result<Motion, String> {
    let mut joints: Vec<Joint> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut in_end = false;
    let mut lines = text.lines();
    let mut order = 0usize;
    let nums = |s: &[&str]| -> Result<Vec<f64>, String> {
        s.iter()
            .map(|x| x.parse::<f64>().map_err(|_| format!("'{x}' is not a number")))
            .collect()
    };
    for line in lines.by_ref() {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.first().copied() {
            Some("ROOT" | "JOINT") => joints.push(Joint {
                name: w.get(1..).map(|x| x.join("_")).unwrap_or_default(),
                parent: stack.last().copied(),
                offset: DVec3::ZERO,
                channels: Vec::new(),
                end: None,
            }),
            Some("End") => in_end = true,
            Some("{") if !in_end => stack.push(joints.len().checked_sub(1).ok_or("a brace before any joint")?),
            Some("}") => {
                if in_end {
                    in_end = false;
                } else {
                    stack.pop();
                }
            }
            Some("OFFSET") => {
                let v = nums(w.get(1..4).ok_or("OFFSET needs three numbers")?)?;
                let v = DVec3::new(v[0], v[1], v[2]);
                let i = *stack.last().ok_or("OFFSET outside a joint")?;
                if in_end {
                    joints[i].end = Some(v);
                } else {
                    joints[i].offset = v;
                }
            }
            Some("CHANNELS") => {
                let i = *stack.last().ok_or("CHANNELS outside a joint")?;
                for c in w.iter().skip(2) {
                    joints[i].channels.push(match c.to_lowercase().as_str() {
                        "xposition" => 0,
                        "yposition" => 1,
                        "zposition" => 2,
                        "xrotation" => 3,
                        "yrotation" => 4,
                        "zrotation" => 5,
                        _ => return Err(format!("unknown channel '{c}'")),
                    });
                    order += 1;
                }
            }
            Some("MOTION") => break,
            _ => {}
        }
        if joints.len() > 400 {
            return Err("over 400 joints".into());
        }
    }
    if joints.is_empty() || order == 0 {
        return Err("this is not a BVH file: no joints found".into());
    }
    let mut dt = 1.0 / 30.0;
    let mut frames: Vec<Vec<f64>> = Vec::new();
    let mut seen = 0usize;
    let mut step = 1usize;
    for line in lines {
        let l = line.trim();
        if l.is_empty() || l.starts_with("Frames") {
            continue;
        }
        if let Some(t) = l.strip_prefix("Frame Time:") {
            dt = t.trim().parse().map_err(|_| "bad Frame Time")?;
            if !(1e-4..=1.0).contains(&dt) {
                return Err(format!("frame time {dt} is out of range"));
            }
            if let Some(f) = o.fps.filter(|f| *f > 0.0) {
                dt = 1.0 / f;
            }
            if let Some(m) = o.max_fps {
                step = ((1.0 / dt / m).round() as usize).max(1);
            }
            continue;
        }
        let i = seen;
        seen += 1;
        if i < o.skip || !(i - o.skip).is_multiple_of(step) {
            continue;
        }
        let v = nums(&l.split_whitespace().collect::<Vec<_>>())?;
        if v.len() < order || v.iter().any(|x| !x.is_finite()) {
            return Err(format!("frame {i} has {} numbers, needs {order}", v.len()));
        }
        frames.push(v);
    }
    if frames.is_empty() {
        return Err("the file has no frames".into());
    }
    build(&joints, &frames, 1.0 / (dt * step as f64), o)
}

/// BVH faces +z with +x its left; ours faces +x with +z its right.
fn axes() -> DQuat {
    DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)
}

fn build(joints: &[Joint], frames: &[Vec<f64>], fps: f64, o: &Options) -> Result<Motion, String> {
    let n = joints.len();
    let g = axes();
    // Local turns and positions per frame, in the file's axes.
    let decode = |v: &[f64]| -> Vec<(DQuat, DVec3)> {
        let mut c = 0;
        joints
            .iter()
            .map(|j| {
                let mut p = DVec3::ZERO;
                let mut moved = false;
                let mut q = DQuat::IDENTITY;
                for k in &j.channels {
                    let x = v[c];
                    c += 1;
                    match k {
                        0..=2 => {
                            p[*k as usize] = x;
                            moved = true;
                        }
                        3 => q *= DQuat::from_rotation_x(x.to_radians()),
                        4 => q *= DQuat::from_rotation_y(x.to_radians()),
                        _ => q *= DQuat::from_rotation_z(x.to_radians()),
                    }
                }
                (q, if moved && j.parent.is_none() { p } else { j.offset })
            })
            .collect()
    };
    // Names, then which joints to keep.
    let mut names: Vec<String> = Vec::with_capacity(n);
    let mut keep = vec![true; n];
    let first_child = |i: usize| joints.iter().position(|j| j.parent == Some(i));
    // A file with Kata's own bone names (as [`write`] makes): elsewhere a
    // "left leg" is often the shin.
    let own = ["leg_l", "knee_l", "foot_l"].iter().all(|n| joints.iter().any(|j| j.name == *n));
    let collars = joints.iter().any(|j| j.name.to_lowercase().contains("collar"));
    for (i, j) in joints.iter().enumerate() {
        if i == 0 {
            names.push("hips".into());
            continue;
        }
        let name = if own {
            Some(j.name.clone())
        } else {
            known(&j.name, &names, collars)
        };
        // Empty joints (CMU's hip joints) and fingers carry no shape.
        let lower = j.name.to_lowercase();
        let finger = ["index", "thumb", "middle", "ring", "pinky", "finger"]
            .iter()
            .any(|f| lower.contains(f));
        if finger || (name.is_none() && first_child(i).is_none() && j.end.is_none_or(|e| e.length() < 1e-9)) {
            keep[i] = false;
        }
        names.push(name.unwrap_or_else(|| {
            let mut n: String = j
                .name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                .collect();
            while names.contains(&n) {
                n.push('x');
            }
            n
        }));
        if j.parent.is_some_and(|p| !keep[p]) {
            keep[i] = false;
        }
    }
    let human = [
        "leg_l", "leg_r", "knee_l", "knee_r", "foot_l", "foot_r", "arm_l", "arm_r", "elbow_l", "elbow_r", "hand_l", "hand_r", "head",
    ]
    .iter()
    .all(|w| names.iter().any(|n| n == w))
        && {
            // Upright: a dog has the same bones lying down.
            let to = |name: &str| {
                let mut at = DVec3::ZERO;
                let mut i = names.iter().position(|x| x == name).unwrap_or(0);
                while let Some(p) = joints[i].parent {
                    at += joints[i].offset;
                    i = p;
                }
                at
            };
            let h = to("head");
            h.y > 2.0 * h.x.hypot(h.z)
        };
    if human && !own {
        // The last trunk bone before the neck is the chest.
        if let Some(c) = names
            .iter()
            .enumerate()
            .filter(|(i, n)| crate::body::stem(n) == "spine" && keep[*i])
            .map(|(i, _)| i)
            .next_back()
            .filter(|_| names.iter().filter(|n| crate::body::stem(n) == "spine").count() > 1)
        {
            names[c] = "chest".into();
        }
    }
    // A hand ends at the tip of its longest dropped finger (not the thumb).
    let fingertip = |i: usize| -> Option<DVec3> {
        let mut best: Option<DVec3> = None;
        let mut todo: Vec<(usize, DVec3)> = vec![(i, DVec3::ZERO)];
        while let Some((k, at)) = todo.pop() {
            let mut take = |v: DVec3| {
                if v.length() > best.map_or(1e-6, |b| b.length()) {
                    best = Some(v);
                }
            };
            if k != i {
                take(at + joints[k].end.unwrap_or(DVec3::ZERO));
            }
            for (c, j) in joints.iter().enumerate().filter(|(_, j)| j.parent == Some(k)) {
                if !keep[c] && !j.name.to_lowercase().contains("thumb") {
                    todo.push((c, at + j.offset));
                }
            }
        }
        best
    };
    let ends: Vec<Option<DVec3>> = (0..n)
        .map(|i| {
            let kept = joints.iter().enumerate().any(|(k, j)| j.parent == Some(i) && keep[k]);
            if kept {
                None
            } else {
                joints[i].end.filter(|e| e.length() > 1e-9).or_else(|| fingertip(i))
            }
        })
        .collect();
    // Where each bone points in the file's zero pose, and the turn that
    // takes our rest pose (arms hanging) there.
    let ours = Body::human(1.75);
    let target = |i: usize| -> DVec3 {
        let main = joints
            .iter()
            .enumerate()
            .filter(|(k, j)| j.parent == Some(i) && keep[*k])
            .map(|(_, j)| j.offset)
            .max_by(|a, b| a.length().total_cmp(&b.length()));
        g * main.or(ends[i]).unwrap_or(DVec3::ZERO)
    };
    let mut align: Vec<DQuat> = (0..n)
        .map(|i| {
            if !human {
                return DQuat::IDENTITY;
            }
            let Some(b) = ours.index(&names[i]) else { return DQuat::IDENTITY };
            let straight = matches!(crate::body::stem(&names[i]), "arm" | "elbow" | "hand" | "leg" | "knee");
            let t = target(i);
            if !straight || t.length() < 1e-9 {
                return DQuat::IDENTITY;
            }
            let rest = ours.bones[b]
                .tip
                .or_else(|| ours.children(b).next().map(|c| ours.bones[c].at))
                .unwrap_or(DVec3::NEG_Y);
            arc(rest, t, DVec3::X)
        })
        .collect();
    // Elbows and knees fold about one axis: twist the limb's rest so that
    // axis is ours, and a fold is one number.
    if human {
        for (hinge, sign) in [("elbow_l", 1.0), ("elbow_r", 1.0), ("knee_l", -1.0), ("knee_r", -1.0)] {
            let Some(i) = names.iter().position(|x| x == hinge) else { continue };
            let Some(p) = joints[i].parent else { continue };
            let mut axis = DVec3::ZERO;
            for v in frames.iter().step_by((frames.len() / 400).max(1)) {
                let q = align[p].inverse() * (g * decode(v)[i].0 * g.inverse()) * align[i];
                let r = log(q) * sign;
                // Only the part across the bone counts.
                let r = DVec3::new(r.x, 0.0, r.z);
                axis += if r.dot(axis) < 0.0 && r.length() < 0.3 { DVec3::ZERO } else { r };
            }
            if axis.length() > 1e-3 {
                let t = arc(DVec3::Z, axis.normalize(), DVec3::Y);
                for (k, a) in align.iter_mut().enumerate() {
                    if k == p || k == i || (joints[k].parent == Some(i) && names[k].starts_with("hand")) {
                        *a = (*a * t).normalize();
                    }
                }
            }
        }
    }
    // Metres: a person's hips are about 0.9 m up.
    let zero = {
        let mut at = vec![DVec3::ZERO; n];
        for i in 1..n {
            at[i] = joints[i].parent.map_or(DVec3::ZERO, |p| at[p]) + joints[i].offset;
        }
        at
    };
    let scale = o.scale.unwrap_or_else(|| {
        if own {
            0.01
        } else if human {
            let l = |n: &str| names.iter().position(|x| x == n).map_or(0.0, |i| joints[i].offset.length());
            let leg = (l("knee_l") + l("foot_l") + l("knee_r") + l("foot_r")) / 2.0;
            if leg > 1e-6 { 0.84 / leg } else { 1.0 }
        } else {
            let lo = zero.iter().map(|p| p.y).fold(f64::MAX, f64::min);
            let hi = zero.iter().map(|p| p.y).fold(f64::MIN, f64::max);
            if hi - lo > 1e-6 { 0.8 / (hi - lo) } else { 1.0 }
        }
    });
    let index: Vec<Option<usize>> = {
        let mut k = 0;
        keep.iter()
            .map(|&x| {
                x.then(|| {
                    k += 1;
                    k - 1
                })
            })
            .collect()
    };
    let mut bones = Vec::new();
    for i in (0..n).filter(|&i| keep[i]) {
        let parent = joints[i].parent;
        let inv = parent.map_or(DQuat::IDENTITY, |p| align[p].inverse());
        let tip = ends[i];
        bones.push(Bone {
            name: names[i].clone(),
            parent: parent.and_then(|p| index[p]),
            at: inv * (g * joints[i].offset) * scale,
            tip: tip.map(|t| align[i].inverse() * (g * t) * scale),
        });
    }
    let mut body = Body {
        kind: if human { "human" } else { "custom" }.into(),
        bones,
        held: Vec::new(),
    };
    body.bones[0].at = DVec3::ZERO;
    let low = {
        let r = body.rest();
        body.bones
            .iter()
            .zip(&r)
            .map(|(b, p)| p.y.min((*p + b.tip.unwrap_or(DVec3::ZERO)).y))
            .fold(0.0, f64::min)
    };
    body.bones[0].at = DVec3::new(0.0, -low, 0.0);
    let mut m = Motion {
        body,
        fps,
        root: Vec::with_capacity(frames.len()),
        turns: Vec::with_capacity(frames.len() * n),
        looped: false,
    };
    let mut prev: Vec<DQuat> = Vec::new();
    for v in frames {
        let l = decode(v);
        m.root.push(g * l[0].1 * scale);
        let start = m.turns.len();
        for i in (0..n).filter(|&i| keep[i]) {
            // In the world ours = file * align, so between joints:
            let pa = joints[i].parent.map_or(DQuat::IDENTITY, |p| align[p]);
            let q = pa.inverse() * (g * l[i].0 * g.inverse()) * align[i];
            m.turns.push(q.normalize());
        }
        if !prev.is_empty() {
            for (q, p) in m.turns[start..].iter_mut().zip(&prev) {
                if q.dot(*p) < 0.0 {
                    *q = -*q;
                }
            }
        }
        prev = m.turns[start..].to_vec();
    }
    Ok(m)
}

/// Write a movement as BVH (centimetres).
pub fn write(m: &Motion) -> String {
    use std::fmt::Write;
    let g = axes().inverse();
    let body = &m.body;
    let mut out = String::from("HIERARCHY\n");
    let mut order = Vec::new();
    fn joint(out: &mut String, order: &mut Vec<usize>, body: &Body, g: DQuat, i: usize, depth: usize) {
        let pad = "  ".repeat(depth);
        let b = &body.bones[i];
        let o = if depth == 0 { DVec3::ZERO } else { g * b.at * 100.0 };
        order.push(i);
        let _ = writeln!(out, "{pad}{} {}", if depth == 0 { "ROOT" } else { "JOINT" }, b.name);
        let _ = writeln!(out, "{pad}{{\n{pad}  OFFSET {:.5} {:.5} {:.5}", o.x, o.y, o.z);
        let pos = if depth == 0 { "6 Xposition Yposition Zposition " } else { "3 " };
        let _ = writeln!(out, "{pad}  CHANNELS {pos}Zrotation Yrotation Xrotation");
        let kids: Vec<usize> = body.children(i).collect();
        for k in &kids {
            joint(out, order, body, g, *k, depth + 1);
        }
        if kids.is_empty() {
            let t = g * b.tip.unwrap_or(DVec3::ZERO) * 100.0;
            let _ = writeln!(
                out,
                "{pad}  End Site\n{pad}  {{\n{pad}    OFFSET {:.5} {:.5} {:.5}\n{pad}  }}",
                t.x, t.y, t.z
            );
        }
        let _ = writeln!(out, "{pad}}}");
    }
    joint(&mut out, &mut order, body, g, 0, 0);
    let _ = writeln!(out, "MOTION\nFrames: {}\nFrame Time: {:.7}", m.frames(), 1.0 / m.fps);
    for f in 0..m.frames() {
        let r = g * m.root[f] * 100.0;
        let _ = write!(out, "{:.4} {:.4} {:.4}", r.x, r.y, r.z);
        for &i in &order {
            let q = g * m.turns_of(f)[i] * g.inverse();
            let (z, y, x) = q.to_euler(glam::EulerRot::ZYX);
            let _ = write!(out, " {:.4} {:.4} {:.4}", z.to_degrees(), y.to_degrees(), x.to_degrees());
        }
        out.push('\n');
    }
    out
}

/// The largest turn any joint makes between two frames (degrees): over
/// about 60 means the recording has a flip in it.
pub fn worst_step(m: &Motion) -> f64 {
    let n = m.body.bones.len();
    (n..m.turns.len())
        .map(|i| log(m.turns[i - n].inverse() * m.turns[i]).length().to_degrees())
        .fold(0.0, f64::max)
}
