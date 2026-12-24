//! Does a sound sound synthesized rather than recorded?
//!
//! The realism judge ([`super::real`]) passed old synthesized punches,
//! kicks and falls at 80-95% match: their ringing and body were in the
//! real range, yet they still sounded made. This detector was trained to
//! tell real recordings (2,285 events from 74 CC0 / CC-BY packs) from
//! synthesized sounds (1,780: Hum renders, the engine's sfx presets and
//! built-in synthesized sounds) on 13 measures that give synthesis away
//! (smooth, straight spectra; noise that never changes; an exactly
//! exponential decay; one pure gliding sine under the hit; exact
//! periodicity; no texture in the first 50 ms) plus the 11 realism
//! measures. Its model is 300 small gradient-boosted trees
//! (`synth_trees.bin`, `synth_model.tsv`).
//!
//! It is the DSP half of the Python judge in the project's
//! hum-library/judge folder (`synth.py`, `judge2.py`), which also runs a
//! YAMNet half the engine does not have; the measures here are the same
//! code, checked against it. Held out (whole packs and sources), it
//! passes 92% of real recordings and flags 85% of synthesized sounds and
//! all 19 old battle hits. Every measure looks only below 7.5 kHz, so a
//! file's codec cannot give it away. Judge sounds dry and alone: inside
//! a mix the measures mean nothing.

use schemars::JsonSchema;
use serde::Serialize;

const SR: f64 = 32000.0;
const FMAX: f64 = 7500.0;
const MODEL: &str = include_str!("synth_model.tsv");
const TREES: &[u8] = include_bytes!("synth_trees.bin");

/// The 13 synthesis measures of one sound (its loudest event).
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct SynthMeasures {
    pub spec_fixed: f32,
    pub spec_line: f32,
    pub slope_max: f32,
    pub noise_still: f32,
    pub comod: f32,
    pub env_resid: f32,
    pub band_decay_sd: f32,
    pub band_env_corr: f32,
    pub sub_pure: f32,
    pub sub_glide: f32,
    pub periodic: f32,
    pub early_kurt: f32,
    pub early_rough: f32,
}

impl SynthMeasures {
    pub fn get(&self, name: &str) -> Option<f32> {
        Some(match name {
            "spec_fixed" => self.spec_fixed,
            "spec_line" => self.spec_line,
            "slope_max" => self.slope_max,
            "noise_still" => self.noise_still,
            "comod" => self.comod,
            "env_resid" => self.env_resid,
            "band_decay_sd" => self.band_decay_sd,
            "band_env_corr" => self.band_env_corr,
            "sub_pure" => self.sub_pure,
            "sub_glide" => self.sub_glide,
            "periodic" => self.periodic,
            "early_kurt" => self.early_kurt,
            "early_rough" => self.early_rough,
            _ => return None,
        })
    }
}

/// What a measure means, and which way synthesized sounds lean.
pub fn about(m: &str) -> &'static str {
    match m {
        "spec_fixed" => "fixed fine structure in the spectrum (resonances, room); synthesized: low, a smooth envelope",
        "spec_line" => "how far the 1-7 kHz spectrum is from a straight line; synthesized: low, ideal filter slopes",
        "slope_max" => "steepest fall of the spectrum, dB/octave; synthesized: high, steep filters",
        "noise_still" => "how much the noise jitters in time over random noise; synthesized: low, stationary noise",
        "comod" => "how the bands jitter together (crackle, grit, debris); synthesized: low",
        "env_resid" => "dB off an exactly exponential decay; synthesized: low",
        "band_decay_sd" => "spread of the decay rate over octave bands; synthesized: low, one envelope for all",
        "band_env_corr" => "how alike the octave bands' envelopes are; synthesized: high",
        "sub_pure" => "share of the 20-300 Hz energy in one line (first 150 ms); synthesized: high, a sine sub",
        "sub_glide" => "a clean pitch glide of that line; synthesized: high",
        "periodic" => "how exactly the waveform repeats (2-20 ms); synthesized: high",
        "early_kurt" => "spikiness of the first 50 ms above 1 kHz (3 = plain noise); synthesized: low",
        "early_rough" => "how ragged the first 50 ms envelope is (dB); synthesized: low",
        _ => "",
    }
}

