//! The ears: any audio turned into words and numbers an agent can reason
//! about. Loudness (LUFS) and dynamics, tonal balance per band, clipping,
//! clicks and loop seams, the notes and chords heard over time and the
//! key, tempo and how steady the rhythm is, roughness (how much tones
//! beat against each other), how the sound moves (attack, decay, pitch
//! sweeps), repetition, mood, and finally problems with fixes, scores
//! and a verdict in plain words.

use schemars::JsonSchema;
use serde::Serialize;

use super::fft::{hann, magnitudes};
use super::theory::{estimate_chord, estimate_key, hz_midi, midi_hz, note_name, pair_roughness, pc_name};
use crate::RATE;

const SR: f32 = RATE as f32;

/// What the audio is meant to be, when known: changes which rules apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Guess from the audio (music if it is long and has a beat or notes).
    #[default]
    Auto,
    Music,
    Effect,
}

/// What is known about the audio besides its samples.
#[derive(Clone, Debug, Default)]
pub struct Hints {
    pub kind: Kind,
    /// Beats per minute, when the source says.
    pub tempo: Option<f32>,
    /// Quarter-note beats per bar.
    pub bar_beats: Option<f32>,
    /// Plays over and over: the end must run into the start.
    pub looped: bool,
}

/// One problem heard, with why it matters and what to change.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Problem {
    /// "bad" (players will notice), "warn" (worth fixing) or "note".
    pub severity: String,
    /// Short tag: clipping, click, loop_seam, too_quiet, too_loud, muddy,
    /// boomy, thin, harsh, hiss, dull, rough, off_key, unsteady, static,
    /// repetitive, buried, dc_offset, squashed, long_tail, flat, sparse,
    /// plain, doesnt_fit (not what `meant` names).
    pub kind: String,
    pub what: String,
    pub fix: String,
}

/// Energy of one frequency band.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Band {
    pub name: String,
    pub hz: [f32; 2],
    /// Share of all energy, percent.
    pub share: f32,
    /// Energy per octave against the 500-2000 Hz band, dB (0 = as much,
    /// +6 = four times as much).
    pub vs_mid_db: f32,
}

/// Scores out of 10 (higher is better).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Scores {
    /// No clipping, clicks, seams, DC; level in range.
    pub clean: f32,
    /// Tonal balance: not muddy, harsh, thin or dull.
    pub balance: f32,
    /// Notes agree with each other and the key; not rough.
    pub harmony: f32,
    /// Steady, clear rhythm (music; effects score 10).
    pub rhythm: f32,
    /// Variety over time (music; effects score 10).
    pub interest: f32,
    pub overall: f32,
}

/// Everything measured.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Facts {
    pub kind: Kind,
    pub seconds: f32,
    pub peak_db: f32,
    /// Integrated loudness, LUFS (game music sits near -16, effects -20
    /// to -10 at their loudest).
    pub loudness_lufs: f32,
    /// Loudest 400 ms, LUFS.
    pub loudest_lufs: f32,
    /// Spread between quiet and loud moments (10th to 95th percentile of
    /// 400 ms loudness), dB: under 3 is flat, over 15 very dynamic.
    pub dynamics_db: f32,
    pub clipped_samples: usize,
    /// Times of clicks, seconds.
    pub clicks_s: Vec<f32>,
    pub dc_offset: f32,
    pub bands: Vec<Band>,
    /// Energy-weighted mean frequency, Hz.
    pub brightness_hz: f32,
    /// 0 = pure tones, 1 = pure noise.
    pub noisiness: f32,
    /// How much tones beat against each other, 0 (smooth) .. 1 (grating):
    /// the buzz of the sound itself (detuned layers, close low notes).
    pub roughness: f32,
    /// How much the notes heard together clash, 0..1, averaged over the
    /// loud moments (a plain chord ~0.1, a semitone rub ~0.5+).
    pub tension: f32,
    /// The worst clashing moments: "1.20s Bb4 against A2 C3 E3".
    pub clashes: Vec<String>,
    /// Time to reach the loudest point, ms; time from it to 20 dB below.
    pub attack_ms: f32,
    pub decay_s: f32,
    /// How long it is heard: from the start to 20 dB below its peak
    /// after the last loud moment, seconds.
    pub heard_s: f32,
    /// Pitch of the main tone at the start and end, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch_start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch_end: Option<String>,
    /// How far the main tone moves, semitones (+ rises).
    pub pitch_move: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempo_bpm: Option<f32>,
    /// How sure the tempo is, 0..1.
    pub tempo_sure: f32,
    pub onsets_per_s: f32,
    /// Typical distance of hits from the beat grid, ms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Share of pitched energy inside that key, 0..1.
    pub in_key: f32,
    /// Chord heard per bar (or per 2 s).
    pub chords: Vec<String>,
    /// Structure by bar groups: "A A B A" (same letter = sounds alike).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub structure: String,
    /// Mean likeness of each segment to the next, 0..1 (1 = the same).
    pub sameness: f32,
    /// Where the end meets the start (loops): how much sharper the bend
    /// across the seam is than the sharpest nearby (over 1.5 clicks).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seam_jump: Option<f32>,
}

/// What the ears made of a sound.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Listening {
    /// In a few sentences: what it sounds like, whether it is good, and
    /// the biggest problem.
    pub verdict: String,
    /// Character in words: "a short bright rising tone, like a coin".
    pub sounds_like: String,
    /// For music: the mood the numbers suggest.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mood: String,
    pub scores: Scores,
    /// Worst first.
    pub problems: Vec<Problem>,
    pub facts: Facts,
    /// Time slices: loudness, notes, chord, brightness, hits.
    pub timeline: Vec<String>,
    /// Effects whose kind is known (`meant`): how it compares with real
    /// recordings of that kind (see `real`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub real: Option<super::real::Realism>,
}

fn db(x: f32) -> f32 {
    if x > 1e-9 { 20.0 * x.log10() } else { -120.0 }
}

fn pct(v: &mut [f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * p).round() as usize]
}

// ---- Loudness (ITU-R BS.1770 at 48 kHz) ---------------------------------

fn biquad(x: &[f32], b: [f64; 3], a: [f64; 3]) -> Vec<f32> {
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
    x.iter()
        .map(|&v| {
            let v = v as f64;
            let y = b[0] * v + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2;
            x2 = x1;
            x1 = v;
            y2 = y1;
            y1 = y;
            y as f32
        })
        .collect()
}

/// Momentary (400 ms, 100 ms hop) loudness values and the integrated
/// loudness, LUFS.
fn loudness(x: &[f32], looped: bool) -> (Vec<f32>, f32) {
    // Loops: measure two passes so the start has the end before it.
    let src: Vec<f32> = if looped {
        x.iter().chain(x.iter()).copied().collect()
    } else {
        x.to_vec()
    };
    let k1 = biquad(&src, [1.535_124_9, -2.691_696_2, 1.198_392_8], [1.0, -1.690_659_3, 0.732_480_8]);
    let k = biquad(&k1, [1.0, -2.0, 1.0], [1.0, -1.990_047_5, 0.990_072_25]);
    let k = if looped { &k[x.len()..] } else { &k[..] };
    let win = (0.4 * SR) as usize;
    let hop = (0.1 * SR) as usize;
    let mut ms = Vec::new();
    let mut i = 0;
    loop {
        let end = (i + win).min(k.len());
        if end <= i {
            break;
        }
        let e: f64 = k[i..end].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / win as f64;
        ms.push(e);
        if i + win >= k.len() {
            break;
        }
        i += hop;
    }
    let lufs = |e: f64| if e > 0.0 { (-0.691 + 10.0 * e.log10()) as f32 } else { -120.0 };
    let gated: Vec<f64> = ms.iter().copied().filter(|e| lufs(*e) > -70.0).collect();
    let integrated = if gated.is_empty() {
        -120.0
    } else {
        let mean = gated.iter().sum::<f64>() / gated.len() as f64;
        let rel = lufs(mean) - 10.0;
        let g2: Vec<f64> = gated.into_iter().filter(|e| lufs(*e) > rel).collect();
        if g2.is_empty() {
            -120.0
        } else {
            lufs(g2.iter().sum::<f64>() / g2.len() as f64)
        }
    };
    (ms.into_iter().map(lufs).collect(), integrated)
}

// ---- Clicks -------------------------------------------------------------

