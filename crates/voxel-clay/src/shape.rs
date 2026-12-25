//! The shapes a model is made of, each as a distance: negative inside,
//! positive outside, in the shape's own frame (forward, up, right).

use std::sync::Arc;

use glam::{Affine3A, DVec3, Quat, Vec2, Vec3, Vec3Swizzles};

use crate::letters::Letters;
use crate::loft::Form;
use crate::skin::Skin;

/// One stop on a tube: where, and its half width and half thickness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub at: Vec3,
    pub wide: f32,
    pub thin: f32,
    /// The direction the width runs.
    pub side: Vec3,
}

#[derive(Clone, Debug)]
pub enum Shape {
    /// An egg: half sizes.
    Ball { r: Vec3 },
    /// A box: half sizes, rounding, and how much smaller the top is.
    Box { h: Vec3, round: f32, top: Vec2 },
    /// A straight piece with round section, up from the origin.
    Cyl { r0: f32, r1: f32, h: f32, round: f32 },
    /// Along a line of stops.
    Tube { stops: Vec<Stop>, flat: bool },
    /// An outline (radius, height) turned around the up axis.
    Lathe { line: Vec<Vec2> },
    /// A flat outline with thickness (half), bulging by `curve`.
    Plate {
        line: Vec<Vec2>,
        half: f32,
        bevel: f32,
        curve: f32,
        plane: Plane,
        mid: f32,
        reach: f32,
    },
    /// A ring around the up axis; `arc` in degrees starting at front.
    Ring { big: f32, wide: f32, tall: f32, arc: f32 },
    /// The tightest solid around points.
    Hull {
        planes: Vec<(Vec3, f32)>,
        points: Vec<Vec3>,
        round: f32,
    },
    /// Several as one: a tube with few sides is a row of hulls.
    Many(Vec<Shape>),
    /// Exact faces.
    Skin(Arc<Skin>),
    /// Through a row of outlines.
    Loft { form: Arc<Form>, plane: Plane },
    /// Block letters.
    Text(Arc<Letters>),
    /// A flat thing bent around the up axis.
    Wrap(Box<Wrap>),
}

/// Laid out flat, right is the way around, up stays up, and forward is the
/// way out from the round face it lies on.
#[derive(Clone, Debug)]
pub struct Wrap {
    pub what: Shape,
    /// From the flat sheet to the shape.
    pub back: Affine3A,
    /// The shortest stretch of the way there.
    pub stretch: f32,
    pub r: f32,
    /// It goes through the skin however far off that is: paint.
    pub deep: bool,
}

impl Wrap {
    fn distance(&self, p: Vec3, most: f32) -> f32 {
        let out = p.x.hypot(p.z);
        let mut x = out - self.r;
        if self.deep {
            x = x.signum() * (x.abs() - self.r * 0.4).max(0.0);
        }
        let around = p.z.atan2(p.x) * self.r;
        // Nearer to the axis everything is narrower than on the sheet.
        let k = (out / self.r).clamp(0.2, 1.0) * self.stretch;
        let most = if most < f32::MAX * 0.1 { most / k } else { most };
        let at = |z: f32| {
            let q = self.back.transform_point3(Vec3::new(x, p.y, z));
            self.what.distance_within(q, most)
        };
        let mut d = at(around);
        if around.abs() > self.r {
            d = d.min(at(around - around.signum() * std::f32::consts::TAU * self.r));
        }
        d * k
    }

    /// Corners all around where it lies.
    fn corners(&self) -> Vec<Vec3> {
        let (a, b) = self.what.bounds();
        let there = self.back.inverse();
        let (lo, hi) = (0..8).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), i| {
            let c = Vec3::new([a.x, b.x][i & 1], [a.y, b.y][i >> 1 & 1], [a.z, b.z][i >> 2]);
            let q = there.transform_point3(c);
            (lo.min(q), hi.max(q))
        });
        let more = if self.deep { self.r * 0.4 } else { 0.0 };
        let (from, to) = ((self.r + lo.x - more).max(0.0), self.r + hi.x + more);
        let n = 32;
        // Outside the corners, so that the round between them is inside.
        let to = to / (((hi.z - lo.z) / self.r / n as f32).min(1.0) * 0.5).cos();
        let mut out = Vec::new();
        for i in 0..=n {
            let z = lo.z + (hi.z - lo.z) * i as f32 / n as f32;
            for r in [from, to] {
                for y in [lo.y, hi.y] {
                    out.push(around(Vec3::new(r - self.r, y, z), self.r));
                }
            }
        }
        out
    }
}

