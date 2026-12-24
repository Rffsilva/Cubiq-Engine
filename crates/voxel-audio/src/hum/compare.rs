//! How alike two sounds are, measured the ways audio tools describe
//! sound: loudness, loudness over time, the mel spectrogram, MFCC timbre,
//! brightness (centroid, roll-off), noisiness (flatness, zero crossings),
//! pitch, harmony (chroma), onsets and length. Each measure gives an
//! error and a score out of 100; `similarity` is their weighted mean.

use schemars::JsonSchema;
use serde::Serialize;

use super::fft::fft;
use crate::RATE;

const SR: f32 = RATE as f32;
const N: usize = 2048;
const HOP: usize = 512;
const MELS: usize = 40;

/// One measure: the error (in its unit) and a score out of 100.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Measure {
    pub name: String,
    pub unit: String,
    /// Value for the first sound and the second.
    pub a: f32,
    pub b: f32,
    pub error: f32,
    pub score: f32,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Comparison {
    /// 0..100: 100 = the measures cannot tell them apart.
    pub similarity: f32,
    /// The weakest measures, in words.
    pub summary: String,
    pub measures: Vec<Measure>,
    /// What to change in the second sound to come closer to the first, in
    /// words, largest first: where and in which band it is too loud or too
    /// quiet, hits it misses or adds, too noisy or too tonal.
    pub fixes: Vec<String>,
    /// Match % on the realism measures (ringing, decay, body, attack),
    /// and the second sound judged as a kind of real sound when one is
    /// given. Filled by sound_compare, not by the matcher's refining.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub real: Option<super::real::RealMatch>,
}

struct Feat {
    rms_db: Vec<f32>,
    mel_db: Vec<Vec<f32>>,
    mfcc: Vec<Vec<f32>>,
    centroid: Vec<f32>,
    rolloff: Vec<f32>,
    flatness: Vec<f32>,
    zcr: Vec<f32>,
    energy: Vec<f32>,
    chroma: [f32; 12],
    f0: Vec<Option<f32>>,
    /// Strongest peak (60 Hz - 5 kHz), clear or not.
    peak: Vec<Option<f32>>,
    onsets: Vec<f32>,
    loud_db: f32,
    length_s: f32,
}

fn hz_mel(f: f32) -> f32 {
    2595.0 * (1.0 + f / 700.0).log10()
}
fn mel_hz(m: f32) -> f32 {
    700.0 * (10f32.powf(m / 2595.0) - 1.0)
}

