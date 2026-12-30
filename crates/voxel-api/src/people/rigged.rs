//! A smooth person moved by a rig: the rig's parts keep doing their work
//! (clips, hits, things carried) and are not drawn; the person goes where
//! they go, joint by joint, by name.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use glam::{DAffine3, Mat4, Quat, Vec3};
use voxel_anim::{LocalPose, Rig};

use voxel_human::Figure;

use super::mould::{Mould, Saved};
use super::{Extra, Made, Person, ScenePerson, make_with};

pub struct Rigged {
    pub made: Made,
    held: Vec<Held>,
}

/// Something in a hand.
struct Held {
    hand: String,
    thing: String,
    /// The way its shaft points at rest, from the fist to the far end.
    shaft: Vec3,
    /// How far the shaft goes on behind the fist and before it.
    ends: [f32; 2],
    /// Where the rig's own hand closes round it, in that hand.
    fist: Vec3,
}

/// Which way a held thing points at rest and how far it goes both ways.
/// Swords stand up; a pole or a spear may lie any way in its rig. What is
/// not long and thin (a mug, a lantern) counts as standing up.
fn shaft(at: impl Iterator<Item = Vec3> + Clone) -> (Vec3, [f32; 2]) {
    let far = at.clone().max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
    let mut way = far.unwrap_or(Vec3::Y).normalize_or(Vec3::Y);
    let wide = at.clone().map(|p| (p - way * p.dot(way)).length()).fold(0.0, f32::max);
    if way.y > 0.95 || wide > 0.4 * far.map_or(0.0, Vec3::length) {
        way = Vec3::Y;
    }
    let ends = at.fold([0.0f32; 2], |e, p| [e[0].max(-p.dot(way)), e[1].max(p.dot(way))]);
    (way, ends)
}

fn bones(rig: &Rig) -> impl Iterator<Item = (&str, &str, Vec3)> {
    rig.parts
        .iter()
        .filter_map(|p| Some((p.name.as_str(), p.parent.as_deref()?, Vec3::from(p.pivot.map(|v| v as f32)))))
}

/// The turn a wrist needs so that a handle lies in the closed fist: blade
/// out at the thumb, its edge where the knuckles point.
pub fn wrist(arm: Quat, blade: Quat) -> Quat {
    let (x, down) = (blade * Vec3::Y, blade * Vec3::X);
    let want = Quat::from_mat3(&glam::Mat3::from_cols(x, -down, x.cross(-down)));
    let turn = (arm.inverse() * want).normalize();
    limit(turn, 1.5)
}

fn limit(turn: Quat, most: f32) -> Quat {
    let turn = if turn.w < 0.0 { -turn } else { turn };
    let far = turn.to_axis_angle().1;
    Quat::IDENTITY.slerp(turn, (most / far.max(1e-3)).min(1.0)).normalize()
}

/// The turn (in the world) that lays a hand along a handle with the blade
/// out at the thumb. First the forearm rolls, as far as arms can, then the
/// wrist bends a little. `fore`: down the forearm.
fn along(hand: Quat, fore: Vec3, handle: Vec3) -> Quat {
    let flat = |v: Vec3| v - fore * v.dot(fore);
    let (x, to) = (flat(hand * Vec3::X), flat(handle));
    let far = fore.dot(x.cross(to)).atan2(x.dot(to));
    // Held the other way round where an arm cannot roll to it, and nothing
    // jumps on the way there.
    let share = ((std::f32::consts::PI - far.abs()) / 0.6).clamp(0.0, 1.0) * (to.length() / 0.35).min(1.0);
    let roll = Quat::from_axis_angle(fore, far.clamp(-2.0, 2.0) * share);
    let x = roll * hand * Vec3::X;
    let to = if x.dot(handle) < 0.0 { -handle } else { handle };
    // Square to the handle either way round is as good: the wrist stays
    // straight there, or it would snap from one to the other.
    let sure = (x.dot(to) / 0.3).min(1.0);
    limit(Quat::from_rotation_arc(x, to), 0.6 * sure) * roll
}

