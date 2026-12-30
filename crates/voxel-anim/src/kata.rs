//! Movements written in Kata, on a rig: a clip the game plays.

use glam::{DQuat, DVec3};
use voxel_kata::body::{Body, Bone, stem};
use voxel_kata::change::{clear_floor, clear_head, onto};
use voxel_kata::curve::{Point, fit};
use voxel_kata::eyes::Sight;
use voxel_kata::lang::arc;
use voxel_kata::motion::Motion;
use voxel_kata::{Kata, play};

use crate::{Clip, ClipEvent, Ease, Key, Rig, to_euler};

/// Other names parts go by, to Kata's bones.
const ALIASES: &[(&str, &str)] = &[
    ("pelvis", "hips"),
    ("belly", "spine"),
    ("upper_arm", "arm"),
    ("forearm", "elbow"),
    ("lower_arm", "elbow"),
    ("thigh", "leg"),
    ("upper_leg", "leg"),
    ("shin", "knee"),
    ("lower_leg", "knee"),
];

/// The bone a part follows.
fn bone_of(rig: &Rig, body: &Body, part: &str) -> Option<usize> {
    if let Some(i) = body.index(part) {
        return Some(i);
    }
    let (base, side) = match part.rsplit_once('_') {
        Some((b, s @ ("l" | "r"))) => (b, format!("_{s}")),
        _ => (part, String::new()),
    };
    if let Some((_, b)) = ALIASES.iter().find(|a| a.0 == base) {
        return body.index(&format!("{b}{side}"));
    }
    match part {
        // One part for the whole trunk follows the chest; with hips of its
        // own it is still the chest.
        "torso" | "body" => body.index("chest").or(Some(0)).filter(|_| rig.part_index("chest").is_none()),
        _ => None,
    }
}

/// The rig as a Kata body, when it has knees and feet (then the feet can
/// be kept where they belong on its own proportions).
pub fn body_of(rig: &Rig) -> Option<Body> {
    let probe = Body::human(1.75);
    let names: Vec<Option<String>> = rig
        .parts
        .iter()
        .map(|p| bone_of(rig, &probe, &p.name).map(|i| probe.bones[i].name.clone()))
        .collect();
    let has = |n: &str| names.iter().any(|x| x.as_deref() == Some(n));
    if names.first()?.as_deref() != Some("hips") || !["knee_l", "knee_r", "foot_l", "foot_r"].iter().all(|n| has(n)) {
        return None;
    }
    let mut bones: Vec<Bone> = Vec::new();
    for (i, p) in rig.parts.iter().enumerate() {
        bones.push(Bone {
            name: names[i].clone().unwrap_or_else(|| p.name.clone()),
            parent: p.parent.as_ref().and_then(|n| rig.part_index(n)),
            at: DVec3::from_array(p.pivot),
            tip: None,
        });
        if i > 0 && bones[i].parent.is_none() {
            return None;
        }
    }
    Some(Body {
        kind: "human".into(),
        bones,
        held: Vec::new(),
    })
}

/// `kata` as a clip of `rig`, and the parts that nothing moves. With
/// `stays` the travel is taken out (the game moves the character).
pub fn clip(rig: &Rig, kata: &Kata, stays: bool) -> (Clip, Vec<String>) {
    clip_sized(rig, kata, stays, &|_| None)
}

/// [`clip`] for a rig whose parts' sizes are known (metres, by the part's
/// place in the rig): an animal's belly then lies on the floor, not in it,
/// and a person's hands go around a big head.
pub fn clip_sized(rig: &Rig, kata: &Kata, stays: bool, size: &dyn Fn(usize) -> Option<DVec3>) -> (Clip, Vec<String>) {
    let mut m = kata.motion(60.0);
    play::settle(&mut m);
    if stays {
        play::ahead(&mut m);
    }
    let way = if stays { play::stay(&mut m) } else { 0.0 };
    let (mut clip, missed) = sized(rig, &m, events(rig, kata, &m.body), size, kata.step);
    if m.looped {
        clip.speed = pace(rig, &m.body, way, clip.length);
    }
    (clip, missed)
}