/// Where a place on the flat sheet comes to lie around the up axis.
pub fn around(p: Vec3, r: f32) -> Vec3 {
    let (s, c) = (p.z / r).sin_cos();
    Vec3::new((r + p.x) * c, p.y, (r + p.x) * s)
}

/// A tube on the flat sheet, bent around with it.
pub fn tube_around(stops: &[Stop], own: Affine3A, r: f32) -> Vec<Stop> {
    let k = own.matrix3.x_axis.length();
    let turned = |s: &Stop| {
        let at = own.transform_point3(s.at);
        let side = Quat::from_rotation_y(-at.z / r) * own.transform_vector3(s.side);
        (
            at,
            Stop {
                at: around(at, r),
                side,
                wide: s.wide * k,
                thin: s.thin * k,
            },
        )
    };
    let mut out = Vec::new();
    for w in stops.windows(2) {
        let (a, b) = (own.transform_point3(w[0].at), own.transform_point3(w[1].at));
        let n = ((b.z - a.z).abs() / r / 0.15).ceil().clamp(1.0, 200.0) as usize;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let mix = |a: f32, b: f32| a + (b - a) * t;
            out.push(
                turned(&Stop {
                    at: w[0].at.lerp(w[1].at, t),
                    side: w[0].side.lerp(w[1].side, t),
                    wide: mix(w[0].wide, w[1].wide),
                    thin: mix(w[0].thin, w[1].thin),
                })
                .1,
            );
        }
    }
    out.extend(stops.last().map(|s| turned(s).1));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    /// forward, up
    Side,
    /// right, up
    Front,
    /// forward, right
    Top,
}

impl Plane {
    /// The axis across it: 0 forward, 1 up, 2 right.
    pub fn across(self) -> usize {
        match self {
            Plane::Side => 2,
            Plane::Front => 0,
            Plane::Top => 1,
        }
    }

    /// The two numbers in the plane, and the one across it.
    pub fn flat(self, p: Vec3) -> (Vec2, f32) {
        match self {
            Plane::Side => (Vec2::new(p.x, p.y), p.z),
            Plane::Front => (Vec2::new(p.z, p.y), p.x),
            Plane::Top => (Vec2::new(p.x, p.z), p.y),
        }
    }

    pub fn back(self, q: Vec2, across: f32) -> Vec3 {
        match self {
            Plane::Side => Vec3::new(q.x, q.y, across),
            Plane::Front => Vec3::new(across, q.y, q.x),
            Plane::Top => Vec3::new(q.x, across, q.y),
        }
    }
}

fn ellipsoid(p: Vec3, r: Vec3) -> f32 {
    let k0 = (p / r).length();
    let k1 = (p / (r * r)).length();
    if k1 < 1e-9 { -r.min_element() } else { k0 * (k0 - 1.0) / k1 }
}

