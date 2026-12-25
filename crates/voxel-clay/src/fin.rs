//! Thin skins held by an edge and by rays: fins, sails, bats' wings, fans.

use std::f32::consts::PI;

use glam::Vec3;

use crate::loft::Form;
use crate::shape::smooth_line;
use crate::skin::Skin;

/// What a `fin` line says.
pub struct Fin {
    /// The edge it is held by: one place, or a line of them.
    pub root: Vec<Vec3>,
    /// The free edge, from the same side on.
    pub edge: Vec<Vec3>,
    /// Corners stay corners.
    pub straight: bool,
    /// How many rays there are; `tips`: one to every place of the edge.
    pub rays: usize,
    pub tips: bool,
    /// Thickness at the root and at the free edge.
    pub thick: (f32, f32),
    /// How far the edge draws in between two rays, as a share of their length.
    pub notch: f32,
    /// How much shorter than its rays the skin is.
    pub spines: f32,
    /// How far the middle of the whole hangs or bellies out.
    pub belly: Vec3,
    /// The same between each two rays, most at the edge.
    pub sag: Vec3,
    /// Ripples across the skin, to both sides, that grow to the edge.
    pub wave: f32,
    /// How far the rays bend sideways, as a share of their length.
    pub bow: f32,
    /// How far the middle of each ray bends out of its straight way.
    pub arch: Vec3,
    /// Tears in the free edge, 0 to 1.
    pub torn: f32,
}

/// A place on a line, evenly along its places.
fn on(line: &[Vec3], t: f32) -> Vec3 {
    let x = t.clamp(0.0, 1.0) * (line.len() - 1) as f32;
    let i = (x as usize).min(line.len().saturating_sub(2));
    line.get(i + 1).map_or(line[i], |b| line[i].lerp(*b, x - i as f32))
}

/// The line, softly through its places, in even steps by its length.
fn curve(pts: &[Vec3], straight: bool) -> Vec<Vec3> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    let fine: Vec<Vec3> = if straight {
        pts.to_vec()
    } else {
        smooth_line(pts, 16, false).into_iter().map(|p| p.0).collect()
    };
    let mut run = vec![0.0f32];
    for w in fine.windows(2) {
        run.push(run[run.len() - 1] + w[0].distance(w[1]));
    }
    let all = run[run.len() - 1].max(1e-9);
    (0..=256)
        .map(|k| {
            let s = all * k as f32 / 256.0;
            let i = run.partition_point(|r| *r < s).clamp(1, fine.len() - 1);
            fine[i - 1].lerp(fine[i], (s - run[i - 1]) / (run[i] - run[i - 1]).max(1e-9))
        })
        .collect()
}

impl Fin {
    fn gaps(&self) -> usize {
        let n = if self.tips { self.edge.len() } else { self.rays };
        n.saturating_sub(1)
    }