/// A movement's text as a clip of `rig`, on the spot if it loops.
pub fn from_source(rig: &Rig, source: &str) -> Result<Clip, String> {
    let kata = voxel_kata::parse(source).map_err(|p| {
        p.iter()
            .map(|x| format!("line {}: {}", x.line, x.message))
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    Ok(clip(rig, &kata, kata.looped).0)
}

/// A walk or run for a character the game moves: the feet stay where they
/// step at [`Clip::speed`], it begins as the left foot lands (so one gait
/// goes over into another in mid-step) and says "step" at each landing.
pub fn gait(rig: &Rig, kata: &Kata) -> Clip {
    let mut m = kata.motion(60.0);
    play::settle(&mut m);
    play::ahead(&mut m);
    let n = m.frames();
    let landings = |m: &Motion| -> Vec<(usize, bool)> {
        let s = Sight::new(m);
        let mut out = Vec::new();
        for (bone, on) in &s.feet {
            let left = m.body.bones[*bone].name.ends_with("_l");
            let ahead = |f: usize| (1..=3).all(|k| !on[(f + n - k) % n]);
            out.extend((0..n.min(on.len())).filter(|&f| on[f] && ahead(f)).map(|f| (f, left)));
        }
        out.sort_unstable();
        out
    };
    let way = play::stay(&mut m);
    eyes_ahead(&mut m);
    // Contacts need the travel; it is the same frame for frame.
    let steps = landings(&kata.motion(60.0));
    let first = steps.iter().find(|s| s.1).map_or(0, |s| s.0);
    let bones = m.body.bones.len();
    m.root.rotate_left(first);
    m.turns.rotate_left(first * bones);
    let events = steps
        .iter()
        .map(|(f, _)| ClipEvent::new(((f + n - first) % n) as f64 / 60.0, "step"))
        .collect();
    let mut clip = motion_clip(rig, &m, events).0;
    clip.events.sort_by(|a, b| a.t.total_cmp(&b.t));
    clip.speed = pace(rig, &m.body, way, clip.length);
    clip
}

/// The head held level on average, as it is on a face a game looks at:
/// recordings differ in what they call straight ahead.
pub fn eyes_ahead(m: &mut Motion) {
    let Some(head) = m.body.index("head") else { return };
    let n = m.frames();
    let down = |v: DVec3| (-v.y).atan2(v.x.hypot(v.z));
    let mean = m.all_placed().iter().map(|p| down(p.rot[head] * DVec3::X)).sum::<f64>() / n.max(1) as f64;
    let up = DQuat::from_rotation_z(mean - 3f64.to_radians());
    let bones = m.body.bones.len();
    for f in 0..n {
        let t = &mut m.turns[f * bones + head];
        *t = (*t * up).normalize();
    }
}

/// A movement in the air with its rise and travel taken out: the hips stay
/// at standing height and the game moves the character.
pub fn airborne(rig: &Rig, kata: &Kata) -> Clip {
    let mut m = kata.motion(60.0);
    let rest = m.body.rest()[0];
    m.root.iter_mut().for_each(|p| *p = rest);
    sized(rig, &m, events(rig, kata, &m.body), &|_| None, kata.step).0
}

/// A movement's moments, at the times they play and on the rig's parts.
fn events(rig: &Rig, kata: &Kata, body: &Body) -> Vec<ClipEvent> {
    // The rig's part for a bone, or for the nearest one it hangs from.
    let part_for = |bone: usize| {
        std::iter::successors(Some(bone), |&b| body.bones[b].parent)
            .find_map(|b| rig.parts.iter().find(|p| bone_of(rig, body, &p.name) == Some(b)).map(|p| (b, p)))
    };
    let mut out: Vec<ClipEvent> = kata
        .events
        .iter()
        .map(|e| {
            let on = kata.side_of(e);
            let held = body.held.iter().find(|h| Some(&h.name) == on.as_ref());
            let bone = held.map(|h| h.hand).or_else(|| body.index(on.as_deref()?));
            let at = bone.and_then(part_for);
            let line = bone.zip(at).map(|(bone, (b, p))| {
                let size = DVec3::from_array(p.pivot).length() / body.rest()[b].length().max(1e-6);
                let size = if p.parent.is_some() {
                    DVec3::from_array(p.pivot).length() / body.bones[b].at.length().max(1e-6)
                } else {
                    size
                };
                let rest = body.rest();
                let from = rest[bone] - rest[b];
                let (a, z) = match held {
                    // A thing keeps its size whatever the body's.
                    Some(h) => {
                        let fist = (from + h.grasp.palm) * size;
                        (fist, fist + h.grasp.along * h.length)
                    }
                    None => (from * size, (from + body.end_of(bone)) * size),
                };
                [a, z].map(|v| v.to_array().map(|x| (x * 1000.0).round() / 1000.0 + 0.0))
            });
            ClipEvent {
                t: kata.played(e.t),
                until: e.until.map(|u| kata.played(u)),
                part: at.map(|(_, p)| p.name.clone()),
                line,
                ..ClipEvent::new(0.0, e.name.as_str())
            }
        })
        .collect();
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

/// How a model goes in the hand of a rig that a movement put something in:
/// what `game.attach` needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Carried {
    pub what: String,
    pub part: String,
    /// Metres from the part's centre to the middle of the thing.
    pub offset: [f64; 3],
    /// The turn of a model that stands with its tip up (y) and its edge to
    /// the front (x), in the part's own.
    pub rot: DQuat,
    /// Metres from end to end.
    pub long: f64,
}

impl Carried {
    /// Yaw, pitch and roll for `game.attach`, of a model that may stand on
    /// its tip, or have its edge to the side (z).
    pub fn turn(&self, tip_down: bool, edge_side: bool) -> [f64; 3] {
        let mut q = self.rot;
        if tip_down {
            q *= DQuat::from_rotation_x(std::f64::consts::PI);
        }
        if edge_side {
            q *= DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        }
        let (yaw, pitch, roll) = q.to_euler(glam::EulerRot::YZX);
        [-yaw, pitch, roll].map(|a| (a.to_degrees() * 10.0).round() / 10.0 + 0.0)
    }
}

/// Everything `body` holds, on `rig` (whose hand must be a part of its own).
pub fn carried(rig: &Rig, body: &Body) -> Vec<Carried> {
    body.held
        .iter()
        .filter_map(|h| {
            let part = rig.parts.iter().find(|p| bone_of(rig, body, &p.name) == Some(h.hand))?;
            let size = DVec3::from_array(part.pivot).length() / body.bones[h.hand].at.length().max(1e-6);
            let g = &h.grasp;
            let middle = g.palm * size + g.along * ((h.length - h.butt) / 2.0) - DVec3::from_array(part.offset);
            let turn = DQuat::from_mat3(&glam::DMat3::from_cols(g.edge, g.along, g.edge.cross(g.along)));
            let neat = |v: f64, k: f64| (v * k).round() / k + 0.0;
            Some(Carried {
                what: h.name.clone(),
                part: part.name.clone(),
                offset: middle.to_array().map(|v| neat(v, 1000.0)),
                rot: turn,
                long: neat(h.length + h.butt, 1000.0),
            })
        })
        .collect()
}

/// The speed of a loop that went `way` metres on `body`, on `rig`.
fn pace(rig: &Rig, body: &Body, way: f64, seconds: f64) -> Option<f64> {
    let v = way * hip_height(rig, body) / body.bones[0].at.y.max(1e-6) / seconds;
    (v > 0.2).then_some((v * 1000.0).round() / 1000.0)
}

/// How high the rig's hips (or its legs' joints) are.
fn hip_height(rig: &Rig, body: &Body) -> f64 {
    let mine = |p: &crate::Part| bone_of(rig, body, &p.name).map(|b| stem(&body.bones[b].name).to_string());
    rig.parts
        .iter()
        .find(|p| p.parent.is_none() && matches!(mine(p).as_deref(), Some("hips" | "leg")))
        .map(|p| p.pivot[1])
        .filter(|y| *y > 0.0)
        .unwrap_or(body.rest()[0].y)
}

/// A recording's end is a little off its start: spread that over its last
/// part, so that a loop goes round without a jolt. Less than `least` does
/// not show; more than `most` is a cut that is meant. The last of `v` is
/// the first again.
fn close_loop<P: Point>(v: &mut [P], least: f64, most: f64) {
    let Some(last) = v.len().checked_sub(2).filter(|l| *l >= 8) else {
        return;
    };
    // Where the next picture would be if it went on like this.
    let on = v[last].step(v[last - 1].to(v[last]));
    let gap = on.to(v[0]);
    if !(least..most).contains(&gap.length()) {
        return;
    }
    let long = 24.min(last / 3);
    for k in 0..long {
        let u = 1.0 - k as f64 / long as f64;
        v[last - k] = v[last - k].step(gap * (u * u * (3.0 - 2.0 * u)));
    }
}

/// Any movement as a clip of `rig`.
pub fn motion_clip(rig: &Rig, m: &Motion, events: Vec<ClipEvent>) -> (Clip, Vec<String>) {
    sized(rig, m, events, &|_| None, None)
}

fn sized(rig: &Rig, m: &Motion, events: Vec<ClipEvent>, size: &dyn Fn(usize) -> Option<DVec3>, step: Option<f64>) -> (Clip, Vec<String>) {
    let own = body_of(rig);
    let known = own.is_some();
    let animal = known && m.body.kind != "human";
    let mut m = match own {
        Some(mut b)
            if b.bones
                .iter()
                .map(|b| (&b.name, b.at))
                .ne(m.body.bones.iter().map(|b| (&b.name, b.at))) =>
        {
            b.kind = m.body.kind.clone();
            onto(m, &b)
        }
        _ => m.clone(),
    };
    if known {
        let mut bulk = vec![None; m.body.bones.len()];
        for (i, p) in rig.parts.iter().enumerate() {
            if let Some(b) = bone_of(rig, &m.body, &p.name) {
                bulk[b] = size(i).map(|s| (DVec3::from_array(p.offset), s / 2.0));
            }
        }
        if animal {
            clear_floor(&mut m, &bulk);
        } else {
            clear_head(&mut m, &bulk);
        }
    }
    let body = &m.body;
    let bones: Vec<Option<usize>> = rig.parts.iter().map(|p| bone_of(rig, body, &p.name)).collect();
    let parent: Vec<Option<usize>> = rig
        .parts
        .iter()
        .map(|p| p.parent.as_ref().and_then(|n| rig.part_index(n)))
        .collect();
    let used = |b: usize| bones.contains(&Some(b));
    // A limb without its lower half points from its joint to its end.
    let end: Vec<Option<usize>> = bones
        .iter()
        .map(|b| {
            let b = (*b)?;
            let lower = match stem(&body.bones[b].name) {
                "arm" => "elbow",
                "leg" => "knee",
                _ => return None,
            };
            let low = body
                .children(b)
                .find(|&c| stem(&body.bones[c].name) == lower)
                .filter(|&c| !used(c))?;
            body.children(low).next()
        })
        .collect();
    let rest = body.rest();
    // How big the rig is against the body.
    let hip = hip_height(rig, body);
    let scale = hip / rest[0].y.max(1e-6);
    // What the whole turns about: an animal's hips are far behind its middle.
    let hips = (0..rig.parts.len())
        .find(|&i| parent[i].is_none() && bones[i] == Some(0))
        .map_or(DVec3::Y * hip, |i| DVec3::from_array(rig.parts[i].pivot));
    let n = rig.parts.len();
    let looped = m.looped;
    let frames = m.frames() + usize::from(looped);
    let mut turns: Vec<Vec<DQuat>> = vec![Vec::with_capacity(frames); n];
    let mut shifts: Vec<Vec<DVec3>> = vec![Vec::with_capacity(frames); n];
    for f in 0..frames {
        let p = m.placed(f % m.frames());
        let moved = (p.at[0] - rest[0]) * scale;
        let mut world: Vec<DQuat> = Vec::with_capacity(n);
        for i in 0..n {
            let up = parent[i].map_or(DQuat::IDENTITY, |j| world[j]);
            let w = match (bones[i], end[i]) {
                (Some(b), Some(e)) => {
                    let rest_dir = rest[e] - rest[b];
                    let now = p.at[e] - p.at[b];
                    // The upper bone's turn, bent to where the end is.
                    arc(p.rot[b] * rest_dir, now, p.rot[b] * DVec3::Z) * p.rot[b]
                }
                (Some(b), None) => p.rot[b],
                _ => up,
            };
            world.push(w);
            turns[i].push((up.inverse() * w).normalize());
            shifts[i].push(if parent[i].is_none() {
                // Parts that hang from nothing go where the hips take them.
                let at = DVec3::from_array(rig.parts[i].pivot);
                hips + moved + p.rot[0] * (at - hips) - at
            } else {
                DVec3::ZERO
            });
        }
    }
    if looped && step.is_none() {
        for i in 0..n {
            close_loop(&mut turns[i], 0.5f64.to_radians(), 15f64.to_radians());
            close_loop(&mut shifts[i], 0.003, 0.1);
        }
    }
    let length = m.length().max(1.0 / 60.0);
    let mut out = Clip {
        length,
        looping: looped,
        tracks: Default::default(),
        events,
        speed: None,
    };
    let round = |v: [f64; 3], k: f64| v.map(|x| (x * k).round() / k);
    for i in 0..n {
        let q = |q: DQuat| crate::euler(round(to_euler(q), 10.0));
        let still = turns[i].iter().all(|t| t.angle_between(DQuat::IDENTITY) < 0.004) && shifts[i].iter().all(|s| s.length() < 0.001);
        if still {
            continue;
        }
        // A leg's small errors add up to a foot that creeps.
        let stands = bones[i].is_some_and(|b| b == 0 || matches!(stem(&body.bones[b].name), "leg" | "knee" | "foot"));
        let close = match (stands, looped) {
            (true, true) => 0.25f64,
            (true, false) => 0.6,
            _ => 1.2,
        };
        let a = fit(&turns[i], 60.0, close.to_radians(), 2.4, q);
        let b = fit(&shifts[i], 60.0, if looped { 0.0015 } else { 0.003 }, 10.0, |v| v);
        // Both on the same keys: a key holds a turn and a shift.
        let mut at: Vec<usize> = a
            .iter()
            .map(|k| k.t)
            .chain(b.iter().map(|k| k.t))
            .map(|t| (t * 60.0).round() as usize)
            .collect();
        if let Some(s) = step {
            // Still between one drawing and the next.
            at = (0..)
                .map(|k| (k as f64 * 60.0 / s).round() as usize)
                .take_while(|f| *f < frames)
                .collect();
            at.push(frames - 1);
        }
        at.sort_unstable();
        at.dedup();
        if looped {
            // The end is the start again.
            at.retain(|f| *f < frames - 1);
        }
        if at.is_empty() {
            at.push(0);
        }
        let moves = b.iter().any(|k| k.v.length() > 0.001);
        let both = moves && parent[i].is_none();
        let key = |f: usize| Key {
            t: (((f as f64 / 60.0).min(length) * 1e4).round() / 1e4).min(length),
            rot: round(to_euler(turns[i][f]), 10.0),
            pos: if both { round(shifts[i][f].to_array(), 1e4) } else { [0.0; 3] },
            ease: if step.is_some() { Ease::Step } else { Ease::Flow },
        };
        let mut keys: Vec<Key> = at.iter().map(|f| key(*f)).collect();
        if looped && step.is_none() {
            // The curve that goes round is not quite the open one the keys
            // were chosen for: look at it as it plays, and put a key where
            // it strays.
            let far = (close * 2.0).to_radians();
            for _ in 0..frames {
                let off = |f: usize| {
                    let (r, p) = crate::sample_track(&keys, f as f64 / 60.0, length, true);
                    let shift = if both { p.distance(shifts[i][f]) / 0.006 } else { 0.0 };
                    (r.angle_between(turns[i][f]) / far).max(shift)
                };
                let worst = (0..frames - 1).filter(|f| !at.contains(f)).map(|f| (off(f), f));
                let Some((e, f)) = worst.max_by(|a, b| a.0.total_cmp(&b.0)) else {
                    break;
                };
                if e <= 1.0 {
                    break;
                }
                let k = at.partition_point(|x| *x < f);
                at.insert(k, f);
                keys.insert(k, key(f));
            }
        }
        out.tracks.insert(rig.parts[i].name.clone(), keys);
    }
    let missed = rig
        .parts
        .iter()
        .zip(&bones)
        .filter(|(_, b)| b.is_none())
        .map(|(p, _)| p.name.clone())
        .collect();
    (out, missed)
}

/// [`motion_of`] a clip the way a game shows it: one with a speed goes
/// ahead at it, so that its feet are seen to stand or slide.
pub fn going(rig: &Rig, clip: &Clip) -> Motion {
    let mut m = motion_of(rig, clip);
    if let Some(v) = clip.speed.filter(|_| clip.looping) {
        for (f, p) in m.root.iter_mut().enumerate() {
            p.x += v * f as f64 / m.fps;
        }
    }
    m
}

/// A rig's clip as a movement, for the eyes and the compare. The rig needs
/// parts named like bones; others are kept under their own names.
pub fn motion_of(rig: &Rig, clip: &Clip) -> Motion {
    let probe = Body::human(1.75);
    let named = |n: &str| bone_of(rig, &probe, n).map_or_else(|| n.to_string(), |i| probe.bones[i].name.clone());
    let fps = 60.0;
    let count = if clip.looping {
        (clip.length * fps).round().max(1.0) as usize
    } else {
        (clip.length * fps + 0.02) as usize + 1
    };
    // One root over all the parts that hang from nothing.
    let one = rig.parts.iter().filter(|p| p.parent.is_none()).count() == 1;
    let shift = usize::from(!one);
    let hip = rig.parts.iter().find(|p| p.parent.is_none()).map_or(0.0, |p| p.pivot[1]);
    let mut bones = Vec::new();
    if !one {
        bones.push(Bone {
            name: "root".into(),
            parent: None,
            at: DVec3::Y * hip,
            tip: None,
        });
    }
    for p in &rig.parts {
        let parent = p.parent.as_ref().and_then(|n| rig.part_index(n)).map(|i| i + shift);
        let leaf = !rig.parts.iter().any(|q| q.parent.as_deref() == Some(&p.name));
        let top = parent.is_none() && !one;
        bones.push(Bone {
            name: named(&p.name),
            parent: if top { Some(0) } else { parent },
            at: DVec3::from_array(p.pivot) - if top { DVec3::Y * hip } else { DVec3::ZERO },
            tip: leaf.then(|| DVec3::from_array(p.offset) * 2.0),
        });
    }
    let all = ["knee_l", "knee_r", "foot_l", "foot_r", "elbow_l", "elbow_r", "hips"];
    let mut body = Body {
        kind: "custom".into(),
        bones,
        held: Vec::new(),
    };
    // An animal's rig has the same names, but it stands on its arms too.
    let rest = body.rest();
    let hips = body.index("hips").map_or(0.0, |i| rest[i].y);
    let paws = ["elbow_l", "elbow_r"]
        .iter()
        .any(|n| body.index(n).is_some_and(|i| rest[i].y < 0.75 * hips));
    if !paws && all.iter().all(|n| body.index(n).is_some()) {
        body.kind = "human".into();
    }
    let mut m = Motion {
        body,
        fps,
        root: Vec::with_capacity(count),
        turns: Vec::new(),
        looped: clip.looping,
    };
    let root = m.body.bones[0].at;
    for f in 0..count {
        let pose = rig.sample(clip, f as f64 / fps);
        let lead = rig.parts.iter().position(|p| p.parent.is_none()).unwrap_or(0);
        m.root.push(root + pose.0[lead].1);
        if !one {
            m.turns.push(DQuat::IDENTITY);
        }
        m.turns.extend(pose.0.iter().map(|x| x.0));
    }
    m
}
