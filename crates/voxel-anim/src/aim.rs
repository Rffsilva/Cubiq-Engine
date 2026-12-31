//! What a pose does about the place it is really in: a limb bent so that
//! its end comes to a point, a head turned to look at one, feet set on the
//! ground that is there. Everything here is in the figure's own space
//! (metres, feet at the origin, facing +x) and changes a [`LocalPose`], so
//! whatever draws or measures a pose sees the same.

use glam::{DQuat, DVec3};

use crate::{LocalPose, Rig};

/// A limb on its way to a point.
#[derive(Clone, Copy, Debug)]
pub struct Reach<'a> {
    /// The end that comes there: "hand_r", "paw_fl".
    pub part: &'a str,
    /// The highest part of the limb that may move (none: found by itself,
    /// see [`Rig::limb`]).
    pub top: Option<&'a str>,
    /// Which point of the part, metres from its joint in the part's turn.
    pub point: DVec3,
    pub to: DVec3,
    /// 0 leaves the clip as it is, 1 is there; between, the end is on the
    /// straight line from where the clip has it.
    pub weight: f64,
    /// The part keeps the turn the clip gives it (feet on the ground);
    /// otherwise it goes with the piece above it (a hand).
    pub level: bool,
}

/// A head turned to a point.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub part: &'a str,
    pub to: DVec3,
    pub weight: f64,
    /// Farthest it turns to a side, and up or down, degrees from where the
    /// body faces.
    pub turn: f64,
    pub tilt: f64,
}

/// Every part's turn and joint in the figure's space.
pub(crate) struct Frames {
    pub rot: Vec<DQuat>,
    pub joint: Vec<DVec3>,
}

/// Which side a part is on, by its name: "arm_l", "leg_br", "paw_left".
fn side(name: &str) -> Option<char> {
    name.split('_').skip(1).find_map(|w| {
        let w = w.trim_end_matches(|c: char| c.is_ascii_digit());
        match w {
            "l" | "fl" | "bl" | "hl" | "ml" | "left" => Some('l'),
            "r" | "fr" | "br" | "hr" | "mr" | "right" => Some('r'),
            _ => None,
        }
    })
}

/// Straighter than this a joint has no bend to go by, radians.
const STRAIGHT: f64 = 0.12;
/// The most a joint folds, radians.
const FOLD: f64 = 2.6;

impl Rig {
    pub(crate) fn up(&self, i: usize) -> Option<usize> {
        self.parts[i].parent.as_deref().and_then(|n| self.part_index(n)).filter(|u| *u < i)
    }

    pub(crate) fn frames(&self, pose: &LocalPose) -> Frames {
        let n = self.parts.len();
        let mut f = Frames {
            rot: Vec::with_capacity(n),
            joint: Vec::with_capacity(n),
        };
        for (i, p) in self.parts.iter().enumerate() {
            let (turn, shift) = pose.0.get(i).copied().unwrap_or((DQuat::IDENTITY, DVec3::ZERO));
            let (r, at) = self.up(i).map_or((DQuat::IDENTITY, DVec3::ZERO), |u| (f.rot[u], f.joint[u]));
            f.joint.push(at + r * (DVec3::from_array(p.pivot) + shift));
            f.rot.push((r * turn).normalize());
        }
        f
    }

    /// The limb that ends in part `i`, from its top down to `i`. It starts
    /// where the body does: at the last part on the same side by name
    /// ("arm_r"), or below the last part something else hangs from too.
    pub fn limb(&self, i: usize, top: Option<usize>) -> Vec<usize> {
        let mut out = vec![i];
        let own = side(&self.parts[i].name);
        while let Some(u) = self.up(out[out.len() - 1]) {
            if out.last() == top.as_ref() {
                break;
            }
            let goes_on = match (top, own) {
                (Some(_), _) => true,
                (None, Some(_)) => side(&self.parts[u].name) == own,
                (None, None) => {
                    let kids = (0..self.parts.len()).filter(|&c| self.up(c) == Some(u)).count();
                    kids < 2 && self.up(u).is_some()
                }
            };
            if !goes_on {
                break;
            }
            out.push(u);
        }
        out.reverse();
        out
    }

