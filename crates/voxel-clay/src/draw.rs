//! Pictures of a model, drawn in plain code: the same light for ours and
//! for an original, so the two can be compared.

use glam::{Vec2, Vec3};

use crate::mesh::{Mesh, spread};
use crate::style::Style;

/// Where it is seen from.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Degrees around: 0 from the front, 90 from its right side, 180 behind.
    pub yaw: f32,
    /// Degrees above.
    pub pitch: f32,
    pub width: usize,
    pub height: usize,
    /// What has to fit in the picture: lowest and highest corner.
    pub frame: Option<(Vec3, Vec3)>,
    pub ground: bool,
    /// Background: top and bottom.
    pub back: (Vec3, Vec3),
    /// Pixels worked out per pixel shown, each way.
    pub smooth: usize,
}

impl Default for View {
    fn default() -> Self {
        View {
            yaw: 32.0,
            pitch: 14.0,
            width: 640,
            height: 640,
            frame: None,
            ground: true,
            back: (Vec3::new(0.93, 0.94, 0.96), Vec3::new(0.74, 0.77, 0.82)),
            smooth: 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

fn lin(c: Vec3) -> Vec3 {
    c.powf(2.2)
}

struct Cam {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    ahead: Vec3,
    zoom: f32,
    mid: Vec2,
}

impl Cam {
    /// Picture place and depth.
    fn see(&self, p: Vec3) -> Vec3 {
        let v = p - self.eye;
        let d = v.dot(self.ahead);
        let k = self.zoom / d.max(1e-6);
        Vec3::new(self.mid.x + v.dot(self.right) * k, self.mid.y - v.dot(self.up) * k, d)
    }
}

fn camera(v: &View, m: &Mesh, w: usize, h: usize) -> Cam {
    let (lo, hi) = v.frame.unwrap_or_else(|| m.bounds());
    let mid = (lo + hi) * 0.5;
    let (sy, cy) = v.yaw.to_radians().sin_cos();
    let (sp, cp) = v.pitch.to_radians().sin_cos();
    let out = Vec3::new(cy * cp, sp, sy * cp);
    let ahead = -out;
    let right = ahead.cross(Vec3::Y).normalize_or(Vec3::Z);
    let up = right.cross(ahead);
    let r = ((hi - lo).length() * 0.5).max(1e-6);
    let fov = 26f32.to_radians();
    let zoom = 1.0 / (fov * 0.5).tan();
    let eye = mid + out * r * zoom * 1.25;
    let mut c = Cam {
        eye,
        right,
        up,
        ahead,
        zoom: 1.0,
        mid: Vec2::ZERO,
    };
    // Fit the corners of the frame, not the ball around it.
    let (mut a, mut b) = (Vec2::MAX, Vec2::MIN);
    for i in 0..8 {
        let q = c.see(Vec3::new([lo.x, hi.x][i & 1], [lo.y, hi.y][i >> 1 & 1], [lo.z, hi.z][i >> 2]));
        a = a.min(Vec2::new(q.x, q.y));
        b = b.max(Vec2::new(q.x, q.y));
    }
    let e = b - a;
    c.zoom = (w as f32 * 0.86 / e.x).min(h as f32 * 0.86 / e.y);
    c.mid = Vec2::new(w as f32, h as f32) * 0.5 - (a + b) * 0.5 * c.zoom;
    c
}

#[derive(Clone, Copy)]
struct Px {
    depth: f32,
    face: u32,
    w: Vec2,
}

/// Calls `hit(x, y, depth, weights)` for pixels of a face in rows `y0..y1`.
fn fill(p: [Vec3; 3], w: usize, y0: usize, y1: usize, mut hit: impl FnMut(usize, usize, f32, Vec2)) {
    let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
    if area.abs() < 1e-9 || p.iter().any(|q| q.z <= 1e-5) {
        return;
    }
    let ys = p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.y), b.max(q.y)));
    let xs = p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.x), b.max(q.x)));
    let (ya, yb) = (
        (ys.0.floor().max(y0 as f32)) as usize,
        (ys.1.ceil().min(y1 as f32).max(0.0)) as usize,
    );
    let (xa, xb) = ((xs.0.floor().max(0.0)) as usize, (xs.1.ceil().min(w as f32).max(0.0)) as usize);
    let inv = 1.0 / area;
    for y in ya..yb {
        for x in xa..xb {
            let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let b = ((q.x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (q.y - p[0].y)) * inv;
            let c = ((p[1].x - p[0].x) * (q.y - p[0].y) - (q.x - p[0].x) * (p[1].y - p[0].y)) * inv;
            if b < 0.0 || c < 0.0 || b + c > 1.0 {
                continue;
            }
            let a = 1.0 - b - c;
            // Straight in space, not in the picture.
            let iz = a / p[0].z + b / p[1].z + c / p[2].z;
            hit(x, y, 1.0 / iz, Vec2::new(b / p[1].z / iz, c / p[2].z / iz));
        }
    }
}

