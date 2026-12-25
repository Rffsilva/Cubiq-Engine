//! Fur: which way it lies on a body, how its strands colour a place, and
//! the locks that stand on the faces.

use glam::Vec3;

use crate::field::{Field, Group};
use crate::mesh::Mesh;
use crate::model::{Model, Op, Surface};
use crate::noise::{hash3, smooth};
use crate::shape::Shape;

/// Most locks one group of shapes gets: they grow larger instead.
const MOST: f32 = 40_000.0;

/// Where the fur of a part comes from: away from the nose, over the back
/// and down the legs.
#[derive(Clone, Copy, Debug)]
struct Root {
    /// It runs away from here.
    from: Vec3,
    axis: Vec3,
    /// The joint it starts at, the way of the part before it, and over how
    /// far the one becomes the other.
    joint: Vec3,
    before: Vec3,
    near: f32,
}

/// Which way fur and scales lie on each part.
#[derive(Clone, Debug, Default)]
pub struct Coat {
    roots: Vec<Option<Root>>,
}

impl Coat {
    /// `boxes`: the ends of each part's own shapes.
    pub fn new(m: &Model, boxes: &[(Vec3, Vec3, f32)]) -> Coat {
        if !m.colours.iter().any(|c| matches!(c.surface, Surface::Fur | Surface::Scales)) {
            return Coat::default();
        }
        let Some(head) = m.parts.iter().position(|p| p.stem == "head") else {
            return Coat::default();
        };
        // From the head up to the root each part starts at the joint of the
        // one before it; all others start at their own.
        let mut entry: Vec<Vec3> = m.parts.iter().map(|p| p.joint()).collect();
        let (lo, hi) = (boxes[head].0, boxes[head].1);
        if lo.x <= hi.x {
            entry[head] = Vec3::new(hi.x, lo.y + (hi.y - lo.y) * 0.4, (lo.z + hi.z) * 0.5);
        }
        let mut last: Vec<Option<usize>> = m.parts.iter().map(|p| p.parent).collect();
        last[head] = None;
        let mut k = head;
        while let Some(p) = m.parts[k].parent {
            entry[p] = m.parts[k].joint();
            last[p] = Some(k);
            k = p;
        }
        let mut roots: Vec<Option<Root>> = (0..m.parts.len())
            .map(|i| {
                let (lo, hi, _) = boxes[i];
                if lo.x > hi.x {
                    return None;
                }
                let axis = ((lo + hi) * 0.5 - entry[i]).normalize_or(Vec3::NEG_Y);
                // A little before the joint, so that it does not part there.
                let thick = (hi - lo).min_element() * 0.5;
                let from = entry[i] - axis * thick * if i == head { 0.2 } else { 1.5 };
                Some(Root {
                    from,
                    axis,
                    joint: entry[i],
                    before: axis,
                    near: thick * 2.0,
                })
            })
            .collect();
        for i in 0..roots.len() {
            let before = last[i].and_then(|k| roots[k]).map(|r| r.axis);
            if let (Some(r), Some(b)) = (&mut roots[i], before) {
                r.before = b;
            }
        }
        Coat { roots }
    }

