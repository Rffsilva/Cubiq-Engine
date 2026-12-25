//! A person as a jointed mesh that a renderer can move.

use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};

use crate::base::{Base, base};
use crate::person::Person;

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    /// From the parent's joint at rest, metres: standing, arms hanging.
    pub at: Vec3,
    /// From where the corners are to this joint's own space at rest.
    pub undo: Mat4,
    /// Where it is among the corners.
    pub bound: Vec3,
    /// The far end, there.
    pub end: Option<Vec3>,
}

#[derive(Clone, Debug)]
pub struct Part {
    /// skin, or `bare`: only the skin that shows when the tights are worn;
    /// eye, lashes, brows, teeth, tongue; tights, skirt and hair are
    /// shapes that follow the body, to cut clothes and hair from.
    pub name: String,
    /// Triangles, finest first: near, room, street, far. May be empty.
    pub levels: [Vec<[u32; 3]>; 4],
}

/// Metres, y up, facing +x, +z is the person's right. The corners stand
/// with half raised arms; with every joint's turn at zero the arms hang.
#[derive(Clone, Debug)]
pub struct Figure {
    pub at: Vec<Vec3>,
    pub normal: Vec<Vec3>,
    /// Along the texture's u; the fourth number is the side of v.
    pub tangent: Vec<Vec4>,
    /// From the top left of the texture.
    pub uv: Vec<Vec2>,
    pub joint: Vec<[u8; 4]>,
    pub weight: Vec<[f32; 4]>,
    pub parts: Vec<Part>,
    pub joints: Vec<Joint>,
}

/// The turn that takes one pair of directions to another.
fn frame(a: Vec3, b: Vec3) -> Mat3 {
    let x = a.normalize_or(Vec3::Y);
    let z = x.cross(b).normalize_or(Vec3::Z);
    Mat3::from_cols(x, z.cross(x), z)
}

fn between(a: Vec3, b: Vec3, to_a: Vec3, to_b: Vec3) -> Quat {
    Quat::from_mat3(&(frame(to_a, to_b) * frame(a, b).transpose())).normalize()
}

/// The part of a turn that is about `axis`.
pub fn twist(q: Quat, axis: Vec3) -> Quat {
    let v = axis * Vec3::new(q.x, q.y, q.z).dot(axis);
    let t = Quat::from_xyzw(v.x, v.y, v.z, q.w);
    if t.length_squared() < 1e-12 {
        Quat::IDENTITY
    } else {
        t.normalize()
    }
}

