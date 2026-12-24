//! Real models from files, as coloured faces of the same kind Clay makes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use glam::{Vec2, Vec3};

use crate::field::Paint;
use crate::mesh::Mesh;

/// A file's model: faces with colours baked in, and its pieces' names.
#[derive(Clone, Debug, Default)]
pub struct Original {
    pub mesh: Mesh,
    pub names: Vec<String>,
    /// Faces in the file, before they were cut up for their colours.
    pub faces: usize,
}

#[derive(Clone, Copy)]
struct Tri {
    p: [Vec3; 3],
    uv: Option<[Vec2; 3]>,
    c: [Vec3; 3],
    a: f32,
    tex: Option<usize>,
    part: u32,
}

const MOST: usize = 260_000;

/// Reads a glTF, GLB or OBJ. Up is y and the front is z, as glTF says;
/// here the front becomes forward.
pub fn load(path: &Path) -> Result<Original, String> {
    let src = voxel_mesh::Mesh::load(path)?;
    let turn = |p: Vec3| Vec3::new(p.z, p.y, -p.x);
    let mut tris: Vec<Tri> = Vec::new();
    for t in &src.triangles {
        let p = t.p.map(turn);
        if !p.iter().all(|p| p.is_finite()) || (p[1] - p[0]).cross(p[2] - p[0]).length() < 1e-14 {
            continue;
        }
        tris.push(Tri {
            p,
            uv: t.uv,
            c: t.color.map(|c| Vec3::new(c.x, c.y, c.z)),
            a: t.color[0].w,
            tex: t.texture,
            part: t.part,
        });
    }
    if tris.is_empty() {
        return Err("no faces with a size".into());
    }
    let faces = tris.len();
    let (lo, hi) = tris
        .iter()
        .flat_map(|t| t.p)
        .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
    let size = (hi - lo).max_element();
    let look = |t: &Tri, w: Vec3| -> (Vec3, f32) {
        let c = t.c[0] * w.x + t.c[1] * w.y + t.c[2] * w.z;
        match (t.tex, t.uv) {
            (Some(i), Some(uv)) => {
                let s = src.textures[i].sample(uv[0] * w.x + uv[1] * w.y + uv[2] * w.z);
                (
                    c * Vec3::new(s[0] as f32, s[1] as f32, s[2] as f32) / 255.0,
                    t.a * s[3] as f32 / 255.0,
                )
            }
            _ => (c, t.a),
        }
    };
    // Cut faces up where a picture on them changes, neighbours together.
    let small = size / 110.0;
    let key = |p: Vec3| ((p - lo) * (4e5 / size)).round().as_ivec3().to_array();
    for _ in 0..9 {
        let mut split: HashSet<([i32; 3], [i32; 3])> = HashSet::new();
        for t in tris.iter().filter(|t| t.tex.is_some()) {
            let longest = (0..3).map(|k| (t.p[k] - t.p[(k + 1) % 3]).length()).fold(0.0, f32::max);
            if longest < small {
                continue;
            }
            let third = 1.0 / 3.0;
            let spots = [
                Vec3::new(0.86, 0.07, 0.07),
                Vec3::new(0.07, 0.86, 0.07),
                Vec3::new(0.07, 0.07, 0.86),
                Vec3::splat(third),
                Vec3::new(0.46, 0.46, 0.08),
                Vec3::new(0.08, 0.46, 0.46),
                Vec3::new(0.46, 0.08, 0.46),
            ];
            let s = spots.map(|w| look(t, w).0);
            // What the corners alone would show there.
            let off = (3..7)
                .map(|i| {
                    (s[0] * spots[i].x + s[1] * spots[i].y + s[2] * spots[i].z - s[i])
                        .abs()
                        .max_element()
                })
                .fold(0.0, f32::max);
            if off < 0.07 {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (t.p[k], t.p[(k + 1) % 3]);
                if (a - b).length() > longest * 0.55 {
                    let (a, b) = (key(a), key(b));
                    split.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        if split.is_empty() || tris.len() + split.len() * 2 > MOST {
            break;
        }
        let mut out = Vec::with_capacity(tris.len() + split.len() * 2);
        for t in &tris {
            cut(t, &mut out, &|a, b| {
                let (a, b) = (key(a), key(b));
                split.contains(&if a < b { (a, b) } else { (b, a) })
            });
        }
        tris = out;
    }
    let mut mesh = Mesh::default();
    for t in &tris {
        let (_, a) = look(t, Vec3::splat(1.0 / 3.0));
        if a < 0.3 * t.a.min(1.0) || t.a < 0.04 {
            continue;
        }
        let n = mesh.at.len() as u32;
        for (k, p) in t.p.iter().enumerate() {
            let mut w = Vec3::splat(0.05);
            w[k] = 0.9;
            mesh.at.push(*p);
            mesh.paint.push(Paint {
                rgb: look(t, w).0,
                // Glass, as far as it is told for whole faces.
                clear: if t.a < 0.98 { 1.0 - t.a } else { 0.0 },
                ..Default::default()
            });
        }
        mesh.faces.push([n, n + 1, n + 2]);
        mesh.part.push(t.part);
        mesh.crease.push(40.0);
    }
    if mesh.faces.is_empty() {
        return Err("everything in it is see-through".into());
    }
    Ok(Original {
        mesh,
        names: src.parts,
        faces,
    })
}

fn cut(t: &Tri, out: &mut Vec<Tri>, split: &dyn Fn(Vec3, Vec3) -> bool) {
    // At most one cut a round on the longest marked side keeps faces well shaped;
    // the rest is cut when its turn comes.
    let marked: Vec<usize> = (0..3).filter(|&k| split(t.p[k], t.p[(k + 1) % 3])).collect();
    let Some(&k) = marked.iter().max_by(|a, b| {
        let l = |k: usize| (t.p[k] - t.p[(k + 1) % 3]).length();
        l(**a).total_cmp(&l(**b))
    }) else {
        out.push(*t);
        return;
    };
    let (i, j, o) = (k, (k + 1) % 3, (k + 2) % 3);
    let mid = |a: Vec3, b: Vec3| (a + b) * 0.5;
    let (mp, mc) = (mid(t.p[i], t.p[j]), mid(t.c[i], t.c[j]));
    let mu = t.uv.map(|u| (u[i] + u[j]) * 0.5);
    let make = |a: usize, first: bool| {
        let mut n = *t;
        let put = |n: &mut Tri, s: usize, p: Vec3, c: Vec3, u: Option<Vec2>| {
            n.p[s] = p;
            n.c[s] = c;
            if let (Some(uv), Some(u)) = (&mut n.uv, u) {
                uv[s] = u;
            }
        };
        let _ = a;
        if first {
            put(&mut n, j, mp, mc, mu);
        } else {
            put(&mut n, i, mp, mc, mu);
        }
        n
    };
    let _ = o;
    cut(&make(i, true), out, split);
    cut(&make(j, false), out, split);
}

/// Points that are the same place, as one number each.
pub fn weld(m: &Mesh) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let (lo, hi) = m.bounds();
    let k = 4e5 / (hi - lo).max_element().max(1e-9);
    let mut ids: HashMap<[i32; 3], u32> = HashMap::new();
    let mut at = Vec::new();
    let map: Vec<u32> =
        m.at.iter()
            .map(|p| {
                *ids.entry(((*p - lo) * k).round().as_ivec3().to_array()).or_insert_with(|| {
                    at.push(*p);
                    at.len() as u32 - 1
                })
            })
            .collect();
    (at, m.faces.iter().map(|f| f.map(|i| map[i as usize])).collect())
}
