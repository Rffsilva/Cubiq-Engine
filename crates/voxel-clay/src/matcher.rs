//! Copies a real model into Clay. Pieces that are a plain shape are
//! written as one; the rest as exact faces, as few as will do.

use std::collections::HashMap;
use std::fmt::Write;

use glam::{Affine3A, Mat3, Vec2, Vec3};

use crate::compare::as_skin;
use crate::mesh::{Mesh, fewer};
use crate::original::{Original, weld};
use crate::shape::{Shape, hull, hull_shape};
use crate::skin::Skin;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// How far the copy may be off, as a share of the size.
    pub off: f32,
    /// At most this many exact faces.
    pub faces: usize,
    /// Try plain shapes first.
    pub shapes: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            off: 0.0025,
            faces: 6000,
            shapes: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Copy {
    pub text: String,
    /// Pieces the original came apart in, and how many became plain shapes.
    pub pieces: usize,
    pub shapes: usize,
    /// Share of the surface that plain shapes cover.
    pub share: f32,
    pub faces: usize,
}

struct Piece {
    faces: Vec<usize>,
    part: u32,
    area: f32,
}

fn pieces(m: &Mesh, at: &[Vec3], tri: &[[u32; 3]]) -> Vec<Piece> {
    let mut root: Vec<u32> = (0..at.len() as u32).collect();
    fn find(r: &mut [u32], mut i: u32) -> u32 {
        while r[i as usize] != i {
            r[i as usize] = r[r[i as usize] as usize];
            i = r[i as usize];
        }
        i
    }
    for t in tri {
        for k in 1..3 {
            let (a, b) = (find(&mut root, t[0]), find(&mut root, t[k]));
            if a != b {
                root[b as usize] = a;
            }
        }
    }
    let mut ids: HashMap<(u32, u32), usize> = HashMap::new();
    let mut out: Vec<Piece> = Vec::new();
    for (i, t) in tri.iter().enumerate() {
        let k = (find(&mut root, t[0]), m.part[i]);
        let id = *ids.entry(k).or_insert_with(|| {
            out.push(Piece {
                faces: vec![],
                part: m.part[i],
                area: 0.0,
            });
            out.len() - 1
        });
        out[id].faces.push(i);
        out[id].area += m.normal(i).length() * 0.5;
    }
    out
}

/// A plain shape for a piece: how it is written, and the shape in place.
struct Fit {
    text: String,
    back: Affine3A,
    shape: Shape,
}

fn n3(v: Vec3) -> String {
    format!("{},{},{}", num(v.x), num(v.y), num(v.z))
}

fn num(v: f32) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { "0".into() } else { s.into() }
}

/// `turn=` for a rotation: the reverse of `lang::turn`.
fn turned(m: Mat3) -> Vec3 {
    // m = Ry(-t) Rz(-b) Rx(l)
    let b = (-m.x_axis.y.clamp(-1.0, 1.0)).asin();
    let t = m.x_axis.z.atan2(m.x_axis.x);
    let l = (-m.z_axis.y).atan2(m.y_axis.y);
    Vec3::new(b, l, t) * (180.0 / std::f32::consts::PI)
}

