//! A form through a row of outlines: blades, boat hulls, gun stocks, caps.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::shape::{Plane, smooth_line};
use crate::skin::Skin;

/// The faces of such a form.
pub struct Form {
    pub skin: Skin,
    /// About how thin it is.
    pub thin: f32,
    /// What it was made of, for those who draw it again: voxels do.
    pub made: Option<Made>,
    /// The same for forms that are the same.
    id: u64,
}

pub struct Made {
    pub stops: Vec<Stop>,
    pub plane: Plane,
    pub smooth: bool,
    pub way: Way,
}

/// How a form runs from outline to outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A soft curve through all of them.
    Soft,
    /// Flat from one to the next.
    Straight,
    /// As pulled sheet metal: a curve that never swings out beyond them.
    Taut,
}

impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "form {:x}", self.id)
    }
}

impl Form {
    pub fn of(skin: Skin, thin: f32) -> Form {
        let mut id = 0xcbf2_9ce4_8422_2325u64;
        for v in skin.points.iter().flat_map(|p| p.to_array()) {
            id = (id ^ v.to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Form {
            skin,
            thin,
            made: None,
            id,
        }
    }
}

/// An outline and where its 0,0 lies.
#[derive(Clone, Debug)]
pub struct Stop {
    pub at: Vec3,
    pub line: Vec<Vec2>,
}

fn area(line: &[Vec2]) -> f32 {
    (0..line.len()).map(|i| line[i].perp_dot(line[(i + 1) % line.len()])).sum::<f32>() * 0.5
}

fn around(line: &[Vec2]) -> f32 {
    (0..line.len()).map(|i| line[i].distance(line[(i + 1) % line.len()])).sum()
}

/// The same outline with `n` points, evenly along it from its first.
fn even(line: &[Vec2], n: usize) -> Vec<Vec2> {
    let step = around(line) / n as f32;
    let mut out = Vec::with_capacity(n);
    let mut run = 0.0;
    for i in 0..line.len() {
        let (a, b) = (line[i], line[(i + 1) % line.len()]);
        let long = a.distance(b);
        while out.len() < n && out.len() as f32 * step <= run + long {
            let t = ((out.len() as f32 * step - run) / long.max(1e-12)).clamp(0.0, 1.0);
            out.push(a.lerp(b, t));
        }
        run += long;
    }
    out.resize(n, line[0]);
    out
}

/// Fills a flat outline with triangles, ear by ear.
pub fn fill(line: &[Vec2]) -> Vec<[usize; 3]> {
    let way = area(line).signum();
    let mut left: Vec<usize> = (0..line.len()).collect();
    let mut out = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&k| {
            let [a, b, c] = [left[(k + n - 1) % n], left[k], left[(k + 1) % n]];
            let [p, q, r] = [a, b, c].map(|i| line[i]);
            let turn = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a) * way;
            turn(p, q, r) > 0.0
                && !left.iter().any(|&i| {
                    let x = line[i];
                    ![a, b, c].contains(&i) && turn(p, q, x) >= 0.0 && turn(q, r, x) >= 0.0 && turn(r, p, x) >= 0.0
                })
        });
        // Points in one line have no ear: any of them will do.
        let k = ear.unwrap_or(0);
        out.push([left[(k + n - 1) % n], left[k], left[(k + 1) % n]]);
        left.remove(k);
    }
    out.push([left[0], left[1], left[2]]);
    out
}

/// The outlines with as many points each, all the same way round.
fn alike(stops: &[Stop], smooth: bool) -> Option<Vec<Vec<Vec2>>> {
    let mut lines: Vec<Vec<Vec2>> = stops.iter().map(|s| s.line.clone()).collect();
    if smooth {
        for l in &mut lines {
            *l = smooth_line(l, 5, true).into_iter().map(|p| p.0).collect();
        }
    }
    // Point goes to point when there are as many, else by the way around.
    if lines.iter().any(|l| l.len() != lines[0].len()) {
        let n = lines.iter().map(Vec::len).max()?.max(48);
        for l in &mut lines {
            *l = even(l, n);
        }
    }
    let way = lines.iter().map(|l| area(l)).max_by(|a, b| a.abs().total_cmp(&b.abs()))?;
    for l in &mut lines {
        if area(l) * way < 0.0 {
            l[1..].reverse();
        }
    }
    Some(lines)
}

