//! First person through the player's own body: the figure that others see,
//! set a little behind the camera, without its head, its arms turned with
//! the view. What it holds, reaches for and what hangs on it then come out
//! right by themselves, because it is the same figure in the same clips.
//!
//! Everything here is in the figure's own space (metres, feet at the
//! origin, facing +x) and changes a [`LocalPose`], so whatever draws or
//! measures the pose sees the same.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{LocalPose, Rig, Warp};

/// How a clip is called that first person plays instead of another:
/// `slash_first` instead of `slash`.
pub const FIRST: &str = "_first";

/// How first person shows the player's own body
/// (`game.set_camera{body = ...}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OwnBody {
    /// Metres the neck stands behind the camera.
    pub back: f64,
    /// Metres the body stands to the right of the camera.
    pub side: f64,
    /// Metres the body stands higher than it does.
    pub up: f64,
    /// Metres the arms are set ahead at the shoulders.
    pub arms: f64,
    /// Degrees the arms turn up and down with the view, at the most.
    /// Hanging arms stay as they are.
    pub follow: f64,
    /// How much of the clip's lean forward or back the trunk keeps, 0 to 1.
    pub lean: f64,
    /// Parts that are not drawn, with all that hangs from them and what
    /// they carry.
    pub hide: Vec<String>,
    /// The parts that turn with the view; empty: the arms, found by name.
    pub turning: Vec<String>,
    /// Clips played instead of others, besides those named like them with
    /// `_first` at the end.
    pub clips: BTreeMap<String, String>,
}

impl Default for OwnBody {
    fn default() -> Self {
        Self {
            back: 0.2,
            side: 0.0,
            up: 0.0,
            arms: 0.1,
            follow: 70.0,
            lean: 0.0,
            hide: vec!["head".into(), "neck".into()],
            turning: Vec::new(),
            clips: BTreeMap::new(),
        }
    }
}

/// The least the neck stays under the camera, metres: a figure taller than
/// the eyes of its character is lowered.
const UNDER: f64 = 0.12;

impl OwnBody {
    /// The rig as first person draws it: its clips for first person in
    /// place of the usual ones, and no models on the hidden parts.
    pub fn rig(&self, rig: &Rig) -> Rig {
        let mut out = rig.clone();
        for (name, clip) in &rig.clips {
            if let Some(n) = name.strip_suffix(FIRST).filter(|n| !n.is_empty()) {
                out.clips.insert(n.to_string(), clip.clone());
            }
        }
        for (name, by) in &self.clips {
            if let Some(clip) = rig.clips.get(by) {
                out.clips.insert(name.clone(), clip.clone());
            }
        }
        for (p, hidden) in out.parts.iter_mut().zip(self.hidden(rig)) {
            if hidden {
                p.model.clear();
            }
        }
        out
    }

    /// Which parts are not drawn.
    pub fn hidden(&self, rig: &Rig) -> Vec<bool> {
        let mut out = vec![false; rig.parts.len()];
        for b in self.hide.iter().filter_map(|n| rig.branch(n)) {
            out.iter_mut().zip(b).for_each(|(o, b)| *o |= b);
        }
        out
    }

    /// Problems with these settings on a rig, in words.
    pub fn check(&self, rig: &Rig) -> Result<(), String> {
        for n in self.turning.iter().chain(&self.hide) {
            // Not every figure has these two.
            if !["head", "neck"].contains(&n.as_str()) && rig.part_index(n).is_none() {
                return Err(format!("the rig has no part '{n}' (it has {})", rig.names()));
            }
        }
        for n in self.clips.values() {
            if !rig.clips.contains_key(n) {
                let all: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
                return Err(format!("the rig has no clip '{n}' (it has {})", all.join(", ")));
            }
        }
        Ok(())
    }

