//! How alike two models are, 0 to 100, on twelve measures.

use glam::Vec3;
use serde::Serialize;

use crate::draw::{View, plain};
use crate::mesh::{Mesh, spread};
use crate::noise::hash3;
use crate::skin::Skin;

#[derive(Clone, Debug, Serialize)]
pub struct Measure {
    pub name: &'static str,
    /// 0 to 100.
    pub score: f32,
    /// The measured number, in words.
    pub measured: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Likeness {
    /// 0 to 100 over all.
    pub score: f32,
    /// Form alone, without colour.
    pub form: f32,
    pub colour: f32,
    pub measures: Vec<Measure>,
}

/// A model made ready to be measured against.
pub struct Ready {
    pub mesh: Mesh,
    skin: Skin,
    /// Places on the surface, evenly strewn: place, way out, colour.
    spots: Vec<(Vec3, Vec3, Vec3)>,
    lo: Vec3,
    hi: Vec3,
    area: f32,
    fill: Option<Vec<bool>>,
}

pub fn as_skin(m: &Mesh) -> Skin {
    let colours = m
        .paint
        .iter()
        .map(|p| (p.rgb * 255.0).round().to_array().map(|v| v.clamp(0.0, 255.0) as u8))
        .collect();
    let faces = m.faces.iter().map(|f| f.map(|i| (i, i))).collect();
    Skin::new(m.at.clone(), faces, colours, 0.0, 40.0)
}

pub fn strew(m: &Mesh, n: usize) -> Vec<(Vec3, Vec3, Vec3)> {
    let areas: Vec<f32> = (0..m.faces.len()).map(|f| m.normal(f).length() * 0.5).collect();
    let all: f64 = areas.iter().map(|a| *a as f64).sum();
    let step = all / n as f64;
    let (mut sum, mut next, mut out) = (0.0f64, step * 0.5, Vec::with_capacity(n));
    for (f, a) in areas.iter().enumerate() {
        sum += *a as f64;
        while next < sum && out.len() < n {
            let k = out.len() as i32;
            let (mut u, mut v) = (hash3(k, 1, 0, 7), hash3(k, 2, 0, 7));
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let c = m.corners(f);
            let p = m.faces[f].map(|i| m.paint[i as usize].rgb);
            out.push((
                c[0] + (c[1] - c[0]) * u + (c[2] - c[0]) * v,
                m.normal(f).normalize_or_zero(),
                p[0] + (p[1] - p[0]) * u + (p[2] - p[0]) * v,
            ));
            next += step;
        }
    }
    out
}

const SPOTS: usize = 6000;
const GRID: i32 = 40;

impl Ready {
    pub fn new(mesh: Mesh) -> Ready {
        let skin = as_skin(&mesh);
        let (lo, hi) = mesh.bounds();
        let area = (0..mesh.faces.len()).map(|f| mesh.normal(f).length() * 0.5).sum();
        Ready {
            spots: strew(&mesh, SPOTS),
            skin,
            lo,
            hi,
            area,
            fill: None,
            mesh,
        }
    }

    /// Which cells of a grid over `lo..hi` are inside.
    fn filled(&self, lo: Vec3, size: f32) -> Vec<bool> {
        spread((0..GRID).collect(), |y| {
            let mut v = Vec::new();
            for z in 0..GRID {
                for x in 0..GRID {
                    let p = lo + (Vec3::new(x as f32, y as f32, z as f32) + Vec3::splat(0.5)) * size / GRID as f32;
                    let out = p.cmplt(self.lo).any() || p.cmpgt(self.hi).any();
                    v.push(!out && self.skin.winding(p).abs() > 0.5);
                }
            }
            v
        })
        .concat()
    }

