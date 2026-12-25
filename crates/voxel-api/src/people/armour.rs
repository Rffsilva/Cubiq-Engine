//! Hard pieces: plates cut from the body like clothes but thick and stiff,
//! and helmets.

use std::collections::HashMap;

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_human::Figure;
use voxel_human::bust::mix;

use super::hair::{Skull, dir};
use super::paint::rough;
use super::shape::{Corner, Shell};
use super::wear::{Map, Wear};

/// Where a plate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Breast and back in one.
    Chest,
    Shoulders,
    Forearms,
    Thighs,
    Shins,
}

impl Place {
    pub fn name(self) -> &'static str {
        match self {
            Place::Chest => "chest",
            Place::Shoulders => "shoulders",
            Place::Forearms => "forearms",
            Place::Thighs => "thighs",
            Place::Shins => "shins",
        }
    }

    /// The joint each side of it goes with.
    pub fn joint(self) -> &'static str {
        match self {
            Place::Chest => "chest",
            Place::Shoulders => "arm",
            Place::Forearms => "elbow",
            Place::Thighs => "leg",
            Place::Shins => "knee",
        }
    }

    /// Whether what goes with a joint can lie under this plate.
    fn touches(self, joint: &str) -> bool {
        let is = |l: &[&str]| l.iter().any(|n| joint.starts_with(n));
        match self {
            Place::Chest => is(&["chest", "spine", "collar", "hips", "neck", "breast"]),
            Place::Shoulders => is(&["arm", "collar"]),
            Place::Forearms => is(&["elbow", "hand"]),
            Place::Thighs => is(&["leg", "hips"]),
            Place::Shins => is(&["knee", "foot"]),
        }
    }
}

/// How much of the face a helmet leaves free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    /// All of it.
    #[default]
    Open,
    /// A bar down over the nose.
    Nasal,
    /// Plates over the cheeks.
    Cheeks,
    /// Only a slit for the eyes.
    Closed,
    /// A soldier's: over the ears, with a strap under the chin.
    Combat,
}

/// Makes a plate stiff: it is shaped on the body as it stands at rest and
/// then goes with one joint.
pub fn stiffen(f: &Figure, s: &mut Shell, on: Place) {
    let rest = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    for c in &mut s.corners {
        let name = match on {
            Place::Chest => on.joint().to_string(),
            _ => format!("{}{}", on.joint(), if c.at.z > 0.0 { "_r" } else { "_l" }),
        };
        let Some(j) = f.find(&name) else { continue };
        let stands = mix(&rest, &c.joint, &c.weight).transform_point3(c.at);
        c.at = rest[j].inverse().transform_point3(stands);
        (c.joint, c.weight) = ([j as u8, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }
    s.normals();
}

/// Lifts a plate off what is worn under it, as both stand at rest: they
/// bend in different ways, so it could show through. `gap` is in metres.
pub fn clear(f: &Figure, s: &mut Shell, on: Place, below: &[&Shell], gap: f32) {
    const WIDE: f32 = 0.014;
    const DEEP: f32 = 0.045;
    let rest = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    let place = |c: &Corner| mix(&rest, &c.joint, &c.weight);
    let cell = |p: Vec3| (p / DEEP).floor().as_ivec3();
    let mut there: HashMap<glam::IVec3, Vec<(Vec3, Vec3)>> = HashMap::new();
    // Only from the same limb: an arm hangs beside the chest.
    let limb: Vec<bool> = f.joints.iter().map(|j| on.touches(&j.name)).collect();
    let here = |c: &Corner| (0..4).filter(|k| limb[c.joint[*k] as usize]).map(|k| c.weight[k]).sum::<f32>() > 0.5;
    for c in below.iter().flat_map(|b| &b.corners).filter(|c| here(c)) {
        let m = place(c);
        let p = m.transform_point3(c.at);
        there.entry(cell(p)).or_default().push((p, m.transform_vector3(c.normal)));
    }
    s.normals();
    let stands: Vec<(Vec3, Vec3)> = s
        .corners
        .iter()
        .map(|c| {
            (
                place(c).transform_point3(c.at),
                place(c).transform_vector3(c.normal).normalize_or(Vec3::Y),
            )
        })
        .collect();
    let mut lift: Vec<f32> = stands
        .iter()
        .map(|(p, n)| {
            let mut most = 0.0f32;
            let at = cell(*p);
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        for (q, m) in there.get(&(at + glam::IVec3::new(x, y, z))).into_iter().flatten() {
                            let up = (*q - *p).dot(*n);
                            let side = (*q - *p - *n * up).length();
                            if side < WIDE && up.abs() < DEEP && m.dot(*n) > 0.2 {
                                most = most.max(up + gap);
                            }
                        }
                    }
                }
            }
            most
        })
        .collect();
    // Even, but never lower than it must be.
    let near = s.beside();
    for _ in 0..12 {
        let old = lift.clone();
        for (l, n) in lift.iter_mut().zip(&near) {
            if !n.is_empty() {
                *l = l.max(n.iter().map(|j| old[*j as usize]).sum::<f32>() / n.len() as f32);
            }
        }
    }
    for ((c, (p, n)), l) in s.corners.iter_mut().zip(&stands).zip(&lift) {
        c.at = mix(&rest, &c.joint, &c.weight).inverse().transform_point3(*p + *n * *l);
    }
    s.normals();
}

