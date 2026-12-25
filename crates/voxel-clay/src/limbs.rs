//! What a person does with hands and legs: fingers that close, things held
//! in them, sitting down. All of it is poses, worked out when the whole
//! text is read, for only then is it known how thick a held thing is.

use glam::{Affine3A, Quat, Vec3};
use voxel_human::hand::{Hand, along};

use crate::lang::turn;
use crate::model::{Model, Op};

/// A handle is this thick until its shapes are there, metres.
const HANDLE: f32 = 0.03;

/// What the text says of hands and sitting.
#[derive(Clone, Debug, Default)]
pub struct Said {
    /// Left, right: the words after `hand_l` and `hand_r`.
    pub hands: [Option<Hand>; 2],
    /// A part and the hand (0 left, 1 right) it is in, and its line.
    pub held: Vec<(usize, usize, usize)>,
    /// Metres up to what the person sits on; none: as high as suits.
    pub sits: Option<Option<f32>>,
    /// How it stands and what the hands reach for.
    pub stance: crate::stance::Said,
}

/// Where a thing that is held stands, from the hand's own frame.
pub fn grip(m: &Model, thick: f32) -> Affine3A {
    let Some(b) = &m.body else { return Affine3A::IDENTITY };
    let mid = b.figure.palm("hand_r", thick).unwrap_or(Vec3::ZERO);
    let (up, front) = along();
    let q = Quat::from_mat3(&glam::Mat3::from_cols(front, up, front.cross(up)));
    Affine3A::from_rotation_translation(q, mid)
}

/// The part and all that hangs on it.
fn with_all(m: &Model, part: usize) -> Vec<bool> {
    let mut on = vec![false; m.parts.len()];
    on[part] = true;
    for i in part + 1..on.len() {
        on[i] = m.parts[i].parent.is_some_and(|p| on[p]);
    }
    on
}

/// Moves a part and all on it.
pub fn shift(m: &mut Model, part: usize, by: Affine3A) {
    let on = with_all(m, part);
    for (_, p) in m.parts.iter_mut().enumerate().filter(|(i, _)| on[*i]) {
        p.frame = by * p.frame;
    }
    for i in m.items.iter_mut().filter(|i| on[i.part]) {
        i.place(by * i.frame);
    }
}

/// How thick a thing is where the hand closes on it; none: nothing of it is
/// there.
fn thick(m: &Model, part: usize, at: Vec3) -> Option<f32> {
    let on = with_all(m, part);
    let its: Vec<_> = m.items.iter().filter(|i| on[i.part] && i.op == Op::Add).collect();
    let far = |p: Vec3| its.iter().map(|i| i.distance(p)).fold(f32::MAX, f32::min);
    let f = m.parts[part].frame * Affine3A::from_translation(at);
    const STEP: f32 = 0.002;
    if far(f.translation.into()) > 0.004 {
        return None;
    }
    let sum: f32 = (0..12)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 12.0;
            let way = f.transform_vector3(Vec3::new(a.cos(), 0.0, a.sin())).normalize_or(Vec3::X);
            let at = |r: f32| Vec3::from(f.translation) + way * r;
            (1..=60).map(|i| i as f32 * STEP).find(|r| far(at(*r)) > 0.0).unwrap_or(0.12) - STEP * 0.5
        })
        .sum();
    Some((sum / 6.0).max(0.004))
}

