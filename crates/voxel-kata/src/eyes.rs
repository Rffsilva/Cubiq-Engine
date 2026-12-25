//! Eyes for an AI: any movement as words and numbers. What each stretch of
//! it does, how the body stands at its key moments, and what is wrong with
//! it, measured against thousands of recordings of real people.

use glam::{DVec2, DVec3};
use schemars::JsonSchema;
use serde::Serialize;

use crate::body::{Side, log, numbers, side, signs, stem};
use crate::compare::{contacts, rate, smooth};
use crate::curve::Ease;
use crate::held::{Held, WRIST};
use crate::motion::{Motion, Placed, Weights, heading, lowest, lowest_point};
use crate::norms;
use crate::play::GRAVITY;

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Trouble {
    /// "bad" caps the score under 6; "warn" costs a little.
    pub level: &'static str,
    pub kind: &'static str,
    /// What and when, with numbers.
    pub what: String,
    /// What to change in the Kata.
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct Scores {
    /// Joints within what people can do, nothing through the body.
    pub body: f64,
    /// Feet that hold, balance, jumps that fall.
    pub weight: f64,
    /// Moves that flow into each other, parts that follow.
    pub flow: f64,
    /// The job named by `meant`, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<f64>,
    /// 8 and up is good, 6 to 8 okay, under 6 bad.
    pub overall: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    /// What moves, where to, how fast.
    pub does: String,
    /// What holds the body up, and how it stands at the end.
    pub stands: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct Facts {
    pub seconds: f64,
    /// Metres the hips end from where they began: forward, right.
    pub travel: [f64; 2],
    /// Fastest the hips go, m/s.
    pub top_speed: f64,
    /// Whole turn left (-) or right (+), degrees.
    pub turned: f64,
    /// Forward (+) or backward (-) somersaults, in whole turns.
    pub somersaults: f64,
    /// Cartwheel turns, right (+) or left (-).
    pub cartwheels: f64,
    /// Seconds with nothing on the floor, and the highest the hips rise
    /// in the air, metres.
    pub airtime: f64,
    pub jump_height: f64,
    pub steps: usize,
    /// Fastest hand and foot: name, m/s, seconds, height as a share of
    /// standing height.
    pub fastest_hand: Option<Peak>,
    pub fastest_foot: Option<Peak>,
    /// Highest a foot gets, as a share of standing height.
    pub highest_foot: f64,
    /// Lowest and highest hips, as a share of standing hips height.
    pub hips_low: f64,
    pub hips_high: f64,
    /// Where the hips are at the end, the same way.
    pub hips_end: f64,
    /// Share of the time on both feet, one foot, hands, nothing.
    pub both_feet: f64,
    pub one_foot: f64,
    pub on_hands: f64,
    /// Repeats a second, when it repeats (walks, claps).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeats: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Peak {
    pub what: String,
    pub speed: f64,
    pub at: f64,
    pub height: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Seen {
    /// Good or not, what it looks like, the biggest problem and its fix.
    pub verdict: String,
    pub scores: Scores,
    /// How much like a real person it moves, next to real recordings; not
    /// for animals. Low in one stretch: that stretch is what looks wrong.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub real: Option<crate::real::Real>,
    /// Real movements it looks most like, nearest first.
    pub looks_like: Vec<crate::known::Likeness>,
    pub problems: Vec<Trouble>,
    pub facts: Facts,
    /// The movement in words, stretch by stretch.
    pub timeline: Vec<Stretch>,
    /// What it holds: where it points, how fast its tip goes, how the edge
    /// meets the cut.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldSeen>,
    /// Heights over the floor in metres, at the start and the end of every
    /// stretch: hips, then the lowest points of hands and feet. A standing
    /// foot is at 0, a swinging one 0.03 to 0.12.
    pub heights: Vec<String>,
    /// Stick figures of the key moments, from the right side and the front.
    pub figures: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct HeldSeen {
    pub what: String,
    /// The hands on it.
    pub hands: String,
    /// At the start and the end of every stretch: the way it points and
    /// where its tip is (forward, up from the floor, right of the point
    /// under the hips, the way the hips face).
    pub points: Vec<String>,
    /// The tip at its fastest; `height` is a share of standing height.
    pub fastest_tip: Peak,
    /// Which way the tip goes then, and for a blade how far the edge is
    /// from leading it.
    pub cuts: String,
}

/// Everything measured once, for the words, the problems and the likeness.
pub struct Sight {
    pub m: Motion,
    pub placed: Vec<Placed>,
    pub height: f64,
    /// Standing hips height.
    pub hips: f64,
    pub feet: Vec<(usize, Vec<bool>)>,
    /// Hands on the floor.
    pub hands: Vec<(usize, Vec<bool>)>,
    pub low: Vec<f64>,
    pub mass: Vec<DVec3>,
    /// Hips facing (radians, unwrapped).
    pub facing: Vec<f64>,
    /// Turns head over heels (forward +) and sideways (right +), radians,
    /// added up from the start.
    pub over: Vec<(f64, f64)>,
}

const FPS: f64 = 60.0;

impl Sight {
    pub fn new(m: &Motion) -> Self {
        let m = m.resampled(FPS);
        let placed = m.all_placed();
        let height = m.body.height();
        let feet = contacts(&m, &placed);
        let hand_bones: Vec<usize> = (0..m.body.bones.len()).filter(|&i| stem(&m.body.bones[i].name) == "hand").collect();
        let hands = if m.body.kind == "human" {
            hand_bones
                .iter()
                .map(|&i| {
                    let p = placed.iter().map(|p| p.at[i]).collect::<Vec<_>>();
                    let v = rate(&smooth(&p, m.fps, 0.05), m.fps);
                    let on = placed
                        .iter()
                        .zip(&v)
                        .map(|(p, v)| {
                            let y = p.end(&m.body, i).y.min(p.at[i].y);
                            // A recorded hand has no palm: the wrist stays up
                            // while it carries the body.
                            let carries = || y < 0.13 * height && y < lowest(&m.body, p) + 0.02 * height && v.length() < 0.5 * height;
                            y < 0.06 * height || carries()
                        })
                        .collect();
                    (i, on)
                })
                .collect()
        } else {
            Vec::new()
        };
        let low = placed.iter().map(|p| lowest(&m.body, p)).collect();
        let weights = Weights::of(&m.body);
        let mass = placed.iter().map(|p| weights.middle(&m.body, p)).collect();
        let mut facing: Vec<f64> = Vec::with_capacity(placed.len());
        for p in &placed {
            let q = p.rot[0];
            let mut a = heading(q);
            if let Some(&l) = facing.last() {
                if q.y * q.y + q.w * q.w > 0.15 {
                    a += std::f64::consts::TAU * ((l - a) / std::f64::consts::TAU).round();
                } else {
                    a = l;
                }
            }
            facing.push(a);
        }
        let hips = m.body.bones[0].at.y;
        let mut over = vec![(0.0, 0.0)];
        for f in 1..placed.len() {
            let (a, b) = (placed[f - 1].rot[0], placed[f].rot[0]);
            let r = log(b * a.inverse());
            let level = |v: DVec3| DVec3::new(v.x, 0.0, v.z).normalize_or_zero();
            // The body's side axis stays level in a somersault; in a
            // cartwheel its front does.
            let (z, x) = (a * DVec3::Z, a * DVec3::X);
            let (p, q) = over[f - 1];
            over.push((
                p - r.dot(level(z)) * z.dot(level(z)).powi(2),
                q + r.dot(level(x)) * x.dot(level(x)).powi(2),
            ));
        }
        Self {
            m,
            placed,
            height,
            hips,
            feet,
            hands,
            low,
            mass,
            facing,
            over,
        }
    }

    pub fn frames(&self) -> usize {
        self.placed.len()
    }

    fn bone(&self, name: &str) -> Option<usize> {
        self.m.body.index(name)
    }

    fn joint(&self, i: usize) -> Vec<DVec3> {
        self.placed.iter().map(|p| p.at[i]).collect()
    }

    /// `v` in the way the body faces at frame `f`: forward, up, right.
    pub fn local(&self, f: usize, v: DVec3) -> DVec3 {
        glam::DQuat::from_rotation_y(self.facing[f]) * v
    }

    pub fn in_air(&self, f: usize) -> bool {
        self.low[f] > 0.04 * self.height && !self.hands.iter().any(|(_, on)| on[f])
    }

    /// Stretches with nothing on the floor for at least `min` seconds,
    /// each with whether it is held up there: its lowest point keeps
    /// still, as on a box, instead of flying past.
    fn off_floor(&self, min: f64) -> Vec<(usize, usize, bool)> {
        runs((0..self.frames()).map(|f| self.in_air(f)), (min * FPS) as usize)
            .into_iter()
            // A loop that never lands is a fall held for as long as needed.
            .filter(|(a, b)| !(self.m.looped && b - a == self.frames()))
            .map(|(a, b)| {
                let p: Vec<DVec3> = (a..b).map(|f| lowest_point(&self.m.body, &self.placed[f]).1).collect();
                let slow = rate(&p, FPS).iter().filter(|v| v.length() < 0.3 * self.height).count();
                (a, b, slow * 10 > (b - a) * 4 && self.falls(a, b) < 0.4)
            })
            .collect()
    }

    /// How fast the weight falls over a stretch, over gravity (1 is
    /// right): least squares on its height.
    fn falls(&self, a: usize, b: usize) -> f64 {
        let k = (b - a) as f64;
        let (mut sxx, mut sxy) = (0.0, 0.0);
        let mid = (k - 1.0) / 2.0;
        let q0 = (0..b - a).map(|i| (i as f64 - mid).powi(2)).sum::<f64>() / k;
        for i in 0..b - a {
            let x = i as f64 - mid;
            let q = x * x - q0;
            sxx += q * q;
            sxy += q * self.mass[a + i].y;
        }
        -2.0 * sxy / sxx.max(1e-9) * FPS * FPS / GRAVITY
    }

    /// Jumps and falls.
    pub fn flights(&self, min: f64) -> Vec<(usize, usize)> {
        self.off_floor(min).into_iter().filter(|x| !x.2).map(|x| (x.0, x.1)).collect()
    }

    /// A joint's three numbers per frame.
    fn turns(&self, i: usize) -> Vec<DVec3> {
        let n = self.m.body.bones.len();
        (0..self.frames())
            .map(|f| numbers(&self.m.body.bones[i].name, self.m.turns[f * n + i]))
            .collect()
    }

    /// The same for a limit check: an elbow's bend, spread and roll one
    /// after the other, as an elbow makes them.
    fn folds(&self, i: usize) -> Vec<DVec3> {
        let name = &self.m.body.bones[i].name;
        if stem(name) != "elbow" {
            return self.turns(i);
        }
        let n = self.m.body.bones.len();
        let [a, b, c] = signs(name);
        (0..self.frames())
            .map(|f| {
                let (z, x, y) = self.m.turns[f * n + i].to_euler(glam::EulerRot::ZXY);
                DVec3::new(z * a, x * b, y * c) * 180.0 / std::f64::consts::PI
            })
            .collect()
    }

    /// Turns a second of every joint, degrees.
    fn spin(&self, i: usize) -> Vec<f64> {
        let n = self.m.body.bones.len();
        let mut v: Vec<f64> = (1..self.frames())
            .map(|f| {
                log(self.m.turns[(f - 1) * n + i].inverse() * self.m.turns[f * n + i])
                    .length()
                    .to_degrees()
                    * FPS
            })
            .collect();
        v.push(v.last().copied().unwrap_or(0.0));
        v
    }
}

/// Runs of `true` at least `min` long: (from, to) frames, to exclusive.
fn runs(x: impl Iterator<Item = bool>, min: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    let mut i = 0;
    for v in x {
        match (v, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if i - s >= min.max(1) {
                    out.push((s, i));
                }
                start = None;
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(s) = start
        && i - s >= min.max(1)
    {
        out.push((s, i));
    }
    out
}

fn mean(x: &[f64]) -> f64 {
    if x.is_empty() {
        0.0
    } else {
        x.iter().sum::<f64>() / x.len() as f64
    }
}

fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
fn cent(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A bone's name in words: "right hand".
fn said(name: &str) -> String {
    let w = match stem(name) {
        "toe" => "foot",
        "leg" => "thigh",
        s => s,
    };
    match side(name) {
        Side::Left => format!("left {w}"),
        Side::Right => format!("right {w}"),
        Side::Middle => w.to_string(),
    }
}

pub fn facts(s: &Sight) -> Facts {
    let n = s.frames();
    let h = s.height;
    let hips = s.joint(0);
    let v: Vec<f64> = rate(&smooth(&hips, FPS, 0.25), FPS)
        .iter()
        .map(|v| DVec2::new(v.x, v.z).length())
        .collect();
    let d = s.local(0, hips[n - 1] - hips[0]);
    let (pitch, roll) = s.over[n - 1];
    let peak = |stems: &[&str]| -> Option<Peak> {
        let mut best: Option<Peak> = None;
        for (i, b) in s.m.body.bones.iter().enumerate() {
            if !stems.contains(&stem(&b.name)) {
                continue;
            }
            let p = s.joint(i);
            for (f, v) in rate(&smooth(&p, FPS, 0.08), FPS).iter().enumerate() {
                if best.as_ref().is_none_or(|b| v.length() > b.speed) {
                    best = Some(Peak {
                        what: said(&b.name),
                        speed: v.length(),
                        at: f as f64 / FPS,
                        height: p[f].y / h,
                    });
                }
            }
        }
        best.map(|p| Peak {
            speed: tenth(p.speed),
            at: cent(p.at),
            height: cent(p.height),
            ..p
        })
    };
    let flights = s.flights(0.08);
    let airtime = flights.iter().map(|(a, b)| (b - a) as f64 / FPS).sum::<f64>();
    let jump_height = flights
        .iter()
        .map(|&(a, b)| (a..b).map(|f| s.mass[f].y).fold(0.0, f64::max) - s.mass[a].y.min(s.mass[b.min(n) - 1].y))
        .fold(0.0, f64::max);
    let steps: usize = s
        .feet
        .iter()
        .map(|(_, on)| {
            let r = runs(on.iter().copied(), 4);
            r.len().saturating_sub(usize::from(on.first() == Some(&true)))
        })
        .sum();
    let share = |f: &dyn Fn(usize) -> bool| cent((0..n).filter(|&k| f(k)).count() as f64 / n as f64);
    let on = |k: usize| s.feet.iter().filter(|(_, c)| c[k]).count();
    let hand = |k: usize| s.hands.iter().any(|(_, c)| c[k]);
    let foot_top =
        s.m.body
            .bones
            .iter()
            .enumerate()
            .filter(|(_, b)| stem(&b.name) == "foot")
            .flat_map(|(i, _)| s.placed.iter().map(move |p| p.at[i].y))
            .fold(0.0, f64::max);
    let ys = || hips.iter().map(|p| p.y / s.hips.max(1e-6));
    Facts {
        seconds: cent(s.m.length()),
        travel: [cent(d.x), cent(d.z)],
        top_speed: tenth(v.iter().copied().fold(0.0, f64::max)),
        turned: (s.facing[n - 1] - s.facing[0]).to_degrees().round(),
        somersaults: tenth(pitch / std::f64::consts::TAU),
        cartwheels: tenth(roll / std::f64::consts::TAU),
        airtime: cent(airtime),
        jump_height: cent(jump_height),
        steps,
        fastest_hand: peak(&["hand"]),
        fastest_foot: peak(&["foot"]),
        highest_foot: cent(foot_top / h),
        hips_low: cent(ys().fold(f64::MAX, f64::min)),
        hips_high: cent(ys().fold(0.0, f64::max)),
        hips_end: cent(ys().next_back().unwrap_or(1.0)),
        both_feet: share(&|k| on(k) >= 2),
        one_foot: share(&|k| on(k) == 1),
        on_hands: share(&hand),
        repeats: repeats(s),
    }
}

/// How often the movement repeats, from how the feet and hands move
/// against the hips.
fn repeats(s: &Sight) -> Option<f64> {
    let n = s.frames();
    if n < (1.2 * FPS) as usize {
        return None;
    }
    let mut series: Vec<Vec<f64>> = Vec::new();
    for (i, b) in s.m.body.bones.iter().enumerate() {
        if !matches!(stem(&b.name), "foot" | "hand") {
            continue;
        }
        for ax in 0..2 {
            let x: Vec<f64> = (0..n)
                .map(|f| s.local(f, s.placed[f].at[i] - s.placed[f].at[0]).to_array()[ax])
                .collect();
            let m = mean(&x);
            series.push(x.iter().map(|v| v - m).collect());
        }
    }
    let score = |lag: usize| -> f64 {
        let (mut c, mut a, mut b) = (0.0, 1e-9, 1e-9);
        for x in &series {
            for f in 0..n - lag {
                c += x[f] * x[f + lag];
                a += x[f] * x[f];
                b += x[f + lag] * x[f + lag];
            }
        }
        c / (a * b).sqrt()
    };
    let top = (n * 2 / 3).min((3.0 * FPS) as usize);
    let c: Vec<f64> = (0..top).map(|l| if l < 12 { 0.0 } else { score(l) }).collect();
    (13..top.saturating_sub(1))
        .find(|&l| c[l] > 0.8 && c[l] >= c[l - 1] && c[l] >= c[l + 1] && (12..l).any(|k| c[k] < c[l] - 0.3))
        .map(|l| cent(FPS / l as f64))
}

/// Numbers that tell real movement from broken movement. Kept apart so
/// the limits can be measured on recordings.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Gauges {
    /// Fall acceleration in the longest flight over gravity (1 is right).
    pub fall: Option<f64>,
    /// Metres a second a foot on the floor slides.
    pub skate: f64,
    /// Longest time it glides: low over the floor, going somewhere, with
    /// no foot that holds. Seconds, and from when.
    pub glide: f64,
    pub glide_at: f64,
    /// Deepest below the floor, share of height, and when.
    pub sink: f64,
    pub sink_at: f64,
    /// Shake of hands and feet faster than people move, millimetres.
    pub shake: f64,
    /// Fastest turn of any joint, degrees a second, and which.
    pub snap: f64,
    pub snap_at: (String, f64),
    /// Seconds the weight stays outside the feet while barely moving.
    pub tipping: f64,
    pub tipping_at: f64,
    /// How far apart in time the joints peak in a move, seconds.
    pub spread: Option<f64>,
    /// Main joints that never move.
    pub dead: Vec<String>,
    /// Share of the time all is still between moves.
    pub still: f64,
    /// Nearest a hand or elbow comes to the middle of the trunk, share of height.
    pub through: f64,
    pub through_at: (String, f64),
    /// Loop: jump of the pose over the seam against its usual frame step.
    pub seam: Option<f64>,
    /// Fastest hand, foot, head: m/s for a body of 1.75 m.
    pub hand_speed: f64,
    pub foot_speed: f64,
    /// Fastest change of the whole body's speed: m/s within 0.1 s, for a
    /// body of 1.75 m, and when.
    pub jolt: f64,
    pub jolt_at: f64,
    /// Share of the time on the floor in which every foot down there slides
    /// along, while the body goes somewhere.
    pub slip: f64,
}

pub fn gauges(s: &Sight) -> Gauges {
    let n = s.frames();
    let h = s.height;
    let to_person = 1.75 / h;
    let mut g = Gauges {
        sink: -s.low.iter().copied().fold(0.0, f64::min) / h,
        through: 1.0,
        ..Default::default()
    };
    if let Some(f) = (0..n).min_by(|&a, &b| s.low[a].total_cmp(&s.low[b])) {
        g.sink_at = f as f64 / FPS;
    }
    // Falls: the curve of the weight's height while in the air.
    if let Some(&(a, b)) = s.flights(0.2).iter().max_by_key(|(a, b)| b - a) {
        // Small bodies fall as fast as big ones.
        g.fall = Some(s.falls(a, b));
    }
    // Sliding feet: the part of the foot nearest the floor.
    let (mut slid, mut held) = (0.0, 0.0);
    let animal = s.m.body.kind != "human";
    let h_feet = s.m.body.stance();
    let under = |i: usize, f: usize| s.placed[f].at[i].y.min(s.placed[f].end(&s.m.body, i).y);
    for (i, on) in &s.feet {
        // Many legs step low: one on its way up or down is not standing.
        let floor = (0..n).map(|f| under(*i, f)).fold(f64::MAX, f64::min);
        let stands = |f: usize| on[f] && (!animal || under(*i, f) < floor + 0.012 * h_feet);
        for f in 1..n {
            if stands(f) && stands(f - 1) {
                let (p, q) = (&s.placed[f - 1], &s.placed[f]);
                let heel = p.at[*i].y < p.end(&s.m.body, *i).y;
                let d = if heel {
                    q.at[*i] - p.at[*i]
                } else {
                    q.end(&s.m.body, *i) - p.end(&s.m.body, *i)
                };
                slid += DVec2::new(d.x, d.z).length();
                held += 1.0 / FPS;
            }
        }
    }
    g.skate = if held > 0.15 { slid / held * to_person } else { 0.0 };
    let going = rate(&smooth(&s.mass, FPS, 0.2), FPS);
    let gliding = (0..n).map(|f| {
        let away = DVec2::new(going[f].x, going[f].z).length() * to_person > 0.4;
        let held = s.feet.iter().chain(&s.hands).any(|(_, on)| on[f]);
        away && !held && s.low[f] < 0.025 * h && s.placed[f].at[0].y > 0.6 * s.hips
    });
    if let Some(&(a, b)) = runs(gliding, 1).iter().max_by_key(|(a, b)| b - a) {
        g.glide = (b - a) as f64 / FPS;
        g.glide_at = a as f64 / FPS;
    }
    // Jolts: the weight cannot change its speed at once.
    let v = rate(&smooth(&s.mass, FPS, 0.034), FPS);
    for f in 3..n.saturating_sub(3) {
        let d = (v[f + 3] - v[f - 3]).length() * to_person.min(1.0);
        if d > g.jolt {
            g.jolt = d;
            g.jolt_at = f as f64 / FPS;
        }
    }
    let (mut down, mut loose) = (0, 0);
    for f in 0..n {
        let away = DVec2::new(going[f].x, going[f].z).length() * to_person > 1.0;
        let low = s.feet.iter().any(|(i, _)| under(*i, f) < 0.015 * h_feet);
        if away && low && s.placed[f].at[0].y > 0.6 * s.hips {
            down += 1;
            loose += usize::from(!s.feet.iter().chain(&s.hands).any(|(_, on)| on[f]));
        }
    }
    g.slip = if down >= 9 { loose as f64 / down as f64 } else { 0.0 };
    // Shake.
    let mut shake: f64 = 0.0;
    for (i, b) in s.m.body.bones.iter().enumerate() {
        let st = stem(&b.name);
        if !matches!(st, "hand" | "foot" | "head") {
            continue;
        }
        let p = s.joint(i);
        let q = smooth(&p, FPS, 0.1);
        let v = rate(&q, FPS);
        // What the average leaves out, where it lasts: a strike is sharp
        // for a moment, shaking goes on.
        let r: Vec<DVec3> = p.iter().zip(&q).map(|(a, b)| *a - *b).collect();
        let r2 = smooth(&r, FPS, 0.1);
        let mut off: Vec<f64> = r
            .iter()
            .zip(&r2)
            .skip(3)
            .take(n.saturating_sub(6))
            .map(|(a, b)| a.distance(*b))
            .collect();
        off.sort_by(f64::total_cmp);
        if !off.is_empty() {
            // Fast moves leave some of this too: 2 mm for every m/s.
            let speed = v.iter().map(|v| v.length()).sum::<f64>() / n as f64;
            shake = shake.max((off[off.len() * 6 / 10] * 1000.0 - 2.0 * speed) * to_person);
        }
        let top = v.iter().map(|v| v.length()).fold(0.0, f64::max) * to_person;
        match st {
            "hand" => g.hand_speed = g.hand_speed.max(top),
            "foot" => g.foot_speed = g.foot_speed.max(top),
            _ => {}
        }
    }
    g.shake = shake;
    // Joint speeds: the fastest, the ones that never move, how they overlap.
    let main = ["spine", "chest", "neck", "head", "arm", "elbow", "leg", "knee"];
    let mut spins: Vec<Vec<f64>> = Vec::new();
    for (i, b) in s.m.body.bones.iter().enumerate() {
        let v = s.spin(i);
        for (f, x) in v.iter().enumerate() {
            // Wrists and ankles of recordings flip over; the big joints tell.
            if *x > g.snap && main.contains(&stem(&b.name)) {
                g.snap = *x;
                g.snap_at = (said(&b.name), f as f64 / FPS);
            }
        }
        if main.contains(&stem(&b.name)) {
            spins.push(v);
        }
    }
    if s.m.body.kind == "human" {
        for word in ["spine", "head", "arm_l", "arm_r", "elbow_l", "elbow_r", "leg_l", "leg_r"] {
            // The trunk counts as moving when any of its bones does.
            let group: Vec<usize> = (0..s.m.body.bones.len())
                .filter(|&i| {
                    let n = &s.m.body.bones[i].name;
                    match word {
                        "spine" => matches!(stem(n), "spine" | "chest"),
                        "head" => matches!(stem(n), "head" | "neck"),
                        w => n == w,
                    }
                })
                .collect();
            let moved = group.iter().any(|&i| {
                let t = s.turns(i);
                t.iter().any(|v| v.distance(t[0]) > 1.0)
            });
            if !group.is_empty() && !moved {
                g.dead.push(word.replace("_l", " left").replace("_r", " right"));
            }
        }
        // A hand or elbow inside the trunk.
        if let (Some(hip), Some(chest)) = (Some(0), s.bone("neck")) {
            for name in ["hand_l", "hand_r", "elbow_l", "elbow_r"] {
                let Some(i) = s.bone(name) else { continue };
                for (f, p) in s.placed.iter().enumerate() {
                    let (a, b) = (p.at[hip], p.at[chest]);
                    let ab = b - a;
                    let u = ((p.at[i] - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                    let d = p.at[i].distance(a + ab * u) / h;
                    if d < g.through {
                        g.through = d;
                        g.through_at = (said(name), f as f64 / FPS);
                    }
                }
            }
        }
    }
    let total: Vec<f64> = (0..n).map(|f| spins.iter().map(|v| v[f]).sum::<f64>()).collect();
    let top = total.iter().copied().fold(0.0, f64::max);
    g.still = total.iter().filter(|&&x| x < 0.02 * top).count() as f64 / n as f64;
    g.spread = spread(&spins, &total);
    // Tipping over: the weight outside what stands on the floor, slowly.
    let v = rate(&smooth(&s.mass, FPS, 0.2), FPS);
    let tip: Vec<f64> = (0..n)
        .map(|f| {
            if DVec2::new(v[f].x, v[f].z).length() > 0.25 * h / 1.75 || v[f].y.abs() > 0.3 {
                return 0.0;
            }
            outside(s, f)
        })
        .collect();
    if let Some(&(a, b)) = runs(tip.iter().map(|d| *d > 0.05 * h), 1).iter().max_by_key(|(a, b)| b - a) {
        g.tipping = (b - a) as f64 / FPS;
        g.tipping_at = a as f64 / FPS;
    }
    if s.m.looped && n > 3 {
        let step = |a: usize, b: usize| -> f64 {
            let k = s.m.body.bones.len();
            (0..k)
                .map(|i| log(s.m.turns[a * k + i].inverse() * s.m.turns[b * k + i]).length().to_degrees())
                .fold(0.0, f64::max)
                + (s.placed[a].at[0].y - s.placed[b].at[0].y).abs() * 100.0
        };
        let mut usual: Vec<f64> = (1..n).map(|f| step(f - 1, f)).collect();
        usual.sort_by(f64::total_cmp);
        let u = usual[(usual.len() - 1) * 9 / 10].max(0.5);
        // A loop that climbs goes on from where it is.
        let ys = s.placed.iter().map(|p| p.at[0].y);
        let (lo, hi) = ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
        let rise = (s.placed[n - 1].at[0].y - s.placed[0].at[0].y).abs();
        let climbed = if rise > 0.15 && hi - lo < 1.2 * rise { rise * 100.0 } else { 0.0 };
        g.seam = Some((step(n - 1, 0) - climbed) / u);
    }
    g
}

/// How far the weight is outside the points on the floor, metres.
fn outside(s: &Sight, f: usize) -> f64 {
    let p = &s.placed[f];
    let mut pts: Vec<DVec2> = Vec::new();
    for i in 0..s.m.body.bones.len() {
        for q in [p.at[i], p.end(&s.m.body, i)] {
            if q.y < 0.06 * s.height {
                pts.push(DVec2::new(q.x, q.z));
            }
        }
    }
    if pts.is_empty() {
        return 0.0;
    }
    let c = DVec2::new(s.mass[f].x, s.mass[f].z);
    // Outside a set of points in some direction: the most separating one.
    let mut worst = f64::MIN;
    for k in 0..24 {
        let a = k as f64 / 24.0 * std::f64::consts::TAU;
        let d = DVec2::new(a.cos(), a.sin());
        let edge = pts.iter().map(|p| p.dot(d)).fold(f64::MIN, f64::max);
        worst = worst.max(c.dot(d) - edge);
    }
    // Feet have some width.
    (worst - 0.02 * s.height).max(0.0)
}

/// The usual spread of the times the joints peak, over the moves.
fn spread(spins: &[Vec<f64>], total: &[f64]) -> Option<f64> {
    let moves = split(total);
    let mut out = Vec::new();
    for (a, b) in moves {
        let mut times = Vec::new();
        for v in spins {
            let Some(k) = (a..b).max_by(|&x, &y| v[x].total_cmp(&v[y])) else {
                continue;
            };
            if v[k] > 25.0 && k > a && k + 1 < b {
                times.push(k as f64 / FPS);
            }
        }
        if times.len() >= 4 {
            let m = mean(&times);
            out.push((mean(&times.iter().map(|t| (t - m) * (t - m)).collect::<Vec<_>>())).sqrt());
        }
    }
    out.sort_by(f64::total_cmp);
    (!out.is_empty()).then(|| out[out.len() / 2])
}

/// Cut a movement where it slows down: (from, to) frames.
fn split(total: &[f64]) -> Vec<(usize, usize)> {
    let n = total.len();
    let w = 7usize;
    let x: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(w), (i + w + 1).min(n));
            mean(&total[a..b])
        })
        .collect();
    let top = x.iter().copied().fold(0.0, f64::max).max(1e-9);
    let mut cuts = vec![0usize];
    let gap = (0.22 * FPS) as usize;
    let mut peak = 0.0f64;
    for i in 1..n.saturating_sub(1) {
        peak = peak.max(x[i]);
        let low = x[i] <= x[i - 1] && x[i] < x[i + 1];
        // Slow against the move before it and the one after.
        let next = x[i..(i + 45).min(n)].iter().copied().fold(0.0, f64::max);
        if low && x[i] < 0.72 * peak && x[i] < 0.72 * next.max(0.05 * top) && i - cuts[cuts.len() - 1] >= gap && n - i >= gap {
            cuts.push(i);
            peak = 0.0;
        }
    }
    cuts.push(n.saturating_sub(1).max(1));
    cuts.windows(2).map(|w| (w[0], w[1])).collect()
}

fn zone(y: f64) -> &'static str {
    match y {
        y if y < 0.08 => "on the floor",
        y if y < 0.2 => "at shin height",
        y if y < 0.36 => "at knee height",
        y if y < 0.56 => "at hip height",
        y if y < 0.68 => "at the waist",
        y if y < 0.80 => "at chest height",
        y if y < 0.88 => "at shoulder height",
        y if y < 1.02 => "at head height",
        _ => "overhead",
    }
}

/// Where something is from the body's middle: "in front", "behind"...
fn place_word(d: DVec3, h: f64, who: Side) -> &'static str {
    let out = match who {
        Side::Left => -d.z,
        _ => d.z,
    } / h;
    let x = d.x / h;
    if x > 0.14 && x > out.abs() * 0.7 {
        if out < -0.08 { "in front, across the body" } else { "in front" }
    } else if x < -0.12 && -x > out.abs() * 0.7 {
        "behind"
    } else if out > 0.2 {
        "out to the side"
    } else if out < -0.06 {
        "across the body"
    } else {
        "close to the body"
    }
}

fn way(d: DVec3) -> String {
    let l = d.length().max(1e-9);
    let mut w = Vec::new();
    for (v, a, b) in [(d.x, "forward", "back"), (d.y, "up", "down"), (d.z, "right", "left")] {
        if v.abs() > 0.45 * l {
            w.push(if v > 0.0 { a } else { b });
        }
    }
    w.join(" and ")
}

/// How the body stands at a frame, in words.
fn stance(s: &Sight, f: usize) -> String {
    let p = &s.placed[f];
    let h = s.height;
    let mut w: Vec<String> = Vec::new();
    let on: Vec<String> = s
        .feet
        .iter()
        .filter(|(_, c)| c[f])
        .map(|(i, _)| said(&s.m.body.bones[*i].name))
        .collect();
    let hands: Vec<String> = s
        .hands
        .iter()
        .filter(|(_, c)| c[f])
        .map(|(i, _)| said(&s.m.body.bones[*i].name))
        .collect();
    let up = (p.rot[0] * DVec3::Y).y;
    let hip = p.at[0].y / s.hips.max(1e-6);
    let base = if s.in_air(f) {
        "in the air".to_string()
    } else if s.m.body.kind == "human" && hip < 0.32 && up.abs() < 0.6 {
        "lying on the floor".into()
    } else if s.m.body.kind == "human" && hip < 0.3 {
        "sitting on the floor".into()
    } else if !on.is_empty() || !hands.is_empty() {
        let feet = match on.len() {
            0 => String::new(),
            1 => format!("on the {}", on[0]),
            2 if s.feet.len() == 2 => "on both feet".into(),
            k => format!("on {k} feet"),
        };
        let hs = match hands.len() {
            0 => String::new(),
            1 => format!("the {}", hands[0]),
            _ => "both hands".into(),
        };
        match (feet.is_empty(), hs.is_empty()) {
            (false, false) => format!("{feet} and {hs}"),
            (true, false) => format!("on {hs}"),
            _ => feet,
        }
    } else {
        "feet passing over the floor".into()
    };
    w.push(base);
    if up < -0.5 {
        w.push("upside down".into());
    } else if s.m.body.kind == "human" {
        if hip < 0.62 {
            w.push("deep crouch".into());
        } else if hip < 0.86 {
            w.push("knees bent low".into());
        }
        if let Some(neck) = s.bone("neck") {
            let d = s.local(f, p.at[neck] - p.at[0]);
            let (fwd, right) = (d.x.atan2(d.y).to_degrees(), d.z.atan2(d.y).to_degrees());
            if up > 0.0 {
                if fwd.abs() > 14.0 {
                    w.push(format!(
                        "leaning {} {:.0} degrees",
                        if fwd > 0.0 { "forward" } else { "back" },
                        fwd.abs()
                    ));
                }
                if right.abs() > 14.0 {
                    w.push(format!(
                        "leaning {} {:.0} degrees",
                        if right > 0.0 { "right" } else { "left" },
                        right.abs()
                    ));
                }
            }
        }
        for name in ["hand_l", "hand_r"] {
            let Some(i) = s.bone(name) else { continue };
            let mid = p.at[0].lerp(p.at[s.bone("neck").unwrap_or(0)], 0.5);
            let y = p.at[i].y / h;
            w.push(format!(
                "{} {} {}",
                said(name),
                zone(y),
                place_word(s.local(f, p.at[i] - mid), h, side(name))
            ));
        }
    }
    w.join(", ")
}

/// What one stretch does: the parts that move most, in words.
fn action(s: &Sight, a: usize, b: usize) -> String {
    let h = s.height;
    let mut parts: Vec<(f64, String)> = Vec::new();
    let hips = s.joint(0);
    let person = 1.75 / h;
    for (i, bone) in s.m.body.bones.iter().enumerate() {
        let st = stem(&bone.name);
        if !matches!(st, "hand" | "foot") {
            continue;
        }
        let rel: Vec<DVec3> = (a..=b).map(|f| s.placed[f].at[i] - hips[f]).collect();
        let v = rate(&smooth(&rel, FPS, 0.08), FPS);
        let (k, top) = v
            .iter()
            .map(|v| v.length())
            .enumerate()
            .fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
        let top = top * person;
        // Slow is still a move when it gets somewhere.
        if top < 0.6 && rel[rel.len() - 1].distance(rel[0]) < 0.12 * h {
            continue;
        }
        let f = a + k;
        // The way it goes around its fastest moment.
        let (k0, k1) = (k.saturating_sub(8), (k + 8).min(rel.len() - 1));
        let d = s.local(f, rel[k1] - rel[k0]);
        let mid_name = if st == "hand" {
            bone.name.replace("hand", "elbow")
        } else {
            bone.name.replace("foot", "knee")
        };
        let fold: Option<(f64, f64)> = s.bone(&mid_name).map(|j| {
            let t = s.turns(j);
            (t[a + k0].x, t[a + k1].x)
        });
        let opens = fold.map_or(0.0, |(x, y)| x - y);
        let whole = s.placed[f].at[i];
        let y = whole.y / h;
        let mut end = f;
        // Where it gets: the furthest from the hips soon after.
        for g in f..=(f + 14).min(b) {
            if s.placed[g].at[i].distance(hips[g]) > s.placed[end].at[i].distance(hips[end]) {
                end = g;
            }
        }
        let at = s.placed[end].at[i].y / h;
        let verb = match st {
            "foot" if top > 3.5 && (at > 0.3 || y > 0.3) && d.x.abs() + d.z.abs() > 0.1 * h => {
                if opens > 35.0 {
                    "kicks"
                } else {
                    "swings"
                }
            }
            "foot" if d.y > 0.0 && d.y > d.x.abs() => "lifts",
            "foot" if d.y < 0.0 && -d.y > d.x.abs() => "comes down",
            "foot" if on_floor(s, i, f) => "pushes",
            "foot" => "steps",
            _ if top > 3.0 && opens > 30.0 && d.x > 0.0 && d.x > d.y.abs() => "punches",
            _ if opens > 30.0 && d.length() > 0.12 * h => "reaches",
            _ if opens < -30.0 => "pulls in",
            _ if d.y > 0.7 * d.length() => "rises",
            _ if -d.y > 0.7 * d.length() => "drops",
            _ => "swings",
        };
        let to = if matches!(verb, "steps" | "pushes" | "comes down") || at < 0.08 {
            String::new()
        } else {
            format!(" to {}", zone(at).trim_start_matches("at ").trim_start_matches("on "))
        };
        let dir = way(d);
        let bend = match fold {
            Some((x, y)) if (x - y).abs() > 25.0 => {
                format!(", {} {:.0} to {:.0} degrees", if st == "hand" { "elbow" } else { "knee" }, x, y)
            }
            _ => String::new(),
        };
        let dir = if verb == "comes down" {
            dir.replace(" and down", "").replace("down and ", "").replace("down", "")
        } else {
            dir
        };
        let dir = if dir.is_empty() { String::new() } else { format!(" {dir}") };
        parts.push((
            top * if st == "foot" { 1.1 } else { 1.0 },
            format!(
                "{} {verb}{dir}{to} ({:.1} m/s at {:.2} s{bend})",
                said(&bone.name),
                top / person,
                f as f64 / FPS
            ),
        ));
    }
    parts.sort_by(|x, y| y.0.total_cmp(&x.0));
    let most = parts.first().map_or(0.0, |p| p.0);
    let keep = if s.feet.len() > 2 { 4 } else { 3 };
    let mut w: Vec<String> = parts.into_iter().filter(|p| p.0 > 0.35 * most).take(keep).map(|p| p.1).collect();
    // The body as a whole.
    let d = s.local(a, hips[b] - hips[a]);
    let t = (b - a) as f64 / FPS;
    let turned = (s.facing[b] - s.facing[a]).to_degrees();
    if turned.abs() > 25.0 {
        w.push(format!(
            "body turns {} {:.0} degrees",
            if turned > 0.0 { "right" } else { "left" },
            turned.abs()
        ));
    }
    if let Some(neck) = s.bone("neck").filter(|_| s.m.body.kind == "human") {
        let lean = |f: usize| {
            let d = s.local(f, s.placed[f].at[neck] - s.placed[f].at[0]);
            (
                d.x.atan2(d.y).to_degrees(),
                d.z.atan2(d.y).to_degrees(),
                (s.placed[f].rot[0] * DVec3::Y).y,
            )
        };
        let (p, q) = (lean(a), lean(b));
        if p.2 > 0.3 && q.2 > 0.3 {
            for (x, up, down) in [(q.0 - p.0, "forward", "back"), (q.1 - p.1, "right", "left")] {
                if x.abs() > 12.0 {
                    w.push(format!("trunk leans {} by {:.0} degrees", if x > 0.0 { up } else { down }, x.abs()));
                }
            }
        }
    }
    let (pitch, roll) = ((s.over[b].0 - s.over[a].0).to_degrees(), (s.over[b].1 - s.over[a].1).to_degrees());
    if pitch.abs() > 100.0 && pitch.abs() > roll.abs() {
        w.insert(
            0,
            format!(
                "body flips {} {:.0} degrees head over heels",
                if pitch > 0.0 { "forward" } else { "backward" },
                pitch.abs()
            ),
        );
    } else if roll.abs() > 100.0 {
        w.insert(
            0,
            format!(
                "body wheels sideways to the {} {:.0} degrees",
                if roll > 0.0 { "right" } else { "left" },
                roll.abs()
            ),
        );
    }
    let flat = DVec3::new(d.x, 0.0, d.z);
    if flat.length() > 0.12 * h {
        w.push(format!(
            "body moves {:.2} m {} ({:.1} m/s)",
            flat.length(),
            way(flat),
            flat.length() / t.max(0.02)
        ));
    }
    if d.y.abs() > 0.06 * h {
        w.push(format!("hips {} {:.2} m", if d.y > 0.0 { "rise" } else { "sink" }, d.y.abs()));
    }
    if w.is_empty() { "holds almost still".into() } else { w.join("; ") }
}

fn on_floor(s: &Sight, bone: usize, f: usize) -> bool {
    let kids: Vec<usize> = s.m.body.children(bone).collect();
    s.feet.iter().any(|(i, on)| (*i == bone || kids.contains(i)) && on[f])
}

/// Degrees the edge is off the way the tip goes at frame `f`, when it goes
/// somewhere across the blade.
fn edge_off(s: &Sight, h: &Held, v: DVec3, f: usize) -> Option<f64> {
    let p = &s.placed[f];
    let way = h.way(p);
    let across = v - way * v.dot(way);
    // A thrust goes along the blade and cuts with the point.
    (across.length() > 0.7 * v.length()).then(|| h.edge(p).angle_between(across).to_degrees())
}

/// The tip of a held thing: its way over time, and its fastest frame.
fn tips(s: &Sight, h: &Held) -> (Vec<DVec3>, usize) {
    let tip: Vec<DVec3> = s.placed.iter().map(|p| h.tip(p)).collect();
    let v = rate(&smooth(&tip, FPS, 0.034), FPS);
    let f = (0..v.len()).max_by(|&a, &b| v[a].length().total_cmp(&v[b].length())).unwrap_or(0);
    (v, f)
}

/// A direction in words with its rise: "forward and left, 30 degrees up".
fn pointing(d: DVec3) -> String {
    let up = d.y.clamp(-1.0, 1.0).asin().to_degrees();
    if up > 75.0 {
        return "straight up".into();
    }
    if up < -75.0 {
        return "straight down".into();
    }
    let flat = DVec2::new(d.x, d.z).normalize_or_zero();
    let mut w = Vec::new();
    if flat.x.abs() > 0.38 {
        w.push(if flat.x > 0.0 { "forward" } else { "back" });
    }
    if flat.y.abs() > 0.38 {
        w.push(if flat.y > 0.0 { "right" } else { "left" });
    }
    let rise = match up.round() {
        u if u >= 8.0 => format!(", {u:.0} degrees up"),
        u if u <= -8.0 => format!(", {:.0} degrees down", -u),
        _ => ", level".into(),
    };
    w.join(" and ") + &rise
}

fn held(s: &Sight, moments: &[usize]) -> Vec<HeldSeen> {
    let name = |i: usize| said(&s.m.body.bones[i].name);
    s.m.body
        .held
        .iter()
        .map(|h| {
            let (v, top) = tips(s, h);
            let goes = s.local(top, v[top]);
            let speed = v[top].length();
            let mut cuts = if speed < 0.5 {
                "the tip hardly moves".to_string()
            } else {
                format!("the tip goes {}", pointing(goes / speed))
            };
            if h.blade
                && speed >= 2.0
                && let Some(off) = edge_off(s, h, v[top], top)
            {
                cuts += &format!("; the edge is {off:.0} degrees off that way (0 cuts, 90 slaps with the flat)");
            }
            HeldSeen {
                what: h.name.clone(),
                hands: std::iter::once(h.hand)
                    .chain(h.also.iter().map(|o| o.hand))
                    .map(name)
                    .collect::<Vec<_>>()
                    .join(", "),
                points: moments
                    .iter()
                    .map(|&f| {
                        let p = &s.placed[f];
                        let t = s.local(f, h.tip(p) - p.at[0]);
                        let edge = if h.blade {
                            format!(", edge {}", pointing(s.local(f, h.edge(p))))
                        } else {
                            String::new()
                        };
                        format!(
                            "{:.2} s: {}, tip at {:.2},{:.2},{:.2}{edge}",
                            f as f64 / FPS,
                            pointing(s.local(f, h.way(p))),
                            t.x,
                            h.tip(p).y,
                            t.z
                        )
                    })
                    .collect(),
                fastest_tip: Peak {
                    what: h.name.clone(),
                    speed: tenth(speed),
                    at: cent(top as f64 / FPS),
                    height: cent(h.tip(&s.placed[top]).y / s.height),
                },
                cuts,
            }
        })
        .collect()
}

/// The nearest two stretches `a..b` and `c..d` come to each other.
pub(crate) fn gap(a: DVec3, b: DVec3, c: DVec3, d: DVec3) -> f64 {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, uv, vv, uw, vw) = (u.dot(u), u.dot(v), v.dot(v), u.dot(w), v.dot(w));
    let onto = |p: DVec3, a: DVec3, u: DVec3, uu: f64| p.distance(a + u * ((p - a).dot(u) / uu.max(1e-12)).clamp(0.0, 1.0));
    let mut best = onto(a, c, v, vv)
        .min(onto(b, c, v, vv))
        .min(onto(c, a, u, uu))
        .min(onto(d, a, u, uu));
    let det = uu * vv - uv * uv;
    if det > 1e-12 {
        let (s, t) = ((uv * vw - vv * uw) / det, (uu * vw - uv * uw) / det);
        if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
            best = best.min((a + u * s).distance(c + v * t));
        }
    }
    best
}

fn held_problems(s: &Sight, add: &mut impl FnMut(&'static str, &'static str, String, &str)) {
    let bones = &s.m.body.bones;
    let secs = |f: usize| f as f64 / FPS;
    for h in &s.m.body.held {
        // Through the body: head, trunk and thighs, with their thickness.
        let trunk = [
            ("neck", "head", 0.045),
            ("hips", "neck", 0.055),
            ("leg_l", "knee_l", 0.03),
            ("leg_r", "knee_r", 0.03),
        ];
        let mut worst: Option<(f64, usize, &str)> = None;
        for (from, to, thick) in trunk {
            let (Some(a), Some(b)) = (s.bone(from), s.bone(to)) else { continue };
            for (f, p) in s.placed.iter().enumerate() {
                let end = if to == "head" { p.end(&s.m.body, b) } else { p.at[b] };
                let way = h.way(p);
                // What is in the fist is where the hand is.
                let near = 0.06_f64.min(h.length * 0.5);
                let mut d = gap(h.fist(p) + way * near, h.tip(p), p.at[a], end);
                if h.butt > near {
                    d = d.min(gap(h.fist(p) - way * near, h.end(p), p.at[a], end));
                }
                let deep = thick * s.height - d;
                if deep > 0.0 && worst.is_none_or(|w| deep > w.0) {
                    worst = Some((
                        deep,
                        f,
                        if to == "head" {
                            "head"
                        } else if to == "neck" {
                            "trunk"
                        } else {
                            "thigh"
                        },
                    ));
                }
            }
        }
        if let Some((deep, f, what)) = worst {
            add(
                if deep > 0.03 * s.height { "bad" } else { "warn" },
                "through_body",
                format!("the {} goes through the {what} at {:.2} s", h.name, secs(f)),
                &format!("point it past the body there (`{} to=`), or move the hand further out", h.name),
            );
        }
        let low = |f: usize| h.tip(&s.placed[f]).y.min(h.end(&s.placed[f]).y);
        if let Some(f) = (0..s.frames()).min_by(|&a, &b| low(a).total_cmp(&low(b)))
            && low(f) < -0.03
        {
            add(
                if low(f) < -0.15 { "bad" } else { "warn" },
                "in_the_floor",
                format!("the {} is {:.2} m under the floor at {:.2} s", h.name, -low(f), secs(f)),
                &format!("point it higher there (`{} to=`), or raise the hand", h.name),
            );
        }
        for (hand, thing) in std::iter::once((h.hand, None)).chain(h.also.iter().map(|o| (o.hand, Some(o)))) {
            if s.m.body.kind != "human" {
                continue;
            }
            let held = |f: usize| thing.and_then(|o| o.span).is_none_or(|(a, b)| (a..=b).contains(&secs(f)));
            let over = |v: DVec3| {
                let out = |x: f64, (lo, hi): (f64, f64)| (lo - x).max(x - hi);
                out(v.x, WRIST[0]).max(out(v.y, WRIST[1]))
            };
            let t = s.turns(hand);
            if let Some(f) = (0..t.len()).filter(|&f| held(f)).max_by(|&a, &b| over(t[a]).total_cmp(&over(t[b])))
                && over(t[f]) > 6.0
            {
                add(
                    if over(t[f]) > 30.0 { "bad" } else { "warn" },
                    "beyond_joint",
                    format!(
                        "the {} bends {:.0} degrees further than a wrist goes to hold the {} at {:.2} s",
                        said(&bones[hand].name),
                        over(t[f]),
                        h.name,
                        secs(f)
                    ),
                    "put the hand elsewhere (at=) so the forearm comes more square to it, leave the arm's twist out so the elbow may swing, or set angle= at the hold (25 lies along the forearm, 90 square)",
                );
            }
            if let Some(o) = thing {
                let off = |f: usize| {
                    let p = &s.placed[f];
                    (p.at[o.hand] + p.rot[o.hand] * o.grasp.palm).distance(h.fist(p) + h.way(p) * o.at)
                };
                let inside = |f: usize| o.span.is_none_or(|(a, b)| secs(f) > a + 0.02 && secs(f) < b - 0.02);
                if let Some(f) = (0..s.frames()).filter(|&f| inside(f)).max_by(|&a, &b| off(a).total_cmp(&off(b)))
                    && off(f) > 0.03
                {
                    add(
                        if off(f) > 0.12 { "bad" } else { "warn" },
                        "lost_grip",
                        format!(
                            "the {} is {:.2} m short of the {} at {:.2} s",
                            said(&bones[hand].name),
                            off(f),
                            h.name,
                            secs(f)
                        ),
                        "bring the first hand nearer to that shoulder, turn the chest, or end the grip before (a span: grip hand_l sword 0-0.8)",
                    );
                }
            }
        }
        if h.blade {
            let (v, top) = tips(s, h);
            if v[top].length() > 5.0
                && let Some(off) = edge_off(s, h, v[top], top)
                && off > 35.0
            {
                add(
                    if off > 70.0 { "bad" } else { "warn" },
                    "edge_off",
                    format!(
                        "the {} cuts with its edge {off:.0} degrees off the way it goes, {:.1} m/s at {:.2} s",
                        h.name,
                        v[top].length(),
                        secs(top)
                    ),
                    &format!(
                        "say where the edge faces in the beats around it: `{} to=front edge=down` for a cut downwards, edge=left for one to the left",
                        h.name
                    ),
                );
            }
        }
    }
}

/// Stick figure of one frame from the right side and the front.
pub fn figure(s: &Sight, f: usize) -> String {
    const W: usize = 21;
    const H: usize = 13;
    let p = &s.placed[f];
    let h = s.height;
    let cell = h * 1.25 / H as f64;
    let mut grids = [[[' '; W]; H], [[' '; W]; H]];
    let c = p.at[0];
    let floor = 0.0;
    for (view, g) in grids.iter_mut().enumerate() {
        let mut dot = |q: DVec3, ch: char, over: bool| {
            let d = s.local(f, q - c);
            let across = if view == 0 { d.x } else { -d.z };
            // Characters are about twice as high as wide.
            let x = (across / cell * 2.0 + W as f64 / 2.0).floor();
            let y = H as f64 - 1.0 - ((q.y - floor) / cell).floor();
            if x >= 0.0 && y >= 0.0 && (x as usize) < W && (y as usize) < H {
                let e = &mut g[y as usize][x as usize];
                if *e == ' ' || over {
                    *e = ch;
                }
            }
        };
        for pass in 0..3 {
            for (i, b) in s.m.body.bones.iter().enumerate() {
                let ch = match side(&b.name) {
                    Side::Left => 'l',
                    Side::Right => 'r',
                    Side::Middle => '#',
                };
                let order = match (side(&b.name), view) {
                    (Side::Left, _) => 0,
                    (Side::Middle, _) => 1,
                    _ => 2,
                };
                if order != pass {
                    continue;
                }
                let mut ends: Vec<DVec3> =
                    s.m.body
                        .children(i)
                        .filter(|&k| side(&s.m.body.bones[k].name) == side(&b.name))
                        .map(|k| p.at[k])
                        .collect();
                if b.tip.is_some() {
                    ends.push(p.end(&s.m.body, i));
                }
                for e in ends {
                    for k in 0..=12 {
                        dot(p.at[i].lerp(e, k as f64 / 12.0), ch, true);
                    }
                }
                if stem(&b.name) == "hand" {
                    dot(p.end(&s.m.body, i), ch.to_ascii_uppercase(), true);
                }
            }
        }
        for h in &s.m.body.held {
            for k in 0..=16 {
                dot(h.end(p).lerp(h.tip(p), k as f64 / 16.0), '*', false);
            }
        }
        if let Some(i) = s.bone("head") {
            dot(p.at[i].lerp(p.end(&s.m.body, i), 0.6), 'O', true);
        }
    }
    let mut out = format!(
        "{:.2} s   side (faces right)      front (its right hand is on your left)\n",
        f as f64 / FPS
    );
    for y in 0..H {
        let a: String = grids[0][y].iter().collect();
        let b: String = grids[1][y].iter().collect();
        out.push_str(format!("  {a}   {b}").trim_end());
        out.push('\n');
    }
    out.push_str(&format!("  {}   {}\n", "=".repeat(W), "=".repeat(W)));
    out
}

/// What is wrong with a movement.
fn problems(s: &Sight, g: &Gauges, f: &Facts, meant: Option<&str>) -> Vec<Trouble> {
    let mut out: Vec<Trouble> = Vec::new();
    let mut add = |level, kind, what: String, fix: &str| {
        out.push(Trouble {
            level,
            kind,
            what,
            fix: fix.into(),
        })
    };
    let human = s.m.body.kind == "human";
    let climbs = meant == Some("climb");
    if human {
        for (i, b) in s.m.body.bones.iter().enumerate() {
            let Some(l) = norms::limits(stem(&b.name)) else { continue };
            let t = s.folds(i);
            for (c, (lo, hi)) in l.iter().enumerate() {
                let (mut over, mut when, mut val) = (0.0, 0, 0.0);
                for (k, v) in t.iter().enumerate() {
                    // A turn of 182 one way reads as 178 the other way.
                    let far = |v: DVec3| {
                        (0..3)
                            .map(|c| (l[c].0 - v.to_array()[c]).max(v.to_array()[c] - l[c].1))
                            .fold(0.0, f64::max)
                    };
                    let round = *v * (1.0 - 360.0 / v.length().max(1e-6));
                    let v = if far(round) < far(*v) { round } else { *v };
                    let x = v.to_array()[c];
                    let o = (lo - x).max(x - hi);
                    if o > over {
                        (over, when, val) = (o, k, x);
                    }
                }
                if over > 3.0 {
                    let w = crate::body::words(&b.name)[c];
                    add(
                        if over > 20.0 { "bad" } else { "warn" },
                        "beyond_joint",
                        format!(
                            "{} {w} is {val:.0} at {:.2} s; people stay within {lo:.0} to {hi:.0}",
                            said(&b.name),
                            when as f64 / FPS
                        ),
                        &format!(
                            "keep {} {w} between {lo:.0} and {hi:.0}, and share the rest with the joints next to it",
                            b.name
                        ),
                    );
                }
            }
        }
    }
    if let Some(a) = g.fall
        && human
        && !climbs
        && !(norms::FALL.0..=norms::FALL.1).contains(&a)
    {
        let long = s.flights(0.2).iter().max_by_key(|(a, b)| b - a).map_or((0, 0), |x| *x);
        let word = if a < norms::FALL.0 { "floats" } else { "drops too fast" };
        add(
            if (0.3..=1.8).contains(&a) { "warn" } else { "bad" },
            "floating",
            format!(
                "the jump from {:.2} to {:.2} s {word}: it falls at {:.0}% of gravity",
                long.0 as f64 / FPS,
                long.1 as f64 / FPS,
                a * 100.0
            ),
            "put `air T0-T1` over the time off the floor; a jump of 0.4 s rises 0.2 m, 0.6 s 0.44 m",
        );
    }
    if !climbs && let Some(&(a, b, _)) = s.off_floor(0.35).iter().filter(|x| x.2).max_by_key(|x| x.1 - x.0) {
        add(
            if (b - a) * 2 > s.frames() { "bad" } else { "warn" },
            "hovering",
            format!(
                "from {:.2} to {:.2} s it stands on nothing, {:.2} m over the floor",
                a as f64 / FPS,
                b as f64 / FPS,
                s.low[(a + b) / 2]
            ),
            "lower the hips (leave out `up=`); fine when it is on a box; say `meant climb` when it holds on to something",
        );
    }
    if g.skate > norms::SKATE.0 {
        add(
            if g.skate > norms::SKATE.1 { "bad" } else { "warn" },
            "sliding_feet",
            format!("feet on the floor slide {:.2} m/s", g.skate),
            "hold standing feet with `plant foot_l T0-T1`, or move the hips as fast as the feet step",
        );
    }
    if g.jolt > norms::JOLT.0 {
        add(
            if g.jolt > norms::JOLT.1 { "bad" } else { "warn" },
            "jolt",
            format!(
                "the whole body jumps at {:.2} s: its speed changes by {:.1} m/s within 0.1 s; real landings stay under {:.0}",
                g.jolt_at,
                g.jolt,
                norms::JOLT.0
            ),
            "give the hips' place (fwd, right, up) more time there, and in the air one even speed from leaving to landing",
        );
    }
    if g.glide <= norms::GLIDE.0 && g.slip > norms::SLIP.0 {
        add(
            if g.slip > norms::SLIP.1 { "bad" } else { "warn" },
            "sliding_feet",
            format!(
                "the body travels while the foot on the floor slides along, {:.0}% of the time; real ones hold still",
                g.slip * 100.0
            ),
            "a standing foot goes back under the hips as fast as the hips go forward: put it `on=` one spot from landing to leaving, or `plant` it",
        );
    }
    if g.glide > norms::GLIDE.0 && !s.feet.is_empty() {
        add(
            if g.glide > norms::GLIDE.1 { "bad" } else { "warn" },
            "sliding_feet",
            format!(
                "from {:.2} s the body glides for {:.1} s: no foot holds the floor",
                g.glide_at, g.glide
            ),
            "step: `plant foot_l T0-T1` and `plant foot_r T1-T2` in turn while the hips move, or start from `base walk`",
        );
    }
    if g.sink > norms::SINK.0 {
        add(
            if g.sink > norms::SINK.1 { "bad" } else { "warn" },
            "in_the_floor",
            format!(
                "part of the body is {:.2} m under the floor at {:.2} s",
                g.sink * s.height,
                g.sink_at
            ),
            "leave out `up=` so the hips find their height, or raise it; in a jump, tuck the legs sooner or leave the floor earlier",
        );
    }
    if g.shake > norms::SHAKE.0 {
        add(
            if g.shake > norms::SHAKE.1 { "bad" } else { "warn" },
            "shaking",
            format!("hands or feet shake by {:.0} mm", g.shake),
            "use fewer, further apart keys, or a slower wave",
        );
    }
    if g.snap > norms::SNAP.0 {
        add(
            if g.snap > norms::SNAP.1 { "bad" } else { "warn" },
            "pop",
            format!(
                "the {} turns {:.0} degrees a second at {:.2} s; people reach about {:.0}",
                g.snap_at.0,
                g.snap,
                g.snap_at.1,
                norms::SNAP.0
            ),
            "give that move more time or a smaller turn",
        );
    }
    for (what, v, top) in [
        ("hand", g.hand_speed, if meant == Some("throw") { 16.0 } else { norms::HAND_SPEED }),
        ("foot", g.foot_speed, norms::FOOT_SPEED),
    ] {
        if v > top && human {
            add(
                if v > top * 1.5 { "bad" } else { "warn" },
                "too_fast",
                format!("a {what} reaches {v:.0} m/s; the fastest recorded are about {top:.0}"),
                "give the fast move more time",
            );
        }
    }
    if human && g.tipping > norms::TIPPING.0 {
        add(
            // Low and still is mostly sitting on something.
            if g.tipping > norms::TIPPING.1 && f.hips_low > 0.75 {
                "bad"
            } else {
                "warn"
            },
            "off_balance",
            format!(
                "from {:.2} s the weight hangs outside the feet for {:.1} s without falling",
                g.tipping_at, g.tipping
            ),
            "shift the hips over the standing foot (hips right= or fwd=), lean the trunk the other way, or make it a quick pass; fine when it sits or leans on something",
        );
    }
    let frozen = g.snap < 5.0 && f.travel[0].hypot(f.travel[1]) > 0.3 * s.height;
    if !human && !s.feet.is_empty() && frozen {
        add(
            "bad",
            "dead_parts",
            "the body travels and no joint of it moves".into(),
            "move the legs: in a walk each foot swings forward in turn, front and back",
        );
    }
    if human && f.seconds >= 0.4 {
        if g.dead.len() >= 2 {
            add(
                if g.dead.len() >= 4 { "bad" } else { "warn" },
                "dead_parts",
                format!("these never move: {}", g.dead.join(", ")),
                "real bodies move as a whole: turn the chest with the arm, sway the free arm, keep the head on the target; or lay a `wave chest bend=2 every=3` under it, or write `life 1`",
            );
        }
        if let Some(x) = g.spread
            && x < norms::SPREAD.0
        {
            add(
                if x < norms::SPREAD.1 { "bad" } else { "warn" },
                "robotic",
                format!(
                    "all joints peak at the same moment (within {:.0} ms; real moves spread over {:.0} ms or more)",
                    x * 1000.0,
                    norms::SPREAD.0 * 1000.0
                ),
                "add `lag 0.03`, start the hips a beat before the chest and the chest before the arm, or write `life 1`",
            );
        }
    }
    if human && g.through < norms::THROUGH {
        add(
            "warn",
            "through_body",
            format!("the {} goes inside the trunk at {:.2} s", g.through_at.0, g.through_at.1),
            "swing or spread the arm a little more there",
        );
    }
    held_problems(s, &mut add);
    if let Some(x) = g.seam
        && x > 3.0
    {
        add(
            if x > 8.0 { "bad" } else { "warn" },
            "loop_seam",
            format!("the loop jumps at its end ({x:.0} times a usual step)"),
            "end on the first pose, or leave the end open: a loop closes itself from the last beat to the first",
        );
    }
    if let Some(m) = meant {
        for (level, what, fix) in norms::job(m, f, g).unwrap_or_default() {
            add(level, "doesnt_fit", what, &fix);
        }
    }
    out.sort_by_key(|p| p.level != "bad");
    out
}

/// What a drawn fight may do and a person may not.
const DRAWN_MAY: [&str; 8] = [
    "too_fast",
    "floating",
    "hovering",
    "jolt",
    "off_balance",
    "robotic",
    "pop",
    // Hard stops between held poses look like it to that check.
    "shaking",
];
/// Events that are blows, and so are judged as drawn blows.
pub const BLOWS: [&str; 3] = ["hit", "heavy_hit", "launch"];

/// What makes a drawn blow read: drawn back first, across in a few
/// pictures, big, and held still when it lands.
fn blows(s: &Sight, hits: &[Blow], out: &mut Vec<Trouble>) {
    let n = s.frames();
    let at = |t: f64| ((t * FPS).round() as usize).min(n - 1);
    let ends: Vec<usize> = (0..s.m.body.bones.len())
        .filter(|&i| matches!(stem(&s.m.body.bones[i].name), "hand" | "foot" | "head"))
        .collect();
    let mut add = |kind, what: String, fix: &str| {
        out.push(Trouble {
            level: "warn",
            kind,
            what,
            fix: fix.into(),
        })
    };
    for (i, h) in hits.iter().enumerate() {
        let f = at(h.t);
        let near = f.saturating_sub(9)..(f + 4).min(n - 1);
        // A blade strikes with its tip, not the fist.
        let thing = h.with.map(|i| &s.m.body.held[i]);
        let place = |b: usize, k: usize| thing.map_or(s.placed[k].at[b], |x| x.tip(&s.placed[k]));
        let speed = |b: usize, k: usize| place(b, k + 1).distance(place(b, k)) * FPS;
        let top = |b: usize| near.clone().map(|k| speed(b, k)).fold(0.0, f64::max);
        let Some(b) = h.on.or_else(|| ends.iter().copied().max_by(|&a, &b| top(a).total_cmp(&top(b)))) else {
            continue;
        };
        let name = thing.map_or_else(|| said(&s.m.body.bones[b].name), |x| x.name.clone());
        let t = h.t;
        let v = top(b);
        if v < 8.0 {
            add(
                "soft_hit",
                format!("the {name} comes in at {v:.0} m/s for the hit at {t:.2} s; drawn blows pass 10"),
                "bring the beat before the hit closer (0.05-0.08 s), or draw the limb further back in it",
            );
        }
        let before = i.checked_sub(1).map_or(f64::MAX, |k| t - hits[k].t);
        let after = hits.get(i + 1).map_or(f64::MAX, |k| k.t - t);
        // A blow in a row starts from the one before.
        if before > 0.4 && t > 0.1 {
            let from = at(t - 0.6);
            let here = place(b, f) - s.placed[f].at[0];
            let back = (from..f)
                .map(|k| (place(b, k) - s.placed[k].at[0]).distance(here))
                .fold(0.0, f64::max);
            let waits = (from..f).filter(|&k| speed(b, k) < 2.0).count() as f64 / FPS;
            if back < 0.3 * s.height || waits < 0.05 {
                add(
                    "no_windup",
                    format!("nothing announces the hit at {t:.2} s: the {name} is drawn back {back:.2} m and waits there {waits:.2} s"),
                    "add a beat 0.1-0.3 s before it with the limb and chest turned the other way, and keep it with `at +0.08 same`",
                );
            }
        }
        if after > 0.3 {
            let need = if h.heavy { 0.12 } else { 0.06 };
            let still = |k: usize| {
                ends.iter().all(|&e| {
                    ((s.placed[k + 1].at[e] - s.placed[k + 1].at[0]) - (s.placed[k].at[e] - s.placed[k].at[0])).length() * FPS < 1.5
                })
            };
            let mut long = 0;
            for a in f.saturating_sub(2)..(f + 5).min(n - 1) {
                long = long.max((a..n - 1).take_while(|&k| still(k)).count());
            }
            let held = long as f64 / FPS;
            if held + 0.01 < need && f + 8 < n {
                add(
                    "no_hold",
                    format!("the pose of the hit at {t:.2} s is held {held:.2} s; it needs {need:.2} to be seen"),
                    "stop it there: `freeze T 0.1` at the hit, or a beat `at +0.1 same`",
                );
            }
        }
        let p = &s.placed[f];
        let far = ends.iter().map(|&e| p.at[e].distance(place(b, f))).fold(0.0, f64::max);
        // Knees and elbows strike with the limb folded.
        let folded = matches!(stem(&s.m.body.bones[b].name), "knee" | "elbow" | "head" | "chest");
        if far < if folded { 0.6 } else { 0.8 } * s.height {
            add(
                "small_pose",
                format!("the hit at {t:.2} s is a small shape: the {name} is {far:.2} m from the furthest hand or foot"),
                "stretch it: the striking limb straight out, the chest turned with it, the other leg far behind",
            );
        }
    }
}

/// A blow in a drawn fight.
pub struct Blow {
    pub t: f64,
    /// What strikes, if the movement says so.
    pub on: Option<usize>,
    /// The held thing it strikes with (its place in `Body::held`).
    pub with: Option<usize>,
    pub heavy: bool,
}

/// Look at a movement written in Kata, by what it says it is for and the
/// style it is in.
pub fn look_kata(k: &crate::Kata) -> Seen {
    let mut seen = look_played(k);
    // The worst of each hand and foot.
    let mut short = k.short();
    short.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut told = std::collections::BTreeSet::new();
    for (t, i, d) in short {
        if !told.insert(i) {
            continue;
        }
        let name = &k.body.bones[i].name;
        let what = format!("the {} ends {d:.2} m short of where it is put at {t:.2} s", said(name));
        let fix = if stem(name) == "foot" {
            "bring the place nearer to the hips (`on=` counts from the start, `at=` from under the hips), or lift that foot in between; a foot that is too far away also pulls the hips down"
        } else {
            "bring the place nearer to that shoulder, or lean and turn the chest toward it"
        };
        seen.problems.push(Trouble {
            level: "warn",
            kind: "out_of_reach",
            what,
            fix: fix.into(),
        });
    }
    let skips = skips(k);
    if let Some(worst) = skips.iter().max_by(|a, b| a.2.total_cmp(&b.2)) {
        let all: Vec<String> = skips.iter().take(8).map(|(t, name, _)| format!("{t:.2} s ({name})")).collect();
        seen.problems.push(Trouble {
            level: "warn",
            kind: "skips",
            what: format!("crosses up to {:.1} m between two pictures at 60 a second, so nobody sees it move: {}", worst.2, all.join(", ")),
            fix: "give the beat 0.05 s or more: start it earlier and keep the time it lands (`linear` spreads it evenly); say `cut` if it is meant to jump".into(),
        });
    }
    seen
}

/// Where a part jumps: nearly all of its way falls between two pictures at
/// 60 a second. The second, what jumps and how far.
fn skips(k: &crate::Kata) -> Vec<(f64, String, f64)> {
    const RATE: f64 = 120.0;
    let m = k.motion(RATE);
    let body = &m.body;
    let bones = body.bones.len();
    let placed = m.all_placed();
    let ends: Vec<Vec<DVec3>> = placed
        .iter()
        .map(|p| {
            (0..bones)
                .map(|i| p.end(body, i))
                .chain(body.held.iter().map(|h| h.tip(p)))
                .collect()
        })
        .collect();
    let most = 0.35 * body.height();
    let cuts: Vec<f64> = (k.beats.iter()).filter(|b| b.ease == Ease::Cut).map(|b| k.played(b.t)).collect();
    let mut out: Vec<(f64, String, f64)> = Vec::new();
    for f in 0..ends.len().saturating_sub(2) {
        let t = (f + 1) as f64 / RATE;
        if cuts.iter().any(|c| (c - t).abs() < 0.03) {
            continue;
        }
        let far = |f: usize, i: usize| ends.get(f + 2).map_or(0.0, |b| b[i].distance(ends[f][i]));
        // Of all that jump then, the one that goes the furthest.
        let worst = (0..ends[f].len())
            .map(|i| (i, far(f, i), far(f + 2, i).max(if f > 1 { far(f - 2, i) } else { 0.0 })))
            .filter(|&(_, d, around)| d > most && around < 0.45 * d)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, d, _)) = worst else { continue };
        let name = body
            .bones
            .get(i)
            .map_or_else(|| body.held[i - bones].name.clone(), |b| said(&b.name));
        match out.last_mut().filter(|l| t - l.0 < 0.03) {
            Some(l) if l.2 >= d => {}
            Some(l) => *l = (t, name, d),
            None => out.push((t, name, d)),
        }
    }
    out
}

