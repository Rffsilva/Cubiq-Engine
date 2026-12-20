//! Looking at sound without hearing it: numbers (loudness per side,
//! brightness, length) and a picture (waveform and spectrogram), so
//! agents and tests can check what a sound or a scene does.

use schemars::JsonSchema;
use serde::Serialize;

/// Facts about stereo audio.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Stats {
    pub seconds: f32,
    /// Loudest sample, 0..1, left and right.
    pub peak: [f32; 2],
    /// Average loudness (root mean square), left and right.
    pub rms: [f32; 2],
    /// Loudness in decibels below full scale (-inf for silence).
    pub rms_db: [f32; 2],
    /// Where the sound sits: -1 all left, 0 centred, 1 all right.
    pub balance: f32,
    /// Brightness: the average frequency weighted by energy, Hz. Muffled
    /// sounds are low, clicks and rings high.
    pub centroid_hz: f32,
    /// When the sound first gets loud, seconds.
    pub onset_s: Option<f32>,
    /// How long after the loudest moment until it is 40 dB quieter
    /// (the echo tail), seconds.
    pub tail_s: f32,
}

/// Facts about interleaved stereo at `rate`.
pub fn analyse(stereo: &[f32], rate: u32) -> Stats {
    let frames = stereo.len() / 2;
    let mut peak = [0.0f32; 2];
    let mut sq = [0.0f64; 2];
    for f in stereo.as_chunks::<2>().0 {
        for c in 0..2 {
            peak[c] = peak[c].max(f[c].abs());
            sq[c] += (f[c] * f[c]) as f64;
        }
    }
    let rms = sq.map(|s| (s / frames.max(1) as f64).sqrt() as f32);
    let db = rms.map(|r| if r > 0.0 { 20.0 * r.log10() } else { f32::NEG_INFINITY });
    let total = rms[0] + rms[1];
    let balance = if total > 0.0 { (rms[1] - rms[0]) / total } else { 0.0 };
    // Envelope in 10 ms blocks.
    let block = (rate / 100) as usize;
    let env: Vec<f32> = stereo
        .chunks(block * 2)
        .map(|b| (b.iter().map(|x| x * x).sum::<f32>() / b.len().max(1) as f32).sqrt())
        .collect();
    let top = env.iter().cloned().fold(0.0f32, f32::max);
    let onset = env.iter().position(|e| *e > top * 0.1 && top > 1e-4).map(|i| i as f32 * 0.01);
    let loudest = env.iter().position(|e| *e == top).unwrap_or(0);
    let quiet = env[loudest..].iter().rposition(|e| *e > top * 0.01).unwrap_or(0);
    let mono: Vec<f32> = stereo.as_chunks::<2>().0.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    Stats {
        seconds: frames as f32 / rate as f32,
        peak,
        rms,
        rms_db: db,
        balance,
        centroid_hz: centroid(&mono, rate),
        onset_s: onset,
        tail_s: quiet as f32 * 0.01,
    }
}

/// Energy-weighted mean frequency over 1024-sample frames.
fn centroid(mono: &[f32], rate: u32) -> f32 {
    const N: usize = 512;
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for frame in mono.as_chunks::<{ N * 2 }>().0.iter().take(64) {
        let spec = spectrum(frame, N);
        for (k, m) in spec.iter().enumerate() {
            let f = k as f64 * rate as f64 / (N * 2) as f64;
            num += f * *m as f64;
            den += *m as f64;
        }
    }
    if den > 0.0 { (num / den) as f32 } else { 0.0 }
}