impl Figure {
    pub fn new(p: &Person) -> Figure {
        let b = base();
        let raw = p.corners();
        let floor = b.parts[0].levels[0]
            .iter()
            .flat_map(|t| t.map(|p| raw[b.corner[p as usize] as usize].y))
            .fold(f32::MAX, f32::min);
        // It looks along z; we look along x.
        let mut corners: Vec<Vec3> = raw.iter().map(|c| Vec3::new(c.z, c.y - floor, -c.x) * 1e-4).collect();
        open_mouth(b, &mut corners, p.open);
        let plain = corners.clone();
        define(b, &mut corners, p);
        fit(b, &plain, &mut corners);
        if p.heels > 0.0 {
            on_heels(b, &mut corners, p.heels);
        }
        let smooth = normals(b, &corners);
        let at: Vec<Vec3> = b
            .corner
            .iter()
            .zip(&b.lifted)
            .map(|(c, l)| corners[*c as usize] + smooth[*c as usize] * if *l { 0.0006 } else { 0.0 })
            .collect();
        let normal: Vec<Vec3> = b.corner.iter().map(|c| smooth[*c as usize]).collect();
        let uv: Vec<Vec2> = b.uv.iter().map(|u| Vec2::new(u[0], 1.0 - u[1])).collect();
        let parts: Vec<Part> = b
            .parts
            .iter()
            .map(|p| Part {
                name: p.name.clone(),
                levels: p.levels.clone(),
            })
            .collect();
        let tangent = tangents(&at, &normal, &uv, &parts);
        let joints = joints(b, &corners);
        let weight = weights(b, &corners);
        let whole = Figure {
            at,
            normal,
            tangent,
            uv,
            joint: b.corner.iter().map(|c| b.joint[*c as usize]).collect(),
            weight: b.corner.iter().map(|c| weight[*c as usize]).collect(),
            parts,
            joints,
        };
        match p.bust {
            Some(stand) => crate::bust::Bust::new(&whole, stand).figure(whole),
            None => whole,
        }
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// One matrix a joint, to move the corners with, for a turn a joint
    /// (from rest, in the parent's space, as Kata gives them) and a step of
    /// the hips. The twist of a hand is spread along the forearm.
    pub fn pose(&self, turn: impl Fn(&str) -> Quat, step: Vec3) -> Vec<Mat4> {
        let mut to: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for j in &self.joints {
            let q = match j.name.strip_prefix("elbow_twist") {
                Some(side) => Quat::IDENTITY.slerp(twist(turn(&format!("hand{side}")), Vec3::Y), 0.5),
                None => turn(&j.name),
            };
            let own = Mat4::from_rotation_translation(q, j.at);
            to.push(match j.parent {
                Some(p) => to[p] * own,
                None => Mat4::from_translation(step) * own,
            });
        }
        to.iter().zip(&self.joints).map(|(m, j)| *m * j.undo).collect()
    }

    /// The corners and their normals in a pose.
    pub fn posed(&self, m: &[Mat4]) -> (Vec<Vec3>, Vec<Vec3>) {
        let shoulders = self.shoulders(m);
        (0..self.at.len())
            .map(|i| {
                let k = (0..4).fold(Mat4::ZERO, |s, a| s + m[self.joint[i][a] as usize] * self.weight[i][a]);
                (
                    shoulders.settle(k.transform_point3(self.at[i]), &self.joint[i], &self.weight[i]),
                    k.transform_vector3(self.normal[i]).normalize_or(Vec3::Y),
                )
            })
            .unzip()
    }
}

/// The shoulders in a pose. The corners stand with half raised arms: when an
/// arm hangs, its thick upper end would stand out as a ball. Here it goes in,
/// as a real one does.
pub struct Shoulders {
    /// Place, the way down the arm, the way out, how much; for each side.
    sides: Vec<(Vec3, Vec3, Vec3, f32)>,
    /// How much of each joint takes part.
    takes: Vec<bool>,
    unit: f32,
}

impl Figure {
    pub fn shoulders(&self, m: &[Mat4]) -> Shoulders {
        let tall = self.joints.iter().map(|j| j.bound.y).fold(0.0, f32::max) / 0.90;
        let at = |n: &str| self.find(n).map(|j| m[j].transform_point3(self.joints[j].bound));
        let sides = ["_l", "_r"].iter().filter_map(|s| {
            let side = if *s == "_l" { -1.0 } else { 1.0 };
            let (from, to) = (at(&format!("arm{s}"))?, at(&format!("elbow{s}"))?);
            let chest = m[self.find("chest")?];
            let down = (to - from).normalize_or(Vec3::NEG_Y);
            let out = chest.transform_vector3(Vec3::Z * side);
            let up = chest.transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
            let k = ((-down.dot(up) - 0.72) / 0.24).clamp(0.0, 1.0);
            let out = (out - down * out.dot(down)).normalize_or_zero();
            Some((from, down, out, k * k * (3.0 - 2.0 * k)))
        });
        let takes = |n: &str| ["arm", "collar", "chest"].iter().any(|k| n.starts_with(k));
        Shoulders {
            sides: sides.collect(),
            takes: self.joints.iter().map(|j| takes(&j.name)).collect(),
            unit: tall / 1.75,
        }
    }
}

impl Shoulders {
    /// Where a place of the skin, or of cloth over it, goes.
    pub fn settle(&self, p: Vec3, joint: &[u8; 4], weight: &[f32; 4]) -> Vec3 {
        let share: f32 = (0..4)
            .filter(|i| self.takes.get(joint[*i] as usize) == Some(&true))
            .map(|i| weight[i])
            .sum();
        if share < 0.01 {
            return p;
        }
        let mut p = p;
        for (from, down, out, much) in &self.sides {
            let v = (p - *from) / self.unit;
            let (t, w) = (v.dot(*down), v.dot(*out));
            let along = (1.0 - ((t - 0.005) / 0.115).powi(2)).max(0.0);
            let side = (w / 0.060).clamp(0.0, 1.0);
            let k = along * along * side * side * (3.0 - 2.0 * side) * much * share;
            p -= *out * (0.022 * self.unit * k);
        }
        p
    }
}

/// Drops the jaw, with the chin, the lower teeth and the tongue.
fn open_mouth(b: &Base, at: &mut [Vec3], much: f32) {
    let Some(j) = b.joints.iter().position(|j| j.name == "jaw").filter(|_| much > 0.0) else {
        return;
    };
    let c = Base::middle(at, &b.joints[j].cube);
    let turn = Quat::from_rotation_z(-much * 0.42);
    for (i, p) in at.iter_mut().enumerate() {
        let k: f32 = (0..4).filter(|a| b.joint[i][*a] as usize == j).map(|a| b.weight[i][a]).sum();
        if k > 0.0 {
            *p = p.lerp(c + turn * (*p - c), k);
        }
    }
    // The tongue lies low, and the upper teeth show under the lip.
    for (name, by) in [("tongue", Vec3::new(-0.007, -0.009, 0.0)), ("teeth", Vec3::new(0.0, -0.004, 0.0))] {
        let part = b.parts.iter().filter(|p| p.name == name).flat_map(|p| p.levels[0].iter().flatten());
        let used: std::collections::BTreeSet<usize> = part.map(|i| b.corner[*i as usize] as usize).collect();
        for i in used {
            let k: f32 = (0..4).filter(|a| b.joint[i][*a] as usize == j).map(|a| b.weight[i][a]).sum();
            at[i] += by * much * if name == "teeth" { 1.0 - k } else { 1.0 };
        }
    }
}

/// Joints whose muscles show, and how much of it.
fn shows(joint: &str, female: f32) -> f32 {
    let name = joint.trim_end_matches("_l").trim_end_matches("_r");
    match name {
        "arm" | "arm_twist" | "elbow" | "elbow_twist" | "leg" | "knee" => 1.0,
        "collar" | "hips" | "spine" => 0.7,
        n if n.starts_with("chest") || n.starts_with("spine") => 0.8 - 0.4 * female,
        _ => 0.0,
    }
}

/// Brings out the muscles of strong people: the shape's own swells and
/// hollows, a few centimetres across, made deeper.
fn define(b: &Base, at: &mut [Vec3], p: &Person) {
    let much = (p.muscle - 0.5).max(0.0) * 4.5 * (1.0 - 0.35 * p.female) * (1.0 - 1.2 * (p.weight - 0.5).max(0.0));
    if much < 0.05 {
        return;
    }
    let shown: Vec<f32> = b.joints.iter().map(|j| shows(&j.name, p.female)).collect();
    let normal = normals(b, at);
    for part in b.parts.iter().filter(|p| p.name == "skin") {
        let mut next: Vec<Vec<u32>> = vec![Vec::new(); at.len()];
        for t in &part.levels[0] {
            let c = t.map(|p| b.corner[p as usize] as u32);
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                next[c[i] as usize].push(c[j]);
                next[c[j] as usize].push(c[i]);
            }
        }
        for n in &mut next {
            n.sort_unstable();
            n.dedup();
        }
        let used: Vec<usize> = (0..at.len()).filter(|i| !next[*i].is_empty()).collect();
        // The mean of what is around, again and again.
        let blur = |v: &mut Vec<Vec3>, times: usize| {
            for _ in 0..times {
                let old = v.clone();
                for &i in &used {
                    let sum: Vec3 = next[i].iter().map(|j| old[*j as usize]).sum();
                    v[i] = (old[i] + sum / next[i].len() as f32) * 0.5;
                }
            }
        };
        let mut soft = at.to_vec();
        blur(&mut soft, 14);
        let mut high = vec![Vec3::ZERO; at.len()];
        for &i in &used {
            high[i].x = (at[i] - soft[i]).dot(normal[i]);
        }
        // Not the finest bumps, nor the roundness of the limb itself.
        blur(&mut high, 1);
        let mut round = high.clone();
        blur(&mut round, 40);
        for &i in &used {
            let k: f32 = (0..4).map(|a| b.weight[i][a] * shown[b.joint[i][a] as usize]).sum();
            at[i] += normal[i] * ((high[i].x - round[i].x) * much * k).clamp(-0.005, 0.005);
        }
    }
}