/// Signed distance to a closed outline; edges lying on x = 0 may be left out.
pub fn outline(p: Vec2, line: &[Vec2], skip_axis: bool) -> f32 {
    let mut d = f32::MAX;
    let mut inside = false;
    let n = line.len();
    for i in 0..n {
        let (a, b) = (line[i], line[(i + 1) % n]);
        let e = b - a;
        let w = p - a;
        if !(skip_axis && a.x.abs() < 1e-6 && b.x.abs() < 1e-6) {
            let t = (w.dot(e) / e.length_squared().max(1e-12)).clamp(0.0, 1.0);
            d = d.min((w - e * t).length_squared());
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    if inside { -d.sqrt() } else { d.sqrt() }
}

/// Outside corner distance of two distances at right angles.
fn meet(a: f32, b: f32, round: f32) -> f32 {
    let (a, b) = (a + round, b + round);
    a.max(b).min(0.0) + Vec2::new(a.max(0.0), b.max(0.0)).length() - round
}

impl Shape {
    /// A real thing with a picture of its own.
    pub fn is_pictured(&self) -> bool {
        matches!(self, Shape::Skin(s) if s.picture.is_some())
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        match self {
            Shape::Ball { r } => ellipsoid(p, *r),
            Shape::Box { h, round, top } => {
                let t = (p.y / h.y.max(1e-6)).clamp(-1.0, 1.0) * 0.5 + 0.5;
                let s = Vec2::ONE + (*top - Vec2::ONE) * t;
                let hx = Vec3::new(h.x * s.x, h.y, h.z * s.y);
                let lean = Vec2::new(h.x * (1.0 - top.x), h.z * (1.0 - top.y)).abs().max_element() / (2.0 * h.y).max(1e-6);
                let round = round.min(hx.min_element().max(0.0));
                let q = p.abs() - hx + Vec3::splat(round);
                (q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - round) / (1.0 + lean * lean).sqrt()
            }
            Shape::Cyl { r0, r1, h, round } => {
                let q = Vec2::new(p.xz().length(), p.y);
                if *round <= 0.0 && (r0 - r1).abs() > 1e-6 {
                    let line = [Vec2::ZERO, Vec2::new(*r0, 0.0), Vec2::new(*r1, *h), Vec2::new(0.0, *h)];
                    return outline(q, &line, true);
                }
                let t = (q.y / h.max(1e-6)).clamp(0.0, 1.0);
                let s = (r1 - r0) / h.max(1e-6);
                meet(
                    (q.x - (r0 + (r1 - r0) * t)) / (1.0 + s * s).sqrt(),
                    (q.y - h * 0.5).abs() - h * 0.5,
                    *round,
                )
            }
            Shape::Tube { stops, flat } => tube(p, stops, *flat, f32::MAX),
            Shape::Lathe { line } => outline(Vec2::new(p.xz().length(), p.y), line, true),
            Shape::Plate {
                line,
                half,
                bevel,
                curve,
                plane,
                mid,
                reach,
            } => {
                let (q, mut z) = plane.flat(p);
                let u = ((q.x - mid) / reach.max(1e-6)).clamp(-1.2, 1.2);
                z -= curve * (1.0 - u * u);
                let lean = 1.0 + (2.0 * curve / reach.max(1e-6)).powi(2);
                meet(outline(q, line, false), (z).abs() - half, *bevel) / lean.sqrt()
            }
            Shape::Ring { big, wide, tall, arc } => {
                let mut q = Vec2::new(p.xz().length() - big, p.y);
                let mut along = 0.0;
                if *arc < 360.0 {
                    // Half the arc to each side of the front.
                    let a = p.z.atan2(p.x).abs();
                    let half = arc.to_radians() * 0.5;
                    if a > half {
                        let end = Vec3::new(half.cos() * big, 0.0, half.sin() * big);
                        let v = Vec3::new(p.x, p.y, p.z.abs()) - end;
                        let out = Vec3::new(half.cos(), 0.0, half.sin());
                        q = Vec2::new(v.dot(out), v.y);
                        along = v.dot(Vec3::new(-half.sin(), 0.0, half.cos()));
                    }
                }
                let k0 = Vec3::new(q.x / wide, q.y / tall, along / wide.min(*tall)).length();
                if (wide - tall).abs() < 1e-6 {
                    return Vec3::new(q.x, q.y, along).length() - wide;
                }
                (k0 - 1.0) * wide.min(*tall)
            }
            Shape::Hull { .. } => self.distance_within(p, f32::MAX),
            Shape::Many(all) => all.iter().fold(f32::MAX, |best, s| best.min(s.distance_within(p, best))),
            Shape::Skin(s) => s.distance(p),
            Shape::Loft { form, .. } => form.skin.distance(p),
            Shape::Text(t) => t.distance(p, f32::MAX),
            Shape::Wrap(w) => w.distance(p, f32::MAX),
        }
    }

    /// The distance, or something at least as big as `most` if it is no
    /// nearer than that.
    pub fn distance_within(&self, p: Vec3, most: f32) -> f32 {
        match self {
            Shape::Hull { planes, round, .. } => {
                let (mut d, mut out) = (f32::MIN, Vec3::Y);
                for (n, e) in planes {
                    let v = n.dot(p) - e;
                    if v > d {
                        (d, out) = (v, *n);
                    }
                }
                if *round <= 0.0 || d <= 0.0 || d - round >= most {
                    return d - round;
                }
                // Straight over a side there is nothing more to find.
                let q = p - out * d;
                if planes.iter().all(|(n, e)| n.dot(q) - e <= 1e-6) {
                    return d - round;
                }
                (p - nearest_inside(planes, p)).length().max(d) - round
            }
            Shape::Many(all) => all.iter().fold(most, |best, s| best.min(s.distance_within(p, best))),
            Shape::Tube { stops, flat } => tube(p, stops, *flat, most),
            Shape::Text(t) => t.distance(p, most),
            Shape::Wrap(w) => w.distance(p, most),
            Shape::Skin(s) => s.distance_within(p, most),
            Shape::Loft { form, .. } => form.skin.distance_within(p, most),
            _ => self.distance(p),
        }
    }

    /// The box it fits in.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        match self {
            Shape::Ball { r } => (-*r, *r),
            Shape::Box { h, top, .. } => {
                let s = top.max(Vec2::ONE);
                let h = Vec3::new(h.x * s.x, h.y, h.z * s.y);
                (-h, h)
            }
            Shape::Cyl { r0, r1, h, .. } => {
                let r = r0.max(*r1);
                (Vec3::new(-r, 0.0, -r), Vec3::new(r, *h, r))
            }
            Shape::Tube { stops, .. } => stops.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), s| {
                let r = Vec3::splat(s.wide.max(s.thin));
                (a.min(s.at - r), b.max(s.at + r))
            }),
            Shape::Lathe { line } => {
                let r = line.iter().map(|p| p.x).fold(0.0, f32::max);
                let (a, b) = line.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
                (Vec3::new(-r, a, -r), Vec3::new(r, b, r))
            }
            Shape::Plate {
                line, half, curve, plane, ..
            } => {
                let (a, b) = line.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
                let (x, y) = (plane.back(a, curve.min(0.0) - half), plane.back(b, curve.max(0.0) + half));
                (x.min(y), x.max(y))
            }
            Shape::Ring { big, wide, tall, .. } => {
                let r = Vec3::new(big + wide, *tall, big + wide);
                (-r, r)
            }
            Shape::Hull { points, round, .. } => {
                let (a, b) = points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
                (a - Vec3::splat(*round), b + Vec3::splat(*round))
            }
            Shape::Many(all) => all
                .iter()
                .map(Shape::bounds)
                .fold((Vec3::MAX, Vec3::MIN), |(a, b), (c, d)| (a.min(c), b.max(d))),
            Shape::Skin(s) => s.bounds,
            Shape::Loft { form, .. } => form.skin.bounds,
            Shape::Text(t) => t.bounds(),
            Shape::Wrap(w) => w.corners().iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p))),
        }
    }

    /// The letters it is made of, if it is.
    pub fn letters(&self) -> Option<&Arc<Letters>> {
        match self {
            Shape::Text(t) => Some(t),
            Shape::Wrap(w) => w.what.letters(),
            _ => None,
        }
    }

    /// About how thin its thinnest bit is.
    pub fn thinnest(&self) -> f32 {
        let all = || {
            let (a, b) = self.bounds();
            (b - a).min_element()
        };
        match self {
            Shape::Tube { stops, .. } => {
                // The thinnest typical place, not the point it ends in.
                let mut v: Vec<f32> = stops.iter().map(|s| 2.0 * s.wide.min(s.thin)).collect();
                v.sort_by(f32::total_cmp);
                v[v.len() / 4].max(v[v.len() - 1] * 0.2)
            }
            Shape::Many(s) => s.iter().map(Shape::thinnest).fold(0.0, f32::max),
            Shape::Plate { half, .. } => 2.0 * half,
            Shape::Loft { form, .. } => form.thin.min(all()),
            Shape::Skin(s) => s.sheet.unwrap_or(f32::MAX).min(all()),
            Shape::Text(t) => 2.0 * t.half.min(t.deep),
            Shape::Wrap(w) => w.what.thinnest() * w.stretch,
            Shape::Ring { wide, tall, .. } => 2.0 * wide.min(*tall),
            Shape::Lathe { line } => {
                // Walls: the smallest gap between far apart bits of the line.
                let all = all();
                let mut m = all;
                for i in 0..line.len() {
                    for j in i + 2..line.len() {
                        if i == 0 && j == line.len() - 1 {
                            continue;
                        }
                        m = m.min((line[i] - line[j]).length().max(all * 0.02));
                    }
                }
                m
            }
            _ => all(),
        }
    }
}