// ---- helpers (numpy / scipy behaviour) ------------------------------------

fn db(x: f64) -> f64 {
    10.0 * x.max(1e-20).log10()
}

fn argmax(v: &[f64]) -> usize {
    let mut b = 0;
    for i in 1..v.len() {
        if v[i] > v[b] {
            b = i;
        }
    }
    b
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.iter().sum::<f64>() / v.len() as f64
}

fn std(v: &[f64]) -> f64 {
    let m = mean(v);
    (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64).sqrt()
}

/// numpy's percentile (linear).
fn percentile(v: &[f64], q: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let pos = q / 100.0 * (s.len() - 1) as f64;
    let i = pos.floor() as usize;
    let f = pos - i as f64;
    if i + 1 < s.len() { s[i] + f * (s[i + 1] - s[i]) } else { s[i] }
}

fn median(v: &[f64]) -> f64 {
    percentile(v, 50.0)
}

/// scipy.ndimage.uniform_filter1d: a moving mean of `size` from
/// i - size/2, ends `reflect`ed (d c b a | a b c d) or held (`nearest`).
fn uniform(x: &[f64], size: usize, nearest: bool) -> Vec<f64> {
    let n = x.len() as isize;
    if n == 0 {
        return Vec::new();
    }
    let at = |i: isize| -> f64 {
        let mut i = i;
        if nearest {
            return x[i.clamp(0, n - 1) as usize];
        }
        // reflect, repeated for windows longer than the signal
        loop {
            if i < 0 {
                i = -i - 1;
            } else if i >= n {
                i = 2 * n - i - 1;
            } else {
                return x[i as usize];
            }
        }
    };
    let h = (size / 2) as isize;
    let mut acc: f64 = (-h..-h + size as isize).map(at).sum();
    let mut out = Vec::with_capacity(x.len());
    for i in 0..n {
        out.push(acc / size as f64);
        acc += at(i - h + size as isize) - at(i - h);
    }
    out
}

/// Least-squares polynomial of degree 1 or 2; returns the residuals.
fn fit_resid(t: &[f64], y: &[f64], deg: usize) -> Vec<f64> {
    let n = t.len() as f64;
    let tm = t.iter().sum::<f64>() / n;
    let u: Vec<f64> = t.iter().map(|v| v - tm).collect();
    let ym = y.iter().sum::<f64>() / n;
    if deg == 1 {
        let suu: f64 = u.iter().map(|v| v * v).sum();
        let suy: f64 = u.iter().zip(y).map(|(a, b)| a * (b - ym)).sum();
        let b = if suu > 0.0 { suy / suu } else { 0.0 };
        return u.iter().zip(y).map(|(a, v)| v - ym - b * a).collect();
    }
    // degree 2 on centred t: normal equations, 3x3
    let s = |p: i32| u.iter().map(|v| v.powi(p)).sum::<f64>();
    let sy = |p: i32| u.iter().zip(y).map(|(a, v)| a.powi(p) * v).sum::<f64>();
    let m = [[n, s(1), s(2)], [s(1), s(2), s(3)], [s(2), s(3), s(4)]];
    let r = [sy(0), sy(1), sy(2)];
    let c = solve3(m, r);
    u.iter().zip(y).map(|(a, v)| v - (c[0] + c[1] * a + c[2] * a * a)).collect()
}

fn slope(t: &[f64], y: &[f64]) -> f64 {
    let n = t.len() as f64;
    let tm = t.iter().sum::<f64>() / n;
    let ym = y.iter().sum::<f64>() / n;
    let suu: f64 = t.iter().map(|v| (v - tm) * (v - tm)).sum();
    let suy: f64 = t.iter().zip(y).map(|(a, b)| (a - tm) * (b - ym)).sum();
    if suu > 0.0 { suy / suu } else { 0.0 }
}