    /// Places on the skin by share along the root and share out to the edge.
    fn sheet(&self) -> impl Fn(f32, f32) -> Vec3 + '_ {
        let root = curve(&self.root, self.straight);
        let edge = if self.tips {
            self.edge.clone()
        } else {
            curve(&self.edge, self.straight)
        };
        // The root of a ray to a named tip lies as far along as the tip does.
        let gaps = self.gaps();
        let (r0, r1) = (on(&root, 0.5), on(&edge, 0.5));
        let across = on(&edge, 1.0) - on(&edge, 0.0) + on(&root, 1.0) - on(&root, 0.0);
        let normal = across.cross(r1 - r0).normalize_or(Vec3::X);
        move |u: f32, v: f32| {
            let (a, b) = (on(&root, u), on(&edge, u));
            let w = u * gaps.max(1) as f32;
            let w = w - w.floor();
            // 0 on a ray, 1 half way to the next.
            let mid = if gaps > 0 { (w * PI).sin().max(0.0) } else { 0.0 };
            let tear = crate::noise::smooth(Vec3::new(u * gaps.max(2) as f32 * 5.0, a.x + b.y, 0.0) + b * 7.0, 1301).max(0.0) * mid.sqrt();
            let tear = if gaps > 0 { tear } else { 0.0 };
            let out = v * (1.0 - self.notch * mid.powf(0.8) - self.torn * 0.7 * tear);
            let long = (b - a).length();
            let side = normal.cross((b - a).normalize_or_zero());
            let ripple = if gaps > 0 {
                (u * gaps as f32 * PI).sin() + 0.35 * (u * gaps as f32 * 3.0 * PI).sin()
            } else {
                (u * 6.0 * PI + 0.6).sin() + 0.4 * (u * 15.0 * PI).sin()
            };
            let full = (1.0 - (2.0 * u - 1.0).powi(2)) * (3.0 * v * (1.0 - v) + 0.35 * v);
            a + (b - a) * out
                + side * (self.bow * long * 4.0 * out * (1.0 - out))
                + self.arch * (4.0 * out * (1.0 - out))
                + self.belly * full
                + self.sag * (mid * v)
                + normal * (self.wave * ripple * v * v)
        }
    }

    /// The skin, closed all around.
    pub fn skin(&self) -> Option<Form> {
        let at = self.sheet();
        let gaps = self.gaps();
        let columns = if gaps > 0 {
            gaps * (if self.torn > 0.0 { 24 } else { (40 / gaps).clamp(6, 12) })
        } else {
            36
        };
        let rows = 14usize;
        let reach = 1.0 - self.spines;
        let grid: Vec<Vec<Vec3>> = (0..=columns)
            .map(|i| {
                (0..=rows)
                    .map(|j| at(i as f32 / columns as f32, reach * j as f32 / rows as f32))
                    .collect()
            })
            .collect();
        closed(&grid, self.thick, self.root.len() < 2)
    }

    /// The rays, round and tapering, along the skin.
    pub fn rays(&self, ray: (f32, f32)) -> Option<Form> {
        let at = self.sheet();
        let gaps = self.gaps();
        const AROUND: usize = 7;
        const ROWS: usize = 12;
        let (mut points, mut faces) = (Vec::new(), Vec::new());
        for k in 0..=gaps {
            let u = if gaps == 0 { 0.5 } else { k as f32 / gaps as f32 };
            let line: Vec<Vec3> = (0..=ROWS).map(|j| at(u, j as f32 / ROWS as f32)).collect();
            if line[0].distance(line[ROWS]) < 1e-6 {
                continue;
            }
            let from = points.len() as u32;
            let mut side = (line[1] - line[0]).any_orthonormal_vector();
            for j in 0..=ROWS {
                let way = (line[(j + 1).min(ROWS)] - line[j.saturating_sub(1)]).normalize_or(Vec3::Y);
                side = (side - way * side.dot(way)).normalize_or(way.any_orthonormal_vector());
                let up = way.cross(side);
                let r = (ray.0 + (ray.1 - ray.0) * j as f32 / ROWS as f32) * 0.5;
                points.extend((0..AROUND).map(|i| {
                    let (s, c) = (i as f32 / AROUND as f32 * PI * 2.0).sin_cos();
                    line[j] + (side * c + up * s) * r
                }));
            }
            let id = |j: usize, i: usize| from + (j * AROUND + i % AROUND) as u32;
            for i in 0..AROUND {
                for j in 0..ROWS {
                    let (a, b, c, d) = (id(j, i), id(j, i + 1), id(j + 1, i + 1), id(j + 1, i));
                    faces.extend([[a, b, c], [a, c, d]]);
                }
                if i > 0 && i + 1 < AROUND {
                    faces.push([id(0, 0), id(0, i + 1), id(0, i)]);
                    faces.push([id(ROWS, 0), id(ROWS, i), id(ROWS, i + 1)]);
                }
            }
        }
        close(points, faces, ray.0.max(ray.1))
    }
}

