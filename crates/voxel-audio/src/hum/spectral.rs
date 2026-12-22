//! The exact layer of Hum: tones that follow a written path and noise
//! whose spectrum is written frame by frame. This is how a recording is
//! written as Hum (see `matcher`), and how an agent can draw any sound.

use super::ast::{Ring, Shape, Tone, Waveform, band_edges};
use super::fft::fft;
use crate::RATE;

const SR: f32 = RATE as f32;

/// Frame length for a shape's hop: four hops, a power of two, at least 512.
pub fn frame_len(hop_samples: usize) -> usize {
    (hop_samples * 4).next_power_of_two().max(256)
}

/// Hann window, periodic.
fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect()
}

/// Inverse FFT in place (scaled by 1/n).
pub fn ifft(re: &mut [f32], im: &mut [f32]) {
    for v in im.iter_mut() {
        *v = -*v;
    }
    fft(re, im);
    let n = re.len() as f32;
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        *r /= n;
        *i = -*i / n;
    }
}

/// Power per bin of each frame (Hann, frame `n`, hop `hop`), frame k
/// centred at `k * hop`, normalised so white noise of variance v reads v.
pub fn power_frames(x: &[f32], n: usize, hop: usize, frames: usize) -> Vec<Vec<f32>> {
    let w = hann(n);
    let norm: f32 = w.iter().map(|v| v * v).sum();
    let mut out = Vec::with_capacity(frames);
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for k in 0..frames {
        let c = (k * hop) as isize - (n / 2) as isize;
        for i in 0..n {
            let j = c + i as isize;
            re[i] = if j >= 0 && (j as usize) < x.len() {
                x[j as usize] * w[i]
            } else {
                0.0
            };
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        out.push((0..=n / 2).map(|b| (re[b] * re[b] + im[b] * im[b]) / norm).collect());
    }
    out
}

/// Mean power per bin in each band, dB, from one frame's bin powers.
pub fn band_db(power: &[f32], n: usize, edges: &[f32]) -> Vec<f32> {
    let bin_hz = SR / n as f32;
    edges
        .windows(2)
        .map(|e| {
            let (a, b) = (e[0] / bin_hz, e[1] / bin_hz);
            // Bins whose centre is in the band; a narrow band takes the
            // nearest bin, weighted.
            let lo = a.ceil() as usize;
            let hi = (b.ceil() as usize).min(power.len());
            let (s, c) = if hi > lo {
                (power[lo..hi].iter().sum::<f32>(), (hi - lo) as f32)
            } else {
                let m = ((a + b) * 0.5).round() as usize;
                (power.get(m).copied().unwrap_or(0.0), 1.0)
            };
            10.0 * (s / c).max(1e-12).log10()
        })
        .collect()
}

/// Band levels of any audio, frame by frame, laid out like a shape.
pub fn analyse_bands(x: &[f32], hop_s: f32, lo: f32, hi: f32, bands: usize, frames: usize) -> Vec<Vec<f32>> {
    let hop = (hop_s * SR).round().max(1.0) as usize;
    let n = frame_len(hop);
    let edges = band_edges(lo, hi, bands);
    power_frames(x, n, hop, frames).iter().map(|p| band_db(p, n, &edges)).collect()
}

/// A small deterministic random source for phases.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Render a shape into `out` (added).
pub fn render_shape(s: &Shape, seed: u64, out: &mut [f32]) {
    let hop = (s.hop * SR).round().max(1.0) as usize;
    let n = frame_len(hop);
    let w = hann(n);
    // Overlap-add of Hann-windowed random-phase frames: the sum of the
    // squared windows at the hop sets the scale so levels read back.
    let wsum: f32 = w.iter().map(|v| v * v).sum::<f32>() / hop as f32;
    let edges = band_edges(s.lo, s.hi, s.bands);
    let centres: Vec<f32> = edges.windows(2).map(|e| (e[0] * e[1]).sqrt().ln()).collect();
    let bin_hz = SR / n as f32;
    // For each bin: the two bands it sits between and the weight.
    let map: Vec<Option<(usize, usize, f32)>> = (0..=n / 2)
        .map(|b| {
            let f = b as f32 * bin_hz;
            if f < s.lo || f > s.hi || b == 0 {
                return None;
            }
            let lf = f.ln();
            let i = centres.partition_point(|c| *c <= lf);
            Some(if i == 0 {
                (0, 0, 0.0)
            } else if i >= centres.len() {
                (centres.len() - 1, centres.len() - 1, 0.0)
            } else {
                (i - 1, i, (lf - centres[i - 1]) / (centres[i] - centres[i - 1]))
            })
        })
        .collect();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    let start = (s.at * SR).round() as isize;
    for (k, row) in s.rows.iter().enumerate() {
        re.iter_mut().for_each(|v| *v = 0.0);
        im.iter_mut().for_each(|v| *v = 0.0);
        for (b, m) in map.iter().enumerate() {
            let Some((i, j, t)) = m else { continue };
            // Interpolate power in dB between band centres.
            let p = 10f32.powf(((1.0 - t) * row[*i] + t * row[*j]) / 10.0);
            // Power per bin p: each bin of a length-n frame carries
            // amplitude sqrt(p * n * wsum) / scale; set to read back as p.
            let a = (p * n as f32 / wsum).sqrt();
            let ph = rng.next() * std::f32::consts::TAU;
            re[b] = a * ph.cos();
            im[b] = a * ph.sin();
            if b > 0 && b < n / 2 {
                re[n - b] = re[b];
                im[n - b] = -im[b];
            }
        }
        ifft(&mut re, &mut im);
        let c = start + (k * hop) as isize - (n / 2) as isize;
        for i in 0..n {
            let j = c + i as isize;
            if j >= 0 && (j as usize) < out.len() {
                out[j as usize] += re[i] * w[i];
            }
        }
    }
}

/// Render a tone into `out` (added): phase runs on, frequency and level
/// are interpolated between points (level in dB), silent outside them
/// with 2 ms fades.
pub fn render_tone(t: &Tone, out: &mut [f32]) {
    let p = &t.points;
    if p.is_empty() {
        return;
    }
    let s0 = (p[0][0] * SR) as usize;
    let s1 = ((p[p.len() - 1][0] * SR) as usize).min(out.len());
    let fade = ((0.008 * SR) as usize).min((s1.saturating_sub(s0)) / 4).max(1);
    let mut phase = 0.0f64;
    let mut seg = 0usize;
    for i in s0..s1 {
        let ti = i as f32 / SR;
        while seg + 2 < p.len() && p[seg + 1][0] <= ti {
            seg += 1;
        }
        let (a, b) = (p[seg], p[(seg + 1).min(p.len() - 1)]);
        let u = if b[0] > a[0] {
            ((ti - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let hz = a[1] + (b[1] - a[1]) * u;
        let db = a[2] + (b[2] - a[2]) * u;
        let mut amp = 10f32.powf(db / 20.0);
        let k = (i - s0).min(s1 - 1 - i);
        if k < fade {
            amp *= k as f32 / fade as f32;
        }
        phase += hz as f64 / SR as f64;
        out[i] += amp * (std::f64::consts::TAU * phase).sin() as f32;
    }
}

/// Render a waveform into `out` (added): its samples joined by windowed
/// sinc interpolation, so nothing above half its rate is added.
pub fn render_wave(w: &Waveform, out: &mut [f32]) {
    const K: usize = 32;
    const STEPS: usize = 256;
    // Kaiser window (beta 9: images under -90 dB) on the sinc.
    let i0 = |x: f32| -> f32 {
        let (mut sum, mut term) = (1.0f32, 1.0f32);
        for k in 1..30 {
            term *= (x / (2.0 * k as f32)).powi(2);
            sum += term;
        }
        sum
    };
    let beta = 9.0f32;
    let i0b = i0(beta);
    if w.samples.is_empty() || w.rate <= 0.0 {
        return;
    }
    // Kernel table: tap j (offset j - K + 1 .. K from the sample before t)
    // at fraction f, Kaiser-windowed sinc.
    let kernel = |x: f32| -> f32 {
        if x.abs() >= K as f32 {
            return 0.0;
        }
        let s = if x.abs() < 1e-6 {
            1.0
        } else {
            (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x)
        };
        let r = x / K as f32;
        s * i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0b
    };
    let table: Vec<[f32; 2 * K]> = (0..=STEPS)
        .map(|q| {
            let f = q as f32 / STEPS as f32;
            let mut row = [0.0f32; 2 * K];
            for (j, v) in row.iter_mut().enumerate() {
                *v = kernel(f - (j as f32 - K as f32 + 1.0));
            }
            row
        })
        .collect();
    let start = (w.at * SR).round() as usize;
    let n = w.samples.len() as isize;
    let end = ((w.seconds() * SR) as usize + (K as f32 * SR / w.rate) as usize).min(out.len());
    let step = w.rate as f64 / SR as f64;
    for (i, o) in out.iter_mut().enumerate().take(end).skip(start) {
        let t = (i - start) as f64 * step;
        let k = t.floor() as isize;
        let fq = (t - k as f64) * STEPS as f64;
        let q = (fq as usize).min(STEPS - 1);
        let g = (fq - q as f64) as f32;
        let (ra, rb) = (&table[q], &table[q + 1]);
        let mut acc = 0.0f32;
        for j in 0..2 * K {
            let m = k + j as isize - K as isize + 1;
            if m >= 0 && m < n {
                acc += w.samples[m as usize] * (ra[j] + (rb[j] - ra[j]) * g);
            }
        }
        *o += acc;
    }
}

/// One struck mode as samples from its start: `amp * e^(-t/tau) *
/// cos(2 pi hz t + phase)`, until it is 100 dB down or `max` samples.
pub fn ring_wave(hz: f32, amp: f32, t60_ms: f32, deg: f32, max: usize) -> Vec<f32> {
    // 60 dB is a factor 1000: e^(-t60/tau) = 1e-3.
    let tau = (t60_ms * 0.001 / 1000f32.ln()).max(1e-6);
    let n = ((tau * 100.0 / 20.0 * 10f32.ln() * SR) as usize).min(max);
    let w = std::f64::consts::TAU * hz as f64 / SR as f64;
    let ph = (deg as f64).to_radians();
    let k = (-1.0 / (tau as f64 * SR as f64)).exp();
    let mut a = amp as f64;
    (0..n)
        .map(|i| {
            let v = a * (w * i as f64 + ph).cos();
            a *= k;
            v as f32
        })
        .collect()
}

/// Render a ring (struck modes) into `out` (added).
pub fn render_ring(r: &Ring, out: &mut [f32]) {
    for p in &r.points {
        let s0 = (p[0] * SR).round() as usize;
        if s0 >= out.len() {
            continue;
        }
        let w = ring_wave(p[1], 10f32.powf(p[2] / 20.0), p[3], p[4], out.len() - s0);
        for (o, v) in out[s0..].iter_mut().zip(w) {
            *o += v;
        }
    }
}

/// Multiply by a gain curve (dB every `hop` seconds, joined linearly in
/// dB); after the last value the gain stays.
pub fn apply_envelope(e: &super::ast::Envelope, out: &mut [f32]) {
    if e.db.is_empty() {
        return;
    }
    let step = e.hop * RATE as f32;
    for (i, x) in out.iter_mut().enumerate() {
        let p = i as f32 / step;
        let k = p.floor() as usize;
        let db = if k + 1 < e.db.len() {
            let f = p - k as f32;
            e.db[k] * (1.0 - f) + e.db[k + 1] * f
        } else {
            e.db[e.db.len() - 1]
        };
        *x *= 10f32.powf(db / 20.0);
    }
}

/// Keep only `lo..hi` Hz (brick-wall, whole-signal FFT).
pub fn band_pass(x: &[f32], lo: f32, hi: f32) -> Vec<f32> {
    let n = x.len().next_power_of_two().max(2);
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    re[..x.len()].copy_from_slice(x);
    fft(&mut re, &mut im);
    let bin_hz = SR / n as f32;
    for b in 0..n {
        let f = b.min(n - b) as f32 * bin_hz;
        if f < lo || f > hi {
            re[b] = 0.0;
            im[b] = 0.0;
        }
    }
    ifft(&mut re, &mut im);
    re.truncate(x.len());
    re
}

/// Fold peaks over `ceiling` back in while keeping the spectrum of every
/// moment: clip (a little under the ceiling), then give each 43 ms frame that the clip touched its
/// old magnitudes (the clipped phases), a few times over. A dense, loud
/// sound then fits under full scale the way a mastered recording does,
/// without the hiss and buzz a hard clip adds.
pub fn fit_peaks(x: &mut [f32], ceiling: f32) {
    const N: usize = 2048;
    const HOP: usize = N / 4;
    // Clip-and-restore regrows peaks a little each time: aim under the
    // ceiling so what is left over it (hard-clipped later) is tiny.
    const ITERS: usize = 12;
    const AIM: f32 = 0.85;
    if !x.iter().any(|v| v.abs() > ceiling) {
        return;
    }
    let ceiling = ceiling * AIM;
    let w = hann(N);
    // Overlap-add of squared Hann windows at a quarter hop.
    let norm = w.iter().map(|v| v * v).sum::<f32>() / HOP as f32;
    let frames = x.len() / HOP + 1;
    let start = |k: usize| (k * HOP) as isize - (N / 2) as isize;
    let frame = |y: &[f32], k: usize, re: &mut [f32], im: &mut [f32]| {
        let c = start(k);
        for i in 0..N {
            let j = c + i as isize;
            re[i] = if j >= 0 && (j as usize) < y.len() {
                y[j as usize] * w[i]
            } else {
                0.0
            };
            im[i] = 0.0;
        }
        fft(re, im);
    };
    let (mut re, mut im) = (vec![0.0f32; N], vec![0.0f32; N]);
    let mut mag: Vec<Option<Vec<f32>>> = vec![None; frames];
    let orig = x.to_vec();
    for _ in 0..ITERS {
        // Frames that hold a sample over the ceiling.
        let over: Vec<usize> = x.iter().enumerate().filter(|(_, v)| v.abs() > ceiling).map(|(i, _)| i).collect();
        if over.is_empty() {
            break;
        }
        let mut hit = vec![false; frames];
        for &i in &over {
            let k0 = (i + N / 2).saturating_sub(N - 1).div_ceil(HOP);
            let k1 = ((i + N / 2) / HOP).min(frames - 1);
            for h in hit.iter_mut().take(k1 + 1).skip(k0) {
                *h = true;
            }
        }
        let clipped: Vec<f32> = x.iter().map(|v| v.clamp(-ceiling, ceiling)).collect();
        let mut out = clipped.clone();
        for k in (0..frames).filter(|k| hit[*k]) {
            if mag[k].is_none() {
                frame(&orig, k, &mut re, &mut im);
                mag[k] = Some((0..N).map(|b| (re[b] * re[b] + im[b] * im[b]).sqrt()).collect());
            }
            let m = mag[k].as_ref().expect("measured");
            frame(&clipped, k, &mut re, &mut im);
            for b in 0..N {
                let a = (re[b] * re[b] + im[b] * im[b]).sqrt();
                let g = if a > 1e-12 { m[b] / a } else { 0.0 };
                re[b] *= g;
                im[b] *= g;
            }
            ifft(&mut re, &mut im);
            // Replace this frame's share of the clipped signal.
            let c = start(k);
            for i in 0..N {
                let j = c + i as isize;
                if j >= 0 && (j as usize) < out.len() {
                    out[j as usize] += w[i] * (re[i] - w[i] * clipped[j as usize]) / norm;
                }
            }
        }
        x.copy_from_slice(&out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_peaks_keeps_the_spectrum_that_a_hard_clip_sprays() {
        // Loud noise under 4 kHz, over full scale.
        let mut rng = Rng(12345);
        let raw: Vec<f32> = (0..(0.5 * SR) as usize).map(|_| rng.next() * 2.0 - 1.0).collect();
        let x: Vec<f32> = band_pass(&raw, 100.0, 4000.0).iter().map(|v| v * 1.5).collect();
        let high = |y: &[f32]| band_pass(y, 8000.0, 20000.0).iter().map(|v| v * v).sum::<f32>();
        let clip: Vec<f32> = x.iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        let mut fit = x.clone();
        fit_peaks(&mut fit, 1.0);
        let fit: Vec<f32> = fit.iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        assert!(high(&fit) * 10.0 < high(&clip), "fit {} clip {}", high(&fit), high(&clip));
    }
}
