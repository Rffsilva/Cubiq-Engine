//! One base bent by proportions and a pose, and cut into a closed piece for
//! each joint.

use std::collections::{BTreeMap, HashMap};

use glam::{Affine3A, Mat3, Quat, Vec2, Vec3};

use crate::base::{Base, Mesh};
use crate::pose::Pose;

/// How this animal differs from its base: 1 is as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    /// The trunk: how wide, how deep.
    pub bulk: [f32; 2],
    /// Length of hind legs and forelegs.
    pub leg: [f32; 2],
    /// Thickness of the legs.
    pub thick: f32,
    pub neck: f32,
    pub tail: f32,
    /// Thickness of the tail.
    pub brush: f32,
    pub head: f32,
    /// Length of the face before the eyes.
    pub muzzle: f32,
    pub ear: f32,
    /// Length of the trunk.
    pub trunk: f32,
    /// Smooths muscles and folds away, 0 to 1: toys, simple figures.
    pub soft: f32,
}

impl Default for Form {
    fn default() -> Form {
        Form {
            bulk: [1.0; 2],
            leg: [1.0; 2],
            thick: 1.0,
            neck: 1.0,
            tail: 1.0,
            brush: 1.0,
            head: 1.0,
            muzzle: 1.0,
            ear: 1.0,
            trunk: 1.0,
            soft: 0.0,
        }
    }
}

/// A joint of the finished animal, in metres.
#[derive(Clone, Debug)]
pub struct Placed {
    pub name: String,
    pub parent: Option<usize>,
    /// Its place and turn (none when it stands).
    pub frame: Affine3A,
    pub end: Vec3,
    /// From places on the base (a unit long, at rest) to here. For marks.
    pub marks: Affine3A,
}

/// A closed skin that moves with one joint; it reaches a little into its
/// neighbours, so that no gap opens between them.
#[derive(Clone, Debug)]
pub struct Piece {
    pub joint: usize,
    /// `skin mane tail horn`.
    pub mesh: String,
    pub points: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    /// From the piece's own frame to the joint's. Up runs along the trunk
    /// (or down the leg) and starts at one place for all, so that stripes
    /// go round and meet from piece to piece.
    pub along: Affine3A,
}

#[derive(Clone, Debug)]
pub struct Body {
    pub joints: Vec<Placed>,
    pub pieces: Vec<Piece>,
    /// Middle of the right eye, its radius, and the joint it is on.
    pub eye: Option<(Vec3, f32)>,
    /// The nose's tip (or the beak's).
    pub nose: Vec3,
    /// Metres of one length of the base.
    pub unit: f32,
    /// Standing height of the back over the forelegs, and of the whole.
    pub back: f32,
    pub tall: f32,
    /// Half the neck's width and depth in the middle of it, and its middle.
    pub neck: (f32, f32, Vec3),
}

const HIND: [&str; 4] = ["leg", "knee", "foot", "toe"];
const FORE: [&str; 4] = ["arm", "elbow", "hand", "fingers"];

fn stem(name: &str) -> (&str, &str) {
    for s in ["_l", "_r"] {
        if let Some(n) = name.strip_suffix(s) {
            return (n, s);
        }
    }
    (name, "")
}

fn about(d: f32) -> Quat {
    Quat::from_rotation_z(d.to_radians())
}

fn angle(v: Vec2) -> f32 {
    v.y.atan2(v.x).to_degrees()
}