    pub fn volume_share(&self) -> f32 {
        let v = self.filled(self.lo, (self.hi - self.lo).max_element());
        v.iter().filter(|v| **v).count() as f32 / v.len() as f32
    }
}

pub fn lab(c: Vec3) -> Vec3 {
    let l = c.clamp(Vec3::ZERO, Vec3::ONE).powf(2.2);
    let x = (0.4124 * l.x + 0.3576 * l.y + 0.1805 * l.z) / 0.9505;
    let y = 0.2126 * l.x + 0.7152 * l.y + 0.0722 * l.z;
    let z = (0.0193 * l.x + 0.1192 * l.y + 0.9505 * l.z) / 1.089;
    let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    Vec3::new(116.0 * f(y) - 16.0, 500.0 * (f(x) - f(y)), 200.0 * (f(y) - f(z)))
}

fn fall(v: f32, half: f32) -> f32 {
    100.0 * 0.5f32.powf((v / half).max(0.0))
}

pub fn compare(ours: &Ready, real: &Ready) -> Likeness {
    let size = (real.hi - real.lo).max_element().max(1e-9);
    let look = |a: &Ready, b: &Ready| -> Vec<(f32, f32, f32)> {
        spread(a.spots.chunks(500).collect(), |c| {
            c.iter()
                .map(|(p, n, col)| {
                    let Some((d, f, w)) = b.skin.nearest(*p) else {
                        return (1.0, 90.0, 100.0);
                    };
                    let m = b.mesh.normal(f).normalize_or_zero();
                    // Faces seen from both sides count the same either way.
                    let turn = n.dot(m).abs().min(1.0).acos().to_degrees();
                    let t = b.mesh.faces[f].map(|i| b.mesh.paint[i as usize].rgb);
                    let c = t[0] * w.x + t[1] * w.y + t[2] * w.z;
                    (d / size * 100.0, turn, (lab(*col) - lab(c)).length())
                })
                .collect::<Vec<_>>()
        })
        .concat()
    };
    let (ab, ba) = (look(ours, real), look(real, ours));
    let mean = |v: &[(f32, f32, f32)], k: usize| v.iter().map(|x| [x.0, x.1, x.2][k]).sum::<f32>() / v.len().max(1) as f32;
    let both = |k: usize| (mean(&ab, k) + mean(&ba, k)) * 0.5;
    let within = |v: &[(f32, f32, f32)], d: f32| v.iter().filter(|x| x.0 < d).count() as f32 / v.len().max(1) as f32;
    let (pr, re) = (within(&ab, 1.0), within(&ba, 1.0));
    let f1 = 2.0 * pr * re / (pr + re).max(1e-6);
    let far = |v: &[(f32, f32, f32)]| {
        let mut d: Vec<f32> = v.iter().map(|x| x.0).collect();
        d.sort_by(f32::total_cmp);
        d.get(d.len() * 95 / 100).copied().unwrap_or(0.0)
    };
    let worst = far(&ab).max(far(&ba));

    // From eight sides, both in the same frame.
    let lo = real.lo.min(ours.lo);
    let hi = real.hi.max(ours.hi);
    let views: Vec<(f32, f32)> = vec![
        (0.0, 0.0),
        (90.0, 0.0),
        (180.0, 0.0),
        (270.0, 0.0),
        (35.0, 20.0),
        (145.0, 20.0),
        (0.0, 85.0),
        (215.0, -20.0),
    ];
    let seen = spread(views, |(yaw, pitch)| {
        let v = View {
            yaw,
            pitch,
            width: 160,
            height: 160,
            frame: Some((lo, hi)),
            ..View::default()
        };
        let (a, b) = (plain(&ours.mesh, &v), plain(&real.mesh, &v));
        let (mut both, mut any, mut deep, mut lines, mut nl) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let edge = |m: &[Option<(Vec3, Vec3, f32)>], i: usize| -> Option<f32> {
            let c = m[i]?;
            let r = m.get(i + 1).copied().flatten();
            let d = m.get(i + 160).copied().flatten();
            let f = |o: Option<(Vec3, Vec3, f32)>| o.map_or(1.0, |o| 1.0 - o.1.dot(c.1).abs().min(1.0));
            Some(f(r).max(f(d)).min(1.0))
        };
        for i in 0..a.len() {
            match (a[i], b[i]) {
                (Some(x), Some(y)) => {
                    both += 1.0;
                    any += 1.0;
                    deep += ((x.2 - y.2).abs() / size * 100.0).min(20.0);
                }
                (None, None) => {}
                _ => any += 1.0,
            }
            if let (Some(p), Some(q)) = (edge(&a, i), edge(&b, i)) {
                lines += (p - q).abs();
                nl += p.max(q);
            }
        }
        (if any > 0.0 { both / any } else { 1.0 }, deep / both.max(1.0), lines / nl.max(1.0))
    });
    let n = seen.len() as f32;
    let outline = seen.iter().map(|s| s.0).sum::<f32>() / n;
    let depth = seen.iter().map(|s| s.1).sum::<f32>() / n;
    let lines = seen.iter().map(|s| s.2).sum::<f32>() / n;

    let cube = (hi - lo).max_element();
    let (va, vb) = (ours.filled(lo, cube), ours_or(real, lo, cube));
    let (mut i, mut u, mut na, mut nb) = (0, 0, 0, 0);
    for (a, b) in va.iter().zip(&vb) {
        i += (*a && *b) as i32;
        u += (*a || *b) as i32;
        na += *a as i32;
        nb += *b as i32;
    }
    // Models that are only sheets have no inside to compare.
    let solid = (nb > 60).then(|| i as f32 / u.max(1) as f32);
    let volume = (nb > 60).then(|| (na as f32 / nb as f32).max(1e-3).ln().abs());

    let bins = |r: &Ready| {
        let mut h = vec![0.0f32; 8 * 8 * 8];
        for (_, _, c) in &r.spots {
            let l = lab(*c);
            // Shared with the next bins, so a hair's difference is no jump.
            let q = [l.x / 100.0, (l.y + 80.0) / 160.0, (l.z + 80.0) / 160.0].map(|v| (v * 8.0 - 0.5).clamp(0.0, 7.0));
            for k in 0..8 {
                let (mut at, mut w) = (0, 1.0 / r.spots.len() as f32);
                for (j, v) in q.iter().enumerate() {
                    let (i, f) = ((v.floor() as usize).min(6), v - v.floor().min(6.0));
                    let up = k >> j & 1;
                    at = at * 8 + i + up;
                    w *= if up == 1 { f } else { 1.0 - f };
                }
                h[at] += w;
            }
        }
        h
    };
    let (ha, hb) = (bins(ours), bins(real));
    let palette: f32 = ha.iter().zip(&hb).map(|(a, b)| (a - b).abs()).sum::<f32>() * 0.5;
    let (ea, eb) = (ours.hi - ours.lo, real.hi - real.lo);
    let sizes = ((ea - eb).abs() / size * 100.0).max_element();
    let area = (ours.area / real.area.max(1e-12)).max(1e-3).ln().abs();

    let mut m = vec![
        (
            "distance",
            fall(both(0), 1.0),
            2.0,
            format!("surfaces {:.2}% of the size apart on average", both(0)),
        ),
        ("coverage", f1 * 100.0, 1.5, format!("{:.0}% of the surface within 1%", f1 * 100.0)),
        ("worst", fall(worst, 3.0), 1.0, format!("95% of the surface within {worst:.2}%")),
        (
            "directions",
            fall(both(1), 28.0),
            1.0,
            format!("surfaces face {:.0} degrees apart on average", both(1)),
        ),
        (
            "outline",
            outline * 100.0,
            1.5,
            format!("outlines overlap {:.0}% over 8 views", outline * 100.0),
        ),
        (
            "depth",
            fall(depth, 2.5),
            1.0,
            format!("{depth:.2}% nearer or farther on average, as seen"),
        ),
        (
            "edges",
            100.0 * (1.0 - lines).max(0.0),
            0.7,
            format!("{:.0}% of edges and creases where they should be", 100.0 * (1.0 - lines)),
        ),
        ("size", fall(sizes, 5.0), 1.0, format!("box off by {sizes:.1}%")),
        (
            "area",
            fall(area, 0.35),
            0.5,
            format!("{:.0}% of the surface area", ours.area / real.area.max(1e-12) * 100.0),
        ),
        (
            "colour",
            fall(both(2), 18.0),
            2.0,
            format!("colours {:.1} apart (2 can just be seen, 20 is another colour)", both(2)),
        ),
        (
            "palette",
            100.0 * (1.0 - palette),
            1.0,
            format!("{:.0}% of the colours shared", 100.0 * (1.0 - palette)),
        ),
    ];
    match (solid, volume) {
        (Some(s), Some(v)) => m.push((
            "solid",
            100.0 * s.powf(0.7) * (0.5 + fall(v, 0.35) / 200.0),
            1.5,
            format!("insides overlap {:.0}%", s * 100.0),
        )),
        _ => m.push(("solid", 100.0, 0.0, "only thin sheets: nothing inside to compare".into())),
    }
    let sum = |f: &dyn Fn(&str) -> bool| {
        let v: Vec<_> = m.iter().filter(|x| f(x.0)).collect();
        v.iter().map(|x| x.1 * x.2).sum::<f32>() / v.iter().map(|x| x.2).sum::<f32>().max(1e-6)
    };
    let tint = |n: &str| n == "colour" || n == "palette";
    Likeness {
        score: sum(&|_| true),
        form: sum(&|n| !tint(n)),
        colour: sum(&tint),
        measures: m
            .into_iter()
            .map(|(name, score, _, measured)| Measure { name, score, measured })
            .collect(),
    }
}

fn ours_or(r: &Ready, lo: Vec3, cube: f32) -> Vec<bool> {
    r.fill.clone().unwrap_or_else(|| r.filled(lo, cube))
}
