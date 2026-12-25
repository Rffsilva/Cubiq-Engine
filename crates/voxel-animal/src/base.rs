//! The packed bodies. Written by tools/pack.py.

use std::io::Read;
use std::sync::OnceLock;

use glam::Vec3;
use serde::Deserialize;

#[derive(Deserialize)]
struct Head {
    name: String,
    joints: Vec<(String, i32, [f32; 3], [f32; 3])>,
    eye: Option<[f32; 4]>,
    lo: [f32; 3],
    size: f32,
    parts: Vec<(String, usize, usize)>,
}

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    /// Where it turns, and where its bone ends.
    pub at: Vec3,
    pub end: Vec3,
}

/// `skin`, and on some animals `mane`, `tail` or `horn` on their own.
#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub points: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    pub joint: Vec<[u8; 3]>,
    pub weight: Vec<[f32; 3]>,
}

/// One body at rest: a unit long from tail to nose, standing on 0.
#[derive(Clone, Debug)]
pub struct Base {
    pub name: String,
    pub joints: Vec<Joint>,
    /// Middle of the right eye and its radius.
    pub eye: Option<(Vec3, f32)>,
    pub meshes: Vec<Mesh>,
}

impl Base {
    pub fn joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }

    /// Low bytes first, then the high ones.
    fn u16s(&mut self, n: usize) -> Vec<u16> {
        let (lo, hi) = (self.take(n), self.take(n));
        lo.iter().zip(hi).map(|(a, b)| u16::from_le_bytes([*a, *b])).collect()
    }
}

fn unzig(v: u16) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

fn read() -> Vec<Base> {
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&include_bytes!("../data/animals.bin")[..])
        .read_to_end(&mut raw)
        .expect("the packed animals are whole");
    let mut b = Bytes(&raw);
    let n = u32::from_le_bytes(b.take(4).as_chunks().0[0]) as usize;
    let heads: Vec<Head> = serde_json::from_slice(b.take(n)).expect("the packed animals have a head");
    heads
        .into_iter()
        .map(|h| {
            let meshes = h
                .parts
                .iter()
                .map(|(name, nv, nf)| {
                    let axis = |b: &mut Bytes| -> Vec<f32> {
                        let mut at = 0;
                        let step = |d: u16| {
                            at += unzig(d);
                            at as f32 / 16383.0 * h.size
                        };
                        b.u16s(*nv).into_iter().map(step).collect()
                    };
                    let (x, y, z) = (axis(&mut b), axis(&mut b), axis(&mut b));
                    let lo = Vec3::from_array(h.lo);
                    let points = (0..*nv).map(|i| lo + Vec3::new(x[i], y[i], z[i])).collect();
                    let mut top = 0;
                    let corners: Vec<u32> = b
                        .u16s(nf * 3)
                        .into_iter()
                        .map(|d| {
                            let i = top - d as u32;
                            top = top.max(i + 1);
                            i
                        })
                        .collect();
                    let j = [b.take(*nv), b.take(*nv), b.take(*nv)];
                    let w = [b.take(*nv), b.take(*nv)];
                    Mesh {
                        name: name.clone(),
                        points,
                        faces: corners.as_chunks().0.to_vec(),
                        joint: (0..*nv).map(|i| j.map(|j| j[i])).collect(),
                        weight: (0..*nv)
                            .map(|i| {
                                let (b, c) = (w[0][i] as f32 / 255.0, w[1][i] as f32 / 255.0);
                                [1.0 - b - c, b, c]
                            })
                            .collect(),
                    }
                })
                .collect();
            let joints = h
                .joints
                .into_iter()
                .map(|(name, up, at, end)| Joint {
                    name,
                    parent: usize::try_from(up).ok(),
                    at: at.into(),
                    end: end.into(),
                })
                .collect();
            Base {
                name: h.name,
                joints,
                eye: h.eye.map(|[x, y, z, r]| (Vec3::new(x, y, z), r)),
                meshes,
            }
        })
        .collect()
}

pub fn bases() -> &'static [Base] {
    static B: OnceLock<Vec<Base>> = OnceLock::new();
    B.get_or_init(read)
}

pub fn base(name: &str) -> Option<&'static Base> {
    bases().iter().find(|b| b.name == name)
}
