//! Pictures of a movement: a body of rounded limbs on a checked floor with
//! a shadow, drawn on the processor. Frames are RGB bytes.

use glam::{DQuat, DVec2, DVec3};

use crate::body::{Body, Side, side, stem};
use crate::motion::{Motion, Placed};

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: DVec3,
    pub look: DVec3,
    pub fov_deg: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub trunk: [f64; 3],
    pub left: [f64; 3],
    pub right: [f64; 3],
}

/// Ours: warm; the original: cool. Left limbs are darker, to tell them apart.
pub const OURS: Look = Look {
    trunk: [0.95, 0.62, 0.28],
    left: [0.72, 0.38, 0.18],
    right: [1.0, 0.76, 0.42],
};
pub const ORIGINAL: Look = Look {
    trunk: [0.42, 0.66, 0.92],
    left: [0.24, 0.42, 0.68],
    right: [0.60, 0.80, 0.98],
};

struct Limb {
    a: DVec3,
    b: DVec3,
    ra: f64,
    rb: f64,
    c: [f64; 3],
}

fn limbs(body: &Body, p: &Placed, look: &Look) -> Vec<Limb> {
    let h = body.height();
    let human = body.kind == "human";
    let mut out = Vec::new();
    let thick = |name: &str| -> f64 {
        let k = match stem(name) {
            "hips" => 0.062,
            "spine" => 0.066,
            "chest" => 0.070,
            "neck" => 0.030,
            "head" => 0.055,
            "collar" => 0.040,
            "arm" => 0.029,
            "elbow" => 0.023,
            "hand" => 0.019,
            "leg" => 0.044,
            "knee" => 0.031,
            "foot" => 0.022,
            "toe" => 0.018,
            _ => 0.025,
        };
        k * h * if human { 1.0 } else { 0.9 }
    };
    for (i, b) in body.bones.iter().enumerate() {
        let c = match side(&b.name) {
            Side::Left => look.left,
            Side::Right => look.right,
            Side::Middle => look.trunk,
        };
        let r = thick(&b.name);
        for k in body.children(i) {
            let n = &body.bones[k].name;
            // Side joints join the trunk inside it.
            let rb = if side(n) != Side::Middle && side(&b.name) == Side::Middle {
                thick(n)
            } else {
                thick(n).max(r * 0.75)
            };
            out.push(Limb {
                a: p.at[i],
                b: p.at[k],
                ra: r.min(rb * 1.6),
                rb,
                c,
            });
        }
        if let Some(t) = b.tip.filter(|t| t.length() > 1e-6) {
            let mut end = p.at[i] + p.rot[i] * t;
            let mut start = p.at[i];
            let mut rr = r;
            if human && stem(&b.name) == "head" {
                let d = (end - start).normalize_or_zero();
                start += d * r * 0.7;
                end = start + d * r * 0.55;
                rr = r * 1.05;
            }
            out.push(Limb {
                a: start,
                b: end,
                ra: rr,
                rb: rr * 0.9,
                c,
            });
        }
    }
    for t in &body.held {
        out.push(Limb {
            a: t.end(p),
            b: t.tip(p),
            ra: 0.008 * h,
            rb: 0.004 * h,
            c: [0.86, 0.88, 0.92],
        });
    }
    out
}

