//! Pictures for people, painted from numbers: skin, eyes, brows, strands of
//! hair and the fine relief of skin and cloth. Skin is painted by where a
//! place is on the body, so it fits every person.

use std::sync::OnceLock;

use glam::{Vec2, Vec3, Vec4};
use voxel_human::Figure;

use super::shape::{Corner, Shell};
use super::{Person, colour};

/// RGBA, 8 bits, rows from the top.
#[derive(Clone, Debug)]
pub struct Picture {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
    /// Colours (sRGB), or plain numbers.
    pub colour: bool,
}

fn hash(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9e37_79b9)
        ^ (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32
}

/// Smooth noise, 0 to 1, about one bump a unit.
pub fn noise(p: Vec3, seed: u32) -> f32 {
    let f = p.floor();
    let u = p - f;
    let u = u * u * (Vec3::splat(3.0) - 2.0 * u);
    let (x, y, z) = (f.x as i32, f.y as i32, f.z as i32);
    let g = |a: i32, b: i32, c: i32| hash(x + a, y + b, z + c, seed);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    l(
        l(l(g(0, 0, 0), g(1, 0, 0), u.x), l(g(0, 1, 0), g(1, 1, 0), u.x), u.y),
        l(l(g(0, 0, 1), g(1, 0, 1), u.x), l(g(0, 1, 1), g(1, 1, 1), u.x), u.y),
        u.z,
    )
}

/// Noise with finer noise on it.
pub fn rough(p: Vec3, seed: u32) -> f32 {
    (0..4)
        .map(|i| noise(p * (1 << i) as f32, seed + i) * 0.5f32.powi(i as i32 + 1))
        .sum::<f32>()
        / 0.9375
}

pub fn linear(c: [u8; 3]) -> Vec3 {
    Vec3::from(c.map(|v| (v as f32 / 255.0).powf(2.2)))
}

fn bytes(c: Vec3) -> [u8; 3] {
    c.to_array().map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8)
}

fn near(p: Vec3, c: Vec3, r: f32) -> f32 {
    (-(p - c).length_squared() / (r * r)).exp()
}

fn masks() -> &'static image::RgbImage {
    static M: OnceLock<image::RgbImage> = OnceLock::new();
    // MakeHuman's own (CC0): lips, nails, ears in its texture layout.
    M.get_or_init(|| image::load_from_memory(include_bytes!("masks.png")).expect("masks").to_rgb8())
}

fn mask(uv: Vec2) -> Vec3 {
    let m = masks();
    let (w, h) = (m.width() as f32, m.height() as f32);
    let q = Vec2::new(uv.x * w - 0.5, uv.y * h - 0.5).clamp(Vec2::ZERO, Vec2::new(w - 2.0, h - 2.0));
    let (f, i) = (q.fract(), q.floor());
    let g = |x: u32, y: u32| Vec3::from(m.get_pixel(i.x as u32 + x, i.y as u32 + y).0.map(|v| v as f32 / 255.0));
    g(0, 0).lerp(g(1, 0), f.x).lerp(g(0, 1).lerp(g(1, 1), f.x), f.y)
}

/// Inside an open mouth.
pub const THROAT: Vec3 = Vec3::new(0.10, 0.02, 0.02);

/// The colour of the skin at each corner, for pictures without a texture:
/// lips, nails, warmer cheeks and nose, a shaved beard.
pub fn complexion(f: &Figure, all: &[Corner], skin: Vec3, p: &Person) -> Result<Vec<Vec3>, String> {
    let lips = match &p.lips {
        Some(l) => colour(l)?,
        None => skin * Vec3::new(0.80, 0.46, 0.46),
    };
    let hair = colour(&p.hair_colour)?;
    let find = |n: &str| f.find(n).map(|i| f.joints[i].bound).unwrap_or(Vec3::ZERO);
    let (eye, jaw) = ((find("eye_l") + find("eye_r")) * 0.5, find("jaw"));
    let nose = f.part("skin").map_or(eye, |s| {
        let at = s.levels[0].iter().flatten().map(|i| f.at[*i as usize]);
        at.filter(|p| p.y < eye.y && p.y > jaw.y && (p.z - eye.z).abs() < 0.015)
            .fold(eye, |a, b| if b.x > a.x { b } else { a })
    });
    let warm = Vec3::new(1.03, 0.82, 0.82);
    let shadow = p.shadow.as_deref().map(colour).transpose()?;
    let eyes = lids(f);
    // Behind the lips it is dark.
    let inside = ["teeth", "tongue"]
        .iter()
        .flat_map(|n| f.part(n))
        .flat_map(|p| p.levels[0].iter().flatten());
    let (lo, hi) = inside.fold((Vec3::MAX, Vec3::MIN), |(l, h), i| {
        (l.min(f.at[*i as usize]), h.max(f.at[*i as usize]))
    });
    let open = super::who(p)?.0.open > 0.0;
    let (mouth, half) = ((lo + hi) * 0.5, (hi - lo) * 0.5 + 0.012);
    Ok(all
        .iter()
        .map(|c| {
            let q = Vec3::new(c.at.x, c.at.y, c.at.z.abs());
            let m = mask(c.uv);
            let mut v = skin;
            let red = 0.7 * near(q, Vec3::new(nose.x - 0.028, nose.y + 0.004, 0.043), 0.024) + 0.5 * near(q, nose, 0.014);
            v *= Vec3::ONE.lerp(warm, red.min(1.0));
            if p.stubble > 0.0 && q.y < nose.y - 0.008 {
                let line = nose.y - 0.022 + (eye.x - 0.055 - q.x).max(0.0) * 0.25;
                let on = ((line - q.y) / 0.012).clamp(0.0, 1.0) * ((q.y - jaw.y + 0.075) / 0.035).clamp(0.0, 1.0);
                let front = ((q.x - find("head").x + 0.005) / 0.025).clamp(0.0, 1.0);
                v = v.lerp(hair * 0.5 + skin * 0.24, p.stubble * on * front * 0.45);
            }
            v = made_up(v, q, shadow, p.blush, nose, &eyes);
            let to = c.at - mouth;
            if open && to.abs().cmple(half).all() && to.normalize_or_zero().dot(c.normal) < -0.1 && m.x < 0.3 {
                return THROAT;
            }
            v = v.lerp(lips, ((m.x - 0.12) * 1.35).clamp(0.0, 1.0) * 0.85);
            v.lerp(skin * Vec3::new(1.10, 0.92, 0.88) + 0.02, m.y * 0.75)
        })
        .collect())
}

