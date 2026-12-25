//! What is sewn on a piece of clothing: collars, lapels, hoods, button
//! fronts, pockets, cuffs and laces. Each is a piece of the cloth itself,
//! lifted a little, so it lies on it and bends with it.

use glam::Vec3;
use voxel_human::Figure;

use super::armour::Face;
use super::gear;
use super::shape::{Corner, Shell};
use super::wear::{ARMHOLE, Front, Kind, LAPEL, Map, Neck, Stuff, Wear, sew};

/// What colour a detail has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dye {
    /// The cloth's own, a little darker, or its trim.
    Cloth,
    Button,
    Laces,
    Seam,
    Panel,
    /// Straps and bands: darker than the cloth.
    Web,
    /// Dark and hard: buckles, holes for laces.
    Lock,
    /// Leather of the same shoe, a little darker; its tongue darker still.
    Leather,
    Tongue,
    Roll,
}

/// A piece of clothing and what it was cut from.
pub struct Sewn<'a> {
    pub f: &'a Figure,
    pub all: &'a [Corner],
    pub map: &'a Map,
    pub w: &'a Wear,
    pub over: &'a [Wear],
    pub gap: f32,
}

fn soft(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// A part of `s`, `up` metres over it, with a turned edge.
fn lifted(s: &Shell, inside: impl Fn(&Corner) -> f32, up: impl Fn(&Corner) -> f32) -> Shell {
    let mut d = s.clone();
    d.cut(inside);
    if d.faces.is_empty() {
        return Shell::default();
    }
    let by: Vec<f32> = d.corners.iter().map(up).collect();
    for (c, k) in d.corners.iter_mut().zip(by) {
        c.at += c.normal * k;
    }
    d.normals();
    d.hem(0.003, 0.003);
    d
}

/// All details of a piece in four levels, from its cloth without hems.
pub fn details(s: &Sewn, raw: &[Shell; 4]) -> Vec<(Dye, [Shell; 4])> {
    let mut out: Vec<(Dye, [Shell; 4])> = Vec::new();
    // The farthest level has none.
    let mut add = |dye: Dye, make: &dyn Fn(&Shell, usize) -> Shell| {
        let shell = [0, 1, 2, 3].map(|l| if l < 3 { make(&raw[l], l) } else { Shell::default() });
        if !shell[0].faces.is_empty() {
            out.push((dye, shell));
        }
    };
    let (m, w) = (s.map, s.w);
    if matches!(w.kind, Kind::Trainers | Kind::Boots | Kind::Shoes) {
        use gear::Part;
        let up = |what: Part, by: f32| move |r: &Shell, _: usize| lifted(r, |c| gear::part(m, w, what, c), |_| by);
        if w.stuff() != Stuff::Metal {
            add(Dye::Tongue, &up(Part::Tongue, 0.0006));
            add(Dye::Leather, &up(Part::Edges, 0.0024));
            if w.kind != Kind::Shoes {
                add(Dye::Leather, &up(Part::Cap, 0.0018));
                add(Dye::Leather, &up(Part::Heel, 0.0018));
            }
            if w.kind == Kind::Boots {
                add(Dye::Leather, &up(Part::Rim, 0.0040));
            }
            add(Dye::Laces, &|r, l| if l < 2 { gear::laces(m, w, r).0 } else { Shell::default() });
            add(Dye::Lock, &|r, l| if l < 1 { gear::laces(m, w, r).1 } else { Shell::default() });
        }
    }
    if w.kind == Kind::Vest {
        add(Dye::Web, &|r, l| {
            if l < 2 {
                lifted(r, |c| gear::webbing(m, c), |_| 0.0022)
            } else {
                Shell::default()
            }
        });
    }
    if w.kind == Kind::Vest && w.pouches > 0 {
        let k = m.tall / 1.75;
        let row = |r: &Shell, l: usize, i: usize| {
            if l < 3 {
                gear::pouches(m, r, w.pouches, m.waist + 0.085 * k, 0.135 * k)[i].clone()
            } else {
                Shell::default()
            }
        };
        add(Dye::Cloth, &|r, l| row(r, l, 0));
        add(Dye::Web, &|r, l| row(r, l, 1));
        add(Dye::Lock, &|r, l| row(r, l, 2));
    }
    if w.kind == Kind::Belt && w.hangs() {
        let y = m.waist + 0.012 * m.tall;
        let row = |r: &Shell, l: usize, i: usize| {
            if l < 3 && w.pouches > 0 {
                gear::pouches(m, r, w.pouches, y - 0.018, 0.085 * m.tall / 1.75)[i].clone()
            } else {
                Shell::default()
            }
        };
        add(Dye::Cloth, &|r, l| row(r, l, 0));
        add(Dye::Web, &|r, l| row(r, l, 1));
        add(Dye::Lock, &|r, l| row(r, l, 2));
    }
    if w.kind == Kind::Backpack {
        let pack = gear::backpack(s.f, s.all, m, w);
        add(Dye::Cloth, &|_, _| pack.flaps.clone());
        add(Dye::Web, &|_, _| pack.webs.clone());
        add(Dye::Lock, &|_, _| pack.locks.clone());
        add(Dye::Roll, &|_, _| pack.roll.clone());
        add(Dye::Web, &|_, l| gear::straps(s.f, s.all, m, w, l));
    }
    if w.kind == Kind::Helmet && w.face == Some(Face::Combat) {
        add(Dye::Web, &|_, l| if l < 3 { gear::chin_strap(s.f, w) } else { Shell::default() });
    }
    if w.kind == Kind::Cape && !raw[0].corners.is_empty() {
        // Of the finest cloth, before anything was added to it.
        let rows = gear::cape_rows(0);
        let parts = gear::clasp(&raw[0], rows);
        if let Some((line, pins)) = parts {
            add(Dye::Lock, &|_, l| if l < 3 { line.clone() } else { Shell::default() });
            add(Dye::Button, &|_, l| if l < 3 { pins.clone() } else { Shell::default() });
        }
    }
    if matches!(w.kind, Kind::Plate | Kind::Helmet) && w.trim.is_some() {
        add(Dye::Cloth, &|r, _| lifted(r, |c| 0.011 - c.uv.x, |_| 0.002));
    }
    if w.kind == Kind::Trousers && w.pockets > 0 {
        trouser_pockets(s, &mut add);
    }
    if w.panels.is_some() {
        add(Dye::Panel, &|r, l| {
            if l < 3 {
                lifted(r, |c| panel(s, c), |_| 0.0008)
            } else {
                Shell::default()
            }
        });
    }
    if w.seams.is_some() {
        add(Dye::Seam, &|r, l| if l < 2 { seams(s, r) } else { Shell::default() });
    }
    if !w.kind.top() {
        return out;
    }
    let tall = m.tall;
    // Not on what another piece covers.
    let shown = |c: &Corner| 0.006 - s.over.iter().map(|o| m.inside(o, c)).fold(-1.0, f32::max);
    let front = |c: &Corner| if m.arm_share(c) > 0.4 { -1.0 } else { c.at.x - m.neck.x };
    let start = m.neckline(w.neck(), Vec3::new(m.chest.x + 0.2, 0.0, 0.0));
    let end = m.hip - w.low();
    match w.front() {
        Front::Buttons if w.neck() != Neck::Lapels => {
            add(Dye::Cloth, &|r, _| {
                lifted(r, |c| (0.016 - c.at.z.abs()).min(front(c)).min(shown(c)), |_| 0.0015)
            });
        }
        Front::Zip => add(Dye::Button, &|r, _| {
            lifted(r, |c| (0.005 - c.at.z.abs()).min(front(c)).min(shown(c)), |_| 0.0015)
        }),
        _ => {}
    }
    if w.front() == Front::Buttons {
        // The lowest is at the hips, a jumpsuit's too.
        let last = if w.kind == Kind::Jumpsuit { m.hip - 0.02 } else { end + 0.05 };
        let n = (((start - last) / 0.088).round() as i32).clamp(1, 24);
        let first = start - 0.020;
        add(Dye::Button, &|r, l| {
            let mut b = Shell::default();
            for i in 0..n {
                let y = first - (first - last) * i as f32 / (n - 1).max(1) as f32;
                if let Some(c) = on_front(m, r, y, 0.0).filter(|c| l < 2 && shown(c) > 0.0) {
                    b.join(button(&c, 0.0065, 0.0050));
                }
            }
            b
        });
    }
    // A patch with a point at its lower edge, and its flap.
    let mut places = Vec::new();
    if w.pockets > 0 {
        let y = m.neck.y - 0.110 * tall;
        places.push((1.0f32, 0.053 * tall, y, 0.028 * tall));
        if w.pockets > 1 {
            places.push((-1.0, 0.053 * tall, y, 0.028 * tall));
        }
        if w.pockets > 3 {
            let y = (m.waist - 0.045 * tall).max(end + 0.10 * tall);
            places.extend([1.0, -1.0].map(|s| (s, 0.062 * tall, y, 0.036 * tall)));
        }
    }
    for (side, z, y, half) in places {
        // A left chest pocket is on the wearer's left: -z.
        let at = move |c: &Corner| (c.at.z + side * z, c.at.y - y);
        add(Dye::Cloth, &|r, _| {
            let patch = |c: &Corner| {
                let (u, v) = at(c);
                let low = v + half * 1.35 - (half - u.abs()).max(0.0) * 0.25;
                (half - u.abs()).min(low).min(half * 0.9 - v).min(front(c)).min(shown(c))
            };
            lifted(r, patch, |_| 0.0022)
        });
        add(Dye::Cloth, &|r, _| {
            let flap = |c: &Corner| {
                let (u, v) = at(c);
                let low = v - half * 0.42 + (half - u.abs()).max(0.0) * 0.30;
                (half * 1.06 - u.abs()).min(low).min(half * 0.98 - v).min(front(c)).min(shown(c))
            };
            lifted(r, flap, |_| 0.0055)
        });
        add(Dye::Button, &|r, l| {
            let c = on_front(m, r, y + half * 0.32, -side * z).filter(|c| l < 2 && shown(c) > 0.0);
            c.map_or(Shell::default(), |c| button(&c, 0.0055, 0.0095))
        });
    }
    if w.cuffs() > 0.0 && w.arms > 0.1 {
        add(Dye::Cloth, &|r, _| {
            let cuff = |c: &Corner| {
                let (along, all) = m.down_arm(c.at);
                if m.arm_share(c) < 0.5 {
                    -1.0
                } else {
                    (w.cuffs() - (w.arms * all + 0.004 - along)).min(shown(c))
                }
            };
            lifted(r, cuff, |_| 0.0025)
        });
    }
    match w.neck() {
        Neck::Collar => add(Dye::Cloth, &|_, l| collar(s, l)),
        Neck::Lapels => add(Dye::Cloth, &|r, _| lapels(s, r)),
        Neck::Hood => add(Dye::Cloth, &|_, l| hood(s, l)),
        _ => {}
    }
    out
}

type Add<'a> = dyn FnMut(Dye, &dyn Fn(&Shell, usize) -> Shell) + 'a;

/// Metres inside the panels of a suit: down the sides of the trunk and the
/// legs, and along the arms.
fn panel(s: &Sewn, c: &Corner) -> f32 {
    let (m, t, p) = (s.map, s.map.tall, c.at);
    let v = m.off_arm(p);
    if m.arm_share(c) > 0.5 && m.along_arm(p) > ARMHOLE {
        return v.y - 0.004 * t;
    }
    // How far from the middle the line runs, by height: down the outside
    // of the legs, in to the waist and out to the shoulders.
    let leg = m.middle(Vec3::new(p.x, p.y.min(m.crotch - 0.001), 1.0), true).0.z + 0.010 * t;
    let line = [
        (m.crotch, 0.0),
        (m.hip, 0.066 * t),
        (m.waist, 0.042 * t),
        (m.chest.y, 0.056 * t),
        (m.neck.y, 0.080 * t),
    ];
    let k = line.windows(2).find(|w| p.y < w[1].0).unwrap_or(&line[line.len() - 2..]);
    let u = soft((p.y - k[0].0) / (k[1].0 - k[0].0));
    let from = if k[0].0 == m.crotch { leg } else { k[0].1 };
    p.z.abs() - (from + (k[1].1 - from) * u)
}

/// Raised lines along the seams, from finer triangles than the cloth has.
fn seams(s: &Sewn, raw: &Shell) -> Shell {
    let mut r = raw.clone();
    for near in [0.030, 0.012] {
        r.faces.retain(|f| f.iter().any(|i| seam(s, &r.corners[*i as usize]) > -near));
        r.finer();
    }
    r.tidy();
    lifted(&r, |c| seam(s, c), |_| 0.0018)
}

/// Metres inside the seams of a suit.
fn seam(s: &Sewn, c: &Corner) -> f32 {
    let (m, t, p) = (s.map, s.map.tall, c.at);
    let half = 0.0022;
    let shown = 0.006 - s.over.iter().map(|o| m.inside(o, c)).fold(-1.0, f32::max);
    let on = |d: f32| half - d.abs();
    let edge = on(panel(s, c) * 0.9);
    let arm = m.arm_share(c) > 0.5;
    let most = if arm {
        edge.max(on(m.along_arm(p) - ARMHOLE))
    } else {
        let knee = (m.crotch + m.foot) * 0.52;
        // Over the chest, round the waist, and two at each knee in front.
        let yoke = on(p.y - m.neck.y + 0.070 * t + 0.35 * p.z.abs());
        let waist = on(p.y - m.waist - 0.004 * t);
        let front = p.x - m.middle(p, true).0.x;
        let round = |y: f32| on(p.y - y - 0.12 * front).min(front);
        edge.max(yoke).max(waist).max(round(knee + 0.036 * t)).max(round(knee - 0.030 * t))
    };
    most.min(shown)
}

/// Slanted openings in front, patches behind and on the thighs.
fn trouser_pockets(s: &Sewn, add: &mut Add) {
    let (m, t) = (s.map, s.map.tall);
    let shown = |c: &Corner| 0.006 - s.over.iter().map(|o| m.inside(o, c)).fold(-1.0, f32::max);
    add(Dye::Cloth, &|r, _| {
        let welt = |c: &Corner| {
            // From near the belt down and out to the side.
            let (u, v) = (c.at.z.abs() - 0.055 * t, m.waist - 0.012 * t - c.at.y);
            let off = (u * 0.92 - v * 0.38).abs();
            (0.0045 - off)
                .min(v.min(0.085 * t - v) * 0.5)
                .min(c.at.x - m.neck.x - 0.01)
                .min(shown(c))
        };
        lifted(r, welt, |_| 0.0025)
    });
    let mut patch = |half: f32, at: &dyn Fn(&Corner) -> (f32, f32, f32)| {
        add(Dye::Cloth, &|r, _| {
            let inside = |c: &Corner| {
                let (u, v, side) = at(c);
                (half - u.abs())
                    .min(v + half * 1.2 - (half - u.abs()).max(0.0) * 0.2)
                    .min(half - v)
                    .min(side)
                    .min(shown(c))
            };
            lifted(r, inside, |_| 0.0025)
        });
        add(Dye::Cloth, &|r, _| {
            let flap = |c: &Corner| {
                let (u, v, side) = at(c);
                (half * 1.06 - u.abs())
                    .min(v - half * 0.45)
                    .min(half * 1.05 - v)
                    .min(side)
                    .min(shown(c))
            };
            lifted(r, flap, |_| 0.0055)
        });
    };
    if s.w.pockets > 3 {
        patch(0.032 * t, &|c| {
            (c.at.z.abs() - 0.048 * t, c.at.y - m.hip - 0.012 * t, m.neck.x - c.at.x)
        });
    }
    if s.w.pockets > 5 {
        let y = (m.crotch * 0.62) + m.foot * 0.38;
        patch(0.040 * t, &|c| {
            let (mid, _) = m.middle(c.at, true);
            (c.at.x - mid.x, c.at.y - y, (c.at.z - mid.z) * c.at.z.signum() - 0.02)
        });
    }
}

/// The cloth of the same piece with another neckline, closed in front.
fn plain(s: &Sewn, neck: Neck, off: f32, level: usize) -> Shell {
    let mut w = s.w.clone();
    w.neck = Some(neck);
    w.front = Some(Front::Plain);
    w.creases = 0.0;
    w.loose = Some(w.loose() + off);
    // No tail.
    w.low = Some(-0.05);
    sew(s.f, s.all, s.map, &w, s.over, s.gap + 0.002, level)
}

/// A shirt's collar: stands round the neck and folds over, longest at its
/// two points.
fn collar(s: &Sewn, level: usize) -> Shell {
    let (m, t) = (s.map, s.map.tall);
    let raw = plain(s, Neck::High, 0.004, level);
    let under = |c: &Corner| m.neckline(Neck::High, c.at) - c.at.y;
    let ahead = |p: Vec3| soft((p.x - m.neck.x) / (0.03 * t));
    // Metres down from the top of it to its lower edge.
    let deep = |p: Vec3| {
        let z = p.z.abs();
        let point = 0.030 * (1.0 - ((z - 0.030 * t) / (0.026 * t)).abs()).max(0.0);
        (0.030 + point * ahead(p)) * t
    };
    let open = |p: Vec3, down: f32| {
        // The notch between the points.
        (p.z.abs() - 0.0015 * t - 0.42 * (down - 0.002 * t).max(0.0)) + (1.0 - ahead(p)) * 0.2
    };
    let shown = |c: &Corner| 0.006 - s.over.iter().map(|o| m.inside(o, c)).fold(-1.0, f32::max);
    lifted(
        &raw,
        |c| {
            if m.arm_share(c) > 0.6 {
                return -1.0;
            }
            let u = under(c);
            (deep(c.at) - u).min(open(c.at, u)).min(shown(c))
        },
        |c| 0.003 + 0.005 * soft(under(c) / deep(c.at)),
    )
}

/// The turned back edges of a jacket, and its collar behind the neck.
fn lapels(s: &Sewn, raw: &Shell) -> Shell {
    let (m, w, t) = (s.map, s.w, s.map.tall);
    let start = m.neck.y - LAPEL * t;
    let shown = |c: &Corner| 0.006 - s.over.iter().map(|o| m.inside(o, c)).fold(-1.0, f32::max);
    lifted(
        raw,
        |c| {
            if m.arm_share(c) > 0.5 {
                return -1.0;
            }
            let p = c.at;
            // From the edge of the cloth outward.
            let edge = ((m.neckline(Neck::Lapels, p) - p.y) * 0.27).min(m.opening(w, p));
            let up = (p.y - start) / (m.neck.y - start);
            let ahead = soft((p.x - m.neck.x) / (0.02 * t) + 0.5);
            // Widest just under a notch; above it the collar.
            let lapel = if up < 0.74 {
                0.046 * t * soft(up / 0.74 * 0.8 + 0.12) + 0.001
            } else {
                0.046 * t * (0.60 + ((up - 0.78).abs() / 0.05).min(1.0) * 0.12)
            };
            let behind = 0.034 * t - (m.neckline(Neck::Lapels, p) - p.y) * 0.8;
            let ahead_in = (lapel - edge).min(p.y - start + 0.01);
            (behind + (ahead_in - behind) * ahead).min(shown(c))
        },
        |c| 0.0045 + 0.004 * soft((c.at.y - start) / 0.15),
    )
}

/// A hood that lies on the back, and its edge round the neck.
fn hood(s: &Sewn, level: usize) -> Shell {
    let (m, t) = (s.map, s.map.tall);
    let mut raw = plain(s, Neck::High, 0.004, level);
    let back = |p: Vec3| soft((m.neck.x + 0.03 * t - p.x) / (0.07 * t));
    let under = |p: Vec3| m.neckline(Neck::High, p) - p.y;
    let deep = |p: Vec3| {
        let z = (p.z / (0.085 * t)).abs().min(1.0);
        (0.036 + 0.105 * (1.0 - z * z) * back(p)) * t
    };
    let shown = |c: &Corner| 0.006 - s.over.iter().map(|o| m.inside(o, c)).fold(-1.0, f32::max);
    raw.cut(|c| {
        if m.arm_share(c) > 0.6 {
            -1.0
        } else {
            // Its two sides part in front.
            let open = c.at.z.abs() - 0.010 - 0.5 * under(c.at) + (m.neck.x + 0.03 * t - c.at.x).max(0.0) * 4.0;
            (deep(c.at) - under(c.at)).min(shown(c)).min(open)
        }
    });
    for c in &mut raw.corners {
        let (u, d) = (under(c.at), deep(c.at));
        let k = (u / d).clamp(0.0, 1.0);
        // A roll round the neck, full behind.
        let round = (std::f32::consts::PI * (0.12 + 0.88 * k)).sin().max(0.0).sqrt();
        c.at += c.normal * (0.004 + (0.010 + 0.034 * back(c.at)) * round);
    }
    raw.even(4, 0.5);
    raw.normals();
    raw.hem(0.004, 0.012);
    raw
}

/// The foremost place of the cloth at a height, with the cloth's weights.
fn on_front(m: &Map, s: &Shell, y: f32, z: f32) -> Option<Corner> {
    let mut best: Option<Corner> = None;
    for f in &s.faces {
        let c = f.map(|i| &s.corners[i as usize]);
        let q = c.map(|c| glam::Vec2::new(c.at.z - z, c.at.y - y));
        if q.iter().all(|q| q.x > 0.0) || q.iter().all(|q| q.x < 0.0) || q.iter().all(|q| q.y > 0.0) || q.iter().all(|q| q.y < 0.0) {
            continue;
        }
        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
        if area.abs() < 1e-10 {
            continue;
        }
        let a = (-q[0]).perp_dot(q[2] - q[0]) / area;
        let b = (q[1] - q[0]).perp_dot(-q[0]) / area;
        if a < 0.0 || b < 0.0 || a + b > 1.0 {
            continue;
        }
        let one = Corner::between(c[0], c[1], a / (a + 1.0 - a - b).max(1e-6));
        let at = Corner::between(&one, c[2], b);
        if m.arm_share(&at) < 0.3 && at.normal.x > 0.2 && best.is_none_or(|o| at.at.x > o.at.x) {
            best = Some(at);
        }
    }
    best
}

/// A small dome on the cloth.
pub fn button(c: &Corner, r: f32, up: f32) -> Shell {
    const N: usize = 10;
    let n = c.normal;
    let x = n.cross(Vec3::Y).normalize_or(Vec3::Z);
    let y = x.cross(n);
    let mut s = Shell::default();
    for (k, h) in [(1.0, -0.004), (1.0, up * 0.8), (0.75, up)] {
        for i in 0..N {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            let mut q = *c;
            q.at += (x * a.cos() + y * a.sin()) * (r * k) + n * h;
            s.corners.push(q);
        }
    }
    let mut top = *c;
    top.at += n * up;
    s.corners.push(top);
    let id = |r: usize, i: usize| (r * N + i % N) as u32;
    for i in 0..N {
        for r in 0..2 {
            s.faces.extend([
                [id(r, i), id(r, i + 1), id(r + 1, i + 1)],
                [id(r, i), id(r + 1, i + 1), id(r + 1, i)],
            ]);
        }
        s.faces.push([id(2, i), id(2, i + 1), 3 * N as u32]);
    }
    s.normals();
    if s.corners.last().is_some_and(|c| c.normal.dot(n) < 0.0) {
        s.faces.iter_mut().for_each(|f| f.swap(1, 2));
        s.normals();
    }
    s
}
