//! A quick place to look at effects in: rounded sticks (a body's limbs, a
//! blade) on a checkered floor, traced on the CPU in a moment, without a
//! world. [`crate::flare::FlarePass::picture`] draws effects over it.

use glam::Vec3;
use voxel_flare::{Lamp, Limb, View};

/// One stick and its colour (linear).
#[derive(Clone, Copy, Debug)]
pub struct Stick {
    pub limb: Limb,
    pub color: Vec3,
}

/// The view as a [`voxel_flare::Screen`]'s shake turns it. What an effect
/// draws is measured from the eye along the world's axes, so it shakes with
/// the picture.
pub fn shaken(v: &View, shake: [f32; 3]) -> View {
    let [x, y, roll] = shake;
    let tall = 2.0 * (v.hfov * 0.5).tan() / v.aspect;
    let ahead = (v.forward + v.right * x * tall + v.up * y * tall).normalize();
    let turn = glam::Quat::from_rotation_arc(v.forward, ahead) * glam::Quat::from_axis_angle(v.forward, roll);
    View {
        forward: turn * v.forward,
        right: turn * v.right,
        up: turn * v.up,
        ..*v
    }
}

fn cap_hit(o: Vec3, d: Vec3, a: Vec3, b: Vec3, r: f32) -> Option<(f32, Vec3)> {
    let (ba, oa) = (b - a, o - a);
    let (baba, bard, baoa) = (ba.dot(ba), ba.dot(d), ba.dot(oa));
    let (rdoa, oaoa) = (d.dot(oa), oa.dot(oa));
    let k = baba - bard * bard;
    let kb = baba * rdoa - baoa * bard;
    let kc = baba * oaoa - baoa * baoa - r * r * baba;
    let h = kb * kb - k * kc;
    if h < 0.0 {
        return None;
    }
    let t = (-kb - h.sqrt()) / k.max(1e-9);
    let y = baoa + t * bard;
    let (t, y) = if y > 0.0 && y < baba {
        (t, y)
    } else {
        let oc = if y <= 0.0 { oa } else { o - b };
        let (b1, c1) = (d.dot(oc), oc.dot(oc) - r * r);
        let h = b1 * b1 - c1;
        if h <= 0.0 {
            return None;
        }
        (-b1 - h.sqrt(), y.clamp(0.0, baba))
    };
    (t > 0.0).then(|| (t, (o + d * t - (a + ba * (y / baba.max(1e-9)))) / r))
}

fn srgb(c: Vec3) -> [u8; 4] {
    let f = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        ((if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }) * 255.0
            + 0.5) as u8
    };
    [f(c.x), f(c.y), f(c.z), 255]
}