/// The base corners a part uses.
fn used(b: &Base, part: &str) -> Vec<usize> {
    let mut on = vec![false; b.joint.len()];
    for t in b.parts.iter().filter(|p| p.name == part).flat_map(|p| &p.levels[0]) {
        t.iter().for_each(|i| on[b.corner[*i as usize] as usize] = true);
    }
    (0..on.len()).filter(|i| on[*i]).collect()
}

/// The shape clothes are cut from goes where the skin went (`from` to
/// `at`), and lies close over the shoulders: there it stands off the most,
/// and would puff up.
fn fit(b: &Base, from: &[Vec3], at: &mut [Vec3]) {
    // Which corner of the skin is under each corner of the tights, on
    // the plain body: the same for everybody, whoever is made first.
    static UNDER: std::sync::OnceLock<Vec<(usize, usize)>> = std::sync::OnceLock::new();
    let under = UNDER.get_or_init(|| {
        let skin = used(b, "skin");
        let near = |i: usize| {
            let far = |s: &usize| (b.corners[*s] - b.corners[i]).length_squared();
            skin.iter().copied().min_by(|p, q| far(p).total_cmp(&far(q)))
        };
        used(b, "tights").into_iter().filter_map(|i| Some((i, near(i)?))).collect()
    });
    let normal = normals(b, at);
    let joint = |n: &str| b.joints.iter().find(|j| j.name == n).map(|j| Base::middle(from, &j.cube));
    let (Some(l), Some(r)) = (joint("arm_l"), joint("arm_r")) else {
        return;
    };
    let tall = from.iter().map(|p| p.y).fold(0.0, f32::max);
    for (i, s) in under {
        let moved = at[*s] - from[*s];
        at[*i] += moved;
        let d = (at[*i] - l).length().min((at[*i] - r).length()) / tall;
        let k = ((0.115 - d) / 0.05).clamp(0.0, 1.0);
        let off = (at[*i] - at[*s]).dot(normal[*s]);
        at[*i] -= normal[*s] * ((off - 0.002).max(0.0) * k * k * (3.0 - 2.0 * k));
    }
}

