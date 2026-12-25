//! From the joints seen in a flat video to a movement: where each joint is
//! in the picture, frame by frame, and out comes the body that looks like
//! that through the camera and moves as bodies move.
//!
//! A flat picture does not say how far away anything is, so every pose fits
//! several bodies. A small net that has seen many real recordings from all
//! sides (`depth`) says which is likely and how sure it is. Then all frames
//! are bent together until the joints lie on the picture, within what joints
//! do, moving as bodies move, with feet that hold the floor.

use glam::{DMat3, DQuat, DVec2, DVec3};
use serde_json::Value;

use crate::body::{Body, exp, log, numbers, stem, turn};
use crate::depth::{self, MARKS, Said, WINDOW};
use crate::motion::{Motion, Placed, heading, place};

/// One frame: what was seen, in the picture.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub t: f64,
    /// Which mark, where (pixels), and how sure (0-1).
    pub marks: Vec<(usize, DVec2, f64)>,
}

/// A point of the body people and programs mark in pictures.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub name: String,
    bone: usize,
    /// From the bone's joint, in its own turn.
    at: DVec3,
}

impl Mark {
    pub fn on(&self, p: &Placed) -> DVec3 {
        p.at[self.bone] + p.rot[self.bone] * self.at
    }
}

/// The camera: standing at a place, looking along +x when all is 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub t: f64,
    pub at: DVec3,
    /// Degrees: right +, up +, clockwise +.
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

impl Eye {
    fn turn(&self) -> DQuat {
        DQuat::from_rotation_y(-self.yaw.to_radians())
            * DQuat::from_rotation_z(self.pitch.to_radians())
            * DQuat::from_rotation_x(self.roll.to_radians())
    }
}

/// What someone who sees the picture adds: a joint is nearer to the camera
/// than another, or farther.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub from: f64,
    pub to: f64,
    joint: usize,
    than: usize,
    /// Metres farther; less than 0: nearer.
    by: f64,
}

/// Joints in a flat video, as read from JSON.
#[derive(Clone, Debug)]
pub struct Flat {
    pub size: DVec2,
    /// Up and down, degrees.
    pub fov: f64,
    /// None: found, and it stands still.
    pub camera: Option<Vec<Eye>>,
    /// Standing height of the person, metres.
    pub height: f64,
    /// Where the floor is, when known: with a camera that has a place.
    pub floor: Option<f64>,
    pub hints: Vec<Hint>,
    /// The time its first frame has in the file: here it is 0.
    pub first: f64,
    pub marks: Vec<Mark>,
    pub frames: Vec<Seen>,
    /// Joint names in the file that mean nothing here.
    pub unknown: Vec<String>,
}

/// What came out, and how far to trust it.
#[derive(Clone, Debug)]
pub struct Lifted {
    pub motion: Motion,
    /// How far the joints are from where they were seen, as metres at the
    /// body's distance: the middle one, and the worst frame with its time.
    pub off: f64,
    pub worst: (f64, f64),
    /// The camera used (its place is counted from the movement's origin).
    pub eye: Eye,
    /// Where a joint's distance from the camera is mostly a guess, the worst
    /// first.
    pub unsure: Vec<Unsure>,
}

/// The marks the net knows, in its order.
pub const LEARNED: [&str; MARKS] = [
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
    "nose",
    "mid_ear",
    "left_big_toe",
    "right_big_toe",
];

/// Recordings often have no top of the head: give the body one that fits
/// its legs, so that its height is right. The height.
pub fn crown(b: &mut Body) -> Option<f64> {
    let long = |n: &str| b.index(n).map(|i| b.bones[i].at.length());
    let h = (long("knee_l")? + long("foot_l")?) / 0.473;
    let i = b.index("head")?;
    let under = b.rest()[i].y - b.feet().iter().map(|&f| b.rest()[f].y).fold(f64::MAX, f64::min) + 0.013 * h;
    b.bones[i].tip = Some(DVec3::Y * (h - under).max(0.05 * h));
    Some(h)
}

/// A stretch (seconds) where nothing tells how far away a joint is.
#[derive(Clone, Debug)]
pub struct Unsure {
    pub joint: String,
    pub from: f64,
    pub to: f64,
    /// How far off it may be, metres.
    pub by: f64,
}

const COCO: &str = "nose left_eye right_eye left_ear right_ear left_shoulder right_shoulder left_elbow right_elbow left_wrist right_wrist left_hip right_hip left_knee right_knee left_ankle right_ankle";
const OPENPOSE: &str = "nose mid_shoulder right_shoulder right_elbow right_wrist left_shoulder left_elbow left_wrist mid_hip right_hip right_knee right_ankle left_hip left_knee left_ankle right_eye left_eye right_ear left_ear left_big_toe left_small_toe left_heel right_big_toe right_small_toe right_heel";
const MEDIAPIPE: &str = "nose left_eye_inner left_eye left_eye_outer right_eye_inner right_eye right_eye_outer left_ear right_ear mouth_left mouth_right left_shoulder right_shoulder left_elbow right_elbow left_wrist right_wrist left_pinky right_pinky left_index right_index left_thumb right_thumb left_hip right_hip left_knee right_knee left_ankle right_ankle left_heel right_heel left_foot_index right_foot_index";

/// The lists of joints pose programs write, by name.
fn list(name: &str) -> Option<Vec<String>> {
    let l = match name.to_lowercase().replace(['-', '_'], "").as_str() {
        "coco" | "coco17" | "yolo" | "movenet" => COCO,
        "openpose" | "body25" => OPENPOSE,
        "mediapipe" | "blazepose" => MEDIAPIPE,
        _ => return None,
    };
    Some(l.split(' ').map(str::to_string).collect())
}

/// The point on the body a name means: Kata's own bones, or the words of
/// pose programs.
pub fn mark(body: &Body, h: f64, raw: &str) -> Option<Mark> {
    let low = raw.to_lowercase().replace([' ', '-', '.'], "_");
    let made = |bone: &str, at: DVec3| {
        Some(Mark {
            name: low.clone(),
            bone: body.index(bone)?,
            at: at * h,
        })
    };
    if body.index(&low).is_some() {
        return made(&low, DVec3::ZERO);
    }
    let (word, s) = if let Some(w) = low.strip_prefix("left_").or(low.strip_suffix("_left")).or(low.strip_suffix("_l")) {
        (w, "_l")
    } else if let Some(w) = low.strip_prefix("right_").or(low.strip_suffix("_right")).or(low.strip_suffix("_r")) {
        (w, "_r")
    } else {
        (low.as_str(), "")
    };
    let out = match s {
        "_l" => -1.0,
        "_r" => 1.0,
        _ => 0.0,
    };
    let v = DVec3::new;
    if s.is_empty() {
        return match word {
            "nose" => made("head", v(0.062, 0.045, 0.0)),
            "head_top" | "top" => made("head", v(0.0, 0.115, 0.0)),
            "mid_ear" => made("head", v(0.005, 0.055, 0.0)),
            "mid_hip" | "midhip" | "pelvis" | "root" => made("hips", v(0.0, -0.01, 0.0)),
            "mid_shoulder" | "thorax" => made("chest", v(0.0, 0.125, 0.0)),
            _ => None,
        };
    }
    match word {
        "shoulder" => made(&format!("arm{s}"), DVec3::ZERO),
        "wrist" => made(&format!("hand{s}"), DVec3::ZERO),
        "fingers" | "index" | "fingertips" => made(&format!("hand{s}"), v(0.0, -0.09, 0.0)),
        "hip" => made(&format!("leg{s}"), DVec3::ZERO),
        "ankle" => made(&format!("foot{s}"), DVec3::ZERO),
        "heel" => made(&format!("foot{s}"), v(-0.022, -0.032, 0.0)),
        "big_toe" | "foot_index" | "toes" | "toe_tip" => made(&format!("toe{s}"), v(0.03, 0.0, 0.0)),
        "eye" => made("head", v(0.05, 0.062, 0.018 * out)),
        "ear" => made("head", v(0.005, 0.055, 0.042 * out)),
        "elbow" | "knee" | "hand" | "foot" | "arm" | "leg" | "collar" | "toe" => made(&format!("{word}{s}"), DVec3::ZERO),
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite() && x.abs() < 1e6)
}

