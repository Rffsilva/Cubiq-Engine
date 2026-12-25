//! Does it move like a real person? A small net that has seen real people
//! in videos and motion capture, and the same movements spoiled (limbs that
//! do not bend, poses joined by even glides, arms out of step, jumps),
//! looks at the movement from several sides, as a camera would.

use std::sync::OnceLock;

use glam::DVec3;
use schemars::JsonSchema;
use serde::Serialize;

use crate::flat;
use crate::motion::Motion;

/// Pictures in one look and how many a second: 2.1 seconds.
const LOOK: usize = 32;
const RATE: f64 = 15.0;
const JOINTS: [&str; 17] = [
    "nose",
    "left_eye",
    "right_eye",
    "left_ear",
    "right_ear",
    "left_shoulder",
    "right_shoulder",
    "left_elbow",
    "right_elbow",
    "left_wrist",
    "right_wrist",
    "left_hip",
    "right_hip",
    "left_knee",
    "right_knee",
    "left_ankle",
    "right_ankle",
];
const INS: usize = 52 + 34;

struct Layer {
    ins: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Layer {
    fn run(&self, x: &[f32], out: &mut [f32]) {
        for ((w, b), o) in self.weights.chunks_exact(self.ins).zip(&self.bias).zip(out) {
            let mut s = [0.0f32; 16];
            let ((cw, rw), (cx, rx)) = (w.as_chunks::<16>(), x.as_chunks::<16>());
            let rest: f32 = rw.iter().zip(rx).map(|(a, b)| a * b).sum();
            for (a, c) in cw.iter().zip(cx) {
                for k in 0..16 {
                    s[k] += a[k] * c[k];
                }
            }
            *o = s.iter().sum::<f32>() + rest + b;
        }
    }
}

struct Block {
    across: Layer,
    scale: Vec<f32>,
    shift: Vec<f32>,
    up: Layer,
    down: Layer,
}

/// Layers that look at pictures beside each other keep their weights as
/// `out * (ins * wide)`, the pictures of one input together.
pub struct Net {
    wide: usize,
    first: Layer,
    blocks: Vec<Block>,
    like: Layer,
    name: Layer,
    real: Layer,
}

/// What one look says.
struct Said {
    real: f32,
    names: Vec<f32>,
}

const GROUPS: usize = 8;

pub(crate) fn gelu(x: f32) -> f32 {
    // x times the share of a normal spread below it.
    let t = 1.0 / (1.0 + 0.327_591_1 * (x.abs() / std::f32::consts::SQRT_2));
    let poly = t * (0.254_829_6 + t * (-0.284_496_73 + t * (1.421_413_8 + t * (-1.453_152 + t * 1.061_405_4))));
    let erf = 1.0 - poly * (-x * x / 2.0).exp();
    x * 0.5 * (1.0 + if x < 0.0 { -erf } else { erf })
}

impl Net {
    pub fn read(mut b: &[u8]) -> Option<Self> {
        let mut take = |n: usize| {
            let (a, rest) = b.split_at_checked(n)?;
            b = rest;
            Some(a)
        };
        let size: Vec<usize> = take(16)?.as_chunks().0.iter().map(|c| u32::from_le_bytes(*c) as usize).collect();
        let (wide, deep, names) = (size[0], size[1], size[2]);
        let mut floats =
            |n: usize| -> Option<Vec<f32>> { Some(take(4 * n)?.as_chunks().0.iter().map(|c| f32::from_le_bytes(*c)).collect()) };
        // A byte a weight, padded to whole numbers.
        let layer = |outs: usize, ins: usize, floats: &mut dyn FnMut(usize) -> Option<Vec<f32>>| -> Option<Layer> {
            let (scale, bias) = (floats(outs)?, floats(outs)?);
            let bytes = floats((outs * ins).div_ceil(4))?;
            let weights = bytes
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .take(outs * ins)
                .enumerate()
                .map(|(i, x)| f32::from(x as i8) * scale[i / ins])
                .collect();
            Some(Layer { ins, weights, bias })
        };
        let first = layer(wide, INS * 3, &mut floats)?;
        let mut blocks = vec![];
        for _ in 0..deep {
            blocks.push(Block {
                across: layer(wide, wide / GROUPS * 5, &mut floats)?,
                scale: floats(wide)?,
                shift: floats(wide)?,
                up: layer(2 * wide, wide, &mut floats)?,
                down: layer(wide, 2 * wide, &mut floats)?,
            });
        }
        Some(Self {
            wide,
            first,
            blocks,
            like: layer(128, 2 * wide, &mut floats)?,
            name: layer(names, 128, &mut floats)?,
            real: layer(1, 2 * wide, &mut floats)?,
        })
    }