/// Works out the poses. An error names a line.
pub fn finish(m: &mut Model, said: &Said) -> Result<(), (usize, String, String)> {
    let Some(body) = m.body.clone() else { return Ok(()) };
    let mut hands = said.hands.clone();
    for &(part, hand, line) in &said.held {
        let name = m.parts[part].name.clone();
        let Some(t) = thick(m, part, Vec3::ZERO) else {
            return Err((
                line,
                format!("the hand closes at the joint of '{name}', and none of its shapes is there"),
                "build it round its own 0,0,0, standing up, or move it: hold NAME in hand_r at=0,-0.5,0".into(),
            ));
        };
        let own = body.figure.joints.iter().position(|j| j.name == ["hand_l", "hand_r"][hand]);
        let Some(h) = own.and_then(|j| body.part[j]) else { continue };
        if t > 0.12 {
            m.notes.push(format!(
                "line {line}: '{name}' is {:.0} cm thick where it is held; a hand closes round 12 cm at most",
                t * 100.0
            ));
        }
        let t = t.min(0.12);
        let by = grip(m, t).translation - grip(m, HANDLE).translation;
        let by = m.parts[h].frame.transform_vector3a(by);
        shift(m, part, Affine3A::from_translation(by.into()));
        let hand = hands[hand].get_or_insert_with(|| Hand::new("grip"));
        if hand.shape == "grip" && hand.thick.is_none() {
            hand.thick = Some((t * 1000.0).round() / 1000.0);
        }
    }
    let own: Vec<usize> = m.poses.iter().map(|p| p.0).collect();
    if let Some(b) = &mut m.body {
        b.hands = hands.each_ref().map(|h| h.as_ref().map(Hand::text));
    }
    if let Some(seat) = said.sits {
        sit(m, seat);
    }
    let grips = crate::stance::finish(m, &said.stance, own, said.sits.is_some(), thick)?;
    for (k, t) in grips.into_iter().enumerate() {
        if let Some(t) = t {
            let hand = hands[k].get_or_insert_with(|| Hand::new("grip"));
            if hand.shape == "grip" && hand.thick.is_none() {
                hand.thick = Some((t * 1000.0).round() / 1000.0);
            }
        } else if hands[k].is_none()
            && let Some(t) = m.body.as_ref().and_then(|b| b.hands[k].as_ref())
        {
            hands[k] = Hand::parse(t).ok();
        }
    }
    let posed = |m: &Model, i: usize| m.poses.iter().any(|p| p.0 == i);
    for (k, hand) in hands.iter().enumerate() {
        let rest = Hand::new("rest");
        let said = hand.is_some();
        let hand = hand.as_ref().unwrap_or(&rest);
        let fit = body.figure.closes(true, hand.thick.unwrap_or(HANDLE));
        for (j, p) in body.figure.joints.iter().zip(&body.part) {
            let (Some(p), true) = (p, j.name.ends_with(["_l", "_r"][k])) else {
                continue;
            };
            // Frames on the left are mirrored: both sides turn alike.
            if let Some(q) = hand.turn(&j.name, &fit)
                && (said || !posed(m, *p))
                && q.angle_between(Quat::IDENTITY) > 1e-4
            {
                m.poses.insert(0, (*p, Affine3A::from_quat(q)));
            }
        }
    }
    if let Some(b) = &mut m.body {
        b.hands = hands.map(|h| h.map(|h| h.text()));
    }
    Ok(())
}

/// Bends hips and knees so that the thighs lie on a seat and the feet stand
/// on the floor. Arms that have no pose of their own lie on the thighs.
fn sit(m: &mut Model, seat: Option<f32>) {
    let Some(b) = m.body.clone() else { return };
    let f = &b.figure;
    let rest = f.pose(|_| Quat::IDENTITY, Vec3::ZERO);
    let at = |n: &str| f.find(n).map_or(Vec3::ZERO, |j| rest[j].transform_point3(f.joints[j].bound));
    let (hip, knee) = (at("leg_r"), at("knee_r"));
    let part = |n: &str| f.find(n).and_then(|j| b.part[j]);
    // From the middle of the thigh to its underside.
    let (Some(leg), all) = (f.find("leg_r"), f.posed(&rest).0) else {
        return;
    };
    let mid = hip.lerp(knee, 0.4);
    let under = (0..all.len())
        .filter(|i| crate::body::main_joint(f, *i) == leg && (all[*i].y - mid.y).abs() < 0.03)
        .fold(0.0f32, |a, i| a.max(mid.x - all[i].x));
    let long = hip.distance(knee);
    let high = seat.map_or(knee.y, |s| s + under);
    // The lower legs stand upright: the thighs slope from hip to knee.
    let slope = ((high - knee.y) / long).clamp(-0.8, 0.96).asin();
    let swing = 90.0 - slope.to_degrees();
    let mut add = |n: &str, v: Vec3, shift: Vec3| {
        if let Some(p) = part(n) {
            m.poses.insert(0, (p, Affine3A::from_rotation_translation(turn(v), shift)));
        }
    };
    add("hips", Vec3::ZERO, Vec3::Y * (knee.y + slope.sin() * long - hip.y));
    for s in ["_l", "_r"] {
        add(&format!("leg{s}"), Vec3::new(-swing, 0.0, 0.0), Vec3::ZERO);
        add(&format!("knee{s}"), Vec3::new(swing, 0.0, 0.0), Vec3::ZERO);
    }
    for s in ["_l", "_r"] {
        let on = ["arm", "elbow", "hand"].map(|n| part(&format!("{n}{s}")));
        if on.iter().flatten().any(|p| m.poses.iter().any(|q| q.0 == *p)) {
            continue;
        }
        for (p, v) in on
            .iter()
            .zip([Vec3::new(-15.0, 6.0, 0.0), Vec3::new(-50.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -70.0)])
        {
            if let Some(p) = p {
                m.poses.push((*p, Affine3A::from_quat(turn(v))));
            }
        }
    }
}
