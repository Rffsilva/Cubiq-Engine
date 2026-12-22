//! The packed base human: one set of corners for everybody, and what each
//! shape change moves.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::OnceLock;

use glam::Vec3;
use serde::Deserialize;

#[derive(Deserialize)]
struct Head {
    corners: usize,
    points: usize,
    /// Name, parent, the corners its joint lies between, and those of its end.
    joints: Vec<(String, i32, Vec<u32>, Vec<u32>)>,
    /// Group, name, how many corners it moves.
    targets: Vec<(String, String, usize)>,
    parts: Vec<(String, Vec<usize>)>,
}

pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub cube: Vec<u32>,
    pub end: Vec<u32>,
}

/// Tenths of a millimetre, by corner.
pub struct Change {
    pub group: String,
    corners: Vec<u16>,
    by: Vec<[i16; 3]>,
}

pub struct Part {
    pub name: String,
    /// Triangles over the points, finest first.
    pub levels: [Vec<[u32; 3]>; 4],
}

pub struct Base {
    /// Tenths of a millimetre, y up, facing +z, arms half raised.
    pub corners: Vec<Vec3>,
    pub joint: Vec<[u8; 4]>,
    pub weight: Vec<[f32; 4]>,
    /// The corner of each point (a corner with a place in the texture).
    pub corner: Vec<u16>,
    /// Points that lie a little off the skin (brows).
    pub lifted: Vec<bool>,
    pub uv: Vec<[f32; 2]>,
    pub joints: Vec<Joint>,
    pub parts: Vec<Part>,
    pub changes: BTreeMap<String, Change>,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn u16s(&mut self, n: usize) -> Vec<u16> {
        self.take(n * 2).as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
    }
}

fn unzig(v: u16) -> i16 {
    ((v >> 1) as i16) ^ -((v & 1) as i16)
}

fn read() -> Base {
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&include_bytes!("../data/human.bin")[..])
        .read_to_end(&mut raw)
        .expect("the packed human is whole");
    let mut b = Bytes(&raw);
    let n = u32::from_le_bytes(b.take(4).as_chunks().0[0]) as usize;
    let head: Head = serde_json::from_slice(b.take(n)).expect("the packed human has a head");
    let corners = b
        .take(head.corners * 12)
        .as_chunks::<4>()
        .0
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| Vec3::from(c.map(|b| i32::from_le_bytes(b) as f32)))
        .collect();
    let joint = b.take(head.corners * 4).as_chunks().0.to_vec();
    let weight = b.u16s(head.corners * 4);
    let weight = weight.as_chunks::<4>().0.iter().map(|w| w.map(|w| w as f32 / 65535.0)).collect();
    let corner = b.u16s(head.points);
    let lifted = b.take(head.points).iter().map(|v| *v > 0).collect();
    let uv = b.take(head.points * 8).as_chunks::<4>().0.as_chunks::<2>().0;
    let uv = uv.iter().map(|c| c.map(f32::from_le_bytes)).collect();
    let parts = head
        .parts
        .into_iter()
        .map(|(name, sizes)| {
            let mut levels: [Vec<[u32; 3]>; 4] = Default::default();
            for (l, n) in levels.iter_mut().zip(sizes) {
                let t = b.u16s(n * 3);
                *l = t.as_chunks::<3>().0.iter().map(|t| t.map(u32::from)).collect();
            }
            Part { name, levels }
        })
        .collect();
    let changes = head
        .targets
        .into_iter()
        .map(|(group, name, n)| {
            let mut at = 0u16;
            let corners = b.u16s(n).into_iter().map(|d| {
                at += d;
                at
            });
            let corners = corners.collect();
            let (lo, hi) = (b.take(n * 3), b.take(n * 3));
            let mut last = [0i16; 3];
            let by = (0..n)
                .map(|i| {
                    for (a, last) in last.iter_mut().enumerate() {
                        let k = a * n + i;
                        *last = last.wrapping_add(unzig(u16::from_le_bytes([lo[k], hi[k]])));
                    }
                    last
                })
                .collect();
            (name, Change { group, corners, by })
        })
        .collect();
    let joints = head
        .joints
        .into_iter()
        .map(|(name, parent, cube, end)| Joint {
            name,
            parent: usize::try_from(parent).ok(),
            cube,
            end,
        })
        .collect();
    Base {
        corners,
        joint,
        weight,
        corner,
        lifted,
        uv,
        joints,
        parts,
        changes,
    }
}

/// Unpacked once, at first use.
pub fn base() -> &'static Base {
    static BASE: OnceLock<Base> = OnceLock::new();
    BASE.get_or_init(read)
}

impl Base {
    /// Moves the corners by so much of a change.
    pub fn change(&self, at: &mut [Vec3], name: &str, by: f32) {
        if by == 0.0 {
            return;
        }
        let Some(c) = self.changes.get(name) else {
            debug_assert!(false, "no change '{name}'");
            return;
        };
        for (i, d) in c.corners.iter().zip(&c.by) {
            at[*i as usize] += Vec3::from(d.map(f32::from)) * by;
        }
    }

    pub fn middle(at: &[Vec3], of: &[u32]) -> Vec3 {
        of.iter().map(|i| at[*i as usize]).sum::<Vec3>() / of.len().max(1) as f32
    }
}