fn numbers_of(v: &Value) -> Option<Vec<f64>> {
    v.as_array()?.iter().map(number).collect()
}

impl Flat {
    /// Read the JSON: see `LANGUAGE.md`, "From a flat video".
    pub fn read(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        Self::from_json(&v)
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let of = |k: &str| v.get(k).and_then(number);
        let size = v
            .get("size")
            .and_then(numbers_of)
            .filter(|s| s.len() == 2 && s[0] >= 1.0 && s[1] >= 1.0)
            .ok_or("size is the picture's width and height in pixels: \"size\": [1280, 720]")?;
        let height = of("height").unwrap_or(1.75);
        if !(0.3..=5.0).contains(&height) {
            return Err("height is how tall the person stands, 0.3 to 5 metres".into());
        }
        let fps = of("fps").unwrap_or(30.0);
        if !(0.5..=1000.0).contains(&fps) {
            return Err("fps is 0.5 to 1000".into());
        }
        let body = Body::human(height);
        let names: Option<Vec<String>> = match v.get("joints") {
            Some(Value::String(s)) => Some(list(s).ok_or(format!(
                "joints '{s}': the lists known by name are coco, openpose and mediapipe; else give the names in order"
            ))?),
            Some(Value::Array(a)) => Some(a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()),
            _ => None,
        };
        let mut out = Flat {
            size: DVec2::new(size[0], size[1]),
            fov: of("fov").unwrap_or(45.0),
            camera: None,
            height,
            floor: of("floor"),
            hints: Vec::new(),
            first: 0.0,
            marks: Vec::new(),
            frames: Vec::new(),
            unknown: Vec::new(),
        };
        if !(5.0..=150.0).contains(&out.fov) {
            return Err("fov is the camera's view up and down, 5 to 150 degrees".into());
        }
        if let Some(c) = v.get("camera") {
            out.camera = Some(camera(c)?);
            let placed = |c: &Value| c.get("pos").or_else(|| c.get("at")).is_some();
            if out.floor.is_none() && (placed(c) || c.get("keys").and_then(|k| k.get(0)).is_some_and(placed)) {
                out.floor = Some(0.0);
            }
        }
        let rows = v.get("frames").and_then(Value::as_array).ok_or(
            "frames is a list: one entry a frame, {\"t\": 0.0, \"hand_r\": [x, y], ...} or [[x, y, sure], ...] in the order of joints",
        )?;
        for (i, row) in rows.iter().enumerate() {
            let mut seen = Seen {
                t: i as f64 / fps,
                marks: Vec::new(),
            };
            let mut points: Vec<(String, &Value)> = Vec::new();
            match row {
                Value::Object(o) => {
                    if let Some(t) = o.get("t") {
                        seen.t = number(t).ok_or(format!("frame {i}: t is a time in seconds"))?;
                    }
                    let inner = o.get("points").and_then(Value::as_object).unwrap_or(o);
                    points.extend(inner.iter().filter(|(k, _)| *k != "t").map(|(k, v)| (k.clone(), v)));
                }
                Value::Array(a) => {
                    let names = names
                        .as_ref()
                        .ok_or("frames that are lists need joints: \"joints\": \"coco\", or the names in order")?;
                    points.extend(names.iter().cloned().zip(a));
                }
                Value::Null => {}
                _ => return Err(format!("frame {i} is neither an object nor a list")),
            }
            for (name, p) in points {
                let Some(m) = mark(&body, height, &name) else {
                    // Joints of lists we know, but do not use, are no mistake.
                    if !MEDIAPIPE.contains(name.as_str()) && !OPENPOSE.contains(name.as_str()) && !out.unknown.contains(&name) {
                        out.unknown.push(name);
                    }
                    continue;
                };
                if p.is_null() {
                    continue;
                }
                let p = numbers_of(p)
                    .filter(|p| p.len() == 2 || p.len() == 3)
                    .ok_or(format!("frame {i}, {name}: a place is [x, y] in pixels, or [x, y, sure 0-1]"))?;
                let sure = p.get(2).copied().unwrap_or(1.0).clamp(0.0, 1.0);
                // Programs write 0,0 for a joint they did not find.
                if sure < 0.05 || (p[0] == 0.0 && p[1] == 0.0) {
                    continue;
                }
                let k = out.marks.iter().position(|x| x.name == m.name).unwrap_or_else(|| {
                    out.marks.push(m);
                    out.marks.len() - 1
                });
                seen.marks.push((k, DVec2::new(p[0], p[1]), sure));
            }
            if out.frames.last().is_some_and(|l| l.t >= seen.t) {
                return Err(format!("frame {i}: its time {} is not after the one before it", seen.t));
            }
            out.frames.push(seen);
        }
        let used = out.frames.iter().filter(|f| f.marks.len() >= 6).count();
        if used < 1 {
            return Err(format!(
                "no frame has 6 joints or more that are known here{}; names: Kata's bones (hand_r, knee_l, head...), or left_shoulder, right_wrist, nose, left_hip...",
                if out.unknown.is_empty() {
                    String::new()
                } else {
                    format!(" (not known: {})", out.unknown.join(", "))
                }
            ));
        }
        if let Some(h) = v.get("hints") {
            out.hint(h.as_array().ok_or("hints is a list")?)?;
        }
        // Times count from the first frame.
        let first = out.frames[0].t;
        out.first = first;
        out.hints.iter_mut().for_each(|h| {
            h.from -= first;
            h.to -= first;
        });
        out.frames.iter_mut().for_each(|f| f.t -= first);
        if let Some(c) = &mut out.camera {
            c.iter_mut().for_each(|e| e.t -= first);
        }
        if out.frames[out.frames.len() - 1].t > 60.0 {
            return Err("take at most 60 s at a time".into());
        }
        Ok(out)
    }

    /// Take more hints, with times as in the file.
    pub fn hint(&mut self, more: &[Value]) -> Result<(), String> {
        let body = Body::human(self.height);
        for (i, x) in more.iter().enumerate() {
            let mut h = hint(&body, x).map_err(|e| format!("hint {i}: {e}"))?;
            h.from -= self.first;
            h.to -= self.first;
            self.hints.push(h);
        }
        Ok(())
    }