/// Elbows and knees bend over the bone: on the outer side the skin goes
/// with one half of the limb or the other, not softly with both.
fn weights(b: &Base, at: &[Vec3]) -> Vec<[f32; 4]> {
    let mut out = b.weight.clone();
    let of = |n: &str| b.joints.iter().position(|j| j.name == n);
    for side in ["_l", "_r"] {
        for (bend, low, way) in [
            ("elbow", ["elbow", "elbow_twist"], Vec3::NEG_X),
            ("knee", ["knee", "knee"], Vec3::X),
        ] {
            let Some(j) = of(&format!("{bend}{side}")) else { continue };
            let c = Base::middle(at, &b.joints[j].cube);
            let low = low.map(|n| of(&format!("{n}{side}")).unwrap_or(j) as u8);
            for (i, w) in out.iter_mut().enumerate() {
                let v = at[i] - c;
                if v.length_squared() > 0.15 * 0.15 {
                    continue;
                }
                let is = b.joint[i].map(|j| low.contains(&j));
                let k: f32 = (0..4).filter(|a| is[*a]).map(|a| w[a]).sum();
                let outer = (v.normalize_or_zero().dot(way) * 1.6).clamp(0.0, 1.0);
                if outer <= 0.0 || k <= 0.001 || k >= 0.999 {
                    continue;
                }
                let t = ((k - 0.22) / 0.56).clamp(0.0, 1.0);
                let to = k + (t * t * (3.0 - 2.0 * t) - k) * outer * 0.8;
                for a in 0..4 {
                    w[a] *= if is[a] { to / k } else { (1.0 - to) / (1.0 - k) };
                }
            }
        }
    }
    out
}