/// Bends an arm so that its wrist comes to a place, and turns the hand there.
fn reach<'a>(
    rig: &'a Rig,
    turns: &mut HashMap<&'a str, Quat>,
    whole: &impl Fn(&HashMap<&str, Quat>, &str) -> Quat,
    stand: &impl Fn(&HashMap<&str, Quat>, &str) -> Vec3,
    hand: &str,
    to: Vec3,
    turn: Quat,
) {
    let name = |n: &str| rig.part_index(n).map(|i| rig.parts[i].name.as_str());
    let end = &hand[hand.len() - 2..];
    let Some(hand) = name(hand) else { return };
    if let (Some(arm), Some(elbow)) = (name(&format!("arm{end}")), name(&format!("elbow{end}"))) {
        let (s, e, w) = (stand(turns, arm), stand(turns, elbow), stand(turns, hand));
        let (a, b) = ((e - s).length(), (w - e).length());
        let far = (to - s).length().clamp((a - b).abs() + 0.02, a + b - 0.003);
        let (upper, lower) = (whole(turns, arm), whole(turns, elbow));
        let above = upper * turns[arm].inverse();
        // The bend that makes the arm as long as it has to be.
        let hinge = (e - s).cross(w - e).normalize_or(upper * Vec3::Z);
        let bend = |d: f32| ((d * d - a * a - b * b) / (2.0 * a * b)).clamp(-1.0, 1.0).acos();
        let lower = Quat::from_axis_angle(hinge, bend(far) - bend((w - s).length())) * lower;
        let w = e + lower * (whole(turns, elbow).inverse() * (w - e));
        let swing = Quat::from_rotation_arc((w - s).normalize_or(Vec3::X), (to - s).normalize_or(Vec3::X));
        let (upper, lower) = (swing * upper, swing * lower);
        // Round the trunk, not through it: the elbow swivels by as little
        // as that takes.
        let line = (to - s).normalize_or(Vec3::X);
        let elbow_at = s + swing * (e - s);
        let wrist_at = s + swing * (w - s);
        let (low, high) = (stand(turns, "hips"), stand(turns, "neck"));
        let trunk = whole(turns, if rig.part_index("chest").is_some() { "chest" } else { "spine" }).inverse();
        let deep = |a: f32| {
            let e = s + Quat::from_axis_angle(line, a) * (elbow_at - s);
            (0..4)
                .map(|i| {
                    let p = e.lerp(wrist_at, i as f32 * 0.25);
                    let k = ((p - low).dot(high - low) / (high - low).length_squared().max(1e-6)).clamp(0.0, 1.0);
                    let q = trunk * (p - low.lerp(high, k));
                    (1.0 - Vec3::new(q.x / 0.145, 0.0, q.z / 0.175).length()).max(0.0)
                })
                .sum::<f32>()
        };
        let mut best = (deep(0.0), 0.0f32);
        for i in 1..=18 {
            if best.0 <= 0.0 {
                break;
            }
            for a in [i as f32 * 0.1, i as f32 * -0.1] {
                // Less inside is worth turning for, a hair less is not.
                let d = deep(a) + 0.03 * a.abs();
                if d < best.0 {
                    best = (d, a);
                }
            }
        }
        let swivel = Quat::from_axis_angle(line, best.1);
        let (upper, lower) = (swivel * upper, swivel * lower);
        turns.insert(arm, (above.inverse() * upper).normalize());
        turns.insert(elbow, (upper.inverse() * lower).normalize());
    }
    let up = rig.parts.iter().find(|p| p.name == hand).and_then(|p| p.parent.as_deref());
    let above = up.map_or(Quat::IDENTITY, |u| whole(turns, u));
    turns.insert(hand, (above.inverse() * turn).normalize());
}