/// The middle of the right eye and how far its lid is from there.
fn lids(f: &Figure) -> (Vec3, f32) {
    let c = f.find("eye_r").map_or(Vec3::ZERO, |j| f.joints[j].bound);
    let ball = f.part("eye").map_or(0.012, |e| {
        let far = |i: &u32| (f.at[*i as usize] - c).length();
        e.levels[0].iter().flatten().map(far).filter(|d| *d < 0.03).fold(0.0, f32::max)
    });
    (c, ball)
}

/// Colour on lids and cheeks. `q`: the place, on the right half.
fn made_up(v: Vec3, q: Vec3, shadow: Option<Vec3>, blush: f32, nose: Vec3, (eye, ball): &(Vec3, f32)) -> Vec3 {
    let mut v = v;
    if blush > 0.0 {
        let on = near(q, Vec3::new(nose.x - 0.042, nose.y + 0.010, 0.050), 0.020);
        v *= Vec3::ONE.lerp(Vec3::new(1.05, 0.55, 0.62), on * blush);
    }
    if let Some(s) = shadow {
        let d = q - *eye;
        // From the lashes to the fold of the lid, longer on the outer side.
        let up = (d.y - 0.002) / 0.004;
        let end = 1.0 - (d.y - 0.45 * ball - 0.15 * d.z.max(0.0)) / (0.55 * ball);
        let side = 1.5 - (d.z.abs() - 0.8 * ball).max(0.0) / (0.35 * ball);
        let on = up.min(end).min(side).clamp(0.0, 1.0) * (d.x / 0.004).clamp(0.0, 1.0);
        v = v.lerp(s, on * 0.75);
    }
    v
}

/// Brows, lashes and the coloured ring of the eyes as shapes, for pictures
/// without a texture. The colour of each is times its corners' tints.
pub fn features(f: &Figure, all: &[Corner], p: &Person) -> Result<Vec<(Shell, Vec3)>, String> {
    let (hair, skin) = (colour(&p.hair_colour)?, colour(&p.skin)?);
    let soft = super::who(p)?.0.soft();
    let mut out = Vec::new();
    let line = brow_line(f);
    if p.brows > 0.0 {
        let mut s = super::shell(f, all, "skin");
        let far = brow_shape(&line, p.brows * (1.0 - 0.30 * soft), soft);
        s.cut(|c| far(c.at).0 + 0.008);
        for _ in 0..3 {
            s.finer();
        }
        s.cut(|c| far(c.at).0);
        s.normals();
        let of = p.brow_colour(skin)?;
        for c in &mut s.corners {
            c.at += c.normal * 0.0005;
            // Single hairs, lying outward, over the skin.
            let (deep, t) = far(c.at);
            let z = c.at.z.abs();
            let hairs = noise(Vec3::new(z * 900.0 - c.at.y * 900.0 * (1.0 - t), z * 90.0, 1.0), 17);
            let thick = (deep / 0.0022).clamp(0.0, 1.0) * (t / 0.18).clamp(0.12, 1.0);
            c.tint = skin.lerp(of, (0.45 + 0.85 * thick - 0.30 * hairs).clamp(0.22, 0.97));
        }
        out.push((s, Vec3::ONE));
    }
    out.push((lash_shape(f, all, p.lashes(soft), p.liner), hair * 0.25 + Vec3::splat(0.004)));
    out.push((iris(f, all, colour(&p.eyes)?), Vec3::ONE));
    Ok(out)
}

