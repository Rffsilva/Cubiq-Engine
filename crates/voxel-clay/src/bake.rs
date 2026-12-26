//! Fine detail as pictures laid on a model: few faces, and for every
//! millimetre of them a colour, a tilt and a shine, felt on the exact
//! form. This is what makes skin look like skin.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::field::{Around, Field, Paint};
use crate::mesh::{Fine, Mesh, fewer_with_care, mesh, spread};
use crate::model::Model;
use crate::original::weld;

/// A model with its pictures. Every face has its own three corners.
pub struct Baked {
    /// Colours on the corners too, for those who do not read pictures.
    pub mesh: Mesh,
    pub normals: Vec<[Vec3; 3]>,
    /// Places in the pictures, 0 to 1, from the top left.
    pub uv: Vec<[Vec2; 3]>,
    /// Pictures are this many dots wide and high.
    pub size: usize,
    /// Colour, sRGB, three bytes a dot.
    pub colour: Vec<u8>,
    /// Which way the surface faces, in the model's own directions.
    pub normal: Vec<u8>,
    /// Openness to light, roughness, metal; glow is told by full red here.
    pub shine: Vec<u8>,
    /// How much light goes through, one byte a dot.
    pub clear: Vec<u8>,
    /// Metres that one dot covers.
    pub dot: f32,
}

struct Chart {
    faces: Vec<usize>,
    u: Vec3,
    v: Vec3,
    lo: Vec2,
    size: Vec2,
    at: (usize, usize),
    /// Dots a metre against the rest.
    more: f32,
}

/// Faces that lie together and look about the same way.
fn charts(at: &[Vec3], tri: &[[u32; 3]]) -> Vec<Chart> {
    let raw: Vec<Vec3> = tri
        .iter()
        .map(|t| {
            let c = t.map(|i| at[i as usize]);
            (c[1] - c[0]).cross(c[2] - c[0])
        })
        .collect();
    let unit: Vec<Vec3> = raw.iter().map(|n| n.normalize_or(Vec3::Y)).collect();
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (f, t) in tri.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(f);
        }
    }
    let next = |f: usize| -> Vec<usize> {
        let mut v = Vec::new();
        for k in 0..3 {
            let (a, b) = (tri[f][k], tri[f][(k + 1) % 3]);
            v.extend(edges[&(a.min(b), a.max(b))].iter().filter(|g| **g != f));
        }
        v
    };
    let mut mine = vec![usize::MAX; tri.len()];
    let mut order: Vec<usize> = (0..tri.len()).collect();
    order.sort_by(|a, b| raw[*b].length_squared().total_cmp(&raw[*a].length_squared()));
    let mut out = Vec::new();
    for seed in order {
        if mine[seed] != usize::MAX {
            continue;
        }
        let id = out.len();
        // Grown twice: the second time around the way the first one looks.
        let mut way = unit[seed];
        let mut faces = Vec::new();
        for round in 0..2 {
            faces.clear();
            let mut seen = std::collections::HashSet::from([seed]);
            let mut queue = std::collections::VecDeque::from([seed]);
            let mut sum = Vec3::ZERO;
            while let Some(f) = queue.pop_front() {
                faces.push(f);
                sum += raw[f];
                for g in next(f) {
                    if mine[g] == usize::MAX && unit[g].dot(way) > 0.52 && seen.insert(g) {
                        queue.push_back(g);
                    }
                }
            }
            if round == 0 {
                let better = sum.normalize_or(way);
                if better.dot(unit[seed]) < 0.6 {
                    break;
                }
                way = better;
            }
        }
        let u = way.any_orthonormal_vector();
        let v = way.cross(u);
        apart(&mut faces, |f| {
            tri[f].map(|i| Vec2::new(at[i as usize].dot(u), at[i as usize].dot(v)))
        });
        for f in &faces {
            mine[*f] = id;
        }
        // Turned so that it fills its box best.
        let pts: Vec<Vec2> = faces
            .iter()
            .flat_map(|f| tri[*f])
            .map(|i| at[i as usize])
            .map(|p| Vec2::new(p.dot(u), p.dot(v)))
            .collect();
        let mut best = (f32::MAX, 0.0f32, Vec2::ZERO, Vec2::ZERO);
        for k in 0..18 {
            let a = (k as f32 * 5.0).to_radians();
            let (s, c) = a.sin_cos();
            let (lo, hi) = pts
                .iter()
                .map(|p| Vec2::new(p.x * c + p.y * s, p.y * c - p.x * s))
                .fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(p), b.max(p)));
            let e = hi - lo;
            if e.x * e.y < best.0 {
                best = (e.x * e.y, a, lo, e);
            }
        }
        let (s, c) = best.1.sin_cos();
        let (mut u, mut v, mut lo, mut e) = (u * c + v * s, v * c - u * s, best.2, best.3);
        if e.y > e.x {
            // Lying down, still the same way round.
            let hi = lo + e;
            (u, v) = (v, -u);
            (lo, e) = (Vec2::new(lo.y, -hi.x), Vec2::new(e.y, e.x));
        }
        out.push(Chart {
            faces,
            u,
            v,
            lo,
            size: e,
            at: (0, 0),
            more: 1.0,
        });
    }
    out
}