/// Ray against a capsule with a radius between its two ends'.
fn hit(o: DVec3, d: DVec3, l: &Limb) -> Option<(f64, DVec3)> {
    let ba = l.b - l.a;
    let oa = o - l.a;
    let r = l.ra;
    let baba = ba.dot(ba);
    let mut best: Option<(f64, DVec3)> = None;
    let mut take = |t: f64, n: DVec3| {
        if t > 1e-6 && best.is_none_or(|b| t < b.0) {
            best = Some((t, n));
        }
    };
    let ball = |c: DVec3, r: f64| -> Option<(f64, DVec3)> {
        let oc = o - c;
        let b = oc.dot(d);
        let q = b * b - (oc.dot(oc) - r * r);
        (q > 0.0).then(|| {
            let t = -b - q.sqrt();
            (t, (oc + d * t) / r)
        })
    };
    if let Some((t, n)) = ball(l.a, r) {
        take(t, n);
    }
    if let Some((t, n)) = ball(l.b, l.rb) {
        take(t, n);
    }
    if baba > 1e-9 {
        // Round cone (after Quilez).
        let rr = l.ra - l.rb;
        let (m1, m2) = (baba, oa.dot(ba));
        let (m3, m5) = (d.dot(ba), oa.dot(d));
        let m6 = oa.dot(oa);
        let d2 = m1 - rr * rr;
        let k2 = d2 - m3 * m3;
        let k1 = d2 * m5 - m2 * m3 + rr * l.ra * m3;
        let k0 = d2 * m6 - m2 * m2 + 2.0 * rr * l.ra * m2 - m1 * l.ra * l.ra;
        let q = k1 * k1 - k0 * k2;
        if q > 0.0 && k2.abs() > 1e-12 {
            let t = (-q.sqrt() - k1) / k2;
            let y = m2 - l.ra * rr + t * m3;
            if y > 0.0 && y < d2 {
                let n = ((oa + d * t) * d2 - ba * y).normalize_or_zero();
                take(t, n);
            }
        }
    }
    best
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            rgb: vec![0; w * h * 3],
        }
    }
}

/// Draw one placed body into the rectangle `x0..x0+w` of the canvas.
pub fn frame(c: &mut Canvas, x0: usize, w: usize, body: &Body, p: &Placed, cam: &Camera, look: &Look) {
    let h = c.h;
    let f = (cam.look - cam.eye).normalize();
    let right = f.cross(DVec3::Y).normalize();
    let up = right.cross(f);
    let k = (cam.fov_deg.to_radians() / 2.0).tan() / (h as f64 / 2.0);
    let limbs = limbs(body, p, look);
    let sun = DVec3::new(0.35, 0.85, 0.4).normalize();
    // Where each limb is on the screen, so most pixels skip it.
    let screen = |q: DVec3| {
        let v = q - cam.eye;
        let z = v.dot(f).max(0.05);
        (
            DVec2::new(v.dot(right) / z / k + w as f64 / 2.0, h as f64 / 2.0 - v.dot(up) / z / k),
            z,
        )
    };
    let boxes: Vec<[f64; 4]> = limbs
        .iter()
        .map(|l| {
            let ((a, za), (b, zb)) = (screen(l.a), screen(l.b));
            let r = l.ra.max(l.rb) / za.min(zb) / k * 1.1 + 2.0;
            [a.x.min(b.x) - r, a.y.min(b.y) - r, a.x.max(b.x) + r, a.y.max(b.y) + r]
        })
        .collect();
    let shadow: Vec<(DVec2, f64)> = limbs
        .iter()
        .map(|l| {
            let m = (l.a + l.b) / 2.0;
            let g = m - sun * (m.y / sun.y);
            (DVec2::new(g.x, g.z), (l.a.distance(l.b) / 2.0 + l.ra) * 1.6)
        })
        .collect();
    let shade = |px: f64, py: f64| -> DVec3 {
        let d = (f + right * ((px - w as f64 / 2.0) * k) + up * ((h as f64 / 2.0 - py) * k)).normalize();
        let mut best: Option<(f64, DVec3, [f64; 3])> = None;
        for (l, b) in limbs.iter().zip(&boxes) {
            if px < b[0] || py < b[1] || px > b[2] || py > b[3] {
                continue;
            }
            if let Some((t, n)) = hit(cam.eye, d, l)
                && best.is_none_or(|x| t < x.0)
            {
                best = Some((t, n, l.c));
            }
        }
        let sky = DVec3::new(0.086, 0.098, 0.125).lerp(DVec3::new(0.17, 0.19, 0.24), (1.0 - (d.y + 0.35)).clamp(0.0, 1.0));
        if let Some((_, n, c)) = best {
            let l = n.dot(sun).max(0.0) * 0.75 + 0.30 + 0.12 * n.y + 0.18 * (1.0 + n.dot(d)).powi(3);
            return DVec3::from_array(c) * l;
        }
        if d.y < -1e-4 {
            let t = -cam.eye.y / d.y;
            let g = cam.eye + d * t;
            let tile = (g.x.floor() + g.z.floor()).rem_euclid(2.0);
            let mut col = if tile < 1.0 { DVec3::splat(0.215) } else { DVec3::splat(0.26) } * DVec3::new(0.95, 1.0, 1.1);
            let q = DVec2::new(g.x, g.z);
            let mut s = 0.0;
            for ((c, r), l) in shadow.iter().zip(&limbs) {
                if q.distance(*c) < *r {
                    // The floor point's ray to the sun, against the limb.
                    if hit(g, sun, l).is_some() {
                        s = 0.55;
                        break;
                    }
                }
            }
            col *= 1.0 - s;
            let far = (t / (cam.eye.distance(cam.look) * 3.5)).clamp(0.0, 1.0);
            return col.lerp(sky, far * far);
        }
        sky
    };
    for y in 0..h {
        for x in 0..w {
            // Four samples only where a limb may be; the floor is smooth.
            let near = boxes
                .iter()
                .any(|b| (x as f64) >= b[0] && (y as f64) >= b[1] && (x as f64) <= b[2] && (y as f64) <= b[3]);
            let mut s = DVec3::ZERO;
            if near {
                for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    s += shade(x as f64 + dx, y as f64 + dy);
                }
                s /= 4.0;
            } else {
                s = shade(x as f64 + 0.5, y as f64 + 0.5);
            }
            let o = (y * c.w + x0 + x) * 3;
            for (i, v) in s.to_array().into_iter().enumerate() {
                c.rgb[o + i] = (v.clamp(0.0, 1.0).powf(1.0 / 1.6) * 255.0) as u8;
            }
        }
    }
}

