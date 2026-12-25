//! Patterns printed on cloth: stripes, zigzags, checks. The cloth is cut
//! along the lines, so that they are sharp.

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::shape::{Corner, Shell};
use super::wear::{Kind, Map, Wear};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    Stripes,
    Chevron,
    /// Bands both ways, darker where they cross.
    Check,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Print {
    pub pattern: Pattern,
    /// "#rrggbb".
    pub colour: String,
    /// From one line to the next, metres.
    #[serde(default = "every")]
    pub every: f32,
    /// How much of the cloth the lines take, 0 to 1.
    #[serde(default = "half")]
    pub amount: f32,
    /// Stripes run up and down instead of round.
    #[serde(default)]
    pub up: bool,
}

fn every() -> f32 {
    0.06
}
fn half() -> f32 {
    0.5
}

/// Metres inside a line, below 0 beside it, of lines `every` apart.
fn line(x: f32, every: f32, amount: f32) -> f32 {
    let k = x / every;
    (amount * 0.5 - (k - k.round()).abs()) * every
}

/// How far round and how far down the cloth a place is, and how far it is
/// all the way round.
fn place(m: &Map, w: &Wear, c: &Corner) -> (f32, f32, f32) {
    if matches!(w.kind, Kind::Skirt | Kind::Sleeves) {
        return (c.uv.x, c.uv.y, 0.25 * std::f32::consts::TAU);
    }
    let round = |v: Vec3, r: f32| (v.z.atan2(v.x) * r, r * std::f32::consts::TAU);
    if w.kind.top() && m.arm_share(c) > 0.5 {
        let (u, all) = round(Vec3::new(m.off_arm(c.at).x, 0.0, m.off_arm(c.at).y), 0.050);
        return (u, m.along_arm(c.at), all);
    }
    let (mid, r) = m.middle(c.at, w.kind.legs() || w.kind == Kind::Socks);
    let (u, all) = round(c.at - mid, r);
    (u, c.at.y, all)
}

/// The cloth without the lines, with one of them, and where two cross.
pub fn split(m: &Map, w: &Wear, p: &Print, s: &Shell) -> [Shell; 3] {
    let mut s = s.clone();
    // Lines finer than the triangles would break up.
    let edge = |s: &Shell| {
        let long = s
            .faces
            .iter()
            .map(|f| s.corners[f[0] as usize].at.distance(s.corners[f[1] as usize].at));
        long.sum::<f32>() / s.faces.len().max(1) as f32
    };
    while edge(&s) > p.every * p.amount.min(1.0 - p.amount) * 0.45 && s.faces.len() < 90_000 {
        s.finer();
    }
    // A whole number of lines goes round, so that they meet behind.
    let whole = |every: f32, all: f32| all / (all / every).round().max(1.0);
    let down = |c: &Corner| {
        let (_, v, _) = place(m, w, c);
        line(v, p.every, p.amount)
    };
    let round = |c: &Corner| {
        let (u, _, all) = place(m, w, c);
        line(u, whole(p.every, all), p.amount)
    };
    let zigzag = |c: &Corner| {
        let (u, v, all) = place(m, w, c);
        let k = u / whole(p.every * 2.0, all);
        line(v + (k - k.round()).abs() * p.every * 2.0, p.every, p.amount) * 0.7
    };
    let two = |s: &Shell, f: &dyn Fn(&Corner) -> f32| {
        let (mut a, mut b) = (s.clone(), s.clone());
        a.cut(f);
        b.cut(|c| -f(c));
        [a, b]
    };
    let one = |f: &dyn Fn(&Corner) -> f32| {
        let [on, off] = two(&s, f);
        [off, on, Shell::default()]
    };
    match p.pattern {
        Pattern::Stripes if p.up => one(&round),
        Pattern::Stripes => one(&down),
        Pattern::Chevron => one(&zigzag),
        Pattern::Check => {
            let [a, b] = two(&s, &down);
            let ([both, mut single], [more, none]) = (two(&a, &round), two(&b, &round));
            single.join(more);
            [none, single, both]
        }
    }
}
