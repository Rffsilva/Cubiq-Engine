//! How a person stands and what the hands reach for: `pose relaxed`,
//! `reach`, `aim` and `grab` become turns of the joints. A joint that has a
//! `pose` line of its own keeps to that line.

use glam::{Affine3A, Mat3A, Quat, Vec3, Vec3A};
use voxel_human::hand::along;

use crate::lang::turn;
use crate::model::{Item, Model, Op};

/// The words, what they are and whether they have a side.
pub const WORDS: [(&str, &str); 12] = [
    ("relaxed", "weight on one leg"),
    ("walk", "in the middle of a step"),
    ("ready", "ready to fight"),
    ("lunge", "a long step, low"),
    ("heroic", "legs wide, chest out, arms off the body"),
    ("strike", "a long step, one hand raised to hit"),
    ("crouch", "low, on bent knees"),
    ("kneel", "down on one knee"),
    ("cheer", "both arms up"),
    ("folded", "arms folded"),
    ("on_hip", "a hand on the hip"),
    ("ride", "astride a horse, the reins in both hands"),
];

pub fn words() -> String {
    WORDS.map(|w| w.0).join(" ")
}

#[derive(Clone, Debug, Default)]
pub struct Said {
    /// Word, side (0 left, 1 right) and line.
    pub words: Vec<(String, Option<usize>, usize)>,
    pub reach: Vec<Reach>,
}

/// One hand that goes somewhere.
#[derive(Clone, Debug)]
pub struct Reach {
    pub hand: usize,
    pub to: To,
    /// Where the elbow points, when the text says so.
    pub elbow: Option<Vec3>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub enum To {
    /// The palm at a place, the thumb's side (where a held blade points) in
    /// a direction.
    At { at: Vec3, up: Vec3 },
    /// What it holds points at a place, with its top or its front; the palm
    /// where the text says or as it suits the thing.
    Aim { at: Vec3, front: Option<bool>, from: Option<Vec3> },
    /// Round a part, at a place in the part's own space.
    Grab { part: usize, at: Vec3, down: bool },
}

struct Bones<'a> {
    m: &'a mut Model,
    /// Joints with a `pose` line.
    own: Vec<usize>,
}