/// Gives a body the shoulders and limbs of a rig, so that what the clips
/// were made for (feet on the floor, two hands on one handle) still fits.
/// `grip`: where a handle goes through a hand, in the rig's hand.
fn refit(f: &mut Figure, rig: &Rig, grip: Option<Vec3>) {
    let part = |n: &str| rig.part_index(n);
    let rest = f.pose(|_| Quat::IDENTITY, Vec3::ZERO);
    let stands: Vec<Vec3> = f.joints.iter().zip(&rest).map(|(j, m)| m.transform_point3(j.bound)).collect();
    let Some(hips) = f.find("hips") else { return };
    let whole = |n: &str| {
        let mut at = Vec3::ZERO;
        let mut i = part(n);
        while let Some(k) = i {
            at += Vec3::from(rig.parts[k].pivot.map(|v| v as f32));
            i = rig.parts[k].parent.as_deref().and_then(part);
        }
        at
    };
    let base = whole("hips");
    // Where joints should stand; those not said go with their parent.
    // The soles stay on the floor, whatever the length of the legs.
    let legs = f.find("foot_r").filter(|_| part("foot_r").is_some() && part("leg_r").is_some());
    let raise = legs.map_or(0.0, |i| stands[i].y - (stands[hips].y + whole("foot_r").y - base.y));
    let mut want: Vec<Vec3> = stands.iter().map(|s| *s + Vec3::Y * raise).collect();
    let mut moved = vec![false; f.joints.len()];
    for i in 0..f.joints.len() {
        let name = f.joints[i].name.clone();
        let stem = name.trim_end_matches("_l").trim_end_matches("_r");
        let up = f.joints[i].parent;
        if matches!(stem, "arm" | "elbow" | "hand" | "leg" | "knee" | "foot") && part(&name).is_some() {
            want[i] = stands[hips] + Vec3::Y * raise + whole(&name) - base;
            if stem == "hand"
                && let (Some(g), Some(p)) = (grip, super::palm(f, &name))
            {
                // The fist's middle where the rig has the handle.
                want[i] += Vec3::new(g.x, g.y, 0.0) - Vec3::new(p.x, p.y, p.z * 0.6);
            }
            moved[i] = true;
        } else if let Some(u) = up.filter(|u| moved[*u]) {
            want[i] = want[u] + stands[i] - stands[u];
            moved[i] = true;
        }
    }
    // Twist joints stay half way along their bone.
    for i in 0..f.joints.len() {
        let name = f.joints[i].name.clone();
        let Some((a, end)) = name.split_once("_twist") else { continue };
        let below = if a == "arm" { "elbow" } else { "hand" };
        if let (Some(a), Some(b)) = (f.find(&format!("{a}{end}")), f.find(&format!("{below}{end}"))) {
            let k = (stands[i] - stands[a]).length() / (stands[b] - stands[a]).length().max(1e-4);
            want[i] = want[a].lerp(want[b], k);
        }
    }
    // What each joint does to the skin round it, standing at rest: turned
    // and stretched along its bone.
    let next = |i: usize| -> Option<usize> {
        let (stem, end) = f.joints[i].name.rsplit_once('_')?;
        let to = match stem {
            "arm" | "arm_twist" => "elbow",
            "elbow" | "elbow_twist" => "hand",
            "leg" => "knee",
            "knee" => "foot",
            _ => return None,
        };
        f.find(&format!("{to}_{end}"))
    };
    let warp: Vec<Mat4> = (0..f.joints.len())
        .map(|i| {
            let shape = match next(i) {
                Some(k) => {
                    let (a, b) = (stands[k] - stands[i], want[k] - want[i]);
                    let (la, lb) = (a.length().max(1e-4), b.length().max(1e-4));
                    let d = a / la;
                    let grow = glam::Mat3::IDENTITY + glam::Mat3::from_cols(d * d.x, d * d.y, d * d.z) * (lb / la - 1.0);
                    glam::Mat3::from_quat(Quat::from_rotation_arc(d, b / lb)) * grow
                }
                None => glam::Mat3::IDENTITY,
            };
            Mat4::from_translation(want[i]) * Mat4::from_mat3(shape) * Mat4::from_translation(-stands[i])
        })
        .collect();
    // From the corners to the standing body, moved, and back.
    let mut turned: Vec<Mat4> = Vec::with_capacity(f.joints.len());
    let new_bound: Vec<Vec3> = {
        let mut out: Vec<Vec3> = Vec::with_capacity(want.len());
        for i in 0..want.len() {
            let b = match f.joints[i].parent {
                Some(u) => {
                    let turn = rest[u].inverse();
                    out[u] + turn.transform_vector3(want[i] - want[u])
                }
                None => f.joints[i].bound + want[i] - stands[i],
            };
            out.push(b);
        }
        out
    };
    for i in 0..want.len() {
        // The same turn as before, about the new place.
        let turn = Mat4::from_mat3(glam::Mat3::from_mat4(rest[i].inverse()));
        let back = Mat4::from_translation(new_bound[i]) * turn * Mat4::from_translation(-want[i]);
        turned.push(back * warp[i] * rest[i]);
    }
    let (at, normal) = f.posed(&turned);
    f.at = at;
    f.normal = normal;
    let ends: Vec<Option<Vec3>> = f
        .joints
        .iter()
        .zip(&turned)
        .map(|(j, m)| j.end.map(|e| m.transform_point3(e)))
        .collect();
    for i in 0..want.len() {
        let u = f.joints[i].parent;
        let turn = glam::Mat3::from_mat4(f.joints[i].undo);
        f.joints[i].at = u.map_or(f.joints[i].at + want[i] - stands[i], |u| want[i] - want[u]);
        f.joints[i].bound = new_bound[i];
        f.joints[i].undo = Mat4::from_mat3(turn) * Mat4::from_translation(-new_bound[i]);
        f.joints[i].end = ends[i];
    }
}