    /// The parts that turn with the view.
    fn turning(&self, rig: &Rig) -> Vec<usize> {
        if !self.turning.is_empty() {
            return self.turning.iter().filter_map(|n| rig.part_index(n)).collect();
        }
        let arm = |i: usize| rig.parts[i].name.contains("arm") && !rig.parts[i].name.contains("armo");
        let above = |i: usize| std::iter::successors(rig.up(i), |u| rig.up(*u));
        let arms: Vec<usize> = (0..rig.parts.len()).filter(|&i| arm(i) && !above(i).any(arm)).collect();
        if !arms.is_empty() {
            return arms;
        }
        let hands = (0..rig.parts.len()).filter(|&i| rig.parts[i].name.starts_with("hand"));
        let mut tops: Vec<usize> = hands.filter_map(|i| rig.limb(i, None).first().copied()).collect();
        tops.dedup();
        tops
    }

    /// The highest part of the trunk that the legs do not hang from.
    fn trunk(&self, rig: &Rig, chest: usize) -> Option<usize> {
        let legs = |i: usize| {
            rig.branch(&rig.parts[i].name).is_some_and(|b| {
                let n = |k: usize| &rig.parts[k].name;
                (0..b.len()).any(|k| b[k] && ["leg", "foot", "thigh", "knee"].iter().any(|l| n(k).contains(l)))
            })
        };
        let mut at = Some(chest).filter(|&c| !legs(c))?;
        while let Some(u) = rig.up(at).filter(|&u| !legs(u)) {
            at = u;
        }
        // The whole figure is no trunk of its own.
        Some(at)
    }

    /// Sets the pose up for a camera `eye` metres above the feet that looks
    /// `pitch` degrees up. After the clips, before what it reaches for.
    pub fn pose(&self, rig: &Rig, local: &mut LocalPose, eye: f64, pitch: f64) {
        if local.0.len() != rig.parts.len() {
            return;
        }
        let turning = self.turning(rig);
        let chest = turning.first().and_then(|&a| rig.up(a));
        // The trunk upright.
        if let Some((c, t)) = chest.and_then(|c| Some((c, self.trunk(rig, c)?))) {
            let up = rig.frames(local).rot[c] * DVec3::Y;
            // Lying down or head over heels there is nothing to set right.
            let lean = up.x.atan2(up.y);
            let much = 1.0 - ((lean.abs().to_degrees() - 60.0) / 40.0).clamp(0.0, 1.0);
            rig.turn_by(local, t, DQuat::from_rotation_z(lean * much * (1.0 - self.lean.clamp(0.0, 1.0))));
        }
        for &a in &turning {
            let f = rig.frames(local);
            let up = rig.up(a).map_or(DQuat::IDENTITY, |u| f.rot[u]);
            let end = rig.end_of(a);
            let to = f.joint[end] + f.rot[end] * DVec3::from_array(rig.parts[end].offset) - f.joint[a];
            local.0[a].1 += up.inverse() * (DVec3::X * self.arms);
            if to.length() > 1e-6 {
                let down = to.angle_between(DVec3::NEG_Y).to_degrees();
                let w = ((down - 20.0) / 40.0).clamp(0.0, 1.0);
                let w = w * w * (3.0 - 2.0 * w);
                let most = self.follow.abs();
                rig.turn_by(local, a, DQuat::from_rotation_z((pitch.clamp(-most, most) * w).to_radians()));
            }
        }
        // The neck behind and under the camera, however the clip moves it.
        let f = rig.frames(local);
        let neck = self
            .hide
            .iter()
            .find_map(|n| rig.part_index(n))
            .or(chest)
            .map_or(DVec3::Y * (eye - UNDER), |i| f.joint[i]);
        let step = DVec3::new(-self.back - neck.x, self.up + (eye - UNDER - neck.y).min(0.0), self.side - neck.z);
        for (i, p) in rig.parts.iter().enumerate() {
            if p.parent.is_none() {
                local.0[i].1 += step;
            }
        }
        // Smooth figures are one skin: the hidden part shrinks to nothing.
        for i in self.hide.iter().filter_map(|n| rig.part_index(n)) {
            local
                .1
                .get_or_insert_with(|| Box::new(Warp::default()))
                .sizes
                .push((i, DVec3::splat(1e-3)));
        }
    }
}