/// `most`: see [`Shape::distance_within`].
fn tube(p: Vec3, stops: &[Stop], flat: bool, most: f32) -> f32 {
    let mut best = most;
    let last = stops.len().saturating_sub(2);
    for (i, w) in stops.windows(2).enumerate() {
        let (a, b) = (&w[0], &w[1]);
        let e = b.at - a.at;
        let len2 = e.length_squared();
        if len2 < 1e-14 {
            continue;
        }
        let pa = p - a.at;
        // Too far off to matter, even at its thickest.
        let far = (pa - e * (pa.dot(e) / len2).clamp(0.0, 1.0)).length_squared();
        let reach = best + a.wide.max(a.thin).max(b.wide).max(b.thin);
        if reach < 0.0 || far > reach * reach {
            continue;
        }
        let len = len2.sqrt();
        let dir = e / len;
        let y = pa.dot(dir);
        let raw = y / len;
        let x = (pa - dir * y).length();
        // The nearest ball of the round cone sits a little up or down the
        // line when the thickness changes.
        let foot = |ra: f32, rb: f32| -> (f32, f32) {
            let s = ((ra - rb) / len).clamp(-0.98, 0.98);
            (s, y - x * s / (1.0 - s * s).sqrt())
        };
        let mut d = if (a.wide - a.thin).abs() < 1e-5 && (b.wide - b.thin).abs() < 1e-5 {
            let (s, f) = foot(a.wide, b.wide);
            if f <= 0.0 {
                pa.length() - a.wide
            } else if f >= len {
                (p - b.at).length() - b.wide
            } else {
                x * (1.0 - s * s).sqrt() + y * s - a.wide
            }
        } else {
            let (_, f) = foot(a.wide.min(a.thin), b.wide.min(b.thin));
            let t = (f / len).clamp(0.0, 1.0);
            let v = p - (a.at + e * t);
            let (rw, rt) = (a.wide + (b.wide - a.wide) * t, a.thin + (b.thin - a.thin) * t);
            let side = a.side + (b.side - a.side) * t;
            let side = (side - dir * side.dot(dir)).normalize_or(dir.any_orthonormal_vector());
            let up = dir.cross(side);
            let q = Vec3::new(v.dot(side), v.dot(up), v.dot(dir));
            let r = Vec3::new(rw.max(1e-5), rt.max(1e-5), rw.min(rt).max(1e-5));
            ellipsoid(q, r)
        };
        if flat {
            // Cut square at the two ends.
            if i == 0 {
                d = d.max(-raw * len);
            }
            if i == last {
                d = d.max((raw - 1.0) * len);
            }
        }
        best = best.min(d);
    }
    if best == f32::MAX {
        stops.first().map_or(1e9, |s| (p - s.at).length() - s.wide)
    } else {
        best
    }
}