/// An outline with its corners rounded, each by its own radius. Every corner
/// gets as many points, so that corners still go to corners.
pub fn rounded(line: &[Vec2], round: &[f32]) -> Vec<Vec2> {
    let n = line.len();
    let steps = 6;
    let mut out = Vec::with_capacity(n * (steps + 1));
    for i in 0..n {
        let (a, p, b) = (line[(i + n - 1) % n], line[i], line[(i + 1) % n]);
        let (u, v) = ((a - p).normalize_or_zero(), (b - p).normalize_or_zero());
        // How far from the corner the round begins, at most half a side.
        let half = (u.angle_to(v).abs() * 0.5).max(1e-3);
        let far = (round[i.min(round.len() - 1)] / half.tan())
            .min(a.distance(p) * 0.49)
            .min(b.distance(p) * 0.49);
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            // Close to a circle, and it meets both sides without a kink.
            let (q, r) = (p + u * far, p + v * far);
            let w = half.sin();
            let (c0, c1, c2) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * w, t * t);
            out.push((q * c0 + p * c1 + r * c2) / (c0 + c1 + c2));
        }
    }
    out
}

/// A curve through values at `x` that turns only where they turn.
fn taut(x: &[f32], y: &[Vec3], each: usize) -> Vec<Vec3> {
    let n = x.len();
    let rise: Vec<Vec3> = (0..n - 1).map(|i| (y[i + 1] - y[i]) / (x[i + 1] - x[i])).collect();
    let slope = |i: usize| -> Vec3 {
        if i == 0 || i == n - 1 {
            // An end goes on as the curve beside it bends.
            let k = if i == 0 { 0 } else { n - 2 };
            let (j, near, far) = if i == 0 {
                (1, x[1] - x[0], x[2] - x[1])
            } else {
                (n - 3, x[n - 1] - x[n - 2], x[n - 2] - x[n - 3])
            };
            let mut out = rise[k];
            for a in 0..3 {
                let s = rise[k][a] + (rise[k][a] - rise[j][a]) * near / (near + far);
                out[a] = if s * rise[k][a] <= 0.0 {
                    0.0
                } else {
                    s.clamp(-3.0 * rise[k][a].abs(), 3.0 * rise[k][a].abs())
                };
            }
            return out;
        }
        let (h0, h1) = (x[i] - x[i - 1], x[i + 1] - x[i]);
        let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        let mut out = Vec3::ZERO;
        for a in 0..3 {
            let (p, q) = (rise[i - 1][a], rise[i][a]);
            if p * q > 0.0 {
                out[a] = (w0 + w1) / (w0 / p + w1 / q);
            }
        }
        out
    };
    let slopes: Vec<Vec3> = (0..n).map(slope).collect();
    let mut out = Vec::with_capacity((n - 1) * each + 1);
    for i in 0..n - 1 {
        let h = x[i + 1] - x[i];
        for k in 0..each {
            let t = k as f32 / each as f32;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                y[i] * (2.0 * t3 - 3.0 * t2 + 1.0)
                    + slopes[i] * h * (t3 - 2.0 * t2 + t)
                    + y[i + 1] * (3.0 * t2 - 2.0 * t3)
                    + slopes[i + 1] * h * (t3 - t2),
            );
        }
    }
    out.push(y[n - 1]);
    out
}

/// `smooth` rounds the outlines; `way` says how it goes from one to the next.
pub fn loft(stops: &[Stop], plane: Plane, smooth: bool, way: Way) -> Option<Form> {
    let lines = alike(stops, smooth)?;
    let rows = lines
        .iter()
        .zip(stops)
        .map(|(l, s)| l.iter().map(|p| s.at + plane.back(*p, 0.0)).collect::<Vec<Vec3>>())
        .collect();
    let mut form = skin(lines, rows, way)?;
    form.made = Some(Made {
        stops: stops.to_vec(),
        plane,
        smooth,
        way,
    });
    Some(form)
}