/// The dark line of the lid's edge, and single lashes on it.
fn lash_shape(f: &Figure, all: &[Corner], long: f32, liner: f32) -> Shell {
    let mut out = Shell::default();
    let (Some(skin), Some(balls)) = (f.part("skin"), f.part("eye")) else {
        return out;
    };
    let rays = |p: &voxel_human::figure::Part| super::shape::Rays::new(p.levels[0].iter().map(|t| t.map(|i| f.at[i as usize])).collect());
    for side in [-1.0f32, 1.0] {
        let Some(j) = f.find(if side < 0.0 { "eye_l" } else { "eye_r" }) else {
            continue;
        };
        let eye = f.joints[j].bound;
        let near = |t: &&[u32; 3]| (f.at[t[0] as usize] - eye).length() < 0.045;
        let own: Vec<[u32; 3]> = skin.levels[0].iter().filter(near).copied().collect();
        let lid = super::shape::Rays::new(own.iter().map(|t| t.map(|i| f.at[i as usize])).collect());
        let ball = rays(balls);
        let from = |y: f32, z: f32| Vec3::new(eye.x + 0.04, eye.y + y, eye.z + z * side);
        let skin_at = |y: f32, z: f32| lid.first(from(y, z), Vec3::NEG_X, 0.08);
        // The ball is seen there, between the lids.
        let open = |y: f32, z: f32| match (ball.first(from(y, z), Vec3::NEG_X, 0.08), skin_at(y, z)) {
            (Some(b), Some(s)) => b < s,
            (b, _) => b.is_some(),
        };
        // By the way from the nose outward: the lids' edges there.
        let mut gap: Vec<(f32, [f32; 2])> = Vec::new();
        for k in -44i32..=44 {
            let z = k as f32 * 0.0005 + 0.00013;
            let seen: Vec<f32> = (-28i32..=28).map(|i| i as f32 * 0.0004 + 0.00011).filter(|y| open(*y, z)).collect();
            if let (Some(lo), Some(hi)) = (seen.first(), seen.last()) {
                let edge = |mut a: f32, way: f32| {
                    let mut step = 0.0004;
                    for _ in 0..6 {
                        step *= 0.5;
                        a += if open(a + way * step, z) { way * step } else { 0.0 };
                    }
                    a
                };
                gap.push((z, [edge(*hi, 1.0), edge(*lo, -1.0)]));
            }
        }
        if gap.len() < 8 {
            continue;
        }
        for upper in [true, false] {
            let u = !upper as usize;
            const N: usize = 17;
            let mut rows: Vec<Corner> = (0..N)
                .filter_map(|k| {
                    let g = &gap[k * (gap.len() - 1) / (N - 1)];
                    let y = g.1[u] + if upper { 0.0002 } else { -0.0002 };
                    let at = from(y, g.0) - Vec3::X * skin_at(y, g.0)?;
                    let far = |i: &&u32| (f.at[**i as usize] - at).length_squared();
                    let like = own.iter().flatten().min_by(|a, b| far(a).total_cmp(&far(b)))?;
                    Some(Corner { at, ..all[*like as usize] })
                })
                .collect();
            if rows.len() < 4 {
                continue;
            }
            for _ in 0..2 {
                let old: Vec<Vec3> = rows.iter().map(|r| r.at).collect();
                for i in 1..rows.len() - 1 {
                    rows[i].at = old[i] * 0.5 + (old[i - 1] + old[i + 1]) * 0.25;
                }
            }
            let last = rows.len() - 1;
            let up = if upper { 1.0 } else { -1.0 };
            // Away from the ball, along the lid's skin.
            let way = |i: usize| {
                let t = i as f32 / last as f32;
                Vec3::new(0.75, 0.75 * up, side * (t - 0.35) * 0.9).normalize()
            };
            let wide = |t: f32| {
                let much = if upper {
                    0.0008 + 0.0016 * liner + 0.0004 * long
                } else {
                    0.0002 + 0.0008 * liner
                };
                much * (0.45 + 0.55 * (t * 1.6).min(1.0))
            };
            let first = out.corners.len() as u32;
            for (i, r) in rows.iter().enumerate() {
                let t = i as f32 / last as f32;
                let at = r.at + Vec3::new(0.0006, -0.0002 * up, 0.0);
                for (k, p) in [at, at + Vec3::new(0.3, up, side * 0.25 * t) * wide(t)].into_iter().enumerate() {
                    let light = if upper { 1.0 } else { 2.5 };
                    out.corners.push(Corner {
                        at: p + (p - eye).normalize_or(Vec3::X) * (0.0002 * k as f32),
                        normal: Vec3::X,
                        tint: Vec3::splat(light),
                        ..*r
                    });
                }
            }
            for i in 0..last as u32 {
                let a = first + 2 * i;
                out.faces.extend([[a, a + 1, a + 2], [a + 1, a + 3, a + 2]]);
            }
            let many = if upper { 26 } else { 14 };
            let far = long * if upper { 0.0095 } else { 0.0018 };
            for k in 0..many {
                let t = (k as f32 + 0.2 + 0.6 * hash(k, upper as i32, 1, 7)) / many as f32;
                let u = t * last as f32 * 0.999;
                let (i, g) = (u as usize, u.fract());
                let c = Corner::between(&rows[i], &rows[i + 1], g);
                let d = way(i).lerp(way(i + 1), g);
                let len = far * (0.45 + 0.55 * t.sqrt()) * (0.8 + 0.4 * hash(k, 2, upper as i32, 7));
                let at = c.at + Vec3::X * 0.0006;
                let z = Vec3::Z * 0.00035;
                let mid = at + d * len * 0.55;
                let tip = mid + (d + Vec3::Y * 0.7 * up).normalize() * len * 0.45;
                let n = out.corners.len() as u32;
                for q in [at - z, at + z, mid + z * 0.7, mid - z * 0.7, tip] {
                    out.corners.push(Corner {
                        at: q,
                        normal: Vec3::X,
                        tint: Vec3::ONE,
                        ..c
                    });
                }
                out.faces.extend([[n, n + 1, n + 2], [n, n + 2, n + 3], [n + 3, n + 2, n + 4]]);
            }
        }
    }
    out
}

/// The coloured ring, the pupil and a glint, lying on the eyeballs.
fn iris(f: &Figure, all: &[Corner], colour: Vec3) -> Shell {
    let mut out = Shell::default();
    let Some(part) = f.part("eye") else { return out };
    const N: usize = 40;
    // Share of the ring's width, and how light it is.
    const RINGS: [f32; 9] = [0.001, 0.30, 0.38, 0.42, 0.55, 0.70, 0.84, 0.94, 1.02];
    let rays = super::shape::Rays::new(part.levels[0].iter().map(|t| t.map(|i| f.at[i as usize])).collect());
    for name in ["eye_l", "eye_r"] {
        let Some(j) = f.find(name) else { continue };
        let eye = f.joints[j].bound;
        let Some(front) = rays.first(eye, Vec3::new(1.0, 0.003, 0.002).normalize(), 0.05) else {
            continue;
        };
        let near = part.levels[0].iter().flatten().min_by(|a, b| {
            let far = |i: &u32| (f.at[*i as usize] - eye - Vec3::X * front).length();
            far(a).total_cmp(&far(b))
        });
        let Some(like) = near.map(|i| all[*i as usize]) else { continue };
        let place = |y: f32, z: f32, off: f32| {
            let d = Vec3::new((1.0 - y * y - z * z).max(0.0).sqrt(), y, z);
            eye + d * (rays.first(eye, d, 0.05).unwrap_or(front) + off)
        };
        let mut push = |at: Vec3, tint: Vec3| {
            out.corners.push(Corner {
                at,
                normal: (at - eye).normalize_or(Vec3::X),
                tint,
                ..like
            });
            out.corners.len() as u32 - 1
        };
        let mut faces = Vec::new();
        let first = push(place(0.001, 0.001, 0.00015), Vec3::splat(0.004));
        for (r, q) in RINGS.iter().enumerate().skip(1) {
            for k in 0..N {
                let a = k as f32 / N as f32 * std::f32::consts::TAU;
                let (y, z) = (a.sin() * q * 0.50, a.cos() * q * 0.50);
                let fibre = 0.75 + 0.5 * hash(k as i32, 0, 0, 5);
                // Light falls in from above and gathers below.
                let glow = 1.10 - 0.55 * a.sin();
                let c = match r {
                    0..=2 => Vec3::splat(0.004),
                    3 => colour * 0.7,
                    8 => Vec3::splat(0.30),
                    7 => colour * 0.22,
                    6 => colour * 0.65 * fibre,
                    _ => colour * 1.25 * fibre * glow,
                };
                push(place(y, z, 0.00015), c);
            }
        }
        let id = |r: u32, k: u32| first + 1 + (r - 1) * N as u32 + k % N as u32;
        for k in 0..N as u32 {
            faces.push([first, id(1, k), id(1, k + 1)]);
            for r in 1..RINGS.len() as u32 - 1 {
                faces.extend([
                    [id(r, k), id(r + 1, k), id(r + 1, k + 1)],
                    [id(r, k), id(r + 1, k + 1), id(r, k + 1)],
                ]);
            }
        }
        // The same light in both eyes.
        let (y, z) = (0.17, 0.15);
        let mid = push(place(y, z, 0.0004), Vec3::splat(0.95));
        for k in 0..10 {
            let a = k as f32 * 0.1 * std::f32::consts::TAU;
            push(place(y + a.sin() * 0.075, z + a.cos() * 0.065, 0.0004), Vec3::splat(0.95));
            faces.push([mid, mid + 1 + k, mid + 1 + (k + 1) % 10]);
        }
        out.faces.extend(faces);
    }
    out
}

