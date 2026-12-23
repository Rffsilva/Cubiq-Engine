//! Whether a body is built like a person's: its measures as shares of its
//! height, against the ranges real adults have.

use glam::Vec3;
use serde::Serialize;

use crate::figure::{Figure, Joint};

/// One measure: what it is, its share of the height, and the range of
/// real adults (after Drillis and Contini, and the ANSUR surveys, a little
/// widened so that odd but real people pass).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Measure {
    pub name: &'static str,
    /// Metres.
    pub metres: f32,
    pub share: f32,
    pub low: f32,
    pub high: f32,
}

impl Measure {
    pub fn right(&self) -> bool {
        (self.low..=self.high).contains(&self.share)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    /// Metres.
    pub height: f32,
    /// How many heads tall; real adults are 6.8 to 8.2.
    pub heads: f32,
    pub measures: Vec<Measure>,
    /// What is wrong, in words. Empty: a real person could look like this.
    pub problems: Vec<String>,
}

/// Finds a joint and its far end by name.
fn joint<'a>(all: &'a [Joint], name: &str) -> Option<&'a Joint> {
    all.iter().find(|j| j.name == name)
}

/// The length of a finger along its bones, from its knuckle to its tip.
fn finger(all: &[Joint], name: &str, side: &str) -> Option<f32> {
    let a = joint(all, &format!("{name}{side}"))?;
    let b = joint(all, &format!("{name}2{side}"))?;
    let c = joint(all, &format!("{name}3{side}"))?;
    Some(a.bound.distance(b.bound) + b.bound.distance(c.bound) + c.bound.distance(c.end?))
}

pub fn check(f: &Figure) -> Check {
    let skin: Vec<Vec3> = f
        .part("skin")
        .map(|p| p.levels[0].iter().flatten().map(|i| f.at[*i as usize]).collect())
        .unwrap_or_default();
    let (lo, hi) = skin.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let height = (hi.y - lo.y).max(1e-6);
    let mut measures = Vec::new();
    let mut problems = Vec::new();
    let mut add = |name, metres: Option<f32>, low, high| match metres {
        Some(m) => {
            let m = Measure {
                name,
                metres: m,
                share: m / height,
                low,
                high,
            };
            if !m.right() {
                problems.push(format!(
                    "{name} is {:.1} cm, {:.3} of the height; real people have {low} to {high}",
                    m.metres * 100.0,
                    m.share
                ));
            }
            measures.push(m);
        }
        None => problems.push(format!("{name} cannot be measured: a joint is missing")),
    };
    let j = |n: &str| joint(&f.joints, n);
    let gap = |a: &str, b: &str| Some(j(a)?.bound.distance(j(b)?.bound));
    // The chin: the lowest skin well in front of the neck, near the middle.
    let front = |p: &&Vec3| {
        j("jaw").is_some_and(|a| p.x > a.bound.x + 0.028 * height && p.y > a.bound.y - 0.09 * height && p.z.abs() < 0.012 * height)
    };
    let chin = skin.iter().filter(front).map(|p| p.y).reduce(f32::min);
    let head = chin.map(|c| hi.y - c);
    add("head, chin to top", head, 0.116, 0.150);
    add("shoulder joint to shoulder joint", gap("arm_l", "arm_r"), 0.165, 0.245);
    add("hip joint to hip joint", gap("leg_l", "leg_r"), 0.080, 0.135);
    add("hip joint above the floor", j("leg_r").map(|a| a.bound.y - lo.y), 0.47, 0.56);
    add("knee above the floor", j("knee_r").map(|a| a.bound.y - lo.y), 0.250, 0.315);
    for (s, arm, fore, hand, foot) in [
        ("_l", "left upper arm", "left forearm", "left hand", "left foot"),
        ("_r", "right upper arm", "right forearm", "right hand", "right foot"),
    ] {
        let n = |x: &str| format!("{x}{s}");
        add(arm, gap(&n("arm"), &n("elbow")), 0.140, 0.200);
        add(fore, gap(&n("elbow"), &n("hand")), 0.125, 0.170);
        let long = finger(&f.joints, "middle", s)
            .zip(gap(&n("hand"), &n("middle")))
            .map(|(a, b)| a + b);
        add(hand, long, 0.094, 0.125);
        let sole = |p: &&Vec3| j(&n("foot")).is_some_and(|a| (p.z - a.bound.z).abs() < 0.05 * height && p.y < lo.y + 0.03 * height);
        let (a, b) = skin
            .iter()
            .filter(sole)
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        add(foot, (b > a).then_some(b - a), 0.132, 0.175);
    }
    // Fingers against the middle one.
    for s in ["_l", "_r"] {
        let side = if s == "_l" { "left" } else { "right" };
        let Some(middle) = finger(&f.joints, "middle", s) else {
            continue;
        };
        for (name, low, high) in [
            ("index", 0.80, 1.02),
            ("ring", 0.80, 1.04),
            ("little", 0.60, 0.90),
            ("thumb", 0.62, 1.20),
        ] {
            match finger(&f.joints, name, s) {
                Some(l) if (low..=high).contains(&(l / middle)) => {}
                Some(l) => problems.push(format!(
                    "{side} {name} finger is {:.2} of the middle one; real hands have {low} to {high}",
                    l / middle
                )),
                None => problems.push(format!("{side} {name} finger is missing")),
            }
        }
    }
    let heads = head.map_or(0.0, |h| height / h);
    let inside_out = inside_out(f);
    if inside_out > 0 {
        problems.push(format!("{inside_out} faces of the skin are folded over; use smaller changes"));
    }
    Check {
        height,
        heads,
        measures,
        problems,
    }
}

/// Faces that look against the skin around them.
fn inside_out(f: &Figure) -> usize {
    let Some(p) = f.part("skin") else { return 0 };
    p.levels[0]
        .iter()
        .filter(|t| {
            let [a, b, c] = t.map(|i| f.at[i as usize]);
            let n = (b - a).cross(c - a);
            // Slivers have no side to speak of.
            n.length() > 1e-8 && t.iter().all(|i| f.normal[*i as usize].dot(n.normalize_or_zero()) < -0.35)
        })
        .count()
}