/// Leaves out faces that would lie over others when pressed flat, as a bent
/// finger over the palm: they get a place of their own later. The first stays.
fn apart(faces: &mut Vec<usize>, flat: impl Fn(usize) -> [Vec2; 3]) {
    // A little smaller than they are, so that neighbours do not count.
    let small = |f: usize| {
        let p = flat(f);
        let mid = (p[0] + p[1] + p[2]) / 3.0;
        p.map(|p| mid + (p - mid) * 0.98)
    };
    let ends = |p: &[Vec2; 3]| (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
    let (lo, hi) = faces.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), f| {
        let (lo, hi) = ends(&small(*f));
        (a.min(lo), b.max(hi))
    });
    let cell = ((hi - lo).max_element() / (faces.len() as f32).sqrt()).max(1e-9);
    let mut net: HashMap<(i32, i32), Vec<[Vec2; 3]>> = HashMap::new();
    faces.retain(|f| {
        let p = small(*f);
        let (a, b) = ends(&p);
        let (a, b) = (((a - lo) / cell).as_ivec2(), ((b - lo) / cell).as_ivec2());
        let cells = || (a.y..=b.y).flat_map(move |y| (a.x..=b.x).map(move |x| (x, y)));
        if cells().any(|c| net.get(&c).is_some_and(|v| v.iter().any(|q| crossing(&p, q)))) {
            return false;
        }
        for c in cells() {
            net.entry(c).or_default().push(p);
        }
        true
    });
}

/// Whether two flat triangles share any ground.
fn crossing(a: &[Vec2; 3], b: &[Vec2; 3]) -> bool {
    let split = |a: &[Vec2; 3], b: &[Vec2; 3]| {
        (0..3).any(|k| {
            let n = (a[(k + 1) % 3] - a[k]).perp();
            let side = n.dot(a[(k + 2) % 3] - a[k]).signum();
            b.iter().all(|q| n.dot(*q - a[k]) * side <= 0.0)
        })
    };
    !split(a, b) && !split(b, a)
}

const GAP: usize = 4;

/// Rows of boxes, tallest first. Whether they fit at this many dots a metre.
fn pack(c: &mut [Chart], order: &[usize], size: usize, k: f32) -> bool {
    let (mut x, mut y, mut row) = (GAP, GAP, 0);
    for &i in order {
        let w = (c[i].size.x * k).ceil() as usize + 1 + GAP;
        let h = (c[i].size.y * k).ceil() as usize + 1 + GAP;
        if w + GAP > size {
            return false;
        }
        if x + w > size {
            (x, y, row) = (GAP, y + row, 0);
        }
        if y + h > size {
            return false;
        }
        c[i].at = (x, y);
        x += w;
        row = row.max(h);
    }
    true
}

/// Leaves out faces that are buried in another part.
fn open(f: &Field, at: &[Vec3], tri: Vec<[u32; 3]>) -> Vec<usize> {
    let deep = f.size * 0.01;
    let hidden = |p: Vec3| f.solid(p, 1.0) < -deep;
    let buried: Vec<bool> = spread(at.chunks(2000).collect(), |c| c.iter().map(|p| hidden(*p)).collect::<Vec<_>>()).concat();
    (0..tri.len())
        .filter(|t| {
            let v = tri[*t].map(|i| i as usize);
            !(v.iter().all(|i| buried[*i]) && hidden((at[v[0]] + at[v[1]] + at[v[2]]) / 3.0))
        })
        .collect()
}

pub fn bake(model: &Model, fine: Fine, faces: usize, size: usize) -> Baked {
    bake_from(model, &all_faces(model, fine), faces, size)
}

/// The faces that [`bake_from`] makes fewer and lays pictures on.
pub fn all_faces(model: &Model, fine: Fine) -> Mesh {
    mesh(
        &model.flat(),
        Fine {
            finish: false,
            lines: false,
            ..fine
        },
    )
}

