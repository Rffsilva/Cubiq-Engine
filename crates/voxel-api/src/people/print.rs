//! Patterns printed on cloth: stripes, zigzags, checks, spots, flowers and
//! camouflage. The cloth is cut along the lines, so that they are sharp.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::paint::{noise, rough};
use super::shape::{Corner, Shell};
use super::wear::{Kind, Map, Wear};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    Stripes,
    Chevron,
    /// Bands both ways, darker where they cross.
    Check,
    /// Round dots in rows that stand between each other.
    Spots,
    /// Small flowers with a pale middle.
    Flowers,
    /// Ragged patches of up to four colours over each other.
    Camo,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Print {
    pub pattern: Pattern,
    /// "#rrggbb".
    pub colour: String,
    /// The other colours of a camouflage, each over the last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<String>,
    /// From one line to the next, metres; how long a patch is.
    #[serde(default = "every")]
    pub every: f32,
    /// How much of the cloth the lines or patches take, 0 to 1.
    #[serde(default = "half")]
    pub amount: f32,
    /// Stripes run up and down instead of round.
    #[serde(default)]
    pub up: bool,
    /// Camouflage of squares that large, metres; 0: ragged patches.
    #[serde(default, skip_serializing_if = "nought")]
    pub pixels: f32,
}

fn every() -> f32 {
    0.06
}
fn half() -> f32 {
    0.5
}
fn nought(v: &f32) -> bool {
    *v == 0.0
}

/// Names of camouflage: the cloth itself, then the patches over each other.
pub const CAMO: [(&str, [&str; 4]); 5] = [
    ("woodland", ["#8b8661", "#4f5c36", "#5c432b", "#22231e"]),
    ("jungle", ["#75824a", "#384a2b", "#594a2d", "#1e281b"]),
    ("desert", ["#c8b288", "#a58a60", "#dccfae", "#84694a"]),
    ("urban", ["#9a9ea0", "#5f6569", "#c8cbcc", "#2b2f33"]),
    ("snow", ["#e6e9ea", "#b4bec3", "#87949b", "#5d686f"]),
];

/// Metres inside a line, below 0 beside it, of lines `every` apart.
fn line(x: f32, every: f32, amount: f32) -> f32 {
    let k = x / every;
    (amount * 0.5 - (k - k.round()).abs()) * every
}

/// How far round and how far down the cloth a place is, and how far it is
/// all the way round.
fn place(m: &Map, w: &Wear, c: &Corner) -> (f32, f32, f32) {
    if w.hung() || w.kind == Kind::Cape {
        return (c.uv.x, c.uv.y, 0.25 * std::f32::consts::TAU);
    }
    let round = |v: Vec3, r: f32| (v.z.atan2(v.x) * r, r * std::f32::consts::TAU);
    if w.kind == Kind::Helmet {
        let (u, all) = round(c.at - m.neck, 0.12);
        return (u, c.at.y, all);
    }
    if (w.kind.top() || w.kind == Kind::Gloves) && m.arm_share(c) > 0.5 {
        let (u, all) = round(Vec3::new(m.off_arm(c.at).x, 0.0, m.off_arm(c.at).y), 0.050);
        return (u, m.along_arm(c.at), all);
    }
    let (mid, r) = m.middle(c.at, w.kind.legs() || w.kind == Kind::Socks);
    let (u, all) = round(c.at - mid, r);
    (u, c.at.y, all)
}

/// How much of a patch of colour `n` is at a place: the highest wins.
fn patch(q: Vec3, n: u32) -> f32 {
    // Long one way, with ragged lobes.
    let q = q * Vec3::new(1.0, 1.75, 1.0);
    let bent = |s: u32| rough(q * 2.1, 40 + 7 * n + s) - 0.5;
    let at = q + Vec3::new(bent(1), bent(2) * 1.2, bent(3)) * 1.15;
    noise(at, 100 + n) * 0.80 + rough(q * 4.2, 130 + n) * 0.20
}