    /// `x`: for every picture 34 places, 17 whether seen, and 1; `n` are real.
    fn ask(&self, x: &[[f32; 52]; LOOK], n: usize) -> Said {
        let c = self.wide;
        let mut ins = vec![[0.0f32; INS]; LOOK];
        for t in 0..LOOK {
            ins[t][..52].copy_from_slice(&x[t]);
            if t > 0 && t < n {
                for k in 0..34 {
                    ins[t][52 + k] = (x[t][k] - x[t - 1][k]) * 8.0;
                }
            }
        }
        // h[t * c + channel]
        let mut h = vec![0.0f32; LOOK * c];
        let mut near = vec![0.0f32; INS * 3];
        for t in 0..LOOK {
            for k in 0..INS {
                for d in 0..3 {
                    near[k * 3 + d] = if t + d >= 1 && t + d <= LOOK { ins[t + d - 1][k] } else { 0.0 };
                }
            }
            self.first.run(&near, &mut h[t * c..(t + 1) * c]);
        }
        let g = c / GROUPS;
        let mut a = vec![0.0f32; LOOK * c];
        let mut near = vec![0.0f32; g * 5];
        let (mut u, mut v) = (vec![0.0f32; 2 * c], vec![0.0f32; c]);
        for (i, b) in self.blocks.iter().enumerate() {
            let step = [1, 2, 4][i % 3];
            for t in 0..LOOK {
                for k in 0..GROUPS {
                    for j in 0..g {
                        for d in 0..5 {
                            let at = t as isize + (d as isize - 2) * step;
                            near[j * 5 + d] = if (0..LOOK as isize).contains(&at) {
                                h[at as usize * c + k * g + j]
                            } else {
                                0.0
                            };
                        }
                    }
                    for j in 0..g {
                        let o = k * g + j;
                        let w = &b.across.weights[o * g * 5..(o + 1) * g * 5];
                        a[t * c + o] = w.iter().zip(&near).map(|(a, b)| a * b).sum::<f32>() + b.across.bias[o];
                    }
                }
            }
            for k in 0..GROUPS {
                let all = || (0..LOOK).flat_map(|t| a[t * c + k * g..t * c + (k + 1) * g].iter());
                let m = all().sum::<f32>() / (LOOK * g) as f32;
                let s = (all().map(|x| (x - m) * (x - m)).sum::<f32>() / (LOOK * g) as f32 + 1e-5).sqrt();
                for t in 0..LOOK {
                    for o in k * g..(k + 1) * g {
                        a[t * c + o] = (a[t * c + o] - m) / s * b.scale[o] + b.shift[o];
                    }
                }
            }
            for t in 0..LOOK {
                b.up.run(&a[t * c..(t + 1) * c], &mut u);
                u.iter_mut().for_each(|x| *x = gelu(*x));
                b.down.run(&u, &mut v);
                h[t * c..(t + 1) * c].iter_mut().zip(&v).for_each(|(h, v)| *h += v);
            }
        }
        let n = n.max(1);
        let mut all: Vec<f32> = (0..c).map(|k| (0..n).map(|t| h[t * c + k]).sum::<f32>() / n as f32).collect();
        all.extend((0..c).map(|k| (0..n).map(|t| h[t * c + k]).fold(f32::MIN, f32::max)));
        let mut e = vec![0.0; 128];
        self.like.run(&all, &mut e);
        e.iter_mut().for_each(|x| *x = gelu(*x));
        let mut names = vec![0.0; self.name.bias.len()];
        self.name.run(&e, &mut names);
        let mut real = [0.0];
        self.real.run(&all, &mut real);
        Said { real: real[0], names }
    }
}

/// How much like a real person it moves.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Real {
    /// 0 to 100: how many of 100 real recorded movements look less real than
    /// this. Recordings are 50 in the middle; under 10 people notice that
    /// something is off.
    pub score: f64,
    /// Every half second: from, to and the same number for that stretch.
    pub stretches: Vec<[f64; 3]>,
}

/// Views around the body.
const VIEWS: usize = 8;
/// Seconds from one look to the next.
const NEXT: usize = 8;