    /// The camera at a time.
    pub fn eye(&self, camera: &[Eye], t: f64) -> Eye {
        let i = camera.partition_point(|e| e.t <= t);
        if i == 0 {
            return camera[0];
        }
        let Some(b) = camera.get(i) else { return camera[i - 1] };
        let a = camera[i - 1];
        let u = (t - a.t) / (b.t - a.t).max(1e-9);
        let mix = |x: f64, y: f64| x + (y - x) * u;
        Eye {
            t,
            at: a.at.lerp(b.at, u),
            yaw: mix(a.yaw, b.yaw),
            pitch: mix(a.pitch, b.pitch),
            roll: mix(a.roll, b.roll),
        }
    }
}

/// `{"t": 2.0, "joint": "hand_r", "nearer_than": "chest", "by": 0.25}`.
fn hint(body: &Body, v: &Value) -> Result<Hint, String> {
    let bone = |k: &str| -> Result<Option<usize>, String> {
        let Some(n) = v.get(k).and_then(Value::as_str) else {
            return Ok(None);
        };
        let m = mark(body, 1.0, n).ok_or(format!("no joint '{n}'"))?;
        Ok(Some(m.bone))
    };
    let t = v.get("t").and_then(number).ok_or("t is its time in seconds")?;
    let to = v.get("to").and_then(number);
    let by = v.get("by").and_then(number).unwrap_or(0.1).abs();
    let joint = bone("joint")?.ok_or("joint is the joint it is about")?;
    let (than, by) = match (bone("nearer_than")?, bone("farther_than")?) {
        (Some(b), None) => (b, -by),
        (None, Some(b)) => (b, by),
        _ => return Err("give nearer_than or farther_than (from the camera), another joint".into()),
    };
    // A moment: the frames next to it.
    Ok(Hint {
        from: if to.is_some() { t } else { t - 0.07 },
        to: to.unwrap_or(t + 0.07),
        joint,
        than,
        by,
    })
}

/// `{"pos": [0, 1.4, 0], "yaw_deg": 0, "pitch_deg": -5}`, or `{"keys": [...]}`
/// with a `t` in each.
fn camera(v: &Value) -> Result<Vec<Eye>, String> {
    let one = |v: &Value| -> Result<Eye, String> {
        let of = |a: &str, b: &str| v.get(a).or_else(|| v.get(b)).and_then(number).unwrap_or(0.0);
        let at = match v.get("pos").or_else(|| v.get("at")) {
            None => DVec3::ZERO,
            Some(p) => {
                let p = numbers_of(p).filter(|p| p.len() == 3).ok_or("camera pos is [x, y, z] in metres")?;
                DVec3::new(p[0], p[1], p[2])
            }
        };
        Ok(Eye {
            t: of("t", "t"),
            at,
            yaw: of("yaw_deg", "yaw"),
            pitch: of("pitch_deg", "pitch"),
            roll: of("roll_deg", "roll"),
        })
    };
    let keys = match v.get("keys").and_then(Value::as_array) {
        Some(k) => k.iter().map(one).collect::<Result<Vec<_>, _>>()?,
        None => vec![one(v)?],
    };
    if keys.is_empty() || keys.windows(2).any(|w| w[1].t <= w[0].t) {
        return Err("camera keys need times that go up".into());
    }
    Ok(keys)
}

/// Poses of the ready moves, facing +x, for a person one metre tall: where
/// the learned marks are, from between the hips. They say how joints turn
/// where the places alone do not.
struct Pose {
    turns: Vec<DQuat>,
    at: [DVec3; MARKS],
}

fn poses() -> &'static [Pose] {
    static ALL: std::sync::OnceLock<Vec<Pose>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let body = Body::human(1.0);
        let marks: Vec<Mark> = LEARNED.iter().filter_map(|n| mark(&body, 1.0, n)).collect();
        let mut out: Vec<Pose> = Vec::new();
        for (_, _, src) in crate::moves::MOVES {
            let Ok(k) = crate::lang::parse(src) else { continue };
            if k.body.kind != "human" {
                continue;
            }
            // The poses as written: what `life` adds is not needed here.
            let m = crate::lang::Kata { life: 0.0, ..k }.motion(10.0);
            let map: Vec<Option<usize>> = body.bones.iter().map(|b| m.body.index(&b.name)).collect();
            for f in 0..m.frames() {
                let q = m.turns_of(f);
                let was: Vec<DQuat> = map.iter().map(|i| i.map_or(DQuat::IDENTITY, |i| q[i])).collect();
                for flip in [false, true] {
                    let mut t = was.clone();
                    if flip {
                        for (i, b) in body.bones.iter().enumerate() {
                            let o = was[body.index(&crate::body::other_side(&b.name)).unwrap_or(i)];
                            t[i] = DQuat::from_xyzw(-o.x, -o.y, o.z, o.w);
                        }
                    }
                    t[0] = DQuat::from_rotation_y(heading(t[0])) * t[0];
                    let p = place(&body, DVec3::ZERO, &t);
                    let mid = between(&body, &p);
                    let at: [DVec3; MARKS] = std::array::from_fn(|k| marks[k].on(&p) - mid);
                    let known = |x: &Pose| x.at.iter().zip(&at).map(|(a, b)| a.distance(*b)).sum::<f64>() < 0.02 * MARKS as f64;
                    if !out.iter().rev().take(40).any(known) {
                        out.push(Pose { turns: t, at });
                    }
                }
            }
        }
        out
    })
}

/// Between the hip joints.
fn between(b: &Body, p: &Placed) -> DVec3 {
    match (b.index("leg_l"), b.index("leg_r")) {
        (Some(l), Some(r)) => (p.at[l] + p.at[r]) / 2.0,
        _ => p.at[0],
    }
}

/// How a frame may look: which pose, turned how, how far from it.
#[derive(Clone, Copy)]
struct Guess {
    pose: usize,
    yaw: f64,
    cost: f64,
}

const KEEP: usize = 24;

pub const GROUPS: usize = 7;

/// How far joints go, well inside what `norms` allows: the picture may ask
/// for a little more.
fn limits(stem: &str) -> Option<[(f64, f64); 3]> {
    let mut l = crate::norms::limits(stem)?;
    match stem {
        "elbow" | "knee" => {
            l[0].0 = 0.0;
            l[1] = (-8.0, 8.0);
        }
        "spine" | "chest" => {
            l[0] = (-25.0, 60.0);
            l[1] = (-30.0, 30.0);
            l[2] = (-35.0, 35.0);
        }
        _ => l.iter_mut().for_each(|l| *l = (l.0 * 0.85, l.1 * 0.9)),
    }
    Some(l)
}

/// Bones whose lengths change together, by the joint at their end.
pub fn group(name: &str) -> Option<usize> {
    Some(match stem(name) {
        "spine" | "chest" | "neck" | "head" => 0,
        "collar" | "arm" => 1,
        "elbow" => 2,
        "hand" => 3,
        "leg" => 4,
        "knee" => 5,
        "foot" => 6,
        _ => return None,
    })
}