/// Camouflage: the cloth, then each colour's part.
fn camo(m: &Map, w: &Wear, p: &Print, s: Shell) -> Vec<Shell> {
    let colours = 1 + p.more.len();
    let of = 1.35 / p.every;
    // The first one takes the most, the last is thin branches.
    let share = |i: usize| p.amount * [0.86, 0.62, 0.34, 0.24][i.min(3)];
    // A value so that `share` of the cloth lies over it.
    let least = |all: &mut Vec<f32>, share: f32| {
        all.sort_by(f32::total_cmp);
        let k = ((1.0 - share) * all.len() as f32) as usize;
        all.get(k.min(all.len().saturating_sub(1))).copied().unwrap_or(1.0)
    };
    let mut out = vec![Shell::default(); colours + 1];
    if p.pixels > 0.0 {
        let mut s = s;
        let at = |c: &Corner| {
            let (u, v, _) = place(m, w, c);
            Vec2::new(u, v) / p.pixels
        };
        let far = place(m, w, &Corner::default()).2;
        for _ in 0..3 {
            s.score(|c| at(c).x, far / p.pixels * 0.5);
            s.score(|c| at(c).y, f32::MAX);
        }
        let limb = |c: &Corner| {
            let own = m.arm_share(c) > 0.5 || w.kind.legs() && c.at.y < m.crotch;
            if own { 7.0 + if c.at.z > 0.0 { 3.0 } else { 0.0 } } else { 0.0 }
        };
        let cells: Vec<Vec3> = s
            .faces
            .iter()
            .map(|f| {
                let c = f.map(|i| &s.corners[i as usize]);
                let mid = (at(c[0]) + at(c[1]) + at(c[2])) / 3.0;
                let q = (mid.floor() + 0.5) * p.pixels * of;
                Vec3::new(q.x, q.y, limb(c[0]))
            })
            .collect();
        let mut mine = vec![0; cells.len()];
        for i in 0..colours {
            let v: Vec<f32> = cells.iter().map(|q| patch(*q, i as u32)).collect();
            let edge = least(&mut v.clone(), share(i));
            for (k, v) in mine.iter_mut().zip(&v).filter(|(_, v)| **v > edge) {
                let _ = v;
                *k = i + 1;
            }
        }
        for (k, part) in out.iter_mut().enumerate() {
            part.corners = s.corners.clone();
            part.faces = s.faces.iter().zip(&mine).filter(|f| *f.1 == k).map(|f| *f.0).collect();
            part.tidy();
        }
        return out;
    }
    let at = |c: &Corner| {
        let q = if (w.kind.top() || w.kind == Kind::Gloves) && m.arm_share(c) > 0.5 {
            let v = m.off_arm(c.at);
            Vec3::new(v.x + 3.0, m.along_arm(c.at), v.y + v.z.abs() + if c.at.z > 0.0 { 5.0 } else { 0.0 })
        } else {
            c.at
        };
        q * of
    };
    let mut rest = s;
    for i in (0..colours).rev() {
        let value = |c: &Corner| patch(at(c), i as u32);
        let edge = least(&mut rest.corners.iter().map(value).collect(), share(i));
        let mut on = rest.clone();
        on.cut(|c| value(c) - edge);
        rest.cut(|c| edge - value(c));
        out[i + 1] = on;
    }
    out[0] = rest;
    out
}

/// The cloth without the lines, then the parts of each other colour: of a
/// check one band and where two cross, of flowers the leaves and the middle.
pub fn split(m: &Map, w: &Wear, p: &Print, s: &Shell) -> Vec<Shell> {
    let mut s = s.clone();
    if p.pattern == Pattern::Camo {
        return camo(m, w, p, s);
    }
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
    // From the middle of the nearest spot.
    let spot = |c: &Corner| {
        let (u, v, all) = place(m, w, c);
        let (wide, high) = (whole(p.every, all), p.every * 0.866);
        let row = (v / high).round();
        let u = u + (row.rem_euclid(2.0)) * wide * 0.5;
        Vec2::new(u - (u / wide).round() * wide, v - row * high)
    };
    let size = p.every * 0.52 * p.amount.sqrt();
    let dot = |c: &Corner| size - spot(c).length();
    let leaves = |c: &Corner| {
        let v = spot(c);
        size * (0.72 + 0.42 * (2.5 * v.to_angle()).cos().abs()) - v.length()
    };
    let middle = |c: &Corner| size * 0.34 - spot(c).length();
    let two = |s: &Shell, f: &dyn Fn(&Corner) -> f32| {
        let (mut a, mut b) = (s.clone(), s.clone());
        a.cut(f);
        b.cut(|c| -f(c));
        [a, b]
    };
    let one = |f: &dyn Fn(&Corner) -> f32| {
        let [on, off] = two(&s, f);
        vec![off, on]
    };
    match p.pattern {
        Pattern::Stripes if p.up => one(&round),
        Pattern::Stripes => one(&down),
        Pattern::Chevron => one(&zigzag),
        Pattern::Spots => one(&dot),
        Pattern::Flowers => {
            let [on, off] = two(&s, &leaves);
            let [mid, on] = two(&on, &middle);
            vec![off, on, mid]
        }
        Pattern::Check => {
            let [a, b] = two(&s, &down);
            let ([both, mut single], [more, none]) = (two(&a, &round), two(&b, &round));
            single.join(more);
            vec![none, single, both]
        }
        Pattern::Camo => Vec::new(),
    }
}