fn turned(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

/// The change of shape about a joint, before any turn.
fn stretch(f: &Form, name: &str, bone: Vec3) -> Mat3 {
    let (s, _) = stem(name);
    let digits = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let along = |d: Vec3, long: f32, deep: f32, wide: f32| {
        let d = Vec3::new(d.x, d.y, 0.0).normalize_or(Vec3::X);
        let u = Vec3::new(-d.y, d.x, 0.0);
        let m = Mat3::from_cols(d, u, Vec3::Z);
        m * Mat3::from_diagonal(Vec3::new(long, deep, wide)) * m.transpose()
    };
    match digits {
        "hips" | "spine" | "chest" => along(Vec3::X, f.trunk, f.bulk[1], f.bulk[0]),
        "neck" => along(bone, f.neck, (1.0 + f.bulk[1]) * 0.5, (1.0 + f.bulk[0]) * 0.5),
        "tail" => along(bone, f.tail, f.brush, f.brush),
        "ear" => Mat3::from_diagonal(Vec3::splat(f.ear * f.head)),
        "head" | "jaw" => Mat3::from_diagonal(Vec3::splat(f.head)),
        _ if HIND.contains(&digits) => along(bone, f.leg[0], f.thick, f.thick),
        _ if FORE.contains(&digits) => along(bone, f.leg[1], f.thick, f.thick),
        _ => Mat3::IDENTITY,
    }
}

struct Skeleton {
    at: Vec<Vec3>,
    turn: Vec<Quat>,
    form: Vec<Mat3>,
}

impl Skeleton {
    fn put(&self, b: &Base, j: usize, p: Vec3) -> Vec3 {
        self.at[j] + self.turn[j] * (self.form[j] * (p - b.joints[j].at))
    }
}

/// Bends the middle joint so that three bones of the lengths `a` and `b`
/// reach from `from` to `to`. Gives the directions of both.
fn reach(from: Vec2, to: Vec2, a: f32, b: f32, side: f32) -> (f32, f32) {
    let v = to - from;
    let d = v.length().clamp((a - b).abs() * 1.001 + 1e-5, (a + b) * 0.9995);
    let c = ((a * a + d * d - b * b) / (2.0 * a * d)).clamp(-1.0, 1.0).acos().to_degrees();
    let way = angle(v);
    let first = way + c * side;
    let knee = Vec2::from_angle(first.to_radians()) * a;
    let end = Vec2::from_angle(way.to_radians()) * d;
    (first, angle(end - knee))
}

/// The trunk rises no further than forelegs on the ground can reach; neck
/// and head make up for it.
fn skeleton(b: &Base, f: &Form, p: &Pose) -> Skeleton {
    let (mut s, mut gap) = posed(b, f, p);
    let pitch = p.one("pitch", 0.0);
    let mut less = 0.0;
    while gap > 0.004 && less < pitch * 0.9 {
        less += 2.0;
        let mut q = p.clone();
        q.words.insert("pitch".into(), vec![pitch - less]);
        for k in ["neck", "head"] {
            let v = q.words.entry(k.into()).or_insert_with(|| vec![0.0]);
            v[0] += less * 0.5;
        }
        (s, gap) = posed(b, f, &q);
    }
    s
}

/// The joints in a pose, and how far a forefoot stays above its place.
fn posed(b: &Base, f: &Form, p: &Pose) -> (Skeleton, f32) {
    let mut gap = 0.0f32;
    let n = b.joints.len();
    let mut s = Skeleton {
        at: vec![Vec3::ZERO; n],
        turn: vec![Quat::IDENTITY; n],
        form: b.joints.iter().map(|j| stretch(f, &j.name, j.end - j.at)).collect(),
    };
    let legs = |set: [&str; 4], side: &str| -> Option<Vec<usize>> { set.iter().map(|k| b.joint(&format!("{k}{side}"))).collect() };
    let tall = |set: [&str; 4]| legs(set, "_r").map_or((0.0, 0.0), |l| (b.joints[l[0]].at.y, b.joints[l[0]].at.x));
    let (hind, fore) = (tall(HIND), tall(FORE));
    // Longer legs lift the body; if they differ, it tips.
    let (up_hind, up_fore) = (hind.0 * (f.leg[0] - 1.0), fore.0 * (f.leg[1] - 1.0));
    let tip = if fore.0 > 0.0 && hind.0 > 0.0 {
        ((up_fore - up_hind) / ((fore.1 - hind.1) * f.trunk)).atan().to_degrees()
    } else {
        0.0
    };
    let standing = b.joints[0].at.y + up_hind;
    let still = p.words.is_empty();
    let trunk = |j: usize| matches!(b.joints[j].name.as_str(), "hips" | "spine" | "chest");
    let belly = b.meshes[0]
        .points
        .iter()
        .zip(&b.meshes[0].joint)
        .filter(|(_, j)| trunk(j[0] as usize));
    let belly = belly.fold(f32::MAX, |a, (p, _)| a.min(p.y));
    // How far the skin of the hips reaches down when they are tipped.
    let tipped = about(p.one("pitch", 0.0) + tip);
    let rump = b.meshes[0].points.iter().zip(&b.meshes[0].joint).filter(|(_, j)| j[0] == 0);
    let rump = rump
        .map(|(q, _)| -(tipped * (s.form[0] * (*q - b.joints[0].at))).y)
        .fold(0.0, f32::max);
    let hips = match p.one("belly", 0.0) > 0.0 {
        _ if p.one("rump", 0.0) > 0.0 => rump * p.one("rump", 1.0),
        true => (b.joints[0].at.y - belly) * f.bulk[1] * p.one("belly", 1.0),
        false => standing * p.one("up", 1.0),
    };
    let ground = !still && p.one("float", 0.0) == 0.0;
    for j in 0..n {
        let k = &b.joints[j];
        let (name, side) = stem(&k.name);
        if s.turn[j] != Quat::IDENTITY {
            // A leg that is already placed.
            continue;
        }
        let (base, up) = match k.parent {
            Some(u) => (s.put(b, u, k.at), s.turn[u]),
            None => (Vec3::new(k.at.x, hips, 0.0), about(p.one("pitch", 0.0) + tip)),
        };
        s.at[j] = base;
        s.turn[j] = up;
        if let Some(v) = p.side(name, side) {
            let g = |i: usize| v.get(i).copied().unwrap_or(0.0).to_radians();
            s.turn[j] = up * Quat::from_rotation_y(-g(1)) * Quat::from_rotation_z(g(0)) * Quat::from_rotation_x(g(2));
        }
        let own = p.more.get(&format!("{name}{side}")).or_else(|| p.more.get(name));
        if let Some(v) = own {
            let g = v.map(f32::to_radians);
            s.turn[j] = s.turn[j] * Quat::from_rotation_y(-g[1]) * Quat::from_rotation_z(g[0]) * Quat::from_rotation_x(g[2]);
        }
        if (ground || still) && own.is_none() && name.starts_with("tail") {
            // Its outer half with all its hair lies on the ground, not in it.
            let half = (k.at + k.end) * 0.5;
            let skin = b.meshes.iter().flat_map(|m| m.points.iter().zip(&m.joint));
            let skin = skin.filter(|(q, o)| o[0] as usize == j && (**q - half).dot(k.end - k.at) > 0.0);
            let skin: Vec<Vec3> = skin.map(|(q, _)| *q).collect();
            for _ in 0..40 {
                let clear = skin.iter().all(|q| s.put(b, j, *q).y > -0.004);
                if clear && s.put(b, j, k.end).y > 0.03 * f.brush {
                    break;
                }
                s.turn[j] = about(-3.0) * s.turn[j];
            }
        }
        for (set, foot, free, high) in [(HIND, "back", "free_back", hind.0), (FORE, "front", "free_front", fore.0)] {
            if name != set[0] {
                continue;
            }
            let Some(l) = legs(set, side) else { continue };
            let mut turns = [0.0; 4];
            let flat = |v: Vec3| Vec2::new(v.x, v.y);
            if let Some(v) = p.side(free, side) {
                for (t, v) in turns.iter_mut().zip(v) {
                    *t = *v;
                }
            } else {
                let step = p.side(foot, side);
                if step.is_none() && (still && *f == Form::default() || !still && !ground) {
                    continue;
                }
                let g = |i: usize| step.and_then(|v| v.get(i).copied()).unwrap_or(0.0);
                let bone = |i: usize| flat(s.form[l[i]] * (b.joints[l[i]].end - b.joints[l[i]].at));
                let bones = [bone(0), bone(1), bone(2)];
                let long = high * if foot == "back" { f.leg[0] } else { f.leg[1] };
                let toe = b.joints[l[3]].at;
                // How far the sole is under the toe's joint.
                let skin = &b.meshes[0];
                let sole = skin.points.iter().zip(&skin.joint).filter(|(_, j)| j[0] as usize == l[3]);
                let sole = sole.map(|(p, _)| (s.form[l[3]] * (*p - toe)).y).fold(-toe.y * 0.3, f32::min);
                let first = b.joints[l[0]].at;
                let goal = Vec2::new(base.x + (toe.x - first.x) + g(0) * long, g(1) * long - sole);
                let lay = p.one(&format!("flat_{foot}"), 0.0);
                let low = if lay > 0.0 { turned(-8.0 - angle(bones[2])) * lay } else { g(2) };
                let heel_turn = low;
                let low = about(low) * bones[2].extend(0.0);
                let heel = goal - low.truncate();
                let side = -bones[0].perp_dot(bones[1]).signum();
                let (mut a, mut c) = reach(flat(base), heel, bones[0].length(), bones[1].length(), side);
                // A knee or an elbow rests on the ground, not in it.
                let floor = if foot == "back" { 0.045 } else { 0.08 } * f.thick;
                let floor = floor.min(b.joints[l[1]].at.y * 0.9);
                let bent = |a: f32| flat(base) + Vec2::from_angle(a.to_radians()) * bones[0].length();
                for _ in 0..60 {
                    if bent(a).y > floor {
                        break;
                    }
                    a += 3.0 * side;
                    c = angle(heel - bent(a));
                }
                if foot == "front" {
                    let end = bent(a) + Vec2::from_angle(c.to_radians()) * bones[1].length();
                    gap = gap.max(end.y - heel.y);
                }
                turns = [turned(a - angle(bones[0])), turned(c - angle(bones[1])), heel_turn, g(3)];
            }
            let mut at = base;
            let mut more = Quat::IDENTITY;
            for (i, t) in turns.iter().enumerate() {
                let j = l[i];
                s.at[j] = at;
                // Never quite none: it says that this one is done.
                s.turn[j] = about(if *t == 0.0 { 1e-4 } else { *t });
                let own = p.more.get(&format!("{}{side}", set[i])).or_else(|| p.more.get(set[i]));
                if let Some(v) = own {
                    more = more * Quat::from_rotation_y(-v[1].to_radians()) * about(v[0]) * Quat::from_rotation_x(v[2].to_radians());
                }
                s.turn[j] = more * s.turn[j];
                at = s.put(b, j, b.joints[j].end);
            }
        }
    }
    (s, gap)
}

/// Lengthens the face before the eyes.
fn face(b: &Base, f: &Form, p: Vec3) -> Vec3 {
    let (Some((eye, _)), Some(h)) = (b.eye, b.joint("head")) else {
        return p;
    };
    let nose = b.joints[h].end;
    let d = Vec3::new(nose.x - eye.x, nose.y - eye.y, 0.0);
    let (long, d) = (d.length(), d.normalize_or(Vec3::X));
    let s = ((p - eye).dot(d) / long).max(0.0);
    // Softly from the eye on.
    p + d * long * (f.muzzle - 1.0) * (s * s * (1.6 - 0.6 * s.min(1.0))).min(s)
}

/// Evens the skin out; places keep their joints.
fn soften(m: &mut Mesh, much: f32) {
    let mut near: Vec<Vec<u32>> = vec![Vec::new(); m.points.len()];
    for t in &m.faces {
        for k in 0..3 {
            near[t[k] as usize].push(t[(k + 1) % 3]);
        }
    }
    for _ in 0..(much * 40.0).round() as usize {
        let was = m.points.clone();
        for (p, n) in m.points.iter_mut().zip(&near).filter(|n| !n.1.is_empty()) {
            let mid = n.iter().map(|k| was[*k as usize]).sum::<Vec3>() / n.len() as f32;
            *p = p.lerp(mid, 0.6);
        }
    }
}

fn bend(b: &Base, f: &Form, s: &Skeleton, m: &Mesh) -> Vec<Vec3> {
    let face_joint = |j: u8| matches!(b.joints[j as usize].name.as_str(), "head" | "jaw");
    (0..m.points.len())
        .map(|i| {
            let mut p = m.points[i];
            let (j, w) = (m.joint[i], m.weight[i]);
            if f.muzzle != 1.0 {
                let much: f32 = (0..3).filter(|k| face_joint(j[*k])).map(|k| w[k]).sum();
                p = p.lerp(face(b, f, p), much);
            }
            (0..3).map(|k| s.put(b, j[k] as usize, p) * w[k]).sum()
        })
        .collect()
}

/// The joint each face belongs to; crumbs go to what is around them.
fn owners(m: &Mesh, n: usize) -> (Vec<usize>, Vec<Vec<usize>>) {
    let mut own: Vec<usize> = m
        .faces
        .iter()
        .map(|t| {
            let mut w = vec![0.0; n];
            for c in t {
                for k in 0..3 {
                    w[m.joint[*c as usize][k] as usize] += m.weight[*c as usize][k];
                }
            }
            (0..n).fold(0, |a, b| if w[b] > w[a] { b } else { a })
        })
        .collect();
    let mut at: Vec<Vec<usize>> = vec![Vec::new(); m.points.len()];
    for (i, t) in m.faces.iter().enumerate() {
        for c in t {
            at[*c as usize].push(i);
        }
    }
    let mut seen = vec![false; own.len()];
    for s in 0..own.len() {
        if seen[s] {
            continue;
        }
        let (mut todo, mut all, mut rim) = (vec![s], Vec::new(), BTreeMap::<usize, usize>::new());
        seen[s] = true;
        while let Some(i) = todo.pop() {
            all.push(i);
            for o in m.faces[i].iter().flat_map(|c| &at[*c as usize]) {
                if own[*o] != own[s] {
                    *rim.entry(own[*o]).or_default() += 1;
                } else if !seen[*o] {
                    seen[*o] = true;
                    todo.push(*o);
                }
            }
        }
        if all.len() < 40
            && let Some((j, _)) = rim.iter().max_by_key(|r| r.1)
        {
            all.iter().for_each(|i| own[*i] = *j);
        }
    }
    (own, at)
}

/// How far it is from `p` along `way` until it leaves the skin.
fn way_out(p: Vec3, way: Vec3, at: &[Vec3], faces: &[[u32; 3]]) -> f32 {
    let mut far = f32::MAX;
    for t in faces {
        let [a, b, c] = t.map(|c| at[c as usize]);
        let (u, v) = (b - a, c - a);
        let h = way.cross(v);
        let d = u.dot(h);
        // Faces which look along the way are where it goes out.
        if d > -1e-12 {
            continue;
        }
        let s = p - a;
        let q = s.cross(u);
        let (i, j, k) = (s.dot(h) / d, way.dot(q) / d, v.dot(q) / d);
        if i >= 0.0 && j >= 0.0 && i + j <= 1.0 && k > 0.0 {
            far = far.min(k);
        }
    }
    far
}

/// Closes a piece: each hole gets a fan to its middle. `room` says how far
/// a point can go along a way inside the animal.
fn close(points: &mut Vec<Vec3>, faces: &mut Vec<[u32; 3]>, room: impl Fn(Vec3, Vec3) -> f32) {
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for t in faces.iter() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    let mut rim: Vec<(u32, u32)> = edges
        .into_iter()
        .filter(|e| e.1 != 0)
        .map(|((a, b), n)| if n > 0 { (b, a) } else { (a, b) })
        .collect();
    rim.sort_unstable();
    let mut group: BTreeMap<u32, u32> = rim.iter().flat_map(|e| [(e.0, e.0), (e.1, e.1)]).collect();
    fn root(g: &BTreeMap<u32, u32>, mut a: u32) -> u32 {
        while g[&a] != a {
            a = g[&a];
        }
        a
    }
    for (a, b) in &rim {
        let (a, b) = (root(&group, *a), root(&group, *b));
        group.insert(a.max(b), a.min(b));
    }
    // The middle of a flat hole goes inward, so that the fan lies under the
    // skin: along the way round the rim.
    let mut middle: BTreeMap<u32, (Vec3, f32)> = BTreeMap::new();
    for (a, _) in &rim {
        let m = middle.entry(root(&group, *a)).or_default();
        *m = (m.0 + points[*a as usize], m.1 + 1.0);
    }
    let mut out_of: BTreeMap<u32, Vec3> = BTreeMap::new();
    let on_rim: BTreeMap<u32, u32> = group.keys().map(|k| (*k, root(&group, *k))).collect();
    for t in faces.iter() {
        let [a, b, c] = t.map(|c| points[c as usize]);
        for k in t {
            if let Some(r) = on_rim.get(k) {
                *out_of.entry(*r).or_default() += (b - a).cross(c - a).normalize_or_zero();
            }
        }
    }
    for (k, (p, n)) in &mut middle {
        let mid = *p / *n;
        let far: f32 = rim
            .iter()
            .filter(|e| on_rim[&e.0] == *k)
            .map(|e| points[e.0 as usize].distance(mid))
            .sum::<f32>()
            / *n;
        let faces_there = rim.iter().filter(|e| on_rim[&e.0] == *k).count() as f32 * 3.0;
        // Round a leg the sides cancel out; round a flat hole they agree.
        let push = -out_of[k] / faces_there * far * 0.6;
        let long = push.length();
        if long > 1e-9 {
            *p += push * (room(mid, push / long) * 0.4 / long).min(1.0) * *n;
        }
    }
    let ids: BTreeMap<u32, u32> = middle
        .iter()
        .map(|(k, (p, n))| {
            points.push(*p / *n);
            (*k, points.len() as u32 - 1)
        })
        .collect();
    for (a, b) in rim {
        faces.push([a, b, ids[&root(&group, a)]]);
    }
}

fn cut(b: &Base, m: &Mesh, at: &[Vec3], joints: &[Placed], unit: f32, out: &mut Vec<Piece>) {
    let (own, near) = owners(m, b.joints.len());
    let mut out_of = vec![Vec3::ZERO; at.len()];
    for t in &m.faces {
        let [p, q, r] = t.map(|c| at[c as usize]);
        t.iter().for_each(|c| out_of[*c as usize] += (q - p).cross(r - p));
    }
    for (j, k) in joints.iter().enumerate() {
        if !own.contains(&j) {
            continue;
        }
        let mut mine: Vec<bool> = own.iter().map(|o| *o == j).collect();
        let mut inner = vec![true; at.len()];
        for (t, _) in m.faces.iter().zip(&mine).filter(|f| *f.1) {
            t.iter().for_each(|c| inner[*c as usize] = false);
        }
        for _ in 0..2 {
            let mut corner = vec![false; m.points.len()];
            for (i, t) in m.faces.iter().enumerate() {
                if mine[i] {
                    t.iter().for_each(|c| corner[*c as usize] = true);
                }
            }
            for c in (0..corner.len()).filter(|c| corner[*c]) {
                near[c].iter().for_each(|i| mine[*i] = true);
            }
        }
        let bone = b.joints[j].end - b.joints[j].at;
        let (s, _) = stem(&k.name);
        let round_x = ["hips", "spine", "chest"].contains(&s);
        let along = if round_x || s.starts_with("neck") || s.starts_with("tail") {
            // Up along the back, so that rings go round it.
            Quat::from_rotation_arc(Vec3::Y, if round_x { Vec3::X } else { bone.normalize_or(Vec3::X) })
        } else {
            Quat::IDENTITY
        };
        let along = Affine3A::from_translation(-b.joints[j].at * unit) * Affine3A::from_quat(along);
        let back = (k.frame * along).inverse();
        let (mut points, mut faces, mut ids) = (Vec::new(), Vec::new(), HashMap::new());
        for (t, _) in m.faces.iter().zip(&mine).filter(|f| *f.1) {
            faces.push(t.map(|c| {
                *ids.entry(c).or_insert_with(|| {
                    // What reaches into a neighbour lies a hair under it.
                    let c = c as usize;
                    let sink = out_of[c].normalize_or_zero() * if inner[c] { unit * 0.0025 } else { 0.0 };
                    points.push(back.transform_point3(at[c] - sink));
                    points.len() as u32 - 1
                })
            }));
        }
        let there = k.frame * along;
        close(&mut points, &mut faces, |p, way| {
            way_out(there.transform_point3(p), there.transform_vector3(way), at, &m.faces)
        });
        out.push(Piece {
            joint: j,
            mesh: m.name.clone(),
            points,
            faces,
            along,
        });
    }
}

/// How the size is given: metres to the back over the forelegs, to the top
/// of everything as it is posed, or from tail to nose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Back(f32),
    Tall(f32),
    Long(f32),
}