fn solve3(mut m: [[f64; 3]; 3], mut r: [f64; 3]) -> [f64; 3] {
    for c in 0..3 {
        let p = (c..3).max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs())).unwrap_or(c);
        m.swap(c, p);
        r.swap(c, p);
        if m[c][c].abs() < 1e-300 {
            return [0.0; 3];
        }
        for k in c + 1..3 {
            let f = m[k][c] / m[c][c];
            for j in c..3 {
                m[k][j] -= f * m[c][j];
            }
            r[k] -= f * r[c];
        }
    }
    let mut x = [0.0; 3];
    for c in (0..3).rev() {
        let s: f64 = (c + 1..3).map(|j| m[c][j] * x[j]).sum();
        x[c] = (r[c] - s) / m[c][c];
    }
    x
}

fn corr(u: &[f64], v: &[f64]) -> f64 {
    let (mu, mv) = (mean(u), mean(v));
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    for (x, y) in u.iter().zip(v) {
        a += (x - mu) * (y - mv);
        b += (x - mu) * (x - mu);
        c += (y - mv) * (y - mv);
    }
    a / (b * c).sqrt()
}

/// In-place complex FFT in f64 (radix 2).
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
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
        let half = len / 2;
        let tw: Vec<(f64, f64)> = (0..half)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / len as f64;
                (a.cos(), a.sin())
            })
            .collect();
        for start in (0..n).step_by(len) {
            for (k, &(cr, ci)) in tw.iter().enumerate() {
                let a = start + k;
                let b = a + half;
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

fn hanning(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos())
        .collect()
}

/// Power STFT (Hann, no padding between frames): frames x bins, and the
/// bin frequencies.
fn stft(x: &[f64], n: usize, hop: usize) -> (Vec<Vec<f64>>, Vec<f64>) {
    let mut xp = x.to_vec();
    if xp.len() < n {
        xp.resize(n, 0.0);
    }
    let win = hanning(n);
    let nfr = 1 + (xp.len() - n) / hop;
    let rows = (0..nfr)
        .map(|r| {
            let mut re: Vec<f64> = (0..n).map(|i| xp[r * hop + i] * win[i]).collect();
            let mut im = vec![0.0; n];
            fft(&mut re, &mut im);
            (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
        })
        .collect();
    let f = (0..=n / 2).map(|k| k as f64 * SR / n as f64).collect();
    (rows, f)
}

fn oct_bands(lo: f64, hi: f64, per_oct: f64) -> Vec<f64> {
    let n = ((hi / lo).log2() * per_oct).floor() as i32;
    (0..=n).map(|k| lo * 2f64.powf(k as f64 / per_oct)).collect()
}

/// scipy butter(4, [1000, 7500], 'band', fs=32000, output='sos').
const SOS: [[f64; 6]; 4] = [
    [
        0.04892029195292026,
        0.09784058390584052,
        0.04892029195292026,
        1.0,
        -0.3189471604502245,
        0.09343406423285991,
    ],
    [1.0, 2.0, 1.0, 1.0, -0.18279529600487968, 0.5256856855586645],
    [1.0, -2.0, 1.0, 1.0, -1.6108820319479065, 0.6583909187803569],
    [1.0, -2.0, 1.0, 1.0, -1.8446970328308347, 0.8824834594454815],
];

fn sosfilt(x: &[f64]) -> Vec<f64> {
    let mut y = x.to_vec();
    for s in SOS {
        let (mut z1, mut z2) = (0.0, 0.0);
        for v in y.iter_mut() {
            let xi = *v;
            let yi = s[0] * xi + z1;
            z1 = s[1] * xi - s[4] * yi + z2;
            z2 = s[2] * xi - s[5] * yi;
            *v = yi;
        }
    }
    y
}

// ---- the measures (same code as hum-library/judge/synth.py) -------------

/// The synthesis measures of an event (mono, 32 kHz) whose peak is at
/// sample `pk`.
pub fn measure_event(seg: &[f64], pk: usize) -> SynthMeasures {
    let mut x = seg.to_vec();
    if x.len() < 2048 {
        x.resize(2048, 0.0);
    }
    let top = x.iter().fold(0.0f64, |a, v| a.max(v.abs())) + 1e-12;
    for v in x.iter_mut() {
        *v /= top;
    }
    let mut out = SynthMeasures::default();
    let f32_ = |v: f64| v as f32;

    // --- averaged spectrum: fixed structure and slopes
    let (p, f) = stft(&x, 1024, 256);
    let w: Vec<f64> = p.iter().map(|r| r.iter().sum::<f64>()).collect();
    let ws = w.iter().sum::<f64>() + 1e-20;
    let w: Vec<f64> = w.iter().map(|v| v / ws).collect();
    let keff = 1.0 / w.iter().map(|v| v * v).sum::<f64>().max(1e-9);
    let nb = f.len();
    let avg: Vec<f64> = (0..nb).map(|k| p.iter().zip(&w).map(|(r, wi)| r[k] * wi).sum()).collect();
    let l: Vec<f64> = (0..nb).filter(|&k| f[k] > 300.0 && f[k] < FMAX).map(|k| db(avg[k])).collect();
    let sm = uniform(&l, 9, true);
    let d: Vec<f64> = l.iter().zip(&sm).map(|(a, b)| a - b).collect();
    out.spec_fixed = f32_(std(&d) / (5.57 / keff.sqrt() + 0.3));

    let edges = oct_bands(250.0, FMAX, 6.0);
    let (mut lv, mut fc) = (Vec::new(), Vec::new());
    for e in edges.windows(2) {
        let m: Vec<f64> = (0..nb).filter(|&k| f[k] >= e[0] && f[k] < e[1]).map(|k| avg[k]).collect();
        if !m.is_empty() {
            lv.push(db(mean(&m)));
            fc.push((e[0] * e[1]).sqrt().log2());
        }
    }
    let hi: Vec<usize> = (0..fc.len()).filter(|&i| fc[i] >= 1000f64.log2()).collect();
    if hi.len() >= 4 {
        let t: Vec<f64> = hi.iter().map(|&i| fc[i]).collect();
        let y: Vec<f64> = hi.iter().map(|&i| lv[i]).collect();
        out.spec_line = f32_(std(&fit_resid(&t, &y, 1)));
    }
    if lv.len() >= 2 {
        let topl = lv.iter().cloned().fold(f64::MIN, f64::max);
        let mut worst: Option<f64> = None;
        for i in 0..lv.len() - 1 {
            if lv[i] > topl - 50.0 || lv[i + 1] > topl - 50.0 {
                let s = (lv[i + 1] - lv[i]) * 6.0;
                worst = Some(worst.map_or(s, |w: f64| w.min(s)));
            }
        }
        out.slope_max = f32_(worst.map_or(0.0, |w| -w));
    }

    // --- band energies in time: jitter, comodulation, decay
    let hop = 160usize;
    let (pt, ft) = stft(&x, 512, hop);
    let bands = oct_bands(125.0, 8000.0, 1.0);
    let mut e = Vec::new();
    let mut dof = Vec::new();
    for b in bands.windows(2) {
        let ks: Vec<usize> = (0..ft.len()).filter(|&k| ft[k] >= b[0] && ft[k] < b[1].min(FMAX)).collect();
        e.push(
            pt.iter()
                .map(|r| ks.iter().map(|&k| r[k]).sum::<f64>() + 1e-20)
                .collect::<Vec<f64>>(),
        );
        dof.push((2.0 * ks.len() as f64 * 0.6).max(2.0));
    }
    let edb: Vec<Vec<f64>> = e.iter().map(|r| r.iter().map(|&v| db(v)).collect()).collect();
    let tot = edb.iter().flatten().cloned().fold(f64::MIN, f64::max);
    let active: Vec<Vec<bool>> = edb.iter().map(|r| r.iter().map(|&v| v > tot - 35.0).collect()).collect();
    let res: Vec<Vec<f64>> = edb
        .iter()
        .map(|r| {
            let s = uniform(r, 9, true);
            r.iter().zip(&s).map(|(a, b)| a - b).collect()
        })
        .collect();
    let pick = |i: usize, a: &[bool]| -> Vec<f64> { (0..a.len()).filter(|&t| a[t]).map(|t| res[i][t]).collect() };
    let (mut ratios, mut keep) = (Vec::new(), Vec::new());
    for i in 0..e.len() {
        if active[i].iter().filter(|&&b| b).count() >= 8 {
            let exp_sd = 4.34 * (2.0 / dof[i]).sqrt() * 2.0 / (dof[i].sqrt() + 1.0).sqrt();
            ratios.push(std(&pick(i, &active[i])) / (exp_sd + 0.2));
            keep.push(i);
        }
    }
    out.noise_still = if ratios.is_empty() { 0.0 } else { f32_(median(&ratios)) };
    let mut cs = Vec::new();
    for ii in 0..keep.len() {
        for jj in ii + 1..keep.len() {
            let (i, j) = (keep[ii], keep[jj]);
            let a: Vec<bool> = active[i].iter().zip(&active[j]).map(|(p, q)| *p && *q).collect();
            if a.iter().filter(|&&b| b).count() >= 8 {
                let (u, v) = (pick(i, &a), pick(j, &a));
                if std(&u) > 1e-6 && std(&v) > 1e-6 {
                    cs.push(corr(&u, &v));
                }
            }
        }
    }
    out.comod = if cs.is_empty() { 0.0 } else { f32_(mean(&cs)) };

    // whole envelope after the peak: residual from 2 straight lines in dB
    let sq: Vec<f64> = x.iter().map(|v| v * v).collect();
    let env: Vec<f64> = uniform(&sq, hop, false).iter().step_by(hop).map(|&v| db(v + 1e-20)).collect();
    let pe = argmax(&env);
    let mut tail = env[pe..].to_vec();
    if let Some(s) = tail.iter().position(|&v| v < tail[0] - 45.0) {
        tail.truncate(s);
    }
    if tail.len() >= 8 {
        let t: Vec<f64> = (0..tail.len()).map(|i| i as f64).collect();
        let mut best = f64::INFINITY;
        let step = (tail.len() / 20).max(1);
        let mut k = 2;
        while k < tail.len() - 2 {
            let r: f64 = fit_resid(&t[..k], &tail[..k], 1).iter().map(|v| v * v).sum::<f64>()
                + fit_resid(&t[k..], &tail[k..], 1).iter().map(|v| v * v).sum::<f64>();
            best = best.min(r);
            k += step;
        }
        out.env_resid = f32_((best / tail.len() as f64).sqrt());
    }

    // per-band decay rate (dB/s) after each band's own peak
    let (mut rates, mut envs) = (Vec::new(), Vec::new());
    for r in &edb {
        let eb = uniform(r, 3, false);
        let pi = argmax(&eb);
        if eb[pi] < tot - 30.0 {
            continue;
        }
        let s = &eb[pi..];
        let n = s.iter().position(|&v| v < s[0] - 25.0).unwrap_or(s.len());
        if n >= 4 {
            let tt: Vec<f64> = (0..n).map(|i| i as f64 * hop as f64 / SR).collect();
            rates.push(-slope(&tt, &s[..n]));
        }
        envs.push(eb);
    }
    if rates.len() >= 3 {
        let l: Vec<f64> = rates.iter().map(|r: &f64| r.max(1.0).ln()).collect();
        out.band_decay_sd = f32_(std(&l));
    }
    out.band_env_corr = 1.0;
    if envs.len() >= 3 {
        let m: Vec<Vec<f64>> = envs
            .iter()
            .map(|r| {
                let r = &r[pe.min(r.len())..];
                let mx = r.iter().cloned().fold(f64::MIN, f64::max);
                r.iter().map(|&v| v.max(mx - 40.0)).collect()
            })
            .collect();
        if m[0].len() >= 6 {
            let mut c = Vec::new();
            for i in 0..m.len() {
                for j in i + 1..m.len() {
                    let v = corr(&m[i], &m[j]);
                    if v.is_finite() {
                        c.push(v);
                    }
                }
            }
            out.band_env_corr = if c.is_empty() { f32::NAN } else { f32_(mean(&c)) };
        }
    }

    // --- sub: one pure line, gliding
    let early = &x[..x.len().min((0.15 * SR) as usize)];
    let (ps, fs) = stft(early, 4096, 320);
    let sub: Vec<usize> = (0..fs.len()).filter(|&k| fs[k] > 20.0 && fs[k] < 300.0).collect();
    let (mut purs, mut wts) = (Vec::new(), Vec::new());
    for row in &ps {
        let s: Vec<f64> = sub.iter().map(|&k| row[k]).collect();
        let ssum: f64 = s.iter().sum();
        if ssum < 1e-9 {
            continue;
        }
        let k = argmax(&s);
        let pk_e: f64 = s[k.saturating_sub(2)..(k + 3).min(s.len())].iter().sum();
        purs.push(pk_e / ssum);
        wts.push(ssum);
    }
    if !purs.is_empty() {
        let wsum: f64 = wts.iter().sum();
        let pure: f64 = purs.iter().zip(&wts).map(|(p, w)| p * w / wsum).sum();
        let low: f64 = ps.iter().map(|r| sub.iter().map(|&k| r[k]).sum::<f64>()).sum();
        let all: f64 = ps
            .iter()
            .map(|r| (0..fs.len()).filter(|&k| fs[k] > 20.0).map(|k| r[k]).sum::<f64>())
            .sum();
        let share = low / (all + 1e-20);
        out.sub_pure = f32_(pure * (3.0 * share).min(1.0));
    }
    let (pg, fg) = stft(early, 4096, 160);
    let sg: Vec<usize> = (0..fg.len()).filter(|&k| fg[k] > 20.0 && fg[k] < 300.0).collect();
    let mut tr = Vec::new();
    for row in &pg {
        let s: Vec<f64> = sg.iter().map(|&k| row[k]).collect();
        let k = argmax(&s);
        if k > 0 && k < s.len() - 1 && s[k] > 0.0 {
            let (a, b, c) = ((s[k - 1] + 1e-30).ln(), (s[k] + 1e-30).ln(), (s[k + 1] + 1e-30).ln());
            let dk = 0.5 * (a - c) / (a - 2.0 * b + c + 1e-12);
            tr.push(fg[sg[0]] + (k as f64 + dk) * (fg[1] - fg[0]));
        }
    }
    if tr.len() >= 5 {
        let st: Vec<f64> = tr.iter().map(|v| 12.0 * (v.max(15.0) / 100.0).log2()).collect();
        let t: Vec<f64> = (0..st.len()).map(|i| i as f64).collect();
        let jit = std(&fit_resid(&t, &st, 2));
        let span = (st[st.len() - 1] - st[0]).abs();
        out.sub_glide = f32_(span / (jit + 0.25) * out.sub_pure as f64);
    }

    // --- exact periodicity
    let n = (0.04 * SR) as usize;
    let (lo, hi) = ((0.002 * SR) as usize, (0.02 * SR) as usize);
    let nf = 4096;
    let mut vals = Vec::new();
    let mut s0 = 0;
    let stop = (x.len() as isize - n as isize - hi as isize).max(1) as usize;
    while s0 < stop {
        if s0 + n + hi > x.len() {
            break;
        }
        let fr = &x[s0..s0 + n + hi];
        let a = &fr[..n];
        let ea: f64 = a.iter().map(|v| v * v).sum();
        if ea >= 1e-6 * n as f64 {
            let (mut fre, mut fim) = (vec![0.0; nf], vec![0.0; nf]);
            fre[..fr.len()].copy_from_slice(fr);
            fft(&mut fre, &mut fim);
            let (mut gre, mut gim) = (vec![0.0; nf], vec![0.0; nf]);
            gre[..n].copy_from_slice(a);
            fft(&mut gre, &mut gim);
            // F * conj(G), inverse by the conjugate trick
            let mut cre: Vec<f64> = (0..nf).map(|k| fre[k] * gre[k] + fim[k] * gim[k]).collect();
            let mut cim: Vec<f64> = (0..nf).map(|k| -(fim[k] * gre[k] - fre[k] * gim[k])).collect();
            fft(&mut cre, &mut cim);
            let mut cum = vec![0.0; fr.len() + 1];
            for i in 0..fr.len() {
                cum[i + 1] = cum[i] + fr[i] * fr[i];
            }
            let mut best = f64::MIN;
            for lag in lo..=hi {
                let cc = cre[lag] / nf as f64;
                let eb = cum[lag + n] - cum[lag];
                best = best.max(cc / (ea * eb + 1e-20).sqrt());
            }
            vals.push(best);
        }
        s0 += n / 2;
    }
    out.periodic = if vals.is_empty() { 0.0 } else { f32_(percentile(&vals, 90.0)) };

    // --- the first 50 ms after the peak
    let h = sosfilt(&x);
    let w50 = &h[pk.min(h.len())..(pk + (0.05 * SR) as usize).min(h.len())];
    if w50.len() > 200 {
        let sq: Vec<f64> = w50.iter().map(|v| v * v).collect();
        let env1 = uniform(&sq, 64, false);
        let z: Vec<f64> = w50.iter().zip(&env1).map(|(v, e)| v / (e + 1e-20).sqrt()).collect();
        let m2 = mean(&z.iter().map(|v| v * v).collect::<Vec<_>>());
        let m4 = mean(&z.iter().map(|v| v.powi(4)).collect::<Vec<_>>());
        out.early_kurt = f32_(m4 / (m2 * m2 + 1e-20));
        let fr: Vec<f64> = uniform(&sq, 32, false).iter().step_by(32).map(|&v| db(v + 1e-20)).collect();
        let s = uniform(&fr, 9, true);
        out.early_rough = f32_(std(&fr.iter().zip(&s).map(|(a, b)| a - b).collect::<Vec<_>>()));
    } else {
        out.early_kurt = 3.0;
    }
    out
}

// ---- the model -----------------------------------------------------------

struct Feature {
    name: String,
    log: bool,
    /// Real recordings' 1/5/50/95/99th percentiles (as the model sees it).
    real: [f64; 5],
    /// Synthesized sounds' median.
    synth_median: f64,
}

struct Model {
    base: f64,
    thr: f64,
    features: Vec<Feature>,
    /// Per tree, its nodes: (feature or 255 for a leaf, left, right,
    /// threshold or leaf value).
    trees: Vec<Vec<(u8, u8, u8, f64)>>,
}

fn model() -> &'static Model {
    static M: std::sync::OnceLock<Model> = std::sync::OnceLock::new();
    M.get_or_init(|| {
        let mut m = Model {
            base: 0.0,
            thr: 0.5,
            features: Vec::new(),
            trees: Vec::new(),
        };
        for line in MODEL.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let w: Vec<&str> = line.split('\t').collect();
            let num = |i: usize| w.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            match w[0] {
                "base" => m.base = num(1),
                "thr_dsp" => m.thr = num(1),
                "feature" => m.features.push(Feature {
                    name: w[1].to_string(),
                    log: w[2] == "1",
                    real: [num(3), num(4), num(5), num(6), num(7)],
                    synth_median: num(9),
                }),
                _ => {}
            }
        }
        assert_eq!(&TREES[..8], b"HUMSYN1\0", "synth_trees.bin");
        let count = u16::from_le_bytes([TREES[8], TREES[9]]) as usize;
        let mut at = 10;
        for _ in 0..count {
            let len = TREES[at] as usize;
            at += 1;
            let mut t = Vec::with_capacity(len);
            for _ in 0..len {
                let b = &TREES[at..at + 8];
                let v = f32::from_le_bytes([b[4], b[5], b[6], b[7]]) as f64;
                t.push((b[0], b[1], b[2], v));
                at += 8;
            }
            m.trees.push(t);
        }
        m
    })
}