struct Solver<'a> {
    flat: &'a Flat,
    body: Body,
    scale: [f64; GROUPS],
    /// Seconds between the frames that are solved.
    dt: f64,
    /// Seen marks per solved frame, as directions (right and up over
    /// forward) in the camera.
    seen: Vec<Vec<(usize, DVec2, f64)>>,
    eyes: Vec<Eye>,
    /// What the net says of each frame, in the world's axes and metres.
    said: Vec<Said>,
    /// The learned marks on this body.
    marks: Vec<Mark>,
    /// Places of the turning bones among the unknowns.
    free: Vec<Option<usize>>,
    dims: usize,
    parents: Vec<Vec<usize>>,
}

#[derive(Clone)]
struct State {
    root: Vec<DVec3>,
    turns: Vec<Vec<DQuat>>,
}

/// Rows of the big sum: (unknown, how much), what is left, weight.
struct Sum {
    n: usize,
    band: usize,
    a: Vec<f64>,
    b: Vec<f64>,
    cost: f64,
}

impl Sum {
    fn new(n: usize, band: usize) -> Self {
        Self {
            n,
            band,
            a: vec![0.0; n * band],
            b: vec![0.0; n],
            cost: 0.0,
        }
    }

    /// Add `(sum of row . x + left)^2`, less for large leftovers (`soft`).
    fn add(&mut self, row: &[(usize, f64)], left: f64, soft: f64) {
        let w = if left.abs() <= soft { 1.0 } else { soft / left.abs() };
        self.cost += if left.abs() <= soft {
            left * left
        } else {
            2.0 * soft * left.abs() - soft * soft
        };
        for &(i, x) in row {
            self.b[i] -= w * x * left;
            for &(j, y) in row {
                if j <= i {
                    self.a[i * self.band + self.band - 1 - (i - j)] += w * x * y;
                }
            }
        }
    }

