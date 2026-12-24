//! Bodies: trees of named bones, and what each bone's three numbers mean.
//!
//! Space: metres, y up, a body faces +x and +z is its right; at rest it
//! stands on the floor (y = 0) with its arms hanging, all turns zero.

use glam::{DQuat, DVec3};

use crate::held::Held;

/// One bone: the joint it turns at, and where it ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// The joint, from the parent's joint, at rest (the root: from the floor).
    pub at: DVec3,
    /// The bone's far end from its joint, when nothing hangs there.
    pub tip: Option<DVec3>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// "human", "dog" or "custom".
    pub kind: String,
    pub bones: Vec<Bone>,
    /// What it holds in its hands.
    pub held: Vec<Held>,
}

/// Which way round a paired bone is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Middle,
}

pub fn side(name: &str) -> Side {
    if name.ends_with("_l") {
        Side::Left
    } else if name.ends_with("_r") {
        Side::Right
    } else {
        Side::Middle
    }
}

/// The name of the bone on the other side ("arm_l" for "arm_r").
pub fn other_side(name: &str) -> String {
    match side(name) {
        Side::Left => format!("{}_r", &name[..name.len() - 2]),
        Side::Right => format!("{}_l", &name[..name.len() - 2]),
        Side::Middle => name.to_string(),
    }
}