fn soft(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// The lower edge of a helmet in degrees up from the middle of the head, by
/// the degrees from the front.
pub fn edge(face: Face, turn: f32) -> f32 {
    let line: &[(f32, f32)] = match face {
        Face::Closed => &[(0.0, -58.0), (50.0, -58.0), (90.0, -52.0), (130.0, -46.0), (180.0, -44.0)],
        Face::Cheeks => &[
            (0.0, 20.0),
            (30.0, 19.0),
            (36.0, 4.0),
            (40.0, -40.0),
            (48.0, -56.0),
            (66.0, -54.0),
            (90.0, -46.0),
            (130.0, -44.0),
            (180.0, -44.0),
        ],
        Face::Combat => &[
            (0.0, 19.0),
            (38.0, 16.0),
            (58.0, 6.0),
            (72.0, -11.0),
            (100.0, -15.0),
            (128.0, -17.0),
            (180.0, -20.0),
        ],
        _ => &[
            (0.0, 20.0),
            (34.0, 19.0),
            (58.0, 4.0),
            (78.0, -26.0),
            (100.0, -34.0),
            (180.0, -42.0),
        ],
    };
    let k = line.windows(2).find(|w| turn <= w[1].0).unwrap_or(&line[line.len() - 2..]);
    k[0].1 + (k[1].1 - k[0].1) * soft((turn - k[0].0) / (k[1].0 - k[0].0))
}

/// Degrees a place is inside a helmet's edge.
pub fn within(s: &Skull, w: &Wear, p: Vec3) -> f32 {
    let d = (p - s.mid).normalize_or(Vec3::Y);
    let turn = d.z.atan2(d.x).to_degrees().abs();
    d.y.clamp(-1.0, 1.0).asin().to_degrees() - edge(w.face.unwrap_or_default(), turn)
}

/// A shell round the head: the shape a tight string would have, `loose`
/// metres off, so that ears and nose have room.
pub fn helmet(f: &Figure, w: &Wear, level: usize) -> Shell {
    let s = Skull::new(f);
    let face = w.face.unwrap_or_default();
    let head = f.find("head").unwrap_or(0);
    let on_head =
        |i: usize| (0..4).any(|k| f.weight[i][k] > 0.5 && ["head", "jaw"].contains(&f.joints[f.joint[i][k] as usize].name.as_str()));
    let used: std::collections::BTreeSet<u32> = f
        .part("skin")
        .map(|p| p.levels[1].iter().flatten().copied().collect())
        .unwrap_or_default();
    let points: Vec<Vec3> = used
        .into_iter()
        .map(|i| i as usize)
        .filter(|i| on_head(*i) && within(&s, w, f.at[*i]) > -6.0)
        .map(|i| f.at[i] - s.mid)
        .collect();
    // How far the head reaches in many directions, and from that how far
    // its tight hull is.
    let mut ways = Vec::new();
    for u in -8..=9 {
        let n = ((36.0 * (u as f32 * 10.0).to_radians().cos()) as usize).max(1);
        for t in 0..n {
            let d = dir(t as f32 * 360.0 / n as f32, u as f32 * 10.0);
            ways.push((d, points.iter().map(|p| p.dot(d)).fold(0.02, f32::max)));
        }
    }
    let far = |d: Vec3| {
        ways.iter()
            .filter(|(e, _)| e.dot(d) > 0.3)
            .map(|(e, h)| h / e.dot(d))
            .fold(0.2, f32::min)
    };
    let fine = [1, 2, 3, 5][level.min(3)];
    let (cols, rows) = (120 / fine, 40 / fine);
    let loose = w.loose();
    let mut out = Shell::default();
    for r in 0..=rows {
        for c in 0..cols {
            let turn = c as f32 * 360.0 / cols as f32;
            let half = if turn > 180.0 { 360.0 - turn } else { turn };
            let low = edge(face, half);
            let up = low + (89.9 - low) * r as f32 / rows as f32;
            let d = dir(turn, up);
            out.corners.push(Corner {
                at: s.mid + d * (far(d) + loose),
                normal: d,
                tangent: d.any_orthonormal_vector().extend(1.0),
                // Metres from the edge, for its trim.
                uv: Vec2::new((up - low).to_radians() * 0.11, 0.0),
                joint: [head as u8, 0, 0, 0],
                weight: [1.0, 0.0, 0.0, 0.0],
                tint: Vec3::ONE,
                open: 1.0,
            });
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let id = |c: usize, r: usize| (r * cols + c % cols) as u32;
            let q = [id(c, r), id(c, r + 1), id(c + 1, r + 1), id(c + 1, r)];
            out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    out.weld();
    out.even(if face == Face::Combat { 12 } else { 3 }, 0.4);
    if face == Face::Combat {
        // A cover of cloth: taut, with a few creases, and a short brim.
        for c in &mut out.corners {
            let d = (c.at - s.mid).normalize_or(Vec3::Y);
            let brim = soft((d.x - 0.55) / 0.35) * soft(1.0 - c.uv.x / 0.022);
            let crease = (rough(d * 9.0, 31) - 0.5) * 2.0;
            c.at += d * (brim * 0.010 + crease * 0.0016);
            c.tint *= 1.0 - 0.14 * (-crease).max(0.0) - 0.20 * soft(1.0 - c.uv.x / 0.006);
        }
    }
    if face == Face::Closed {
        let slit = |p: Vec3| {
            let v = p - s.mid;
            let turn = v.z.atan2(v.x).to_degrees().abs();
            let eye = f.find("eye_r").map_or(s.mid.y, |j| f.joints[j].bound.y);
            // Wide over the eyes, closed over the nose's root and the ears.
            let half = 0.009 * soft((52.0 - turn) / 8.0);
            (p.y - eye).abs() - half + (turn - 53.0).max(0.0) * 0.002
        };
        for c in &mut out.corners {
            c.uv.x = c.uv.x.min(slit(c.at).max(0.0) + if slit(c.at) > 0.02 { 1.0 } else { 0.0 });
        }
        out.cut(|c| slit(c.at));
    }
    if face == Face::Nasal {
        let d = dir(0.0, edge(face, 0.0));
        out.join(nasal(f, &s, s.mid + d * (far(d) + loose), head));
    }
    out.normals();
    out
}

/// Degrees a place is outside the opening of a hood.
pub fn hooded(s: &Skull, p: Vec3) -> f32 {
    let d = (p - s.mid).normalize_or(Vec3::Y);
    let turn = d.z.atan2(d.x).to_degrees().abs();
    let up = d.y.clamp(-1.0, 1.0).asin().to_degrees();
    // An egg: higher over the brow than it is wide, down to under the chin.
    let v = (up + 12.0) / if up > -12.0 { 58.0 } else { 62.0 };
    (Vec2::new(turn / 56.0, v).length() - 1.0) * 56.0
}

/// Cloth over the head, open round the face, down over the neck to the
/// shoulders.
pub fn hood(f: &Figure, m: &Map, w: &Wear, level: usize) -> Shell {
    let s = Skull::new(f);
    let find = |n: &str| f.find(n).unwrap_or(0);
    let (head, neck, chest) = (find("head"), find("neck"), find("chest"));
    let t = m.tall;
    let used: std::collections::BTreeSet<u32> = f
        .part("skin")
        .map(|p| p.levels[1].iter().flatten().copied().collect())
        .unwrap_or_default();
    let on_head = |i: &usize| (0..4).any(|k| f.weight[*i][k] > 0.5 && f.joint[*i][k] as usize == head);
    let loose = w.loose();
    let mut points: Vec<Vec3> = used
        .into_iter()
        .map(|i| i as usize)
        .filter(on_head)
        .map(|i| f.at[i] - s.mid)
        .map(|p| p + p.normalize_or(Vec3::Y) * loose)
        .collect();
    // It hangs from the back of the head and lies round the neck.
    points.push(Vec3::new(-0.150, 0.050, 0.0) * (t / 1.7));
    let low = m.neck.y - 0.034 * t;
    for i in 0..24 {
        let d = Vec2::from_angle(i as f32 / 24.0 * std::f32::consts::TAU);
        let at = Vec3::new(m.neck.x + 0.012 * t + d.x * 0.058 * t, low - 0.02 * t, d.y * 0.074 * t);
        points.push(at - s.mid);
    }
    let mut ways = Vec::new();
    for u in -9..=9 {
        let n = ((40.0 * (u as f32 * 10.0).to_radians().cos()) as usize).max(1);
        for k in 0..n {
            let d = dir(k as f32 * 360.0 / n as f32, u as f32 * 10.0);
            ways.push((d, points.iter().map(|p| p.dot(d)).fold(0.02, f32::max)));
        }
    }
    let far = |d: Vec3| {
        ways.iter()
            .filter(|(e, _)| e.dot(d) > 0.25)
            .map(|(e, h)| h / e.dot(d))
            .fold(0.5, f32::min)
    };
    let fine = [1, 2, 3, 5][level.min(3)];
    let (cols, rows) = (150 / fine, 100 / fine);
    let mut out = Shell::default();
    for r in 0..=rows {
        for c in 0..cols {
            let d = dir(c as f32 * 360.0 / cols as f32, -80.0 + 169.9 * r as f32 / rows as f32);
            let mut at = s.mid + d * far(d);
            // Folds from the crown down the sides, deeper round the neck.
            let below = soft((s.mid.y - 0.03 - at.y) / 0.12);
            let q = Vec3::new(d.x * 5.0, at.y * 5.0, d.z * 5.0);
            at += d * ((rough(q, 23) - 0.5) * (0.006 + 0.022 * below) * w.creases * 2.0);
            let y = at.y;
            let (a, b) = (f.joints[neck].bound.y, f.joints[head].bound.y);
            let on_head = soft((y - (a + b) * 0.5) / (b - a).max(0.03) + 0.4);
            let on_neck = (1.0 - on_head) * soft((y - a + 0.03) / 0.05);
            out.corners.push(Corner {
                at,
                normal: d,
                tangent: d.any_orthonormal_vector().extend(1.0),
                uv: Vec2::new(at.z + at.x, at.y),
                joint: [head as u8, neck as u8, chest as u8, 0],
                weight: [on_head, on_neck, 1.0 - on_head - on_neck, 0.0],
                tint: Vec3::splat(1.0 - 0.25 * below * (1.0 - rough(q, 23))),
                open: 1.0,
            });
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let id = |c: usize, r: usize| (r * cols + c % cols) as u32;
            let q = [id(c, r), id(c, r + 1), id(c + 1, r + 1), id(c + 1, r)];
            out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    out.weld();
    out.cut(|c| (hooded(&s, c.at) * 0.002).min(c.at.y - low));
    out.even(3, 0.4);
    out.normals();
    out
}

/// A bar from the helmet's edge down over the nose, clear of its bridge.
fn nasal(f: &Figure, s: &Skull, top: Vec3, head: usize) -> Shell {
    let eye = f.find("eye_r").map_or(s.mid.y, |j| f.joints[j].bound.y);
    let tip = f
        .part("skin")
        .iter()
        .flat_map(|p| p.levels[1].iter().flatten())
        .map(|i| f.at[*i as usize])
        .filter(|p| p.z.abs() < 0.015 && p.y < eye && p.y > eye - 0.055)
        .fold(top, |a, p| if p.x > a.x || a.y >= eye { p } else { a });
    let (from, to) = (top + Vec3::new(0.0005, 0.014, 0.0), tip + Vec3::new(0.012, -0.002, 0.0));
    let front = (to - from).cross(Vec3::NEG_Z).normalize_or(Vec3::X);
    let front = if front.x < 0.0 { -front } else { front };
    // All round it, so that it is closed and has a ridge.
    const ROUND: [(f32, f32); 6] = [(-1.0, -0.5), (-1.0, 0.2), (0.0, 1.0), (1.0, 0.2), (1.0, -0.5), (0.0, -0.3)];
    const ROWS: usize = 8;
    let mut out = Shell::default();
    let corner = |at: Vec3| Corner {
        at,
        normal: front,
        tangent: Vec3::Z.extend(1.0),
        uv: Vec2::new(1.0, 0.0),
        joint: [head as u8, 0, 0, 0],
        weight: [1.0, 0.0, 0.0, 0.0],
        tint: Vec3::ONE,
        open: 1.0,
    };
    for r in 0..=ROWS {
        let t = r as f32 / ROWS as f32;
        let wide = 0.008 + 0.006 * soft(t * 1.3 - 0.3);
        for (z, x) in ROUND {
            out.corners
                .push(corner(from.lerp(to, t) + front * (x * 0.004) + Vec3::Z * (z * wide)));
        }
    }
    let n = ROUND.len() as u32;
    for r in 0..ROWS as u32 {
        for c in 0..n {
            let id = |c: u32, r: u32| r * n + c % n;
            let q = [id(c, r), id(c + 1, r), id(c + 1, r + 1), id(c, r + 1)];
            out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    for (r, flip) in [(0, false), (ROWS as u32, true)] {
        for c in 1..n - 1 {
            let t = [r * n, r * n + c, r * n + c + 1];
            out.faces.push(if flip { t } else { [t[0], t[2], t[1]] });
        }
    }
    // Sides that look out.
    let mid = (from + to) * 0.5;
    let out_ = out.faces.iter().map(|t| {
        let p = t.map(|i| out.corners[i as usize].at);
        (p[1] - p[0]).cross(p[2] - p[0]).dot(p[0] - mid)
    });
    if out_.sum::<f32>() < 0.0 {
        out.faces.iter_mut().for_each(|t| t.swap(1, 2));
    }
    out
}