impl Body {
    pub fn new(b: &Base, f: &Form, p: &Pose, size: Size) -> Body {
        let mut softer;
        let b = if f.soft > 0.0 {
            softer = b.clone();
            softer.meshes.iter_mut().for_each(|m| soften(m, f.soft));
            &softer
        } else {
            b
        };
        let skin = &b.meshes[0];
        let chest = b.joint("chest").unwrap_or(0);
        let range = |v: &[Vec3], k: usize| v.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[k]), b.max(p[k])));
        // Measured as it stands.
        let rest = bend(b, f, &skeleton(b, f, &Pose::default()), skin);
        let floor = range(&rest, 1).0;
        let mut back = 0.0f32;
        for (i, q) in rest.iter().enumerate() {
            let w: f32 = (0..3)
                .filter(|k| skin.joint[i][*k] as usize == chest)
                .map(|k| skin.weight[i][k])
                .sum();
            if w > 0.5 {
                back = back.max(q.y - floor);
            }
        }
        let long = range(&rest, 0);
        let s = skeleton(b, f, p);
        let meshes: Vec<Vec<Vec3>> = b.meshes.iter().map(|m| bend(b, f, &s, m)).collect();
        let (low, high) = meshes
            .iter()
            .map(|m| range(m, 1))
            .fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        let unit = match size {
            Size::Back(h) => h / back.max(1e-3),
            Size::Tall(h) => h / (high - low),
            Size::Long(l) => l / (long.1 - long.0),
        };
        // Stands on 0, the middle of the body over the middle.
        let x = range(&meshes[0], 0);
        let mid = Vec3::new((x.0 + x.1) / 2.0, low, 0.0);
        let to = |p: Vec3| (p - mid) * unit;
        let joints: Vec<Placed> = (0..b.joints.len())
            .map(|j| {
                let k = &b.joints[j];
                let (st, _) = stem(&k.name);
                let same = match st {
                    "head" | "jaw" => f.head,
                    "ear" | "ear2" => f.head * f.ear,
                    "hips" | "spine" | "chest" => (f.bulk[0] + f.bulk[1]) / 2.0,
                    _ => 1.0,
                };
                let frame = Affine3A::from_rotation_translation(s.turn[j], to(s.at[j]));
                Placed {
                    name: k.name.clone(),
                    parent: k.parent,
                    frame,
                    end: to(s.put(b, j, k.end)),
                    marks: frame * Affine3A::from_scale(Vec3::splat(same * unit)) * Affine3A::from_translation(-k.at),
                }
            })
            .collect();
        let meshes: Vec<Vec<Vec3>> = meshes.into_iter().map(|m| m.into_iter().map(to).collect()).collect();
        let mut pieces = Vec::new();
        for (m, at) in b.meshes.iter().zip(&meshes) {
            cut(b, m, at, &joints, unit, &mut pieces);
        }
        let head = b.joint("head").unwrap_or(0);
        let neck = b.joint("neck2").or(b.joint("neck")).unwrap_or(0);
        // On a short thick neck it lies further back.
        let long_neck = b.joints[neck].at.distance(b.joints[neck].end);
        let mid_neck = b.joints[neck].at.lerp(b.joints[neck].end, 0.45 * (long_neck / 0.2).min(1.0));
        let way = (b.joints[neck].end - b.joints[neck].at).normalize_or(Vec3::X);
        let (mut wide, mut lo, mut hi) = (0.0f32, 0.0f32, 0.0f32);
        let place = to(s.put(b, neck, mid_neck));
        let turn = joints[neck].frame.inverse();
        for (i, q) in skin.points.iter().enumerate() {
            if (*q - mid_neck).dot(way).abs() < 0.02 && skin.joint[i].contains(&(neck as u8)) {
                let v = turn.transform_vector3(meshes[0][i] - place);
                let u = v.dot(Vec3::new(-way.y, way.x, 0.0));
                (wide, lo, hi) = (wide.max(v.z.abs()), lo.min(u), hi.max(u));
            }
        }
        let place = place
            + joints[neck]
                .frame
                .transform_vector3(Vec3::new(-way.y, way.x, 0.0) * (lo + hi) / 2.0);
        Body {
            eye: b.eye.map(|(p, r)| (to(s.put(b, head, p)), r * unit * f.head)),
            nose: to(s.put(b, head, face(b, f, b.joints[head].end))),
            joints,
            pieces,
            unit,
            back: back * unit,
            tall: (high - low) * unit,
            neck: (wide, (hi - lo) / 2.0, place),
        }
    }

    pub fn joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }
}