/// Whether one sees through a face.
fn is_clear(m: &Mesh, f: usize) -> bool {
    m.faces[f].iter().map(|v| m.paint[*v as usize].clear).sum::<f32>() > 0.03
}

/// The nearest of the faces that `show(face, pixel, depth)` lets through.
fn raster(
    m: &Mesh,
    at: &(impl Fn(Vec3) -> Vec3 + Sync),
    w: usize,
    h: usize,
    show: &(impl Fn(usize, usize, f32) -> bool + Sync),
) -> Vec<Px> {
    let pts: Vec<Vec3> = m.at.iter().map(|p| at(*p)).collect();
    let bands = 8usize;
    let step = h.div_ceil(bands);
    let rows = spread((0..bands).collect(), |b| {
        let (y0, y1) = ((b * step).min(h), ((b + 1) * step).min(h));
        let mut out = vec![
            Px {
                depth: f32::MAX,
                face: u32::MAX,
                w: Vec2::ZERO
            };
            w * (y1 - y0)
        ];
        for (i, f) in m.faces.iter().enumerate() {
            fill(f.map(|v| pts[v as usize]), w, y0, y1, |x, y, d, bc| {
                let q = &mut out[(y - y0) * w + x];
                if d < q.depth && show(i, y * w + x, d) {
                    *q = Px {
                        depth: d,
                        face: i as u32,
                        w: bc,
                    };
                }
            });
        }
        out
    });
    rows.concat()
}

fn sky(n: Vec3) -> Vec3 {
    let t = n.y * 0.5 + 0.5;
    Vec3::new(0.30, 0.27, 0.25).lerp(Vec3::new(0.72, 0.80, 0.95), t * t * (3.0 - 2.0 * t))
}

