//! Surfaces with detail too fine for faces: pores, creases, veins, rings,
//! strands, scratches. They are felt only where a model is baked into
//! pictures; faces and voxels get their broad colours.

use glam::Vec3;

use crate::field::Paint;
use crate::model::Surface;
use crate::noise::{cells, rough, smooth};

/// 0 below `a`, 1 above `b`, soft between.
fn ramp(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn warp(p: Vec3, seed: u32) -> Vec3 {
    Vec3::new(smooth(p, seed), smooth(p, seed + 1), smooth(p, seed + 2))
}

/// Thin lines that wander: 1 on the line, 0 a `width` away.
fn lines(p: Vec3, seed: u32, width: f32) -> f32 {
    1.0 - ramp(0.0, width, smooth(p, seed).abs())
}

/// Where a place is: in its part's own frame, and along the shape.
#[derive(Clone, Copy)]
pub struct Spot {
    pub at: Vec3,
    /// Metres along a tube from its start, else up.
    pub along: f32,
    /// Metres around it.
    pub around: f32,
}

/// Height in units of `depth`; `s` is the size of the smallest pattern.
/// `paint` gets the colour and shine that go with it.
pub fn deep(kind: Surface, q: Spot, s: f32, paint: Option<&mut Paint>) -> f32 {
    let p = q.at / s;
    match kind {
        Surface::Skin => {
            let w = p + warp(p * 0.3, 201) * 0.9;
            let (a, b, _) = cells(w, 211);
            let plate = ramp(0.0, 0.42, b - a);
            let (a2, b2, _) = cells(w * 2.3, 215);
            let small = ramp(0.0, 0.5, b2 - a2);
            // Folds run across the pull of the limb, here and there.
            let fold = lines(w * Vec3::new(0.09, 0.2, 0.09), 221, 0.16) * ramp(-0.1, 0.6, smooth(p * 0.028, 224));
            let lump = smooth(p * 0.17, 227);
            if let Some(c) = paint {
                let blotch = rough(p * 0.075, 231);
                let broad = rough(p * 0.02, 235);
                let speck = ramp(0.45, 0.8, smooth(p * 0.55, 238));
                let v = 1.0 + (plate - 0.8) * 0.22 - fold * 0.32 + broad * 0.2 + (small - 0.7) * 0.08 - speck * 0.16;
                c.rgb *= Vec3::new(1.0 + blotch * 0.14, 1.0 - blotch * 0.17, 1.0 - blotch * 0.13) * v;
                let oil = smooth(p * 0.04, 241);
                c.rough += (1.0 - plate) * 0.2 + fold * 0.12 - oil * 0.13 - lump * 0.05;
            }
            plate + small * 0.3 + lump * 1.5 - fold * 3.2
        }
        // A person's: smooth, with pores and a faint net of lines.
        Surface::Pores => {
            let w = p + warp(p * 0.35, 251) * 0.7;
            let (a, _, id) = cells(w * 0.62, 253);
            let pore = (1.0 - ramp(0.08, 0.3, a)) * ramp(0.25, 0.7, id);
            let (a2, b2, _) = cells(w * Vec3::new(0.5, 0.75, 0.5), 257);
            let net = 1.0 - ramp(0.0, 0.16, b2 - a2);
            let lump = smooth(p * 0.11, 261);
            if let Some(c) = paint {
                let blotch = rough(p * 0.05, 263);
                let broad = rough(p * 0.016, 267);
                let (f, _, fid) = cells(p * 0.13, 269);
                let mole = (1.0 - ramp(0.1, 0.2, f)) * ramp(0.8, 0.95, fid);
                let v = 1.0 - pore * 0.16 - net * 0.035 + broad * 0.07 - mole * 0.22;
                c.rgb *= Vec3::new(1.0 + blotch * 0.03, 1.0 - blotch * 0.05, 1.0 - blotch * 0.04) * v;
                c.rough += pore * 0.15 + net * 0.05 - smooth(p * 0.03, 271) * 0.08;
            }
            lump * 0.8 - pore * 1.6 - net * 0.45
        }
        Surface::Leather => {
            let w = p + warp(p * 0.11, 301) * 1.7;
            // Veins meet in a net, some of them faint.
            let net = |v: Vec3, seed: u32, wide: f32| {
                let (a, b, _) = cells(v, seed);
                1.0 - ramp(0.0, wide, b - a)
            };
            let big = net(w * Vec3::new(0.03, 0.022, 0.03), 311, 0.07) * ramp(-0.5, 0.2, smooth(p * 0.02, 313));
            let thin = net(w * 0.085, 314, 0.1) * ramp(-0.5, 0.3, smooth(p * 0.05, 317));
            let (a, b, _) = cells(w * 0.8, 321);
            let grain = ramp(0.0, 0.4, b - a);
            let crease = lines(w * Vec3::new(0.3, 0.07, 0.07), 325, 0.2);
            if let Some(c) = paint {
                let broad = rough(p * 0.03, 331);
                let vein = (big * 0.75 + thin * 0.45).min(1.0);
                c.rgb *= Vec3::new(1.0 - vein * 0.42, 1.0 - vein * 0.6, 1.0 - vein * 0.52)
                    * (1.0 + broad * 0.3 + (grain - 0.7) * 0.18 - crease * 0.12);
                c.rough += (1.0 - grain) * 0.18 - vein * 0.1 + broad * 0.12;
            }
            big * 4.0 + thin * 1.8 + grain * 0.7 - crease * 1.2
        }
        Surface::Horn => {
            let u = q.along / s + rough(p * 0.4, 401) * 0.55;
            let t = u - u.floor();
            // Each ring swells slowly and ends in a lip.
            let ring = t * (1.0 - ramp(0.86, 1.0, t));
            let size = 0.6 + 0.4 * crate::noise::hash1(u.floor() * 0.37);
            let g = Vec3::new(q.around / s * 5.0, q.along / s * 0.5, 0.0);
            let streak = smooth(g, 405) + 0.5 * smooth(g * 2.3, 406);
            let chip = ramp(0.35, 0.7, smooth(p * 0.9, 408));
            if let Some(c) = paint {
                let v = 1.0 + (ring - 0.45) * 0.55 * size + streak * 0.16 - chip * 0.15 + rough(p * 0.15, 409) * 0.18;
                c.rgb *= Vec3::splat(v);
                c.rough += (0.6 - ring) * 0.28 + streak * 0.08;
            }
            ring * size * 2.2 + streak * 0.35 - chip * 0.5
        }
        Surface::Hair => {
            let w = p + warp(p * Vec3::new(0.16, 0.05, 0.16), 501) * 2.2;
            let a = smooth(w * Vec3::new(1.0, 0.085, 1.0), 505);
            let b = smooth(w * Vec3::new(2.2, 0.13, 2.2), 506);
            let clump = smooth(w * Vec3::new(0.24, 0.05, 0.24), 507);
            let h = (1.0 - a.abs() * 1.6) + 0.5 * (1.0 - b.abs() * 1.6);
            if let Some(c) = paint {
                c.rgb *= Vec3::splat((0.55 + 0.42 * h + clump * 0.35 + rough(p * 0.02, 511) * 0.2).max(0.12));
                c.rough += 0.12 - h * 0.14;
            }
            h * 1.4 + clump * 2.2
        }
        Surface::Worn => {
            let mut cut = 0.0f32;
            for (i, d) in [
                Vec3::new(0.94, 0.03, 0.35),
                Vec3::new(0.05, 0.86, 0.5),
                Vec3::new(0.6, 0.5, 0.03),
                Vec3::new(0.03, 0.4, 0.9),
            ]
            .into_iter()
            .enumerate()
            {
                let k = 0.35 + i as f32 * 0.13;
                cut = cut.max(lines(p * d * k, 601 + i as u32 * 7, 0.035) * ramp(0.1, 0.5, smooth(p * 0.09, 640 + i as u32)));
            }
            let (a, _, _) = cells(p * 0.14, 651);
            let dent = a.min(1.0);
            let pit = ramp(0.3, 0.75, rough(p * 0.8, 655));
            let grime = ramp(-0.05, 0.5, rough(p * 0.05, 661));
            if let Some(c) = paint {
                let rust = ramp(0.25, 0.62, rough(p * 0.07, 671) + pit * 0.2);
                c.rgb *= 1.0 - grime * 0.35 - pit * 0.25 + cut * 0.35;
                c.rgb = c.rgb.lerp(Vec3::new(0.30, 0.15, 0.08) * (0.8 + pit * 0.5), rust * 0.8);
                c.metal *= 1.0 - rust * 0.85;
                c.rough += grime * 0.2 + rust * 0.42 + pit * 0.1 - cut * 0.12;
            }
            dent * 2.0 - cut * 1.6 - pit * 0.9
        }
        _ => 0.0,
    }
}

/// The folds of leather that are large enough for faces and voxels: a net
/// of creases, and long wrinkles through it. Height (0 to -1) and tint.
pub fn folds(p: Vec3) -> (f32, f32) {
    let w = p + warp(p * 0.6, 301) * 0.35;
    let (a, b, id) = cells(w, 341);
    let net = (1.0 - ramp(0.0, 0.2, b - a)) * ramp(-0.3, 0.4, smooth(p * 0.35, 343));
    let long = lines(w * Vec3::new(0.55, 0.16, 0.3), 345, 0.16) * ramp(-0.2, 0.3, smooth(p * 0.25, 347));
    let h = -net.max(long);
    (h, h * 0.26 + (id - 0.5) * 0.07 + rough(p * 0.3, 349) * 0.16)
}

/// Broad colour only, for faces and voxels.
pub fn broad(kind: Surface, p: Vec3) -> f32 {
    match kind {
        Surface::Skin => rough(p * 0.03, 235) * 0.16,
        Surface::Leather => rough(p * 0.03, 331) * 0.25,
        Surface::Horn => rough(p * 0.15, 409) * 0.18,
        Surface::Hair => smooth(p * Vec3::new(0.24, 0.05, 0.24), 507) * 0.3,
        Surface::Pores => rough(p * 0.03, 681) * 0.06,
        Surface::Worn => -ramp(-0.05, 0.5, rough(p * 0.05, 661)) * 0.3,
        _ => 0.0,
    }
}
