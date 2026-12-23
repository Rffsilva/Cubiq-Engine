//! Cloth on a moving body: sheets of points held together by their edges,
//! pinned to bones, pulled by gravity, kept outside the body, the floor and
//! the cloth under them (position-based dynamics). Always the same result
//! for the same movement.

use glam::{DQuat, DVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_kata::body::Body;
use voxel_kata::motion::Placed;

use crate::people::shape::{Corner, Shell};

/// Steps of the simulation in a second.
const STEPS: f64 = 480.0;
const ROUNDS: usize = 5;

/// One piece of cloth. Sizes in metres.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Garment {
    pub kind: Cut,
    /// Bone it hangs from: "hips" for a skirt, "arm_r" for a sleeve.
    pub bone: String,
    /// Colour "#rrggbb".
    pub colour: String,
    /// Skirt: height of its upper edge from the bone's joint.
    #[serde(default)]
    pub up: f64,
    /// Length along the body.
    pub length: f64,
    /// Upper edge: half depth and half width.
    pub top: [f64; 2],
    /// Lower edge: half depth and half width. A sleeve: how thick it is,
    /// and how far it hangs below the arm.
    pub hem: [f64; 2],
    /// Skirt: the part of the way round it covers, degrees: 0 front, 90
    /// right, 180 back. A whole circle closes.
    #[serde(default = "round")]
    pub arc: [f64; 2],
    /// Folds round the whole circle.
    #[serde(default)]
    pub pleats: u32,
    /// Depth of a fold at the hem.
    #[serde(default)]
    pub pleat_depth: f64,
    /// How dark the line of a fold is, 0 to 1. Pressed pleats keep their
    /// lines where the cloth is pulled flat.
    #[serde(default)]
    pub pleat_line: f64,
    /// Distance kept from the body.
    #[serde(default = "gap")]
    pub gap: f64,
    /// Points round and along.
    #[serde(default = "points")]
    pub points: [usize; 2],
    /// How stiffly it keeps from bending, 0 to 1.
    #[serde(default = "stiff")]
    pub stiff: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// Hangs down round the hips: skirts, wide trousers, coat tails.
    Skirt,
    /// Round an arm from shoulder to wrist, hanging open below.
    Sleeve,
}

fn round() -> [f64; 2] {
    [0.0, 360.0]
}
fn gap() -> f64 {
    0.012
}
fn points() -> [usize; 2] {
    [72, 28]
}
fn stiff() -> f64 {
    0.15
}

struct Link {
    a: u32,
    b: u32,
    len: f64,
    /// Share of the error taken away each round.
    pull: f64,
}

struct Pin {
    point: usize,
    bone: usize,
    /// Place in the bone's own frame.
    at: DVec3,
    /// It may stray this far (0: held).
    slack: f64,
}

struct Sheet {
    cols: usize,
    rows: usize,
    closed: bool,
    first: usize,
    gap: f64,
    links: Vec<Link>,
    pins: Vec<Pin>,
    colour: Vec3,
    /// Brightness of each column, for the lines of its folds.
    lines: Vec<f32>,
    sleeve: Option<usize>,
}

/// A round-ended rod of the body the cloth stays out of.
struct Rod {
    a: (usize, DVec3),
    b: (usize, DVec3),
    r: f64,
}

/// The sheets as they lie at one moment.
pub struct Drape {
    pub at: Vec<Vec3>,
}

pub struct Wardrobe {
    sheets: Vec<Sheet>,
    rods: Vec<Rod>,
    rest: Vec<DVec3>,
    root: DVec3,
    names: Vec<String>,
}

/// A coloured triangle.
pub struct Face {
    pub at: [Vec3; 3],
    pub colour: Vec3,
}