/// Like [`loft`], with the outlines turned so that they stay square to the
/// way from place to place. `form` sizes and twists an outline by how far
/// along it is.
pub fn follow(stops: &[Stop], plane: Plane, smooth: bool, straight: bool, form: impl Fn(&mut [Vec2], f32)) -> Option<Form> {
    let lines = alike(stops, smooth)?;
    let at: Vec<Vec3> = stops.iter().map(|s| s.at).collect();
    let last = at.len() - 1;
    let way: Vec<(Vec3, f32)> = if straight || last < 2 {
        at.iter().enumerate().map(|(i, p)| (*p, i as f32)).collect()
    } else {
        smooth_line(&at, (96 / last).clamp(2, 10), false)
    };
    let mut across = Vec3::ZERO;
    across[plane.across()] = 1.0;
    let first = (at[1] - at[0]).normalize_or(across);
    if first.dot(across) < 0.0 {
        across = -across;
    }
    let mut turn = glam::Quat::from_rotation_arc(across, first);
    let mut was = first;
    let (mut done, mut rows) = (Vec::new(), Vec::new());
    for (k, (p, t)) in way.iter().enumerate() {
        let (a, b) = (way[k.saturating_sub(1)].0, way[(k + 1).min(way.len() - 1)].0);
        // At a corner the outline stands half way between the two sides.
        let (u, v) = ((*p - a).normalize_or_zero(), (b - *p).normalize_or_zero());
        let ahead = (u + v).normalize_or(was);
        turn = glam::Quat::from_rotation_arc(was, ahead) * turn;
        was = ahead;
        let i = (*t as usize).min(last - 1);
        let mut line: Vec<Vec2> = lines[i].iter().zip(&lines[i + 1]).map(|(a, b)| a.lerp(*b, t - i as f32)).collect();
        form(&mut line, t / last as f32);
        // Across a mitred corner it is wider the way it bends.
        let wide = if u == Vec3::ZERO || v == Vec3::ZERO {
            1.0
        } else {
            ahead.dot(u).max(0.4)
        };
        let bend = (v - u).normalize_or_zero();
        rows.push(
            line.iter()
                .map(|q| {
                    let d = turn * plane.back(*q, 0.0);
                    *p + d + bend * d.dot(bend) * (1.0 / wide - 1.0)
                })
                .collect::<Vec<Vec3>>(),
        );
        done.push(line);
    }
    skin(done, rows, Way::Straight)
}