/// A camera that sees the whole movement from the side and a little in
/// front, following the hips when it travels far.
pub fn cameras(m: &Motion, aspect: f64) -> Vec<Camera> {
    let placed = m.all_placed();
    let hips: Vec<DVec3> = placed.iter().map(|p| p.at[0]).collect();
    let n = hips.len().max(1);
    let size = m.body.height();
    // Smooth follow.
    let w = (0.5 * m.fps) as usize;
    let mid: Vec<DVec3> = (0..hips.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(w), (i + w + 1).min(hips.len()));
            let s = hips[a..b].iter().copied().sum::<DVec3>() / (b - a) as f64;
            DVec3::new(s.x, 0.0, s.z)
        })
        .collect();
    // How wide and high the body gets around that point.
    let (mut wide, mut top) = (0.4 * size, size);
    for (p, c) in placed.iter().zip(&mid) {
        for i in 0..m.body.bones.len() {
            let e = p.end(&m.body, i);
            wide = wide.max(DVec2::new(e.x - c.x, e.z - c.z).length());
            top = top.max(e.y);
        }
        for t in &m.body.held {
            let e = t.tip(p);
            wide = wide.max(DVec2::new(e.x - c.x, e.z - c.z).length());
            top = top.max(e.y);
        }
    }
    // Seen from the side it faces most of the time.
    let face: DVec3 = placed.iter().map(|p| p.rot[0] * DVec3::X).sum::<DVec3>() / n as f64;
    let yaw = if DVec2::new(face.x, face.z).length() > 0.3 {
        face.z.atan2(face.x)
    } else {
        0.0
    };
    let dir = DQuat::from_rotation_y(-yaw) * DVec3::new(0.62, 0.0, 0.78);
    let fov: f64 = 32.0;
    let half = (fov.to_radians() / 2.0).tan();
    let dist = ((top * 0.56) / half).max(wide * 1.02 / (half * aspect)) + size * 0.25;
    mid.iter()
        .map(|c| {
            let look = *c + DVec3::Y * top * 0.47;
            Camera {
                eye: look + dir * dist + DVec3::Y * dist * 0.13,
                look,
                fov_deg: fov,
            }
        })
        .collect()
}