/// The bone's name without its side and its number ("arm" for "arm_l",
/// "spine" for "spine2").
pub fn stem(name: &str) -> &str {
    let n = match side(name) {
        Side::Middle => name,
        _ => &name[..name.len() - 2],
    };
    n.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// Signs of a bone's three numbers about the axes (z, x, y): what makes
/// "elbow bend=90" fold the elbow and the same number mean the same thing
/// on the left and the right.
pub fn signs(name: &str) -> [f64; 3] {
    let out = match side(name) {
        Side::Right => -1.0,
        _ => 1.0,
    };
    match side(name) {
        // Trunk: bend forward, lean right, twist right.
        Side::Middle => [-1.0, 1.0, -1.0],
        _ => {
            let bend = match stem(name) {
                "knee" | "foot" => -1.0,
                _ => 1.0,
            };
            [bend, out, -out]
        }
    }
}

/// The words for a bone's three numbers.
pub fn words(name: &str) -> [&'static str; 3] {
    match (side(name), stem(name)) {
        (Side::Middle, _) => ["bend", "lean", "twist"],
        (_, "elbow" | "knee" | "toe") => ["bend", "spread", "twist"],
        (_, "foot") => ["point", "spread", "twist"],
        _ => ["swing", "spread", "twist"],
    }
}

/// Which of the three numbers a word sets.
pub fn channel(word: &str) -> Option<usize> {
    match word {
        "bend" | "swing" | "point" => Some(0),
        "lean" | "spread" => Some(1),
        "twist" => Some(2),
        _ => None,
    }
}

/// The turn for three numbers (degrees): one rotation about the axis they
/// span, so their order never matters and one number alone is exact.
pub fn turn(name: &str, v: DVec3) -> DQuat {
    let s = signs(name);
    exp(DVec3::new(v.y * s[1], v.z * s[2], v.x * s[0]) * std::f64::consts::PI / 180.0)
}

/// The three numbers of a turn (the inverse of [`turn`]).
pub fn numbers(name: &str, q: DQuat) -> DVec3 {
    let s = signs(name);
    let r = log(q) * 180.0 / std::f64::consts::PI;
    DVec3::new(r.z * s[0], r.x * s[1], r.y * s[2])
}

/// Rotation vector (radians) to quaternion.
pub fn exp(r: DVec3) -> DQuat {
    let a = r.length();
    if a < 1e-9 {
        return DQuat::from_xyzw(r.x * 0.5, r.y * 0.5, r.z * 0.5, 1.0).normalize();
    }
    let (s, c) = (a * 0.5).sin_cos();
    let k = s / a;
    DQuat::from_xyzw(r.x * k, r.y * k, r.z * k, c)
}

/// Quaternion to rotation vector (radians, at most a half turn).
pub fn log(q: DQuat) -> DVec3 {
    let q = if q.w < 0.0 { -q } else { q };
    let v = DVec3::new(q.x, q.y, q.z);
    let s = v.length();
    if s < 1e-9 {
        return v * 2.0;
    }
    v * (2.0 * s.atan2(q.w) / s)
}

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

fn bone(bones: &mut Vec<Bone>, name: &str, parent: &str, at: DVec3, tip: Option<DVec3>) {
    let parent = bones.iter().position(|b| b.name == parent);
    bones.push(Bone {
        name: name.into(),
        parent,
        at,
        tip,
    });
}

impl Body {
    /// A person of the given height in metres (proportions of an average
    /// adult, after Winter's segment lengths).
    pub fn human(height: f64) -> Self {
        let mut b = Vec::new();
        let h = height;
        bone(&mut b, "hips", "", v(0.0, 0.525 * h, 0.0), None);
        bone(&mut b, "spine", "hips", v(0.0, 0.06 * h, 0.0), None);
        bone(&mut b, "chest", "spine", v(0.0, 0.10 * h, 0.0), None);
        bone(&mut b, "neck", "chest", v(0.0, 0.15 * h, 0.0), None);
        bone(&mut b, "head", "neck", v(0.01 * h, 0.05 * h, 0.0), Some(v(0.0, 0.115 * h, 0.0)));
        for (s, k) in [("_l", -1.0), ("_r", 1.0)] {
            let n = |x: &str| format!("{x}{s}");
            bone(&mut b, &n("collar"), "chest", v(0.0, 0.125 * h, 0.02 * h * k), None);
            bone(&mut b, &n("arm"), &n("collar"), v(0.0, 0.0, 0.085 * h * k), None);
            bone(&mut b, &n("elbow"), &n("arm"), v(0.0, -0.172 * h, 0.0), None);
            bone(
                &mut b,
                &n("hand"),
                &n("elbow"),
                v(0.0, -0.146 * h, 0.0),
                Some(v(0.0, -0.1 * h, 0.0)),
            );
            bone(&mut b, &n("leg"), "hips", v(0.0, -0.01 * h, 0.052 * h * k), None);
            bone(&mut b, &n("knee"), &n("leg"), v(0.0, -0.236 * h, 0.0), None);
            bone(&mut b, &n("foot"), &n("knee"), v(0.0, -0.24 * h, 0.0), None);
            bone(
                &mut b,
                &n("toe"),
                &n("foot"),
                v(0.075 * h, -0.032 * h, 0.0),
                Some(v(0.04 * h, 0.0, 0.0)),
            );
        }
        Body {
            kind: "human".into(),
            bones: b,
            held: Vec::new(),
        }
    }

    /// A dog of the given shoulder height in metres. Front legs are
    /// arm/elbow/hand, back legs leg/knee/foot/toe, as in anatomy.
    pub fn dog(height: f64) -> Self {
        let mut b = Vec::new();
        let h = height;
        bone(&mut b, "hips", "", v(-0.45 * h, 0.95 * h, 0.0), None);
        bone(&mut b, "spine", "hips", v(0.3 * h, 0.0, 0.0), None);
        bone(&mut b, "chest", "spine", v(0.35 * h, 0.0, 0.0), None);
        bone(&mut b, "neck", "chest", v(0.3 * h, 0.05 * h, 0.0), None);
        bone(&mut b, "head", "neck", v(0.2 * h, 0.25 * h, 0.0), Some(v(0.3 * h, -0.05 * h, 0.0)));
        bone(&mut b, "tail", "hips", v(-0.12 * h, 0.02 * h, 0.0), None);
        bone(
            &mut b,
            "tail2",
            "tail",
            v(-0.25 * h, -0.1 * h, 0.0),
            Some(v(-0.25 * h, -0.05 * h, 0.0)),
        );
        for (s, k) in [("_l", -1.0), ("_r", 1.0)] {
            let n = |x: &str| format!("{x}{s}");
            bone(&mut b, &n("arm"), "chest", v(0.2 * h, -0.2 * h, 0.12 * h * k), None);
            bone(&mut b, &n("elbow"), &n("arm"), v(-0.12 * h, -0.27 * h, 0.0), None);
            bone(
                &mut b,
                &n("hand"),
                &n("elbow"),
                v(0.03 * h, -0.38 * h, 0.0),
                Some(v(0.06 * h, -0.1 * h, 0.0)),
            );
            bone(&mut b, &n("leg"), "hips", v(0.0, -0.1 * h, 0.11 * h * k), None);
            bone(&mut b, &n("knee"), &n("leg"), v(0.12 * h, -0.33 * h, 0.0), None);
            bone(&mut b, &n("foot"), &n("knee"), v(-0.24 * h, -0.27 * h, 0.0), None);
            bone(
                &mut b,
                &n("toe"),
                &n("foot"),
                v(0.08 * h, -0.23 * h, 0.0),
                Some(v(0.07 * h, -0.02 * h, 0.0)),
            );
        }
        Body {
            kind: "dog".into(),
            bones: b,
            held: Vec::new(),
        }
    }

    pub fn named(kind: &str, height: Option<f64>) -> Option<Self> {
        match kind {
            "human" => Some(Self::human(height.unwrap_or(1.75))),
            "dog" => Some(Self::dog(height.unwrap_or(0.55))),
            "custom" => Some(Body {
                kind: "custom".into(),
                bones: Vec::new(),
                held: Vec::new(),
            }),
            _ => None,
        }
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    pub fn children(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.bones.len()).filter(move |&j| self.bones[j].parent == Some(i))
    }

    /// Is `i` a descendant of `of` (or the same)?
    pub fn under(&self, mut i: usize, of: usize) -> bool {
        loop {
            if i == of {
                return true;
            }
            match self.bones[i].parent {
                Some(p) => i = p,
                None => return false,
            }
        }
    }

    /// Joint positions standing at rest.
    pub fn rest(&self) -> Vec<DVec3> {
        let mut out: Vec<DVec3> = Vec::with_capacity(self.bones.len());
        for b in &self.bones {
            let p = b.parent.map_or(DVec3::ZERO, |p| out[p]);
            out.push(p + b.at);
        }
        out
    }

    /// The far end of a bone at rest, from its joint: its tip, or the joint
    /// that hangs from it.
    pub fn end_of(&self, i: usize) -> DVec3 {
        self.bones[i]
            .tip
            .or_else(|| self.children(i).next().map(|c| self.bones[c].at))
            .unwrap_or(DVec3::ZERO)
    }

    /// How far the furthest point hanging from each joint is, along the
    /// bones: how much a turn there moves.
    pub fn reach(&self) -> Vec<f64> {
        let mut out: Vec<f64> = self.bones.iter().map(|b| b.tip.map_or(0.0, |t| t.length())).collect();
        for i in (0..self.bones.len()).rev() {
            if let Some(p) = self.bones[i].parent {
                out[p] = out[p].max(out[i] + self.bones[i].at.length());
            }
        }
        out
    }

    /// Top of the body at rest, metres.
    pub fn height(&self) -> f64 {
        let r = self.rest();
        self.bones
            .iter()
            .zip(&r)
            .map(|(b, p)| p.y.max((*p + b.tip.unwrap_or(DVec3::ZERO)).y))
            .fold(0.1, f64::max)
    }

    /// How tall it is for how it steps: an animal's feelers or long neck
    /// do not make its feet stand any higher.
    pub fn stance(&self) -> f64 {
        let h = self.height();
        let hips = self.bones.first().map_or(h, |b| b.at.y);
        if self.kind == "human" || hips <= 0.0 {
            h
        } else {
            h.min(1.9 * hips)
        }
    }

    /// Bones that touch the ground at rest: feet, or paws.
    pub fn feet(&self) -> Vec<usize> {
        let r = self.rest();
        let h = self.height();
        (0..self.bones.len())
            .filter(|&i| {
                let end = r[i] + self.bones[i].tip.unwrap_or(DVec3::ZERO);
                self.children(i).next().is_none() && end.y < 0.12 * h && side(&self.bones[i].name) != Side::Middle
            })
            .collect()
    }

    pub fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.bones.is_empty() {
            out.push("the body has no bones: start from `body human` or add `bone` lines".into());
        }
        if self.bones.len() > 128 {
            out.push("a body has at most 128 bones".into());
        }
        for (i, b) in self.bones.iter().enumerate() {
            if i > 0 && b.parent.is_none() {
                out.push(format!("bone '{}' needs a parent (only the first bone has none)", b.name));
            }
            if b.at.abs().max_element() > 100.0 || !b.at.is_finite() {
                out.push(format!("bone '{}': at must be within 100 m", b.name));
            }
        }
        out
    }
}