/// The joints a camera's finder would mark, `RATE` a second.
fn joints(m: &Motion) -> Option<Vec<[DVec3; 17]>> {
    let height = flat::crown(&mut m.body.clone()).unwrap_or_else(|| m.body.height());
    let marks: Vec<flat::Mark> = JOINTS.iter().map(|n| flat::mark(&m.body, height, n)).collect::<Option<_>>()?;
    // A loop goes round until there is enough to see.
    let round = m.length();
    let seconds = if m.looped && round > 0.05 {
        round.max(LOOK as f64 / RATE + round)
    } else {
        round
    };
    let on = if m.looped && m.frames() > 1 {
        let a = m.placed(0);
        let b = m.placed(m.frames() - 1);
        let go = (b.at[0] - a.at[0]) * (m.frames() as f64 / (m.frames() - 1) as f64);
        DVec3::new(go.x, 0.0, go.z)
    } else {
        DVec3::ZERO
    };
    let n = (seconds * RATE + 1e-6) as usize + 1;
    Some(
        (0..n)
            .map(|i| {
                let t = i as f64 / RATE;
                let f = t * m.fps;
                let (a, u) = (f.floor() as usize, f.fract());
                let place = |f: usize| {
                    let (k, f) = if m.looped {
                        (f / m.frames(), f % m.frames())
                    } else {
                        (0, f.min(m.frames() - 1))
                    };
                    (m.placed(f), on * k as f64)
                };
                let ((p, x), (q, y)) = (place(a), place(a + 1));
                std::array::from_fn(|j| (marks[j].on(&p) + x).lerp(marks[j].on(&q) + y, u))
            })
            .collect(),
    )
}

/// The same small shake every time: a finder is never quite still, and the
/// net knows bodies as a finder sees them.
struct Shake(u64);