impl Rig {
    /// Turn part `i` by `q`, measured in the figure's space, on its joint.
    fn turn_by(&self, local: &mut LocalPose, i: usize, q: DQuat) {
        let f = self.frames(local);
        let up = self.up(i).map_or(DQuat::IDENTITY, |u| f.rot[u]);
        local.0[i].0 = (up.inverse() * q * f.rot[i]).normalize();
    }

    /// The last part of a limb: its hand, or itself.
    fn end_of(&self, mut i: usize) -> usize {
        while let Some(c) = (i + 1..self.parts.len()).find(|&c| self.up(c) == Some(i)) {
            i = c;
            if self.parts[i].name.starts_with("hand") {
                break;
            }
        }
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_rig;

    fn neck(rig: &Rig, p: &LocalPose) -> DVec3 {
        rig.frames(p).joint[rig.part_index("head").unwrap()]
    }

    fn hand(rig: &Rig, p: &LocalPose) -> DVec3 {
        rig.frames(p).joint[rig.part_index("hand_r").unwrap()]
    }

    #[test]
    fn the_neck_stays_behind_the_camera_and_the_arms_follow_the_view() {
        let rig = builtin_rig(crate::human::HUMAN_RIG).unwrap();
        let own = OwnBody::default();
        for clip in ["idle", "walk", "run"] {
            for k in 0..20 {
                let mut p = rig.pose_at(Some((clip, 0.0)), k as f64 * 0.07);
                own.pose(&rig, &mut p, 1.62, 0.0);
                let n = neck(&rig, &p);
                assert!((n.x + 0.2).abs() < 1e-9 && n.z.abs() < 1e-9 && n.y <= 1.5 + 1e-9, "{clip} {k}: {n}");
                // Upright: the chest is over the hips.
                let f = rig.frames(&p);
                let up = f.rot[rig.part_index("chest").unwrap()] * DVec3::Y;
                assert!(up.x.abs() < 1e-6, "{clip} {k}: {up}");
            }
        }
        // A raised arm goes up and down with the view, up to the limit; one
        // that hangs stays.
        let raised = |pitch: f64, deg: f64| {
            let mut p = rig.rest();
            p.0[rig.part_index("arm_r").unwrap()].0 = DQuat::from_rotation_z(deg.to_radians());
            own.pose(&rig, &mut p, 1.62, pitch);
            hand(&rig, &p)
        };
        assert!(raised(40.0, 80.0).y > raised(0.0, 80.0).y + 0.2);
        assert!(raised(-40.0, 80.0).y < raised(0.0, 80.0).y - 0.15);
        assert!(raised(90.0, 80.0).distance(raised(70.0, 80.0)) < 1e-9);
        assert!(raised(60.0, 5.0).distance(raised(0.0, 5.0)) < 1e-9);
    }

    #[test]
    fn clips_for_first_person_take_the_place_of_the_usual_ones() {
        let mut rig = builtin_rig("player").unwrap();
        let (walk, run) = (rig.clips["walk"].clone(), rig.clips["run"].clone());
        rig.clips.insert("idle_first".into(), walk.clone());
        let own = OwnBody {
            clips: [("jump".to_string(), "run".to_string())].into(),
            ..Default::default()
        };
        let seen = own.rig(&rig);
        assert!(seen.clips["idle"] == walk && seen.clips["jump"] == run);
        assert!(seen.clips["walk"] == walk);
        let head = rig.part_index("head").unwrap();
        assert!(seen.parts[head].model.is_empty() && !rig.parts[head].model.is_empty());
        assert!(own.check(&rig).is_ok());
        let wrong = OwnBody {
            clips: [("jump".to_string(), "fly".to_string())].into(),
            ..Default::default()
        };
        assert!(wrong.check(&rig).unwrap_err().contains("no clip 'fly'"));
    }
}