fn look_played(k: &crate::Kata) -> Seen {
    let m = k.motion(FPS);
    let meant = k.meant.as_ref().map(|x| x.what.to_lowercase());
    let meant = meant.as_deref();
    if !k.anime {
        return look(&m, meant);
    }
    let mut hits: Vec<Blow> = k
        .events
        .iter()
        .filter(|e| BLOWS.contains(&e.name.as_str()))
        .map(|e| {
            let on = k.side_of(e);
            let with = on.as_ref().and_then(|o| m.body.held.iter().position(|h| h.name == *o));
            Blow {
                t: k.played(e.t),
                on: with.map(|i| m.body.held[i].hand).or_else(|| on.and_then(|o| m.body.index(&o))),
                with,
                heavy: e.name != "hit",
            }
        })
        .collect();
    hits.sort_by(|a, b| a.t.total_cmp(&b.t));
    let has = |names: &[&str]| k.events.iter().any(|e| names.contains(&e.name.as_str()));
    let mut may = DRAWN_MAY.to_vec();
    // It says itself that the feet slide.
    if has(&["dash", "skid"]) {
        may.push("sliding_feet");
    }
    // Only a cut needs its edge to lead.
    if !has(&["hit", "heavy_hit", "launch", "cut"]) {
        may.push("edge_off");
    }
    seen(&m, meant, Some(Drawn { hits: &hits, may: &may }))
}