/// Smooth over every part by itself, across the seams of its texture.
fn normals(b: &Base, at: &[Vec3]) -> Vec<Vec3> {
    let mut n = vec![Vec3::ZERO; at.len()];
    for p in b.parts.iter().filter(|p| !matches!(p.name.as_str(), "brows" | "bare")) {
        for t in &p.levels[0] {
            let c = t.map(|p| b.corner[p as usize] as usize);
            let [x, y, z] = c.map(|c| at[c]);
            // By the angle at each corner, so that how a square is cut does not show.
            let face = (y - x).cross(z - x).normalize_or_zero();
            for (k, (p, q, r)) in [(x, y, z), (y, z, x), (z, x, y)].into_iter().enumerate() {
                let (u, v) = ((q - p).normalize_or_zero(), (r - p).normalize_or_zero());
                n[c[k]] += face * u.dot(v).clamp(-1.0, 1.0).acos();
            }
        }
    }
    n.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect()
}

fn tangents(at: &[Vec3], normal: &[Vec3], uv: &[Vec2], parts: &[Part]) -> Vec<Vec4> {
    let mut u = vec![Vec3::ZERO; at.len()];
    let mut v = vec![Vec3::ZERO; at.len()];
    for t in parts.iter().filter(|p| p.name != "bare").flat_map(|p| &p.levels[0]) {
        let [a, b, c] = t.map(|i| i as usize);
        let (e, f) = (at[b] - at[a], at[c] - at[a]);
        let (g, h) = (uv[b] - uv[a], uv[c] - uv[a]);
        let k = g.perp_dot(h);
        if k.abs() < 1e-14 {
            continue;
        }
        let s = k.signum();
        for i in [a, b, c] {
            u[i] += (e * h.y - f * g.y) * s;
            v[i] += (f * g.x - e * h.x) * s;
        }
    }
    (0..at.len())
        .map(|i| {
            let n = normal[i];
            let t = (u[i] - n * n.dot(u[i])).normalize_or(n.any_orthonormal_vector());
            t.extend(if n.cross(t).dot(v[i]) < 0.0 { -1.0 } else { 1.0 })
        })
        .collect()
}

/// The joints, set to hang and stand straight.
/// Raises the heels off the floor: each foot turns on its ball, the toes
/// stay flat, and all above the ankles is lifted.
fn on_heels(b: &Base, at: &mut [Vec3], high: f32) {
    let joint = |n: &str| {
        b.joints
            .iter()
            .find(|j| j.name == n)
            .map_or(Vec3::ZERO, |j| Base::middle(at, &j.cube))
    };
    let (ankle, ball) = (joint("foot_r"), joint("toe_r"));
    let soft = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        v * v * (3.0 - 2.0 * v)
    };
    let back = b.parts[0].levels[0].iter().flatten().map(|i| at[b.corner[*i as usize] as usize]);
    let back = back.filter(|c| c.y < 0.03).map(|c| c.x).fold(f32::MAX, f32::min);
    let mid = Vec2::new(ball.x, 0.012);
    let whole = (high / (mid.x - back - 0.02).max(0.05)).clamp(0.0, 0.85).asin();
    let turned = |p: Vec3, by: f32| {
        let v = Vec2::from_angle(-by).rotate(Vec2::new(p.x, p.y) - mid) + mid;
        Vec3::new(v.x, v.y, p.z)
    };
    let up = turned(ankle, whole) - ankle;
    for c in at.iter_mut() {
        let foot = turned(*c, whole * soft((ball.x + 0.022 - c.x) / 0.044));
        let leg = soft((c.y - ankle.y + 0.02) / 0.055);
        // The body stays over the place where it was.
        *c = foot.lerp(*c + up, leg) - Vec3::X * up.x;
    }
}

