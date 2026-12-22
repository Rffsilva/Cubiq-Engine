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
        let corners: Vec<Vec3> = raw.iter().map(|c| Vec3::new(c.z, c.y - floor, -c.x) * 1e-4).collect();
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
        Figure {
            at,
            normal,
            tangent,
            uv,
            joint: b.corner.iter().map(|c| b.joint[*c as usize]).collect(),
            weight: b.corner.iter().map(|c| b.weight[*c as usize]).collect(),
            parts,
            joints,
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
        (0..self.at.len())
            .map(|i| {
                let k = (0..4).fold(Mat4::ZERO, |s, a| s + m[self.joint[i][a] as usize] * self.weight[i][a]);
                (
                    k.transform_point3(self.at[i]),
                    k.transform_vector3(self.normal[i]).normalize_or(Vec3::Y),
                )
            })
            .unzip()
    }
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