/// Look at a movement. `meant` is what it is for ("kick"), to check it
/// does that job.
pub fn look(m: &Motion, meant: Option<&str>) -> Seen {
    seen(m, meant, None)
}

struct Drawn<'a> {
    hits: &'a [Blow],
    /// Complaints that do not hold for it.
    may: &'a [&'static str],
}

fn seen(m: &Motion, meant: Option<&str>, drawn: Option<Drawn>) -> Seen {
    let s = Sight::new(m);
    let f = facts(&s);
    let g = gauges(&s);
    let mut problems = problems(&s, &g, &f, meant);
    if let Some(d) = &drawn {
        problems.retain(|p| !d.may.contains(&p.kind));
        blows(&s, d.hits, &mut problems);
    }
    let n = s.frames();
    let main = ["spine", "chest", "neck", "head", "arm", "elbow", "leg", "knee", "foot", "hand"];
    let mut total = vec![0.0; n];
    for (i, b) in s.m.body.bones.iter().enumerate() {
        if main.contains(&stem(&b.name)) {
            for (t, v) in total.iter_mut().zip(s.spin(i)) {
                *t += v;
            }
        }
    }
    let mut cuts = split(&total);
    // Leaving and meeting the floor are moments of their own.
    for (a, b) in s.flights(0.12) {
        for f in [a, b] {
            if let Some(k) = cuts.iter().position(|c| f > c.0 + 8 && f + 8 < c.1) {
                let c = cuts[k];
                cuts[k].1 = f;
                cuts.insert(k + 1, (f, c.1));
            }
        }
    }
    // A long stretch breaks at its fastest moment: before it and after it.
    let mut k = 0;
    while k < cuts.len() {
        let (a, b) = cuts[k];
        let edge = (0.2 * FPS) as usize;
        if (b - a) as f64 > 0.9 * FPS {
            let f = (a + edge..b - edge)
                .max_by(|&x, &y| total[x].total_cmp(&total[y]))
                .unwrap_or((a + b) / 2);
            let f = (f + 4).min(b - edge);
            cuts[k].1 = f;
            cuts.insert(k + 1, (f, b));
            if (f - a) as f64 > 0.9 * FPS {
                continue;
            }
        }
        k += 1;
    }
    // At most 24 lines: join the shortest.
    while cuts.len() > 24 {
        let k = (0..cuts.len() - 1).min_by_key(|&k| cuts[k + 1].1 - cuts[k].0).unwrap_or(0);
        cuts[k].1 = cuts[k + 1].1;
        cuts.remove(k + 1);
    }
    let timeline: Vec<Stretch> = cuts
        .iter()
        .map(|&(a, b)| Stretch {
            from: cent(a as f64 / FPS),
            to: cent(b as f64 / FPS),
            does: action(&s, a, b),
            stands: stance(&s, b),
        })
        .collect();
    let heights: Vec<String> = std::iter::once(0)
        .chain(cuts.iter().map(|c| c.1))
        .map(|f| {
            let p = &s.placed[f.min(n - 1)];
            let mut w = format!("{:.2} s: hips {:.2}", f as f64 / FPS, p.at[0].y);
            for (i, b) in s.m.body.bones.iter().enumerate() {
                if matches!(stem(&b.name), "hand" | "foot") {
                    let toe =
                        s.m.body
                            .children(i)
                            .map(|k| p.end(&s.m.body, k).y.min(p.at[k].y))
                            .fold(f64::MAX, f64::min);
                    let sole = p.at[i].y.min(p.end(&s.m.body, i).y).min(toe);
                    w += &format!(", {} {:.2}", b.name, sole);
                }
            }
            w
        })
        .collect();
    let moments: Vec<usize> = std::iter::once(0).chain(cuts.iter().map(|c| c.1.min(n - 1))).collect();
    let mut key: Vec<usize> = vec![0];
    key.extend(s.m.body.held.iter().map(|h| tips(&s, h).1));
    for p in [&f.fastest_foot, &f.fastest_hand].into_iter().flatten() {
        // Just after the fastest moment: the hit itself.
        key.push(((p.at + 0.05) * FPS) as usize);
    }
    if let Some(a) = s.flights(0.1).iter().max_by_key(|(a, b)| b - a) {
        key.push((a.0 + a.1) / 2);
    }
    key.push(n - 1);
    key.iter_mut().for_each(|k| *k = (*k).min(n - 1));
    key.sort_unstable();
    key.dedup_by(|a, b| a.abs_diff(*b) < 6);
    let figures = key.iter().map(|&k| figure(&s, k)).collect();

    let score = |kinds: &[&str]| -> f64 {
        let mut x: f64 = 10.0;
        for p in problems.iter().filter(|p| kinds.contains(&p.kind)) {
            x -= if p.level == "bad" { 5.0 } else { 1.8 };
        }
        x.max(0.0)
    };
    let body = score(&["beyond_joint", "through_body", "too_fast", "in_the_floor"]);
    let weight = score(&["floating", "hovering", "sliding_feet", "off_balance", "jolt"]);
    let flow = score(&["shaking", "pop", "dead_parts", "robotic", "loop_seam"]);
    let job = (meant.is_some_and(|m| norms::job(m, &f, &g).is_some()) || drawn.is_some_and(|d| !d.hits.is_empty()))
        .then(|| score(&["doesnt_fit", "soft_hit", "no_windup", "no_hold", "small_pose"]));
    let parts: Vec<f64> = [Some(body), Some(weight), Some(flow), job].into_iter().flatten().collect();
    let low = parts.iter().copied().fold(10.0, f64::min);
    let mut overall = tenth(0.5 * mean(&parts) + 0.5 * low);
    if problems.iter().any(|p| p.level == "bad") {
        overall = overall.min(5.5);
    }
    let real = human_like(&s).then(|| crate::real::real(m)).flatten();
    let looks_like = if human_like(&s) {
        crate::known::likeness(&s, &f, 3)
    } else {
        Vec::new()
    };
    let word = if overall >= 8.0 {
        "Good"
    } else if overall >= 6.0 {
        "Okay"
    } else {
        "Bad"
    };
    let mut verdict = format!("{word} ({overall:.1} of 10).");
    if let Some(l) = looks_like.first() {
        verdict += &format!(" Looks like: {}{}.", l.what, if l.sure < 0.5 { " (not sure)" } else { "" });
    }
    if !human_like(&s) {
        verdict += " Not a person, so only the floor, sliding, jolts, shaking, pops and loops are checked: read the timeline and figures for the rest.";
    }
    if let Some(r) = &real {
        verdict += &format!(" Moves more like a real person than {:.0} of 100 recordings.", r.score);
        let low = r.stretches.iter().min_by(|a, b| a[2].total_cmp(&b[2]));
        if let Some([a, b, x]) = low.filter(|l| l[2] < 10.0 && r.stretches.len() > 1) {
            verdict += &format!(" Least real from {a:.1} to {b:.1} s ({x:.0}).");
        }
    }
    if let Some(m) = meant
        && norms::job(m, &f, &g).is_none()
    {
        verdict += &format!(" `meant {m}` has no check; these do: {}.", norms::jobs().join(", "));
    }
    if let Some(p) = problems.first() {
        verdict += &format!(" Biggest problem: {} Fix: {}.", p.what.clone() + ".", p.fix);
    }
    Seen {
        verdict,
        scores: Scores {
            body,
            weight,
            flow,
            job,
            overall,
        },
        real,
        looks_like,
        problems,
        facts: f,
        timeline,
        held: held(&s, &moments),
        heights,
        figures,
    }
}

pub(crate) fn human_like(s: &Sight) -> bool {
    s.m.body.kind == "human"
}