/// A measure on the synthesized side of real recordings.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SynthCue {
    pub name: String,
    pub means: String,
    pub value: f32,
    /// Real recordings' 5th and 95th percentiles.
    pub real: [f32; 2],
}

/// The synthetic verdict of one sound.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SynthVerdict {
    /// Probability that it was synthesized, 0..1 (the tree model).
    pub p_synth: f32,
    /// p_synth at or above which it is called synthetic (passes 92% of
    /// real recordings).
    pub threshold: f32,
    pub synthetic: bool,
    /// The synthesis measures past the real recordings' 5th/95th
    /// percentile on the synthesized side: what gives it away.
    pub cues: Vec<SynthCue>,
}

/// The synthetic verdict from all 24 measures (11 realism + 13 synthesis);
/// `get` returns a measure by name.
pub fn verdict(get: impl Fn(&str) -> Option<f32>) -> SynthVerdict {
    let m = model();
    let v: Vec<f64> = m
        .features
        .iter()
        .map(|f| {
            let x = get(&f.name).map(|x| x as f64).filter(|x| x.is_finite()).unwrap_or(0.0);
            if f.log { (x.max(0.0) + 0.05).ln() } else { x }
        })
        .collect();
    let mut raw = m.base;
    for t in &m.trees {
        let mut i = 0;
        while t[i].0 != 255 {
            let (f, l, r, thr) = t[i];
            i = if v[f as usize] <= thr { l } else { r } as usize;
        }
        raw += t[i].3;
    }
    let p = 1.0 / (1.0 + (-raw).exp());
    let untf = |f: &Feature, x: f64| if f.log { x.exp() - 0.05 } else { x };
    let mut cues = Vec::new();
    for (j, f) in m.features.iter().enumerate() {
        if about(&f.name).is_empty() {
            continue;
        }
        let high = f.synth_median > f.real[2];
        let past = if high { v[j] - f.real[3] } else { f.real[1] - v[j] };
        if past > 0.0 {
            cues.push(SynthCue {
                name: f.name.clone(),
                means: about(&f.name).to_string(),
                value: get(&f.name).unwrap_or(0.0),
                real: [untf(f, f.real[1]) as f32, untf(f, f.real[3]) as f32],
            });
        }
    }
    SynthVerdict {
        p_synth: p as f32,
        threshold: m.thr as f32,
        synthetic: p >= m.thr,
        cues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_loads() {
        let m = model();
        assert_eq!(m.trees.len(), 300);
        assert_eq!(m.features.len(), 24);
        assert!((m.thr - 0.7414).abs() < 1e-3);
        for t in &m.trees {
            for n in t {
                assert!(n.0 == 255 || ((n.0 as usize) < 24 && (n.1 as usize) < t.len() && (n.2 as usize) < t.len()));
            }
        }
    }

    /// The hand-written way to make a punch: white noise under one
    /// exponential envelope and a gliding sine sub.
    fn synth_punch() -> Vec<f32> {
        let rate = crate::RATE as f32;
        let mut s = 7u32;
        (0..crate::RATE as usize / 2)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let r = (s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
                let t = i as f32 / rate;
                let f = 120.0 - 60.0 * (t / 0.3).min(1.0);
                0.4 * r * (-t / 0.04).exp() + 0.6 * (std::f32::consts::TAU * f * t).sin() * (-t / 0.12).exp()
            })
            .collect()
    }

    #[test]
    fn a_synthesized_punch_is_synthetic() {
        let m = super::super::real::measure(&synth_punch());
        let v = verdict(|n| m.get(n));
        assert!(v.synthetic, "{v:?} {m:?}");
        assert!(!v.cues.is_empty(), "{v:?}");
        let r = super::super::real::judge_measures(&m, "punch").unwrap();
        assert!(r.synthetic && !r.real_like, "{r:?}");
        let p = super::super::real::synth_problem(&r).unwrap();
        assert_eq!(p.kind, "synthetic");
        assert!(p.fix.contains("sound_find"), "{p:?}");
    }

    #[test]
    fn helpers_match_scipy() {
        // uniform_filter1d([0,1,2,3,4], 4) and (.., 3, mode='nearest')
        let x = [0.0, 1.0, 2.0, 3.0, 4.0];
        let a = uniform(&x, 4, false);
        for (u, v) in a.iter().zip([0.5, 0.75, 1.5, 2.5, 3.25]) {
            assert!((u - v).abs() < 1e-12, "{a:?}");
        }
        let b = uniform(&x, 3, true);
        for (u, v) in b.iter().zip([1.0 / 3.0, 1.0, 2.0, 3.0, 11.0 / 3.0]) {
            assert!((u - v).abs() < 1e-12, "{b:?}");
        }
        assert!((percentile(&[1.0, 2.0, 3.0, 4.0], 90.0) - 3.7).abs() < 1e-12);
    }
}