/// Magnitudes of `bins` frequency bands of a frame of 2 * bins samples
/// (a plain DFT with a Hann window; frames are short).
pub(crate) fn spectrum(frame: &[f32], bins: usize) -> Vec<f32> {
    let n = frame.len();
    let w: Vec<f32> = frame
        .iter()
        .enumerate()
        .map(|(i, x)| x * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()))
        .collect();
    (0..bins)
        .map(|k| {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            let step = std::f32::consts::TAU * k as f32 / n as f32;
            // Rotate a phasor instead of calling sin/cos per sample.
            let (sr, si) = (step.cos(), -step.sin());
            let (mut pr, mut pi) = (1.0f32, 0.0f32);
            for x in &w {
                re += x * pr;
                im += x * pi;
                let t = pr * sr - pi * si;
                pi = pr * si + pi * sr;
                pr = t;
            }
            (re * re + im * im).sqrt()
        })
        .collect()
}

/// RGBA picture of stereo audio: left and right waveforms on top, a
/// spectrogram below (time across, frequency up on a log scale, brighter
/// = louder).
pub fn picture(stereo: &[f32], rate: u32, width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut px = vec![0u8; w * h * 4];
    let mut put = |x: usize, y: usize, c: [u8; 3]| {
        if x < w && y < h {
            let i = (y * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    };
    for y in 0..h {
        for x in 0..w {
            put(x, y, [18, 20, 24]);
        }
    }
    let frames = stereo.len() / 2;
    let wave_h = h * 2 / 5;
    let lane = wave_h / 2;
    for (c, colour) in [(0usize, [110u8, 190, 255]), (1, [255, 170, 90])] {
        let mid = lane * c + lane / 2;
        for x in 0..w {
            let a = x * frames / w;
            let b = ((x + 1) * frames / w).max(a + 1).min(frames);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for f in a..b {
                let v = stereo[f * 2 + c];
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let y0 = mid as f32 - hi * (lane as f32 * 0.48);
            let y1 = mid as f32 - lo * (lane as f32 * 0.48);
            for y in y0 as usize..=(y1 as usize).max(y0 as usize) {
                put(x, y, colour);
            }
            put(x, mid, [60, 64, 70]);
        }
    }
    // Spectrogram.
    const N: usize = 256;
    let spec_top = wave_h + 2;
    let spec_h = h - spec_top;
    let mono: Vec<f32> = stereo.as_chunks::<2>().0.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
    if mono.len() >= N * 2 {
        let cols = w.min(320);
        let specs: Vec<Vec<f32>> = (0..cols)
            .map(|i| {
                let start = i * (mono.len() - N * 2) / cols.max(1);
                spectrum(&mono[start..start + N * 2], N)
            })
            .collect();
        let top = specs.iter().flatten().cloned().fold(1e-9f32, f32::max);
        let nyq = rate as f32 / 2.0;
        for y in 0..spec_h {
            // Log frequency from 40 Hz to Nyquist, low at the bottom.
            let f = 40.0 * (nyq / 40.0).powf(1.0 - y as f32 / spec_h as f32);
            let k = ((f / nyq) * N as f32) as usize;
            for x in 0..w {
                let m = specs[x * cols / w][k.min(N - 1)];
                let db = 20.0 * (m / top).max(1e-5).log10();
                let v = ((db + 70.0) / 70.0).clamp(0.0, 1.0);
                let c = [(v * 255.0) as u8, (v * v * 220.0) as u8, ((1.0 - v) * v * 400.0).min(255.0) as u8];
                put(x, spec_top + y, c);
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_describe_the_sound() {
        let rate = 48000;
        let mut s = vec![0.0f32; rate as usize * 2];
        // A 1 kHz tone on the right after 0.1 s.
        for i in 4800..24000 {
            s[i * 2 + 1] = (i as f32 * std::f32::consts::TAU * 1000.0 / rate as f32).sin() * 0.5;
        }
        let st = analyse(&s, rate);
        assert!(st.balance > 0.9, "{st:?}");
        assert!((st.centroid_hz - 1000.0).abs() < 250.0, "{st:?}");
        assert!((st.onset_s.unwrap() - 0.1).abs() < 0.02, "{st:?}");
        assert!((st.peak[1] - 0.5).abs() < 0.01);
        let px = picture(&s, rate, 200, 120);
        assert_eq!(px.len(), 200 * 120 * 4);
    }
}