fn rods(body: &Body) -> Vec<Rod> {
    let find = |n: &str| body.bones.iter().position(|b| b.name == n);
    let h = body.height();
    let mut out = Vec::new();
    let mut add = |a: &str, at: DVec3, b: &str, to: DVec3, r: f64| {
        if let (Some(a), Some(b)) = (find(a), find(b)) {
            out.push(Rod {
                a: (a, at * h),
                b: (b, to * h),
                r: r * h,
            });
        }
    };
    let z = DVec3::ZERO;
    let v = DVec3::new;
    add("hips", v(0.0, 0.0, -0.03), "hips", v(0.0, 0.0, 0.03), 0.068);
    add("hips", v(0.0, 0.03, -0.022), "hips", v(0.0, 0.03, 0.022), 0.062);
    add("spine", z, "chest", z, 0.066);
    add("chest", v(0.0, 0.0, -0.03), "chest", v(0.0, 0.0, 0.03), 0.062);
    add("chest", v(0.0, 0.07, -0.045), "chest", v(0.0, 0.07, 0.045), 0.06);
    for s in ["l", "r"] {
        let n = |x: &str| format!("{x}_{s}");
        add(&n("leg"), z, &n("knee"), z, 0.045);
        add(&n("knee"), z, &n("foot"), z, 0.034);
        add(&n("foot"), v(-0.01, -0.02, 0.0), &n("toe"), v(0.02, 0.0, 0.0), 0.024);
        add(&n("arm"), z, &n("elbow"), z, 0.028);
        add(&n("elbow"), z, &n("hand"), z, 0.021);
    }
    out
}

impl Sheet {
    /// The sheet's points with creases finer than the cloth is worked out
    /// at taken away.
    fn smooth(&self, all: &[Vec3]) -> Vec<Vec3> {
        let mut p = all[self.first..self.first + self.cols * self.rows].to_vec();
        for _ in 0..3 {
            let old = p.clone();
            let at = |c: usize, r: usize| old[r * self.cols + c % self.cols];
            for r in 0..self.rows {
                for c in 0..self.cols {
                    if self.closed || (c > 0 && c + 1 < self.cols) {
                        p[r * self.cols + c] = at(c, r) * 0.5 + (at(c + self.cols - 1, r) + at(c + 1, r)) * 0.25;
                    }
                }
            }
            let old = p.clone();
            for r in 1..self.rows - 1 {
                for c in 0..self.cols {
                    let i = r * self.cols + c;
                    p[i] = old[i] * 0.5 + (old[i - self.cols] + old[i + self.cols]) * 0.25;
                }
            }
        }
        p
    }
}

impl Wardrobe {
    /// Keeps the cloth out of a real person's body instead of the plain
    /// one: rods as thick as the skin is there.
    pub fn fit(&mut self, f: &voxel_human::Figure) {
        let skin: std::collections::BTreeSet<u32> = f
            .part("skin")
            .map(|p| p.levels[0].iter().flatten().copied().collect())
            .unwrap_or_default();
        self.rods.retain(|r| r.a.0 == r.b.0);
        for s in ["l", "r"] {
            for (a, b, cuts) in [("leg", "knee", 4), ("knee", "foot", 3), ("arm", "elbow", 2), ("elbow", "hand", 2)] {
                let (a, b) = (format!("{a}_{s}"), format!("{b}_{s}"));
                let (Some(i), Some(j)) = (f.find(&a), f.find(&b)) else { continue };
                let Some(bone) = self.names.iter().position(|n| *n == a) else {
                    continue;
                };
                // In the bone's own frame, as it rests.
                let end = f.joints[i].undo.transform_point3(f.joints[j].bound);
                let mut far = vec![Vec::new(); cuts];
                for c in &skin {
                    let c = *c as usize;
                    let on: f32 = (0..4)
                        .filter(|k| {
                            f.joints[f.joint[c][*k] as usize]
                                .name
                                .trim_end_matches("_l")
                                .trim_end_matches("_r")
                                .trim_end_matches("_twist")
                                == a.trim_end_matches(&format!("_{s}"))
                        })
                        .filter(|k| f.joints[f.joint[c][*k] as usize].name.ends_with(s))
                        .map(|k| f.weight[c][k])
                        .sum();
                    let p = f.joints[i].undo.transform_point3(f.at[c]);
                    let t = p.dot(end) / end.length_squared().max(1e-9);
                    if on > 0.4 && (0.0..1.0).contains(&t) {
                        far[(t * cuts as f32) as usize].push((p - end * t).length());
                    }
                }
                for (k, l) in far.iter_mut().enumerate() {
                    l.sort_by(f32::total_cmp);
                    let Some(r) = l.get(l.len() * 9 / 10) else { continue };
                    let at = |t: usize| (bone, (end * (t as f32 / cuts as f32)).as_dvec3());
                    self.rods.push(Rod {
                        a: at(k),
                        b: at(k + 1),
                        r: *r as f64,
                    });
                }
            }
        }
    }