impl Rigged {
    /// `worn`: a Clay model on the same joints.
    pub fn new(p: &Person, worn: Option<&Mould>, rig: &Rig) -> Result<Rigged, String> {
        let mut plain = Figure::new(&super::who(p)?.0);
        let handle = rig
            .parts
            .iter()
            .find(|q| q.parent.as_deref().is_some_and(|u| u.starts_with("hand_")) && p.things.iter().any(|t| t.on == q.name))
            .map(|q| Vec3::from(q.pivot.map(|v| v as f32)));
        refit(&mut plain, rig, handle);
        // A tail swings about the place where it is tied.
        let knot = super::hair::knot(&super::Skull::new(&plain), p.hair)
            .zip(plain.find("head"))
            .map(|(k, h)| {
                let rest = plain.pose(|_| Quat::IDENTITY, Vec3::ZERO)[h];
                rest.transform_point3(k) - rest.transform_point3(plain.joints[h].bound)
            });
        let mut held = Vec::new();
        let extras: Vec<Extra> = bones(rig)
            .filter(|(n, _, _)| plain.find(n).is_none())
            .map(|(name, parent, mut at)| {
                if parent.starts_with("hand_") && p.things.iter().any(|t| t.on == name) {
                    held.push((parent.to_string(), name.to_string(), Vec3::new(at.x, at.y, 0.0)));
                    // The hand was moved so that its fist is at the handle.
                    at = super::palm(&plain, parent).unwrap_or(at);
                }
                Extra {
                    name: name.into(),
                    parent: parent.into(),
                    at: if name == "mane" { knot.unwrap_or(at) } else { at },
                }
            })
            .collect();
        let mut made = make_with(p, plain, &extras)?;
        if let Some(w) = worn {
            made.wear(w);
        }
        let held = held
            .into_iter()
            .map(|(hand, thing, fist)| {
                let j = made.figure.find(&thing);
                let own = j.map_or(Mat4::IDENTITY, |j| made.figure.joints[j].undo);
                let its = made.meshes.iter().flat_map(|m| &m.is.vertices);
                let its = its.filter(|v| v.weight[0] == 255 && Some(v.joint[0] as usize) == j);
                let (shaft, ends) = shaft(its.map(|v| own.transform_point3(v.at.into())));
                Held {
                    hand,
                    thing,
                    shaft,
                    ends,
                    fist,
                }
            })
            .collect();
        Ok(Rigged { made, held })
    }