fn clicks(x: &[f32], looped: bool) -> Vec<f32> {
    let n = x.len();
    if n < 64 {
        return Vec::new();
    }
    let d2: Vec<f32> = (0..n)
        .map(|i| {
            let a = x[i];
            let b = if i >= 1 {
                x[i - 1]
            } else if looped {
                x[n - 1]
            } else {
                0.0
            };
            let c = if i >= 2 {
                x[i - 2]
            } else if looped {
                x[n + i - 2]
            } else {
                0.0
            };
            a - 2.0 * b + c
        })
        .collect();
    // Running energy of d2 over 20 ms around each sample.
    let w = (0.02 * SR) as usize;
    let mut cum = vec![0.0f64; n + 1];
    for i in 0..n {
        cum[i + 1] = cum[i] + (d2[i] as f64).powi(2);
    }
    let mut out: Vec<f32> = Vec::new();
    for i in 0..n {
        let v = d2[i].abs();
        if v < 0.08 {
            continue;
        }
        let lo = i.saturating_sub(w);
        let hi = (i + w).min(n);
        let around = ((cum[hi] - cum[lo] - (v as f64).powi(2)) / (hi - lo - 1).max(1) as f64).sqrt() as f32;
        // A click stands out: also louder than every edge in the next
        // 5-25 ms (a square wave's own edges are not clicks).
        let later = ((i + (0.005 * SR) as usize).min(n)..(i + w).min(n))
            .map(|j| d2[j].abs())
            .fold(0.0f32, f32::max);
        if v > 9.0 * around.max(0.002) && v > 2.0 * later {
            let t = i as f32 / SR;
            if out.last().is_none_or(|l| t - l > 0.05) {
                out.push(t);
            }
        }
    }
    // A sound that ends at a loud sample clicks when it stops.
    if !looped {
        let tail = x[n - 1].abs();
        if tail > 0.05 {
            out.push(n as f32 / SR);
        }
    }
    out.truncate(20);
    out
}

// ---- Spectra ------------------------------------------------------------

const BANDS: [(&str, f32, f32); 8] = [
    ("sub", 20.0, 60.0),
    ("bass", 60.0, 250.0),
    ("low-mid", 250.0, 500.0),
    ("mid", 500.0, 2000.0),
    ("upper-mid", 2000.0, 4000.0),
    ("presence", 4000.0, 6000.0),
    ("brilliance", 6000.0, 12000.0),
    ("air", 12000.0, 20000.0),
];

struct Spec {
    n: usize,
    hop: usize,
    frames: Vec<Vec<f32>>,
}

impl Spec {
    fn new(x: &[f32], n: usize, hop: usize) -> Self {
        let w = hann(n);
        let mut frames = Vec::new();
        let mut i = 0usize;
        // Centre frames on hop positions.
        while i < x.len() + n / 2 {
            let start = i as isize - (n / 2) as isize;
            let mut buf = vec![0.0f32; n];
            for (k, b) in buf.iter_mut().enumerate() {
                let j = start + k as isize;
                if j >= 0 && (j as usize) < x.len() {
                    *b = x[j as usize];
                }
            }
            frames.push(magnitudes(&buf, 0, n, &w));
            i += hop;
            if frames.len() > 4000 {
                break;
            }
        }
        Spec { n, hop, frames }
    }
    fn bin_hz(&self) -> f32 {
        SR / self.n as f32
    }
    fn time(&self, f: usize) -> f32 {
        (f * self.hop) as f32 / SR
    }
}

fn mag_at(m: &[f32], hz: f32, bin_hz: f32) -> f32 {
    let b = hz / bin_hz;
    let i = b.floor() as usize;
    if i + 1 >= m.len() {
        return 0.0;
    }
    // Take the larger neighbour so a peak between bins still counts.
    m[i].max(m[i + 1])
}

/// Notes in a spectrum, strongest first: iterative harmonic estimation.
/// Returns (midi, strength 0..1 of the strongest).
fn notes_in(m: &[f32], bin_hz: f32, max_notes: usize) -> Vec<(i32, f32)> {
    let mut m = m.to_vec();
    let total: f32 = m.iter().sum::<f32>().max(1e-9);
    let mut out = Vec::new();
    let mut first = 0.0f32;
    for _ in 0..max_notes {
        // Where the spectrum has a real peak (twice its surroundings).
        let mut cum = vec![0.0f32; m.len() + 1];
        for i in 0..m.len() {
            cum[i + 1] = cum[i] + m[i];
        }
        let peaky = |hz: f32| -> bool {
            let c = (hz / bin_hz).round() as usize;
            if c + 2 >= m.len() || c < 2 {
                return false;
            }
            let pk = m[c - 1].max(m[c]).max(m[c + 1]);
            let lo = ((hz * 0.85 / bin_hz) as usize).min(c - 2);
            let hi = (((hz * 1.18) / bin_hz) as usize + 1).clamp(c + 2, m.len());
            let avg = (cum[hi] - cum[lo]) / (hi - lo) as f32;
            pk > avg * 2.2 && pk > total * 1e-4
        };
        let mut best = (0i32, 0.0f32);
        for midi in 28..=108 {
            let f0 = midi_hz(midi as f32);
            // The fundamental must be there as a peak.
            if !peaky(f0) {
                continue;
            }
            let mut sal = 0.0;
            for h in 1..=10 {
                let f = f0 * h as f32;
                if f > 8000.0 {
                    break;
                }
                sal += mag_at(&m, f, bin_hz) * 0.86f32.powi(h - 1);
            }
            if sal > best.1 {
                best = (midi, sal);
            }
        }
        if best.1 <= 0.0 {
            break;
        }
        if out.is_empty() {
            first = best.1;
        } else if best.1 < first * 0.15 {
            break;
        }
        out.push((best.0, best.1 / first.max(1e-9)));
        // Remove its harmonics.
        let f0 = midi_hz(best.0 as f32);
        for h in 1..=12 {
            let c = f0 * h as f32 / bin_hz;
            let wdt = (c * 0.025).max(2.5);
            let a = (c - wdt).max(0.0) as usize;
            let z = ((c + wdt) as usize).min(m.len() - 1);
            if a < m.len() {
                for v in &mut m[a..=z] {
                    *v *= 0.05;
                }
            }
        }
    }
    out
}

/// Share of a spectrum's energy (60 Hz - 12 kHz) outside narrow peaks:
/// 0 for pure tones, near 1 for noise.
fn noisiness_of(f: &[f32], bin: f32) -> (f32, f32) {
    let a = ((60.0 / bin) as usize).max(1);
    let b = ((12000.0 / bin) as usize).min(f.len().saturating_sub(3));
    let mut cum = vec![0.0f32; f.len() + 1];
    for k in 0..f.len() {
        cum[k + 1] = cum[k] + f[k];
    }
    let is_peak = |j: usize| -> bool {
        if j == 0 || j + 1 >= f.len() {
            return false;
        }
        let lo = ((j as f32 * 0.85) as usize).min(j.saturating_sub(4));
        let hi = ((j as f32 * 1.18) as usize + 1).max(j + 5).min(f.len());
        let avg = (cum[hi] - cum[lo]) / (hi - lo) as f32;
        f[j] >= f[j - 1] && f[j] >= f[j + 1] && f[j] > avg * 3.0
    };
    let (mut tonal, mut all) = (0.0f32, 0.0f32);
    for k in a..b {
        let e = f[k] * f[k];
        all += e;
        if (k.saturating_sub(2)..=k + 2).any(is_peak) {
            tonal += e;
        }
    }
    (if all > 0.0 { 1.0 - tonal / all } else { 0.0 }, all)
}

/// Roughness of a spectrum from its strongest peaks, 0..1-ish.
fn roughness_of(m: &[f32], bin_hz: f32) -> f32 {
    let mut peaks: Vec<(f32, f32)> = Vec::new();
    let mut cum = vec![0.0f32; m.len() + 1];
    for k in 0..m.len() {
        cum[k + 1] = cum[k] + m[k];
    }
    for k in 2..m.len().min((5000.0 / bin_hz) as usize) - 1 {
        let lo = ((k as f32 * 0.85) as usize).min(k - 2);
        let hi = ((k as f32 * 1.18) as usize + 1).max(k + 3).min(m.len());
        let avg = (cum[hi] - cum[lo]) / (hi - lo) as f32;
        if m[k] > m[k - 1] && m[k] >= m[k + 1] && m[k] > 1e-5 && m[k] > avg * 3.0 {
            // Parabolic interpolation of the peak's frequency.
            let (a, b, c) = (m[k - 1], m[k], m[k + 1]);
            let d = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-9);
            peaks.push(((k as f32 + d) * bin_hz, b));
        }
    }
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    peaks.truncate(20);
    let top = peaks.first().map(|p| p.1).unwrap_or(0.0);
    peaks.retain(|p| p.1 > top * 0.05);
    let norm: f32 = peaks.iter().map(|p| p.1 * p.1).sum();
    if norm <= 0.0 {
        return 0.0;
    }
    let mut r = 0.0;
    for i in 0..peaks.len() {
        for j in i + 1..peaks.len() {
            r += pair_roughness(peaks[i].0, peaks[j].0, peaks[i].1, peaks[j].1) * peaks[i].1.max(peaks[j].1);
        }
    }
    (r / norm * 2.0).min(1.0)
}