pub struct Tone {
    pub skin: Vec3,
    pub lips: Vec3,
    pub hair: Vec3,
    /// 0 to 1: shadow of a shaved beard.
    pub stubble: f32,
    pub freckles: f32,
    /// 0 to 1: how full the brows are.
    pub brows: f32,
    pub shadow: Option<Vec3>,
    pub blush: f32,
    pub liner: f32,
    /// Where hair grows: 1 on the scalp.
    pub scalp: Box<dyn Fn(Vec3) -> f32 + Sync>,
}

/// Places along the middle of both brows, and how far they reach.
fn brow_line(f: &Figure) -> Vec<(Vec3, f32)> {
    const N: usize = 9;
    let Some(part) = f.part("brows") else { return Vec::new() };
    let used: std::collections::BTreeSet<u32> = part.levels[0].iter().flatten().copied().collect();
    let mut sum = [(Vec3::ZERO, 0.0f32); 2 * N];
    let (lo, hi) = used.iter().fold((f32::MAX, 0.0f32), |(l, h), i| {
        let z = f.at[*i as usize].z.abs();
        (l.min(z), h.max(z))
    });
    for i in &used {
        let p = f.at[*i as usize];
        let k = ((p.z.abs() - lo) / (hi - lo).max(1e-4) * N as f32) as usize;
        let s = &mut sum[k.min(N - 1) + if p.z > 0.0 { N } else { 0 }];
        *s = (s.0 + p, s.1 + 1.0);
    }
    let thin = |i: usize| 0.0052 - 0.0026 * (i % N) as f32 / N as f32;
    let list = sum.iter().enumerate().filter(|(_, s)| s.1 > 0.0);
    list.map(|(i, s)| (s.0 / s.1, thin(i))).collect()
}

/// Metres inside the brows at a place on the face: one soft bow each, full
/// at the nose and thin at its end.
/// Also how far along, 0 to 1.
fn brow_shape(line: &[(Vec3, f32)], full: f32, soft: f32) -> impl Fn(Vec3) -> (f32, f32) {
    // The height by the distance from the middle: the best parabola.
    let list: Vec<(f32, f32)> = line.iter().map(|(p, _)| (p.z.abs(), p.y)).collect();
    let (lo, hi) = list.iter().fold((f32::MAX, 0.0f32), |(l, h), p| (l.min(p.0), h.max(p.0)));
    let wide = (hi - lo).max(1e-4);
    let mut m = glam::Mat3::ZERO;
    let mut v = Vec3::ZERO;
    for (z, y) in &list {
        let t = (z - lo) / wide;
        let q = Vec3::new(1.0, t, t * t);
        m += glam::Mat3::from_cols(q * q.x, q * q.y, q * q.z);
        v += q * *y;
    }
    let fits = list.len() > 3 && m.determinant().abs() > 1e-9;
    let bow = if fits { m.inverse() * v } else { Vec3::ZERO };
    let front = line.iter().map(|p| p.0.x).fold(f32::MAX, f32::min) - 0.02;
    move |p: Vec3| {
        let t = (p.z.abs() - lo) / wide;
        if !fits || p.x < front {
            return (-1.0, 0.0);
        }
        let k = t.clamp(0.0, 1.0);
        // A soft arch: a low straight inner end looks angry.
        let up = 0.0065 * (1.0 - k) + (0.010 + 0.008 * soft * k) * k * (1.0 - k);
        let off = Vec2::new((t - k) * wide, p.y - up - bow.dot(Vec3::new(1.0, k, k * k)));
        let half = (0.0024 + 0.0030 * k - 0.0044 * k * k) * (0.45 + full);
        (half - off.length(), k)
    }
}