    /// `place`: from the figure's space (feet at the origin, facing +x) to
    /// the world.
    pub fn posed(&self, rig: &Rig, local: &LocalPose, place: DAffine3) -> ScenePerson {
        let f = &self.made.figure;
        let part = |n: &str| rig.part_index(n);
        let mut turns: HashMap<&str, Quat> = rig
            .parts
            .iter()
            .zip(&local.0)
            .map(|(p, l)| (p.name.as_str(), l.0.as_quat().normalize()))
            .collect();
        // Turns from the figure down to a part.
        let whole = |turns: &HashMap<&str, Quat>, n: &str| {
            let mut q = Quat::IDENTITY;
            let mut at = part(n);
            while let Some(i) = at {
                q = turns[rig.parts[i].name.as_str()] * q;
                at = rig.parts[i].parent.as_deref().and_then(part);
            }
            q
        };
        let fore = |turns: &HashMap<&str, Quat>, hand: &str| {
            let up = part(hand).and_then(|h| rig.parts[h].parent.as_deref()).unwrap_or(hand);
            whole(turns, up) * Vec3::NEG_Y
        };
        // Where joints stand, and the middle of a fist, in the figure's space.
        let stand = |turns: &HashMap<&str, Quat>, n: &str| {
            let to = f.pose(|n| turns.get(n).copied().unwrap_or(Quat::IDENTITY), Vec3::ZERO);
            f.find(n).map_or(Vec3::ZERO, |i| to[i].transform_point3(f.joints[i].bound))
        };
        let fist = |hand: &str| super::palm(f, hand).unwrap_or(Vec3::ZERO);
        let placed = rig.pose(local);
        let joint = |i: usize| placed[i].centre - placed[i].rot * glam::DVec3::from_array(rig.parts[i].offset);
        let mut grips = [false; 2];
        let mut slid = Vec::new();
        for Held {
            hand,
            thing,
            shaft,
            ends,
            fist: own_fist,
        } in &self.held
        {
            let (Some(a), Some(b)) = (part(hand), part(thing)) else { continue };
            let blade = whole(&turns, thing);
            let axis = blade * *shaft;
            let old = whole(&turns, hand);
            // Where the rig has it, so that it still fits its sheath.
            let middle = match part("hips") {
                Some(h) => stand(&turns, "hips") + (joint(b) - joint(h)).as_vec3(),
                None => stand(&turns, hand) + old * fist(hand),
            };
            // A clip that moves a pole lets it slide through the hand: the
            // fist stays where the rig's hand is and the pole goes on.
            let slide = if local.0.get(b).is_some_and(|l| l.1.length() > 1e-3) {
                (joint(a) + placed[a].rot * own_fist.as_dvec3() - joint(b)).as_vec3().dot(axis)
            } else {
                0.0
            };
            let middle = middle + axis * slide;
            if slide != 0.0 {
                slid.push((thing.as_str(), axis * -slide));
            }
            let new = along(old, fore(&turns, hand), axis) * old;
            reach(rig, &mut turns, &whole, &stand, hand, middle - new * fist(hand), new);
            // The blade keeps its own turn.
            turns.insert(rig.parts[b].name.as_str(), (new.inverse() * blade).normalize());
            grips[hand.ends_with("_r") as usize] = true;
            // The other hand, when it is at the handle too.
            let other = if hand.ends_with("_r") { "hand_l" } else { "hand_r" };
            if part(other).is_none() {
                continue;
            }
            let old = whole(&turns, other);
            let from = stand(&turns, other) + old * fist(other);
            let down = (from - middle).dot(axis);
            let gap = (from - middle - axis * down).length();
            // On a long shaft anywhere, on a sword only at its handle.
            let (behind, before) = (ends[0] + slide, ends[1] - slide);
            let long = ends[0] > 0.4;
            let (low, high) = if long { (behind + 0.05, before) } else { (0.36, 0.10) };
            let share =
                ((0.17 - gap) / 0.05).clamp(0.0, 1.0) * ((down + low) / 0.06).clamp(0.0, 1.0) * ((high - down) / 0.05).clamp(0.0, 1.0);
            if share > 0.0 {
                let new = along(old, fore(&turns, other), axis) * old;
                let new = old.slerp(new, share);
                // Beside the first hand: below it on a sword.
                let down = match long {
                    true => down.abs().max(0.088).copysign(down).max(0.03 - behind),
                    false => down.clamp(-0.13, -0.088),
                };
                let to = from.lerp(middle + axis * down, share);
                reach(rig, &mut turns, &whole, &stand, other, to - new * fist(other), new);
                grips[other.ends_with("_r") as usize] = share > 0.4;
            }
        }
        // A tail does not swing through the head.
        if let Some(m) = part("mane") {
            let q = turns["mane"];
            let d = q * Vec3::NEG_Y;
            if d.x > 0.05 {
                let to = Vec3::new(0.05, d.y, d.z).normalize_or(Vec3::Y);
                turns.insert(rig.parts[m].name.as_str(), (Quat::from_rotation_arc(d, to) * q).normalize());
            }
        }
        let step = match (part("hips"), f.find("hips")) {
            (Some(i), Some(j)) => {
                let pivot = rig.parts[i].pivot;
                let k = if part("leg_r").is_some() {
                    1.0
                } else {
                    f.joints[j].bound.y / (pivot[1] as f32).max(0.1)
                };
                // Clips are written round the pivot; the body's own hips
                // may stand a little before or behind it.
                local.0.get(i).map_or(Vec3::ZERO, |l| l.1.as_vec3() * k)
            }
            _ => Vec3::ZERO,
        };
        let mut out = self.made.posed(|n| turns.get(n).copied(), step, place, grips);
        for (thing, by) in slid {
            let Some(first) = f.find(thing) else { continue };
            // With what hangs from it; parents come before their children.
            let mut goes = vec![false; f.joints.len()];
            for i in first..f.joints.len() {
                goes[i] = i == first || f.joints[i].parent.is_some_and(|u| goes[u]);
                if goes[i] {
                    out.joints[i] = Mat4::from_translation(by) * out.joints[i];
                }
            }
        }
        // Parts left out (the head, in first person) shrink to nothing.
        for (i, _) in local.1.iter().flat_map(|w| &w.sizes).filter(|s| s.1.max_element() < 0.01) {
            let Some(first) = rig.parts.get(*i).and_then(|p| f.find(&p.name)) else {
                continue;
            };
            let at = out.joints[first].transform_point3(f.joints[first].bound);
            let small = Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(1e-3)) * Mat4::from_translation(-at);
            let mut goes = vec![false; f.joints.len()];
            for i in first..f.joints.len() {
                goes[i] = i == first || f.joints[i].parent.is_some_and(|u| goes[u]);
                if goes[i] {
                    out.joints[i] = small * out.joints[i];
                }
            }
        }
        out
    }
}