/// A smooth line through points (Catmull-Rom), `n` pieces between two.
pub fn smooth_line<T>(pts: &[T], n: usize, closed: bool) -> Vec<(T, f32)>
where
    T: Copy + std::ops::Add<Output = T> + std::ops::Sub<Output = T> + std::ops::Mul<f32, Output = T>,
{
    let len = pts.len();
    if len < 3 {
        return pts.iter().enumerate().map(|(i, p)| (*p, i as f32)).collect();
    }
    let get = |i: i32| -> T {
        if closed {
            pts[i.rem_euclid(len as i32) as usize]
        } else if i < 0 {
            pts[0] + pts[0] - pts[1]
        } else if i >= len as i32 {
            pts[len - 1] + pts[len - 1] - pts[len - 2]
        } else {
            pts[i as usize]
        }
    };
    let spans = if closed { len } else { len - 1 };
    let mut out = Vec::new();
    for i in 0..spans as i32 {
        let (a, b, c, d) = (get(i - 1), get(i), get(i + 1), get(i + 2));
        for k in 0..n {
            let t = k as f32 / n as f32;
            let v = b * 2.0 + (c - a) * t + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (t * t) + (b * 3.0 - a - c * 3.0 + d) * (t * t * t);
            out.push((v * 0.5, i as f32 + t));
        }
    }
    if !closed {
        out.push((pts[len - 1], (len - 1) as f32));
    }
    out
}