impl Bones<'_> {
    fn part(&self, name: &str) -> Option<usize> {
        let b = self.m.body.as_ref()?;
        b.figure.find(name).and_then(|j| b.part[j])
    }

    /// Where every part stands as posed so far.
    fn frames(&self) -> Vec<Affine3A> {
        let m = &self.m;
        let mut out: Vec<Affine3A> = Vec::with_capacity(m.parts.len());
        for (i, p) in m.parts.iter().enumerate() {
            let mut f = match p.parent {
                Some(u) => out[u] * m.parts[u].frame.inverse() * p.frame,
                None => p.frame,
            };
            for (_, t) in m.poses.iter().filter(|q| q.0 == i) {
                f *= *t;
            }
            out.push(f);
        }
        out
    }

    /// From the parent as it stands now to this part before its own turn.
    fn base(&self, i: usize, frames: &[Affine3A]) -> Affine3A {
        let p = &self.m.parts[i];
        match p.parent {
            Some(u) => frames[u] * self.m.parts[u].frame.inverse() * p.frame,
            None => p.frame,
        }
    }

    fn put(&mut self, i: usize, t: Affine3A) {
        self.m.poses.retain(|p| p.0 != i);
        self.m.poses.push((i, t));
    }

    /// Turns a joint as Kata counts, unless the text has a line for it.
    fn turn(&mut self, name: &str, v: Vec3) {
        if let Some(i) = self.part(name).filter(|i| !self.own.contains(i)) {
            self.put(i, Affine3A::from_quat(turn(v)));
        }
    }

    /// Bends an arm or a leg so that its end comes to a place. `folds`: 1
    /// an elbow, -1 a knee. How far it falls short, metres.
    fn limb(&mut self, [upper, lower, end]: [usize; 3], to: Vec3, hint: Vec3, folds: f32) -> f32 {
        let frames = self.frames();
        let base = self.base(upper, &frames);
        let rest = |a: usize, b: usize| {
            let p = &self.m.parts;
            Vec3::from((p[a].frame.inverse() * p[b].frame).translation)
        };
        let (a, b) = (rest(upper, lower), rest(lower, end));
        let own = base.inverse();
        let t = own.transform_point3(to);
        let hint = own.transform_vector3(hint);
        let far = |w: f32| (a + Quat::from_rotation_z(w * folds) * b).length();
        let (mut lo, mut hi) = (0.06f32, 2.6f32);
        let short = (t.length() - far(lo)).max(0.0);
        for _ in 0..30 {
            let mid = (lo + hi) * 0.5;
            if far(mid) > t.length() { lo = mid } else { hi = mid }
        }
        let bend = Quat::from_rotation_z(lo * folds);
        let v = a + bend * b;
        let frame = |x: Vec3, y: Vec3| {
            let x = x.normalize_or(Vec3::NEG_Y);
            let z = x.cross(y).normalize_or(x.any_orthonormal_vector());
            glam::Mat3::from_cols(x, z.cross(x), z)
        };
        // The side the elbow stands out to.
        let q = Quat::from_mat3(&(frame(t, hint) * frame(v, a).transpose())).normalize();
        self.put(upper, Affine3A::from_quat(q));
        self.put(lower, Affine3A::from_quat(bend));
        short
    }

    fn arm(&self, hand: usize) -> Option<[usize; 3]> {
        let s = ["_l", "_r"][hand];
        Some([
            self.part(&format!("arm{s}"))?,
            self.part(&format!("elbow{s}"))?,
            self.part(&format!("hand{s}"))?,
        ])
    }

    /// The hand to a place and a way: `way` says where the axes of its frame
    /// go: the thumb's side, away from the fingers, the back of the hand (a
    /// left hand's frame is a mirrored one). How hard that is for the wrist,
    /// and how far it falls short.
    fn hand(&mut self, hand: usize, palm: Vec3, way: Mat3A, inside: Vec3, elbow: Option<Vec3>) -> (f32, f32) {
        let Some(all) = self.arm(hand) else { return (0.0, 0.0) };
        let side = [-1.0, 1.0][hand];
        let wrist = palm - Vec3::from(way * Vec3A::from(inside));
        let hint = elbow.unwrap_or(Vec3::new(-0.45, -1.0, 0.55 * side));
        let short = self.limb(all, wrist, hint, 1.0);
        let turned = |b: &Self| {
            let f = b.frames();
            let own = b.base(all[2], &f).matrix3.inverse() * way;
            Quat::from_mat3a(&own).normalize()
        };
        // The forearm takes a part of the wrist's twist.
        let twist = voxel_human::figure::twist(turned(self), Vec3::Y);
        let part = Quat::IDENTITY.slerp(if twist.w < 0.0 { -twist } else { twist }, 0.6);
        if let Some((_, t)) = self.m.poses.iter_mut().find(|p| p.0 == all[1]) {
            *t *= Affine3A::from_quat(part);
        }
        let q = turned(self);
        self.put(all[2], Affine3A::from_quat(q));
        let rest = voxel_human::figure::twist(q, Vec3::Y);
        let swing = (q * rest.inverse()).angle_between(Quat::IDENTITY);
        (
            swing * swing * 2.0 + rest.angle_between(Quat::IDENTITY).powi(2) + short * 200.0,
            short,
        )
    }

    /// Closes a hand on an axis through a place, turned as is easiest.
    fn close(&mut self, hand: usize, at: Vec3, axis: Vec3, thick: f32, elbow: Option<Vec3>) -> f32 {
        let Some(b) = &self.m.body else { return 0.0 };
        let inside = b.figure.palm("hand_r", thick).unwrap_or(Vec3::ZERO);
        let (up, edge) = along();
        // The hand's own axes seen from the axis it closes on.
        let own = glam::Mat3::from_cols(edge, up, edge.cross(up)).transpose();
        let axis = axis.normalize_or(Vec3::Y);
        let side = [-1.0, 1.0][hand];
        let x = axis.any_orthonormal_vector();
        let way = |a: f32| {
            let e = Quat::from_axis_angle(axis, a) * x;
            Mat3A::from(glam::Mat3::from_cols(e, axis, e.cross(axis) * side) * own)
        };
        let kept = self.m.poses.clone();
        let mut best = (f32::MAX, 0.0);
        for k in 0..36 {
            let a = k as f32 * 10f32.to_radians();
            let (cost, _) = self.hand(hand, at, way(a), inside, elbow);
            let cost = cost + self.through(hand);
            if cost < best.0 {
                best = (cost, a);
            }
            self.m.poses.clone_from(&kept);
        }
        self.hand(hand, at, way(best.1), inside, elbow).1
    }

    /// How far elbow and forearm go into the chest.
    fn through(&self, hand: usize) -> f32 {
        let (Some(all), Some(chest)) = (self.arm(hand), self.part("chest")) else {
            return 0.0;
        };
        let f = self.frames();
        let (e, w) = (f[all[1]].translation, f[all[2]].translation);
        let c = f[chest].inverse();
        (0..=4)
            .map(|i| {
                let p = c.transform_point3a(e.lerp(w, i as f32 / 4.0));
                let d = Vec3::new(p.x / 0.17, 0.0, p.z / 0.20).length();
                if p.y > -0.35 && p.y < 0.25 {
                    (1.0 - d).max(0.0) * 12.0
                } else {
                    0.0
                }
            })
            .sum()
    }
}