    pub fn new(body: &Body, rest: &Placed, wear: &[Garment]) -> Result<Wardrobe, String> {
        let mut w = Wardrobe {
            sheets: Vec::new(),
            rods: rods(body),
            rest: Vec::new(),
            root: rest.at.first().copied().unwrap_or_default(),
            names: body.bones.iter().map(|b| b.name.clone()).collect(),
        };
        for g in wear {
            let bone = body
                .bones
                .iter()
                .position(|b| b.name == g.bone)
                .ok_or_else(|| format!("cloth: the body has no bone '{}'", g.bone))?;
            let [cols, rows] = g.points;
            if !(4..=240).contains(&cols) || !(3..=120).contains(&rows) {
                return Err("cloth: points are 4 to 240 round and 3 to 120 along".into());
            }
            let joint = rest.at[bone];
            let closed = g.kind == Cut::Sleeve || (g.arc[1] - g.arc[0]).abs() >= 359.9;
            let first = w.rest.len();
            for r in 0..rows {
                let f = r as f64 / (rows - 1) as f64;
                for c in 0..cols {
                    let k = c as f64 / if closed { cols } else { cols - 1 } as f64;
                    let p = match g.kind {
                        Cut::Skirt => {
                            let a = (g.arc[0] + (g.arc[1] - g.arc[0]) * k).to_radians();
                            let fold = 1.0 + g.pleat_depth / g.hem[1].max(0.01) * f.sqrt() * (a * g.pleats as f64).cos();
                            let size = |i: usize| (g.top[i] + (g.hem[i] - g.top[i]) * f) * fold;
                            joint + DVec3::new(size(0) * a.cos(), g.up - g.length * f, size(1) * a.sin())
                        }
                        Cut::Sleeve => {
                            // The arm hangs at rest, so the slack starts
                            // behind it, clear of the body.
                            let a = k * std::f64::consts::TAU;
                            let thick = g.top[0] + (g.hem[0] - g.top[0]) * f;
                            let drop = g.top[1] + (g.hem[1] - g.top[1]) * f.powf(1.3);
                            // c = 0 lies over the arm.
                            let across = g.top[0] - (g.top[0] + drop) * 0.5 * (1.0 - a.cos());
                            joint + DVec3::new(across, g.up - g.length * f, thick * a.sin())
                        }
                    };
                    w.rest.push(p);
                }
            }
            let id = |c: usize, r: usize| (first + r * cols + c % cols) as u32;
            let mut links = Vec::new();
            let mut link = |a: u32, b: u32, pull: f64| {
                let len = (w.rest[a as usize] - w.rest[b as usize]).length();
                links.push(Link { a, b, len, pull });
            };
            for r in 0..rows {
                for c in 0..cols {
                    let next = |n: usize| closed || c + n < cols;
                    if next(1) {
                        link(id(c, r), id(c + 1, r), 1.0);
                    }
                    if r + 1 < rows {
                        link(id(c, r), id(c, r + 1), 1.0);
                        if next(1) {
                            link(id(c, r), id(c + 1, r + 1), 0.35);
                            link(id(c + 1, r), id(c, r + 1), 0.35);
                        }
                    }
                    if next(2) {
                        link(id(c, r), id(c + 2, r), g.stiff);
                    }
                    if r + 2 < rows {
                        link(id(c, r), id(c, r + 2), g.stiff * 0.6);
                    }
                }
            }
            let mut pins = Vec::new();
            for c in 0..cols {
                pins.push(Pin {
                    point: first + c,
                    bone,
                    at: rest.rot[bone].inverse() * (w.rest[first + c] - joint),
                    slack: 0.0,
                });
            }
            if g.kind == Cut::Sleeve {
                // The upper edge keeps near the arm, so no fast move can
                // throw the arm out of its sleeve.
                let below = body.children(bone).next();
                for r in 1..rows {
                    let p = w.rest[first + r * cols];
                    let b = below.filter(|b| p.y < rest.at[*b].y).unwrap_or(bone);
                    pins.push(Pin {
                        point: first + r * cols,
                        bone: b,
                        at: rest.rot[b].inverse() * (DVec3::new(joint.x, p.y, joint.z) - rest.at[b]),
                        slack: 0.055,
                    });
                }
            }
            let lines = (0..cols)
                .map(|c| {
                    let k = c as f64 / if closed { cols } else { cols - 1 } as f64;
                    let a = (g.arc[0] + (g.arc[1] - g.arc[0]) * k).to_radians();
                    let line = (0.5 - 0.5 * (a * g.pleats as f64).cos()).powi(6);
                    (1.0 - g.pleat_line * line) as f32
                })
                .collect();
            w.sheets.push(Sheet {
                lines,
                cols,
                rows,
                closed,
                first,
                gap: g.gap,
                links,
                pins,
                colour: voxel_clay::model::hex(&g.colour).ok_or_else(|| format!("cloth: colour '{}' is not #rrggbb", g.colour))?,
                sleeve: (g.kind == Cut::Sleeve).then_some(bone),
            });
        }
        Ok(w)
    }

