//! Joints: what holds two bodies together, or one to the world, and the
//! motors in them. A door on its hinge, a drawbridge, a wheel, a crane's
//! rope, a spring under a platform.

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::body::Body;
use crate::exact;

/// Most joints in a game.
pub const MAX_JOINTS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    /// Turns about one axis: a door, a wheel, a drawbridge, a windmill.
    Hinge,
    /// Turns every way about a point: a chain link, a trailer, a lamp.
    Ball,
    /// Nothing moves: two things made one.
    Fixed,
    /// Slides along an axis without turning: a lift, a piston, a drawer.
    Slider,
    /// Two points are at most `length` apart.
    Rope,
    /// Two points are pulled and pushed to `length` apart.
    Spring,
}

/// Drives a hinge (degrees), a slider or a rope (metres).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Motor {
    /// How fast: degrees a second for a hinge, metres a second for a slider
    /// and for a rope that is wound in or let out. Without `to` it goes on
    /// for ever (or to its limit), the other way when below 0.
    #[serde(default)]
    pub speed: f64,
    /// Go to this angle, place or length, and hold it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    /// The most it can do: newton metres for a hinge, newtons for a slider.
    /// Left out: enough to lift what hangs on it several times over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<f64>,
}

/// A joint as games and tools write it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JointSpec {
    pub kind: JointKind,
    /// The entity it holds.
    pub a: u32,
    /// What it holds it to: another entity; left out, the world.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<u32>,
    /// Where the joint is, metres in the world as things stand now (a door's
    /// hinge line). For ropes and springs: the end at `a`. Left out: the
    /// middle of `a`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// Ropes and springs: the other end. Left out: the middle of `b`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[f64; 3]>,
    /// Hinge: the line it turns about. Slider: the way it slides. Left out:
    /// up. For a ball with `swing`: the way it hangs at rest (left out:
    /// down).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f64; 3]>,
    /// How far it goes, [least, most], from how it is now: degrees for a
    /// hinge, metres for a slider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<[f64; 2]>,
    /// Ball: degrees it swings away from how it is now, at the most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<f64>,
    /// Ball: degrees it twists about `axis` either way, at the most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motor: Option<Motor>,
    /// Rope: its length; spring: its length at rest. Left out: as far apart
    /// as the ends are now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    /// Spring: how stiff, in swings a second it would make (default 2), and
    /// how soon it calms down: 0 swings for ever, 1 not at all (default 0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damping: Option<f64>,
    /// How hard it goes: newton metres (newtons for a slider) it takes to
    /// move it. A door stays where it is left.
    #[serde(default)]
    pub friction: f64,
    /// It breaks when pulled harder than this, newtons (a tonne hangs with
    /// about 14,000). Left out: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f64>,
    /// The two things bump into each other (usually they pass through, as a
    /// door does through its post).
    #[serde(default)]
    pub collide: bool,
    /// Ropes and springs: how thick it is drawn, metres (default 0.05; 0:
    /// not drawn), and the material it is drawn of (default
    /// "figure_leather").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thick: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_of: Option<String>,
    /// For finding it again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl JointSpec {
    pub fn new(kind: JointKind, a: u32, b: Option<u32>) -> Self {
        Self {
            kind,
            a,
            b,
            at: None,
            to: None,
            axis: None,
            limits: None,
            swing: None,
            twist: None,
            motor: None,
            length: None,
            stiffness: None,
            damping: None,
            friction: 0.0,
            strength: None,
            collide: false,
            thick: None,
            made_of: None,
            name: String::new(),
        }
    }

    /// What is wrong with its numbers, if anything is.
    pub fn check(&self) -> Result<(), String> {
        use JointKind::*;
        let k = self.kind;
        let finite = |v: &Option<[f64; 3]>| v.is_none_or(|v| v.iter().all(|c| c.is_finite()));
        if !finite(&self.at) || !finite(&self.to) || !finite(&self.axis) {
            return Err("at, to and axis must be three finite numbers".into());
        }
        if self.b == Some(self.a) {
            return Err("a and b are the same entity; leave b out to hold it to the world".into());
        }
        if self.axis.is_some_and(|a| DVec3::from_array(a).length() < 1e-6) {
            return Err("axis must point somewhere, for example {0, 1, 0} for a door".into());
        }
        let only = |given: bool, what: &str, kinds: &[JointKind]| {
            if given && !kinds.contains(&k) {
                let names: Vec<_> = kinds.iter().map(|k| k.name()).collect();
                return Err(format!("{what} is for {} joints, not for a {}", names.join(" and "), k.name()));
            }
            Ok(())
        };
        only(self.limits.is_some(), "limits", &[Hinge, Slider])?;
        only(self.swing.is_some(), "swing", &[Ball])?;
        only(self.twist.is_some(), "twist", &[Ball])?;
        only(self.motor.is_some(), "motor", &[Hinge, Slider, Rope])?;
        only(self.length.is_some(), "length", &[Rope, Spring])?;
        only(self.to.is_some(), "to", &[Rope, Spring])?;
        only(self.stiffness.is_some(), "stiffness", &[Spring])?;
        only(self.damping.is_some(), "damping", &[Spring])?;
        only(self.thick.is_some(), "thick", &[Rope, Spring])?;
        only(self.made_of.is_some(), "made_of", &[Rope, Spring])?;
        only(self.friction != 0.0, "friction", &[Hinge, Slider, Ball])?;
        let within = |v: Option<f64>, lo: f64, hi: f64, what: &str| match v {
            Some(v) if !(v.is_finite() && (lo..=hi).contains(&v)) => Err(format!("{what} must be a number from {lo} to {hi}")),
            _ => Ok(()),
        };
        if let Some([lo, hi]) = self.limits {
            if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
                return Err("limits must be {least, most}, for example {0, 110} degrees".into());
            }
            if k == Hinge && !(lo >= -36000.0 && hi <= 36000.0) {
                return Err("limits of a hinge are at most 36000 degrees (100 turns) either way".into());
            }
        }
        within(self.swing, 0.0, 180.0, "swing")?;
        within(self.twist, 0.0, 180.0, "twist")?;
        within(self.length, 0.0, 1000.0, "length")?;
        within(self.stiffness, 0.05, 20.0, "stiffness")?;
        within(self.damping, 0.0, 10.0, "damping")?;
        within(Some(self.friction), 0.0, 1e12, "friction")?;
        within(self.thick, 0.0, 2.0, "thick")?;
        within(self.strength, 0.0, 1e12, "strength")?;
        if let Some(m) = &self.motor {
            m.check(k)?;
        }
        Ok(())
    }
}