    /// How far the end of a limb gets from its top at the most: the sum of
    /// its pieces, down to `point` of part `i`.
    pub fn arm_length(&self, i: usize, top: Option<usize>, point: DVec3) -> f64 {
        let limb = self.limb(i, top);
        let bones: f64 = limb[1..].iter().map(|&p| DVec3::from_array(self.parts[p].pivot).length()).sum();
        bones + point.length()
    }

    /// Where a point of a part is in this pose.
    pub fn spot(&self, pose: &LocalPose, i: usize, point: DVec3) -> DVec3 {
        let f = self.frames(pose);
        f.joint[i] + f.rot[i] * point
    }

    /// Which way a joint without a bend folds: knees back, elbows forward.
    fn hinge(&self, i: usize) -> DVec3 {
        let n = &self.parts[i].name;
        let back = ["knee", "shin", "calf"].iter().any(|k| n.starts_with(k));
        if back { DVec3::NEG_Z } else { DVec3::Z }
    }

    /// Bends a limb so that its end comes to a point. The joints keep the
    /// way they bend in the clip; they only bend more or less, and the
    /// whole limb swings. Returns the metres still missing: 0 there, more
    /// when the point is out of reach.
    pub fn reach(&self, pose: &mut LocalPose, r: &Reach) -> f64 {
        let Some(end) = self.part_index(r.part) else { return f64::INFINITY };
        let f = self.frames(pose);
        let limb = self.limb(end, r.top.and_then(|t| self.part_index(t)));
        let tip = f.joint[end] + f.rot[end] * r.point;
        let goal = tip.lerp(r.to, r.weight.clamp(0.0, 1.0));
        if r.weight <= 0.0 {
            return tip.distance(r.to);
        }
        // What bends: the joints but the last, when that is a hand that goes
        // along or a foot that keeps its turn.
        let whole = limb.len() < 3 && !(r.level && limb.len() == 2);
        let moving = if whole { &limb[..] } else { &limb[..limb.len() - 1] };
        let (tip, goal) = if r.level && !whole {
            let at = f.rot[end] * r.point;
            (tip - at, goal - at)
        } else {
            (tip, goal)
        };
        // The pieces between the joints, as the clip has them.
        let pieces: Vec<DVec3> = (0..moving.len())
            .map(|k| moving.get(k + 1).map_or(tip, |&n| f.joint[n]) - f.joint[moving[k]])
            .collect();
        // How each joint but the first is bent, and about what.
        let bends: Vec<(DVec3, f64)> = (1..pieces.len())
            .map(|k| {
                let (a, b) = (pieces[k - 1].normalize_or_zero(), pieces[k].normalize_or_zero());
                let across = a.cross(b);
                let angle = across.length().atan2(a.dot(b));
                let own = f.rot[moving[k]] * self.hinge(moving[k]);
                let flat = |v: DVec3| (v - a * v.dot(a)).normalize_or_zero();
                let sure = (angle / STRAIGHT).min(1.0);
                let axis = flat(across.normalize_or_zero() * sure + own * (1.0 - sure));
                (if axis == DVec3::ZERO { own } else { axis }, angle)
            })
            .collect();
        // `s` from -1 (straight) over 0 (as it is) to 1 (folded).
        let turns = |s: f64| -> Vec<DQuat> {
            let mut q = DQuat::IDENTITY;
            let mut out = vec![q];
            for &(axis, angle) in &bends {
                let more = if s < 0.0 { angle * s } else { (FOLD - angle).max(0.0) * s };
                q *= DQuat::from_axis_angle(axis, more);
                out.push(q);
            }
            out
        };
        let line = |turns: &[DQuat]| pieces.iter().zip(turns).map(|(p, q)| *q * *p).sum::<DVec3>();
        let start = f.joint[moving[0]];
        let far = (goal - start).length();
        let (mut low, mut high) = (-1.0, 1.0);
        let s = if bends.is_empty() || line(&turns(-1.0)).length() <= far {
            -1.0
        } else if line(&turns(1.0)).length() >= far {
            1.0
        } else {
            for _ in 0..48 {
                let mid = (low + high) * 0.5;
                if line(&turns(mid)).length() > far {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            (low + high) * 0.5
        };
        let bent = turns(s);
        let now = line(&bent);
        let swing = match (now.try_normalize(), (goal - start).try_normalize()) {
            (Some(a), Some(b)) => DQuat::from_rotation_arc(a, b),
            _ => DQuat::IDENTITY,
        };
        let mut above = self.up(moving[0]).map_or(DQuat::IDENTITY, |u| f.rot[u]);
        for (&i, q) in moving.iter().zip(&bent) {
            let new = (swing * *q * f.rot[i]).normalize();
            pose.0[i].0 = (above.inverse() * new).normalize();
            above = new;
        }
        if r.level && !whole {
            pose.0[end].0 = (above.inverse() * f.rot[end]).normalize();
        }
        self.spot(pose, end, r.point).distance(r.to)
    }

    /// Turns a head to look at a point, the neck taking part of the way.
    /// Returns the degrees still missing.
    pub fn look(&self, pose: &mut LocalPose, l: &Look) -> f64 {
        let Some(head) = self.part_index(l.part) else { return 180.0 };
        let neck = self.up(head).filter(|&u| self.parts[u].name.contains("neck"));
        let f = self.frames(pose);
        let base = self.up(neck.unwrap_or(head)).map_or(DQuat::IDENTITY, |u| f.rot[u]);
        let eye = DVec3::from_array(self.parts[head].offset);
        let mut left = 180.0;
        // The neck moves the eyes a little: twice is enough.
        let start = pose.clone();
        let mut from = f.joint[head] + f.rot[head] * eye;
        for _ in 0..3 {
            let Some(way) = (l.to - from).try_normalize() else { return 0.0 };
            let d = base.inverse() * way;
            let turn = d.z.atan2(d.x).to_degrees();
            let tilt = d.y.atan2(d.x.hypot(d.z)).to_degrees();
            // Straight behind neither side is better: it looks away again.
            let ease = ((175.0 - turn.abs()) / 30.0).clamp(0.0, 1.0);
            let weight = (l.weight * ease * ease * (3.0 - 2.0 * ease)).clamp(0.0, 1.0);
            let (to_side, up) = (turn.clamp(-l.turn, l.turn), tilt.clamp(-l.tilt, l.tilt));
            let want = base * DQuat::from_rotation_y(-to_side.to_radians()) * DQuat::from_rotation_z(up.to_radians());
            let new = f.rot[head].slerp(want, weight);
            *pose = start.clone();
            let mut above = self.up(head).map_or(DQuat::IDENTITY, |u| f.rot[u]);
            if let Some(n) = neck {
                let share = DQuat::IDENTITY.slerp(new * f.rot[head].inverse(), 0.4);
                let turned = (share * f.rot[n]).normalize();
                pose.0[n].0 = (base.inverse() * turned).normalize();
                above = turned;
            }
            pose.0[head].0 = (above.inverse() * new).normalize();
            let g = self.frames(pose);
            from = g.joint[head] + g.rot[head] * eye;
            left = (g.rot[head] * DVec3::X)
                .angle_between((l.to - from).normalize_or(DVec3::X))
                .to_degrees();
        }
        left
    }

    /// The parts it stands on: its feet, paws or hooves, or for other names
    /// the ends of the limbs that touch the ground at rest.
    pub fn feet(&self) -> Vec<usize> {
        let f = self.frames(&self.rest());
        let bottom = |i: usize| (f.joint[i].y + 2.0 * self.parts[i].offset[1]).min(f.joint[i].y);
        let top = (0..self.parts.len()).map(|i| f.joint[i].y).fold(0.0, f64::max);
        let low = |i: &usize| bottom(*i) < top * 0.15 + 0.02;
        let named = |i: &usize| ["foot", "paw", "hoof"].iter().any(|n| self.parts[*i].name.starts_with(n));
        let all: Vec<usize> = (0..self.parts.len()).filter(|i| self.up(*i).is_some()).filter(low).collect();
        let feet: Vec<usize> = all.iter().copied().filter(named).collect();
        // Animals built like people stand on their hands too.
        let hands = |i: &usize| self.parts[*i].name.starts_with("hand");
        if !feet.is_empty() {
            return feet.into_iter().chain(all.into_iter().filter(hands)).collect();
        }
        let ends = |i: &usize| !(0..self.parts.len()).any(|c| self.up(c) == Some(*i));
        all.into_iter()
            .filter(ends)
            .filter(|i| side(&self.parts[*i].name).is_some())
            .collect()
    }

    /// Sets the feet on the ground that is under them. `under` tells how
    /// far the ground at a point (x, z) is above the figure's own floor
    /// (none: nothing there). Steps up to `most` metres are followed; the
    /// body comes down so that the lowest foot gets there. `lifts` keeps
    /// what each foot was raised by, for whoever wants it to change
    /// gradually: what it returns is used.
    pub fn stand(&self, pose: &mut LocalPose, most: f64, mut under: impl FnMut(DVec3) -> Option<f64>, lifts: impl FnOnce(&mut Vec<f64>)) {
        let feet = self.feet();
        let f = self.frames(pose);
        let mut lift: Vec<f64> = feet
            .iter()
            .map(|&i| under(f.joint[i] + f.rot[i] * DVec3::from_array(self.parts[i].offset)))
            // Over an edge a foot stays where the clip has it.
            .map(|h| h.filter(|h| h.abs() <= most).unwrap_or(0.0))
            .collect();
        lifts(&mut lift);
        let down = lift.iter().copied().fold(0.0, f64::min);
        if lift.iter().all(|l| l.abs() < 1e-4) {
            return;
        }
        for (i, p) in pose.0.iter_mut().enumerate() {
            if self.up(i).is_none() {
                p.1.y += down;
            }
        }
        for (&i, l) in feet.iter().zip(&lift) {
            self.reach(
                pose,
                &Reach {
                    part: &self.parts[i].name,
                    top: None,
                    point: DVec3::ZERO,
                    to: f.joint[i] + DVec3::Y * *l,
                    weight: 1.0,
                    level: true,
                },
            );
            // As the clip had it, whatever moved above.
            let g = self.frames(pose);
            let above = self.up(i).map_or(DQuat::IDENTITY, |u| g.rot[u]);
            pose.0[i].0 = (above.inverse() * f.rot[i]).normalize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_rig;

    fn tip(rig: &Rig, i: usize) -> DVec3 {
        DVec3::from_array(rig.parts[i].offset) * 2.0
    }

    #[test]
    fn a_hand_comes_to_the_point_and_the_arm_keeps_its_length() {
        for name in ["human", "player"] {
            let rig = builtin_rig(name).unwrap();
            let hand = rig.part_index("hand_r").unwrap();
            let limb: Vec<&str> = rig.limb(hand, None).iter().map(|&i| rig.parts[i].name.as_str()).collect();
            assert_eq!(limb, ["arm_r", "elbow_r", "hand_r"], "{name}");
            for clip in ["idle", "walk"] {
                for (x, y, z) in [
                    (0.4, 1.3, 0.2),
                    (0.3, 0.9, 0.1),
                    (0.35, 1.0, 0.0),
                    (0.1, 1.7, 0.4),
                    (0.3, 0.95, 0.3),
                ] {
                    let mut pose = rig.pose_at(Some((clip, 0.0)), 0.3);
                    let to = DVec3::new(x, y, z);
                    let r = Reach {
                        part: "hand_r",
                        top: None,
                        point: tip(&rig, hand),
                        to,
                        weight: 1.0,
                        level: false,
                    };
                    let gap = rig.reach(&mut pose, &r);
                    assert!(gap < 1e-3, "{name} {clip} {to}: {gap} m short");
                    // The hand still sits straight on the forearm.
                    assert_eq!(pose.0[hand], rig.pose_at(Some((clip, 0.0)), 0.3).0[hand]);
                }
            }
        }
    }

    #[test]
    fn half_way_is_half_way_and_too_far_says_so() {
        let rig = builtin_rig("human").unwrap();
        let hand = rig.part_index("hand_l").unwrap();
        let clip = rig.pose_at(Some(("idle", 0.0)), 0.5);
        let from = rig.spot(&clip, hand, DVec3::ZERO);
        let to = DVec3::new(0.35, 1.2, -0.1);
        let mut r = Reach {
            part: "hand_l",
            top: None,
            point: DVec3::ZERO,
            to,
            weight: 0.0,
            level: false,
        };
        let mut pose = clip.clone();
        rig.reach(&mut pose, &r);
        assert_eq!(pose, clip);
        // No jump as it sets off, and none on the way.
        let mut before = from;
        for i in 1..=40 {
            (r.weight, pose) = (i as f64 / 40.0, clip.clone());
            rig.reach(&mut pose, &r);
            let at = rig.spot(&pose, hand, DVec3::ZERO);
            assert!(at.distance(from.lerp(to, r.weight)) < 1e-3, "{i}");
            assert!(at.distance(before) < 0.05, "{i}");
            before = at;
        }
        (r.to, r.weight) = (DVec3::new(3.0, 1.3, 0.0), 1.0);
        let gap = rig.reach(&mut pose, &r);
        assert!((1.8..2.6).contains(&gap), "{gap}");
    }

    #[test]
    fn a_head_looks_at_a_point_as_far_as_it_turns() {
        let rig = builtin_rig("human").unwrap();
        let look = |to: DVec3| {
            let mut pose = rig.pose_at(Some(("idle", 0.0)), 0.2);
            rig.look(
                &mut pose,
                &Look {
                    part: "head",
                    to,
                    weight: 1.0,
                    turn: 70.0,
                    tilt: 45.0,
                },
            )
        };
        for to in [DVec3::new(2.0, 1.6, 1.5), DVec3::new(2.0, 0.8, -1.0), DVec3::new(1.0, 2.2, 0.0)] {
            assert!(look(to) < 1.0, "{to}: {} degrees off", look(to));
        }
        // To the side and a little behind: it turns 70 degrees and stops.
        let past = look(DVec3::new(-0.6, 1.6, 2.0));
        assert!((25.0..50.0).contains(&past), "{past}");
    }

    #[test]
    fn feet_stand_on_steps() {
        let rig = builtin_rig("human").unwrap();
        let feet = rig.feet();
        let names: Vec<&str> = feet.iter().map(|&i| rig.parts[i].name.as_str()).collect();
        assert_eq!(names, ["foot_l", "foot_r"]);
        let clip = rig.rest();
        let was: Vec<DVec3> = feet.iter().map(|&i| rig.spot(&clip, i, DVec3::ZERO)).collect();
        // The left foot over a step down, the right one over a step up.
        for (l, r) in [(-0.2, 0.0), (0.0, 0.2), (-0.15, 0.1)] {
            let mut pose = clip.clone();
            rig.stand(&mut pose, 0.35, |p| Some(if p.z < 0.0 { l } else { r }), |_| {});
            for (k, want) in [(0, l), (1, r)] {
                let at = rig.spot(&pose, feet[k], DVec3::ZERO);
                assert!(at.distance(was[k] + DVec3::Y * want) < 0.004, "{l} {r}: foot {k} at {at}");
                let f = rig.frames(&pose);
                assert!(f.rot[feet[k]].angle_between(DQuat::IDENTITY) < 1e-6);
            }
        }
        // Over the edge of a cliff it stays as it is.
        let mut pose = clip.clone();
        rig.stand(&mut pose, 0.35, |p| (p.z > 0.0).then_some(0.0), |_| {});
        assert_eq!(pose, clip);
    }
}