/// What a polished surface mirrors when it looks along `d`: a pale sky that
/// deepens upward, far hills, and the ground. The rougher, the softer.
fn world(d: Vec3, rough: f32) -> Vec3 {
    let soft = 0.012 + rough * 0.25 + rough * rough * 0.9;
    let over = |t: f32| {
        let t = (t / soft * 0.5 + 0.5).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let high = d.y.max(0.0).powf(0.7);
    let above = Vec3::new(1.0, 1.0, 0.99).lerp(Vec3::new(0.42, 0.53, 0.74), high);
    let low = (-d.y).max(0.0).sqrt();
    let below = Vec3::new(0.62, 0.60, 0.57).lerp(Vec3::new(0.10, 0.095, 0.09), low);
    let round = d.z.atan2(d.x);
    let hills = 0.075 + 0.03 * (round * 3.0).sin() + 0.018 * (round * 7.0 + 1.0).sin();
    let far = over(d.y) * (1.0 - over(d.y - hills)) / (1.0 + rough * 5.0);
    below.lerp(above, over(d.y)).lerp(Vec3::new(0.10, 0.115, 0.12), far * 0.85)
}

/// Which pixels show the model: true where it is.
pub fn cover(m: &Mesh, v: &View) -> (Vec<bool>, Vec<f32>) {
    let c = camera(v, m, v.width, v.height);
    let p = raster(m, &|q| c.see(q), v.width, v.height, &|_, _, _| true);
    (p.iter().map(|p| p.face != u32::MAX).collect(), p.iter().map(|p| p.depth).collect())
}

/// The face each pixel shows, `u32::MAX` where there is none.
pub fn seen(m: &Mesh, v: &View) -> Vec<u32> {
    let c = camera(v, m, v.width, v.height);
    raster(m, &|q| c.see(q), v.width, v.height, &|_, _, _| true)
        .iter()
        .map(|p| p.face)
        .collect()
}

/// [`seen`] through all that is clear.
pub fn seen_solid(m: &Mesh, v: &View) -> Vec<u32> {
    let c = camera(v, m, v.width, v.height);
    let clear: Vec<bool> = (0..m.faces.len()).map(|f| is_clear(m, f)).collect();
    raster(m, &|q| c.see(q), v.width, v.height, &|f, _, _| !clear[f])
        .iter()
        .map(|p| p.face)
        .collect()
}

/// Colour, normal and cover without any light: for measuring.
pub fn plain(m: &Mesh, v: &View) -> Vec<Option<(Vec3, Vec3, f32)>> {
    let c = camera(v, m, v.width, v.height);
    raster(m, &|q| c.see(q), v.width, v.height, &|_, _, _| true)
        .iter()
        .map(|p| {
            (p.face != u32::MAX).then(|| {
                let f = m.faces[p.face as usize];
                let a = 1.0 - p.w.x - p.w.y;
                let col = m.paint[f[0] as usize].rgb * a + m.paint[f[1] as usize].rgb * p.w.x + m.paint[f[2] as usize].rgb * p.w.y;
                (col, m.normal(p.face as usize).normalize_or_zero(), p.depth)
            })
        })
        .collect()
}

pub fn draw(m: &Mesh, v: &View, style: &Style) -> Picture {
    draw_with(m, v, style, None)
}

/// A baked model, with all its fine detail.
pub fn draw_baked(b: &crate::bake::Baked, v: &View, style: &Style) -> Picture {
    draw_with(&b.mesh, v, style, Some(b))
}

fn draw_with(m: &Mesh, v: &View, style: &Style, baked: Option<&crate::bake::Baked>) -> Picture {
    let k = v.smooth.max(1);
    let (w, h) = (v.width * k, v.height * k);
    let (lo, hi) = v.frame.unwrap_or_else(|| m.bounds());
    let size = (hi - lo).length().max(1e-6);
    let floor = m.bounds().0.y;
    // The floor is a big flat shape that only shows shadows.
    let mut all = m.clone();
    let shown = m.faces.len() as u32;
    // Seen from below, a floor would hide everything.
    if v.ground && v.pitch >= 0.0 {
        let mid = (lo + hi) * 0.5;
        let r = size * 1.7;
        let n = all.at.len() as u32;
        for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (1.0, -1.0)] {
            all.at.push(Vec3::new(mid.x + x * r, floor - size * 1e-4, mid.z + z * r));
            all.paint.push(Default::default());
        }
        for f in [[n, n + 1, n + 2], [n, n + 2, n + 3]] {
            all.faces.push(f);
            all.part.push(u32::MAX);
            all.crease.push(1.0);
        }
    }
    let cam = camera(v, m, w, h);
    let clear: Vec<bool> = (0..all.faces.len()).map(|f| f < m.faces.len() && is_clear(m, f)).collect();
    let px = raster(&all, &|p| cam.see(p), w, h, &|f, _, _| !clear[f]);
    let normals = baked.map_or_else(|| m.normals(), |b| b.normals.clone());
    // Light from the upper left of the viewer, a little in front.
    let sun = (-cam.ahead * 0.62 - cam.right * 0.62 + Vec3::Y * 0.95).normalize();
    // What the sun sees.
    let sw = 1100usize;
    let (sr, su) = {
        let r = sun.cross(Vec3::Y).normalize_or(Vec3::X);
        (r, r.cross(sun))
    };
    let (mlo, mhi) = m.bounds();
    let mc = (mlo + mhi) * 0.5;
    let mr = (mhi - mlo).length() * 0.5 + 1e-6;
    let see = |p: Vec3| {
        let q = p - mc;
        Vec3::new(
            (q.dot(sr) / mr * 0.5 + 0.5) * sw as f32,
            (q.dot(su) / mr * 0.5 + 0.5) * sw as f32,
            mr * 3.0 - q.dot(sun),
        )
    };
    // Light goes through what is clear.
    let shade = raster(m, &see, sw, sw, &|f, _, _| !clear[f]);
    let lit = |p: Vec3, n: Vec3| -> f32 {
        let q = see(p + n * mr * 0.006);
        let mut sum = 0.0;
        let soft = 1.6;
        for i in -2..=2 {
            for j in -2..=2 {
                let (x, y) = (q.x + i as f32 * soft, q.y + j as f32 * soft);
                let ok =
                    x < 0.0 || y < 0.0 || x >= sw as f32 || y >= sw as f32 || shade[y as usize * sw + x as usize].depth > q.z - mr * 0.004;
                sum += ok as u8 as f32;
            }
        }
        sum / 25.0
    };
    // Nearby things take light away: felt from the depth around a pixel.
    let reach = size * 0.055;
    let open = |x: usize, y: usize, p: Vec3, n: Vec3, d: f32| -> f32 {
        let r = (reach * cam.zoom / d).max(2.0);
        let turn = crate::noise::hash3(x as i32 % 4, y as i32 % 4, 0, 5) * std::f32::consts::TAU;
        let mut hid = 0.0;
        let count = 14;
        for i in 0..count {
            let t = (i as f32 + 0.5) / count as f32;
            let (s, c) = (turn + i as f32 * 2.4).sin_cos();
            let (sx, sy) = (x as f32 + c * r * t, y as f32 + s * r * t);
            if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                continue;
            }
            let o = px[sy as usize * w + sx as usize];
            if o.face == u32::MAX {
                continue;
            }
            let k = o.depth / cam.zoom;
            let q = cam.eye + cam.ahead * o.depth + cam.right * (sx + 0.5 - cam.mid.x) * k - cam.up * (sy + 0.5 - cam.mid.y) * k;
            let v = q - p;
            let l = v.length().max(1e-9);
            hid += ((v.dot(n) / l) - 0.12).max(0.0) * (1.0 - (l / (reach * 1.6)).min(1.0));
        }
        (1.0 - hid * 2.6 / count as f32).clamp(0.12, 1.0)
    };
    let bands = style.get("bands");
    let line = style.get("outline");
    // Light a pixel gives: from the surface, mirrored on it, and how much of
    // what is behind goes through.
    let look = |x: usize, y: usize, q: Px| -> (Vec3, Vec3, f32) {
        let bg = lin(v.back.0.lerp(v.back.1, y as f32 / h as f32));
        if q.face == u32::MAX {
            return (bg, Vec3::ZERO, 0.0);
        }
        let zk = q.depth / cam.zoom;
        let p = cam.eye + cam.ahead * q.depth + cam.right * (x as f32 + 0.5 - cam.mid.x) * zk - cam.up * (y as f32 + 0.5 - cam.mid.y) * zk;
        if q.face >= shown {
            let s = lit(p, Vec3::Y);
            let o = open(x, y, p, Vec3::Y, q.depth);
            return (bg * (0.7 + 0.3 * s) * (0.45 + 0.55 * o), Vec3::ZERO, 0.0);
        }
        let f = m.faces[q.face as usize];
        let a = 1.0 - q.w.x - q.w.y;
        let ns = normals[q.face as usize];
        let mut n = (ns[0] * a + ns[1] * q.w.x + ns[2] * q.w.y).normalize_or(Vec3::Y);
        let deep = baked.map(|b| b.look(q.face as usize, [a, q.w.x, q.w.y]));
        if let Some(d) = &deep {
            n = d.1;
        }
        let eye = (cam.eye - p).normalize();
        if n.dot(eye) < 0.0 && m.normal(q.face as usize).dot(eye) < 0.0 {
            n = -n;
        }
        let c = match &deep {
            Some(d) => [d.0; 3],
            None => f.map(|i| m.paint[i as usize]),
        };
        let mix = |g: fn(&crate::field::Paint) -> f32| g(&c[0]) * a + g(&c[1]) * q.w.x + g(&c[2]) * q.w.y;
        let rgb = lin(c[0].rgb * a + c[1].rgb * q.w.x + c[2].rgb * q.w.y);
        let (rough, metal, glow) = (mix(|p| p.rough).clamp(0.05, 1.0), mix(|p| p.metal), mix(|p| p.glow));
        let s = n.dot(sun).max(0.0) * lit(p, n);
        let o = open(x, y, p, n, q.depth) * deep.map_or(1.0, |d| d.2);
        if bands >= 1.0 {
            // Cartoon light: a few even tones, cool in the shade.
            let l = n.dot(sun) * 0.5 + 0.5;
            let l = l.min(0.5 + 0.5 * s.max((lit(p, n) - 0.5) * 2.0));
            let t = ((l * 1.12 - 0.12).max(0.0) * bands).round().min(bands) / bands;
            let mut out = rgb * Vec3::new(0.34, 0.3, 0.46).lerp(Vec3::new(1.14, 1.1, 1.02), t);
            let shine = n.dot((sun + eye).normalize()).max(0.0);
            if shine > 0.975 + rough * 0.03 && t > 0.9 {
                out = (out * 1.35 + Vec3::splat(0.1)).min(Vec3::ONE);
            }
            return (out + rgb * glow * 1.2, Vec3::ZERO, mix(|p| p.clear));
        }
        let base = rgb * (1.0 - metal);
        let mut out = base * (Vec3::new(1.0, 0.96, 0.9) * 1.25 * s + sky(n) * 0.72 * o);
        let half = (sun + eye).normalize();
        let pow = 2.0 / (rough * rough * rough * rough).max(1e-4) - 1.0;
        let tint = Vec3::splat(0.04).lerp(rgb, metal);
        let fres = (1.0 - n.dot(eye).max(0.0)).powi(5) * (1.0 - rough).powi(2) * (1.0 - metal * 0.7);
        let spec = n.dot(half).max(0.0).powf(pow.min(900.0)) * (pow.min(900.0) + 8.0) / 25.0 * s;
        let mirror = eye - n * 2.0 * eye.dot(n);
        // A coat of varnish mirrors a little from the front, all of it from
        // the side; a metal mirrors everything in its own colour.
        let env = world(-mirror, rough) * (0.45 + 0.55 * metal.max((1.0 - rough).powi(2)));
        let coat = 0.35 + metal * 0.75 + (1.0 - metal) * (1.0 - rough).powi(3) * 1.4;
        let shine = tint * spec.min(12.0) + (tint * coat + Vec3::splat(fres)) * env * o;
        // A little light from behind lifts it off the background.
        let rim = (1.0 - n.dot(eye).max(0.0)).powi(3) * (0.5 + 0.5 * n.y) * 0.22;
        out += rgb * rim * 0.9 + rgb * glow * 2.2;
        (out, shine, mix(|p| p.clear))
    };
    let rows = spread((0..h).collect(), |y| {
        (0..w)
            .map(|x| {
                let (own, shine, _) = look(x, y, px[y * w + x]);
                own + shine
            })
            .collect::<Vec<Vec3>>()
    });
    let mut img = rows.concat();
    if clear.contains(&true) {
        // Layer by layer from the front, then laid on from the back. Only
        // the sides that look at us, as other programs draw them.
        let faces_us: Vec<bool> = (0..all.faces.len())
            .map(|f| clear[f] && all.normal(f).dot(cam.eye - all.corners(f)[0]) > 0.0)
            .collect();
        let mut layers: Vec<Vec<Px>> = Vec::new();
        for _ in 0..6 {
            let past = layers.last();
            let l = raster(&all, &|p| cam.see(p), w, h, &|f, i, d| {
                faces_us[f] && d < px[i].depth && past.is_none_or(|l| d > l[i].depth * (1.0 + 1e-5))
            });
            if l.iter().all(|p| p.face == u32::MAX) {
                break;
            }
            layers.push(l);
        }
        for l in layers.iter().rev() {
            let rows = spread((0..h).collect(), |y| {
                (0..w)
                    .map(|x| {
                        let q = l[y * w + x];
                        (q.face != u32::MAX).then(|| look(x, y, q))
                    })
                    .collect::<Vec<_>>()
            });
            for (c, over) in img.iter_mut().zip(rows.into_iter().flatten()) {
                if let Some((own, shine, through)) = over {
                    *c = *c * through + own * (1.0 - through) + shine;
                }
            }
        }
    }
    if line > 0.0 {
        let r = (line * 1.15 * k as f32 * (v.width.min(v.height) as f32 / 640.0)).max(0.5);
        let ri = r.ceil() as i32;
        let limit = size * 0.012;
        let ink: Vec<bool> = spread((0..h as i32).collect(), |y| {
            (0..w as i32)
                .map(|x| {
                    let c = px[y as usize * w + x as usize];
                    let mine = c.face < shown;
                    for j in -ri..=ri {
                        for i in -ri..=ri {
                            if (i * i + j * j) as f32 > r * r {
                                continue;
                            }
                            let (a, b) = (x + i, y + j);
                            if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                                continue;
                            }
                            let o = px[b as usize * w + a as usize];
                            let theirs = o.face < shown;
                            if theirs && (!mine || o.depth + limit < c.depth) {
                                return true;
                            }
                        }
                    }
                    false
                })
                .collect::<Vec<bool>>()
        })
        .concat();
        for (c, i) in img.iter_mut().zip(ink) {
            if i {
                *c = Vec3::new(0.012, 0.01, 0.016);
            }
        }
    }
    let mut rgb = Vec::with_capacity(v.width * v.height * 3);
    for y in 0..v.height {
        for x in 0..v.width {
            let mut c = Vec3::ZERO;
            for j in 0..k {
                for i in 0..k {
                    let p = img[(y * k + j) * w + x * k + i];
                    // Bright spots roll off instead of clipping.
                    let l = p.max_element();
                    let t = if l > 0.8 { 0.8 + (1.0 - (-(l - 0.8) * 1.6).exp()) * 0.2 } else { l };
                    c += if l > 0.0 { p * (t / l) } else { p };
                }
            }
            let c = (c / (k * k) as f32).powf(1.0 / 2.2) * 255.0;
            rgb.extend([c.x.round() as u8, c.y.round() as u8, c.z.round() as u8]);
        }
    }
    Picture {
        width: v.width,
        height: v.height,
        rgb,
    }
}