/// Faces of the tightest solid around points, wound outward.
pub fn hull(points: &[Vec3]) -> Option<Vec<[usize; 3]>> {
    let (lo, hi) = points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let size = (hi - lo).max_element();
    let eps = size * 1e-5;
    if points.len() < 4 || size <= 0.0 {
        return None;
    }
    let far = |f: &dyn Fn(Vec3) -> f32| (0..points.len()).max_by(|&a, &b| f(points[a]).total_cmp(&f(points[b])));
    let a = far(&|p| -p.x - p.y * 0.01)?;
    let b = far(&|p| (p - points[a]).length())?;
    let ab = (points[b] - points[a]).normalize_or_zero();
    let c = far(&|p| (p - points[a]).cross(ab).length())?;
    let n = (points[b] - points[a]).cross(points[c] - points[a]).normalize_or_zero();
    let d = far(&|p| (p - points[a]).dot(n).abs())?;
    if (points[d] - points[a]).dot(n).abs() < eps * 10.0 {
        return None;
    }
    // Moved by less than anyone can see, so that no four lie in one plane:
    // flat sides with many corners would otherwise tear.
    let nudge = |i: usize, k: u32| {
        let h = (i as u32 * 3 + k + 1).wrapping_mul(0x9E37_79B1);
        ((h ^ (h >> 15)).wrapping_mul(0x85EB_CA77) as f64 / u32::MAX as f64 - 0.5) * size as f64 * 2e-6
    };
    let pts: Vec<DVec3> = (0..points.len())
        .map(|i| points[i].as_dvec3() + DVec3::new(nudge(i, 0), nudge(i, 1), nudge(i, 2)))
        .collect();
    let mid = (pts[a] + pts[b] + pts[c] + pts[d]) * 0.25;
    let normal = |f: &[usize; 3]| (pts[f[1]] - pts[f[0]]).cross(pts[f[2]] - pts[f[0]]);
    let mut faces: Vec<[usize; 3]> = vec![[a, b, c], [a, b, d], [a, c, d], [b, c, d]];
    for f in &mut faces {
        if normal(f).dot(pts[f[0]] - mid) < 0.0 {
            f.swap(1, 2);
        }
    }
    for (i, p) in pts.iter().enumerate() {
        if [a, b, c, d].contains(&i) {
            continue;
        }
        let (gone, kept): (Vec<[usize; 3]>, Vec<[usize; 3]>) = faces.iter().copied().partition(|f| normal(f).dot(*p - pts[f[0]]) > 0.0);
        if gone.is_empty() {
            continue;
        }
        let mut edges: std::collections::BTreeSet<(usize, usize)> = Default::default();
        for f in &gone {
            for k in 0..3 {
                let e = (f[k], f[(k + 1) % 3]);
                if !edges.remove(&(e.1, e.0)) {
                    edges.insert(e);
                }
            }
        }
        faces = kept;
        faces.extend(edges.into_iter().map(|(a, b)| [a, b, i]));
    }
    Some(faces)
}

/// The place nearest to `p` behind all planes, closely enough: stepping onto
/// one plane after the other, minding the way each step took before.
fn nearest_inside(planes: &[(Vec3, f32)], p: Vec3) -> Vec3 {
    let mut q = p;
    let mut back = [0.0f32; 64];
    for _ in 0..12 {
        let was = q;
        for ((n, d), b) in planes.iter().zip(&mut back) {
            let over = (n.dot(q) - d + *b).max(0.0);
            q += *n * (*b - over);
            *b = over;
        }
        if (q - was).length_squared() < 1e-12 {
            break;
        }
    }
    q
}

pub fn hull_shape(points: Vec<Vec3>, round: f32) -> Option<Shape> {
    let faces = hull(&points)?;
    // Rounder than it is thick would leave nothing.
    let mid = points.iter().sum::<Vec3>() / points.len() as f32;
    let deep = faces
        .iter()
        .filter_map(|f| {
            let [a, b, c] = f.map(|i| points[i]);
            let n = (b - a).cross(c - a).try_normalize()?;
            Some(n.dot(a - mid))
        })
        .fold(f32::MAX, f32::min);
    let round = round.min(deep * 0.8).max(0.0);
    let (lo, hi) = points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let slack = (hi - lo).max_element() as f64 * 2e-5;
    let mut planes: Vec<(Vec3, f32)> = Vec::new();
    for f in &faces {
        let p = f.map(|i| points[i].as_dvec3());
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        // A sliver's own direction means nothing; its neighbours tell.
        if n == DVec3::ZERO || points.iter().any(|q| n.dot(q.as_dvec3() - p[0]) > slack) {
            continue;
        }
        let d = n.dot(p[0]) as f32 - round;
        let n = n.as_vec3();
        if !planes.iter().any(|(m, e)| m.dot(n) > 0.99999 && (e - d).abs() < 1e-5) {
            planes.push((n, d));
        }
    }
    // Its own box too: no place is nearer to the hull than to that.
    for n in [Vec3::X, Vec3::Y, Vec3::Z] {
        planes.push((n, n.dot(hi) - round));
        planes.push((-n, -n.dot(lo) - round));
    }
    Some(Shape::Hull { planes, points, round })
}

