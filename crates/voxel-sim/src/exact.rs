//! Angles worked out with `+ - * /` and `sqrt` only, so that a joint turns
//! exactly the same way on every machine (the standard library's sine and
//! arc tangent may differ in the last digit from one to the next).

use glam::{DQuat, DVec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Sine and cosine of an angle, radians.
pub fn sin_cos(a: f64) -> (f64, f64) {
    // To -pi..pi, then to an eighth of that, where the series is short.
    let x = (a - (a / TAU).round() * TAU) / 8.0;
    let q = x * x;
    let mut s = x * (1.0 - q / 6.0 * (1.0 - q / 20.0 * (1.0 - q / 42.0 * (1.0 - q / 72.0))));
    let mut c = 1.0 - q / 2.0 * (1.0 - q / 12.0 * (1.0 - q / 30.0 * (1.0 - q / 56.0 * (1.0 - q / 90.0))));
    for _ in 0..3 {
        (s, c) = (2.0 * s * c, c * c - s * s);
    }
    (s, c)
}

fn atan(x: f64) -> f64 {
    // Halve the angle three times, then the series.
    let mut t = x;
    for _ in 0..3 {
        t /= 1.0 + (1.0 + t * t).sqrt();
    }
    let q = t * t;
    let mut sum = 0.0;
    for k in (0..9).rev() {
        sum = 1.0 / (2 * k + 1) as f64 - q * sum;
    }
    8.0 * t * sum
}

/// The angle of the point (x, y), -pi to pi.
pub fn atan2(y: f64, x: f64) -> f64 {
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    if x.abs() >= y.abs() {
        let a = atan(y / x);
        if x > 0.0 {
            a
        } else if y >= 0.0 {
            a + PI
        } else {
            a - PI
        }
    } else {
        let a = atan(x / y);
        if y > 0.0 { FRAC_PI_2 - a } else { -FRAC_PI_2 - a }
    }
}

/// A turn by `angle` radians about `axis` (length 1).
pub fn turn(axis: DVec3, angle: f64) -> DQuat {
    let (s, c) = sin_cos(angle * 0.5);
    DQuat::from_xyzw(axis.x * s, axis.y * s, axis.z * s, c)
}

/// The turn an entity has that faces `yaw` degrees (0 = +x, 90 = +z).
pub fn facing(yaw: f64) -> DQuat {
    turn(DVec3::Y, -yaw.to_radians())
}

/// Which way something turned by `q` faces, degrees; and how far it leans
/// from upright, degrees.
pub fn heading(q: DQuat) -> (f64, f64) {
    let (f, u) = (q * DVec3::X, q * DVec3::Y);
    // Standing on its nose: go by its back.
    let f = if f.x * f.x + f.z * f.z > 1e-6 { f } else { -u * f.y };
    let side = (u.x * u.x + u.z * u.z).sqrt();
    (atan2(f.z, f.x).to_degrees(), atan2(side, u.y).to_degrees())
}

/// Two directions at right angles to `n` (length 1) and to each other.
pub fn across(n: DVec3) -> (DVec3, DVec3) {
    let pick = if n.x.abs() < 0.6 { DVec3::X } else { DVec3::Y };
    let u = n.cross(pick);
    let u = u / u.length();
    (u, n.cross(u))
}

/// The turn that brings +x onto `n` (length 1).
pub fn onto(n: DVec3) -> DQuat {
    let w = 1.0 + n.x;
    if w < 1e-9 {
        return DQuat::from_xyzw(0.0, 0.0, 1.0, 0.0);
    }
    let v = DVec3::X.cross(n);
    let l = (v.length_squared() + w * w).sqrt();
    DQuat::from_xyzw(v.x / l, v.y / l, v.z / l, w / l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_good_as_the_library() {
        for i in -500..500 {
            let a = i as f64 * 0.0371;
            let (s, c) = sin_cos(a);
            assert!((s - a.sin()).abs() < 1e-9 && (c - a.cos()).abs() < 1e-9, "{a}: {s} {c}");
            let (x, y) = ((a * 1.7).cos() * 3.0, a.sin() * 2.0);
            assert!((atan2(y, x) - y.atan2(x)).abs() < 1e-9, "{x} {y}");
        }
        let n = DVec3::new(-0.6, 0.0, 0.8);
        assert!((onto(n) * DVec3::X - n).length() < 1e-9);
        let (yaw, lean) = heading(facing(130.0));
        assert!((yaw - 130.0).abs() < 1e-6 && lean.abs() < 1e-6);
    }
}