    /// Solve for the step, with `damp` added to the diagonal.
    fn solve(mut self, damp: f64) -> Option<Vec<f64>> {
        let (n, w) = (self.n, self.band);
        for i in 0..n {
            self.a[i * w + w - 1] += damp;
        }
        // Row i holds columns i-w+1..=i.
        for i in 0..n {
            let from = (i + 1).saturating_sub(w);
            for j in from..=i {
                let lo = from.max((j + 1).saturating_sub(w));
                let (ri, rj) = (i * w + w - 1 - i, j * w + w - 1 - j);
                let s: f64 = {
                    let x = &self.a[ri + lo..ri + j];
                    let y = &self.a[rj + lo..rj + j];
                    dot(x, y)
                };
                let v = self.a[ri + j] - s;
                self.a[ri + j] = if i == j {
                    if v <= 0.0 {
                        return None;
                    }
                    v.sqrt()
                } else {
                    v / self.a[rj + j]
                };
            }
        }
        let mut x = self.b;
        for i in 0..n {
            let from = (i + 1).saturating_sub(w);
            let ri = i * w + w - 1 - i;
            let s = dot(&self.a[ri + from..ri + i], &x[from..i]);
            x[i] = (x[i] - s) / self.a[ri + i];
        }
        for i in (0..n).rev() {
            let from = (i + 1).saturating_sub(w);
            let ri = i * w + w - 1 - i;
            x[i] /= self.a[ri + i];
            let v = x[i];
            for j in from..i {
                x[j] -= self.a[ri + j] * v;
            }
        }
        Some(x)
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = [0.0; 8];
    let ((ca, ra), (cb, rb)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest: f64 = ra.iter().zip(rb).map(|(x, y)| x * y).sum();
    for (x, y) in ca.iter().zip(cb) {
        for k in 0..8 {
            s[k] += x[k] * y[k];
        }
    }
    s.iter().sum::<f64>() + rest
}

impl<'a> Solver<'a> {
    fn new(flat: &'a Flat, camera: &[Eye], fps: f64) -> Self {
        let body = Body::human(flat.height);
        let last = flat.frames[flat.frames.len() - 1].t;
        let count = (last * fps).round() as usize + 1;
        let dt = 1.0 / fps;
        let f = flat.size.y / 2.0 / (flat.fov.to_radians() / 2.0).tan();
        let mut seen: Vec<Vec<(usize, DVec2, f64)>> = vec![Vec::new(); count];
        for s in &flat.frames {
            let i = ((s.t * fps).round() as usize).min(count - 1);
            // Two frames on one: the nearer in time, which comes first or last.
            if !seen[i].is_empty() && (s.t * fps - i as f64) > 0.25 {
                continue;
            }
            seen[i] = s
                .marks
                .iter()
                .map(|&(k, p, w)| {
                    let d = (p - flat.size / 2.0) / f;
                    (k, DVec2::new(d.x, -d.y), w)
                })
                .collect();
        }
        let moves = |i: usize| {
            let n = &body.bones[i].name;
            let marked = flat.marks.iter().any(|m| m.bone == i && m.at != DVec3::ZERO);
            !matches!(stem(n), "toe" | "collar" | "hand") || (marked && stem(n) == "hand")
        };
        let mut dims = 3;
        let free = (0..body.bones.len())
            .map(|i| {
                moves(i).then(|| {
                    dims += 3;
                    dims - 3
                })
            })
            .collect();
        let parents = (0..body.bones.len())
            .map(|i| (0..=i).filter(|&j| body.under(i, j)).collect())
            .collect();
        Self {
            said: Vec::new(),
            marks: LEARNED.iter().filter_map(|n| mark(&body, flat.height, n)).collect(),
            eyes: (0..count).map(|i| flat.eye(camera, i as f64 * dt)).collect(),
            flat,
            body,
            scale: [1.0; GROUPS],
            dt,
            seen,
            free,
            dims,
            parents,
        }
    }

    /// Ask the net about every frame. `level`: whether the camera's tilt is
    /// known.
    fn ask(&self, level: bool) -> Vec<Option<Said>> {
        let n = self.seen.len();
        let rays: Vec<[Option<DVec3>; MARKS]> = (0..n)
            .map(|f| {
                let q = if level { self.eyes[f].turn() } else { DQuat::IDENTITY };
                std::array::from_fn(|j| {
                    let want = &self.marks[j];
                    let one = |ok: &dyn Fn(&Mark) -> bool| -> Option<DVec2> {
                        let p: Vec<DVec2> = self.seen[f]
                            .iter()
                            .filter(|s| s.2 > 0.25 && ok(&self.flat.marks[s.0]))
                            .map(|s| s.1)
                            .collect();
                        (!p.is_empty()).then(|| p.iter().sum::<DVec2>() / p.len() as f64)
                    };
                    let d = one(&|m| m.bone == want.bone && m.at.distance(want.at) < 1e-6)
                        .or_else(|| (LEARNED[j] == "mid_ear").then(|| one(&|m| m.name.contains("ear")))?)?;
                    Some(q * DVec3::new(1.0, d.y, d.x))
                })
            })
            .collect();
        (0..n)
            .map(|f| {
                let window: [_; WINDOW] = std::array::from_fn(|w| {
                    let t = f as f64 + (w as f64 - (WINDOW / 2) as f64) * depth::STEP / self.dt;
                    rays[t.round().clamp(0.0, (n - 1) as f64) as usize]
                });
                depth::ask(&window, level)
            })
            .collect()
    }

    /// How the camera is tilted, from which way the net finds up.
    fn tilt(&self) -> (f64, f64) {
        let mut ups: Vec<DVec3> = self.ask(false).into_iter().flatten().filter_map(|s| s.up.try_normalize()).collect();
        if ups.is_empty() {
            return (0.0, 0.0);
        }
        // The middle one of each number: a few bad frames do not matter.
        let mut mid = |k: usize| {
            ups.sort_by(|a, b| a[k].total_cmp(&b[k]));
            ups[ups.len() / 2][k]
        };
        let up = DVec3::new(mid(0), mid(1), mid(2)).normalize_or(DVec3::Y);
        // Up as the camera sees it: (sin pitch, cos pitch cos roll, -cos pitch sin roll).
        let pitch = up.x.clamp(-1.0, 1.0).asin().to_degrees();
        let roll = up.z.atan2(up.y).to_degrees();
        (pitch, if roll.abs() < 4.0 { 0.0 } else { roll })
    }

    /// Where every frame starts: the ready pose nearest to what the net
    /// says, one that follows from the one before.
    fn start(&mut self) -> Option<State> {
        let h = self.flat.height;
        let n = self.seen.len();
        let mut said = self.ask(true);
        // Frames nothing is known of take the nearest that has something.
        let first = said.iter().position(Option::is_some)?;
        for f in (0..first).rev() {
            said[f] = said[f + 1].clone();
        }
        for f in 1..n {
            if said[f].is_none() {
                said[f] = said[f - 1].clone();
            }
        }
        self.said = said
            .into_iter()
            .flatten()
            .map(|mut s| {
                s.at.iter_mut().for_each(|p| *p *= h);
                s.unsure.iter_mut().for_each(|u| *u = (u.0 * h, u.1 * h));
                s
            })
            .collect();
        let poses = poses();
        let every = ((0.1 / self.dt).round() as usize).max(1);
        let keys: Vec<usize> = (0..n).step_by(every).collect();
        let guesses: Vec<Vec<Guess>> = keys
            .iter()
            .map(|&f| {
                let s = &self.said[f];
                let w: Vec<f64> = s.unsure.iter().map(|u| 1.0 / (0.05 * h + u.0 + u.1)).collect();
                let total: f64 = w.iter().sum();
                let mut out: Vec<Guess> = Vec::new();
                for (pose, p) in poses.iter().enumerate() {
                    let (mut c, mut d, mut rest) = (0.0, 0.0, 0.0);
                    for j in 0..MARKS {
                        let (x, y) = (s.at[j], p.at[j] * h);
                        c += w[j] * (y.x * x.x + y.z * x.z);
                        d += w[j] * (y.z * x.x - y.x * x.z);
                        rest += w[j] * (x.length_squared() + y.length_squared() - 2.0 * x.y * y.y);
                    }
                    let cost = ((rest - 2.0 * c.hypot(d)).max(0.0) / total).sqrt();
                    if out.len() < KEEP || cost < out[KEEP - 1].cost {
                        let i = out.partition_point(|g| g.cost < cost);
                        out.insert(
                            i,
                            Guess {
                                pose,
                                yaw: d.atan2(c),
                                cost,
                            },
                        );
                        out.truncate(KEEP);
                    }
                }
                out
            })
            .collect();
        let turns = |g: &Guess| -> Vec<DQuat> {
            let mut t = poses[g.pose].turns.clone();
            t[0] = DQuat::from_rotation_y(g.yaw) * t[0];
            t
        };
        // From one to the next: the turns should change little.
        let own = |g: &Guess| (g.cost / (0.03 * h)).powi(2);
        let mut best: Vec<Vec<(f64, usize)>> = vec![guesses[0].iter().map(|g| (own(g), 0)).collect()];
        let mut before: Vec<Vec<DQuat>> = guesses[0].iter().map(turns).collect();
        for k in 1..keys.len() {
            let now: Vec<Vec<DQuat>> = guesses[k].iter().map(turns).collect();
            let row = guesses[k]
                .iter()
                .zip(&now)
                .map(|(g, x)| {
                    let (c, from) = best[k - 1]
                        .iter()
                        .zip(&before)
                        .enumerate()
                        .map(|(j, (b, y))| {
                            let d: f64 = x.iter().zip(y).map(|(p, q)| 1.0 - p.dot(*q).powi(2)).sum();
                            (b.0 + 4.0 * d, j)
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .unwrap_or((0.0, 0));
                    (c + own(g), from)
                })
                .collect();
            best.push(row);
            before = now;
        }
        let last = &best[keys.len() - 1];
        let mut j = (0..last.len()).min_by(|&a, &b| last[a].0.total_cmp(&last[b].0))?;
        let mut way = vec![0; keys.len()];
        for k in (0..keys.len()).rev() {
            way[k] = j;
            j = best[k][j].1;
        }
        let chosen: Vec<Vec<DQuat>> = guesses.iter().zip(&way).map(|(g, &j)| turns(&g[j])).collect();
        let mut st = State {
            root: Vec::new(),
            turns: Vec::new(),
        };
        for f in 0..n {
            let k = f / every;
            let a = &chosen[k];
            let b = chosen.get(k + 1).unwrap_or(a);
            let u = (f % every) as f64 / every as f64;
            let mut t: Vec<DQuat> = a.iter().zip(b).map(|(a, b)| a.slerp(*b, u)).collect();
            self.limbs(f, &mut t);
            st.turns.push(t);
            st.root.push(self.stand_at(f));
        }
        // Frames that show too little: between those that show enough.
        let shown: Vec<usize> = (0..n).filter(|&f| st.root[f].is_finite()).collect();
        let (&a, &b) = (shown.first()?, shown.last()?);
        for f in 0..n {
            if !st.root[f].is_finite() {
                let i = shown.partition_point(|&s| s < f);
                st.root[f] = if f < a {
                    st.root[a]
                } else if f > b {
                    st.root[b]
                } else {
                    let (x, y) = (shown[i - 1], shown[i]);
                    st.root[x].lerp(st.root[y], (f - x) as f64 / (y - x) as f64)
                };
            }
        }
        Some(st)
    }

    /// Turn arms and legs to where the net says they go, elbows and knees
    /// bending the only way they do.
    fn limbs(&self, f: usize, t: &mut [DQuat]) {
        let at = &self.said[f].at;
        for (k, (upper, lower)) in [("arm", "elbow"), ("leg", "knee")].into_iter().enumerate() {
            for (side, s) in ["_l", "_r"].into_iter().enumerate() {
                let of = |n: &str| self.body.index(&format!("{n}{s}"));
                let (Some(a), Some(b)) = (of(upper), of(lower)) else { continue };
                let Some(parent) = self.body.bones[a].parent else { continue };
                // Shoulder, elbow and wrist are 0, 2 and 4 of the learned
                // marks, hip, knee and ankle 6, 8 and 10.
                let p = [0, 2, 4].map(|j| at[6 * k + j + side]);
                let (Some(u), Some(w)) = ((p[1] - p[0]).try_normalize(), (p[2] - p[1]).try_normalize()) else {
                    continue;
                };
                let over = place(&self.body, DVec3::ZERO, t).rot[parent];
                let rest = self.body.bones[b].at.normalize_or(-DVec3::Y);
                let was = over * t[a];
                let mut now = DQuat::from_rotation_arc((was * rest).normalize(), u) * was;
                // Which way it bends, when it does enough to tell.
                let name = &self.body.bones[b].name;
                let plane = u.cross(w);
                let hinge = now * log(turn(name, DVec3::X * 90.0)).normalize();
                let enough = ((plane.length() - 0.15) / 0.25).clamp(0.0, 1.0);
                let by = hinge.cross(plane).dot(u).atan2(hinge.dot(plane));
                now = DQuat::from_axis_angle(u, by * enough) * now;
                t[a] = (over.inverse() * now).normalize();
                t[b] = turn(name, DVec3::X * u.dot(w).clamp(-1.0, 1.0).acos().to_degrees());
            }
        }
    }

    /// Where the hips are, for the marks the net placed to lie where they
    /// were seen. Not finite when the picture shows too little.
    fn stand_at(&self, f: usize) -> DVec3 {
        let q = self.eyes[f].turn();
        let (mut a, mut b, mut n) = (DMat3::ZERO, DVec3::ZERO, 0);
        for &(k, seen, sure) in &self.seen[f] {
            let m = &self.flat.marks[k];
            let Some(j) = self.marks.iter().position(|x| x.bone == m.bone && x.at.distance(m.at) < 1e-6) else {
                continue;
            };
            n += 1;
            for (flat, want) in [(DVec3::Z, seen.x), (DVec3::Y, seen.y)] {
                let g = q * (flat - DVec3::X * want);
                let left = g.dot(self.said[f].at[j] - self.eyes[f].at);
                a += DMat3::from_cols(g * g.x, g * g.y, g * g.z) * sure;
                b -= g * left * sure;
            }
        }
        if n < 4 || a.determinant().abs() < 1e-9 {
            return DVec3::NAN;
        }
        // The hips' own joint is a little over the middle of the legs'.
        a.inverse() * b
    }

    /// The floor's height: where the feet are lowest while they stand.
    fn floor(&self, st: &State) -> f64 {
        if let Some(y) = self.flat.floor {
            return y;
        }
        let mut low: Vec<f64> = (0..st.root.len())
            .map(|f| {
                let p = place(&self.body, st.root[f], &st.turns[f]);
                crate::motion::lowest(&self.body, &p)
            })
            .collect();
        low.sort_by(f64::total_cmp);
        low[low.len() / 5]
    }

    /// Bend all frames together, a few steps. `prior`: the poses it
    /// started from hold it back this much.
    fn bend(&self, st: &mut State, from: &State, prior: f64, trust: f64, steps: usize) -> f64 {
        let n = st.root.len();
        let bones = self.body.bones.len();
        let d = self.dims;
        let h = self.body.height();
        let mut damp: f64 = 1e-2;
        let mut last = f64::MAX;
        let mut kept = st.clone();
        let feet: Vec<usize> = (0..bones)
            .filter(|&i| matches!(stem(&self.body.bones[i].name), "foot" | "toe"))
            .collect();
        let floor = self.floor(st);
        // Feet that stand, as the net says: heel and toes together.
        let stand: Vec<Vec<f64>> = (0..n)
            .map(|f| {
                feet.iter()
                    .map(|&i| {
                        let p = self.said[f].stands[usize::from(self.body.bones[i].name.ends_with("_r"))];
                        ((p - 0.3) / 0.5).clamp(0.0, 1.0)
                    })
                    .collect()
            })
            .collect();
        let legs = [self.body.index("leg_l"), self.body.index("leg_r")];
        for step in 0..=steps {
            let mut sum = Sum::new(n * d, 3 * d);
            let placed: Vec<_> = (0..n).map(|f| place(&self.body, st.root[f], &st.turns[f])).collect();
            // How a point of a bone moves with each unknown of its frame.
            let row = |f: usize, bone: usize, at: DVec3, along: DVec3, k: f64, out: &mut Vec<(usize, f64)>| {
                let p = &placed[f];
                for (c, v) in along.to_array().into_iter().enumerate() {
                    out.push((f * d + c, v * k));
                }
                for &j in &self.parents[bone] {
                    let Some(u) = self.free[j] else { continue };
                    let arm = at - p.at[j];
                    // along . (axis x arm) = axis . (arm x along)
                    let t = p.rot[j].inverse() * arm.cross(along);
                    for (c, v) in t.to_array().into_iter().enumerate() {
                        if v != 0.0 {
                            out.push((f * d + u + c, v * k));
                        }
                    }
                }
            };
            let mut r: Vec<(usize, f64)> = Vec::with_capacity(96);
            for f in 0..n {
                let p = &placed[f];
                let eye = &self.eyes[f];
                let q = eye.turn();
                for &(k, seen, sure) in &self.seen[f] {
                    let m = &self.flat.marks[k];
                    let at = p.at[m.bone] + p.rot[m.bone] * m.at;
                    let v = q.inverse() * (at - eye.at);
                    let depth = v.x.max(0.2);
                    let blur = if m.name.contains("ear") || m.name.contains("eye") || m.name == "nose" {
                        0.06
                    } else {
                        0.03
                    };
                    let w = sure / (blur * h / 1.75);
                    for (flat, want) in [(DVec3::Z, seen.x), (DVec3::Y, seen.y)] {
                        // Metres off at that distance.
                        let left = v.dot(flat) - want * depth;
                        r.clear();
                        row(f, m.bone, at, q * (flat - DVec3::X * want), w, &mut r);
                        sum.add(&r, left * w, 2.5);
                    }
                }
                // Where the net says the marks are, as sure as it is.
                let mid = between(&self.body, p);
                let look = self.said[f].look;
                let side = look.cross(DVec3::Y).normalize_or(DVec3::Z);
                for (j, m) in self.marks.iter().enumerate() {
                    let at = m.on(p);
                    let left = at - mid - self.said[f].at[j];
                    let (deep, across) = self.said[f].unsure[j];
                    for (a, by) in [(look, deep), (side, across), (side.cross(look), across)] {
                        let k = trust / (by + 0.01 * h);
                        r.clear();
                        row(f, m.bone, at, a, k, &mut r);
                        for l in legs.into_iter().flatten() {
                            row(f, l, p.at[l], a, -k / 2.0, &mut r);
                        }
                        sum.add(&r, left.dot(a) * k, 1.5);
                    }
                }
                let t = f as f64 * self.dt;
                for hint in self.flat.hints.iter().filter(|x| t >= x.from && t <= x.to) {
                    let look = (p.at[hint.joint] - eye.at).normalize_or(look);
                    let left = (p.at[hint.joint] - p.at[hint.than]).dot(look) - hint.by;
                    // Nearer is less of it, farther more.
                    if (left > 0.0) == (hint.by < 0.0) {
                        let k = 1.0 / 0.02;
                        r.clear();
                        row(f, hint.joint, p.at[hint.joint], look, k, &mut r);
                        row(f, hint.than, p.at[hint.than], look, -k, &mut r);
                        sum.add(&r, left * k, 8.0);
                    }
                }
                for (i, b) in self.body.bones.iter().enumerate() {
                    let Some(u) = self.free[i] else { continue };
                    let name = &b.name;
                    // Near the pose it started from.
                    let soft = match stem(name) {
                        "hips" => 1.2,
                        "spine" | "chest" => 0.25,
                        "neck" | "head" => 0.35,
                        "foot" | "hand" => 0.3,
                        _ => 0.7,
                    };
                    let off = log(from.turns[f][i].inverse() * st.turns[f][i]);
                    for c in 0..3 {
                        sum.add(&[(f * d + u + c, prior / soft)], off[c] * prior / soft, 1.0);
                    }
                    // Within what joints do.
                    if let Some(l) = limits(stem(name)) {
                        let v = numbers(name, st.turns[f][i]);
                        let off = |v: DVec3| -> [f64; 3] {
                            [0, 1, 2].map(|c| {
                                let (lo, hi) = l[c];
                                (v[c] - hi).max(0.0) - (lo - v[c]).max(0.0)
                            })
                        };
                        let now = off(v);
                        if now.iter().any(|x| *x != 0.0) {
                            let eps = 1e-3;
                            let moved = [DVec3::X, DVec3::Y, DVec3::Z].map(|a| off(numbers(name, st.turns[f][i] * exp(a * eps))));
                            for c in 0..3 {
                                if now[c] != 0.0 {
                                    let g: Vec<(usize, f64)> =
                                        (0..3).map(|a| (f * d + u + a, (moved[a][c] - now[c]) / eps / 3.0)).collect();
                                    sum.add(&g, now[c] / 3.0, 8.0);
                                }
                            }
                        }
                    }
                    // Turning evenly.
                    if f + 1 < n {
                        let k = 1.0
                            / (self.dt
                                * if matches!(stem(name), "spine" | "chest" | "hips") {
                                    5.0
                                } else {
                                    12.0
                                });
                        let v = log(st.turns[f][i].inverse() * st.turns[f + 1][i]);
                        for c in 0..3 {
                            sum.add(&[(f * d + u + c, -k), ((f + 1) * d + u + c, k)], v[c] * k, 1.5);
                        }
                    }
                    if f > 0 && f + 1 < n {
                        let a = log(st.turns[f - 1][i].inverse() * st.turns[f][i]);
                        let b = log(st.turns[f][i].inverse() * st.turns[f + 1][i]);
                        let k = 1.0 / (self.dt * self.dt * 150.0);
                        for c in 0..3 {
                            sum.add(
                                &[((f - 1) * d + u + c, k), (f * d + u + c, -2.0 * k), ((f + 1) * d + u + c, k)],
                                (b[c] - a[c]) * k,
                                1.5,
                            );
                        }
                    }
                }
                // Joints speed up and slow down only so fast.
                if f > 0 && f + 1 < n {
                    for (i, b) in self.body.bones.iter().enumerate() {
                        let most = match stem(&b.name) {
                            "hips" => 6.0,
                            "head" => 10.0,
                            "elbow" | "knee" => 20.0,
                            "hand" | "foot" => 30.0,
                            _ => continue,
                        };
                        let k = 1.0 / (self.dt * self.dt * most);
                        let left = (placed[f - 1].at[i] - placed[f].at[i] * 2.0 + placed[f + 1].at[i]) * k;
                        for (c, a) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
                            r.clear();
                            row(f - 1, i, placed[f - 1].at[i], a, k, &mut r);
                            row(f, i, placed[f].at[i], a, -2.0 * k, &mut r);
                            row(f + 1, i, placed[f + 1].at[i], a, k, &mut r);
                            sum.add(&r, left[c], 1.5);
                        }
                    }
                }
                // Feet: over the floor, and still while they stand.
                for (x, &i) in feet.iter().enumerate() {
                    let rest = if stem(&self.body.bones[i].name) == "foot" {
                        0.045 * h
                    } else {
                        0.013 * h
                    };
                    let up = p.at[i].y - floor - rest;
                    let s = stand[f][x];
                    let k = if up < 0.0 { 40.0 } else { 25.0 * s };
                    if k > 0.5 {
                        r.clear();
                        row(f, i, p.at[i], DVec3::Y, k, &mut r);
                        sum.add(&r, up * k, 2.0);
                    }
                    if f + 1 < n {
                        let s = s.min(stand[f + 1][x]);
                        if s > 0.05 {
                            let k = s / (0.06 * self.dt);
                            let left = placed[f + 1].at[i] - p.at[i];
                            for (c, a) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
                                r.clear();
                                row(f, i, p.at[i], a, -k, &mut r);
                                row(f + 1, i, placed[f + 1].at[i], a, k, &mut r);
                                sum.add(&r, left[c] * k, 2.0);
                            }
                        }
                    }
                }
            }
            if sum.cost > last {
                // A step too far: back, and more careful.
                *st = kept.clone();
                damp *= 10.0;
                if damp > 1e6 {
                    break;
                }
                last = f64::MAX;
                continue;
            }
            let gain = last - sum.cost;
            last = sum.cost;
            kept = st.clone();
            if step == steps || gain < 1e-4 * last {
                break;
            }
            damp = (damp * 0.3).max(1e-4);
            let Some(x) = sum.solve(damp) else { break };
            for f in 0..n {
                let y = &x[f * d..(f + 1) * d];
                st.root[f] += DVec3::new(y[0], y[1], y[2]).clamp_length_max(0.5);
                for i in 0..bones {
                    if let Some(u) = self.free[i] {
                        let v = DVec3::new(y[u], y[u + 1], y[u + 2]).clamp_length_max(0.6);
                        st.turns[f][i] = (st.turns[f][i] * exp(v)).normalize();
                    }
                }
            }
        }
        *st = kept;
        last / n as f64
    }

    /// People are built differently: arms, legs, back and the widths a
    /// little longer or shorter, as the picture says.
    fn build(&mut self, st: &State) {
        let groups: Vec<Option<usize>> = self.body.bones.iter().map(|b| group(&b.name)).collect();
        let n = GROUPS;
        for _ in 0..3 {
            let mut sum = Sum::new(n, n);
            let mut count = 0.0;
            for f in 0..st.root.len() {
                let p = place(&self.body, st.root[f], &st.turns[f]);
                let q = self.eyes[f].turn();
                let v0 = self.eyes[f].at;
                for &(k, seen, sure) in &self.seen[f] {
                    let m = &self.flat.marks[k];
                    let at = p.at[m.bone] + p.rot[m.bone] * m.at;
                    let v = q.inverse() * (at - v0);
                    // Each group's share of the way from the hips to here.
                    let mut share = [DVec3::ZERO; GROUPS];
                    for &j in &self.parents[m.bone] {
                        if let (Some(g), Some(parent)) = (groups[j], self.body.bones[j].parent) {
                            share[g] += p.at[j] - p.at[parent];
                        }
                    }
                    if m.at != DVec3::ZERO
                        && let Some(g) = groups[m.bone]
                    {
                        share[g] += p.rot[m.bone] * m.at;
                    }
                    for (flat, want) in [(DVec3::Z, seen.x), (DVec3::Y, seen.y)] {
                        let along = q * (flat - DVec3::X * want);
                        let row: Vec<(usize, f64)> = (0..n).map(|g| (g, share[g].dot(along) * sure / 0.02)).collect();
                        sum.add(&row, (v.dot(flat) - want * v.x) * sure / 0.02, 2.0);
                        count += sure;
                    }
                }
            }
            // How different people are: a twentieth, against all that was seen.
            let hold = (count / 60.0_f64).sqrt().max(1.0) / 0.05;
            for g in 0..n {
                sum.add(&[(g, hold)], self.scale[g].ln() * hold, f64::MAX);
            }
            let Some(x) = sum.solve(1e-6) else { return };
            let step: Vec<f64> = x.iter().map(|x| x.clamp(-0.1, 0.1).exp()).collect();
            let before = self.scale;
            self.stretch(&groups, |g| (before[g] * step[g]).clamp(0.7, 1.4));
            // As tall as they said: else a small person near by would do for
            // a tall one far away.
            let k = self.flat.height / self.body.height();
            let now = self.scale;
            self.stretch(&groups, |g| now[g] * k);
        }
    }

    fn stretch(&mut self, groups: &[Option<usize>], to: impl Fn(usize) -> f64) {
        for (g, scale) in self.scale.iter_mut().enumerate() {
            let k = to(g);
            for (b, _) in self.body.bones.iter_mut().zip(groups).skip(1).filter(|(_, own)| **own == Some(g)) {
                b.at *= k / *scale;
            }
            *scale = k;
        }
        // The hips stand on the legs.
        let down = |n: &str| self.body.index(n).map_or(0.0, |i| self.body.bones[i].at.y);
        let ankle = 0.039 * self.flat.height;
        self.body.bones[0].at.y = ankle - down("leg_l") - down("knee_l") - down("foot_l");
    }

    /// Stretches where the net does not know how far away a joint is.
    fn unsure(&self) -> Vec<Unsure> {
        let most = 0.09 * self.flat.height;
        let mut out: Vec<Unsure> = Vec::new();
        for (j, m) in self.marks.iter().enumerate().filter(|(_, m)| m.at == DVec3::ZERO) {
            let mut open: Option<usize> = None;
            for f in 0..=self.said.len() {
                let by = self.said.get(f).map_or(0.0, |s| s.unsure[j].0);
                match open {
                    None if by > most => open = Some(f),
                    Some(a) if by <= most => {
                        let worst = self.said[a..f].iter().map(|s| s.unsure[j].0).fold(0.0, f64::max);
                        out.push(Unsure {
                            joint: self.body.bones[m.bone].name.clone(),
                            from: a as f64 * self.dt,
                            to: (f - 1) as f64 * self.dt,
                            by: worst,
                        });
                        open = None;
                    }
                    _ => {}
                }
            }
        }
        // The worst first.
        let much = |u: &Unsure| u.by * (u.to - u.from + 0.1);
        out.sort_by(|a, b| much(b).total_cmp(&much(a)));
        out
    }

    /// Metres every seen joint is off, per frame.
    fn off(&self, st: &State) -> Vec<Vec<f64>> {
        (0..st.root.len())
            .map(|f| {
                let p = place(&self.body, st.root[f], &st.turns[f]);
                let back = self.eyes[f].turn().inverse();
                self.seen[f]
                    .iter()
                    .map(|&(k, seen, _)| {
                        let m = &self.flat.marks[k];
                        let v = back * (p.at[m.bone] + p.rot[m.bone] * m.at - self.eyes[f].at);
                        DVec2::new(v.z - seen.x * v.x, v.y - seen.y * v.x).length()
                    })
                    .collect()
            })
            .collect()
    }
}

/// The movement a flat video shows.
pub fn lift(flat: &Flat) -> Result<Lifted, String> {
    let none = "no frame shows enough of the body";
    let last = flat.frames[flat.frames.len() - 1].t;
    let usual = if flat.frames.len() > 1 {
        (flat.frames.len() - 1) as f64 / last
    } else {
        30.0
    };
    let fps = usual.clamp(15.0, 30.0);
    let mut camera = flat.camera.clone().unwrap_or_else(|| {
        vec![Eye {
            t: 0.0,
            at: DVec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
        }]
    });
    let mut s = Solver::new(flat, &camera, fps);
    if flat.camera.is_none() {
        (camera[0].pitch, camera[0].roll) = s.tilt();
        s = Solver::new(flat, &camera, fps);
    }
    let from = s.start().ok_or(none)?;
    let mut st = from.clone();
    for (prior, trust) in [(0.6, 1.0), (0.3, 0.8), (0.2, 0.7)] {
        s.build(&st);
        s.bend(&mut st, &from, prior, trust, 10);
    }
    let floor = s.floor(&st);
    let eye = s.eyes[0];
    let motion = Motion {
        body: s.body.clone(),
        fps,
        root: st.root.iter().map(|p| *p - DVec3::Y * floor).collect(),
        turns: st.turns.concat(),
        looped: false,
    };
    let off = s.off(&st);
    let mut all: Vec<f64> = off.iter().flatten().copied().collect();
    all.sort_by(f64::total_cmp);
    let worst = off
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.is_empty())
        .map(|(f, o)| (o.iter().sum::<f64>() / o.len() as f64, f as f64 * s.dt))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((0.0, 0.0));
    Ok(Lifted {
        motion,
        off: all.get(all.len() / 2).copied().unwrap_or(0.0),
        worst,
        eye: Eye {
            at: eye.at - DVec3::Y * floor,
            ..eye
        },
        unsure: s.unsure(),
    })
}

/// The marks of a movement as a camera sees them, as the JSON [`Flat`]
/// reads: for tests, and to measure [`lift`].
pub fn filmed(m: &Motion, eye: &Eye, size: DVec2, fov: f64, names: &[&str]) -> Value {
    let f = size.y / 2.0 / (fov.to_radians() / 2.0).tan();
    let marks: Vec<Mark> = names.iter().filter_map(|n| mark(&m.body, m.body.height(), n)).collect();
    let back = eye.turn().inverse();
    let frames: Vec<Value> = (0..m.frames())
        .map(|i| {
            let p = m.placed(i);
            let mut o = serde_json::Map::new();
            o.insert("t".into(), (i as f64 / m.fps).into());
            for k in &marks {
                let v = back * (p.at[k.bone] + p.rot[k.bone] * k.at - eye.at);
                if v.x > 0.1 {
                    let x = size.x / 2.0 + v.z / v.x * f;
                    let y = size.y / 2.0 - v.y / v.x * f;
                    o.insert(k.name.clone(), serde_json::json!([x, y]));
                }
            }
            Value::Object(o)
        })
        .collect();
    serde_json::json!({"size": [size.x, size.y], "fov": fov, "height": m.body.height(), "frames": frames})
}
