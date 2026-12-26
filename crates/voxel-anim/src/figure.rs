//! How the engine's own people are drawn: plain boxes in cubes of 1.6 cm
//! with rounded edges, a simple face and hair that lies one cube over the
//! head. The same style as people described in words (`output voxels
//! blocky` in Clay), for the built-in rigs and the library's characters.

use glam::IVec3;

/// Cells along each edge of a head's model: the skull and one cell of hair
/// all round.
pub const HEAD: i32 = 20;

/// The colours of a head.
#[derive(Clone, Copy, Debug)]
pub struct Head<T> {
    pub skin: T,
    pub hair: T,
    pub brow: T,
    pub white: T,
    pub iris: T,
    pub dark: T,
    pub lip: T,
    pub cap: Cap,
}

/// What is on top of a head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    /// Hair with a hairline.
    Hair,
    /// A cap of the hair's colour with a straight edge, no hair below it.
    Knitted,
    /// Hair up to the edge of a hat that is a model of its own.
    UnderHat,
    /// Nothing: a helmet covers it.
    Bare,
}

/// A head's voxels (x fastest, then y, then z), facing +x; `air` where
/// there is nothing.
pub fn head<T: Copy>(h: &Head<T>, air: T) -> Vec<T> {
    let mut out = Vec::with_capacity((HEAD * HEAD * HEAD) as usize);
    for z in 0..HEAD {
        for y in 0..HEAD {
            for x in 0..HEAD {
                out.push(cell(h, IVec3::new(x, y, z)).unwrap_or(air));
            }
        }
    }
    out
}

fn cell<T: Copy>(h: &Head<T>, c: IVec3) -> Option<T> {
    const FRONT: i32 = HEAD - 2;
    // Up from the chin, and out from the middle to either side.
    let up = c.y - 1;
    let side = if c.z >= HEAD / 2 { c.z - HEAD / 2 } else { HEAD / 2 - 1 - c.z };
    let skull = up >= 0 && inside(c - 1, IVec3::splat(HEAD - 2), 2, 1);
    if skull {
        if c.x == FRONT
            && let Some(f) = face(h, up, side)
        {
            return Some(f);
        }
        return Some(h.skin);
    }
    if c.x == FRONT + 1 && side == 0 && (5..7).contains(&up) {
        return Some(h.skin); // nose
    }
    let edge = match h.cap {
        Cap::Bare => return None,
        Cap::Knitted if up >= 13 => 0,
        Cap::Knitted => return None,
        // Higher on the forehead's middle, over the ears, down the neck.
        _ if c.x > FRONT - 3 && side < 8 => 14 + (side < 5) as i32,
        _ if c.x >= HEAD / 2 => 11,
        _ => 5,
    };
    let top = if h.cap == Cap::UnderHat { 14 } else { HEAD };
    if (edge..top).contains(&up) && inside(c, IVec3::splat(HEAD), 2, 2) {
        return Some(h.hair);
    }
    // Ears.
    (side == 9 && (9..11).contains(&c.x) && (6..11).contains(&up)).then_some(h.skin)
}

fn face<T: Copy>(h: &Head<T>, up: i32, side: i32) -> Option<T> {
    Some(match (side, up) {
        (2..6, 11) => h.brow,
        (2 | 5, 7..=9) | (4, 9) => h.white,
        (3 | 4, 7) => h.iris,
        (3 | 4, 8..=9) => h.dark,
        (0..3, 3) | (3, 4) => h.lip,
        _ => return None,
    })
}

/// Whether a cell is in a box of this size whose upright edges lose `round`
/// cells and whose top and bottom edges lose `tip`.
pub fn inside(c: IVec3, size: IVec3, round: i32, tip: i32) -> bool {
    let to = |v: i32, n: i32| v.min(n - 1 - v);
    let (x, y, z) = (to(c.x, size.x), to(c.y, size.y), to(c.z, size.z));
    x >= 0 && y >= 0 && z >= 0 && x + z >= round && x + y >= tip && z + y >= tip
}