pub fn skin(f: &Figure, side: u32, tone: &Tone) -> Picture {
    let find = |n: &str| f.find(n).map(|i| f.joints[i].bound).unwrap_or(Vec3::ZERO);
    let (el, er, jaw, head) = (find("eye_l"), find("eye_r"), find("jaw"), find("head"));
    let eye = (el + er) * 0.5;
    let part = f.part("skin").expect("skin");
    // The nose: what sticks out most in the middle under the eyes.
    let nose = part.levels[0]
        .iter()
        .flatten()
        .map(|i| f.at[*i as usize])
        .filter(|p| p.y < eye.y && p.y > jaw.y && (p.z - eye.z).abs() < 0.015)
        .fold(eye, |a, b| if b.x > a.x { b } else { a });
    // The edges of the lids lie on the eyeballs.
    let ball = f.part("eye").map_or(0.012, |e| {
        let far = |i: &u32| (f.at[*i as usize] - el).length();
        e.levels[0].iter().flatten().map(far).filter(|d| *d < 0.02).fold(0.0, f32::max)
    });
    let rim = lids(f);
    let brows = brow_line(f);
    let mut joints: Vec<(Vec3, f32, f32)> = Vec::new();
    for j in &f.joints {
        let stem = j.name.trim_end_matches("_l").trim_end_matches("_r");
        let k = match stem {
            "thumb2" | "index" | "index2" | "middle" | "middle2" | "ring" | "ring2" | "little" | "little2" => (0.009, 0.22),
            "thumb3" | "index3" | "middle3" | "ring3" | "little3" => (0.013, 0.25),
            "elbow" => (0.035, 0.22),
            "knee" => (0.05, 0.2),
            "toe" => (0.03, 0.2),
            _ => continue,
        };
        joints.push((j.bound, k.0, k.1));
        if stem.ends_with('3')
            && let Some(e) = j.end
        {
            joints.push((e, 0.011, 0.35));
        }
    }
    let mut colour = vec![Vec4::ZERO; (side * side) as usize];
    let mut there = vec![false; colour.len()];
    let deep = 1.0 - tone.skin.dot(Vec3::splat(0.333)).sqrt();
    // Blood shows less through dark skin.
    let pale = 0.45 + 0.55 * (tone.skin.dot(Vec3::new(0.3, 0.6, 0.1)) / 0.4).min(1.0);
    let blood = Vec3::ONE.lerp(Vec3::new(1.06, 0.72, 0.74), pale);
    // Colour, and how rough the place is beside the rest of the skin.
    let paint = |p: Vec3, uv: Vec2| -> Vec4 {
        // Skin sends back less green than a flat colour of its kind
        // (measured on a scanned head: 0.55 to 0.60 of its red).
        let mut c = tone.skin * Vec3::new(1.0, 0.94, 1.0);
        let mut dull = 0.86f32;
        let m = mask(uv);
        // Uneven: broad patches, then fine mottling.
        let broad = rough(p * 14.0, 3) - 0.5;
        let fine = rough(p * 95.0, 11) - 0.5;
        let dots = rough(p * 420.0, 23) - 0.5;
        c *= 1.0 + broad * 0.16 + fine * 0.13 + dots * 0.10;
        // Yellower here, pinker there.
        let hue = rough(p * 38.0, 61) - 0.5;
        c *= Vec3::new(1.0 + hue * 0.05, 1.0, 1.0 - hue * 0.16);
        dull += dots * 0.35 + fine * 0.25;
        let mut red = 0.16 + broad * 0.7 + fine * 0.5;
        for s in [-1.0, 1.0] {
            let e = if s < 0.0 { el } else { er };
            red += 0.75 * near(p, Vec3::new(nose.x - 0.028, nose.y + 0.004, eye.z + s * 0.043), 0.026);
            // The wings of the nose.
            red += 0.55 * near(p, Vec3::new(nose.x - 0.017, nose.y - 0.003, eye.z + s * 0.017), 0.009);
            // Under and over the eyes.
            let under = near(p, e + Vec3::new(0.012, -0.0155, 0.0), 0.011);
            c *= Vec3::ONE - under * Vec3::new(0.10, 0.14, 0.09);
            let lid = near(p, e + Vec3::new(0.010, 0.010, 0.0), 0.011);
            c *= Vec3::ONE - lid * Vec3::new(0.07, 0.13, 0.13);
            // The wet edge of the lid; above it the roots of the lashes.
            let edge = (1.0 - ((p - e).length() - ball) / 0.0016).clamp(0.0, 1.0) * ((p.x - e.x) / 0.004).clamp(0.0, 1.0);
            let up = ((p.y - e.y) / 0.002).clamp(0.0, 1.0);
            c *= Vec3::ONE.lerp(Vec3::new(0.86, 0.66, 0.64), edge * (1.0 - up));
            c = c.lerp(tone.hair * 0.5 + tone.skin * Vec3::new(0.16, 0.09, 0.08), edge * up * 0.75);
            if tone.liner > 0.0 {
                let line = (1.0 - ((p - e).length() - ball) / (0.0016 + 0.0024 * up * tone.liner)).clamp(0.0, 1.0);
                let line = line * ((p.x - e.x) / 0.004).clamp(0.0, 1.0) * (0.35 + 0.65 * up);
                c = c.lerp(Vec3::splat(0.006), (line * 2.0).min(1.0) * tone.liner);
            }
            dull -= edge * 0.4;
        }
        c = made_up(c, Vec3::new(p.x, p.y, (p.z - eye.z).abs()), tone.shadow, tone.blush, nose, &rim);
        red += 0.65 * near(p, nose, 0.014) + 0.8 * m.z;
        // The middle of the brow, the nose and the chin shine.
        let above = Vec3::new(nose.x - 0.02, eye.y + 0.045, eye.z);
        dull -= 0.20 * near(p, above, 0.030) + 0.30 * near(p, nose, 0.016) + 0.16 * near(p, nose + Vec3::new(-0.012, 0.022, 0.0), 0.014);
        dull -= 0.10 * near(p, Vec3::new(nose.x - 0.015, nose.y - 0.062, eye.z), 0.014);
        // Skin seen between the hairs of the brows.
        let brow = brows.iter().map(|(q, r)| near(p, *q, *r)).fold(0.0, f32::max);
        c = c.lerp(tone.hair * 0.6 + tone.skin * Vec3::new(0.30, 0.22, 0.19), brow * 0.34 * tone.brows);
        for (q, r, k) in &joints {
            red += k * near(p, *q, *r) * 1.6;
        }
        c *= Vec3::ONE.lerp(blood, (red * (0.55 + 0.45 * (1.0 - deep))).clamp(0.0, 1.0));
        // The soft inside of the hands and feet is lighter.
        if tone.freckles > 0.0 {
            let g = (noise(p * 330.0, 41) - 0.80).max(0.0) * 5.0;
            let on = tone.freckles * (near(p, nose, 0.055) + 0.12);
            c *= Vec3::ONE - Vec3::new(0.30, 0.45, 0.55) * (g * on).min(1.0);
        }
        // A few moles.
        let cell = (p * 16.0).floor();
        let (x, y, z) = (cell.x as i32, cell.y as i32, cell.z as i32);
        if hash(x, y, z, 77) > 0.86 {
            let o = Vec3::new(hash(x, y, z, 78), hash(x, y, z, 79), hash(x, y, z, 80));
            let far = (p * 16.0 - cell - o).length() / 16.0;
            c = c.lerp(tone.skin * Vec3::new(0.35, 0.24, 0.2), (1.0 - far / 0.0011).clamp(0.0, 1.0) * 0.7);
        }
        // Shaved beard.
        if tone.stubble > 0.0 && p.y < nose.y + 0.002 {
            let mouth = Vec3::new(nose.x - 0.012, nose.y - 0.036, eye.z);
            let low = ((nose.y - 0.008 - p.y) / 0.02).clamp(0.0, 1.0);
            let side = (p.z - eye.z).abs();
            let line = nose.y - 0.018 - 0.35 * (side - 0.045).max(0.0) + (eye.x - 0.055 - p.x).max(0.0) * 0.25;
            let cheek = ((line + if side < 0.02 { 0.012 } else { 0.0 } - p.y) / 0.02).clamp(0.0, 1.0);
            let neck = ((p.y - (jaw.y - 0.075)) / 0.035).clamp(0.0, 1.0);
            let front = ((p.x - (head.x - 0.005)) / 0.025).clamp(0.0, 1.0);
            let bare = near(p, mouth, 0.012);
            let k = tone.stubble * low * cheek * neck * front * (1.0 - bare) * (0.62 + 0.5 * noise(p * 1500.0, 5));
            c = c.lerp(tone.hair * 0.5 + tone.skin * Vec3::new(0.22, 0.25, 0.27), k * 0.55);
        }
        // Lips, darker where they meet.
        let l = ((m.x - 0.12) * 1.35).clamp(0.0, 1.0);
        let lines = noise(Vec3::new(p.z * 1500.0, p.y * 180.0, 1.0), 9);
        c = c.lerp(tone.lips * (0.80 + 0.34 * lines + fine * 0.3), l * 0.85);
        dull -= l * (0.38 + 0.12 * lines);
        // Nails.
        c = c.lerp(tone.skin * Vec3::new(1.10, 0.92, 0.88) + 0.02, m.y * 0.75);
        // Hair roots under the hair.
        let s = (tone.scalp)(p).clamp(0.0, 1.0);
        // Single roots at the line, close together behind it.
        let root = ((noise(p * 1300.0, 14) - 0.62 + s * 0.75) * 4.0).clamp(0.0, 1.0);
        c = c.lerp(tone.hair * 0.45, (s * 1.6).min(1.0) * (root * 0.6 + s * 0.4).min(1.0) * 0.98);
        c.extend(dull.clamp(0.2, 1.0))
    };
    // Every triangle's dots, a little over its edges.
    let tri = &part.levels[0];
    let k = side as f32;
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get()).max(1);
    let lists: Vec<Vec<(usize, Vec4)>> = std::thread::scope(|s| {
        let runs: Vec<_> = tri
            .chunks(tri.len().div_ceil(jobs))
            .map(|some| {
                let paint = &paint;
                s.spawn(move || {
                    let mut out = Vec::new();
                    for t in some {
                        let i = t.map(|i| i as usize);
                        let q = i.map(|i| f.uv[i] * k);
                        let lo = q[0].min(q[1]).min(q[2]).floor().max(Vec2::ZERO);
                        let hi = q[0].max(q[1]).max(q[2]).ceil().min(Vec2::splat(k - 1.0));
                        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
                        if area.abs() < 1e-9 {
                            continue;
                        }
                        for y in lo.y as u32..=hi.y as u32 {
                            for x in lo.x as u32..=hi.x as u32 {
                                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                                let w1 = (c - q[0]).perp_dot(q[2] - q[0]) / area;
                                let w2 = (q[1] - q[0]).perp_dot(c - q[0]) / area;
                                let w0 = 1.0 - w1 - w2;
                                if w0.min(w1).min(w2) < -1e-4 {
                                    continue;
                                }
                                let mix = |v: &[Vec3]| v[i[0]] * w0 + v[i[1]] * w1 + v[i[2]] * w2;
                                out.push(((y * side + x) as usize, paint(mix(&f.at), c / k)));
                            }
                        }
                    }
                    out
                })
            })
            .collect();
        runs.into_iter().map(|r| r.join().expect("paint")).collect()
    });
    for (i, c) in lists.into_iter().flatten() {
        colour[i] = c;
        there[i] = true;
    }
    // Grow over the seams so that blending does not catch the empty part.
    let n = side as i32;
    for _ in 0..10 {
        let old = there.clone();
        for y in 0..n {
            for x in 0..n {
                let i = (y * n + x) as usize;
                if old[i] {
                    continue;
                }
                let (mut sum, mut many) = (Vec4::ZERO, 0.0);
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (a, b) = (x + dx, y + dy);
                    if a >= 0 && b >= 0 && a < n && b < n && old[(b * n + a) as usize] {
                        sum += colour[(b * n + a) as usize];
                        many += 1.0;
                    }
                }
                if many > 0.0 {
                    colour[i] = sum / many;
                    there[i] = true;
                }
            }
        }
    }
    let rgba = colour
        .iter()
        .zip(&there)
        .flat_map(|(c, t)| {
            let c = if *t { *c } else { tone.skin.extend(0.86) };
            let [r, g, b] = bytes(c.truncate());
            [r, g, b, (c.w * 255.0).round() as u8]
        })
        .collect();
    Picture {
        size: (side, side),
        rgba,
        colour: true,
    }
}

