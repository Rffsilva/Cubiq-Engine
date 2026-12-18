//! Per-tile change mask for reusing last frame's depth: rasterises
//! camera-relative world boxes into 8x8 pixel tiles, conservatively.

use glam::Vec3;

/// One byte per 8x8 tile of the current frame (row-major, tiles_x =
/// ceil(w/8)): 1 = may have changed (no reuse), 0 = reuse allowed.
/// `changed` = camera-relative world AABBs (metres); None => all ones.
/// forward/right/up = the scaled basis from `renderer::scaled_basis`
/// (shader: camera_dir = normalize(forward + right*ndc.x + up*ndc.y),
/// ndc = (px/w*2-1, 1-py/h*2)).
pub fn build_tile_mask(changed: Option<&[[Vec3; 2]]>, forward: Vec3, right: Vec3, up: Vec3, width: u32, height: u32) -> Vec<u8> {
    let tx = width.div_ceil(8) as usize;
    let ty = height.div_ceil(8) as usize;
    let n = tx * ty;
    let Some(boxes) = changed else { return vec![1; n] };
    let mut mask = vec![0u8; n];
    if n == 0 {
        return mask;
    }
    let (ff, rr, uu) = (forward.length_squared(), right.length_squared(), up.length_squared());
    if ff <= 0.0 || rr <= 0.0 || uu <= 0.0 || !(ff.is_finite() && rr.is_finite() && uu.is_finite()) {
        return vec![1; n];
    }
    let (w, h) = (width as f32, height as f32);
    for b in boxes {
        if !(b[0].is_finite() && b[1].is_finite()) {
            return vec![1; n];
        }
        let (lo, hi) = (b[0].min(b[1]), b[0].max(b[1]));
        // Camera inside (or touching) the box: every direction may hit it.
        if lo.cmple(Vec3::ZERO).all() && hi.cmpge(Vec3::ZERO).all() {
            return vec![1; n];
        }
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        let (mut behind, mut front) = (false, false);
        for i in 0..8 {
            let p = Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            );
            let z = p.dot(forward) / ff;
            if z <= 1e-6 {
                behind = true;
                continue;
            }
            front = true;
            let nx = p.dot(right) / rr / z;
            let ny = p.dot(up) / uu / z;
            min_x = min_x.min(nx);
            max_x = max_x.max(nx);
            min_y = min_y.min(ny);
            max_y = max_y.max(ny);
        }
        if !front {
            continue;
        }
        if behind {
            // Crosses the camera plane: projection is unbounded.
            return vec![1; n];
        }
        // ndc -> pixels (y flipped), then tiles, padded by one tile.
        let px0 = (min_x * 0.5 + 0.5) * w;
        let px1 = (max_x * 0.5 + 0.5) * w;
        let py0 = (0.5 - max_y * 0.5) * h;
        let py1 = (0.5 - min_y * 0.5) * h;
        let t0x = (px0 / 8.0).floor() - 1.0;
        let t1x = (px1 / 8.0).floor() + 1.0;
        let t0y = (py0 / 8.0).floor() - 1.0;
        let t1y = (py1 / 8.0).floor() + 1.0;
        if !(t0x.is_finite() && t1x.is_finite() && t0y.is_finite() && t1y.is_finite()) {
            return vec![1; n];
        }
        if t1x < 0.0 || t1y < 0.0 || t0x > (tx - 1) as f32 || t0y > (ty - 1) as f32 {
            continue;
        }
        let (x0, x1) = (t0x.max(0.0) as usize, (t1x as usize).min(tx - 1));
        let (y0, y1) = (t0y.max(0.0) as usize, (t1y as usize).min(ty - 1));
        for y in y0..=y1 {
            mask[y * tx + x0..=y * tx + x1].fill(1);
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::scaled_basis;

    const W: u32 = 320;
    const H: u32 = 200;

    fn basis() -> (Vec3, Vec3, Vec3) {
        scaled_basis(0.4, -0.2, 1.2, (W, H))
    }

    fn mask(c: Option<&[[Vec3; 2]]>) -> Vec<u8> {
        let (f, r, u) = basis();
        build_tile_mask(c, f, r, u, W, H)
    }

    fn tile_of(px: f32, py: f32) -> usize {
        (py as usize / 8) * (W as usize / 8) + px as usize / 8
    }

    /// Pixel of a camera-relative point, None when behind the camera.
    fn project(p: Vec3) -> Option<(f32, f32)> {
        let (f, r, u) = basis();
        let z = p.dot(f) / f.length_squared();
        if z <= 1e-4 {
            return None;
        }
        let nx = p.dot(r) / r.length_squared() / z;
        let ny = p.dot(u) / u.length_squared() / z;
        Some(((nx * 0.5 + 0.5) * W as f32, (0.5 - ny * 0.5) * H as f32))
    }

    #[test]
    fn none_and_empty() {
        assert!(mask(None).iter().all(|&v| v == 1));
        assert_eq!(mask(None).len(), 40 * 25);
        assert!(mask(Some(&[])).iter().all(|&v| v == 0));
    }

    #[test]
    fn non_multiple_size() {
        let (f, r, u) = basis();
        assert_eq!(build_tile_mask(None, f, r, u, 13, 9).len(), 2 * 2);
    }

    #[test]
    fn in_front_marks_its_tiles() {
        let (f, _, _) = basis();
        let c = f.normalize() * 20.0;
        let b = [c - Vec3::splat(0.5), c + Vec3::splat(0.5)];
        let m = mask(Some(&[b]));
        let (px, py) = project(c).unwrap();
        assert_eq!(m[tile_of(px, py)], 1);
        let n = m.iter().filter(|&&v| v == 1).count();
        assert!(n > 0 && n < m.len() / 4, "{n}");
    }

    #[test]
    fn behind_marks_none_and_straddle_marks_all() {
        let (f, _, _) = basis();
        let c = -f.normalize() * 20.0;
        assert!(mask(Some(&[[c - Vec3::ONE, c + Vec3::ONE]])).iter().all(|&v| v == 0));
        let d = f.normalize() * 3.0;
        // Long box crossing the camera plane ahead of the camera.
        let b = [d - Vec3::new(100.0, 0.5, 0.5), d + Vec3::new(100.0, 0.5, 0.5)];
        assert!(mask(Some(&[b])).iter().all(|&v| v == 1));
        // Camera inside.
        assert!(mask(Some(&[[Vec3::splat(-1.0), Vec3::splat(1.0)]])).iter().all(|&v| v == 1));
    }

    #[test]
    fn sampled_points_land_in_marked_tiles() {
        let mut s = 0x1234_5678_u64;
        let mut rnd = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 40) as f32 / (1u64 << 24) as f32
        };
        for _ in 0..500 {
            let c = Vec3::new(rnd() - 0.5, rnd() - 0.5, rnd() - 0.5) * 120.0;
            let e = Vec3::new(rnd(), rnd(), rnd()) * 8.0 + 0.05;
            let b = [c - e, c + e];
            let m = mask(Some(&[b]));
            for _ in 0..40 {
                let p = b[0] + (b[1] - b[0]) * Vec3::new(rnd(), rnd(), rnd());
                if let Some((px, py)) = project(p)
                    && (0.0..W as f32).contains(&px)
                    && (0.0..H as f32).contains(&py)
                {
                    assert_eq!(m[tile_of(px, py)], 1, "box {b:?} point {p:?}");
                }
            }
        }
    }
}