/// A sheet through several lines, one after the other, soft both ways.
pub fn sheet_through(lines: &[Vec<Vec3>], thick: (f32, f32), straight: bool) -> Option<Form> {
    let places = lines[0].len();
    let alike = places > 1 && lines.iter().all(|l| l.len() == places);
    let steps = if straight { 1 } else { 4 };
    // Place meets place where all lines have as many, else share meets share.
    let across: Vec<Vec<Vec3>> = lines
        .iter()
        .map(|l| {
            if alike {
                soft(l, steps)
            } else {
                let c = curve(l, straight);
                (0..=64).map(|i| on(&c, i as f32 / 64.0)).collect()
            }
        })
        .collect();
    let grid: Vec<Vec<Vec3>> = (0..across[0].len())
        .map(|i| soft(&across.iter().map(|l| l[i]).collect::<Vec<_>>(), steps))
        .collect();
    closed(&grid, thick, false)
}

/// The line softly through its places, `steps` from each to the next.
fn soft(l: &[Vec3], steps: usize) -> Vec<Vec3> {
    if steps < 2 || l.len() < 3 {
        return l.to_vec();
    }
    smooth_line(l, steps, false).into_iter().map(|p| p.0).collect()
}

/// A grid of places as a skin with two sides, closed all around. `point`: the
/// first places of all its columns are one and the same.
fn closed(grid: &[Vec<Vec3>], thick: (f32, f32), point: bool) -> Option<Form> {
    let (columns, rows) = (grid.len() - 1, grid[0].len() - 1);
    let normal = |i: usize, j: usize| {
        let (a, b) = (grid[i.saturating_sub(1)][j], grid[(i + 1).min(columns)][j]);
        let (c, d) = (grid[i][j.saturating_sub(1)], grid[i][(j + 1).min(rows)]);
        (b - a).cross(d - c).normalize_or_zero()
    };
    let whole = (0..=columns).map(|i| normal(i, rows / 2)).sum::<Vec3>().normalize_or(Vec3::X);
    let mut points = Vec::new();
    for side in [1.0f32, -1.0] {
        for i in 0..=columns {
            for j in 0..=rows {
                let n = if point && j == 0 { whole } else { normal(i, j).normalize_or(whole) };
                let t = thick.0 + (thick.1 - thick.0) * j as f32 / rows as f32;
                points.push(grid[i][j] + n * (t * 0.5 * side));
            }
        }
    }
    let per = (rows + 1) as u32;
    let back = (columns as u32 + 1) * per;
    let id = |i: usize, j: usize| i as u32 * per + j as u32;
    let mut faces: Vec<[u32; 3]> = Vec::new();
    let mut quad = |a: u32, b: u32, c: u32, d: u32| faces.extend([[a, b, c], [a, c, d]]);
    for i in 0..columns {
        for j in 0..rows {
            let (a, b, c, d) = (id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1));
            quad(a, b, c, d);
            quad(a + back, d + back, c + back, b + back);
        }
        for (j, turned) in [(0, false), (rows, true)] {
            let (a, b) = (id(i, j), id(i + 1, j));
            if turned {
                quad(b, b + back, a + back, a)
            } else {
                quad(a, a + back, b + back, b)
            }
        }
    }
    for j in 0..rows {
        for (i, turned) in [(0, true), (columns, false)] {
            let (a, b) = (id(i, j), id(i, j + 1));
            if turned {
                quad(b, b + back, a + back, a)
            } else {
                quad(a, a + back, b + back, b)
            }
        }
    }
    close(points, faces, thick.0.max(thick.1))
}

/// Turned outward, without faces that have no size.
fn close(points: Vec<Vec3>, mut faces: Vec<[u32; 3]>, thin: f32) -> Option<Form> {
    let inside: f32 = faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| points[i as usize] - points[0]);
            a.dot(b.cross(c))
        })
        .sum();
    if inside < 0.0 {
        faces.iter_mut().for_each(|f| f.swap(1, 2));
    }
    faces.retain(|f| {
        let [a, b, c] = f.map(|i| points[i as usize]);
        a != b && b != c && c != a
    });
    if faces.is_empty() || points.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let faces = faces.into_iter().map(|f| f.map(|i| (i, 0))).collect();
    let mut skin = Skin::new(points, faces, vec![[0; 3]], 0.0, 40.0);
    // Half of it, and room for where it folds.
    skin.deepest = thin;
    Some(Form::of(skin, thin))
}