fn features(x: &[f32], frames: usize) -> Feat {
    let w: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
        .collect();
    let bin_hz = SR / N as f32;
    // Mel filters (triangles), 30 Hz to 16 kHz.
    let (m0, m1) = (hz_mel(30.0), hz_mel(16000.0));
    let pts: Vec<f32> = (0..MELS + 2)
        .map(|i| mel_hz(m0 + (m1 - m0) * i as f32 / (MELS + 1) as f32))
        .collect();
    let mut re = vec![0.0f32; N];
    let mut im = vec![0.0f32; N];
    let mut f = Feat {
        rms_db: Vec::new(),
        mel_db: Vec::new(),
        mfcc: Vec::new(),
        centroid: Vec::new(),
        rolloff: Vec::new(),
        flatness: Vec::new(),
        zcr: Vec::new(),
        energy: Vec::new(),
        chroma: [0.0; 12],
        f0: Vec::new(),
        peak: Vec::new(),
        onsets: Vec::new(),
        loud_db: -120.0,
        length_s: 0.0,
    };
    let mut flux = Vec::new();
    for k in 0..frames {
        let s = k * HOP;
        let mut ms = 0.0f32;
        let mut zc = 0usize;
        for i in 0..N {
            let v = x.get(s + i).copied().unwrap_or(0.0);
            re[i] = v * w[i];
            im[i] = 0.0;
            ms += v * v;
            if i > 0 && (v >= 0.0) != (x.get(s + i - 1).copied().unwrap_or(0.0) >= 0.0) {
                zc += 1;
            }
        }
        ms /= N as f32;
        f.energy.push(ms);
        f.rms_db.push(10.0 * ms.max(1e-12).log10());
        f.zcr.push(zc as f32 / N as f32);
        fft(&mut re, &mut im);
        let pow: Vec<f32> = (0..=N / 2).map(|b| re[b % N] * re[b % N] + im[b % N] * im[b % N]).collect();
        f.f0.push(main_peak(&pow, 12.0));
        f.peak.push(main_peak(&pow, 0.0));
        let tot: f32 = pow.iter().sum::<f32>().max(1e-20);
        let cen = pow.iter().enumerate().map(|(b, p)| b as f32 * bin_hz * p).sum::<f32>() / tot;
        f.centroid.push(cen);
        let mut acc = 0.0;
        let mut ro = 0.0;
        for (b, p) in pow.iter().enumerate() {
            acc += p;
            if acc >= 0.85 * tot {
                ro = b as f32 * bin_hz;
                break;
            }
        }
        f.rolloff.push(ro);
        let geo = pow.iter().skip(1).map(|p| (p + 1e-20).ln()).sum::<f32>() / (pow.len() - 1) as f32;
        let ari = pow.iter().skip(1).sum::<f32>() / (pow.len() - 1) as f32;
        f.flatness.push((geo.exp() / ari.max(1e-20)).min(1.0));
        let mut mel = [0.0f32; MELS];
        for (m, v) in mel.iter_mut().enumerate() {
            let (a, c, b) = (pts[m], pts[m + 1], pts[m + 2]);
            let lo = (a / bin_hz).floor() as usize;
            let hi = ((b / bin_hz).ceil() as usize).min(N / 2);
            for bin in lo..=hi {
                let fr = bin as f32 * bin_hz;
                let wgt = if fr < c { (fr - a) / (c - a) } else { (b - fr) / (b - c) };
                if wgt > 0.0 {
                    *v += wgt * pow[bin];
                }
            }
        }
        let mel_db: Vec<f32> = mel.iter().map(|v| 10.0 * (v + 1e-12).log10()).collect();
        // MFCC: DCT-II of log mel.
        let mfcc: Vec<f32> = (0..13)
            .map(|c| {
                mel_db
                    .iter()
                    .enumerate()
                    .map(|(m, v)| v * (std::f32::consts::PI * c as f32 * (m as f32 + 0.5) / MELS as f32).cos())
                    .sum::<f32>()
                    / MELS as f32
            })
            .collect();
        f.mel_db.push(mel_db);
        f.mfcc.push(mfcc);
        for (b, p) in pow.iter().enumerate().skip(1) {
            let fr = b as f32 * bin_hz;
            if !(50.0..5000.0).contains(&fr) {
                continue;
            }
            let pc = (12.0 * (fr / 440.0).log2() + 69.0).round() as i32;
            f.chroma[pc.rem_euclid(12) as usize] += p;
        }
    }
    // Onset strength as librosa computes it: log-mel floored 60 dB under
    // the loudest cell (quiet noise flickers otherwise), rise per band
    // against the frame before last (lag 2 steadies noise).
    let top_mel = f.mel_db.iter().flatten().cloned().fold(-200.0f32, f32::max);
    let floor = top_mel - 60.0;
    for k in 0..f.mel_db.len() {
        // Before the start counts as silence, so a sound that starts at
        // once has its onset.
        flux.push(
            f.mel_db[k]
                .iter()
                .enumerate()
                .map(|(m, a)| (a.max(floor) - if k >= 2 { f.mel_db[k - 2][m].max(floor) } else { floor }).max(0.0))
                .sum::<f32>()
                / MELS as f32,
        );
    }
    // Onsets: flux peaks above a moving threshold.
    let mx = flux.iter().cloned().fold(0.0f32, f32::max).max(1e-9);
    for k in 0..flux.len().saturating_sub(1) {
        let lo = k.saturating_sub(8);
        let hi = (k + 8).min(flux.len());
        let mean = flux[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        let t = k as f32 * HOP as f32 / SR;
        let apart = f.onsets.last().is_none_or(|p| t - p >= 0.05);
        if flux[k] > if k > 0 { flux[k - 1] } else { 0.0 }
            && flux[k] >= flux[k + 1]
            && flux[k] > mean + 0.07 * mx
            && flux[k] > 0.2 * mx
            && apart
        {
            f.onsets.push(t);
        }
    }
    let top = f.rms_db.iter().cloned().fold(-120.0f32, f32::max);
    let gate: Vec<f32> = f
        .energy
        .iter()
        .zip(&f.rms_db)
        .filter(|(_, d)| **d > top - 40.0)
        .map(|(e, _)| *e)
        .collect();
    if !gate.is_empty() {
        f.loud_db = 10.0 * (gate.iter().sum::<f32>() / gate.len() as f32).max(1e-12).log10();
    }
    let first = f.rms_db.iter().position(|d| *d > top - 40.0).unwrap_or(0);
    let last = f.rms_db.iter().rposition(|d| *d > top - 40.0).unwrap_or(0);
    f.length_s = (last + 1 - first) as f32 * HOP as f32 / SR;
    f
}

/// The pitch heard (harmonic sum over candidates 60 Hz - 2 kHz), when
/// the best candidate clearly beats the average one by `clear` dB.
fn main_peak(pow: &[f32], clear: f32) -> Option<f32> {
    let bin_hz = SR / N as f32;
    let amp = |f: f32| -> f32 {
        let b = f / bin_hz;
        let i = b as usize;
        if i + 1 >= pow.len() {
            return 0.0;
        }
        // The largest of the two nearest bins (peaks fall between bins).
        pow[i].max(pow[i + 1]).sqrt()
    };
    let steps = 48 * 5; // 60 Hz .. ~2 kHz at 1/48 octave
    let mut best = (0.0f32, 0.0f32);
    let mut sum = 0.0;
    for k in 0..steps {
        let f0 = 60.0 * 2f32.powf(k as f32 / 48.0);
        let s: f32 = (1..=8).map(|h| amp(f0 * h as f32) / (h as f32).sqrt()).sum();
        sum += s;
        if s > best.0 {
            best = (s, f0);
        }
    }
    let mean = sum / steps as f32;
    if mean <= 0.0 || 20.0 * (best.0 / mean).log10() < clear {
        return None;
    }
    Some(best.1)
}

fn wmean(v: &[f32], w: &[f32]) -> f32 {
    let s: f32 = w.iter().sum::<f32>().max(1e-20);
    v.iter().zip(w).map(|(a, b)| a * b).sum::<f32>() / s
}

fn m(name: &str, unit: &str, a: f32, b: f32, error: f32, scale: f32) -> Measure {
    Measure {
        name: name.into(),
        unit: unit.into(),
        a,
        b,
        error,
        score: 100.0 * (-error / scale).exp(),
    }
}

/// Remove what no one hears (under 20 Hz, DC): a 2nd-order high-pass.
pub fn audible(x: &[f32]) -> Vec<f32> {
    let w = std::f32::consts::TAU * 20.0 / SR;
    let (c, sn) = (w.cos(), w.sin());
    let alpha = sn / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
    let a0 = 1.0 + alpha;
    let (b0, b1, b2) = ((1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0);
    let (a1, a2) = (-2.0 * c / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    x.iter()
        .map(|&v| {
            let y = b0 * v + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = v;
            y2 = y1;
            y1 = y;
            y
        })
        .collect()
}

/// Compare `a` (the reference) with `b`, as heard (under 20 Hz removed).
pub fn compare(a: &[f32], b: &[f32]) -> Comparison {
    Reference::with_frames(a, a.len().max(b.len()) / HOP + 1).compare(b)
}

/// A reference measured once, to compare many tries against.
pub struct Reference {
    frames: usize,
    fa: Feat,
    ya: Vec<Option<f32>>,
}

impl Reference {
    pub fn new(a: &[f32]) -> Self {
        Self::with_frames(a, a.len() / HOP + 1)
    }

    fn with_frames(a: &[f32], frames: usize) -> Self {
        let a = audible(a);
        Self {
            frames,
            fa: features(&a, frames),
            ya: yin_track(&a),
        }
    }

    pub fn compare(&self, b: &[f32]) -> Comparison {
        compare_to(self, b)
    }
}

fn compare_to(r: &Reference, b: &[f32]) -> Comparison {
    let b = &audible(b)[..];
    let frames = r.frames;
    let fa = &r.fa;
    let fb = features(b, frames);
    let top = fa.rms_db.iter().cloned().fold(-120.0f32, f32::max);
    // Frames that matter: either sound within 50 dB of the reference peak.
    let act: Vec<bool> = (0..frames)
        .map(|k| fa.rms_db[k] > top - 50.0 || fb.rms_db[k] > top - 50.0)
        .collect();
    let n_act = act.iter().filter(|x| **x).count().max(1) as f32;
    let mut ms = Vec::new();

    ms.push(m("loudness", "dB", fa.loud_db, fb.loud_db, (fa.loud_db - fb.loud_db).abs(), 3.0));
    let floor = top - 60.0;
    let env: f32 = (0..frames)
        .filter(|k| act[*k])
        .map(|k| (fa.rms_db[k].max(floor) - fb.rms_db[k].max(floor)).abs())
        .sum::<f32>()
        / n_act;
    ms.push(m("loudness over time", "dB", 0.0, 0.0, env, 4.0));
    // Hearing averages noise over ~30 ms: compare the mel spectrogram
    // smoothed over three frames (in power), so two takes of the same
    // noise read alike while any audible change still shows.
    let smooth = |v: &Vec<Vec<f32>>| -> Vec<Vec<f32>> {
        (0..v.len())
            .map(|k| {
                let lo = k.saturating_sub(1);
                let hi = (k + 2).min(v.len());
                (0..MELS)
                    .map(|m| {
                        let p: f32 = (lo..hi).map(|j| 10f32.powf(v[j][m] / 10.0)).sum::<f32>() / (hi - lo) as f32;
                        10.0 * p.max(1e-12).log10()
                    })
                    .collect()
            })
            .collect()
    };
    let (sa, sb) = (smooth(&fa.mel_db), smooth(&fb.mel_db));
    let mtop = sa.iter().flatten().cloned().fold(-200.0f32, f32::max);
    let mfloor = mtop - 70.0;
    let mel: f32 = (0..frames)
        .filter(|k| act[*k])
        .map(|k| {
            sa[k]
                .iter()
                .zip(&sb[k])
                .map(|(x, y)| (x.max(mfloor) - y.max(mfloor)).abs())
                .sum::<f32>()
                / MELS as f32
        })
        .sum::<f32>()
        / n_act;
    ms.push(m("mel spectrogram", "dB", 0.0, 0.0, mel, 5.0));
    let mf: f32 = (0..frames)
        .filter(|k| act[*k])
        .map(|k| (1..13).map(|c| (fa.mfcc[k][c] - fb.mfcc[k][c]).abs()).sum::<f32>() / 12.0)
        .sum::<f32>()
        / n_act;
    ms.push(m("MFCC timbre", "dB", 0.0, 0.0, mf, 1.5));
    let (ca, cb) = (wmean(&fa.centroid, &fa.energy), wmean(&fb.centroid, &fb.energy));
    ms.push(m(
        "brightness (centroid)",
        "Hz",
        ca,
        cb,
        100.0 * (ca - cb).abs() / ca.max(1.0),
        10.0,
    ));
    let (ra, rb) = (wmean(&fa.rolloff, &fa.energy), wmean(&fb.rolloff, &fb.energy));
    ms.push(m("roll-off 85%", "Hz", ra, rb, 100.0 * (ra - rb).abs() / ra.max(1.0), 10.0));
    let (la, lb) = (wmean(&fa.flatness, &fa.energy), wmean(&fb.flatness, &fb.energy));
    ms.push(m("noisiness (flatness)", "", la, lb, (la - lb).abs(), 0.05));
    let (za, zb) = (wmean(&fa.zcr, &fa.energy), wmean(&fb.zcr, &fb.energy));
    ms.push(m(
        "zero crossings",
        "per sample",
        za,
        zb,
        100.0 * (za - zb).abs() / za.max(1e-4),
        15.0,
    ));
    // Pitch as music research scores it (raw pitch accuracy): of the
    // moments the recording has a clear pitch (YIN), how many the copy
    // plays within half a semitone.
    let (ya, yb) = (&r.ya, yin_raw(b));
    let mut voiced = 0usize;
    let mut right = 0usize;
    for k in 0..frames.min(ya.len()) {
        if !act[k] {
            continue;
        }
        if let Some(x) = ya[k] {
            voiced += 1;
            if let Some((y, _)) = yb.get(k).copied().flatten()
                && (1200.0 * (y / x).log2()).abs() <= 50.0
            {
                right += 1;
            }
        }
    }
    let pe = if voiced < 5 { 0.0 } else { 1.0 - right as f32 / voiced as f32 };
    let med = |v: &[Option<f32>]| {
        let mut f: Vec<f32> = v.iter().flatten().cloned().collect();
        f.sort_by(f32::total_cmp);
        f.get(f.len() / 2).copied().unwrap_or(0.0)
    };
    ms.push(m(
        "main pitch",
        "share of pitched moments missed",
        med(ya),
        med(&yb
            .iter()
            .map(|v| v.and_then(|(hz, ap)| (ap < 0.15).then_some(hz)))
            .collect::<Vec<_>>()),
        pe,
        0.25,
    ));
    let norm = |c: &[f32; 12]| {
        let s = c.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-20);
        c.map(|v| v / s)
    };
    let (ka, kb) = (norm(&fa.chroma), norm(&fb.chroma));
    let cos: f32 = ka.iter().zip(&kb).map(|(x, y)| x * y).sum();
    ms.push(m("harmony (chroma)", "1 - cosine", 0.0, 0.0, (1.0 - cos).max(0.0), 0.05));
    // Onsets: F-measure at 50 ms.
    let hit = |xs: &[f32], ys: &[f32]| xs.iter().filter(|x| ys.iter().any(|y| (*x - y).abs() <= 0.05)).count();
    let (na, nb) = (fa.onsets.len(), fb.onsets.len());
    let fm = if na + nb == 0 {
        1.0
    } else {
        let p = hit(&fb.onsets, &fa.onsets) as f32 / nb.max(1) as f32;
        let r = hit(&fa.onsets, &fb.onsets) as f32 / na.max(1) as f32;
        if p + r > 0.0 { 2.0 * p * r / (p + r) } else { 0.0 }
    };
    ms.push(m("onsets (timing)", "1 - F", na as f32, nb as f32, 1.0 - fm, 0.25));
    ms.push(m(
        "length",
        "s",
        fa.length_s,
        fb.length_s,
        (fa.length_s - fb.length_s).abs(),
        0.1 + 0.1 * fa.length_s,
    ));
    let weights = [1.0, 2.0, 3.0, 2.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0, 1.0, 1.0];
    let sim = ms.iter().zip(weights).map(|(x, w)| x.score * w).sum::<f32>() / weights.iter().sum::<f32>();
    let mut worst: Vec<&Measure> = ms.iter().collect();
    worst.sort_by(|a, b| a.score.total_cmp(&b.score));
    let summary = worst
        .iter()
        .take(2)
        .map(|x| format!("{} {:.0}", x.name, x.score))
        .collect::<Vec<_>>()
        .join(", ");
    let mut fixes = Vec::new();
    if (fa.loud_db - fb.loud_db).abs() > 2.0 {
        fixes.push(format!(
            "overall {:.0} dB too {} (gain)",
            (fa.loud_db - fb.loud_db).abs(),
            if fb.loud_db > fa.loud_db { "loud" } else { "quiet" }
        ));
    }
    // Where and in which band: five bands, about twelve stretches of time.
    let (m0, m1) = (hz_mel(30.0), hz_mel(16000.0));
    let centre = |m: usize| mel_hz(m0 + (m1 - m0) * (m + 1) as f32 / (MELS + 1) as f32);
    const BANDS: [(f32, f32, &str); 5] = [
        (0.0, 150.0, "under 150 Hz"),
        (150.0, 600.0, "150-600 Hz"),
        (600.0, 2500.0, "600 Hz-2.5 kHz"),
        (2500.0, 8000.0, "2.5-8 kHz"),
        (8000.0, 1e9, "over 8 kHz"),
    ];
    let span = (frames / 12).max((0.1 * SR) as usize / HOP).max(1);
    let mut cells: Vec<(f32, String)> = Vec::new();
    for k0 in (0..frames).step_by(span) {
        let k1 = (k0 + span).min(frames);
        for &(lo, hi, name) in &BANDS {
            let mels: Vec<usize> = (0..MELS).filter(|&m| (lo..hi).contains(&centre(m))).collect();
            if mels.is_empty() {
                continue;
            }
            let pw = |s: &Vec<Vec<f32>>| -> f32 {
                let p: f32 = (k0..k1)
                    .flat_map(|k| mels.iter().map(move |&m| (k, m)))
                    .map(|(k, m)| 10f32.powf(s[k][m].max(mfloor) / 10.0))
                    .sum();
                10.0 * (p / ((k1 - k0) * mels.len()) as f32).max(1e-20).log10()
            };
            let (x, y) = (pw(&sa), pw(&sb));
            if x.max(y) < mtop - 45.0 {
                continue;
            }
            let d = y - x;
            if d.abs() >= 4.0 {
                let (t0, t1) = (k0 as f32 * HOP as f32 / SR, k1 as f32 * HOP as f32 / SR);
                cells.push((
                    d.abs(),
                    format!(
                        "{t0:.2}-{t1:.2} s, {name}: {:.0} dB too {}",
                        d.abs(),
                        if d > 0.0 { "loud" } else { "quiet" }
                    ),
                ));
            }
        }
    }
    cells.sort_by(|a, b| b.0.total_cmp(&a.0));
    fixes.extend(cells.into_iter().take(6).map(|c| c.1));
    let near = |t: &f32, ys: &[f32]| ys.iter().any(|y| (t - y).abs() <= 0.05);
    let list = |v: Vec<f32>| v.iter().take(8).map(|t| format!("{t:.2}")).collect::<Vec<_>>().join(", ");
    let missed: Vec<f32> = fa.onsets.iter().filter(|t| !near(t, &fb.onsets)).cloned().collect();
    let extra: Vec<f32> = fb.onsets.iter().filter(|t| !near(t, &fa.onsets)).cloned().collect();
    if !missed.is_empty() {
        fixes.push(format!("hits missing at {} s (start something sharply there)", list(missed)));
    }
    if !extra.is_empty() {
        fixes.push(format!(
            "hits the first has not, at {} s (soften the attack or move them)",
            list(extra)
        ));
    }
    if lb > la + 0.02 && lb > 2.0 * la {
        fixes.push("too noisy: the first is mostly clear tones (less noise, more held notes)".into());
    } else if la > lb + 0.02 && la > 2.0 * lb {
        fixes.push("too tonal: the first is mostly noise (more noise, fewer clear notes)".into());
    }
    if voiced >= 5 && pe > 0.3 {
        fixes.push(format!(
            "pitch: the first holds a clear pitch around {:.0} Hz that is missed {:.0}% of the time",
            med(ya),
            pe * 100.0
        ));
    }
    Comparison {
        similarity: sim,
        summary: format!("weakest: {summary}"),
        measures: ms,
        fixes,
        real: None,
    }
}

/// YIN pitch every `HOP` samples (80 Hz to 2 kHz); `None` where there is
/// no clear pitch.
pub fn yin_track(x: &[f32]) -> Vec<Option<f32>> {
    yin_raw(x)
        .into_iter()
        .map(|v| v.and_then(|(hz, ap)| (ap < 0.15).then_some(hz)))
        .collect()
}

/// YIN's best pitch every `HOP` samples with its aperiodicity (0 = a pure
/// tone; under about 0.15 = clearly pitched); `None` in silence.
pub fn yin_raw(x: &[f32]) -> Vec<Option<(f32, f32)>> {
    const W: usize = 1024;
    let (tmin, tmax) = ((SR / 2000.0) as usize, (SR / 80.0) as usize);
    let seg = W + tmax;
    let n = (seg * 2).next_power_of_two();
    let frames = x.len() / HOP + 1;
    let top = x.iter().map(|v| v * v).fold(0.0f32, f32::max).max(1e-12);
    let mut out = Vec::with_capacity(frames);
    for k in 0..frames {
        let s0 = (k * HOP).saturating_sub(W / 2);
        if s0 + seg > x.len() {
            out.push(None);
            continue;
        }
        let w = &x[s0..s0 + seg];
        let e0: f32 = w[..W].iter().map(|v| v * v).sum();
        if e0 / (W as f32) < top * 1e-6 {
            out.push(None);
            continue;
        }
        // r(tau) = sum x[j] x[j+tau] by FFT.
        let (mut ar, mut ai) = (vec![0.0f32; n], vec![0.0f32; n]);
        let (mut br, mut bi) = (vec![0.0f32; n], vec![0.0f32; n]);
        ar[..W].copy_from_slice(&w[..W]);
        br[..seg].copy_from_slice(w);
        super::fft::fft(&mut ar, &mut ai);
        super::fft::fft(&mut br, &mut bi);
        for i in 0..n {
            let (re, im) = (ar[i] * br[i] + ai[i] * bi[i], ar[i] * bi[i] - ai[i] * br[i]);
            ar[i] = re;
            ai[i] = im;
        }
        super::spectral::ifft(&mut ar, &mut ai);
        let mut et = e0;
        let mut d = vec![0.0f32; tmax + 1];
        for tau in 1..=tmax {
            et += w[W + tau - 1] * w[W + tau - 1] - w[tau - 1] * w[tau - 1];
            d[tau] = (e0 + et - 2.0 * ar[tau]).max(0.0);
        }
        let mut sum = 0.0f32;
        let mut cm = vec![1.0f32; tmax + 1];
        for tau in 1..=tmax {
            sum += d[tau];
            cm[tau] = d[tau] * tau as f32 / sum.max(1e-20);
        }
        // The first dip under the threshold, else the deepest one.
        let lo = tmin.max(2);
        let mut found = None;
        let mut tau = lo;
        while tau < tmax {
            if cm[tau] < 0.15 {
                while tau + 1 < tmax && cm[tau + 1] < cm[tau] {
                    tau += 1;
                }
                found = Some(tau);
                break;
            }
            tau += 1;
        }
        let t = found.unwrap_or_else(|| (lo..tmax).min_by(|a, b| cm[*a].total_cmp(&cm[*b])).unwrap_or(lo));
        let (a, b, c) = (cm[t - 1], cm[t], cm[t + 1]);
        let den = a - 2.0 * b + c;
        let off = if den.abs() > 1e-12 { 0.5 * (a - c) / den } else { 0.0 };
        out.push(Some((SR / (t as f32 + off.clamp(-1.0, 1.0)), b)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_say_where_and_what() {
        // a: a tone with a click at 0.5 s; b: the tone 10 dB quieter, no click.
        let n = SR as usize;
        let tone = |g: f32| -> Vec<f32> { (0..n).map(|i| g * (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin()).collect() };
        let mut a = tone(0.3);
        for (k, v) in a[n / 2..n / 2 + 200].iter_mut().enumerate() {
            *v += 0.9 * (-(k as f32) / 30.0).exp() * if k % 2 == 0 { 1.0 } else { -1.0 };
        }
        let b = tone(0.095);
        let c = compare(&a, &b);
        let all = c.fixes.join(" | ");
        assert!(all.contains("too quiet"), "{all}");
        assert!(all.contains("hits missing at 0.4"), "{all}");
    }
}