    /// Runs the cloth along `pose` from 0 to `length` seconds, after it has
    /// settled, and keeps `rate` moments a second.
    pub fn run(&self, body: &Body, pose: &dyn Fn(f64) -> Placed, length: f64, rate: f64) -> Vec<Drape> {
        let start = pose(0.0);
        let shift = start.at[0] - self.root;
        let mut p: Vec<DVec3> = self.rest.iter().map(|q| *q + shift).collect();
        let mut old = p.clone();
        let dt = 1.0 / STEPS;
        // From rest into the first pose, then a while to hang.
        let settle = 3.5;
        let turns: Vec<DQuat> = local(body, &start);
        let n = ((settle + length) * STEPS).ceil() as usize;
        let mut out = Vec::new();
        let hold = (STEPS / rate).round().max(1.0) as usize;
        let before = (settle * STEPS) as usize;
        for step in 0..=n {
            let t = step as f64 * dt - settle;
            let placed = if t < 0.0 {
                let k = ((t + settle) / 1.2).min(1.0);
                let k = k * k * (3.0 - 2.0 * k);
                let turns: Vec<DQuat> = turns.iter().map(|q| DQuat::IDENTITY.slerp(*q, k)).collect();
                let root = (self.root + shift).lerp(start.at[0], k);
                voxel_kata::motion::place(body, root, &turns)
            } else {
                pose(t.min(length))
            };
            self.step(&mut p, &mut old, &placed, dt, t < 0.0);
            if step >= before && (step - before).is_multiple_of(hold) {
                out.push(Drape {
                    at: p.iter().map(|q| q.as_vec3()).collect(),
                });
            }
        }
        out
    }