fn axes(pts: &[Vec3], normals: &[(Vec3, f32)]) -> Vec<Mat3> {
    // Straight up first, then along the biggest flat side.
    let mut out = vec![Mat3::IDENTITY];
    let gather = |not: Option<Vec3>| -> Option<Vec3> {
        let mut best = (0.0, None);
        for (n, _) in normals.iter().take(60) {
            if not.is_some_and(|m| m.dot(*n).abs() > 0.08) {
                continue;
            }
            let w: f32 = normals.iter().filter(|(m, _)| m.dot(*n).abs() > 0.996).map(|m| m.1).sum();
            if w > best.0 {
                best = (w, Some(*n));
            }
        }
        best.1
    };
    if let Some(a) = gather(None) {
        let b = gather(Some(a)).unwrap_or(a.any_orthonormal_vector());
        let c = a.cross(b).normalize_or(Vec3::Z);
        let b = c.cross(a).normalize_or(Vec3::Y);
        // Keep each axis near the one it stands for.
        let mut set = [a, b, c];
        let mut cols = [Vec3::X, Vec3::Y, Vec3::Z];
        for col in &mut cols {
            let k = (0..3)
                .filter(|k| set[*k] != Vec3::ZERO)
                .max_by(|i, j| set[*i].dot(*col).abs().total_cmp(&set[*j].dot(*col).abs()))
                .unwrap_or(0);
            let v = set[k];
            set[k] = Vec3::ZERO;
            *col = if v.dot(*col) < 0.0 { -v } else { v };
        }
        let mut m = Mat3::from_cols(cols[0], cols[1], cols[2]);
        if m.determinant() < 0.0 {
            m.z_axis = -m.z_axis;
        }
        out.push(m);
    }
    // The long way of the points.
    let mid = pts.iter().sum::<Vec3>() / pts.len() as f32;
    let far = pts
        .iter()
        .map(|p| *p - mid)
        .max_by(|a, b| a.length().total_cmp(&b.length()))
        .unwrap_or(Vec3::Y);
    let mut v = far.normalize_or(Vec3::Y);
    for _ in 0..12 {
        v = pts.iter().map(|p| (*p - mid) * (*p - mid).dot(v)).sum::<Vec3>().normalize_or(v);
    }
    let v = if v.y < 0.0 { -v } else { v };
    out.push(Mat3::from_quat(crate::lang::aim(v)));
    out
}

