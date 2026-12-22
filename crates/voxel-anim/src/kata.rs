//! Movements written in Kata, on a rig: a clip the game plays.

use glam::{DQuat, DVec3};
use voxel_kata::body::{Body, Bone, stem};
use voxel_kata::change::onto;
use voxel_kata::curve::fit;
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
    })
}

/// `kata` as a clip of `rig`, and the parts that nothing moves. With
/// `stays` the travel is taken out (the game moves the character).
pub fn clip(rig: &Rig, kata: &Kata, stays: bool) -> (Clip, Vec<String>) {
    let mut m = kata.motion(60.0);
    if stays {
        play::stay(&mut m);
    }
    let speed = kata.speed;
    let events = kata
        .events
        .iter()
        .map(|(t, n)| ClipEvent {
            t: t / speed,
            name: n.clone(),
        })
        .collect();
    motion_clip(rig, &m, events)
}

/// Any movement as a clip of `rig`.
pub fn motion_clip(rig: &Rig, m: &Motion, events: Vec<ClipEvent>) -> (Clip, Vec<String>) {
    let m = match body_of(rig) {
        Some(b)
            if b.bones
                .iter()
                .map(|b| (&b.name, b.at))
                .ne(m.body.bones.iter().map(|b| (&b.name, b.at))) =>
        {
            onto(m, &b)
        }
        _ => m.clone(),
    };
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
    // How big the rig is against the body, by the height of its hips.
    let hip = |rig: &Rig| -> f64 {
        let mut y = 0.0;
        for (i, p) in rig.parts.iter().enumerate() {
            let n = bones[i].map(|b| stem(&body.bones[b].name).to_string());
            if parent[i].is_none() && matches!(n.as_deref(), Some("hips" | "leg")) {
                y = p.pivot[1];
                break;
            }
        }
        if y > 0.0 { y } else { rest[0].y }
    };
    let hip = hip(rig);
    let scale = hip / rest[0].y.max(1e-6);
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
                let hips = DVec3::new(0.0, hip, 0.0);
                hips + moved + p.rot[0] * (at - hips) - at
            } else {
                DVec3::ZERO
            });
        }
    }
    let length = m.length().max(1.0 / 60.0);
    let mut out = Clip {
        length,
        looping: looped,
        tracks: Default::default(),
        events,
    };
    let round = |v: [f64; 3], k: f64| v.map(|x| (x * k).round() / k);
    for i in 0..n {
        let q = |q: DQuat| crate::euler(round(to_euler(q), 10.0));
        let still = turns[i].iter().all(|t| t.angle_between(DQuat::IDENTITY) < 0.004) && shifts[i].iter().all(|s| s.length() < 0.001);
        if still {
            continue;
        }
        let a = fit(&turns[i], 60.0, 0.6f64.to_radians(), 2.4, q);
        let b = fit(&shifts[i], 60.0, 0.003, 10.0, |v| v);
        // Both on the same keys: a key holds a turn and a shift.
        let mut at: Vec<usize> = a
            .iter()
            .map(|k| k.t)
            .chain(b.iter().map(|k| k.t))
            .map(|t| (t * 60.0).round() as usize)
            .collect();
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
        let keys = at
            .into_iter()
            .map(|f| Key {
                t: ((f as f64 / 60.0).min(length) * 1e4).round() / 1e4,
                rot: round(to_euler(turns[i][f]), 10.0),
                pos: if both { round(shifts[i][f].to_array(), 1e4) } else { [0.0; 3] },
                ease: Ease::Flow,
            })
            .map(|mut k| {
                k.t = k.t.min(length);
                k
            })
            .collect();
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
    let person = all.iter().all(|n| bones.iter().any(|b| b.name == *n));
    let mut m = Motion {
        body: Body {
            kind: if person { "human" } else { "custom" }.into(),
            bones,
        },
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