/// Where a foot goes, from under its hip: forward, out, up at the heel
/// (degrees), and turned out.
struct Foot {
    front: f32,
    out: f32,
    heel: f32,
    turn: f32,
}

fn foot(front: f32, out: f32, heel: f32, turn: f32) -> Foot {
    Foot { front, out, heel, turn }
}

/// How the feet stand, how low the hips are, and the turns of the trunk.
struct Stance {
    /// Left, right, in legs' lengths.
    feet: [Foot; 2],
    /// Hips over the feet: forward, down, right.
    hips: Vec3,
    trunk: [(&'static str, Vec3); 5],
}

fn stance(b: &mut Bones, s: Stance) {
    let part = |b: &Bones, n: &str| b.part(n);
    let (Some(hips), Some(fl), Some(fr)) = (part(b, "hips"), part(b, "foot_l"), part(b, "foot_r")) else {
        return;
    };
    let rest: Vec<Vec3> = [fl, fr].iter().map(|i| b.m.parts[*i].joint()).collect();
    for (n, v) in s.trunk {
        b.turn(n, v);
    }
    let legs: Vec<Option<[usize; 3]>> = ["_l", "_r"]
        .iter()
        .map(|s| {
            Some([
                part(b, &format!("leg{s}"))?,
                part(b, &format!("knee{s}"))?,
                part(b, &format!("foot{s}"))?,
            ])
        })
        .collect();
    let (Some(l), Some(r)) = (legs[0], legs[1]) else { return };
    // A leg with a line of its own is left alone, and so are the hips then.
    if [l, r].iter().flatten().chain([&hips]).any(|i| b.own.contains(i)) {
        return;
    }
    let long = b.m.parts[l[0]].joint().distance(b.m.parts[l[2]].joint());
    let spin = match b.m.poses.iter().find(|p| p.0 == hips) {
        Some((_, t)) => t.matrix3,
        None => Mat3A::IDENTITY,
    };
    let to: Vec<Vec3> = (0..2)
        .map(|k| {
            let f = &s.feet[k];
            let side = [-1.0, 1.0][k];
            // On its toes a foot's ankle is higher and further forward.
            let a = f.heel.to_radians();
            let toe = 0.15 * long / 0.8;
            rest[k] + Vec3::new(f.front * long + toe * (1.0 - a.cos()), toe * a.sin().max(0.0), f.out * long * side)
        })
        .collect();
    // As high as both legs reach.
    let mut down = 0.0f32;
    for (k, leg) in [l, r].iter().enumerate() {
        let hip = Vec3::from(
            b.m.parts[hips].frame.transform_point3a(
                spin * (b.m.parts[hips]
                    .frame
                    .inverse()
                    .transform_point3a(b.m.parts[leg[0]].frame.translation)),
            ),
        );
        let hip = hip + Vec3::new(s.hips.x, 0.0, s.hips.z) * long;
        let flat = Vec3::new(to[k].x - hip.x, 0.0, to[k].z - hip.z).length();
        let most = ((long * 0.9985).powi(2) - flat * flat).max(0.0).sqrt() + to[k].y;
        down = down.max(hip.y - most);
    }
    let shift = Vec3::new(s.hips.x * long, -(down.max(0.0) + s.hips.y * long), s.hips.z * long);
    b.put(hips, Affine3A::from_translation(shift) * Affine3A::from_mat3(spin.into()));
    for (k, leg) in [l, r].into_iter().enumerate() {
        let f = &s.feet[k];
        let side = [-1.0, 1.0][k];
        let way = Quat::from_rotation_y(-(f.turn * side).to_radians());
        b.limb(leg, to[k], way * Vec3::X, -1.0);
        // The sole flat on the floor, or up on the toes.
        let want = Mat3A::from_quat(way * Quat::from_rotation_z(-f.heel.to_radians())) * b.m.parts[leg[2]].frame.matrix3;
        let frames = b.frames();
        let own = b.base(leg[2], &frames).matrix3.inverse() * want;
        b.put(leg[2], Affine3A::from_quat(Quat::from_mat3a(&own).normalize()));
        if f.heel > 5.0 {
            b.turn(["toe_l", "toe_r"][k], Vec3::new(-f.heel, 0.0, 0.0));
        }
    }
}

/// The furthest place of the trunk forward (or to the right) at a height.
fn surface(m: &Model, y: f32, z: f32, front: bool) -> f32 {
    let Some(b) = &m.body else { return 0.0 };
    let f = &b.figure;
    let at = f.posed(&f.pose(|_| Quat::IDENTITY, Vec3::ZERO)).0;
    let trunk = |i: usize| {
        let n = f.joints[crate::body::main_joint(f, i)].name.as_str();
        ["hips", "spine", "chest", "neck", "collar", "leg"].iter().any(|k| n.starts_with(k))
    };
    (0..at.len())
        .filter(|i| (at[*i].y - y).abs() < 0.03 && (!front || (at[*i].z - z).abs() < 0.04) && trunk(*i))
        .fold(0.0, |a, i| a.max(if front { at[i].x } else { at[i].z }))
}

/// Works out all of it. `thick`: how thick a part is where a hand closes.
pub fn finish(
    m: &mut Model,
    said: &Said,
    own: Vec<usize>,
    sits: bool,
    thick: impl Fn(&Model, usize, Vec3) -> Option<f32>,
) -> Result<[Option<f32>; 2], (usize, String, String)> {
    let mut grips = [None; 2];
    if m.body.is_none() || said.words.is_empty() && said.reach.is_empty() {
        return Ok(grips);
    }
    let mut b = Bones { m, own };
    for (word, side, _) in &said.words {
        if let Some(s) = stands(word, side.unwrap_or(1)).filter(|_| !sits) {
            stance(&mut b, s);
        }
    }
    for (word, side, _) in &said.words {
        arms(&mut b, word, *side);
    }
    let mut order: Vec<&Reach> = said.reach.iter().collect();
    // What is grabbed must stand where it goes first.
    order.sort_by_key(|r| matches!(r.to, To::Grab { .. }));
    for r in order {
        let handle =
            b.m.body
                .as_ref()
                .and_then(|x| x.hands[r.hand].as_ref())
                .and_then(|t| voxel_human::hand::Hand::parse(t).ok().and_then(|h| h.thick));
        let short = match &r.to {
            To::At { at, up } => b.close(r.hand, *at, *up, handle.unwrap_or(0.03), r.elbow),
            To::Aim { at, front, from } => aim(&mut b, r, *at, *front, *from, handle.unwrap_or(0.03)),
            To::Grab { part, at, down } => {
                let name = b.m.parts[*part].name.clone();
                let Some(t) = thick(b.m, *part, *at) else {
                    return Err((
                        r.line,
                        format!("'{name}' has no shape at that place, so the hand would close on nothing"),
                        "say where along it the hand goes: grab NAME with hand_l at=0,-0.2,0".into(),
                    ));
                };
                let t = t.min(0.12);
                grips[r.hand] = Some(t);
                let f = b.frames()[*part];
                let up = f.transform_vector3(if *down { Vec3::NEG_Y } else { Vec3::Y });
                b.close(r.hand, f.transform_point3(*at), up, t, r.elbow)
            }
        };
        if short > 0.012 {
            b.m.notes.push(format!(
                "line {}: hand_{} does not get there, it is {:.0} cm short; bring the place nearer",
                r.line,
                ["l", "r"][r.hand],
                short * 100.0
            ));
        }
    }
    Ok(grips)
}

/// The legs and the trunk of a word. `side`: the leg that carries, or that
/// is behind.
fn stands(word: &str, side: usize) -> Option<Stance> {
    let k = [-1.0, 1.0][side];
    let two = |carries: Foot, free: Foot| if side == 1 { [free, carries] } else { [carries, free] };
    Some(match word {
        "relaxed" => Stance {
            feet: two(foot(-0.02, -0.03, 0.0, 9.0), foot(0.13, 0.07, 0.0, 24.0)),
            hips: Vec3::new(0.0, 0.0, 0.055 * k),
            trunk: [
                ("hips", Vec3::new(-2.0, -5.5 * k, -6.0 * k)),
                ("spine", Vec3::new(3.0, 5.0 * k, 3.0 * k)),
                ("chest", Vec3::new(-2.0, 4.0 * k, 5.0 * k)),
                ("neck", Vec3::new(2.0, -2.0 * k, 0.0)),
                ("head", Vec3::new(0.0, -2.5 * k, -5.0 * k)),
            ],
        },
        "walk" => Stance {
            feet: two(foot(-0.34, -0.05, 32.0, 4.0), foot(0.30, -0.05, -14.0, 4.0)),
            hips: Vec3::new(0.02, 0.0, 0.0),
            trunk: [
                ("hips", Vec3::new(2.0, 0.0, 6.0 * k)),
                ("spine", Vec3::new(2.0, 0.0, -5.0 * k)),
                ("chest", Vec3::new(0.0, 0.0, -7.0 * k)),
                ("neck", Vec3::ZERO),
                ("head", Vec3::new(-2.0, 0.0, 5.0 * k)),
            ],
        },
        "ready" => Stance {
            feet: two(foot(-0.24, 0.10, 8.0, 48.0), foot(0.22, 0.04, 0.0, 6.0)),
            hips: Vec3::new(0.0, 0.055, 0.0),
            trunk: [
                ("hips", Vec3::new(6.0, 0.0, 26.0 * k)),
                ("spine", Vec3::new(6.0, 0.0, -2.0 * k)),
                ("chest", Vec3::new(4.0, 0.0, -2.0 * k)),
                ("neck", Vec3::new(-6.0, 0.0, -8.0 * k)),
                ("head", Vec3::new(-6.0, 0.0, -14.0 * k)),
            ],
        },
        "lunge" => Stance {
            feet: two(foot(-0.52, 0.06, 30.0, 25.0), foot(0.42, 0.02, 0.0, 4.0)),
            hips: Vec3::new(0.06, 0.06, 0.0),
            trunk: [
                ("hips", Vec3::new(6.0, 0.0, 12.0 * k)),
                ("spine", Vec3::new(6.0, 0.0, -2.0 * k)),
                ("chest", Vec3::new(4.0, 0.0, -4.0 * k)),
                ("neck", Vec3::new(-6.0, 0.0, -2.0 * k)),
                ("head", Vec3::new(-6.0, 0.0, -4.0 * k)),
            ],
        },
        "heroic" => Stance {
            feet: two(foot(-0.14, 0.20, 0.0, 30.0), foot(0.16, 0.19, 0.0, 22.0)),
            hips: Vec3::new(0.0, 0.012, 0.035 * k),
            trunk: [
                ("hips", Vec3::new(-3.0, -3.0 * k, 14.0 * k)),
                ("spine", Vec3::new(-2.0, 3.0 * k, -5.0 * k)),
                ("chest", Vec3::new(-6.0, 3.0 * k, -12.0 * k)),
                ("neck", Vec3::new(4.0, 0.0, -4.0 * k)),
                ("head", Vec3::new(2.0, -2.0 * k, -16.0 * k)),
            ],
        },
        "strike" => Stance {
            feet: two(foot(-0.50, 0.08, 34.0, 30.0), foot(0.40, 0.05, 0.0, 6.0)),
            hips: Vec3::new(0.05, 0.05, 0.0),
            trunk: [
                ("hips", Vec3::new(4.0, 0.0, 22.0 * k)),
                ("spine", Vec3::new(0.0, 5.0 * k, 8.0 * k)),
                ("chest", Vec3::new(-6.0, 6.0 * k, 12.0 * k)),
                ("neck", Vec3::new(2.0, -4.0 * k, -16.0 * k)),
                ("head", Vec3::new(0.0, -5.0 * k, -22.0 * k)),
            ],
        },
        "crouch" => Stance {
            feet: two(foot(-0.20, 0.14, 24.0, 30.0), foot(0.22, 0.14, 0.0, 18.0)),
            hips: Vec3::new(-0.05, 0.22, 0.0),
            trunk: [
                ("hips", Vec3::new(22.0, 0.0, 10.0 * k)),
                ("spine", Vec3::new(12.0, 0.0, -3.0 * k)),
                ("chest", Vec3::new(8.0, 0.0, -4.0 * k)),
                ("neck", Vec3::new(-14.0, 0.0, -2.0 * k)),
                ("head", Vec3::new(-18.0, 0.0, -6.0 * k)),
            ],
        },
        "kneel" => Stance {
            feet: two(foot(-0.46, 0.0, 62.0, 4.0), foot(0.46, 0.05, 0.0, 6.0)),
            hips: Vec3::new(0.0, 0.40, 0.0),
            trunk: [
                ("hips", Vec3::new(4.0, 0.0, 4.0 * k)),
                ("spine", Vec3::new(4.0, 0.0, -2.0 * k)),
                ("chest", Vec3::new(2.0, 0.0, -3.0 * k)),
                ("neck", Vec3::new(0.0, 0.0, 0.0)),
                ("head", Vec3::new(4.0, 0.0, -2.0 * k)),
            ],
        },
        "cheer" => Stance {
            feet: two(foot(-0.06, 0.10, 0.0, 20.0), foot(0.10, 0.10, 0.0, 18.0)),
            hips: Vec3::new(0.02, 0.0, 0.03 * k),
            trunk: [
                ("hips", Vec3::new(-4.0, -3.0 * k, 4.0 * k)),
                ("spine", Vec3::new(-6.0, 2.0 * k, 0.0)),
                ("chest", Vec3::new(-8.0, 3.0 * k, 0.0)),
                ("neck", Vec3::new(-4.0, 0.0, 0.0)),
                ("head", Vec3::new(-10.0, 0.0, -6.0 * k)),
            ],
        },
        _ => return None,
    })
}

fn arms(b: &mut Bones, word: &str, side: Option<usize>) {
    let k = side.unwrap_or(1);
    let hang = |b: &mut Bones, hand: usize, arm: Vec3, elbow: f32| {
        let s = ["_l", "_r"][hand];
        b.turn(&format!("arm{s}"), Vec3::new(-arm.x, -arm.y, -arm.z));
        b.turn(&format!("elbow{s}"), Vec3::new(-elbow, 0.0, 0.0));
    };
    let free = |b: &Bones, hand: usize| b.arm(hand).is_some_and(|a| a.iter().all(|i| !b.own.contains(i)));
    let frames = b.frames();
    let place = |b: &Bones, joint: &str, p: Vec3| {
        // A place on the body at rest, moved as the joint moved.
        b.part(joint)
            .map_or(p, |i| (frames[i] * b.m.parts[i].frame.inverse()).transform_point3(p))
    };
    let way = |b: &Bones, joint: &str, v: Vec3| {
        b.part(joint)
            .map_or(v, |i| (frames[i] * b.m.parts[i].frame.inverse()).transform_vector3(v))
    };
    let at = |b: &Bones, n: &str| b.part(n).map_or(Vec3::ZERO, |i| b.m.parts[i].joint());
    match word {
        "relaxed" => {
            hang(b, k, Vec3::new(-4.0, 5.0, 0.0), 12.0);
            hang(b, 1 - k, Vec3::new(6.0, 7.0, 0.0), 20.0);
        }
        "walk" => {
            hang(b, k, Vec3::new(26.0, 5.0, 0.0), 26.0);
            hang(b, 1 - k, Vec3::new(-24.0, 6.0, 0.0), 12.0);
        }
        "heroic" => {
            hang(b, k, Vec3::new(-10.0, 24.0, 0.0), 26.0);
            hang(b, 1 - k, Vec3::new(8.0, 26.0, 0.0), 34.0);
            b.fingers(0, "fist");
            b.fingers(1, "fist");
        }
        "strike" => {
            hang(b, k, Vec3::new(130.0, 40.0, 0.0), 90.0);
            hang(b, 1 - k, Vec3::new(52.0, 30.0, 0.0), 40.0);
            b.fingers(k, "fist");
        }
        "crouch" => {
            hang(b, k, Vec3::new(20.0, 26.0, 0.0), 60.0);
            hang(b, 1 - k, Vec3::new(44.0, 24.0, 0.0), 40.0);
        }
        "kneel" => {
            // One forearm on the thigh in front.
            hang(b, 1 - k, Vec3::new(38.0, 12.0, 0.0), 52.0);
            hang(b, k, Vec3::new(4.0, 12.0, 0.0), 18.0);
        }
        "cheer" => {
            hang(b, k, Vec3::new(10.0, 152.0, 0.0), 14.0);
            hang(b, 1 - k, Vec3::new(18.0, 140.0, 0.0), 34.0);
            b.fingers(0, "fist");
            b.fingers(1, "fist");
        }
        "ready" | "lunge" => {
            hang(b, k, Vec3::new(14.0, 24.0, 0.0), 92.0);
            hang(b, 1 - k, Vec3::new(48.0, 18.0, 0.0), 72.0);
            b.fingers(0, "fist");
            b.fingers(1, "fist");
        }
        "ride" => {
            b.turn("spine", Vec3::new(3.0, 0.0, 0.0));
            for hand in [0, 1] {
                let s = ["_l", "_r"][hand];
                // Thighs round the horse, shins down, heels low.
                b.turn(&format!("leg{s}"), Vec3::new(-54.0, -33.0, 0.0));
                b.turn(&format!("knee{s}"), Vec3::new(68.0, 0.0, 0.0));
                b.turn(&format!("foot{s}"), Vec3::new(-14.0, 0.0, 0.0));
                hang(b, hand, Vec3::new(14.0, 8.0, 14.0), 62.0);
                b.fingers(hand, "fist");
            }
        }
        "on_hip" => {
            let waist = at(b, "hips").lerp(at(b, "spine"), 0.55);
            for hand in side.map_or(vec![0, 1], |s| vec![s]) {
                if !free(b, hand) {
                    continue;
                }
                let s = [-1.0, 1.0][hand];
                let wide = surface(b.m, waist.y, 0.0, false);
                let p = place(b, "hips", Vec3::new(waist.x + 0.035, waist.y, (wide + 0.030) * s));
                // Fingers forward and down, the palm on the hip.
                let (y, z) = (Vec3::new(-0.80, 0.55, 0.25 * s), Vec3::new(0.25, 0.0, s));
                let (y, z) = (way(b, "hips", y).normalize(), way(b, "hips", z));
                let z = (z - y * y.dot(z)).normalize();
                let inside = Vec3::new(0.0, -0.085, 0.0);
                let m = Mat3A::from_cols((y.cross(z) * s).into(), y.into(), z.into());
                b.hand(hand, p, m, inside, Some(Vec3::new(-0.55, 0.1, 1.0 * s)));
                b.fingers(hand, "flat");
            }
        }
        "folded" => {
            let (chest, spine) = (at(b, "chest"), at(b, "spine"));
            let y = spine.y + (chest.y - spine.y) * 0.95;
            let deep = surface(b.m, y, 0.06, true).max(surface(b.m, y + 0.03, 0.0, true));
            // The one below reaches out under the other's elbow.
            for (hand, out, up) in [(1 - k, 0.040, -0.012), (k, 0.074, 0.020)] {
                if !free(b, hand) {
                    continue;
                }
                let s = [-1.0, 1.0][hand];
                let p = place(b, "chest", Vec3::new(deep + out - 0.035, y + up, -0.135 * s));
                let (y, z) = (Vec3::new(0.30, -0.18, s), Vec3::new(1.0, 0.0, -0.30 * s));
                let (y, z) = (way(b, "chest", y).normalize(), way(b, "chest", z));
                let z = (z - y * y.dot(z)).normalize();
                let m = Mat3A::from_cols((y.cross(z) * s).into(), y.into(), z.into());
                b.hand(hand, p, m, Vec3::new(0.0, -0.08, 0.0), Some(Vec3::new(0.1, -1.0, 0.8 * s)));
                b.fingers(hand, "flat");
            }
        }
        _ => {}
    }
}

impl Bones<'_> {
    /// What the fingers do, unless the text has said it.
    fn fingers(&mut self, hand: usize, shape: &str) {
        if let Some(b) = &mut self.m.body
            && b.hands[hand].is_none()
        {
            b.hands[hand] = Some(shape.into());
        }
    }
}

/// Points what a hand holds at a place.
fn aim(b: &mut Bones, r: &Reach, at: Vec3, front: Option<bool>, from: Option<Vec3>, thick: f32) -> f32 {
    let Some([arm, _, hand]) = b.arm(r.hand) else { return 0.0 };
    // Its longest reach: a blade goes up from the grip, a barrel forward.
    let front = front.unwrap_or_else(|| {
        let f = b.m.parts[hand].frame * crate::limbs::grip(b.m, thick);
        let own = f.inverse();
        let on = |i: &&Item| i.op == Op::Add && i.word != crate::body::WORD && under(b.m, i.part, hand);
        let far = |v: Vec3| {
            let all = b.m.items.iter().filter(on).map(|i| {
                let (lo, hi) = i.bounds();
                (0..8)
                    .map(|k| {
                        let c = Vec3::new([lo.x, hi.x][k & 1], [lo.y, hi.y][k >> 1 & 1], [lo.z, hi.z][k >> 2]);
                        own.transform_point3(c).dot(v)
                    })
                    .fold(f32::MIN, f32::max)
            });
            all.fold(0.0, f32::max)
        };
        far(Vec3::X) > far(Vec3::Y)
    });
    let frames = b.frames();
    let shoulder = Vec3::from(frames[arm].translation);
    let long = b.m.parts[arm].joint().distance(b.m.parts[hand].joint());
    let side = [-1.0, 1.0][r.hand];
    let way = (at - shoulder).normalize_or(Vec3::X);
    let palm = if front {
        // A gun: out in front of the eyes.
        shoulder + way * long * 0.93 + Vec3::new(0.0, 0.03, -0.09 * side)
    } else {
        shoulder + way * long * 0.62 + Vec3::new(0.0, -0.16, 0.02 * side)
    };
    let palm = from.unwrap_or(palm);
    let to = (at - palm).normalize_or(way);
    if !front {
        return b.close(r.hand, palm, to, thick, r.elbow);
    }
    let Some(body) = &b.m.body else { return 0.0 };
    let inside = body.figure.palm("hand_r", thick).unwrap_or(Vec3::ZERO);
    let (up, edge) = along();
    let own = glam::Mat3::from_cols(edge, up, edge.cross(up)).transpose();
    // The barrel to the place, the grip under it.
    let top = (Vec3::Y - to * to.y).normalize_or(Vec3::X);
    let m = glam::Mat3::from_cols(to, top, to.cross(top) * side) * own;
    let (_, short) = b.hand(r.hand, palm, m.into(), inside, r.elbow);
    short
}

fn under(m: &Model, mut part: usize, top: usize) -> bool {
    loop {
        match m.parts[part].parent {
            Some(p) if p == top => return true,
            Some(p) => part = p,
            None => return false,
        }
    }
}