    fn step(&self, p: &mut [DVec3], old: &mut [DVec3], body: &Placed, dt: f64, settling: bool) {
        let keep = 1.0 - if settling { 6.0 } else { 2.2 } * dt;
        for (q, o) in p.iter_mut().zip(old.iter_mut()) {
            let mut v = (*q - *o) * keep;
            // Nothing in a film of cloth moves faster than this.
            let top = 14.0 * dt;
            if v.length() > top {
                v = v.normalize() * top;
            }
            *o = *q;
            *q += v + DVec3::new(0.0, -9.81 * dt * dt, 0.0);
        }
        let rods: Vec<(DVec3, DVec3, f64)> = self
            .rods
            .iter()
            .map(|r| {
                let at = |e: &(usize, DVec3)| body.at[e.0] + body.rot[e.0] * e.1;
                (at(&r.a), at(&r.b), r.r)
            })
            .collect();
        for round in 0..ROUNDS {
            for s in &self.sheets {
                for l in &s.links {
                    let (a, b) = (l.a as usize, l.b as usize);
                    let d = p[b] - p[a];
                    let n = d.length().max(1e-9);
                    let m = d * ((n - l.len) / n * 0.5 * l.pull);
                    p[a] += m;
                    p[b] -= m;
                }
                for pin in &s.pins {
                    let at = body.at[pin.bone] + body.rot[pin.bone] * pin.at;
                    let d = p[pin.point] - at;
                    let n = d.length();
                    if n > pin.slack {
                        p[pin.point] = at + d * (pin.slack / n.max(1e-9));
                    }
                }
            }
            if round % 2 == 0 {
                self.outside(p, old, &rods);
            }
        }
        self.layers(p);
    }