fn fit(m: &Mesh, p: &Piece, at: &[Vec3], tri: &[[u32; 3]], size: f32, off: f32) -> Option<Fit> {
    let mut ids: Vec<u32> = p.faces.iter().flat_map(|f| tri[*f]).collect();
    ids.sort_unstable();
    ids.dedup();
    let pts: Vec<Vec3> = ids.iter().map(|i| at[*i as usize]).collect();
    if pts.len() < 4 || pts.len() > 6000 {
        return None;
    }
    let mut normals: Vec<(Vec3, f32)> = p
        .faces
        .iter()
        .map(|f| {
            let n = m.normal(*f);
            (n.normalize_or_zero(), n.length())
        })
        .collect();
    normals.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Where the piece's surface is: middles of faces and of their sides.
    let mut feel: Vec<(Vec3, f32)> = Vec::new();
    for f in &p.faces {
        let c = tri[*f].map(|i| at[i as usize]);
        let w = m.normal(*f).length();
        feel.push(((c[0] + c[1] + c[2]) / 3.0, w));
        for k in 0..3 {
            feel.push(((c[k] + c[(k + 1) % 3]) * 0.5, w * 0.3));
            feel.push((c[k], w * 0.2));
        }
    }
    let step = feel.len().div_ceil(500);
    let feel: Vec<_> = feel.into_iter().step_by(step).collect();
    let whole: f32 = feel.iter().map(|f| f.1).sum::<f32>().max(1e-20);
    let (lo, hi) = pts.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let own = (hi - lo).max_element();
    let lim = (off * size * 1.6).min(own * 0.035);
    // Signed volume of the piece, to tell a full shape from an open one.
    let mid = (lo + hi) * 0.5;
    let volume: f32 = p
        .faces
        .iter()
        .map(|f| {
            let c = tri[*f].map(|i| at[i as usize] - mid);
            c[0].dot(c[1].cross(c[2])) / 6.0
        })
        .sum::<f32>()
        .abs();
    // `skin` is the shape's surface: a ring is not a disc, and a tray without
    // a bottom is not a box.
    let good = |s: &Shape, back: &Affine3A, vol: f32, skin: f32| -> bool {
        if (vol / volume.max(1e-20)).ln().abs() > 0.16 || (skin / p.area.max(1e-20)).ln().abs() > 0.22 {
            return false;
        }
        let mut sum = 0.0;
        for (q, w) in &feel {
            let d = s.distance(back.transform_point3(*q)).abs();
            if d > lim * 3.0 {
                return false;
            }
            sum += d * w;
        }
        sum / whole < lim
    };
    let pi = std::f32::consts::PI;
    for turn in axes(&pts, &normals) {
        let local: Vec<Vec3> = pts.iter().map(|p| turn.transpose() * *p).collect();
        let (a, b) = local.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let (mid, h) = ((a + b) * 0.5, (b - a) * 0.5);
        if h.min_element() < size * 2e-5 {
            continue;
        }
        let at0 = turn * mid;
        let frame = Affine3A::from_mat3_translation(turn, at0);
        let back = frame.inverse();
        let t = turned(turn);
        let place = if t.length() < 0.05 {
            format!("at={}", n3(at0))
        } else {
            format!("at={} turn={}", n3(at0), n3(t))
        };
        // A box, or one with a smaller top.
        let top = |up: bool| {
            let v: Vec<Vec3> = local
                .iter()
                .filter(|p| if up { p.y > b.y - h.y * 0.02 } else { p.y < a.y + h.y * 0.02 })
                .copied()
                .collect();
            let (a, b) = v.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            (b - a) * 0.5
        };
        let (tu, td) = (top(true), top(false));
        if td.x > 1e-9 && td.z > 1e-9 {
            let r = Vec2::new(tu.x / td.x, tu.z / td.z);
            let r = Vec2::new(
                if (r.x - 1.0).abs() < 0.01 { 1.0 } else { r.x },
                if (r.y - 1.0).abs() < 0.01 { 1.0 } else { r.y },
            );
            if r.x <= 4.0 && r.y <= 4.0 {
                let hh = Vec3::new(td.x, h.y, td.z);
                let s = Shape::Box { h: hh, round: 0.0, top: r };
                let vol = 8.0 * hh.x * hh.y * hh.z * (2.0 + r.x + r.y + 2.0 * r.x * r.y) / 6.0;
                let (x, z) = (hh.x * r.x, hh.z * r.y);
                let skin = 4.0 * (hh.x * hh.z + x * z)
                    + 2.0 * (hh.x + x) * (2.0 * h.y).hypot(hh.z - z)
                    + 2.0 * (hh.z + z) * (2.0 * h.y).hypot(hh.x - x);
                if good(&s, &back, vol, skin) {
                    let tops = if r == Vec2::ONE {
                        String::new()
                    } else {
                        format!(" top={},{}", num(r.x), num(r.y))
                    };
                    return Some(Fit {
                        text: format!("box size={}{tops} {place}", n3(hh * 2.0)),
                        back,
                        shape: s,
                    });
                }
            }
        }
        let s = Shape::Ball { r: h };
        let k = 1.6075;
        let (x, y, z) = (h.x.powf(k), h.y.powf(k), h.z.powf(k));
        let skin = 4.0 * pi * ((x * y + y * z + z * x) / 3.0).powf(1.0 / k);
        if good(&s, &back, 4.0 / 3.0 * pi * h.x * h.y * h.z, skin) {
            return Some(Fit {
                text: format!("ball size={} {place}", n3(h * 2.0)),
                back,
                shape: s,
            });
        }
        // Turned around an axis: radius by height.
        for k in 0..3 {
            let (u, w) = ((k + 1) % 3, (k + 2) % 3);
            if (h[u] - h[w]).abs() > 0.06 * h[u].max(h[w]) {
                continue;
            }
            let mut prof: Vec<(f32, f32)> = local
                .iter()
                .map(|p| (p[k] - mid[k], Vec2::new(p[u] - mid[u], p[w] - mid[w]).length()))
                .collect();
            prof.sort_by(|a, b| a.0.total_cmp(&b.0));
            // One radius at each height, or it is not turned (or hollow).
            let mut rows: Vec<(f32, f32, f32)> = Vec::new();
            for (y, r) in &prof {
                match rows.last_mut() {
                    Some(l) if (y - l.0).abs() < h[k] * 0.02 => {
                        l.1 = l.1.max(*r);
                        l.2 = l.2.min(if *r < h[u] * 0.02 { f32::MAX } else { *r });
                    }
                    _ => rows.push((*y, *r, if *r < h[u] * 0.02 { f32::MAX } else { *r })),
                }
            }
            if rows.len() < 2 || rows.len() > 24 || rows.iter().any(|r| r.2 < r.1 * 0.93 && r.2 < f32::MAX) {
                continue;
            }
            let up = turn * [Vec3::X, Vec3::Y, Vec3::Z][k];
            let q = Mat3::from_quat(crate::lang::aim(up));
            let f2 = Affine3A::from_mat3_translation(q, at0);
            let b2 = f2.inverse();
            // Sides are flat between corners: the middle way is nearest.
            let line: Vec<Vec2> = rows.iter().map(|r| Vec2::new(r.1 * 0.985, r.0)).collect();
            let vol: f32 = line
                .windows(2)
                .map(|s| pi / 3.0 * (s[1].y - s[0].y) * (s[0].x * s[0].x + s[0].x * s[1].x + s[1].x * s[1].x))
                .sum();
            let (first, last) = (line[0].x, line[line.len() - 1].x);
            let skin: f32 = pi * (first * first + last * last)
                + line
                    .windows(2)
                    .map(|s| pi * (s[0].x + s[1].x) * (s[1] - s[0]).length())
                    .sum::<f32>();
            let aim = if up.dot(Vec3::Y) > 0.9999 {
                String::new()
            } else {
                format!(" aim={}", n3(up))
            };
            if line.len() == 2 {
                let (r0, r1, hh) = (line[0].x, line[1].x, line[1].y - line[0].y);
                let f3 = f2 * Affine3A::from_translation(Vec3::Y * line[0].y);
                let s = Shape::Cyl { r0, r1, h: hh, round: 0.0 };
                if good(&s, &f3.inverse(), vol, skin) {
                    let r = if (r0 - r1).abs() < r0.max(r1) * 0.01 {
                        num(r0)
                    } else {
                        format!("{},{}", num(r0), num(r1))
                    };
                    return Some(Fit {
                        text: format!("cyl r={r} height={} at={}{aim}", num(hh), n3(at0)),
                        back: f3.inverse(),
                        shape: s,
                    });
                }
                continue;
            }
            let mut closed = line.clone();
            if closed[0].x > 1e-6 {
                closed.insert(0, Vec2::new(0.0, closed[0].y));
            }
            if closed[closed.len() - 1].x > 1e-6 {
                closed.push(Vec2::new(0.0, closed[closed.len() - 1].y));
            }
            let s = Shape::Lathe { line: closed };
            if good(&s, &b2, vol, skin) {
                let p: Vec<String> = line.iter().map(|p| format!("{},{}", num(p.x), num(p.y))).collect();
                return Some(Fit {
                    text: format!("lathe {} at={}{aim}", p.join(" "), n3(at0)),
                    back: b2,
                    shape: s,
                });
            }
        }
    }
    // Any solid without hollows.
    if pts.len() <= 300 {
        let faces = hull(&pts)?;
        let mut used: Vec<usize> = faces.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        if used.len() <= 40 {
            let hp: Vec<Vec3> = used.iter().map(|i| pts[*i]).collect();
            let vol: f32 = faces
                .iter()
                .map(|f| {
                    let c = f.map(|i| pts[i] - mid);
                    c[0].dot(c[1].cross(c[2])) / 6.0
                })
                .sum::<f32>()
                .abs();
            let skin: f32 = faces
                .iter()
                .map(|f| {
                    let c = f.map(|i| pts[i]);
                    (c[1] - c[0]).cross(c[2] - c[0]).length() * 0.5
                })
                .sum();
            let s = hull_shape(hp.clone(), 0.0)?;
            if good(&s, &Affine3A::IDENTITY, vol, skin) {
                let t: Vec<String> = hp.iter().map(|p| n3(*p)).collect();
                return Some(Fit {
                    text: format!("hull {}", t.join(" ")),
                    back: Affine3A::IDENTITY,
                    shape: s,
                });
            }
        }
    }
    None
}