    /// Which way a strand lies at a place on an item.
    pub fn way(&self, m: &Model, i: usize, p: Vec3) -> Vec3 {
        let it = &m.items[i];
        if let Some(k) = m.colours[it.colour].run {
            let mut a = Vec3::ZERO;
            a[k] = -1.0;
            return it.frame.transform_vector3(a).normalize_or(Vec3::NEG_Y);
        }
        let root = self.roots.get(it.part).copied().flatten();
        let away = root.map_or(Vec3::NEG_Y, |r| {
            let own = (p - r.from).normalize_or(r.axis) + r.axis * 0.35 + Vec3::NEG_Y * 0.12;
            let t = (p.distance(r.joint) / r.near.max(1e-6)).clamp(0.0, 1.0);
            r.before.lerp(own, t * t * (3.0 - 2.0 * t)).normalize_or(r.axis)
        });
        let Shape::Tube { stops, .. } = &it.shape else { return away };
        let q = it.back.transform_point3(p);
        let (mut best, mut way, mut long) = (f32::MAX, Vec3::ZERO, 0.0);
        for w in stops.windows(2) {
            let v = w[1].at - w[0].at;
            let t = ((q - w[0].at).dot(v) / v.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let d = (q - w[0].at - v * t).length_squared();
            if d < best {
                (best, way) = (d, v);
            }
            long += v.length();
        }
        let thick = stops.iter().map(|s| s.wide).fold(0.0, f32::max);
        if long < thick * 3.0 {
            return away;
        }
        let way = it.frame.transform_vector3(way).normalize_or(away);
        let ends = [stops[0].at, stops[stops.len() - 1].at].map(|p| it.frame.transform_point3(p));
        let back = match root {
            Some(r) => ends[1].distance(r.from) < ends[0].distance(r.from),
            None => ends[1].y > ends[0].y,
        };
        (if back { -way } else { way } * 0.75 + away * 0.25).normalize_or(away)
    }
}

/// Strands that run along `way`: about -1 to 1. Noise drawn out along it.
pub fn strands(p: Vec3, way: Vec3, size: f32) -> f32 {
    let mut sum = 0.0;
    for k in 0..8 {
        sum += smooth((p + way * size * (k as f32 - 3.5)) / size * 0.9, 1201);
    }
    (sum * 0.42).clamp(-1.0, 1.0)
}

/// Locks of hair on the furry faces of a finished mesh.
pub fn grow(f: &Field, g: &Group, mesh: &Mesh) -> Mesh {
    let m = f.model;
    let mut out = Mesh::default();
    if m.style.get("detail") < 0.5 || m.style.get("facets") > 0.0 {
        return out;
    }
    let furry = |t: usize| mesh.faces[t].iter().all(|i| mesh.paint[*i as usize].coat.x > 0.0);
    let list: Vec<usize> = (0..mesh.faces.len()).filter(|t| furry(*t)).collect();
    // How many a face gets, by its own size of lock.
    let coat = |t: usize| mesh.faces[t].iter().map(|i| mesh.paint[*i as usize].coat).sum::<Vec3>() / 3.0;
    let many = |t: usize| {
        let c = coat(t);
        mesh.normal(t).length() * 0.5 / (c.x * c.y * 0.3).max(1e-12)
    };
    let all: f32 = list.iter().map(|t| many(*t)).sum();
    if all <= 0.0 {
        return out;
    }
    let larger = (all / MOST).max(1.0).sqrt();
    // Evenly along the faces: a lock whenever the sum passes a whole number.
    let mut sum = 0.0f32;
    let mut spots: Vec<(usize, u32)> = Vec::new();
    for t in list {
        let was = sum;
        sum += many(t) / (larger * larger);
        spots.extend((was.ceil() as u32..sum.ceil() as u32).map(|k| (t, k)));
        if sum > 1e6 {
            break;
        }
    }
    let locks = crate::mesh::spread(spots.chunks(500).collect(), |some| {
        some.iter()
            .filter_map(|&(t, k)| lock(f, g, mesh, t, k, coat(t), larger))
            .collect::<Vec<_>>()
    });
    for l in locks.into_iter().flatten() {
        let n = out.at.len() as u32;
        out.at.extend(l.at);
        out.paint.extend(l.paint);
        out.faces.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
        out.part.extend([l.part; 2]);
        out.crease.extend([80.0; 2]);
        out.way.extend([l.way; 2]);
    }
    out
}

struct Lock {
    at: [Vec3; 4],
    paint: [crate::field::Paint; 4],
    part: u32,
    way: Vec3,
}

fn lock(f: &Field, g: &Group, mesh: &Mesh, t: usize, k: u32, coat: Vec3, larger: f32) -> Option<Lock> {
    let luck = |s: i32| hash3(k as i32, t as i32, s, 1213);
    let (mut a, mut b) = (luck(1), luck(2));
    if a + b > 1.0 {
        (a, b) = (1.0 - a, 1.0 - b);
    }
    let c = mesh.corners(t);
    let p = c[0] + (c[1] - c[0]) * a + (c[2] - c[0]) * b;
    let n = mesh.normal(t).normalize_or(Vec3::Y);
    let item = f.at(g, p).item;
    let it = &f.model.items[item];
    let flat = |v: Vec3| (v - n * v.dot(n)).normalize_or(n.any_orthonormal_vector());
    let way = flat(f.lies_along(item, p));
    let side = n.cross(way);
    let size = coat.x * larger;
    // Neighbours lean the same way, each a little of its own.
    let turn = smooth(p / (size * 14.0), 1217) * 0.5 + (luck(3) - 0.5) * 0.4;
    let way = (way + side * turn).normalize();
    let side = n.cross(way);
    let thick = it.shape.thinnest() * it.stretch;
    let long = (coat.y * larger * (0.7 + luck(4) * 0.6)).min(thick.max(size) * 0.9);
    // Thin edges have short hair.
    let deep = -f.at(g, p - n * long * 0.5).d / (long * 0.5);
    let long = long * (0.3 + 0.7 * deep.clamp(0.0, 1.0));
    let up = long * (1.0 - coat.z) * (0.6 + luck(5) * 0.8);
    // Kept as far off the skin as it lies, where the body bends away.
    let over = |along: f32, high: f32| {
        let q = p + way * along + n * high;
        q - n * (f.at(g, q).d - high).clamp(-long * 0.5, long * 0.5)
    };
    let (mid, tip) = (over(long * 0.42, up * 0.75 + size * 0.22), over(long, up + size * 0.1));
    // Not into an eye or a nose.
    if f.solid(tip, long) < -size * 0.6 || f.solid(mid, long) < -size * 0.6 {
        return None;
    }
    // Short hair lies close: slim locks of nearly one tone. Wide ones with
    // light and dark ends would look like flakes. So would locks that stand
    // for many.
    let calm = ((coat.y / coat.x.max(1e-6)) / 6.0).clamp(0.15, 1.0) / larger;
    let half = side * (size * (0.32 + luck(6) * 0.2)).min(long * 0.17);
    let low = n * size * 0.16;
    let v = mesh.faces[t].map(|i| mesh.paint[i as usize]);
    let base = v[0].mix(v[1], a / (1.0 - b).max(1e-6)).mix(v[2], b);
    let shade = 1.0 + (luck(7) - 0.5) * 0.16 * calm;
    let tone = |k: f32| {
        let mut c = base;
        c.rgb = (c.rgb * shade * (1.0 + (k - 1.0) * calm)).clamp(Vec3::ZERO, Vec3::ONE);
        c
    };
    Some(Lock {
        at: [p - n * size * 0.1, mid + half - low, tip, mid - half - low],
        paint: [tone(0.86), tone(0.98), tone(1.09), tone(0.98)],
        part: it.part as u32,
        // Lit as the skin is, each a little its own way.
        way: (n + (side * (luck(8) - 0.5) * 0.7 + way * (luck(9) - 0.3) * 0.25) * calm).normalize(),
    })
}

/// Whether anything in a group is furry.
pub fn any(f: &Field, g: &Group) -> bool {
    g.items
        .iter()
        .any(|i| f.model.colours[f.model.items[*i].colour].surface == Surface::Fur && matches!(f.model.items[*i].op, Op::Add | Op::Paint))
}