pub fn bake_from(model: &Model, full: &Mesh, faces: usize, size: usize) -> Baked {
    let model = &model.flat();
    let f = Field::new(model);
    let (at, tri) = weld(full);
    let care = |f: usize| model.parts.get(full.part[f] as usize).map_or(1.0, |p| p.care);
    let whole: Vec<usize> = (0..tri.len())
        .filter(|i| matches!(tri[*i], [a, b, c] if a != b && b != c && c != a))
        .collect();
    let keep = open(&f, &at, whole.iter().map(|i| tri[*i]).collect());
    let keep: Vec<usize> = keep.into_iter().map(|i| whole[i]).collect();
    let dear: Vec<f32> = keep.iter().map(|i| care(*i)).collect();
    let tri: Vec<[u32; 3]> = keep.iter().map(|i| tri[*i]).collect();
    let (at, tri, from) = fewer_with_care(&at, &tri, &dear, faces);
    let mut all = charts(&at, &tri);
    for c in &mut all {
        // Bigger on the picture, by the faces it holds.
        let (mut sum, mut n) = (0.0, 1e-20);
        for f in &c.faces {
            let p = tri[*f].map(|i| at[i as usize]);
            let a = (p[1] - p[0]).cross(p[2] - p[0]).length();
            sum += a * dear[from[*f]];
            n += a;
        }
        // What stands close to other things, or looks down, is seldom seen.
        let every = (c.faces.len() / 12).max(1);
        let (mut open, mut down, mut seen) = (0.0, 0.0, 0.0);
        for t in c.faces.iter().step_by(every) {
            let p = tri[*t].map(|i| at[i as usize]);
            let out = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y);
            let far = f.size * 0.09;
            let mid = (p[0] + p[1] + p[2]) / 3.0;
            open += (f.solid(mid + out * far, far) / far).clamp(0.0, 1.0);
            down += (-out.y - 0.6).clamp(0.0, 0.4) * 2.5;
            seen += 1.0;
        }
        let seen = (0.4 + 0.6 * open / seen) * (1.0 - 0.35 * down / seen);
        c.more = (sum / n).max(0.1) * seen;
        c.u *= c.more;
        c.v *= c.more;
        c.lo *= c.more;
        c.size *= c.more;
    }
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| all[*b].size.y.total_cmp(&all[*a].size.y));
    // As many dots a metre as fit.
    let area: f32 = all.iter().map(|c| c.size.x * c.size.y).sum::<f32>().max(1e-12);
    let mut hi = size as f32 / area.sqrt();
    let mut lo = 0.0;
    for _ in 0..18 {
        let mid = (lo + hi) * 0.5;
        if pack(&mut all, &order, size, mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    pack(&mut all, &order, size, lo);
    let k = lo.max(1e-6);
    let dot = 1.0 / k;
    // From here on it is felt as this picture can show it.
    let f = Field::shown(model, |_| (dot * 1.3, dot));

    let mut low = Mesh {
        way: vec![],
        at: at.clone(),
        paint: vec![Paint::default(); at.len()],
        faces: tri.clone(),
        part: vec![0; tri.len()],
        crease: vec![48.0; tri.len()],
    };
    let normals = low.normals();
    // What stands around each corner, felt once for all the faces it is in.
    let mut corner = vec![[0usize; 3]; tri.len()];
    let mut spots: Vec<(Vec3, Vec3)> = Vec::new();
    let mut known: HashMap<(u32, [u32; 3]), usize> = HashMap::new();
    for t in 0..tri.len() {
        for k in 0..3 {
            let n = normals[t][k];
            corner[t][k] = *known.entry((tri[t][k], n.to_array().map(f32::to_bits))).or_insert_with(|| {
                spots.push((at[tri[t][k] as usize], n));
                spots.len() - 1
            });
        }
    }
    let round: Vec<Around> = spread(spots.chunks(200).collect(), |c| {
        c.iter()
            .map(|(p, n)| f.around(&f.near(*p, dot * 2.0), *p, n.normalize_or(Vec3::Y)))
            .collect::<Vec<_>>()
    })
    .concat();
    let place = |c: &Chart, p: Vec3| {
        let q = (Vec2::new(p.dot(c.u), p.dot(c.v)) - c.lo) * k + Vec2::splat(0.5);
        q + Vec2::new(c.at.0 as f32, c.at.1 as f32)
    };
    // Every face, dot by dot, a little past its edges.
    type Dot = (u32, [f32; 3], [u8; 10]);
    let jobs: Vec<(usize, usize)> = all
        .iter()
        .enumerate()
        .flat_map(|(i, c)| c.faces.iter().map(move |f| (i, *f)))
        .collect();
    let work = |job: &(usize, usize)| -> Vec<Dot> {
        let (c, t) = (&all[job.0], job.1);
        let dot = dot / c.more;
        let p = tri[t].map(|i| at[i as usize]);
        let q = p.map(|p| place(c, p));
        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
        if area.abs() < 1e-9 {
            return vec![];
        }
        let a = q[0].min(q[1]).min(q[2]).floor();
        let b = q[0].max(q[1]).max(q[2]).ceil();
        let mid = (p[0] + p[1] + p[2]) / 3.0;
        let near = f.near(mid, p.iter().map(|q| (*q - mid).length()).fold(0.0, f32::max) + dot * 2.0);
        // What stands around is felt on a net over the face, and spread from there.
        let long = (0..3).map(|k| (p[k] - p[(k + 1) % 3]).length()).fold(0.0, f32::max);
        let own = corner[t].map(|i| round[i]);
        let apart = |v: fn(&Around) -> f32| {
            let v = [v(&own[0]), v(&own[1]), v(&own[2])];
            v[0].max(v[1]).max(v[2]) - v[0].min(v[1]).min(v[2])
        };
        // Where it changes fast, as beside something that goes in, the net is close.
        let step = if apart(|a| a.hid).max(apart(|a| a.corner)) > 0.25 {
            0.002
        } else {
            0.012
        };
        let parts = (long / (f.size * step)).ceil().clamp(1.0, 64.0);
        let mut net: HashMap<(u32, u32), Around> = HashMap::new();
        let way = |w: [f32; 3]| (normals[t][0] * w[0] + normals[t][1] * w[1] + normals[t][2] * w[2]).normalize_or(Vec3::Y);
        let mut around = |w: [f32; 3]| {
            let (u, v) = (w[1].clamp(0.0, 1.0) * parts, w[2].clamp(0.0, 1.0) * parts);
            let (i, j) = (u.floor().min(parts - 1.0), v.floor().min(parts - 1.0));
            let (u, v) = (u - i, v - j);
            let (i, j) = (i as u32, j as u32);
            // The lower or the upper half of a small square.
            let (c, w) = if u + v <= 1.0 {
                ([(i, j), (i + 1, j), (i, j + 1)], [1.0 - u - v, u, v])
            } else {
                ([(i + 1, j + 1), (i, j + 1), (i + 1, j)], [u + v - 1.0, 1.0 - u, 1.0 - v])
            };
            let all = c.map(|c| {
                let last = parts as u32;
                let mine = match c {
                    (0, 0) => Some(0),
                    (i, 0) if i == last => Some(1),
                    (0, j) if j == last => Some(2),
                    _ => None,
                };
                if let Some(k) = mine {
                    return own[k];
                }
                *net.entry(c).or_insert_with(|| {
                    let (u, v) = (c.0 as f32 / parts, c.1 as f32 / parts);
                    let w = [1.0 - u - v, u, v];
                    f.around(&near, p[0] * w[0] + p[1] * w[1] + p[2] * w[2], way(w))
                })
            });
            Around::mix(all, w)
        };
        let mut v = Vec::new();
        for y in a.y as i32..b.y as i32 {
            for x in a.x as i32..b.x as i32 {
                let s = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w1 = (s - q[0]).perp_dot(q[2] - q[0]) / area;
                let w2 = (q[1] - q[0]).perp_dot(s - q[0]) / area;
                let w = [1.0 - w1 - w2, w1, w2];
                if w.iter().any(|w| *w < -1e-4) || x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                    continue;
                }
                let n = way(w);
                let (paint, n, hid) = f.dot(&near, p[0] * w[0] + p[1] * w[1] + p[2] * w[2], n, dot, around(w));
                let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                let m = n * 0.5 + Vec3::splat(0.5);
                v.push((
                    y as u32 * size as u32 + x as u32,
                    w,
                    [
                        b(paint.rgb.x),
                        b(paint.rgb.y),
                        b(paint.rgb.z),
                        b(m.x),
                        b(m.y),
                        b(m.z),
                        if paint.glow > 0.25 { 0 } else { b(hid).max(28) },
                        b(paint.rough),
                        b(paint.metal),
                        b(paint.clear),
                    ],
                ));
            }
        }
        v
    };
    let dots = spread(jobs.chunks(24).collect(), |c| c.iter().flat_map(&work).collect::<Vec<Dot>>());
    let mut has = vec![false; size * size];
    let mut maps = vec![[0u8; 10]; size * size];
    for (i, _, c) in dots.iter().flatten() {
        maps[*i as usize] = *c;
        has[*i as usize] = true;
    }
    drop(dots);
    // Spread over the gaps, so nothing shines through at the seams.
    let mut edge: Vec<usize> = (0..size * size).filter(|i| has[*i]).collect();
    while !edge.is_empty() {
        let mut new = Vec::new();
        for i in edge {
            let (x, y) = (i % size, i / size);
            for (ok, j) in [
                (x > 0, i.wrapping_sub(1)),
                (x + 1 < size, i + 1),
                (y > 0, i.wrapping_sub(size)),
                (y + 1 < size, i + size),
            ] {
                if ok && !has[j] {
                    has[j] = true;
                    maps[j] = maps[i];
                    new.push(j);
                }
            }
        }
        edge = new;
    }
    let take = |a: usize| maps.iter().flat_map(|m| [m[a], m[a + 1], m[a + 2]]).collect::<Vec<u8>>();
    let mut home = vec![0; tri.len()];
    for (i, c) in all.iter().enumerate() {
        for f in &c.faces {
            home[*f] = i;
        }
    }
    let uv: Vec<[Vec2; 3]> = tri
        .iter()
        .enumerate()
        .map(|(t, v)| v.map(|i| place(&all[home[t]], at[i as usize]) / size as f32))
        .collect();
    // Corners of their own, with colour and part.
    let mut own = Mesh::default();
    for (t, v) in tri.iter().enumerate() {
        let n = own.at.len() as u32;
        let mid = v.iter().map(|i| at[*i as usize]).sum::<Vec3>() / 3.0;
        let near = f.near(mid, dot * 4.0 + f.size * 0.01);
        own.part.push(near.first().map_or(0, |g| f.part_at(*g, mid)) as u32);
        for (i, q) in v.iter().zip(uv[t]) {
            let e = ((q * size as f32).as_uvec2()).min(glam::UVec2::splat(size as u32 - 1));
            let m = maps[e.y as usize * size + e.x as usize];
            own.at.push(at[*i as usize]);
            own.paint.push(Paint {
                rgb: Vec3::new(m[0] as f32, m[1] as f32, m[2] as f32) / 255.0,
                rough: m[7] as f32 / 255.0,
                metal: m[8] as f32 / 255.0,
                glow: (m[6] == 0) as u8 as f32,
                clear: m[9] as f32 / 255.0,
                ..Paint::default()
            });
        }
        own.faces.push([n, n + 1, n + 2]);
        own.crease.push(48.0);
    }
    low.at.clear();
    Baked {
        mesh: own,
        normals,
        uv,
        size,
        colour: take(0),
        normal: take(3),
        shine: take(6),
        clear: maps.iter().map(|m| m[9]).collect(),
        dot,
    }
}