impl Picture {
    pub fn new(width: usize, height: usize, c: [u8; 3]) -> Picture {
        Picture {
            width,
            height,
            rgb: c.repeat(width * height),
        }
    }

    /// Puts another picture into this one.
    pub fn put(&mut self, o: &Picture, x: usize, y: usize) {
        for r in 0..o.height.min(self.height.saturating_sub(y)) {
            let n = o.width.min(self.width.saturating_sub(x)) * 3;
            let to = ((y + r) * self.width + x) * 3;
            self.rgb[to..to + n].copy_from_slice(&o.rgb[r * o.width * 3..r * o.width * 3 + n]);
        }
    }

    pub fn png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let ok = e.write_header().and_then(|mut w| w.write_image_data(&self.rgb));
        debug_assert!(ok.is_ok());
        out
    }
}

/// Several views side by side, all at the same scale.
pub fn sheet(m: &Mesh, yaws: &[f32], v: &View, style: &Style) -> Picture {
    let mut out = Picture::new(v.width * yaws.len(), v.height, [255; 3]);
    for (i, y) in yaws.iter().enumerate() {
        out.put(&draw(m, &View { yaw: *y, ..*v }, style), i * v.width, 0);
    }
    out
}

/// [`sheet`] of a baked model.
pub fn sheet_baked(b: &crate::bake::Baked, yaws: &[f32], v: &View, style: &Style) -> Picture {
    let mut out = Picture::new(v.width * yaws.len(), v.height, [255; 3]);
    for (i, y) in yaws.iter().enumerate() {
        out.put(&draw_baked(b, &View { yaw: *y, ..*v }, style), i * v.width, 0);
    }
    out
}