impl Motor {
    pub fn check(&self, k: JointKind) -> Result<(), String> {
        let most = if k == JointKind::Hinge { 7200.0 } else { 100.0 };
        if !(self.speed.is_finite() && self.speed.abs() <= most) {
            let unit = if k == JointKind::Hinge { "degrees" } else { "metres" };
            return Err(format!("motor.speed must be a number of {unit} a second up to {most}"));
        }
        if self.to.is_some_and(|t| !t.is_finite()) {
            return Err("motor.to must be a number".into());
        }
        if self.force.is_some_and(|f| !(f.is_finite() && f >= 0.0)) {
            return Err("motor.force must be a number of 0 or more".into());
        }
        Ok(())
    }
}

impl JointKind {
    pub fn name(self) -> &'static str {
        match self {
            JointKind::Hinge => "hinge",
            JointKind::Ball => "ball",
            JointKind::Fixed => "fixed",
            JointKind::Slider => "slider",
            JointKind::Rope => "rope",
            JointKind::Spring => "spring",
        }
    }
}

/// Numbers a joint keeps from one small step to the next.
pub(crate) const ROWS: usize = 12;

/// A joint in a running game.
#[derive(Clone, Debug)]
pub struct Joint {
    pub spec: JointSpec,
    /// Its place and turn on `a`, from the middle of the body in body axes
    /// (+x of the turn is the axis), and on `b` or in the world.
    pub(crate) on_a: (DVec3, DQuat),
    pub(crate) on_b: (DVec3, DQuat),
    /// Ropes and springs: metres.
    pub length: f64,
    /// Pushes of each row, so that they need not be found again each step.
    pub(crate) held: [f64; ROWS],
    /// The angle in degrees or the place in metres, counted from how it was
    /// made; for ropes and springs how far apart its ends are.
    pub now: f64,
    /// Degrees or metres a second.
    pub speed: f64,
    /// How hard it pulls, newtons, over the last tick.
    pub pull: f64,
    /// Pulled apart; it goes this tick.
    pub(crate) broke: bool,
}

/// Where a body is, or the world.
fn frame(b: Option<&Body>) -> (DVec3, DQuat) {
    b.map_or((DVec3::ZERO, DQuat::IDENTITY), |b| (b.pos, b.rot))
}

impl Joint {
    /// Join two bodies as they are now.
    pub fn new(spec: JointSpec, a: &Body, b: Option<&Body>) -> Result<Self, String> {
        spec.check()?;
        let line = matches!(spec.kind, JointKind::Rope | JointKind::Spring);
        if line && b.is_none() && spec.to.is_none() {
            return Err(format!(
                "a {} needs its other end: to = {{x, y, z}} in the world, or an entity as b",
                spec.kind.name()
            ));
        }
        let at = spec.at.map_or(a.pos, DVec3::from_array);
        let to = match (spec.to, b) {
            (Some(t), _) => DVec3::from_array(t),
            (None, Some(b)) if line => b.pos,
            _ => at,
        };
        let rest = if spec.kind == JointKind::Ball { DVec3::NEG_Y } else { DVec3::Y };
        let axis = spec.axis.map_or(rest, DVec3::from_array).normalize();
        let turn = exact::onto(axis);
        let own = |f: (DVec3, DQuat), p: DVec3| (f.1.inverse() * (p - f.0), (f.1.inverse() * turn).normalize());
        let apart = (to - at).length();
        Ok(Self {
            on_a: own(frame(Some(a)), at),
            on_b: own(frame(b), to),
            length: spec.length.unwrap_or(apart),
            held: [0.0; ROWS],
            now: if line { apart } else { 0.0 },
            speed: 0.0,
            pull: 0.0,
            broke: false,
            spec,
        })
    }

    /// Its two ends in the world.
    pub fn ends(&self, a: &Body, b: Option<&Body>) -> [DVec3; 2] {
        let (fa, fb) = (frame(Some(a)), frame(b));
        [fa.0 + fa.1 * self.on_a.0, fb.0 + fb.1 * self.on_b.0]
    }

    /// Something drives it, so it must not fall asleep.
    pub(crate) fn driven(&self) -> bool {
        let Some(m) = &self.spec.motor else { return false };
        let near = if self.spec.kind == JointKind::Hinge { 0.5 } else { 0.01 };
        let at = if self.spec.kind == JointKind::Rope { self.length } else { self.now };
        match m.to {
            Some(t) => (t - at).abs() > near,
            None => {
                let stop = self.spec.limits.map(|l| if m.speed > 0.0 { l[1] - at } else { at - l[0] });
                m.speed != 0.0 && stop.is_none_or(|s| s > near)
            }
        }
    }
}