impl Baked {
    /// What a place on a face looks like: paint, which way it faces, and
    /// how open it is.
    pub fn look(&self, face: usize, w: [f32; 3]) -> (Paint, Vec3, f32) {
        let uv = self.uv[face];
        let q = (uv[0] * w[0] + uv[1] * w[1] + uv[2] * w[2]) * self.size as f32 - Vec2::splat(0.5);
        let f = q.floor();
        let t = q - f;
        let mut s = [0.0f32; 10];
        for (dx, dy, k) in [
            (0, 0, (1.0 - t.x) * (1.0 - t.y)),
            (1, 0, t.x * (1.0 - t.y)),
            (0, 1, (1.0 - t.x) * t.y),
            (1, 1, t.x * t.y),
        ] {
            let x = (f.x as i32 + dx).clamp(0, self.size as i32 - 1) as usize;
            let y = (f.y as i32 + dy).clamp(0, self.size as i32 - 1) as usize;
            s[9] += self.clear[y * self.size + x] as f32 * k / 255.0;
            let i = (y * self.size + x) * 3;
            for c in 0..3 {
                s[c] += self.colour[i + c] as f32 * k / 255.0;
                s[c + 3] += self.normal[i + c] as f32 * k / 255.0;
                s[c + 6] += self.shine[i + c] as f32 * k / 255.0;
            }
        }
        (
            Paint {
                rgb: Vec3::new(s[0], s[1], s[2]),
                rough: s[7],
                metal: s[8],
                glow: (s[6] < 0.05) as u8 as f32,
                clear: s[9],
                ..Paint::default()
            },
            (Vec3::new(s[3], s[4], s[5]) * 2.0 - Vec3::ONE).normalize_or(Vec3::Y),
            if s[6] < 0.05 { 1.0 } else { s[6] },
        )
    }
}