/// An eye seen from the front: the white, the coloured ring, the pupil.
/// The middle of the picture looks straight ahead; its side is the ball's
/// width.
pub fn eye(iris: Vec3) -> Picture {
    let n = 512u32;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let r = p.length();
            let a = p.y.atan2(p.x);
            let ring = 0.485;
            let white = {
                let v = rough(Vec3::new(p.x * 9.0, p.y * 9.0, 2.0), 31);
                let vein = (1.0 - ((v - 0.5).abs() * 26.0).min(1.0)) * ((r - 0.55) / 0.4).clamp(0.0, 1.0) * 0.35;
                Vec3::new(0.62, 0.575, 0.545).lerp(Vec3::new(0.62, 0.30, 0.26), vein) * (1.0 - 0.25 * ((r - 0.6) / 0.4).clamp(0.0, 1.0))
            };
            let q = r / ring;
            let hair = |k: f32, s: u32| {
                let w = a / std::f32::consts::TAU * k;
                let f = |w: f32| noise(Vec3::new(w.rem_euclid(k), q * 2.2, s as f32), s);
                // The same at both ends of the turn.
                let t = (a / std::f32::consts::TAU).rem_euclid(1.0);
                f(w) * (1.0 - t) + f(w + k * 0.5) * t
            };
            let fibre = hair(90.0, 5) * 0.55 + hair(34.0, 6) * 0.45;
            let mut c = iris * (0.10 + 1.5 * fibre * fibre);
            // Lighter and warmer round the pupil, dark at the rim.
            c = c.lerp(
                iris * Vec3::new(1.5, 1.35, 1.1) * (0.35 + 1.0 * fibre),
                ((0.66 - q + 0.12 * (fibre - 0.5)) / 0.18).clamp(0.0, 1.0) * 0.55,
            );
            c *= 1.0 - 0.82 * ((q - 0.80) / 0.2).clamp(0.0, 1.0).powf(1.5);
            let pupil = ((0.40 - q) / 0.035 + 0.5).clamp(0.0, 1.0);
            c = c.lerp(Vec3::splat(0.004), pupil);
            let out = ((q - 0.97) / 0.09).clamp(0.0, 1.0);
            // The upper lid and its lashes keep light off what is under them.
            let lid = ((-0.10 - p.y) / 0.36).clamp(0.0, 1.0);
            let lid = 1.0 - 0.62 * lid * lid * (3.0 - 2.0 * lid);
            let [r8, g8, b8] = bytes(c.lerp(white, out * out * (3.0 - 2.0 * out)) * lid);
            rgba.extend([r8, g8, b8, 255]);
        }
    }
    Picture {
        size: (n, n),
        rgba,
        colour: true,
    }
}