fn joints(b: &Base, at: &[Vec3]) -> Vec<Joint> {
    let p: Vec<Vec3> = b.joints.iter().map(|j| Base::middle(at, &j.cube)).collect();
    let find = |n: &str| b.joints.iter().position(|j| j.name == n).expect("the base has this joint");
    let mut turn = vec![Quat::IDENTITY; p.len()];
    let down = Vec3::NEG_Y;
    // How wide the hips and thighs are where the hands hang.
    let low = p[find("hips")].y;
    let wide = b.parts[0].levels[1]
        .iter()
        .flatten()
        .map(|i| at[b.corner[*i as usize] as usize])
        .filter(|c| (c.y - low).abs() < 0.12 * p[find("head")].y && c.z.abs() < 0.16 * p[find("head")].y)
        .fold(0.0, |w: f32, c| w.max(c.z.abs()));
    for (s, side) in [("_l", -1.0), ("_r", 1.0)] {
        let j = |n: &str| find(&format!("{n}{s}"));
        let (arm, elbow, hand) = (p[j("arm")], p[j("elbow")], p[j("hand")]);
        // An elbow folds forward: the two bones and their hinge tell how an arm is turned.
        let hinge = (elbow - arm).cross(hand - elbow);
        // Arms hang free of the hips.
        let long = (elbow - arm).length() + (hand - elbow).length();
        let out = ((wide + 0.022 * p[find("head")].y - arm.z.abs()) / long).clamp(0.0, 0.2);
        let hang = Vec3::new(0.0, -1.0, out * side);
        // The shoulder sinks a little with the arm.
        turn[j("collar")] = Quat::from_rotation_x(0.11 * side);
        let upper = between(elbow - arm, hinge, hang, Vec3::Z);
        let lower = between(hand - elbow, hinge, hang, Vec3::Z);
        // The palm faces the thigh, the first finger is in front.
        let row = p[j("index")] - p[j("little")];
        let palm = between((p[j("middle")] + p[j("ring")]) * 0.5 - hand, row, down, Vec3::X);
        turn[j("arm")] = upper;
        turn[j("arm_twist")] = upper;
        turn[j("elbow")] = lower;
        turn[j("elbow_twist")] = Quat::IDENTITY.slerp(twist(palm * lower.inverse(), Vec3::Y), 0.5) * lower;
        for (i, k) in b.joints.iter().enumerate() {
            let mut up = Some(i);
            while let Some(u) = up {
                if u == j("hand") && k.name.ends_with(s) {
                    turn[i] = palm;
                }
                up = b.joints[u].parent;
            }
        }
        let (leg, knee, foot) = (p[j("leg")], p[j("knee")], p[j("foot")]);
        turn[j("leg")] = between(knee - leg, Vec3::Z, down, Vec3::Z);
        turn[j("knee")] = between(foot - knee, Vec3::Z, down, Vec3::Z);
        let way = p[j("toe")] - foot;
        turn[j("foot")] = Quat::from_rotation_y(way.z.atan2(way.x));
        turn[j("toe")] = turn[j("foot")];
    }
    let mut rest: Vec<Vec3> = Vec::with_capacity(p.len());
    for (i, j) in b.joints.iter().enumerate() {
        rest.push(match j.parent {
            Some(u) => rest[u] + turn[u] * (p[i] - p[u]),
            None => p[i],
        });
    }
    // Straight legs are a little longer: stand on the floor again.
    let (l, r) = (find("foot_l"), find("foot_r"));
    let up = ((p[l].y + p[r].y) - (rest[l].y + rest[r].y)) * 0.5;
    b.joints
        .iter()
        .enumerate()
        .map(|(i, j)| Joint {
            name: j.name.clone(),
            parent: j.parent,
            at: j.parent.map_or(p[i] + Vec3::Y * up, |u| rest[i] - rest[u]),
            undo: Mat4::from_quat(turn[i]) * Mat4::from_translation(-p[i]),
            bound: p[i],
            end: (!j.end.is_empty()).then(|| Base::middle(at, &j.end)),
        })
        .collect()
}