    fn outside(&self, p: &mut [DVec3], old: &mut [DVec3], rods: &[(DVec3, DVec3, f64)]) {
        for s in &self.sheets {
            for i in s.first + s.cols..s.first + s.cols * s.rows {
                for (a, b, r) in rods {
                    let r = r + s.gap;
                    let ab = *b - *a;
                    let k = ((p[i] - *a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
                    let d = p[i] - (*a + ab * k);
                    let n = d.length_squared();
                    if n < r * r && n > 1e-12 {
                        p[i] += d * (r / n.sqrt() - 1.0);
                        // Cloth drags on what it touches.
                        old[i] = old[i].lerp(p[i], 0.02);
                    }
                }
                if p[i].y < 0.012 {
                    p[i].y = 0.012;
                    old[i] = old[i].lerp(p[i], 0.1);
                }
            }
        }
    }

    /// Each skirt lies outside the one listed before it.
    fn layers(&self, p: &mut [DVec3]) {
        let skirts: Vec<&Sheet> = self.sheets.iter().filter(|s| s.sleeve.is_none()).collect();
        for w in skirts.windows(2) {
            let (under, over) = (w[0], w[1]);
            let c = under.cols;
            for i in over.first + over.cols..over.first + over.cols * over.rows {
                let mut best = (f64::MAX, 0);
                for k in under.first..under.first + c * under.rows {
                    let d = (p[k] - p[i]).length_squared();
                    if d < best.0 {
                        best = (d, k);
                    }
                }
                let k = best.1 - under.first;
                let (col, row) = (k % c, k / c);
                let at = |c0: usize, r0: usize| p[under.first + r0 * c + c0 % c];
                let round = at(col + 1, row) - at(col + c - 1, row);
                let down = at(col, (row + 1).min(under.rows - 1)) - at(col, row.saturating_sub(1));
                let out = round.cross(down).normalize_or_zero();
                let deep = (p[i] - p[best.1]).dot(out);
                if deep < 0.02 && best.0 < 0.09 {
                    p[i] += out * (0.02 - deep) * 0.5;
                }
            }
        }
    }

    /// The sheets as smooth cloth with turned hems, and their colours. The
    /// corners are on joint `on`, which stands still.
    pub fn shells(&self, d: &Drape, on: u8) -> Vec<(Shell, Vec3)> {
        self.sheets
            .iter()
            .map(|s| {
                let soft = s.smooth(&d.at);
                let mut out = Shell::default();
                let (mut along, mut round) = (vec![0.0f32; soft.len()], vec![0.0f32; soft.len()]);
                for i in 0..soft.len() {
                    let (c, r) = (i % s.cols, i / s.cols);
                    if r > 0 {
                        along[i] = along[i - s.cols] + (soft[i] - soft[i - s.cols]).length();
                    }
                    if c > 0 {
                        round[i] = round[i - 1] + 0.012;
                    }
                    let side = soft[r * s.cols + (c + 1) % s.cols] - soft[i];
                    out.corners.push(Corner {
                        at: soft[i],
                        tangent: side.normalize_or(Vec3::X).extend(1.0),
                        uv: glam::Vec2::new(round[i], along[i]),
                        joint: [on, 0, 0, 0],
                        weight: [1.0, 0.0, 0.0, 0.0],
                        // The line of a pressed fold.
                        tint: Vec3::splat((s.lines[c] * s.lines[c]).clamp(0.0, 1.0)),
                        open: 1.0,
                        normal: Vec3::Y,
                    });
                }
                for r in 0..s.rows - 1 {
                    for c in 0..if s.closed { s.cols } else { s.cols - 1 } {
                        let id = |c: usize, r: usize| (r * s.cols + c % s.cols) as u32;
                        let q = [id(c, r), id(c + 1, r), id(c + 1, r + 1), id(c, r + 1)];
                        // Outward: round is against the clock from above.
                        out.faces.extend([[q[0], q[2], q[1]], [q[0], q[3], q[2]]]);
                    }
                }
                out.normals();
                // The outside is away from what it hangs round.
                let mid = out.corners.iter().map(|c| c.at).sum::<Vec3>() / out.corners.len().max(1) as f32;
                let sum: f32 = out.corners.iter().map(|c| (c.at - mid).normalize_or_zero().dot(c.normal)).sum();
                if sum < 0.0 {
                    out.faces.iter_mut().for_each(|f| f.swap(1, 2));
                    out.normals();
                }
                out.finer();
                out.normals();
                out.hem(0.003, 0.010);
                let c = s.colour.to_array().map(|v| (v * 255.0).round() as u8);
                (out, crate::people::paint::linear(c))
            })
            .collect()
    }

    /// The sheets as triangles, folds a little darker inside.
    pub fn faces(&self, d: &Drape) -> Vec<Face> {
        let mut out = Vec::new();
        for s in &self.sheets {
            let soft = s.smooth(&d.at);
            let at = |c: usize, r: usize| soft[r * s.cols + c % s.cols];
            let shade = |c: usize, r: usize| {
                // How far the cloth curves in here, over three points a side.
                if !s.closed && (c < 3 || c + 3 >= s.cols) {
                    return 1.0;
                }
                let (l, m, h) = (at(c + s.cols - 3, r), at(c, r), at(c + 3, r));
                let down = at(c, (r + 1).min(s.rows - 1)) - at(c, r.saturating_sub(1));
                let n = (h - l).cross(down).normalize_or_zero();
                let bow = (m - (l + h) * 0.5).dot(n) / (h - l).length().max(1e-4);
                1.0 + (bow * 1.2).clamp(-0.26, 0.1)
            };
            for r in 0..s.rows - 1 {
                for c in 0..if s.closed { s.cols } else { s.cols - 1 } {
                    let k = (shade(c, r) + shade(c + 1, r + 1)) * 0.5 * s.lines[c];
                    let colour = (s.colour * k).clamp(Vec3::ZERO, Vec3::ONE);
                    let q = [at(c, r), at(c + 1, r), at(c + 1, r + 1), at(c, r + 1)];
                    out.push(Face {
                        at: [q[0], q[1], q[2]],
                        colour,
                    });
                    out.push(Face {
                        at: [q[0], q[2], q[3]],
                        colour,
                    });
                }
            }
        }
        out
    }
}

/// Each bone's turn against its parent.
fn local(body: &Body, p: &Placed) -> Vec<DQuat> {
    body.bones
        .iter()
        .enumerate()
        .map(|(i, b)| match b.parent {
            Some(q) => p.rot[q].inverse() * p.rot[i],
            None => p.rot[i],
        })
        .collect()
}