// ---- Onsets and tempo -----------------------------------------------------

/// Onset strength per 256-sample hop and picked onset times. The
/// strength is the average rise in dB over 24 bands (so partials beating
/// against each other in one band are not onsets): a drum hit rises tens
/// of dB in many bands.
fn onsets(x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let s = Spec::new(x, 2048, 256);
    let bin = s.bin_hz();
    const NB: usize = 24;
    let edges: Vec<usize> = (0..=NB)
        .map(|i| ((40.0 * (16000.0f32 / 40.0).powf(i as f32 / NB as f32)) / bin) as usize)
        .collect();
    let bands: Vec<[f32; NB]> = s
        .frames
        .iter()
        .map(|f| {
            let mut b = [0.0f32; NB];
            for i in 0..NB {
                let (lo, hi) = (edges[i], edges[i + 1].max(edges[i] + 1).min(f.len()));
                b[i] = f[lo.min(hi)..hi].iter().map(|v| v * v).sum::<f32>();
            }
            b
        })
        .collect();
    let gmax = bands.iter().flat_map(|b| b.iter()).cloned().fold(0.0f32, f32::max).max(1e-12);
    let dbs: Vec<[f32; NB]> = bands
        .iter()
        .map(|b| b.map(|e| (10.0 * (e / gmax).max(1e-6).log10()).max(-60.0)))
        .collect();
    let mut env = vec![0.0f32; dbs.len()];
    for f in 2..dbs.len() {
        env[f] = (0..NB).map(|i| (dbs[f][i] - dbs[f - 2][i]).max(0.0)).sum::<f32>() / NB as f32;
    }
    let mut times = Vec::new();
    let w = 8;
    for i in 1..env.len().saturating_sub(1) {
        let lo = i.saturating_sub(w);
        let hi = (i + w).min(env.len());
        let mean = env[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
        let is_max = env[lo..hi].iter().all(|v| *v <= env[i]);
        if is_max && env[i] > 3.0 && env[i] > mean * 1.5 {
            let t = s.time(i.saturating_sub(1));
            if times.last().is_none_or(|l: &f32| t - l > 0.04) {
                times.push(t);
            }
        }
    }
    (env, times)
}

/// Tempo from the onset envelope's autocorrelation (60-200 bpm, leaning
/// to 120). Returns bpm and how sure, 0..1.
fn tempo(env: &[f32]) -> Option<(f32, f32)> {
    let hop_s = 256.0 / SR;
    if env.len() as f32 * hop_s < 2.5 {
        return None;
    }
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let e: Vec<f32> = env.iter().map(|v| v - mean).collect();
    let ac = |lag: usize| -> f32 { e.iter().zip(&e[lag..]).map(|(a, b)| a * b).sum::<f32>() / (e.len() - lag) as f32 };
    let zero = ac(0).max(1e-9);
    let mut best = (0.0f32, f32::MIN, 0.0f32);
    let mut all = Vec::new();
    for bpm10 in 600..=2000 {
        let bpm = bpm10 as f32 / 10.0;
        let lag = (60.0 / bpm / hop_s).round() as usize;
        if lag * 2 >= e.len() {
            continue;
        }
        let v = ac(lag) + 0.5 * ac(lag * 2).max(0.0);
        let prior = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        let score = v / zero * (0.5 + 0.5 * prior);
        all.push(score);
        if score > best.1 {
            best = (bpm, score, v / zero);
        }
    }
    if best.1 <= 0.0 {
        return None;
    }
    let avg = all.iter().map(|v| v.max(0.0)).sum::<f32>() / all.len().max(1) as f32;
    let sure = ((best.1 - avg) / best.1.max(1e-9)).clamp(0.0, 1.0) * best.2.clamp(0.0, 1.0).sqrt();
    Some((best.0, sure))
}

/// Median distance of onsets from a 16th-note grid at `bpm`, ms (best
/// grid phase).
fn grid_error(onsets: &[f32], bpm: f32) -> Option<f32> {
    if onsets.len() < 4 {
        return None;
    }
    let step = 60.0 / bpm / 4.0;
    let mut best = f32::MAX;
    for k in 0..20 {
        let phase = step * k as f32 / 20.0;
        let mut d: Vec<f32> = onsets
            .iter()
            .map(|t| {
                let r = ((t - phase) / step).rem_euclid(1.0);
                r.min(1.0 - r) * step
            })
            .collect();
        let m = pct(&mut d, 0.5);
        best = best.min(m);
    }
    Some(best * 1000.0)
}

// ---- The whole listening -------------------------------------------------

/// Listen to mono audio at [`RATE`].
pub fn listen(x: &[f32], hints: &Hints) -> Listening {
    let n = x.len();
    let seconds = n as f32 / SR;
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut clipped = 0usize;
    for w in x.windows(2) {
        if w[0].abs() >= 0.999 && w[1].abs() >= 0.999 {
            clipped += 1;
        }
    }
    let dc = if n > 0 {
        x.iter().map(|v| *v as f64).sum::<f64>() / n as f64
    } else {
        0.0
    } as f32;
    let (moments, lufs) = loudness(x, hints.looped);
    let loudest = moments.iter().cloned().fold(-120.0f32, f32::max);
    let mut audible: Vec<f32> = moments.iter().copied().filter(|l| *l > -70.0).collect();
    let dyn_range = if audible.len() >= 3 {
        pct(&mut audible.clone(), 0.95) - pct(&mut audible, 0.10)
    } else {
        0.0
    };
    let click_times = clicks(x, hints.looped);

    // Spectrum for balance, brightness, noisiness and roughness.
    let spec = Spec::new(x, 4096, 2048);
    let bin = spec.bin_hz();
    let mut power = vec![0.0f64; spec.n / 2];
    let mut frame_energy = Vec::with_capacity(spec.frames.len());
    for f in &spec.frames {
        let e: f64 = f.iter().map(|v| (*v as f64).powi(2)).sum();
        frame_energy.push(e);
        for (p, v) in power.iter_mut().zip(f) {
            *p += (*v as f64).powi(2);
        }
    }
    let total: f64 = power.iter().sum::<f64>().max(1e-18);
    let band_e = |lo: f32, hi: f32| -> f64 {
        let a = (lo / bin) as usize;
        let b = ((hi / bin) as usize).min(power.len());
        power[a.min(b)..b].iter().sum()
    };
    let mid_per_oct = band_e(500.0, 2000.0) / 2.0;
    let bands: Vec<Band> = BANDS
        .iter()
        .map(|(name, lo, hi)| {
            let e = band_e(*lo, *hi);
            let octs = (hi / lo).log2() as f64;
            Band {
                name: name.to_string(),
                hz: [*lo, *hi],
                share: (e / total * 100.0) as f32,
                vs_mid_db: if mid_per_oct > 0.0 && e > 0.0 {
                    (10.0 * ((e / octs) / mid_per_oct).log10()) as f32
                } else {
                    -60.0
                },
            }
        })
        .collect();
    let centroid = (power.iter().enumerate().map(|(k, p)| k as f64 * bin as f64 * p).sum::<f64>() / total) as f32;
    // Noisiness and roughness over the louder frames.
    let emax = frame_energy.iter().cloned().fold(0.0f64, f64::max);
    let loud_frames: Vec<usize> = (0..spec.frames.len()).filter(|i| frame_energy[*i] > emax * 0.05).collect();
    let mut rough_sum = 0.0f32;
    let mut wsum_r = 0.0f32;
    let _ = &loud_frames;
    // Roughness needs fine frequency detail (semitones apart low down are
    // a few Hz apart): 16384-point frames.
    let rspec = Spec::new(x, 16384, 8192);
    let renergy: Vec<f32> = rspec.frames.iter().map(|f| f.iter().map(|v| v * v).sum()).collect();
    let rmax = renergy.iter().cloned().fold(0.0f32, f32::max);
    for (i, f) in rspec.frames.iter().enumerate() {
        if renergy[i] > rmax * 0.05 {
            rough_sum += roughness_of(f, rspec.bin_hz()) * renergy[i];
            wsum_r += renergy[i];
        }
    }
    let roughness = if wsum_r > 0.0 { rough_sum / wsum_r } else { 0.0 };

    // Envelope: 10 ms RMS.
    let blk = (0.01 * SR) as usize;
    let env: Vec<f32> = x
        .chunks(blk)
        .map(|b| (b.iter().map(|v| v * v).sum::<f32>() / b.len() as f32).sqrt())
        .collect();
    let top = env.iter().cloned().fold(0.0f32, f32::max);
    let start_i = env.iter().position(|v| *v > top * 0.1).unwrap_or(0);
    let full_i = env.iter().position(|v| *v >= top * 0.9).unwrap_or(0);
    let attack_ms = (full_i.saturating_sub(start_i)) as f32 * 10.0;
    // Decay: from the last moment near full to 20 dB below it.
    let last_full = env.iter().rposition(|v| *v >= top * 0.9).unwrap_or(0);
    let decay_i = env[last_full..]
        .iter()
        .position(|v| *v < top * 0.1)
        .map(|i| i + last_full)
        .unwrap_or(env.len());
    let decay_s = (decay_i - last_full) as f32 * 0.01;
    let heard_s = (decay_i.saturating_sub(start_i)) as f32 * 0.01;

    // Onsets and tempo.
    let (onset_env, onset_times) = onsets(x);
    let onsets_per_s = onset_times.len() as f32 / seconds.max(0.01);
    let detected = tempo(&onset_env);
    let (tempo_bpm, tempo_sure) = match (hints.tempo, detected) {
        (Some(t), _) => (Some(t), 1.0),
        (None, Some((t, s))) if s > 0.15 => (Some(t), s),
        _ => (None, detected.map(|d| d.1).unwrap_or(0.0)),
    };
    let timing = tempo_bpm.and_then(|b| grid_error(&onset_times, b));

    // Is it music?
    let kind = match hints.kind {
        Kind::Auto => {
            if seconds >= 4.0 && (tempo_bpm.is_some() || onset_times.len() >= 8) {
                Kind::Music
            } else {
                Kind::Effect
            }
        }
        k => k,
    };

    // Notes over time: 8192-point frames (43 ms hop) for music, finer in
    // time (2048, 11 ms) for short effects that sweep.
    let nspec = if kind == Kind::Effect && seconds < 3.0 {
        Spec::new(x, 4096, 512)
    } else {
        Spec::new(x, 8192, 2048)
    };
    let nbin = nspec.bin_hz();
    let noisiness = {
        let parts: Vec<(f32, f32)> = nspec.frames.iter().map(|f| noisiness_of(f, nbin)).collect();
        let top = parts.iter().map(|p| p.1).fold(0.0f32, f32::max);
        let (mut n, mut w) = (0.0f32, 0.0f32);
        for (v, e) in parts {
            if e > top * 0.05 {
                n += v * e;
                w += e;
            }
        }
        let long = if w > 0.0 { (n / w).clamp(0.0, 1.0) } else { 0.0 };
        // Fast pitch sweeps smear in long frames: short effects also get
        // a look with 10 ms frames, and the more tonal reading wins.
        if kind == Kind::Effect && seconds < 3.0 && long > 0.5 {
            let short = Spec::new(x, 512, 128);
            let sb = short.bin_hz();
            let parts: Vec<(f32, f32)> = short.frames.iter().map(|f| noisiness_of(f, sb)).collect();
            let top = parts.iter().map(|p| p.1).fold(0.0f32, f32::max);
            let (mut n, mut w) = (0.0f32, 0.0f32);
            for (v, e) in parts {
                if e > top * 0.05 {
                    n += v * e;
                    w += e;
                }
            }
            if w > 0.0 { long.min(n / w) } else { long }
        } else {
            long
        }
    };
    let slice_s: f32 = match (kind, tempo_bpm) {
        (Kind::Music, Some(b)) => 60.0 / b,
        _ => (seconds / 24.0).clamp(0.05, 0.5),
    };
    let mut chroma_all = [0.0f32; 12];
    let mut bass_chroma = [0.0f32; 12];
    let seg_hint = match (tempo_bpm, hints.bar_beats) {
        (Some(b), Some(bb)) => 60.0 / b * bb,
        (Some(b), None) => 240.0 / b,
        _ => 2.0,
    };
    let mut slices: Vec<SliceInfo> = Vec::new();
    let nf = nspec.frames.len();
    // Slices on exact time boundaries (beats), each taking the frames
    // centred inside it.
    let mut k = 0usize;
    let mut f = 0usize;
    while f < nf {
        let t0 = k as f32 * slice_s;
        let mut end = f;
        while end < nf && nspec.time(end) < t0 + slice_s {
            end += 1;
        }
        k += 1;
        if end == f {
            if t0 > seconds {
                break;
            }
            continue;
        }
        let mut avg = vec![0.0f32; nspec.n / 2];
        for fr in &nspec.frames[f..end] {
            for (a, v) in avg.iter_mut().zip(fr) {
                *a += v / (end - f) as f32;
            }
        }
        let e: f32 = avg.iter().map(|v| v * v).sum::<f32>().sqrt();
        let notes = if e > 1e-4 { notes_in(&avg, nbin, 5) } else { Vec::new() };
        // Pitch classes: very low notes (drums, rumble) count little; the
        // lowest real note (the bass) counts extra, as the likely root.
        let mut chroma = [0.0f32; 12];
        for (m, s) in &notes {
            let w = if *m < 36 { 0.0 } else { 1.0 };
            chroma[m.rem_euclid(12) as usize] += s * w;
            chroma_all[m.rem_euclid(12) as usize] += s * w * e;
        }
        if let Some((m, s)) = notes.iter().filter(|n| n.0 >= 36).min_by_key(|n| n.0) {
            chroma[m.rem_euclid(12) as usize] += 0.5 * s;
            // Songs usually start on their home chord.
            bass_chroma[m.rem_euclid(12) as usize] += s * e * if t0 < seg_hint { 2.0 } else { 1.0 };
        }
        let tension = tension_of(&notes);
        let loud = {
            let a = (t0 * 10.0) as usize;
            let b = (((t0 + slice_s) * 10.0) as usize).max(a + 1).min(moments.len());
            if a < b {
                moments[a..b].iter().cloned().fold(-120.0, f32::max)
            } else {
                moments.last().copied().unwrap_or(-120.0)
            }
        };
        let cen = {
            let p: f32 = avg.iter().map(|v| v * v).sum::<f32>().max(1e-12);
            avg.iter().enumerate().map(|(k, v)| k as f32 * nbin * v * v).sum::<f32>() / p
        };
        let hits = onset_times.iter().filter(|t| **t >= t0 && **t < t0 + slice_s).count();
        slices.push(SliceInfo {
            t: t0,
            loud,
            notes,
            chroma,
            centroid: cen,
            hits,
            energy: e,
            tension,
        });
        f = end;
    }

    // Clashes: loud moments whose notes rub.
    let loud_slices: Vec<&SliceInfo> = slices
        .iter()
        .filter(|s| s.notes.len() >= 2 && s.loud > lufs.max(-60.0) - 12.0)
        .collect();
    let tension = if loud_slices.is_empty() || noisiness > 0.75 {
        0.0
    } else {
        loud_slices.iter().map(|s| s.tension).sum::<f32>() / loud_slices.len() as f32
    };
    let mut worst: Vec<&&SliceInfo> = loud_slices.iter().filter(|s| s.tension > 0.35 && noisiness <= 0.75).collect();
    worst.sort_by(|a, b| b.tension.total_cmp(&a.tension));
    let clashes: Vec<String> = worst
        .iter()
        .take(6)
        .map(|s| {
            let mut n: Vec<i32> = s.notes.iter().map(|n| n.0).collect();
            n.sort();
            format!(
                "{:.2}s {} (clash {:.2})",
                s.t,
                n.iter().map(|m| note_name(*m)).collect::<Vec<_>>().join(" "),
                s.tension
            )
        })
        .collect();

    // Main pitch track for effects: strongest note per slice.
    let tonal: Vec<(f32, i32)> = slices
        .iter()
        .filter(|s| s.energy > 1e-3 && !s.notes.is_empty())
        .map(|s| (s.t, s.notes[0].0))
        .collect();
    let (pitch_start, pitch_end, pitch_move) = if tonal.len() >= 2 && noisiness < 0.5 {
        let a = tonal[0].1;
        let b = tonal[tonal.len() - 1].1;
        (Some(note_name(a)), Some(note_name(b)), (b - a) as f32)
    } else if tonal.len() == 1 && noisiness < 0.5 {
        (Some(note_name(tonal[0].1)), Some(note_name(tonal[0].1)), 0.0)
    } else {
        // Brightness sweep instead (noise moving up or down).
        (None, None, 0.0)
    };
    // A finer pitch movement from the spectral centroid of noisy sounds.
    let sweep = {
        let s: Vec<&SliceInfo> = slices.iter().filter(|s| s.energy > 1e-3).collect();
        if s.len() >= 3 {
            let a = s[0].centroid.max(20.0);
            let b = s[s.len() - 1].centroid.max(20.0);
            12.0 * (b / a).log2()
        } else {
            0.0
        }
    };

    // Key and chords.
    let chroma_total: f32 = chroma_all.iter().sum();
    let (key, in_key) = if chroma_total > 0.0 && kind == Kind::Music {
        let (mut k, _) = estimate_key(&chroma_all);
        // Major and its relative minor share notes: the bass decides.
        let rel = if k.mode == "major" {
            (k.tonic + 9) % 12
        } else {
            (k.tonic + 3) % 12
        };
        let tonic_weight = |t: i32| bass_chroma[t as usize] + 0.3 * chroma_all[t as usize];
        if tonic_weight(rel) > tonic_weight(k.tonic) * 1.15 {
            let mode = if k.mode == "major" { "minor" } else { "major" };
            k = super::theory::parse_key(pc_name(rel), mode).expect("key");
        }
        let inside: f32 = (0..12).filter(|p| k.contains(*p)).map(|p| chroma_all[p as usize]).sum();
        (Some(k.name()), inside / chroma_total)
    } else {
        (None, 1.0)
    };
    let seg_s = match (tempo_bpm, hints.bar_beats) {
        (Some(b), Some(bb)) => 60.0 / b * bb,
        (Some(b), None) => 60.0 / b * 4.0,
        _ => 2.0,
    };
    let mut chords = Vec::new();
    let mut seg_feats: Vec<Vec<f32>> = Vec::new();
    if kind == Kind::Music {
        let mut t = 0.0;
        while t < seconds - 0.05 {
            let mut c = [0.0f32; 12];
            let mut feat = vec![0.0f32; 14];
            for s in slices.iter().filter(|s| s.t >= t && s.t < t + seg_s) {
                for i in 0..12 {
                    c[i] += s.chroma[i];
                    feat[i] += s.chroma[i];
                }
                feat[12] += s.hits as f32;
                feat[13] += (s.loud + 60.0).max(0.0) / 10.0;
            }
            chords.push(estimate_chord(&c).map(|x| x.0).unwrap_or_else(|| "-".into()));
            seg_feats.push(feat);
            t += seg_s;
        }
    }
    // Structure: letter per segment group (2 bars), same letter when alike.
    let (structure, sameness) = structure_of(&seg_feats);

    // Loop seam.
    // Loop seam: the bend across the seam against the wave's usual bends
    // nearby (a bright wave bends a lot everywhere; a click only there).
    let seam_jump = if hints.looped && n > 2000 {
        let d2 = |a: f32, b: f32, c: f32| (a - 2.0 * b + c).abs();
        let seam = d2(x[0], x[n - 1], x[n - 2]).max(d2(x[1], x[0], x[n - 1]));
        let w = 960.min(n / 4);
        let mut usual = 0.0f32;
        for i in 2..w {
            usual = usual
                .max(d2(x[i], x[i - 1], x[i - 2]))
                .max(d2(x[n - i], x[n - i - 1], x[n - i - 2]));
        }
        Some(if seam > 0.05 { seam / usual.max(1e-4) } else { 0.0 })
    } else {
        None
    };

    let facts = Facts {
        kind,
        seconds,
        peak_db: db(peak),
        loudness_lufs: lufs,
        loudest_lufs: loudest,
        dynamics_db: dyn_range,
        clipped_samples: clipped,
        clicks_s: click_times,
        dc_offset: dc,
        bands,
        brightness_hz: centroid,
        noisiness,
        roughness,
        tension,
        clashes,
        attack_ms,
        decay_s,
        heard_s,
        pitch_start,
        pitch_end,
        pitch_move: if pitch_move != 0.0 { pitch_move } else { 0.0 },
        tempo_bpm: tempo_bpm.map(|b| (b * 10.0).round() / 10.0),
        tempo_sure,
        onsets_per_s,
        timing_ms: timing,
        key,
        in_key,
        chords,
        structure,
        sameness,
        seam_jump,
    };
    let problems = judge(&facts, hints, peak);
    let scores = score(&facts, &problems);
    let sounds_like = character(&facts, sweep);
    let mood = if kind == Kind::Music { mood_of(&facts) } else { String::new() };
    let timeline = timeline_of(&slices, slice_s, seconds, tempo_bpm, hints.bar_beats);
    let verdict = verdict_of(&facts, &scores, &problems, &sounds_like, &mood);
    Listening {
        verdict,
        sounds_like,
        mood,
        scores,
        problems,
        facts,
        timeline,
        real: None,
    }
}

/// Say again what it sounds like and the verdict, after facts changed.
pub fn refresh(l: &mut Listening) {
    l.sounds_like = character(&l.facts, 0.0);
    if l.facts.kind == Kind::Music {
        l.mood = mood_of(&l.facts);
    }
    l.verdict = verdict_of(&l.facts, &l.scores, &l.problems, &l.sounds_like, &l.mood);
}

/// Fold exact findings (from the source) into a listening: they replace
/// the ears' guesses of the same kind, and scores and verdict follow.
pub fn merge_exact(l: &mut Listening, exact: Vec<Problem>) {
    let kinds: Vec<String> = exact.iter().map(|p| p.kind.clone()).collect();
    l.problems
        .retain(|p| !kinds.contains(&p.kind) && !(p.kind == "clash" && kinds.iter().any(|k| k == "muddy")));
    // The source is exact about harmony: with no clash found there, the
    // ears' clash estimate does not count against it.
    // So it is about how much happens (it counts every note start).
    if !kinds.iter().any(|k| k == "sparse") {
        l.problems.retain(|p| p.kind != "sparse");
    }
    if !kinds.iter().any(|k| k == "clash") {
        l.problems.retain(|p| p.kind != "clash");
        l.facts.tension = l.facts.tension.min(0.15);
    }
    l.problems.extend(exact);
    let rank = |s: &str| match s {
        "bad" => 0,
        "warn" => 1,
        _ => 2,
    };
    l.problems.sort_by_key(|x| rank(&x.severity));
    l.scores = score(&l.facts, &l.problems);
    l.verdict = verdict_of(&l.facts, &l.scores, &l.problems, &l.sounds_like, &l.mood);
}

/// Add one problem found by another check (the realism judge) and
/// update scores and verdict.
pub fn add_problem(l: &mut Listening, p: Problem) {
    l.problems.retain(|x| x.kind != p.kind);
    l.problems.push(p);
    let rank = |s: &str| match s {
        "bad" => 0,
        "warn" => 1,
        _ => 2,
    };
    l.problems.sort_by_key(|x| rank(&x.severity));
    l.scores = score(&l.facts, &l.problems);
    l.verdict = verdict_of(&l.facts, &l.scores, &l.problems, &l.sounds_like, &l.mood);
}

struct SliceInfo {
    t: f32,
    loud: f32,
    notes: Vec<(i32, f32)>,
    chroma: [f32; 12],
    centroid: f32,
    hits: usize,
    energy: f32,
    /// How much the notes heard together clash, 0..1.
    tension: f32,
}

/// How much two notes heard together clash, 0..1, by their distance in
/// semitones (close seconds and minor ninths most; octaves, fifths and
/// thirds hardly) and register (close notes low down blur).
pub fn pair_tension(a: i32, b: i32) -> f32 {
    let d = (a - b).abs();
    let t: f32 = match d {
        0 | 12 | 24 | 36 => 0.0,
        1 => 1.0,
        2 => 0.4,
        6 => 0.5,
        10 => 0.22,
        11 => 0.55,
        13 => 0.7,
        14 => 0.15,
        18 => 0.35,
        23 | 25 => 0.35,
        _ => super::theory::interval_tension(d) * if d > 12 { 0.35 } else { 0.5 },
    };
    let low = a.min(b);
    if low < 45 && d > 0 && d < 7 && d != 5 { t.max(0.45) } else { t }
}

/// Clash of the notes in one moment: the worst pair, weighted by how
/// loud the quieter of the two is (a faint rub matters less).
fn tension_of(notes: &[(i32, f32)]) -> f32 {
    let mut worst = 0.0f32;
    for i in 0..notes.len() {
        for j in i + 1..notes.len() {
            let (a, b) = (notes[i], notes[j]);
            if a.0 < 36 || b.0 < 36 {
                continue;
            }
            worst = worst.max(pair_tension(a.0, b.0) * (a.1 * b.1).sqrt().min(1.0));
        }
    }
    worst
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let d: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na * nb > 0.0 {
        d / (na * nb)
    } else if na == nb {
        1.0
    } else {
        0.0
    }
}

fn structure_of(segs: &[Vec<f32>]) -> (String, f32) {
    if segs.len() < 2 {
        return (String::new(), 0.0);
    }
    // Pair bars into 2-bar phrases when there are many.
    let phrases: Vec<Vec<f32>> = if segs.len() >= 8 {
        segs.chunks(2)
            .map(|c| {
                c.iter()
                    .fold(vec![0.0; 14], |acc, v| acc.iter().zip(v).map(|(a, b)| a + b).collect())
            })
            .collect()
    } else {
        segs.to_vec()
    };
    let mut labels: Vec<usize> = Vec::new();
    let mut reps: Vec<&Vec<f32>> = Vec::new();
    for p in &phrases {
        match reps.iter().position(|r| cosine(r, p) > 0.96) {
            Some(i) => labels.push(i),
            None => {
                reps.push(p);
                labels.push(reps.len() - 1);
            }
        }
    }
    let s = labels
        .iter()
        .map(|l| ((b'A' + (*l as u8).min(25)) as char).to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let same = phrases.windows(2).map(|w| cosine(&w[0], &w[1])).sum::<f32>() / (phrases.len() - 1) as f32;
    (s, same)
}

fn problem(sev: &str, kind: &str, what: String, fix: &str) -> Problem {
    Problem {
        severity: sev.into(),
        kind: kind.into(),
        what,
        fix: fix.into(),
    }
}

/// The problem the clicks at these times make, if any.
pub fn click_problem(clicks_s: &[f32]) -> Option<Problem> {
    if clicks_s.is_empty() {
        return None;
    }
    let list = clicks_s.iter().take(5).map(|t| format!("{t:.2}s")).collect::<Vec<_>>().join(", ");
    Some(problem(
        if clicks_s.len() > 2 { "bad" } else { "warn" },
        "click",
        format!(
            "{} click(s) at {list}: a sudden jump in the wave, heard as a tick or pop",
            clicks_s.len()
        ),
        "give notes a few ms of attack and release (amp 0.003 ... 0.02), avoid hard cuts; for imports, fade in and out",
    ))
}

fn judge(f: &Facts, h: &Hints, peak: f32) -> Vec<Problem> {
    let mut p = Vec::new();
    let music = f.kind == Kind::Music;
    if f.loudness_lufs <= -100.0 {
        p.push(problem(
            "bad",
            "silent",
            "it is silent".into(),
            "check the voices have sources and the parts have notes",
        ));
        return p;
    }
    if f.clipped_samples > 0 {
        p.push(problem(
            "bad",
            "clipping",
            format!("{} samples hit full scale: it distorts (crackles) there", f.clipped_samples),
            "lower gain or the loudest voice's level; Hum's limiter prevents this on rendered sounds",
        ));
    }
    if let Some(c) = click_problem(&f.clicks_s) {
        p.push(c);
    }
    if let Some(j) = f.seam_jump
        && j > 1.5
    {
        p.push(problem(
            "bad",
            "loop_seam",
            format!("the end does not meet the start ({j:.1} times sharper than the wave around it): it clicks every time it loops"),
            "use 'loop' in Hum (tails wrap to the start), or end on silence",
        ));
    }
    if f.dc_offset.abs() > 0.02 {
        p.push(problem(
            "warn",
            "dc_offset",
            format!(
                "the wave is shifted off zero ({:.3}): wastes headroom and clicks at start and stop",
                f.dc_offset
            ),
            "add 'filter hp cut=30' to the voice",
        ));
    }
    // Level.
    // Short effects sound quieter than their meter reading (the ear
    // integrates over about 0.2 s), so they need more level.
    let (lo, hi) = if music {
        (-24.0, -11.0)
    } else if f.seconds < 0.25 {
        (-17.0, -8.0)
    } else {
        (-21.0, -8.0)
    };
    let level = if music { f.loudness_lufs } else { f.loudest_lufs };
    if level < lo {
        p.push(problem(
            "warn",
            "too_quiet",
            format!("quiet: {level:.1} LUFS (aim {}..{})", lo + 6.0, hi - 2.0),
            "raise 'gain' (dB) at the top of the source",
        ));
    } else if level > hi {
        p.push(problem(
            "warn",
            "too_loud",
            format!(
                "loud: {level:.1} LUFS (aim {}..{}); it will sit on top of everything",
                lo + 6.0,
                hi - 2.0
            ),
            "lower 'gain' at the top of the source",
        ));
    }
    if music && f.dynamics_db < 2.0 && f.seconds > 6.0 && peak > 0.5 {
        p.push(problem(
            "note",
            "flat",
            format!("hardly any change in loudness ({:.1} dB): can feel like a wall", f.dynamics_db),
            "give parts different velocities (! accents, ? soft), drop instruments out in some bars, add a quieter section",
        ));
    }
    // Balance (by band energy per octave against the mids).
    let b = |n: &str| f.bands.iter().find(|x| x.name == n).map(|x| x.vs_mid_db).unwrap_or(-60.0);
    let share = |n: &str| f.bands.iter().find(|x| x.name == n).map(|x| x.share).unwrap_or(0.0);
    let high_share: f32 = share("upper-mid") + share("presence") + share("brilliance") + share("air");
    if music && b("low-mid") > 7.0 && share("low-mid") > 18.0 {
        p.push(problem(
            "warn",
            "muddy",
            format!(
                "muddy: 250-500 Hz has {:.0} dB more energy than the mids; notes blur together",
                b("low-mid")
            ),
            "move pads or chords up an octave (oct=), thin them with 'filter hp cut=200', or lower their vol",
        ));
    }
    if music && b("bass") > 12.0 && share("bass") > 55.0 {
        p.push(problem(
            "warn",
            "boomy",
            format!(
                "boomy: the bass is {:.0} dB above the mids; on small speakers the rest gets quiet",
                b("bass")
            ),
            "lower the bass part's vol, or 'eq low=-4' on it",
        ));
    }
    if music && b("bass") < -12.0 && share("bass") < 4.0 {
        p.push(problem(
            "note",
            "thin",
            "thin: little bass, it sounds small".into(),
            "add a bass part (voice = bass or sub) an octave or two below the melody",
        ));
    }
    let low_share = share("sub") + share("bass");
    let above_500 = share("mid") + high_share;
    if !music && low_share > 85.0 && above_500 < 5.0 {
        p.push(problem(
            "bad",
            "muddy",
            format!(
                "all low rumble: {above_500:.0}% of the energy is above 500 Hz, so it is a dull thud, and phone or laptop speakers play almost none of it"
            ),
            "add a layer with bite at 1-5 kHz: a noise crack (noise hp=1000, fast decay) or a distorted mid tone; keep the low body under it",
        ));
    } else if !music && share("low-mid") > 18.0 && low_share + share("low-mid") > 55.0 && share("low-mid") <= 40.0 {
        p.push(problem(
            "warn",
            "muddy",
            format!(
                "muddy: {:.0}% of the energy is below 500 Hz and little bite above; it sounds thick and unclear",
                low_share + share("low-mid")
            ),
            "cut 200-500 Hz on the body ('filter hp cut=300' on the noise layer) and give the crack more level",
        ));
    } else if !music && share("low-mid") > 40.0 {
        p.push(problem(
            if share("low-mid") > 50.0 { "bad" } else { "warn" },
            "muddy",
            format!(
                "muddy: {:.0}% of the energy sits at 250-500 Hz, a boxy, cardboard sound",
                share("low-mid")
            ),
            "move the tone up an octave, or cut 250-500 Hz ('filter hp cut=400' or 'eq mid=-4') and add some top",
        ));
    }
    if high_share > 45.0 || (b("upper-mid") > 4.0 && share("upper-mid") > 15.0) {
        p.push(problem(
            if music && high_share > 60.0 { "bad" } else { "warn" },
            "harsh",
            format!("harsh: {high_share:.0}% of the energy is above 2 kHz (screechy, tiring)"),
            "'filter lp cut=3000' on the brightest voice, use tri or sine instead of square/saw, or lower its level",
        ));
    } else if b("brilliance") > 0.0 && share("brilliance") > 12.0 {
        p.push(problem(
            "warn",
            "hiss",
            "hissy: a lot of energy at 6-12 kHz".into(),
            "lower noise levels or add 'lp=6000' to noise sources",
        ));
    }
    if music && b("presence") < -32.0 && b("brilliance") < -36.0 && f.brightness_hz < 600.0 {
        p.push(problem(
            "note",
            "dull",
            "dull: almost nothing above 4 kHz; sounds muffled".into(),
            "open filters (higher cut), add a hat or shaker part, or use saw/square sources",
        ));
    }
    // Roughness and key.
    if music && (f.tension > 0.3 || f.clashes.len() >= 3) {
        p.push(problem(
            if f.tension > 0.42 { "bad" } else { "warn" },
            "clash",
            format!(
                "notes rub against each other (clash {:.2}); worst moments: {}",
                f.tension,
                f.clashes.iter().take(3).cloned().collect::<Vec<_>>().join("; ")
            ),
            "keep melody notes on chord tones on strong beats, avoid notes a semitone (or a semitone plus an octave) apart; hum_check names each one in the source",
        ));
    }
    if f.roughness > 0.35 && f.noisiness < 0.5 {
        p.push(problem(
            if f.roughness > 0.5 { "bad" } else { "warn" },
            "rough",
            format!("rough: tones beat against each other ({:.2}); sounds sour or grating", f.roughness),
            "avoid notes a semitone apart, low close chords (below C3 keep only roots and fifths), and heavy detune",
        ));
    }
    if music && f.key.is_some() && f.in_key < 0.8 {
        p.push(problem(
            "warn",
            "off_key",
            format!(
                "only {:.0}% of the notes fit {} : it wanders or clashes",
                f.in_key * 100.0,
                f.key.as_deref().unwrap_or("")
            ),
            "set 'key' and keep notes in it; hum_check lists the notes outside",
        ));
    }
    // Rhythm.
    if music
        && let Some(ms) = f.timing_ms
        && ms > 25.0
        && f.tempo_sure > 0.3
        && h.tempo.is_none()
    {
        p.push(problem(
            "warn",
            "unsteady",
            format!("hits land {ms:.0} ms off the beat grid on average: sloppy"),
            "quantise the hits to the tempo",
        ));
    }
    if music && f.onsets_per_s < 1.0 && f.seconds > 6.0 {
        p.push(problem(
            "warn",
            "sparse",
            format!(
                "little happens: {:.1} new sounds a second; it drifts and gets boring",
                f.onsets_per_s
            ),
            "add a moving part (arp, hats or shaker on eighths, a counter-melody), or vary the melody's rhythm",
        ));
    }
    if music && !f.structure.is_empty() {
        let letters: std::collections::BTreeSet<&str> = f.structure.split(' ').collect();
        let phrases = f.structure.split(' ').count();
        if letters.len() == 1 && phrases >= 3 {
            p.push(problem(
                "warn",
                "repetitive",
                format!("every phrase sounds the same ({}): it gets boring fast", f.structure),
                "add a second section (a B part) with other chords or a new melody, or vary the drums",
            ));
        }
        let distinct_chords: std::collections::BTreeSet<&String> = f.chords.iter().filter(|c| *c != "-").collect();
        if distinct_chords.len() <= 1 && f.chords.len() >= 4 && f.in_key > 0.0 {
            p.push(problem(
                "note",
                "static",
                "the harmony never moves (one chord throughout)".into(),
                "change chords every bar or two, e.g. {Am} {F} {C} {G}",
            ));
        }
    }
    if !music && f.decay_s > 3.0 && f.seconds < 20.0 && f.attack_ms < 50.0 {
        p.push(problem(
            "note",
            "long_tail",
            format!("rings for {:.1} s: repeated plays will pile up", f.decay_s),
            "shorten amp decay/release or reverb",
        ));
    }
    let rank = |s: &str| match s {
        "bad" => 0,
        "warn" => 1,
        _ => 2,
    };
    p.sort_by_key(|x| rank(&x.severity));
    p
}

fn score(f: &Facts, p: &[Problem]) -> Scores {
    let cost = |kinds: &[&str]| -> f32 {
        p.iter()
            .filter(|x| kinds.contains(&x.kind.as_str()))
            .map(|x| match x.severity.as_str() {
                "bad" => 4.0,
                "warn" => 2.0,
                _ => 1.0,
            })
            .sum()
    };
    let clean = (10.0 - cost(&["clipping", "click", "loop_seam", "dc_offset", "too_quiet", "too_loud", "silent"])).max(0.0);
    let balance = (10.0 - cost(&["muddy", "boomy", "thin", "harsh", "hiss", "dull", "masking", "buried", "shrill"])).max(0.0);
    let tension = if f.kind == Kind::Music { f.tension } else { 0.0 };
    let harmony = (10.5 - cost(&["rough", "off_key", "clash"]) - (tension * 8.0).min(3.0) - (f.roughness * 4.0).min(2.0)).clamp(0.0, 10.0);
    let music = f.kind == Kind::Music;
    let rhythm = if music {
        let base = 4.0 + 6.0 * f.tempo_sure.clamp(0.0, 1.0);
        (base - cost(&["unsteady"])).clamp(0.0, 10.0)
    } else {
        10.0
    };
    let interest = if music {
        let letters = f.structure.split(' ').collect::<std::collections::BTreeSet<_>>().len() as f32;
        let chords = f
            .chords
            .iter()
            .filter(|c| *c != "-")
            .collect::<std::collections::BTreeSet<_>>()
            .len() as f32;
        let dynamics = (f.dynamics_db / 3.0).min(2.0);
        (3.0 + letters.min(3.0) + (chords / 2.0).min(2.0) + dynamics
            - cost(&[
                "repetitive",
                "static",
                "flat",
                "mechanical",
                "seam_chord",
                "unfinished",
                "sparse",
                "same_rhythm",
            ])
            // Boring (little happens, one rhythm over and over) weighs double.
            - cost(&["sparse", "same_rhythm"]))
        .clamp(0.0, 10.0)
    } else {
        (10.0
            - 3.0
                * cost(&[
                    "plain",
                    "static",
                    "smeared",
                    "unsettled",
                    "warble",
                    "sag",
                    "boing",
                    "thin_hit",
                    "chirp",
                ]))
        .clamp(0.0, 10.0)
    };
    let w = if music {
        [0.25, 0.2, 0.25, 0.15, 0.15]
    } else {
        [0.3, 0.3, 0.15, 0.0, 0.25]
    };
    let mut overall: f32 = clean * w[0] + balance * w[1] + harmony * w[2] + rhythm * w[3] + interest * w[4];
    // Boomy and muddy are one complaint (too much low end): count it once.
    let low_twice =
        p.iter().any(|x| x.kind == "boomy" && x.severity == "warn") && p.iter().any(|x| x.kind == "muddy" && x.severity == "warn");
    let warns = p.iter().filter(|x| x.severity == "warn").count() - usize::from(low_twice);
    // Muddiness spoils an effect more than anything else (it was what a
    // listener disliked most): it counts twice.
    let muddy_fx = !music && p.iter().any(|x| x.kind == "muddy" && x.severity == "warn");
    overall -= 0.7 * (warns + 2 * usize::from(muddy_fx)) as f32;
    overall -= 0.25 * p.iter().filter(|x| x.severity == "note").count() as f32;
    if p.iter().any(|x| x.severity == "bad") {
        overall = overall.min(5.5);
    }
    let overall = overall.max(0.0);
    let r = |v: f32| (v * 10.0).round() / 10.0;
    Scores {
        clean: r(clean),
        balance: r(balance),
        harmony: r(harmony),
        rhythm: r(rhythm),
        interest: r(interest),
        overall: r(overall),
    }
}

fn character(f: &Facts, sweep: f32) -> String {
    let len = if f.seconds < 0.15 {
        "very short"
    } else if f.seconds < 0.5 {
        "short"
    } else if f.seconds < 2.0 {
        "medium"
    } else {
        "long"
    };
    let bright = if f.brightness_hz < 400.0 {
        "deep"
    } else if f.brightness_hz < 1200.0 {
        "warm"
    } else if f.brightness_hz < 3000.0 {
        "bright"
    } else {
        "piercing"
    };
    let body = if f.noisiness > 0.45 {
        "noisy"
    } else if f.noisiness > 0.2 {
        "part tone, part noise"
    } else {
        "tonal"
    };
    let attack = if f.attack_ms <= 15.0 {
        "hits at once"
    } else if f.attack_ms < 120.0 {
        "starts quickly"
    } else {
        "swells in"
    };
    let tail = if f.decay_s < 0.15 {
        "stops dead"
    } else if f.decay_s < 0.6 {
        "dies away fast"
    } else if f.decay_s < 2.0 {
        "fades over a second or so"
    } else {
        "rings on"
    };
    let moves = if f.pitch_move.abs() >= 2.0 {
        format!(
            "{} {} semitones ({} to {})",
            if f.pitch_move > 0.0 { "rises" } else { "falls" },
            f.pitch_move.abs() as i32,
            f.pitch_start.as_deref().unwrap_or("?"),
            f.pitch_end.as_deref().unwrap_or("?")
        )
    } else if f.pitch_start.is_some() && f.noisiness < 0.45 {
        format!("holds near {}", f.pitch_start.as_deref().unwrap_or("?"))
    } else if sweep.abs() > 7.0 {
        (if sweep > 0.0 { "sweeps upward" } else { "sweeps downward" }).to_string()
    } else {
        "no clear pitch".to_string()
    };
    if f.kind == Kind::Music {
        let speed = match f.tempo_bpm {
            Some(b) if b < 80.0 => "slow",
            Some(b) if b < 115.0 => "medium-tempo",
            Some(_) => "fast",
            None => "free-time",
        };
        let key = f.key.as_deref().unwrap_or("no clear key");
        let tempo = f.tempo_bpm.map(|b| format!(" at {b:.0} bpm")).unwrap_or_default();
        return format!(
            "{len} {speed} {bright} music in {key}{tempo}, {:.1} hits a second; chords {}",
            f.onsets_per_s,
            summarize_chords(&f.chords)
        );
    }
    let like = guess(f, sweep);
    format!("a {len} {bright} {body} sound that {attack}, {moves} and {tail}{like}")
}

fn summarize_chords(c: &[String]) -> String {
    let mut out: Vec<&str> = Vec::new();
    for x in c {
        if out.last() != Some(&x.as_str()) {
            out.push(x);
        }
        if out.len() >= 12 {
            out.push("...");
            break;
        }
    }
    out.join(" ")
}

fn guess(f: &Facts, sweep: f32) -> String {
    let tonal = f.noisiness < 0.35;
    let g = if tonal && f.seconds < 0.25 && f.pitch_move.abs() < 2.0 {
        "a UI blip or beep"
    } else if tonal && f.pitch_move >= 4.0 && f.seconds < 1.2 {
        "a pickup, jump or power-up"
    } else if tonal && f.pitch_move <= -4.0 && f.seconds < 1.2 {
        "a laser, a fall or a 'lose'"
    } else if tonal && f.decay_s > 1.0 && f.brightness_hz > 800.0 {
        "a bell or chime"
    } else if !tonal && f.brightness_hz < 700.0 && f.seconds > 0.6 {
        "an explosion, thunder or rumble"
    } else if !tonal && f.attack_ms > 80.0 && sweep.abs() > 3.0 {
        "a whoosh or swing"
    } else if !tonal && f.seconds < 0.4 && f.brightness_hz > 3000.0 {
        "a hi-hat, tick or scrape"
    } else if !tonal && f.seconds < 0.5 {
        "a hit, step or impact"
    } else if f.noisiness > 0.2 && f.seconds < 0.6 {
        "a drum or a punch"
    } else {
        ""
    };
    if g.is_empty() {
        String::new()
    } else {
        format!("; it could pass for {g}")
    }
}

fn mood_of(f: &Facts) -> String {
    let minor = f.key.as_deref().is_some_and(|k| {
        [
            "minor",
            "phrygian",
            "locrian",
            "dorian",
            "minor_pentatonic",
            "blues",
            "harmonic_minor",
        ]
        .iter()
        .any(|m| k.ends_with(m))
    });
    let bpm = f.tempo_bpm.unwrap_or(100.0);
    let arousal =
        ((bpm - 100.0) / 40.0) + (f.onsets_per_s - 3.0) / 4.0 + (f.loudness_lufs + 16.0) / 8.0 + (f.brightness_hz - 1500.0) / 2000.0;
    let valence = if minor { -1.0 } else { 1.0 } + (f.brightness_hz - 1200.0) / 2500.0 - f.roughness * 3.0;
    let words = match (arousal > 0.4, arousal < -0.6, valence > 0.0) {
        (true, _, true) => "energetic and bright: happy, triumphant, playful",
        (true, _, false) => "driving and dark: tense, urgent, aggressive",
        (_, true, true) => "calm and warm: peaceful, gentle, cosy",
        (_, true, false) => "slow and dark: sad, lonely, eerie",
        (false, false, true) => "light and steady: cheerful, curious, easy-going",
        (false, false, false) => "moody and steady: mysterious, wistful, uneasy",
    };
    format!("{words} (energy {arousal:+.1}, brightness of mood {valence:+.1})")
}

fn meter(l: f32) -> String {
    // -40 LUFS empty, -10 full, 8 cells.
    let cells = (((l + 40.0) / 30.0) * 8.0).clamp(0.0, 8.0).round() as usize;
    format!("{}{}", "#".repeat(cells), ".".repeat(8 - cells))
}

fn timeline_of(slices: &[SliceInfo], slice_s: f32, seconds: f32, bpm: Option<f32>, bar_beats: Option<f32>) -> Vec<String> {
    // At most 48 lines: merge slices if there are more.
    let group = slices.len().div_ceil(48).max(1);
    let mut out = Vec::new();
    for g in slices.chunks(group) {
        let t = g[0].t;
        if t >= seconds {
            break;
        }
        let loud = g.iter().map(|s| s.loud).fold(-120.0, f32::max);
        let mut notes: Vec<(i32, f32)> = Vec::new();
        for s in g {
            for (m, w) in &s.notes {
                match notes.iter_mut().find(|n| n.0 == *m) {
                    Some(n) => n.1 += w,
                    None => notes.push((*m, *w)),
                }
            }
        }
        notes.sort_by(|a, b| b.1.total_cmp(&a.1));
        notes.truncate(4);
        notes.sort_by_key(|n| n.0);
        let mut chroma = [0.0f32; 12];
        for s in g {
            for i in 0..12 {
                chroma[i] += s.chroma[i];
            }
        }
        let chord = if notes.len() >= 2 {
            estimate_chord(&chroma).map(|c| c.0)
        } else {
            None
        };
        let cen = g.iter().map(|s| s.centroid).sum::<f32>() / g.len() as f32;
        let hits: usize = g.iter().map(|s| s.hits).sum();
        let pos = match (bpm, bar_beats) {
            (Some(b), bb) => {
                let beat = t / (60.0 / b);
                let bb = bb.unwrap_or(4.0);
                format!(" bar {} beat {:.1}", (beat / bb) as u32 + 1, beat % bb + 1.0)
            }
            _ => String::new(),
        };
        let notes_s = if notes.is_empty() {
            "-".to_string()
        } else {
            notes.iter().map(|n| note_name(n.0)).collect::<Vec<_>>().join(" ")
        };
        let mut line = format!("{t:5.2}s{pos} {} {:>5.1} LUFS  {notes_s}", meter(loud), loud.max(-99.0));
        if let Some(c) = chord {
            line += &format!(" ({c})");
        }
        line += &format!("  {:.1}k", cen / 1000.0);
        if hits > 0 {
            line += &format!("  hits {hits}");
        }
        out.push(line);
    }
    let _ = slice_s;
    out
}

fn verdict_of(f: &Facts, s: &Scores, p: &[Problem], like: &str, mood: &str) -> String {
    // Bands tuned to a person's good / okay / bad ratings.
    let quality = if s.overall >= 8.0 {
        "Sounds good"
    } else if s.overall >= 6.0 {
        "Sounds okay"
    } else {
        "Sounds bad"
    };
    let mut v = format!("{quality} ({:.1}/10). I hear {like}.", s.overall);
    if !mood.is_empty() {
        v += &format!(" Mood: {}.", mood.split(" (").next().unwrap_or(mood));
    }
    match p.first() {
        Some(x) if x.severity != "note" => v += &format!(" Biggest problem: {} Fix: {}.", x.what, x.fix),
        Some(x) => v += &format!(" Could be better: {}", x.what),
        None => v += " Nothing wrong found.",
    }
    let _ = (pc_name(0), hz_midi(440.0), f);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: &[f32], secs: f32, amp: f32) -> Vec<f32> {
        let n = (secs * SR) as usize;
        let fade = (0.01 * SR) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let env = (i.min(n - 1 - i) as f32 / fade as f32).min(1.0);
                hz.iter().map(|f| (std::f32::consts::TAU * f * t).sin()).sum::<f32>() * amp * env / hz.len() as f32
            })
            .collect()
    }

    #[test]
    fn hears_the_notes_of_a_chord() {
        let x = tone(&[261.63, 329.63, 392.0], 1.0, 0.6);
        let l = listen(&x, &Hints::default());
        let line = l.timeline.iter().find(|l| l.contains("C4")).expect("C4 heard");
        assert!(line.contains("E4") && line.contains("G4"), "{line}");
        assert!(line.contains("(C)"), "{line}");
    }

    #[test]
    fn a_semitone_clash_is_rougher_than_a_fifth() {
        let fifth = listen(&tone(&[220.0, 330.0], 1.0, 0.6), &Hints::default());
        let clash = listen(&tone(&[220.0, 233.08], 1.0, 0.6), &Hints::default());
        assert!(
            clash.facts.roughness > fifth.facts.roughness * 3.0,
            "{} vs {}",
            clash.facts.roughness,
            fifth.facts.roughness
        );
    }

    #[test]
    fn hard_cuts_are_clicks_and_clipping_is_found() {
        let mut x = tone(&[440.0], 0.5, 0.5);
        x[12000] += 0.6;
        let l = listen(&x, &Hints::default());
        assert!(l.problems.iter().any(|p| p.kind == "click"), "{:?}", l.problems);
        let loud: Vec<f32> = tone(&[440.0], 0.5, 3.0).iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        let l = listen(&loud, &Hints::default());
        assert!(l.problems.iter().any(|p| p.kind == "clipping"));
    }

    #[test]
    fn loudness_of_a_full_scale_sine_is_about_minus_three() {
        let x: Vec<f32> = (0..(SR as usize * 2))
            .map(|i| (std::f32::consts::TAU * 997.0 * i as f32 / SR).sin())
            .collect();
        let (_, l) = loudness(&x, false);
        assert!((l - -3.01).abs() < 0.2, "{l}");
    }
}