/// Closed faces over rows of points; `lines` are the same rows, flat.
fn skin(lines: Vec<Vec<Vec2>>, rows: Vec<Vec<Vec3>>, way: Way) -> Option<Form> {
    let n = lines[0].len();
    // How far it is from row to row, on the whole.
    let mut far = vec![0.0f32];
    for r in rows.windows(2) {
        let step = r[0].iter().zip(&r[1]).map(|(a, b)| a.distance(*b)).sum::<f32>() / n as f32;
        far.push(far[far.len() - 1] + step.max(1e-6));
    }
    let columns: Vec<Vec<Vec3>> = (0..n)
        .map(|k| {
            let c: Vec<Vec3> = rows.iter().map(|r| r[k]).collect();
            match way {
                Way::Taut if c.len() > 2 => taut(&far, &c, 8),
                Way::Soft => smooth_line(&c, 6, false).into_iter().map(|p| p.0).collect(),
                _ => c,
            }
        })
        .collect();
    let m = columns[0].len();
    let mut points: Vec<Vec3> = Vec::new();
    let mut known: HashMap<[i32; 3], u32> = HashMap::new();
    let mut id = |p: Vec3| {
        *known.entry((p * 1e5).round().as_ivec3().to_array()).or_insert_with(|| {
            points.push(p);
            points.len() as u32 - 1
        })
    };
    let grid: Vec<Vec<u32>> = columns.iter().map(|c| c.iter().map(|p| id(*p)).collect()).collect();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    for k in 0..n {
        let (a, b) = (&grid[k], &grid[(k + 1) % n]);
        for i in 0..m - 1 {
            faces.push([a[i], b[i], b[i + 1]]);
            faces.push([a[i], b[i + 1], a[i + 1]]);
        }
    }
    for (row, turned) in [(0, true), (m - 1, false)] {
        let line = &lines[if row == 0 { 0 } else { lines.len() - 1 }];
        for f in fill(line) {
            let [a, b, c] = f.map(|k| grid[k][row]);
            faces.push(if turned { [a, c, b] } else { [a, b, c] });
        }
    }
    faces.retain(|f| f[0] != f[1] && f[1] != f[2] && f[2] != f[0]);
    let inside: f32 = faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| points[i as usize] - points[0]);
            a.dot(b.cross(c))
        })
        .sum();
    if inside.abs() < 1e-15 {
        return None;
    }
    if inside < 0.0 {
        faces.iter_mut().for_each(|f| f.swap(1, 2));
    }
    // The narrower quarter of its outlines, without points at the ends.
    let mut thin: Vec<f32> = lines.iter().map(|l| 2.0 * area(l).abs() / around(l).max(1e-9)).collect();
    thin.sort_by(f32::total_cmp);
    let thin = thin[thin.len() / 4].max(thin[thin.len() - 1] * 0.2) * 1.2;
    let faces = faces.into_iter().map(|f| f.map(|i| (i, 0))).collect();
    Some(Form::of(Skin::new(points, faces, vec![[0; 3]], 0.0, 40.0), thin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_loft_is_a_box_and_a_bent_outline_stays_hollow() {
        let sq = |r: f32| vec![Vec2::new(-r, -r), Vec2::new(r, -r), Vec2::new(r, r), Vec2::new(-r, r)];
        let at = |y: f32, line: Vec<Vec2>| Stop { at: Vec3::Y * y, line };
        let f = loft(&[at(0.0, sq(0.5)), at(2.0, sq(0.5))], Plane::Top, false, Way::Soft).unwrap();
        assert!(f.skin.closed);
        assert!((f.skin.distance(Vec3::new(0.0, 1.0, 0.0)) + 0.5).abs() < 1e-3);
        assert!((f.skin.distance(Vec3::new(1.5, 1.0, 0.0)) - 1.0).abs() < 1e-3);
        // A U: its middle is outside, at the ends too.
        let u: Vec<Vec2> = [
            (-1.0, 0.0),
            (1.0, 0.0),
            (1.0, 2.0),
            (0.8, 2.0),
            (0.8, 0.2),
            (-0.8, 0.2),
            (-0.8, 2.0),
            (-1.0, 2.0),
        ]
        .map(|p| Vec2::new(p.0, p.1))
        .to_vec();
        let f = loft(&[at(0.0, u.clone()), at(1.0, u)], Plane::Top, false, Way::Soft).unwrap();
        assert!(f.skin.closed);
        assert!((f.skin.distance(Vec3::new(0.0, 0.0, 1.0)) - 0.8).abs() < 1e-3);
        assert!(f.skin.distance(Vec3::new(0.0, 0.5, 0.1)) < 0.0);
    }

    #[test]
    fn a_taut_form_never_swings_out_and_round_corners_keep_their_radius() {
        let sq = |r: f32| vec![Vec2::new(-r, -r), Vec2::new(r, -r), Vec2::new(r, r), Vec2::new(-r, r)];
        let at = |y: f32, r: f32| Stop {
            at: Vec3::Y * y,
            line: sq(r),
        };
        // Wide, wide, then suddenly narrow: a soft curve bulges, a taut one not.
        let s = [at(0.0, 1.0), at(2.0, 1.0), at(2.2, 0.4), at(3.0, 0.3)];
        let wide = |w: Way| loft(&s, Plane::Top, false, w).unwrap().skin.bounds.1.x;
        assert!(wide(Way::Soft) > 1.02);
        assert_eq!(wide(Way::Taut), 1.0);
        let r = rounded(&sq(1.0), &[0.2, 0.0, 0.2, 0.2]);
        assert_eq!(r.len(), 28);
        // A right corner of radius 0.2 comes 0.2 * (sqrt 2 - 1) short of its point.
        let near = |p: Vec2| r.iter().map(|q| q.distance(p)).fold(f32::MAX, f32::min);
        assert!((near(Vec2::splat(1.0)) - 0.0828).abs() < 2e-3);
        assert!(near(Vec2::new(1.0, -1.0)) < 1e-6);
    }

    #[test]
    fn it_may_end_in_a_point() {
        let ring = |r: f32| {
            (0..12)
                .map(|i| Vec2::from_angle(i as f32 * std::f32::consts::TAU / 12.0) * r)
                .collect::<Vec<_>>()
        };
        let s = [(0.0, 1.0), (1.0, 0.0)].map(|(y, r)| Stop {
            at: Vec3::Y * y,
            line: ring(r),
        });
        let f = loft(&s, Plane::Top, false, Way::Straight).unwrap();
        assert!(f.skin.closed);
        assert!(f.skin.distance(Vec3::new(0.0, 0.9, 0.0)) < 0.0 && f.skin.distance(Vec3::new(0.0, 1.1, 0.0)) > 0.09);
    }
}
