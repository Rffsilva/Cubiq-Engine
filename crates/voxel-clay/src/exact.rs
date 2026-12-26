//! Shapes whose faces are known are meshed by those faces and not by a
//! grid: blades, sails, fins and panes keep clean edges however thin.

use std::collections::HashMap;

use glam::{Mat3, Vec2, Vec3};

use crate::field::{Field, Group};
use crate::model::{Item, Op};
use crate::shape::{Shape, hull};

pub type Faces = (Vec<Vec3>, Vec<[u32; 3]>);

/// The shape's own faces where it stands in the model.
pub fn faces(it: &Item) -> Option<Faces> {
    if it.hollow > 0.0 {
        return None;
    }
    let (mut at, mut tri) = match &it.shape {
        Shape::Loft { form, .. } => {
            if !form.skin.closed {
                return None;
            }
            let s = &form.skin;
            (s.points.clone(), s.faces.iter().map(|f| f.map(|c| c.0)).collect())
        }
        Shape::Skin(s) if s.picture.is_some() => (s.points.clone(), s.faces.iter().map(|f| f.map(|c| c.0)).collect()),
        Shape::Hull { points, round, .. } if *round <= 0.0 => {
            let f = hull(points)?;
            (points.clone(), f.into_iter().map(|t| t.map(|i| i as u32)).collect())
        }
        Shape::Box { h, round, top } if *round <= 0.0 => {
            let at: Vec<Vec3> = (0..8)
                .map(|i| {
                    let s = if i & 2 == 0 { Vec2::ONE } else { *top };
                    let way = |b: i32| if i & b == 0 { -1.0 } else { 1.0 };
                    Vec3::new(h.x * s.x * way(1), h.y * way(2), h.z * s.y * way(4))
                })
                .collect();
            if top.min_element() <= 0.0 {
                return None;
            }
            let quads = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
            (at, quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect())
        }
        Shape::Plate {
            line,
            half,
            bevel,
            curve,
            plane,
            mid,
            reach,
        } if *bevel <= 0.0 || inset(line, *bevel).is_some() => {
            let (flat, ears) = match inset(line, *bevel) {
                Some(inner) if *bevel > 0.0 => sheet(&inner)?,
                _ => sheet(line)?,
            };
            let n = flat.len() as u32;
            let mut at: Vec<Vec3> = flat.iter().map(|p| p.extend(-half)).collect();
            at.extend(flat.iter().map(|p| p.extend(*half)));
            let mut tri: Vec<[u32; 3]> = ears.iter().map(|t| t.map(|i| i + n)).collect();
            tri.extend(ears.iter().map(|t| [t[0], t[2], t[1]]));
            // Around the rim: straight up, or over a round edge below and above.
            let mut rows: Vec<u32> = vec![0];
            if *bevel > 0.0 {
                let out: Vec<Vec2> = inset(&flat, -*bevel)?;
                let steps = 5;
                for k in 1..steps * 2 {
                    let (up, k) = if k < steps { (-1.0, k) } else { (1.0, steps * 2 - 1 - k) };
                    let (s, c) = (k as f32 / (steps - 1) as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
                    if k == 0 {
                        continue;
                    }
                    rows.push(at.len() as u32);
                    at.extend(
                        flat.iter()
                            .zip(&out)
                            .map(|(p, q)| p.lerp(*q, s).extend(up * (half - bevel * (1.0 - c)))),
                    );
                }
            }
            rows.push(n);
            for r in rows.windows(2) {
                for i in 0..n {
                    let j = (i + 1) % n;
                    tri.extend([[r[0] + i, r[0] + j, r[1] + j], [r[0] + i, r[1] + j, r[1] + i]]);
                }
            }
            if *curve != 0.0 {
                let long = reach / 14.0;
                refine(&mut at, &mut tri, |_| long);
                for p in &mut at {
                    let u = ((p.x - mid) / reach.max(1e-6)).clamp(-1.2, 1.2);
                    p.z += curve * (1.0 - u * u);
                }
            }
            // The order of the two flat numbers may mirror it.
            let axes = Mat3::from_cols(plane.back(Vec2::X, 0.0), plane.back(Vec2::Y, 0.0), plane.back(Vec2::ZERO, 1.0));
            if axes.determinant() < 0.0 {
                tri.iter_mut().for_each(|t| t.swap(1, 2));
            }
            (at.into_iter().map(|p| axes * p).collect(), tri)
        }
        _ => return None,
    };
    for p in &mut at {
        *p = it.frame.transform_point3(*p);
    }
    if it.frame.matrix3.determinant() < 0.0 {
        tri.iter_mut().for_each(|t| t.swap(1, 2));
    }
    Some((at, tri))
}

/// An outline drawn in by `by` all around, or let out when it is below 0.
/// None where it would cross itself.
fn inset(line: &[Vec2], by: f32) -> Option<Vec<Vec2>> {
    let mut flat: Vec<Vec2> = line.to_vec();
    flat.dedup_by(|a, b| a.distance(*b) < 1e-7);
    if flat.len() > 1 && flat[0].distance(flat[flat.len() - 1]) < 1e-7 {
        flat.pop();
    }
    let n = flat.len();
    if n < 3 {
        return None;
    }
    let whole: f32 = (0..n).map(|i| flat[i].perp_dot(flat[(i + 1) % n])).sum();
    let in_from = |a: Vec2, b: Vec2| (b - a).normalize_or_zero().perp() * whole.signum();
    let new: Vec<Vec2> = (0..n)
        .map(|i| {
            let (a, p, b) = (flat[(i + n - 1) % n], flat[i], flat[(i + 1) % n]);
            let (u, v) = (in_from(a, p), in_from(p, b));
            p + (u + v) * by / (1.0 + u.dot(v)).max(0.25)
        })
        .collect();
    let kept = (0..n).all(|i| {
        let j = (i + 1) % n;
        // Each side still runs its way, and each corner is as far in.
        (new[j] - new[i]).dot(flat[j] - flat[i]) > 0.0 && (by <= 0.0 || crate::shape::outline(new[i], &flat, false) < -by * 0.8)
    });
    kept.then_some(new)
}

/// A flat outline, turned to the left, and the triangles that fill it. None
/// when it crosses itself.
fn sheet(line: &[Vec2]) -> Option<(Vec<Vec2>, Vec<[u32; 3]>)> {
    let mut flat: Vec<Vec2> = line.to_vec();
    flat.dedup_by(|a, b| a.distance(*b) < 1e-7);
    if flat.len() > 1 && flat[0].distance(flat[flat.len() - 1]) < 1e-7 {
        flat.pop();
    }
    if flat.len() < 3 || flat.len() > 600 {
        return None;
    }
    let area = |p: Vec2, q: Vec2, r: Vec2| (q - p).perp_dot(r - p) * 0.5;
    let whole: f32 = (1..flat.len() - 1).map(|i| area(flat[0], flat[i], flat[i + 1])).sum();
    if whole < 0.0 {
        flat.reverse();
    }
    let ears = crate::loft::fill(&flat);
    let each = |t: &[usize; 3]| area(flat[t[0]], flat[t[1]], flat[t[2]]);
    let least = -whole.abs() * 1e-4;
    (whole.abs() > 1e-12 && ears.iter().all(|t| each(t) > least)).then(|| {
        let ears = ears.iter().map(|t| t.map(|i| i as u32)).collect();
        (flat.clone(), ears)
    })
}

/// Halves faces until no side is longer than `long` says for the face.
pub fn refine(at: &mut Vec<Vec3>, faces: &mut Vec<[u32; 3]>, long: impl Fn([Vec3; 3]) -> f32) {
    for _ in 0..24 {
        if faces.len() > crate::score::MOST {
            return;
        }
        let mut marked: HashMap<crate::score::Edge, u32> = HashMap::new();
        for t in faces.iter() {
            let c = t.map(|i| at[i as usize]);
            let l = c[0].distance(c[1]).max(c[1].distance(c[2])).max(c[2].distance(c[0]));
            if l > long(c) {
                marked.insert(crate::score::longest(at, t), 0);
            }
        }
        if marked.is_empty() {
            return;
        }
        crate::score::halve_all(at, faces, marked, |_, _, mid| mid);
    }
}

/// Takes away the faces of a real thing that lie in a cut (or outside of what
/// is kept), and closes the hole where the thing is solid.
fn clip(m: &crate::model::Model, it: &Item, by: &Item, at: &mut Vec<Vec3>, tri: &mut Vec<[u32; 3]>, cell: f32) {
    let sign = if by.op == Op::Cut { 1.0 } else { -1.0 };
    let (lo, hi) = by.shape.bounds();
    let corners = (0..8).map(|i| {
        let pick = |b: i32, lo: f32, hi: f32| if i & b == 0 { lo } else { hi };
        by.frame
            .transform_point3(Vec3::new(pick(1, lo.x, hi.x), pick(2, lo.y, hi.y), pick(4, lo.z, hi.z)))
    });
    let (lo, hi) = corners.fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
    let fine = cell.max((hi - lo).max_element() / 60.0);
    // Small faces along the edge of the cut.
    refine(at, tri, |c| {
        let (a, b) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        if a.cmpgt(hi).any() || b.cmplt(lo).any() {
            return f32::MAX;
        }
        let mid = (c[0] + c[1] + c[2]) / 3.0;
        let reach = c.iter().fold(0.0f32, |r, p| r.max(p.distance(mid)));
        if by.distance(mid).abs() < reach { fine } else { f32::MAX }
    });
    let far = crate::mesh::spread(at.chunks(2000).collect(), |c| {
        c.iter().map(|p| by.distance(*p) * sign).collect::<Vec<_>>()
    })
    .concat();
    let mut far = far;
    let mut met: HashMap<(u32, u32), u32> = HashMap::new();
    let mut out = Vec::with_capacity(tri.len());
    for t in tri.iter() {
        let inside = t.map(|i| far[i as usize] < 0.0);
        let n = inside.iter().filter(|i| **i).count();
        if n == 0 {
            out.push(*t);
        }
        if n == 0 || n == 3 {
            continue;
        }
        // The corner on its own side first.
        let k = (0..3).find(|k| inside[*k] == (n == 1)).unwrap_or(0);
        let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
        let mut meet = |x: u32, y: u32| {
            *met.entry((x.min(y), x.max(y))).or_insert_with(|| {
                let (dx, dy) = (far[x as usize], far[y as usize]);
                at.push(at[x as usize].lerp(at[y as usize], (dx / (dx - dy)).clamp(0.0, 1.0)));
                far.push(0.0);
                at.len() as u32 - 1
            })
        };
        let (ab, ac) = (meet(a, b), meet(a, c));
        if n == 1 {
            out.extend([[ab, b, c], [ab, c, ac]]);
        } else {
            out.push([a, ab, ac]);
        }
    }
    *tri = out;
    // The wall of the cut, where it runs through the inside of the thing.
    let Shape::Skin(skin) = &it.shape else { return };
    let mut only = by.clone();
    (only.op, only.part, only.blend) = (Op::Add, 0, 0.0);
    let mut one = crate::model::Model {
        style: Default::default(),
        items: vec![only],
        body: None,
        dress: None,
        figures: vec![],
        weather: vec![],
        ..m.clone()
    };
    one.parts.truncate(1);
    one.colours.iter_mut().for_each(|c| c.surface = crate::model::Surface::Smooth);
    let wall = crate::mesh::mesh(
        &one,
        crate::Fine {
            finish: false,
            lines: false,
            fur: false,
            ..crate::Fine::default()
        },
    );
    let (mut w, mut faces) = (wall.at, wall.faces);
    refine(&mut w, &mut faces, |_| fine);
    let from = at.len() as u32;
    let held = |t: &[u32; 3]| {
        let mid = t.iter().map(|i| w[*i as usize]).sum::<Vec3>() / 3.0;
        skin.winding(it.back.transform_point3(mid)).abs() > 0.5
    };
    let kept: Vec<[u32; 3]> = faces.into_iter().filter(held).collect();
    // The wall looks into the cut, and out of what is kept.
    tri.extend(
        kept.iter()
            .map(|t| if sign > 0.0 { [t[0], t[2], t[1]] } else { *t }.map(|i| i + from)),
    );
    at.extend(w);
    // Only corners that a face still has.
    let mut new = vec![u32::MAX; at.len()];
    let mut kept = Vec::new();
    for i in tri.iter_mut().flatten() {
        let n = &mut new[*i as usize];
        if *n == u32::MAX {
            *n = kept.len() as u32;
            kept.push(at[*i as usize]);
        }
        *i = *n;
    }
    *at = kept;
}

/// The faces of a group that is one known shape, painted and pressed, or
/// none. `cell`: the grid it would have had; `long`: the longest side.
pub fn of(f: &Field, g: &Group, cell: f32, long: f32) -> Option<Faces> {
    let m = f.model;
    let mut adds = g.items.iter().filter(|i| m.items[**i].op == Op::Add);
    let (one, None) = (*adds.next()?, adds.next()) else { return None };
    let it = &m.items[one];
    let real = it.shape.is_pictured();
    let cuts: Vec<&Item> = g
        .items
        .iter()
        .map(|i| &m.items[*i])
        .filter(|i| matches!(i.op, Op::Cut | Op::Keep))
        .collect();
    if cuts.iter().any(|c| c.depth > 0.0)
        || !real && (!cuts.is_empty() || ["facets", "wobble", "round"].iter().any(|k| m.style.get(k) != 0.0))
    {
        return None;
    }
    let (mut at, mut tri) = faces(it)?;
    for c in cuts {
        clip(m, it, c, &mut at, &mut tri, cell);
    }
    let relief = m.style.get("detail") > 0.0 && m.colours[it.colour].is_relief();
    // Wide strokes and soft paint need corners to show on.
    let soft: Vec<(Vec3, Vec3)> = g
        .items
        .iter()
        .filter(|i| **i != one && !g.skip.contains(i))
        .filter(|i| m.items[**i].op != Op::Paint || m.items[**i].blend > 0.0)
        .map(|i| f.around_item(*i))
        .collect();
    refine(&mut at, &mut tri, |c| {
        let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        let near = soft.iter().any(|(a, b)| lo.cmple(*b).all() && hi.cmpge(*a).all());
        if near { long.min(cell * 1.5) } else { long }
    });
    let pressed = g
        .items
        .iter()
        .any(|i| matches!(m.items[*i].op, Op::Press(_)) && !g.skip.contains(i));
    if relief || pressed {
        let mut way = vec![Vec3::ZERO; at.len()];
        for t in &tri {
            let c = t.map(|i| at[i as usize]);
            let n = (c[1] - c[0]).cross(c[2] - c[0]);
            t.iter().for_each(|i| way[*i as usize] += n);
        }
        // Both sides of a corrugated sheet go the same way.
        let waves = relief && f.waved(one, at[0], g.least).is_some();
        if waves {
            at.iter_mut().for_each(|p| *p += f.waved(one, *p, g.least).unwrap_or_default());
            if !pressed {
                return Some((at, tri));
            }
        }
        let relief = relief && !waves;
        let most = it.shape.thinnest() * it.stretch;
        let out = most * 0.4;
        let up = crate::mesh::spread(at.chunks(2000).collect(), |c| {
            c.iter().map(|p| f.at(g, *p).d / if relief { 0.8 } else { 1.0 }).collect::<Vec<_>>()
        })
        .concat();
        for ((p, n), d) in at.iter_mut().zip(way).zip(up) {
            *p -= n.normalize_or_zero() * d.clamp(-most, out);
        }
    }
    Some((at, tri))
}

/// Whether a shape is far thinner than it is long and has faces of its own.
pub fn is_thin(it: &Item) -> bool {
    let known = match &it.shape {
        Shape::Loft { form, .. } => form.skin.closed,
        Shape::Hull { round, .. } | Shape::Box { round, .. } => *round <= 0.0,
        Shape::Plate { bevel, line, .. } => *bevel <= 0.0 || inset(line, *bevel).is_some(),
        _ => false,
    };
    let (a, b) = it.shape.bounds();
    known && it.hollow <= 0.0 && it.shape.thinnest() < (b - a).max_element() / 24.0
}