impl Shape {
    /// What is taken out of a tube or cylinder to leave a pipe with open
    /// ends and a wall this thick.
    pub fn bored(&self, wall: f32) -> Option<Shape> {
        match self {
            Shape::Tube { stops, .. } => {
                let mut inner = stops.clone();
                for s in &mut inner {
                    (s.wide, s.thin) = ((s.wide - wall).max(wall * 0.05), (s.thin - wall).max(wall * 0.05));
                }
                let n = inner.len();
                let closed = stops[0].at.distance(stops[n - 1].at) < 1e-6;
                if !closed {
                    // Out past both ends, so that nothing closes them.
                    for (end, next) in [(0, 1), (n - 1, n - 2)] {
                        let way = (stops[end].at - stops[next].at).normalize_or_zero();
                        inner[end].at += way * stops[end].wide.max(stops[end].thin);
                    }
                }
                Some(Shape::Tube {
                    stops: inner,
                    flat: !closed,
                })
            }
            Shape::Cyl { r0, r1, h, .. } => {
                // A cylinder begins at 0, so its bore does too: as a tube it
                // may begin before.
                let more = r0.max(*r1);
                let slope = (r1 - r0) / h;
                let stop = |y: f32| {
                    let r = (r0 + slope * y - wall).max(wall * 0.05);
                    Stop {
                        at: Vec3::Y * y,
                        wide: r,
                        thin: r,
                        side: Vec3::Z,
                    }
                };
                Some(Shape::Tube {
                    stops: vec![stop(-more), stop(h + more)],
                    flat: true,
                })
            }
            _ => None,
        }
    }