/// People made before or being made, shared by rigs with the same parts.
type Ready = OnceLock<Result<Arc<Rigged>, String>>;

fn shelf() -> &'static Mutex<HashMap<u64, Arc<Ready>>> {
    static S: OnceLock<Mutex<HashMap<u64, Arc<Ready>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn slot(p: &Person, worn: Option<&Saved>, rig: &Rig) -> (Arc<Ready>, bool) {
    let parts: Vec<_> = rig.parts.iter().map(|q| (&q.name, &q.parent, q.pivot.map(f64::to_bits))).collect();
    let key = super::key((serde_json::to_string(p).unwrap_or_default(), worn, parts));
    let mut all = shelf().lock().unwrap_or_else(|e| e.into_inner());
    let new = !all.contains_key(&key);
    (all.entry(key).or_default().clone(), new)
}

/// The person for this rig, made now if it has to be (a second or two).
pub fn get(p: &Person, worn: Option<&Saved>, rig: &Rig) -> Result<Arc<Rigged>, String> {
    slot(p, worn, rig).0.get_or_init(|| dressed(p, worn, rig)).clone()
}

fn dressed(p: &Person, worn: Option<&Saved>, rig: &Rig) -> Result<Arc<Rigged>, String> {
    let worn = worn.map(super::mould::get).transpose()?;
    Rigged::new(p, worn.as_deref(), rig).map(Arc::new)
}

