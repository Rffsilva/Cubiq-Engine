//! A small radix-2 FFT for the listening analysis (no dependency).

use std::f32::consts::TAU;

/// In-place complex FFT; `re.len()` must be a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    // Bit reversal.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -TAU / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let t = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = t;
            }
        }
        len <<= 1;
    }
}

/// Magnitudes of the first `n/2` bins of a Hann-windowed frame of length
/// `n` (a power of two), starting at `start` (zero past the end).
pub fn magnitudes(x: &[f32], start: usize, n: usize, window: &[f32]) -> Vec<f32> {
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for i in 0..n {
        if let Some(v) = x.get(start + i) {
            re[i] = v * window[i];
        }
    }
    fft(&mut re, &mut im);
    // Scale so a full-scale sine reads about 1.0.
    let scale = 4.0 / n as f32;
    (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() * scale).collect()
}

/// A Hann window of length `n`.
pub fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_peaks_in_its_bin() {
        let n = 1024;
        let x: Vec<f32> = (0..n).map(|i| (TAU * 64.0 * i as f32 / n as f32).sin()).collect();
        let m = magnitudes(&x, 0, n, &hann(n));
        let peak = m.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        assert_eq!(peak.0, 64);
        assert!((peak.1 - 1.0).abs() < 0.05, "{}", peak.1);
    }
}