/// Lays soft strokes over each other: (from, to, bend, half width, strength).
fn strokes(size: (u32, u32), colour: Vec3, list: &[(Vec2, Vec2, Vec2, f32, f32)]) -> Picture {
    let mut a = vec![0.0f32; (size.0 * size.1) as usize];
    let mut bright = vec![1.0f32; a.len()];
    for (i, (p, q, bend, wide, strong)) in list.iter().enumerate() {
        let steps = ((*q - *p).length() * 1.6).ceil().max(2.0) as i32;
        let light = 0.65 + 0.7 * hash(i as i32, 1, 2, 3);
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let c = p.lerp(*q, t) + *bend * (4.0 * t * (1.0 - t));
            let w = wide * (1.0 - t * 0.85).max(0.12);
            let r = w.ceil() as i32 + 1;
            for y in -r..=r {
                for x in -r..=r {
                    let (u, v) = (c.x.floor() as i32 + x, c.y.floor() as i32 + y);
                    if u < 0 || v < 0 || u >= size.0 as i32 || v >= size.1 as i32 {
                        continue;
                    }
                    let d = (Vec2::new(u as f32 + 0.5, v as f32 + 0.5) - c).length();
                    let k = ((w + 0.5 - d).clamp(0.0, 1.0)) * strong * (1.0 - t * 0.3);
                    let j = (v as u32 * size.0 + u as u32) as usize;
                    if k > 0.02 {
                        bright[j] = bright[j] * (1.0 - k) + light * k;
                    }
                    a[j] = a[j].max(k);
                }
            }
        }
    }
    let rgba = a
        .iter()
        .zip(&bright)
        .flat_map(|(a, l)| {
            let [r, g, b] = bytes(colour * *l);
            [r, g, b, (a * 255.0) as u8]
        })
        .collect();
    Picture { size, rgba, colour: true }
}

/// A brow: u from the nose outward, v from the bottom. `thick` 0 to 1.
pub fn brow(colour: Vec3, thick: f32) -> Picture {
    let (w, h) = (512.0f32, 256.0f32);
    let mut list = Vec::new();
    let n = (520.0 + 620.0 * thick) as i32;
    for i in 0..n {
        let r = |k| hash(i, k, 0, 91);
        let u = r(0).powf(1.1);
        // The body of the brow: full at the nose, thin at the end, arched.
        let mid = 0.40 + 0.17 * (u * 2.6).min(1.6).sin();
        let half = (0.12 + 0.16 * thick) * (1.0 - (u - 0.18).max(0.0) * 0.95) * (0.55 + 0.45 * (u / 0.12).min(1.0));
        let v = mid + (r(1) - 0.5) * 2.0 * half;
        let lean = (1.25 - 1.35 * u + (r(2) - 0.5) * 0.35) - (v - mid) / half.max(0.01) * 0.35;
        let long = 0.075 + 0.045 * r(3);
        let p = Vec2::new((0.05 + u * 0.88) * w, (1.0 - v) * h);
        let q = p + Vec2::new(lean.cos(), -lean.sin()) * long * w;
        list.push((
            p,
            q,
            Vec2::new(0.0, -2.0 + 4.0 * r(4)),
            0.95 + 0.6 * r(5),
            (0.45 + 0.35 * r(6)) * (1.0 - 0.35 * u) * (0.35 + 0.65 * (u / 0.2).min(1.0)),
        ));
    }
    strokes((w as u32, h as u32), colour * 0.8, &list)
}

/// Lashes: u along the lid, v from the root (0) to the tips.
pub fn lash(colour: Vec3, long: f32) -> Picture {
    let (w, h) = (512.0f32, 128.0f32);
    let list: Vec<_> = (0..92)
        .map(|i| {
            let r = |k| hash(i, k, 3, 44);
            let u = (i as f32 + r(0)) / 92.0;
            let from = Vec2::new(u * w, -2.0);
            let to = Vec2::new(
                (u + (u - 0.4) * 0.09 + (r(1) - 0.5) * 0.03) * w,
                h * (0.25 + 0.5 * long + 0.25 * r(2)),
            );
            (from, to, Vec2::new((r(3) - 0.5) * 8.0, 0.0), 1.7, 0.9)
        })
        .collect();
    strokes((w as u32, h as u32), colour * 0.4, &list)
}