/// The same without waiting: none while it is made in the background.
pub fn soon(p: &Person, worn: Option<&Saved>, rig: &Rig) -> Option<Result<Arc<Rigged>, String>> {
    let (s, new) = slot(p, worn, rig);
    if new {
        let (s, p, worn, rig) = (
            s.clone(),
            p.clone(),
            worn.cloned(),
            Rig {
                clips: Default::default(),
                ..rig.clone()
            },
        );
        std::thread::spawn(move || {
            s.get_or_init(|| dressed(&p, worn.as_ref(), &rig));
        });
    }
    s.get().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DQuat, DVec3};

    /// A swordsman's rig: longer arms than people have, a sword in the right hand.
    fn rig() -> Rig {
        let part = |n: &str, up: Option<&str>, at: [f64; 3]| serde_json::json!({"name": n, "model": n, "parent": up, "pivot": at, "offset": [0.0, 0.0, 0.0]});
        let mut parts = vec![part("hips", None, [0.0, 0.88, 0.0]), part("chest", Some("hips"), [0.0, 0.25, 0.0])];
        for (s, z) in [("_l", -1.0), ("_r", 1.0)] {
            let n = |a: &str| format!("{a}{s}");
            parts.extend([
                part(&n("arm"), Some("chest"), [0.0, 0.20, 0.18 * z]),
                part(&n("elbow"), Some(&n("arm")), [0.0, -0.30, 0.0]),
                part(&n("hand"), Some(&n("elbow")), [0.0, -0.26, 0.0]),
                part(&n("leg"), Some("hips"), [0.0, -0.03, 0.09 * z]),
                part(&n("knee"), Some(&n("leg")), [0.0, -0.39, 0.0]),
                part(&n("foot"), Some(&n("knee")), [0.0, -0.38, 0.0]),
            ]);
        }
        parts.push(part("blade", Some("hand_r"), [0.01, -0.05, 0.0]));
        serde_json::from_value(serde_json::json!({"parts": parts})).unwrap()
    }

    fn person() -> Person {
        serde_json::from_value(serde_json::json!({
            "body": "woman athletic height=1.66",
            "things": [{"on": "blade", "clay": "model sword\nbox size=0.03,0.9,0.02 at=0,0.4,0\n"}]
        }))
        .unwrap()
    }

    fn at(r: &Rigged, s: &ScenePerson, n: &str) -> Vec3 {
        let f = &r.made.figure;
        let i = f.find(n).unwrap();
        s.joints[i].transform_point3(f.joints[i].bound)
    }

    #[test]
    fn a_person_takes_the_rigs_limbs_and_holds_its_sword() {
        let rig = rig();
        let r = Rigged::new(&person(), None, &rig).unwrap();
        let mut local = LocalPose(vec![(DQuat::IDENTITY, DVec3::ZERO); rig.parts.len()], None);
        let s = r.posed(&rig, &local, DAffine3::IDENTITY);
        let far = |a: &str, b: &str| (at(&r, &s, a) - at(&r, &s, b)).length();
        for (a, b, l) in [
            ("arm_l", "elbow_l", 0.30),
            ("leg_l", "knee_l", 0.39),
            ("knee_r", "foot_r", 0.38),
            ("arm_l", "arm_r", 0.36),
        ] {
            assert!((far(a, b) - l).abs() < 0.004, "{a} to {b}: {} for {l}", far(a, b));
        }
        // Whatever the arm does, the fist closes where the sword is, and the
        // sword keeps the clip's turn.
        for (bend, lift) in [(20.0f64, 10.0f64), (80.0, 40.0), (110.0, 150.0)] {
            let set = |l: &mut LocalPose, n: &str, q: DQuat| l.0[rig.part_index(n).unwrap()].0 = q;
            set(&mut local, "arm_r", DQuat::from_rotation_z(lift.to_radians()));
            set(&mut local, "elbow_r", DQuat::from_rotation_z(bend.to_radians()));
            set(&mut local, "blade", DQuat::from_rotation_z(-1.2));
            let s = r.posed(&rig, &local, DAffine3::IDENTITY);
            let f = &r.made.figure;
            let (fist, _) = r.made.grip(&s.joints, "hand_r").unwrap();
            let sword = at(&r, &s, "blade");
            assert!((fist - sword).length() < 0.01, "fist {fist}, sword {sword}");
            let want = rig.pose(&local)[rig.part_index("blade").unwrap()].rot.as_quat() * Vec3::Y;
            let k = f.find("blade").unwrap();
            let is = s.joints[k].transform_vector3(f.joints[k].undo.inverse().transform_vector3(Vec3::Y));
            assert!(is.dot(want) > 0.999, "the sword points {is}, not {want}");
            // Arms bend, they do not stretch.
            let l = (at(&r, &s, "arm_r") - at(&r, &s, "elbow_r")).length();
            assert!((l - 0.30).abs() < 0.004, "the upper arm became {l}");
        }
    }

    #[test]
    fn a_pole_that_lies_forward_slides_through_the_fist() {
        // The pole points ahead at rest and hangs beside the hand.
        let mut rig = rig();
        let b = rig.part_index("blade").unwrap();
        rig.parts[b].pivot = [0.0, -0.08, 0.2];
        let person: Person = serde_json::from_value(serde_json::json!({
            "body": "woman athletic height=1.66",
            "things": [{"on": "blade", "clay": "model pole\nbox size=1.7,0.04,0.04 at=0.25,0,0\n"}]
        }))
        .unwrap();
        let r = Rigged::new(&person, None, &rig).unwrap();
        assert!(r.held[0].shaft.x > 0.99 && (r.held[0].ends[0] - 0.6).abs() < 0.03);
        let mut local = LocalPose(vec![(DQuat::IDENTITY, DVec3::ZERO); rig.parts.len()], None);
        for (bend, slide) in [(40.0f64, 0.0f64), (70.0, 0.25), (90.0, -0.3)] {
            local.0[rig.part_index("elbow_r").unwrap()].0 = DQuat::from_rotation_z(bend.to_radians());
            // Into the hand, and on along itself.
            local.0[b].1 = DVec3::new(-slide, 0.0, -0.2);
            let s = r.posed(&rig, &local, DAffine3::IDENTITY);
            let (fist, _) = r.made.grip(&s.joints, "hand_r").unwrap();
            let k = r.made.figure.find("blade").unwrap();
            let own = (s.joints[k] * r.made.figure.joints[k].undo.inverse())
                .inverse()
                .transform_point3(fist);
            assert!((own - Vec3::X * slide as f32).length() < 0.02, "slid {slide}: the fist is at {own}");
        }
    }

    #[test]
    fn a_hand_turns_toward_the_blade_without_jumps() {
        let mut before: Option<Quat> = None;
        for i in 0..=720 {
            let a = (i as f32 * 0.5).to_radians();
            let q = along(Quat::IDENTITY, Vec3::NEG_Y, Vec3::new(a.cos(), 0.2, a.sin()).normalize());
            if let Some(b) = before {
                assert!(b.angle_between(q) < 0.12, "jumps by {} at {i}", b.angle_between(q));
            }
            before = Some(q);
        }
    }
}