struct Palette {
    names: HashMap<[u8; 3], String>,
    lines: String,
}

impl Palette {
    fn name(&mut self, c: Vec3) -> String {
        let q = (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 / 6.0).round() * 6.0;
        let k = q.min(Vec3::splat(255.0)).to_array().map(|v| v as u8);
        let n = self.names.len() + 1;
        self.names
            .entry(k)
            .or_insert_with(|| {
                let _ = writeln!(self.lines, "color c{n} #{:02x}{:02x}{:02x}", k[0], k[1], k[2]);
                format!("c{n}")
            })
            .clone()
    }
}

/// Writes exact faces as a `skin` line.
#[allow(clippy::too_many_arguments)]
fn skin_line(
    out: &mut String,
    m: &Mesh,
    look: &Skin,
    at: &[Vec3],
    tri: &[[u32; 3]],
    faces: &[usize],
    want: usize,
    off: f32,
    size: f32,
) -> usize {
    // Renumbered to this piece.
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut pts = Vec::new();
    let t: Vec<[u32; 3]> = faces
        .iter()
        .map(|f| {
            tri[*f].map(|i| {
                *map.entry(i).or_insert_with(|| {
                    pts.push(at[i as usize]);
                    pts.len() as u32 - 1
                })
            })
        })
        .collect();
    let t: Vec<[u32; 3]> = t.into_iter().filter(|f| f[0] != f[1] && f[1] != f[2] && f[2] != f[0]).collect();
    let tint: Vec<Vec3> = faces
        .iter()
        .map(|f| m.faces[*f].iter().map(|i| m.paint[*i as usize].rgb).sum::<Vec3>() / 3.0)
        .collect();
    let border = |a: usize, b: usize| {
        let d = (tint.get(a).copied().unwrap_or_default() - tint.get(b).copied().unwrap_or_default())
            .abs()
            .max_element();
        if d > 0.05 { (d * 1.2).min(1.0) } else { 0.0 }
    };
    let (p, f, _) = fewer(&pts, &t, &border, want, off * size);
    if f.is_empty() {
        return 0;
    }
    // Faces that were left alone keep their own colours: looked up by place,
    // two faces lying on each other would get mixed up.
    let same = |v: Vec3| v.to_array().map(f32::to_bits);
    let mut own: HashMap<([u32; 3], [[u32; 3]; 3]), Vec3> = HashMap::new();
    for f in faces {
        let c = tri[*f].map(|i| same(at[i as usize]));
        let mut all = c;
        all.sort_unstable();
        for (corner, i) in c.into_iter().zip(m.faces[*f]) {
            own.entry((corner, all)).or_insert(m.paint[i as usize].rgb);
        }
    }
    let unit = size / 6000.0;
    let mut cols: Vec<[u8; 3]> = Vec::new();
    let mut ids: HashMap<[u8; 3], usize> = HashMap::new();
    let mut ft = String::new();
    let mut last = usize::MAX;
    for t in &f {
        let c = t.map(|i| p[i as usize]);
        let mid = (c[0] + c[1] + c[2]) / 3.0;
        // Felt from just outside, so what lies behind stays out too.
        let lift = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero() * size * 3e-4;
        let mut all = c.map(same);
        all.sort_unstable();
        for (k, i) in t.iter().enumerate() {
            // A little inside the face, so its neighbour's colour stays out.
            let col = match own.get(&(same(c[k]), all)) {
                Some(c) => c.to_array(),
                None => look.colour(c[k].lerp(mid, 0.18) + lift),
            };
            let q = col.map(|v| ((v * 255.0 / 5.0).round() * 5.0).clamp(0.0, 255.0) as u8);
            let id = *ids.entry(q).or_insert_with(|| {
                cols.push(q);
                cols.len() - 1
            });
            if !ft.is_empty() {
                ft.push(',');
            }
            let _ = write!(ft, "{i}");
            if id != last {
                let _ = write!(ft, ":{id}");
                last = id;
            }
        }
    }
    let vt: Vec<String> = p
        .iter()
        .map(|p| {
            let q = (*p / unit).round();
            format!("{},{},{}", q.x as i32, q.y as i32, q.z as i32)
        })
        .collect();
    let ct: Vec<String> = cols.iter().map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect();
    let _ = writeln!(
        out,
        "  skin unit={unit:.7} half={:.6} v={} c={} f={ft}",
        size * 0.0008,
        vt.join(","),
        ct.join(",")
    );
    f.len()
}