impl Shake {
    fn next(&mut self) -> f32 {
        let mut sum = 0.0;
        for _ in 0..4 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            sum += (self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
        sum * 1.732
    }
}

/// Body size in the picture: from each limb where it is seen longest.
fn size(look: &[[[f32; 2]; 17]]) -> f32 {
    const LIMBS: [(usize, usize, f32); 10] = [
        (5, 11, 0.29),
        (6, 12, 0.29),
        (5, 7, 0.172),
        (7, 9, 0.157),
        (6, 8, 0.172),
        (8, 10, 0.157),
        (11, 13, 0.245),
        (13, 15, 0.246),
        (12, 14, 0.245),
        (14, 16, 0.246),
    ];
    let mut all = LIMBS.map(|(a, b, share)| {
        let mut v: Vec<f32> = look.iter().map(|p| (p[a][0] - p[b][0]).hypot(p[a][1] - p[b][1])).collect();
        v.sort_by(f32::total_cmp);
        let at = 0.9 * (v.len() - 1) as f32;
        let i = at as usize;
        let j = (i + 1).min(v.len() - 1);
        (v[i] + (v[j] - v[i]) * at.fract()) / share
    });
    all.sort_by(f32::total_cmp);
    ((all[4] + all[5]) / 2.0).max(1e-3)
}

/// One look, ready for the net.
fn ready(look: &[[[f32; 2]; 17]]) -> Box<[[f32; 52]; LOOK]> {
    let k = size(look);
    let n = look.len().min(LOOK);
    let c: [f32; 2] = std::array::from_fn(|a| look[..n].iter().map(|p| (p[11][a] + p[12][a]) / 2.0).sum::<f32>() / n as f32);
    let mut x = Box::new([[0.0; 52]; LOOK]);
    for (x, p) in x.iter_mut().zip(&look[..n]) {
        for j in 0..17 {
            for a in 0..2 {
                x[2 * j + a] = (p[j][a] - c[a]) / k;
            }
            x[34 + j] = 1.0;
        }
        x[51] = 1.0;
    }
    x
}

/// A stretch, from one frame to another: how real it is, and how sure the
/// net is of each name.
type Asked = (usize, usize, f32, Vec<f32>);

/// What the net says of every stretch, the middle of all views.
fn asked(net: &Net, m: &Motion) -> Option<Vec<Asked>> {
    let all = joints(m)?;
    let low = all.iter().flatten().copied().reduce(DVec3::min)?;
    let high = all.iter().flatten().copied().reduce(DVec3::max)?;
    let mid = (low + high) / 2.0;
    let far = 4.5;
    let views: Vec<Vec<[[f32; 2]; 17]>> = (0..VIEWS)
        .map(|v| {
            let yaw = std::f64::consts::TAU * (v as f64 + 0.3) / VIEWS as f64;
            let pitch = [-0.02, -0.2, 0.05, -0.1][v % 4];
            let ((s, c), (sp, cp)) = (f64::sin_cos(yaw), f64::sin_cos(pitch));
            let raw: Vec<[[f32; 2]; 17]> = all
                .iter()
                .map(|p| {
                    p.map(|p| {
                        let p = p - mid;
                        let x = DVec3::new(c, 0.0, s).dot(p);
                        let y = DVec3::new(-s * sp, cp, c * sp).dot(p);
                        let z = (DVec3::new(-s * cp, -sp, c * cp).dot(p) + far).max(0.4);
                        [(x / z * far) as f32, (-y / z * far) as f32]
                    })
                })
                .collect();
            // As the net was taught: a little smoothing over time.
            let at = |t: isize| &raw[t.clamp(0, raw.len() as isize - 1) as usize];
            const NEAR: [f32; 5] = [0.000_263_9, 0.106_450_8, 0.786_570_6, 0.106_450_8, 0.000_263_9];
            (0..raw.len() as isize)
                .map(|t| std::array::from_fn(|j| std::array::from_fn(|a| (0..5).map(|d| NEAR[d as usize] * at(t + d - 2)[j][a]).sum())))
                .collect()
        })
        .collect();
    let n = all.len();
    let starts: Vec<usize> = if n <= LOOK {
        vec![0]
    } else {
        (0..=n - LOOK).step_by(NEXT).collect()
    };
    Some(
        starts
            .into_iter()
            .map(|a| {
                let b = (a + LOOK).min(n);
                let mut real = 0.0;
                let mut names: Vec<f32> = vec![];
                for (v, view) in views.iter().enumerate() {
                    let mut look = view[a..b].to_vec();
                    let k = size(&look);
                    let mut shake = Shake(7 + v as u64);
                    look.iter_mut().flatten().flatten().for_each(|x| *x += shake.next() * 0.006 * k);
                    let said = net.ask(&ready(&look), b - a);
                    real += said.real / VIEWS as f32;
                    if names.is_empty() {
                        names = vec![0.0; said.names.len()];
                    }
                    let top = said.names.iter().copied().fold(f32::MIN, f32::max);
                    let sum: f32 = said.names.iter().map(|x| (x - top).exp()).sum();
                    names
                        .iter_mut()
                        .zip(&said.names)
                        .for_each(|(n, x)| *n += (x - top).exp() / sum / VIEWS as f32);
                }
                (a, b, real, names)
            })
            .collect(),
    )
}

fn net() -> Option<&'static Net> {
    static NET: OnceLock<Option<Net>> = OnceLock::new();
    NET.get_or_init(|| Net::read(include_bytes!("real.net"))).as_ref()
}

/// What the net says of recordings it did not learn from: the numbers that
/// 0, 5, ... 100 of 100 stay under.
fn recordings() -> &'static [f32] {
    static AT: OnceLock<Vec<f32>> = OnceLock::new();
    AT.get_or_init(|| include_str!("real.tsv").split_whitespace().filter_map(|x| x.parse().ok()).collect())
}

fn among(x: f32) -> f64 {
    let r = recordings();
    let i = r.partition_point(|v| *v < x);
    if i == 0 {
        return 0.0;
    }
    if i >= r.len() {
        return 100.0;
    }
    let u = (x - r[i - 1]) / (r[i] - r[i - 1]).max(1e-6);
    100.0 * (i as f64 - 1.0 + f64::from(u)) / (r.len() - 1) as f64
}

/// The net's own number, before it is set among recordings.
pub fn raw(m: &Motion) -> Option<f32> {
    let a = asked(net()?, m)?;
    Some(a.iter().map(|x| x.2).sum::<f32>() / a.len() as f32)
}

/// None for bodies that are not people's.
pub fn real(m: &Motion) -> Option<Real> {
    let a = asked(net()?, m)?;
    let one = |v: f64| (v * 10.0).round() / 10.0;
    Some(Real {
        score: one(among(a.iter().map(|x| x.2).sum::<f32>() / a.len() as f32)),
        stretches: a
            .iter()
            .map(|x| [one(x.0 as f64 / RATE), one((x.1 - 1) as f64 / RATE), one(among(x.2))])
            .collect(),
    })
}