/// Strands along a ribbon: four kinds side by side, from full to loose; v
/// runs from the root (0) to the tip.
pub fn strands(colour: Vec3) -> Picture {
    let (w, h) = (512.0f32, 512.0f32);
    let mut list = Vec::new();
    for kind in 0..4 {
        let from = kind as f32 * 128.0;
        let many = [95, 60, 34, 16][kind];
        for i in 0..many {
            let r = |k| hash(i, k, kind as i32, 57);
            let x = from + 7.0 + 114.0 * r(0);
            let end = if r(1) < 0.6 { 0.97 + 0.03 * r(2) } else { 0.62 + 0.35 * r(2) };
            let gather = (from + 64.0 - x) * (0.25 * r(3));
            list.push((
                Vec2::new(x, if kind == 0 { -3.0 } else { h * (0.16 * r(8) * r(8)) - 3.0 }),
                Vec2::new((x + gather + (r(4) - 0.5) * 16.0).clamp(from + 3.0, from + 125.0), h * end),
                Vec2::new((r(5) - 0.5) * 10.0, 0.0),
                1.8 + 1.6 * r(6),
                0.9 + 0.1 * r(7),
            ));
        }
    }
    let mut p = strokes((w as u32, h as u32), colour, &list);
    // Every place has the brightness of a strand, holes too, so that what
    // is far away does not blend with nothing. The full kind has no holes
    // but at its ends.
    for y in 0..h as u32 {
        for x in 0..w as u32 {
            let kind = x / 128;
            let v = y as f32 / h;
            let e = ((x % 128) as f32 - 64.0).abs() / 64.0;
            let bend = (noise(Vec3::new(v * 3.0, kind as f32, 0.0), 12) - 0.5) * 14.0;
            let streak = |k: f32, s: u32| noise(Vec3::new((x as f32 + bend) / k, v * 2.5, kind as f32), s);
            let light = 0.35 + 0.75 * streak(2.2, 21) + 0.55 * (streak(9.0, 22) - 0.5);
            let end = streak(3.0, 23);
            let from = ((v - 0.34 * end * end) / 0.05).clamp(0.0, 1.0);
            let to = ((1.0 - 0.30 * streak(3.0, 24) - v) / 0.10).clamp(0.0, 1.0);
            let full = [1.0, 0.75, 0.0, 0.0][kind as usize] * from * to * ((0.96 - e - 0.25 * end) / 0.12).clamp(0.0, 1.0);
            let i = ((y * w as u32 + x) * 4) as usize;
            let a = p.rgba[i + 3] as f32 / 255.0;
            let [r, g, b] = bytes(colour * light.max(0.25));
            p.rgba[i..i + 3].copy_from_slice(&[r, g, b]);
            p.rgba[i + 3] = (a.max(full) * 255.0) as u8;
        }
    }
    p
}

/// A repeating relief from heights: x and y of the normal, and how open a
/// place is.
fn relief(n: u32, deep: f32, high: impl Fn(u32, u32) -> f32) -> Picture {
    let h: Vec<f32> = (0..n * n).map(|i| high(i % n, i / n)).collect();
    let at = |x: i32, y: i32| h[(y.rem_euclid(n as i32) * n as i32 + x.rem_euclid(n as i32)) as usize];
    let mut rgba = Vec::with_capacity(h.len() * 4);
    for y in 0..n as i32 {
        for x in 0..n as i32 {
            let dx = (at(x + 1, y) - at(x - 1, y)) * deep;
            let dy = (at(x, y + 1) - at(x, y - 1)) * deep;
            let v = Vec3::new(-dx, -dy, 1.0).normalize();
            let round = (at(x + 3, y) + at(x - 3, y) + at(x, y + 3) + at(x, y - 3)) * 0.25;
            let open = (1.0 + (at(x, y) - round) * 1.6).clamp(0.45, 1.0);
            rgba.extend([v.x * 0.5 + 0.5, v.y * 0.5 + 0.5, open, 1.0].map(|v| (v * 255.0).round() as u8));
        }
    }
    Picture {
        size: (n, n),
        rgba,
        colour: false,
    }
}

/// Distance to the nearest and the second nearest of scattered points, in
/// cells, on a square that repeats after `cells`.
fn spots(p: Vec2, cells: i32, seed: u32) -> (f32, f32) {
    let c = p.floor();
    let (mut a, mut b) = (9.0f32, 9.0f32);
    for y in -1..=1 {
        for x in -1..=1 {
            let (i, j) = (c.x as i32 + x, c.y as i32 + y);
            let (u, v) = (i.rem_euclid(cells), j.rem_euclid(cells));
            let q = Vec2::new(i as f32 + hash(u, v, 0, seed), j as f32 + hash(u, v, 1, seed));
            let d = (q - p).length();
            if d < a {
                (a, b) = (d, a);
            } else if d < b {
                b = d;
            }
        }
    }
    (a, b)
}

/// Skin close up: small fields with creases between them, and pores.
pub fn pores() -> Picture {
    let n = 512;
    relief(n, 2.2, |x, y| {
        let p = Vec2::new(x as f32, y as f32) / n as f32;
        let (a, b) = spots(p * 44.0, 44, 1);
        let crease = ((b - a) * 3.0).min(1.0);
        let (c, d) = spots(p * 19.0, 19, 2);
        let wide = ((d - c) * 2.2).min(1.0);
        let (e, _) = spots(p * 26.0, 26, 3);
        let pore = 1.0 - ((0.24 - e) / 0.16).clamp(0.0, 1.0);
        0.30 * crease + 0.26 * wide + 0.34 * pore
    })
}

/// Woven cloth.
pub fn weave() -> Picture {
    let n = 256;
    relief(n, 1.1, |x, y| {
        let t = std::f32::consts::TAU / 16.0;
        let (a, b) = ((x as f32 * t).cos(), (y as f32 * t).cos());
        let over = (x / 16 + y / 16) % 2 == 0;
        let v = if over {
            0.5 + 0.35 * a + 0.12 * b
        } else {
            0.5 + 0.35 * b + 0.12 * a
        };
        v + 0.18 * hash(x as i32, y as i32, 0, 8)
    })
}