fn clean(name: &str, seen: &mut HashMap<String, usize>) -> String {
    let mut s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').chars().take(28).collect::<String>();
    let s = if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("p{s}")
    } else {
        s
    };
    let n = seen.entry(s.clone()).or_default();
    *n += 1;
    if *n > 1 { format!("{s}_{n}") } else { s }
}

pub fn copy(o: &Original, name: &str, opt: Options) -> Copy {
    let m = &o.mesh;
    let (at, tri) = weld(m);
    let (lo, hi) = m.bounds();
    let size = (hi - lo).max_element().max(1e-9);
    let look = as_skin(m);
    let all = pieces(m, &at, &tri);
    let area: f32 = all.iter().map(|p| p.area).sum::<f32>().max(1e-20);
    let fits: Vec<Option<(Fit, Vec3)>> = crate::mesh::spread(all.iter().collect(), |p: &Piece| {
        if !opt.shapes || all.len() > 1500 {
            return None;
        }
        // One colour, or it is no plain shape.
        let (mut sum, mut w) = (Vec3::ZERO, 0.0);
        for f in &p.faces {
            let a = m.normal(*f).length();
            sum += m.faces[*f].iter().map(|i| m.paint[*i as usize].rgb).sum::<Vec3>() / 3.0 * a;
            w += a;
        }
        let c = sum / w.max(1e-20);
        let off: f32 = p
            .faces
            .iter()
            .map(|f| {
                (m.faces[*f].iter().map(|i| m.paint[*i as usize].rgb).sum::<Vec3>() / 3.0 - c)
                    .abs()
                    .max_element()
                    * m.normal(*f).length()
            })
            .sum::<f32>()
            / w.max(1e-20);
        if off > 0.06 {
            return None;
        }
        fit(m, p, &at, &tri, size, opt.off).map(|f| (f, c))
    });
    let mut pal = Palette {
        names: HashMap::new(),
        lines: String::new(),
    };
    let mut by_part: std::collections::BTreeMap<u32, (String, Vec<usize>)> = Default::default();
    let mut out = Copy {
        pieces: all.len(),
        ..Default::default()
    };
    let mut covered = 0.0;
    for (p, f) in all.iter().zip(&fits) {
        let e = by_part.entry(p.part).or_default();
        match f {
            Some((f, c)) => {
                let _ = writeln!(e.0, "  {} color={}", f.text, pal.name(*c));
                let _ = (&f.back, &f.shape);
                out.shapes += 1;
                covered += p.area;
            }
            None => e.1.extend(&p.faces),
        }
    }
    let rest = (area - covered).max(1e-20);
    let mut seen = HashMap::new();
    let mut body = String::new();
    for (part, (shapes, faces)) in &by_part {
        let label = o.names.get(*part as usize).map_or("piece", |s| s.as_str());
        let _ = writeln!(body, "part {}", clean(label, &mut seen));
        body.push_str(shapes);
        if !faces.is_empty() {
            let a: f32 = faces.iter().map(|f| m.normal(*f).length() * 0.5).sum();
            // Faces go where there is surface, but small parts keep some.
            let want = ((opt.faces as f32) * (a / rest).powf(0.7)).max(24.0) as usize;
            out.faces += skin_line(&mut body, m, &look, &at, &tri, faces, want, opt.off, size);
        }
    }
    out.share = covered / area;
    out.text = format!("model {}\n{}{body}", clean(name, &mut HashMap::new()), pal.lines);
    out
}