    /// Half thickness of a tube at the place on it nearest to `p`.
    pub fn thickness(&self, p: Vec3) -> f32 {
        let Shape::Tube { stops, .. } = self else {
            return self.thinnest() * 0.5;
        };
        let mut best = (f32::MAX, 0.0);
        for w in stops.windows(2) {
            let v = w[1].at - w[0].at;
            let t = ((p - w[0].at).dot(v) / v.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let far = (p - w[0].at - v * t).length_squared();
            if far < best.0 {
                let (a, b) = (w[0].wide.min(w[0].thin), w[1].wide.min(w[1].thin));
                best = (far, a + (b - a) * t);
            }
        }
        best.1
    }

    /// Along a tube from its start, and beside its middle: right, up.
    pub fn beside(&self, p: Vec3) -> (f32, f32, f32) {
        let Shape::Tube { stops, .. } = self else {
            return (p.y, p.x, p.z);
        };
        let (mut best, mut run, mut out) = (f32::MAX, 0.0, (0.0, 0.0, 0.0));
        for w in stops.windows(2) {
            let v = w[1].at - w[0].at;
            let len = v.length().max(1e-9);
            let t = ((p - w[0].at).dot(v) / (len * len)).clamp(0.0, 1.0);
            let q = p - w[0].at - v * t;
            if q.length_squared() < best {
                best = q.length_squared();
                let up = w[0].side.cross(v).try_normalize().unwrap_or(v.any_orthonormal_vector() / len);
                let side = v.cross(up) / len;
                out = (run + len * t, q.dot(side), q.dot(up));
            }
            run += len;
        }
        out
    }

    /// How far along a tube or cylinder a place is, and how far around.
    pub fn along(&self, p: Vec3) -> (f32, f32) {
        match self {
            Shape::Tube { stops, .. } => {
                let (mut best, mut run, mut out) = (f32::MAX, 0.0, (0.0, 0.0));
                for w in stops.windows(2) {
                    let v = w[1].at - w[0].at;
                    let len = v.length().max(1e-9);
                    let t = ((p - w[0].at).dot(v) / (len * len)).clamp(0.0, 1.0);
                    let q = p - w[0].at - v * t;
                    if q.length_squared() < best {
                        best = q.length_squared();
                        let side = w[0].side.cross(v).normalize_or(Vec3::X);
                        let up = side.cross(v).normalize_or(Vec3::Y);
                        let r = w[0].wide + (w[1].wide - w[0].wide) * t;
                        out = (run + len * t, q.dot(up).atan2(q.dot(side)) * r.max(1e-3));
                    }
                    run += len;
                }
                out
            }
            Shape::Cyl { r0, r1, .. } => (p.y, p.z.atan2(p.x) * r0.max(*r1)),
            _ => (p.y, p.z.atan2(p.x) * 0.05),
        }
    }

    /// The same ball, cylinder or tube with only this many flat sides, for
    /// low-poly models. None for the other shapes.
    pub fn with_sides(&self, sides: usize) -> Option<Shape> {
        let n = sides.clamp(3, 24);
        let turn = |k: usize, half: f32| ((k as f32 + half) / n as f32 * std::f32::consts::TAU).sin_cos();
        match self {
            Shape::Ball { r } => {
                // Rows of corners, each turned half a step from the last.
                let rows = (n / 2).max(2);
                let mut p = vec![Vec3::new(0.0, r.y, 0.0), Vec3::new(0.0, -r.y, 0.0)];
                for row in 1..rows {
                    let (out, up) = (std::f32::consts::PI * row as f32 / rows as f32).sin_cos();
                    p.extend((0..n).map(|k| {
                        let (s, c) = turn(k, (row % 2) as f32 * 0.5);
                        Vec3::new(r.x * out * c, r.y * up, r.z * out * s)
                    }));
                }
                hull_shape(p, 0.0)
            }
            Shape::Cyl { r0, r1, h, .. } => {
                let ring = |r: f32, y: f32| {
                    (0..if r > 1e-6 { n } else { 1 })
                        .map(|k| {
                            let (s, c) = turn(k, 0.5);
                            Vec3::new(r * c, y, r * s)
                        })
                        .collect::<Vec<_>>()
                };
                hull_shape([ring(*r0, 0.0), ring(*r1, *h)].concat(), 0.0)
            }
            Shape::Tube { stops, .. } => {
                let last = stops.len() - 1;
                let rings: Vec<Vec<Vec3>> = stops
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let way = |a: usize, b: usize| (stops[b].at - stops[a].at).normalize_or_zero();
                        let along = (way(i.saturating_sub(1), i) + way(i, (i + 1).min(last))).normalize_or(Vec3::Y);
                        let side = (s.side - along * s.side.dot(along))
                            .try_normalize()
                            .unwrap_or(along.any_orthonormal_vector());
                        let up = side.cross(along);
                        (0..n)
                            .map(|k| {
                                let (a, b) = turn(k, 0.5);
                                s.at + side * (s.wide * b) + up * (s.thin * a)
                            })
                            .collect()
                    })
                    .collect();
                let all: Vec<Shape> = rings.windows(2).filter_map(|w| hull_shape(w.concat(), 0.0)).collect();
                (!all.is_empty()).then_some(Shape::Many(all))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_have_the_right_sign_and_size() {
        let b = Shape::Box {
            h: Vec3::splat(0.5),
            round: 0.0,
            top: Vec2::ONE,
        };
        assert!((b.distance(Vec3::X) - 0.5).abs() < 1e-5);
        assert!(b.distance(Vec3::ZERO) < -0.49);
        let c = Shape::Cyl {
            r0: 0.5,
            r1: 0.0,
            h: 1.0,
            round: 0.0,
        };
        assert!(c.distance(Vec3::new(0.0, 0.3, 0.0)) < 0.0 && c.distance(Vec3::new(0.4, 0.8, 0.0)) > 0.0);
        let r = Shape::Ring {
            big: 1.0,
            wide: 0.1,
            tall: 0.1,
            arc: 180.0,
        };
        assert!(r.distance(Vec3::X) < 0.0 && r.distance(-Vec3::X) > 0.5);
    }

    #[test]
    fn a_hull_holds_all_its_points_and_no_more() {
        // Rings with flat ends and flat sides, as real models have them.
        for n in 3..24 {
            let ring = |r: f32, y: f32| {
                (0..n).map(move |k| {
                    let (s, c) = (k as f32 / n as f32 * std::f32::consts::TAU).sin_cos();
                    Vec3::new(r * c, y, r * s * 1.6)
                })
            };
            let p: Vec<Vec3> = ring(0.09, 0.12).chain(ring(0.13, 0.07)).chain(ring(0.09, 0.02)).collect();
            let s = hull_shape(p.clone(), 0.0).unwrap();
            for q in &p {
                assert!(s.distance(*q).abs() < 1e-4, "{n}: a corner is {} off", s.distance(*q));
            }
            assert!(
                (s.distance(Vec3::new(0.0, 0.07, 0.0)) + 0.05).abs() < 1e-3,
                "{n}: a side is missing"
            );
        }
    }

    #[test]
    fn a_cube_has_a_hull() {
        let pts: Vec<Vec3> = (0..8)
            .map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32))
            .collect();
        let f = hull(&pts).unwrap();
        assert_eq!(f.len(), 12);
        let s = hull_shape(pts, 0.0).unwrap();
        assert!(s.distance(Vec3::splat(0.5)) < -0.49 && s.distance(Vec3::splat(1.2)) > 0.19);
        assert!(hull(&[Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y]).is_none());
    }
}
