//! What tells near from far in a flat picture: a small net that has seen
//! real recordings filmed from everywhere (`tools/flat_train.py`). For a
//! second of flat joints it says where they are in space, how sure it is of
//! each, which feet stand, and which way is up.
//!
//! `depth.net` learned from the CMU motion capture database
//! (mocap.cs.cmu.edu).

use std::sync::OnceLock;

use glam::{DMat3, DVec2, DVec3};

/// Frames it looks at, 1/15 s apart, and the marks in each.
pub const WINDOW: usize = 17;
pub const MARKS: usize = 16;
pub const STEP: f64 = 1.0 / 15.0;

struct Layer {
    ins: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Layer {
    fn run(&self, x: &[f32]) -> Vec<f32> {
        self.weights
            .chunks_exact(self.ins)
            .zip(&self.bias)
            .map(|(w, b)| {
                let mut s = [0.0f32; 16];
                let (cw, cx) = (w.chunks_exact(16), x.chunks_exact(16));
                let rest: f32 = cw.remainder().iter().zip(cx.remainder()).map(|(a, b)| a * b).sum();
                for (a, c) in cw.zip(cx) {
                    for k in 0..16 {
                        s[k] += a[k] * c[k];
                    }
                }
                s.iter().sum::<f32>() + rest + b
            })
            .collect()
    }
}

fn layers() -> &'static [Layer] {
    static NET: OnceLock<Vec<Layer>> = OnceLock::new();
    NET.get_or_init(|| {
        let mut b: &[u8] = include_bytes!("depth.net");
        let mut take = |n: usize| {
            let (a, rest) = b.split_at(n);
            b = rest;
            (a, rest.is_empty())
        };
        let word = |a: &[u8]| [a[0], a[1], a[2], a[3]];
        let mut out = Vec::new();
        loop {
            let (size, _) = take(8);
            let outs = u32::from_le_bytes(word(size)) as usize;
            let ins = u32::from_le_bytes(word(&size[4..])) as usize;
            let mut floats = || -> Vec<f32> { take(4 * outs).0.chunks_exact(4).map(|c| f32::from_le_bytes(word(c))).collect() };
            let (scale, bias) = (floats(), floats());
            let (w, last) = take(outs * ins);
            let weights = w.iter().enumerate().map(|(i, x)| *x as i8 as f32 * scale[i / ins]).collect();
            out.push(Layer { ins, weights, bias });
            if last {
                return out;
            }
        }
    })
}

/// What it says about the middle frame.
#[derive(Clone, Debug)]
pub struct Said {
    /// From between the hips, in the axes the directions came in, by the
    /// person's height.
    pub at: [DVec3; MARKS],
    /// How far off that may be, towards the camera and across.
    pub unsure: [(f64, f64); MARKS],
    /// How likely the left and the right foot stand.
    pub stands: [f64; 2],
    pub up: DVec3,
    /// The way it looks at the body.
    pub look: DVec3,
}

/// `seen`: the direction to each mark with forward (x) 1, y up and z right,
/// for each frame of the window. `level`: whether y is truly up.
pub fn ask(seen: &[[Option<DVec3>; MARKS]; WINDOW], level: bool) -> Option<Said> {
    let mid = &seen[WINDOW / 2];
    let near = if mid.iter().any(Option::is_some) {
        mid
    } else {
        seen.iter().find(|f| f.iter().any(Option::is_some))?
    };
    let m = near.iter().flatten().map(|d| d.normalize()).sum::<DVec3>().try_normalize()?;
    let z = m.cross(DVec3::Y).try_normalize()?;
    let y = z.cross(m);
    let to = DMat3::from_cols(m, y, z);
    let flat: Vec<[Option<DVec2>; MARKS]> = seen
        .iter()
        .map(|f| {
            f.map(|d| {
                let e = to.transpose() * d?;
                Some(DVec2::new(e.z, e.y) / e.x.max(0.2))
            })
        })
        .collect();
    let (mut sum, mut n) = (0.0, 0.0);
    for f in &flat {
        let there: Vec<DVec2> = f.iter().flatten().copied().collect();
        let c = there.iter().sum::<DVec2>() / there.len().max(1) as f64;
        sum += there.iter().map(|p| p.distance_squared(c)).sum::<f64>();
        n += there.len() as f64;
    }
    let s = (sum / f64::max(n, 1.0) + 1e-9).sqrt();
    let mut x: Vec<f32> = Vec::with_capacity(WINDOW * MARKS * 3 + 3);
    for f in &flat {
        for p in f {
            match p {
                Some(p) => x.extend([(p.x / s) as f32, (p.y / s) as f32, 1.0]),
                None => x.extend([0.0; 3]),
            }
        }
    }
    x.extend(if level { [m.y as f32, 1.0] } else { [0.0; 2] });
    x.push((s.ln() + 2.0) as f32);

    let l = layers();
    let relu = |v: &[f32]| -> Vec<f32> { v.iter().map(|x| x.max(0.0)).collect() };
    let mut h = relu(&l[0].run(&x));
    for b in l[1..l.len() - 1].chunks_exact(2) {
        let more = b[1].run(&relu(&b[0].run(&h)));
        h.iter_mut().zip(more).for_each(|(h, m)| *h += m);
    }
    let out: Vec<f64> = l[l.len() - 1].run(&relu(&h)).into_iter().map(f64::from).collect();
    let sure = |x: f64| (x.clamp(-4.0, 4.0) - 3.5).exp();
    Some(Said {
        at: std::array::from_fn(|j| to * DVec3::from_slice(&out[3 * j..]) * 0.2),
        unsure: std::array::from_fn(|j| (sure(out[48 + 2 * j]), sure(out[49 + 2 * j]))),
        stands: [80, 81].map(|i| 1.0 / (1.0 + (-out[i]).exp())),
        up: to * DVec3::from_slice(&out[82..]),
        look: m,
    })
}