/// Sticks over a floor of one-metre squares at height 0, flat shaded, and
/// how far everything is from the eye: RGBA8 pixels and metres for
/// [`crate::flare::Backdrop::Scene`]. `light`: 1 day, 0.2 night.
/// `alone`: the sticks on black, for a backdrop that hides the rest.
pub fn stage(v: &View, size: (u32, u32), sticks: &[Stick], lamps: &[Lamp], light: f32, alone: bool) -> (Vec<u8>, Vec<f32>) {
    let night = light;
    let sticks: Vec<(Vec3, Vec3, f32, Vec3)> = sticks
        .iter()
        .map(|s| {
            let [a, b] = s.limb.ends.map(|p| (p - v.eye).as_vec3());
            (a, b, s.limb.radius, s.color)
        })
        .collect();
    let sticks = &sticks;
    let (w, h) = (size.0 as usize, size.1 as usize);
    let half = (v.hfov * 0.5).tan();
    let (r, u) = (v.right * half, v.up * half * h as f32 / w as f32);
    let mut px = vec![0u8; w * h * 4];
    let mut far = vec![1e9f32; w * h];
    let sun = Vec3::new(-0.4, 0.8, 0.45).normalize();
    let eye = v.eye;
    // Which pixels a stick can touch.
    let rects: Vec<[f32; 4]> = sticks
        .iter()
        .map(|s| {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for p in [s.0, s.1] {
                let z = p.dot(v.forward);
                if z < s.2 + 0.05 {
                    return [0.0, 0.0, w as f32, h as f32];
                }
                let (x, y) = (p.dot(v.right) / (z * half), p.dot(v.up) / (z * half * h as f32 / w as f32));
                let (x, y) = ((x * 0.5 + 0.5) * w as f32, (0.5 - y * 0.5) * h as f32);
                let m = s.2 / (z * half) * 0.5 * w as f32 * 1.6 + 2.0;
                b = [b[0].min(x - m), b[1].min(y - m), b[2].max(x + m), b[3].max(y + m)];
            }
            b
        })
        .collect();
    let rows = h.div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get()));
    std::thread::scope(|s| {
        for (part, (px, far)) in px.chunks_mut(rows * w * 4).zip(far.chunks_mut(rows * w)).enumerate() {
            let rects = &rects;
            s.spawn(move || {
                for (i, far) in far.iter_mut().enumerate() {
                    let (x, y) = (i % w, part * rows + i / w);
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let d = (v.forward + r * (fx / w as f32 * 2.0 - 1.0) + u * (1.0 - fy / h as f32 * 2.0)).normalize();
                    let up = d.y.max(0.0);
                    let mut c = Vec3::new(0.42, 0.33, 0.36).lerp(Vec3::new(0.10, 0.14, 0.30), (up * 2.0).min(1.0)) * night;
                    if alone {
                        c = Vec3::ZERO;
                    }
                    let mut hit = 1e9f32;
                    let mut n = Vec3::Y;
                    let mut paint = None;
                    let t = -(eye.y as f32) / d.y;
                    if t > 0.0 && t < 300.0 && !alone {
                        hit = t;
                        let (gx, gz) = (eye.x + (d.x * t) as f64, eye.z + (d.z * t) as f64);
                        let odd = (gx.floor() + gz.floor()).rem_euclid(2.0) as f32;
                        paint = Some(Vec3::splat(0.17 + 0.05 * (odd - 0.5) * (1.0 - t / 60.0).max(0.0)));
                    }
                    for (st, q) in sticks.iter().zip(rects) {
                        if fx < q[0] || fy < q[1] || fx > q[2] || fy > q[3] {
                            continue;
                        }
                        if let Some((t, m)) = cap_hit(Vec3::ZERO, d, st.0, st.1, st.2)
                            && t < hit
                        {
                            (hit, n, paint) = (t, m, Some(st.3));
                        }
                    }
                    if let Some(p) = paint {
                        let lit = n.dot(sun);
                        let mut light = Vec3::splat(if lit > 0.35 { 1.0 } else { 0.55 }) * night;
                        let at = eye + (d * hit).as_dvec3();
                        for l in lamps {
                            let to = (l.pos - at).as_vec3();
                            let k = (1.0 - to.length() / l.radius).max(0.0);
                            light += Vec3::from(l.color) * (l.strength * k * k * (0.35 + 0.65 * n.dot(to.normalize_or(n)).max(0.0)));
                        }
                        let mut q = p * light;
                        if hit > 40.0 {
                            q = q.lerp(c, ((hit - 40.0) / 120.0).min(1.0));
                        }
                        c = q;
                        *far = hit;
                    }
                    px[i * 4..i * 4 + 4].copy_from_slice(&srgb(c));
                }
            });
        }
    });
    (px, far)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn a_stick_stands_on_the_floor() {
        let v = View {
            eye: DVec3::new(0.0, 1.0, 5.0),
            forward: Vec3::NEG_Z,
            right: Vec3::X,
            up: Vec3::Y,
            hfov: 1.0,
            aspect: 1.0,
        };
        let stick = Stick {
            limb: Limb {
                ends: [DVec3::Y * 0.5, DVec3::Y * 1.5],
                radius: 0.3,
            },
            color: Vec3::new(1.0, 0.0, 0.0),
        };
        let (px, far) = stage(&v, (33, 33), &[stick], &[], 1.0, false);
        let mid = 16 * 33 + 16;
        assert!((far[mid] - 4.7).abs() < 0.01, "{}", far[mid]);
        assert!(px[mid * 4] > 200 && px[mid * 4 + 1] < 20);
        assert!(far[0] > 1e8, "sky");
        assert!((far[32 * 33] - 1e9).abs() > 1.0, "floor");
        let s = shaken(&v, [0.1, 0.0, 0.0]);
        assert!(s.forward.x > 0.05 && s.right.dot(s.forward).abs() < 1e-5);
    }
}
