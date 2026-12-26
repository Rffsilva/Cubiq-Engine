//! Camouflage on any shape: ragged patches of a few colours over each
//! other, in the space of the part they are on, so that they lie on it as
//! paint does and go with it when it moves.

use glam::{Mat3, Vec3};

use crate::noise::{hash3, smooth};

/// Names of camouflage: what is painted first, then the patches over each
/// other. The same as on clothes.
pub const CAMO: [(&str, [u32; 4]); 5] = [
    ("woodland", [0x8b8661, 0x4f5c36, 0x5c432b, 0x22231e]),
    ("jungle", [0x75824a, 0x384a2b, 0x594a2d, 0x1e281b]),
    ("desert", [0xc8b288, 0xa58a60, 0xdccfae, 0x84694a]),
    ("urban", [0x9a9ea0, 0x5f6569, 0xc8cbcc, 0x2b2f33]),
    ("snow", [0xe6e9ea, 0xb4bec3, 0x87949b, 0x5d686f]),
];

/// The most colours over the first one.
pub const MOST: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Camo {
    /// What lies under the patches; none: the colour that is there.
    pub base: Option<Vec3>,
    /// The patches, each over the last.
    pub tones: Vec<Vec3>,
    /// Metres that a large patch is long; none: it suits the model.
    pub size: Option<f32>,
    /// How much of the whole is under patches, 0 to 1.
    pub amount: f32,
    /// How broken the edges are: 0 soft lobes, 1 torn.
    pub ragged: f32,
    /// Squares that large, metres; 0: ragged patches.
    pub pixels: f32,
    pub seed: u32,
}

impl Camo {
    pub fn new(base: Option<Vec3>, tones: Vec<Vec3>) -> Camo {
        Camo {
            base,
            tones,
            size: None,
            amount: 0.65,
            ragged: 0.5,
            pixels: 0.0,
            seed: 1,
        }
    }

    /// One with a name; `base` also brings its first colour.
    pub fn named(name: &str, base: bool) -> Option<Camo> {
        let col = |h: u32| Vec3::new((h >> 16) as f32, (h >> 8 & 255) as f32, (h & 255) as f32) / 255.0;
        let (_, c) = CAMO.iter().find(|c| c.0 == name)?;
        Some(Camo::new(base.then(|| col(c[0])), c[1..].iter().map(|c| col(*c)).collect()))
    }

    /// Metres of a patch on a model `whole` metres big.
    pub fn patch(&self, whole: f32) -> f32 {
        self.size.unwrap_or(whole * 0.14)
    }

    /// How strongly patch `n` wants a place, about -1 to 1. `fine`: the
    /// share of a patch that can still be shown.
    fn wants(&self, q: Vec3, n: u32, fine: f32) -> f32 {
        let seed = self.seed.wrapping_mul(97) + 3001 + n * 31;
        // Turned from size to size, or the net of the noise would show.
        let turn = Mat3::from_axis_angle(Vec3::new(0.48, 0.6, 0.64), 1.1);
        // Longer than they are high.
        let q = q * Vec3::new(1.0, 1.55, 1.0) + Vec3::new(hash3(n as i32, 1, 7, seed), 0.3, hash3(n as i32, 2, 7, seed)) * 40.0;
        let bend = |q: Vec3, s: u32| Vec3::new(smooth(q, seed + s), smooth(q, seed + s + 1), smooth(q, seed + s + 2));
        let q = q + bend(q * 1.9, 10) * 0.34 + bend(turn * q * 4.6, 13) * 0.13;
        let (mut v, mut p, mut every) = (0.0, q * 1.15, 1.0f32);
        let edge = 0.35 + 1.3 * self.ragged;
        for (k, much) in [0.62f32, 0.3, 0.17, 0.115, 0.08, 0.055].into_iter().enumerate() {
            let much = if k < 2 { much } else { much * edge };
            let seen = ((every / fine.max(1e-6)) - 1.0).clamp(0.0, 1.0);
            if seen > 0.0 {
                v += smooth(p, seed + 20 + k as u32) * much * seen;
            }
            p = turn * p * 2.17;
            every /= 2.17;
        }
        v
    }

    /// The colour at a place `p`, in metres in the space of its part.
    /// `least`: size of the faces or voxels that show it.
    pub fn colour(&self, own: Vec3, p: Vec3, whole: f32, least: f32) -> Vec3 {
        let patch = self.patch(whole).max(least * 4.0).max(1e-6);
        let p = if self.pixels > 0.0 {
            ((p / self.pixels).floor() + 0.5) * self.pixels
        } else {
            p
        };
        let fine = least.max(self.pixels * 0.5) / patch;
        // The first takes the most, the last is thin branches.
        let n = self.tones.len();
        let mut out = self.base.unwrap_or(own);
        for (i, tone) in self.tones.iter().enumerate() {
            let share = self.amount * if n == 1 { 0.75 } else { [0.66, 0.45, 0.24, 0.16, 0.12][i.min(4)] };
            let v = self.wants(p / patch, i as u32, fine);
            // How often noise is higher than this.
            if v > least_for(share) {
                out = *tone;
            }
        }
        out
    }
}

/// What the noise must be above for patches to take `share` of all.
fn least_for(share: f32) -> f32 {
    const AT: [f32; 11] = [1.2, 0.42, 0.27, 0.17, 0.08, 0.0, -0.08, -0.17, -0.27, -0.42, -1.2];
    let k = share.clamp(0.0, 1.0) * 10.0;
    let i = (k as usize).min(9);
    AT[i] + (AT[i + 1] - AT[i]) * (k - i as f32)
}
