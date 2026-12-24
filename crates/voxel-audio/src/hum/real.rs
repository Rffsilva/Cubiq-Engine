//! Is a made sound like real recordings of its kind?
//!
//! The ears ([`super::listen`]) say whether a sound is clean and balanced;
//! they passed hand-written sword hits that people said sound "like
//! crystal glasses hitting each other". This judge compares a sound with
//! the distribution of real recordings of the same kind (1,244 hits,
//! whooshes, falls, steps, explosions... from CC0 / CC-BY libraries) on
//! measures chosen to catch that: steady tonal peaks above 1 kHz and in
//! the 1-4 kHz band where glass rings, how long they ring against the
//! noise of the hit, how many partials last, where the ringing sits.
//!
//! A measure fails when the sound is past the 99th (or 1st) percentile of
//! the real recordings by a quarter of their spread. The reference tables
//! (`real_stats.tsv`) and the match-% scales were learned with the Python
//! tool in the project's hum-library/judge folder, which also runs a
//! trained listening model (YAMNet) that the engine does not have; the
//! measures here are the same code, checked against it.

use schemars::JsonSchema;
use serde::Serialize;

use super::fft::fft;
use crate::RATE;

const SR: u32 = 32000;
const NFFT: usize = 2048;
const HOP: usize = 256;
const ENV_HOP: usize = 160;
/// Tonal share above which a sound "rings" (ring_khz only counts then).
const RINGS: f32 = 0.05;
/// How far past the 99th percentile, in real spreads (p90 - p10), fails.
const MARGIN: f32 = 0.25;

const STATS: &str = include_str!("real_stats.tsv");

/// The kinds the reference knows, and words that name them.
pub const KINDS: &[(&str, &[&str])] = &[
    (
        "blade_clash",
        &["sword", "blade", "clash", "parry", "block", "katana", "steel", "shing", "tink"],
    ),
    ("metal_clang", &["clang", "anvil", "metal", "pans", "pipe", "hammer", "bell"]),
    (
        "punch",
        &["punch", "hit", "kick", "smack", "slap", "knee", "jaw", "impact", "strike", "thud"],
    ),
    ("bodyfall", &["fall", "land", "bodyfall", "drop", "tumble", "slam"]),
    ("footstep", &["step", "footstep", "walk", "run", "stomp"]),
    ("explosion", &["explosion", "boom", "blast", "crater", "detonat"]),
    ("whoosh", &["whoosh", "swish", "swoosh", "swing", "dash", "swipe"]),
    ("fire", &["fire", "flame", "burn", "ignite", "torch"]),
    ("electricity", &["zap", "electric", "spark", "shock", "crackle", "buzz"]),
    ("wind", &["wind", "gust", "breeze"]),
];

/// Measures, the side that sounds unreal, and the smallest spread.
const SIDES: &[(&str, bool, f32)] = &[
    ("tonal_hf", true, 0.05),
    ("tonal_mid", true, 0.05),
    ("tonal_tail", true, 0.05),
    ("ring_s", true, 0.05),
    ("ring_vs_noise", true, 0.2),
    ("partials", true, 1.0),
    ("ring_khz", false, 0.5),
    ("decay_s", true, 0.05),
];
const GLASS: &[&str] = &[
    "tonal_hf",
    "tonal_mid",
    "tonal_tail",
    "ring_s",
    "ring_vs_noise",
    "partials",
    "ring_khz",
];

fn about(m: &str) -> &'static str {
    match m {
        "tonal_hf" => "share of the energy above 1 kHz in steady tonal peaks",
        "tonal_mid" => "share of the 1-4 kHz energy in steady tonal peaks (where glass rings)",
        "tonal_tail" => "tonal share above 1 kHz from 100 ms after the peak on",
        "ring_s" => "seconds the tonal peaks above 1 kHz take to fall 30 dB",
        "ring_vs_noise" => "tonal decay time / noise decay time",
        "partials" => "steady partials above 1 kHz lasting 250 ms or more",
        "ring_khz" => "where the ringing sits (kHz)",
        "decay_s" => "seconds the whole sound takes to fall 30 dB",
        "low_body" => "share of the first 150 ms below 200 Hz",
        "attack_flat" => "spectral flatness of the first 20 ms (1 = noise, 0 = pure tones)",
        "centroid_khz" => "brightness of the first 150 ms (kHz)",
        _ => "",
    }
}

/// The measures of one sound (its loudest event).
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct Measures {
    pub tonal_hf: f32,
    pub tonal_mid: f32,
    pub tonal_tail: f32,
    pub ring_s: f32,
    pub ring_vs_noise: f32,
    pub ring_khz: f32,
    pub partials: f32,
    pub low_body: f32,
    pub attack_flat: f32,
    pub decay_s: f32,
    pub centroid_khz: f32,
    /// The 13 measures that give synthesis away (see [`super::synth`]).
    pub synth: super::synth::SynthMeasures,
}

impl Measures {
    pub fn get(&self, name: &str) -> Option<f32> {
        Some(match name {
            "tonal_hf" => self.tonal_hf,
            "tonal_mid" => self.tonal_mid,
            "tonal_tail" => self.tonal_tail,
            "ring_s" => self.ring_s,
            "ring_vs_noise" => self.ring_vs_noise,
            "ring_khz" => self.ring_khz,
            "partials" => self.partials,
            "low_body" => self.low_body,
            "attack_flat" => self.attack_flat,
            "decay_s" => self.decay_s,
            "centroid_khz" => self.centroid_khz,
            _ => return self.synth.get(name),
        })
    }
}

/// One measure placed among real recordings of the kind.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct RealMeasure {
    pub name: String,
    pub means: String,
    pub value: f32,
    /// Where it falls among the real recordings, 0-100.
    pub percentile: f32,
    /// The real recordings' 5th, 50th and 95th percentiles.
    pub real: [f32; 3],
    pub fails: bool,
}

/// The verdict: like real recordings of its kind, or not, and why.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Realism {
    /// The kind it was judged as (blade_clash, metal_clang, punch,
    /// bodyfall, footstep, explosion, whoosh, fire, electricity, wind).
    pub kind: String,
    /// How many real recordings (events) the kind's reference holds.
    pub reference_events: usize,
    /// No measure is outside what real recordings of the kind do.
    pub real_like: bool,
    /// It rings like glass: a tonal measure is outside the real range.
    pub glassy: bool,
    /// The failing measures, worst first.
    pub fails: Vec<String>,
    pub summary: String,
    pub measures: Vec<RealMeasure>,
    /// It sounds synthesized rather than recorded (p_synth at or over
    /// the threshold, which 92% of real recordings stay under). Judged
    /// on the sound alone, whatever the kind; `real_like` is false then.
    pub synthetic: bool,
    /// Probability that it was synthesized, 0..1.
    pub p_synth: f32,
    pub synth_threshold: f32,
    /// The synthesis measures that give it away (past the real
    /// recordings' 5th/95th percentile on the synthesized side).
    pub synth_cues: Vec<super::synth::SynthCue>,
}

// ---- the measures (same code as hum-library/judge/features.py) ----------

fn db(x: f64) -> f64 {
    10.0 * x.max(1e-20).log10()
}

fn envelope(x: &[f64]) -> Vec<f64> {
    let n = x.len() / ENV_HOP;
    if n == 0 {
        return vec![0.0];
    }
    (0..n)
        .map(|i| x[i * ENV_HOP..(i + 1) * ENV_HOP].iter().map(|v| v * v).sum::<f64>() / ENV_HOP as f64)
        .collect()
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

/// The loudest hit's span (start, end) in samples at 32 kHz.
fn loudest_event(x: &[f64]) -> (usize, usize) {
    let e = envelope(x);
    let edb: Vec<f64> = e.iter().map(|&v| db(v)).collect();
    let top = edb.iter().cloned().fold(f64::MIN, f64::max);
    let mut best: Option<usize> = None;
    for i in 6..edb.len() {
        let before = edb[i - 6..i].iter().sum::<f64>() / 6.0;
        if edb[i] > top - 25.0 && edb[i] - before > 12.0 && best.is_none_or(|b| edb[i] > edb[b]) {
            best = Some(i);
        }
    }
    let i = best.unwrap_or_else(|| argmax(&edb));
    let s = i.saturating_sub(4) * ENV_HOP;
    (s, (e.len() * ENV_HOP).min(s + 3 * SR as usize))
}

/// Cut the event: (segment, peak sample in the segment).
fn event(x: &[f64]) -> (Vec<f64>, usize) {
    let e = envelope(x);
    if e.iter().all(|&v| v <= 0.0) {
        return (x[..x.len().min(SR as usize)].to_vec(), 0);
    }
    let edb: Vec<f64> = e.iter().map(|&v| db(v)).collect();
    let pk = argmax(&edb);
    let mut on = pk;
    while on > 0 && edb[on - 1] > edb[pk] - 30.0 && pk - on < 40 {
        on -= 1;
    }
    on = on.saturating_sub(2);
    let mut end = e.len();
    for i in pk..e.len() {
        if i + 10 <= e.len() && edb[i..i + 10].iter().all(|&v| v < edb[pk] - 40.0) {
            end = i;
            break;
        }
    }
    end = end.min(on + (3 * SR as usize) / ENV_HOP);
    let (s, t) = (on * ENV_HOP, (end * ENV_HOP).min(x.len()));
    (x[s..t].to_vec(), (pk - on) * ENV_HOP)
}

fn decay_time(edb: &[f64], hop_s: f64, drop: f64) -> f64 {
    if edb.is_empty() {
        return 0.0;
    }
    let pk = argmax(edb);
    let thr = edb[pk] - drop;
    let mut last = pk;
    for i in pk..edb.len() {
        if edb[i] >= thr {
            last = i;
        }
    }
    (last - pk) as f64 * hop_s
}

fn hanning(n: usize) -> Vec<f64> {
    if n == 1 {
        return vec![1.0];
    }
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos())
        .collect()
}

/// Power spectrum of `x` (windowed) zero-padded to `n` (a power of two).
fn power(x: &[f64], win: &[f64], n: usize) -> Vec<f64> {
    let mut re = vec![0f32; n];
    let mut im = vec![0f32; n];
    for (i, (&v, &w)) in x.iter().zip(win).enumerate().take(n) {
        re[i] = (v * w) as f32;
    }
    fft(&mut re, &mut im);
    (0..=n / 2)
        .map(|k| re[k] as f64 * re[k] as f64 + im[k] as f64 * im[k] as f64)
        .collect()
}

/// Spread a boolean row: true where any of k-r..=k+r is true.
fn widen(row: &[bool], r: usize) -> Vec<bool> {
    let n = row.len();
    (0..n)
        .map(|k| row[k.saturating_sub(r)..(k + r + 1).min(n)].iter().any(|&b| b))
        .collect()
}

/// The measures of the loudest event of `x` (mono, at the engine rate).
pub fn measure(x: &[f32]) -> Measures {
    let y = crate::resample(x, RATE, SR);
    let y: Vec<f64> = y.iter().map(|&v| v as f64).collect();
    if y.is_empty() {
        return Measures::default();
    }
    let (s, t) = loudest_event(&y);
    measure_event(&y[s..t.max(s + 1).min(y.len())])
}

/// The measures of the loudest event of `x`, already at 32 kHz (the
/// Python judge's rate: for checking the two agree).
pub fn measure_32k(x: &[f32]) -> Measures {
    let y: Vec<f64> = x.iter().map(|&v| v as f64).collect();
    if y.is_empty() {
        return Measures::default();
    }
    let (s, t) = loudest_event(&y);
    measure_event(&y[s..t.max(s + 1).min(y.len())])
}

fn measure_event(x: &[f64]) -> Measures {
    let sr = SR as f64;
    let (mut seg, pk) = event(x);
    let mut out = Measures {
        synth: super::synth::measure_event(&seg, pk),
        ..Default::default()
    };
    if seg.len() < NFFT {
        seg.resize(NFFT, 0.0);
    }
    let e = envelope(&seg);
    let edb: Vec<f64> = e.iter().map(|&v| db(v)).collect();
    out.decay_s = decay_time(&edb, ENV_HOP as f64 / sr, 30.0) as f32;

    // first 150 ms: low body and brightness
    let early = &seg[..seg.len().min((0.15 * sr) as usize)];
    let sp = power(early, &hanning(early.len()), 8192);
    let df = sr / 8192.0;
    let (mut tot, mut low, mut sum, mut wsum) = (0.0, 0.0, 0.0, 0.0);
    for (k, &p) in sp.iter().enumerate() {
        let f = k as f64 * df;
        if f > 20.0 {
            tot += p;
            if f < 200.0 {
                low += p;
            }
        }
        sum += p;
        wsum += p * f;
    }
    out.low_body = (low / (tot + 1e-20)) as f32;
    out.centroid_khz = (wsum / (sum + 1e-20) / 1000.0) as f32;

    // first 20 ms: how noisy the attack is
    let att = &seg[..seg.len().min((0.02 * sr) as usize)];
    let sp = power(att, &hanning(att.len()), 2048);
    let df = sr / 2048.0;
    let band: Vec<f64> = sp
        .iter()
        .enumerate()
        .filter(|(k, _)| {
            let f = *k as f64 * df;
            f > 100.0 && f < 12000.0
        })
        .map(|(_, &p)| p + 1e-20)
        .collect();
    let am = band.iter().sum::<f64>() / band.len() as f64;
    let gm = (band.iter().map(|v| v.ln()).sum::<f64>() / band.len() as f64).exp();
    out.attack_flat = (gm / am) as f32;

    // short-time spectra for the tonal part
    let nfr = 1 + (seg.len() - NFFT) / HOP;
    let win = hanning(NFFT);
    let bins = NFFT / 2 + 1;
    let p: Vec<Vec<f64>> = (0..nfr).map(|t| power(&seg[t * HOP..t * HOP + NFFT], &win, NFFT)).collect();
    let mut peak = vec![vec![false; bins]; nfr];
    let mut buf = Vec::with_capacity(31);
    for t in 0..nfr {
        let pdb: Vec<f64> = p[t].iter().map(|&v| db(v)).collect();
        for k in 0..bins {
            // local floor: median of +-15 bins (edges repeat the end value)
            buf.clear();
            for j in k as isize - 15..=k as isize + 15 {
                buf.push(pdb[j.clamp(0, bins as isize - 1) as usize]);
            }
            let (_, med, _) = buf.select_nth_unstable_by(15, f64::total_cmp);
            let floor = *med;
            let lo = k.saturating_sub(2);
            let hi = (k + 3).min(bins);
            let is_max = pdb[lo..hi].iter().all(|&v| pdb[k] >= v);
            peak[t][k] = is_max && pdb[k] > floor + 15.0;
        }
    }
    let near: Vec<Vec<bool>> = peak.iter().map(|r| widen(r, 1)).collect();
    let mut steady = vec![vec![false; bins]; nfr];
    for t in 2..nfr.saturating_sub(2) {
        for k in 0..bins {
            steady[t][k] = peak[t][k] && near[t - 2][k] && near[t - 1][k] && near[t + 1][k] && near[t + 2][k];
        }
    }
    let tonal: Vec<Vec<bool>> = steady.iter().map(|r| widen(r, 2)).collect();
    let fb = |k: usize| k as f64 * sr / NFFT as f64;
    let hf0 = (0..bins).find(|&k| fb(k) >= 1000.0).unwrap_or(bins);
    let mid1 = (0..bins).find(|&k| fb(k) >= 4000.0).unwrap_or(bins);
    let (mut tot_hf, mut ton_hf, mut tot_mid, mut ton_mid) = (0.0, 0.0, 0.0, 0.0);
    let mut ton_t = vec![0.0; nfr];
    let mut noi_t = vec![0.0; nfr];
    let mut ton_f = vec![0.0; bins];
    for t in 0..nfr {
        for k in hf0..bins {
            let v = p[t][k];
            tot_hf += v;
            if tonal[t][k] {
                ton_hf += v;
                ton_t[t] += v;
                ton_f[k] += v;
            } else {
                noi_t[t] += v;
            }
            if k < mid1 {
                tot_mid += v;
                if tonal[t][k] {
                    ton_mid += v;
                }
            }
        }
    }
    let tot_hf = tot_hf + 1e-20;
    out.tonal_hf = (ton_hf / tot_hf) as f32;
    out.tonal_mid = (ton_mid / (tot_mid + 1e-20)) as f32;
    let tail0 = (pk / HOP + (0.1 * sr) as usize / HOP).min(nfr - 1);
    let (tt, ta): (f64, f64) = (tail0..nfr).fold((0.0, 0.0), |(a, b), t| (a + ton_t[t], b + ton_t[t] + noi_t[t]));
    out.tonal_tail = (tt / (ta + 1e-20)) as f32;
    let hop_s = HOP as f64 / sr;
    let tmax = ton_t.iter().cloned().fold(0.0, f64::max);
    let nmax = noi_t.iter().cloned().fold(0.0, f64::max);
    let tr = if tmax > 1e-3 * (tmax + nmax) {
        decay_time(&ton_t.iter().map(|&v| db(v)).collect::<Vec<_>>(), hop_s, 30.0)
    } else {
        0.0
    };
    let nr = decay_time(&noi_t.iter().map(|&v| db(v)).collect::<Vec<_>>(), hop_s, 30.0);
    out.ring_s = tr as f32;
    out.ring_vs_noise = ((tr + 0.02) / (nr + 0.02)) as f32;
    let tf: f64 = ton_f.iter().sum();
    out.ring_khz = if tf > 1e-3 * tot_hf {
        (ton_f.iter().enumerate().map(|(k, &v)| v * fb(k)).sum::<f64>() / tf / 1000.0) as f32
    } else {
        0.0
    };
    let need = (0.25 * sr) as usize / HOP;
    let mut n = 0;
    let mut last: isize = -10;
    for k in hf0..bins {
        let cnt = (0..nfr).filter(|&t| steady[t][k]).count();
        if cnt >= need {
            let b = (k - hf0) as isize;
            if b - last > 2 {
                n += 1;
            }
            last = b;
        }
    }
    out.partials = n as f32;
    out
}

// ---- the reference -------------------------------------------------------

struct Table {
    kind: String,
    n: usize,
    q: Vec<(String, Vec<f32>)>,
}

type Tables = (Vec<Table>, Vec<(String, f32)>);

fn tables() -> &'static Tables {
    static T: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t: Vec<Table> = Vec::new();
        let mut scales = Vec::new();
        for line in STATS.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let w: Vec<&str> = line.split_whitespace().collect();
            if w[0] == "match" {
                scales.push((w[1].to_string(), w[2].parse().unwrap_or(1.0)));
                continue;
            }
            if w[1] == "n" {
                t.push(Table {
                    kind: w[0].to_string(),
                    n: w[2].parse().unwrap_or(0),
                    q: Vec::new(),
                });
                continue;
            }
            if let Some(tab) = t.iter_mut().find(|x| x.kind == w[0]) {
                tab.q
                    .push((w[1].to_string(), w[2..].iter().map(|v| v.parse().unwrap_or(0.0)).collect()));
            }
        }
        (t, scales)
    })
}

/// The kind a description names ("steel sword clash" -> blade_clash),
/// or a kind's own name.
pub fn kind_for(words: &str) -> Option<&'static str> {
    let w = words.to_lowercase();
    if let Some((k, _)) = KINDS.iter().find(|(k, _)| w.trim() == *k) {
        return Some(k);
    }
    let words: Vec<&str> = w.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
    KINDS
        .iter()
        .find(|(_, names)| names.iter().any(|n| words.iter().any(|x| x.starts_with(n))))
        .map(|(k, _)| *k)
}

/// Share of real values at or below v, from the 101 percentiles.
fn cdf(q: &[f32], v: f32) -> f32 {
    if v < q[0] {
        return 0.0;
    }
    if v >= q[100] {
        return 1.0;
    }
    if v == q[0] {
        return (q.iter().rposition(|&x| x <= v).unwrap_or(0)) as f32 / 100.0;
    }
    for i in 0..100 {
        if v >= q[i] && v < q[i + 1] {
            let f = if q[i + 1] > q[i] { (v - q[i]) / (q[i + 1] - q[i]) } else { 0.0 };
            return (i as f32 + f) / 100.0;
        }
    }
    1.0
}

/// Judge a sound (mono, engine rate) as a kind of real sound.
pub fn judge(x: &[f32], kind: &str) -> Option<Realism> {
    judge_measures(&measure(x), kind)
}

/// Judge measures already taken.
pub fn judge_measures(m: &Measures, kind: &str) -> Option<Realism> {
    let (t, _) = tables();
    let tab = t.iter().find(|x| x.kind == kind)?;
    let mut out = Vec::new();
    for (name, high, floor) in SIDES.iter().copied() {
        let Some(q) = tab.q.iter().find(|(n, _)| n == name).map(|(_, q)| q) else {
            continue;
        };
        if name == "ring_khz" && m.tonal_hf <= RINGS {
            continue;
        }
        let v = m.get(name).unwrap_or(0.0);
        let spread = (q[90] - q[10]).max(floor);
        let past = if high { (v - q[99]) / spread } else { (q[1] - v) / spread };
        out.push((
            past,
            RealMeasure {
                name: name.to_string(),
                means: about(name).to_string(),
                value: v,
                percentile: (100.0 * cdf(q, v) * 10.0).round() / 10.0,
                real: [q[5], q[50], q[95]],
                fails: past > MARGIN,
            },
        ));
    }
    for name in ["low_body", "attack_flat", "centroid_khz"] {
        if let Some(q) = tab.q.iter().find(|(n, _)| n == name).map(|(_, q)| q) {
            let v = m.get(name).unwrap_or(0.0);
            out.push((
                f32::MIN,
                RealMeasure {
                    name: name.to_string(),
                    means: about(name).to_string(),
                    value: v,
                    percentile: (100.0 * cdf(q, v) * 10.0).round() / 10.0,
                    real: [q[5], q[50], q[95]],
                    fails: false,
                },
            ));
        }
    }
    let mut failing: Vec<&(f32, RealMeasure)> = out.iter().filter(|(_, r)| r.fails).collect();
    failing.sort_by(|a, b| b.0.total_cmp(&a.0));
    let fails: Vec<String> = failing.iter().map(|(_, r)| r.name.clone()).collect();
    let glassy = fails.iter().any(|f| GLASS.contains(&f.as_str()));
    let sv = super::synth::verdict(|n| m.get(n));
    let mut summary = if fails.is_empty() {
        format!(
            "like real {} recordings: every measure is within what they do",
            kind.replace('_', " ")
        )
    } else {
        let parts: Vec<String> = failing
            .iter()
            .take(3)
            .map(|(_, r)| {
                format!(
                    "{} {:.2} (real: {:.2}..{:.2}, typically {:.2})",
                    r.name, r.value, r.real[0], r.real[2], r.real[1]
                )
            })
            .collect();
        format!(
            "not like real {} recordings{}: {}",
            kind.replace('_', " "),
            if glassy { ", it rings like glass" } else { "" },
            parts.join("; ")
        )
    };
    if sv.synthetic {
        let cues: Vec<&str> = sv.cues.iter().take(4).map(|c| c.name.as_str()).collect();
        summary = format!(
            "{summary}; but it sounds synthesized, not recorded (p_synth {:.2}, real recordings stay under {:.2}{})",
            sv.p_synth,
            sv.threshold,
            if cues.is_empty() {
                String::new()
            } else {
                format!(": {}", cues.join(", "))
            }
        );
    }
    Some(Realism {
        kind: kind.to_string(),
        reference_events: tab.n,
        real_like: fails.is_empty() && !sv.synthetic,
        glassy,
        fails,
        summary,
        measures: out.into_iter().map(|(_, r)| r).collect(),
        synthetic: sv.synthetic,
        p_synth: (sv.p_synth * 1000.0).round() / 1000.0,
        synth_threshold: (sv.threshold * 1000.0).round() / 1000.0,
        synth_cues: sv.cues,
    })
}

/// The problems for the ears' list: not like real ones ("glassy" or
/// "unreal") and / or "synthetic".
pub fn problems(r: &Realism) -> Vec<super::listen::Problem> {
    problem(r).into_iter().chain(synth_problem(r)).collect()
}

/// A "synthetic" problem when the sound sounds synthesized rather than
/// recorded. Always "warn", never "bad", however sure: it says the sound
/// will not pass as a recording, not that it sounds poor. Synthesized
/// booms and hits the owner rated good or okay as game sounds all score
/// p_synth 0.95-0.99; as "bad" (overall capped at 5.5) they turned 5 of
/// the owner's 73 ratings wrong.
pub fn synth_problem(r: &Realism) -> Option<super::listen::Problem> {
    if !r.synthetic {
        return None;
    }
    let cues: Vec<String> = r
        .synth_cues
        .iter()
        .take(4)
        .map(|c| format!("{} {:.2} (real: {:.2}..{:.2}; {})", c.name, c.value, c.real[0], c.real[1], c.means))
        .collect();
    Some(super::listen::Problem {
        severity: "warn".into(),
        kind: "synthetic".into(),
        what: format!(
            "sounds synthesized rather than recorded (p_synth {:.2}; 92% of real recordings stay under {:.2}){}",
            r.p_synth,
            r.synth_threshold,
            if cues.is_empty() { String::new() } else { format!(": {}", cues.join("; ")) }
        ),
        fix: "build it from real recordings: find some with sound_find and layer them as Hum takes (or sound_design words with a sound library), then shape them in Hum; tweaking synthesis rarely gets past this. If it is meant to sound synthetic (a retro or sci-fi sound), leave out the kind it is judged as".into(),
    })
}

/// A problem for the ears' list when a sound's measures are not like
/// real ones (the synthetic verdict is [`synth_problem`]).
pub fn problem(r: &Realism) -> Option<super::listen::Problem> {
    if r.real_like || (r.synthetic && r.fails.is_empty()) {
        return None;
    }
    let fix = if r.glassy {
        "the ringing is what makes it sound like glass: shorten the 'ring:' modes / sine partials above 1 kHz (real hits ring well under the real range given), put them higher (steel blades ring around 5-10 kHz) and quieter under the noise of the hit, or build it from a real recording (sound_match)"
    } else {
        "bring the failing measures into the real range given, or build it from a real recording (sound_match)"
    };
    Some(super::listen::Problem {
        severity: if r.glassy { "bad" } else { "warn" }.into(),
        kind: if r.glassy { "glassy" } else { "unreal" }.into(),
        what: r.summary.clone(),
        fix: fix.into(),
    })
}

/// How well a made sound matches its target recording, from the measures.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct RealMatch {
    /// 100 = the measures cannot tell them apart; 50 = as alike as two
    /// typical real recordings of one kind; each further step halves it.
    pub match_percent: f32,
    /// The measures that differ most, in words.
    pub differences: Vec<String>,
    /// The second sound judged as the kind (when a kind was given).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b_realism: Option<Realism>,
    /// Does each sound sound synthesized rather than recorded (kind or
    /// not)? A target recording should pass; a made copy that is
    /// flagged still gives its synthesis away.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a_synth: Option<super::synth::SynthVerdict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b_synth: Option<super::synth::SynthVerdict>,
}

const MATCH: &[(&str, bool)] = &[
    ("tonal_hf", false),
    ("tonal_mid", false),
    ("tonal_tail", false),
    ("ring_s", true),
    ("ring_vs_noise", true),
    ("partials", true),
    ("low_body", false),
    ("attack_flat", false),
    ("decay_s", true),
    ("centroid_khz", true),
];

/// Match % of `b` (the made sound) to `a` (the target recording).
pub fn compare(a: &[f32], b: &[f32], kind: Option<&str>) -> RealMatch {
    let (ma, mb) = (measure(a), measure(b));
    let mut r = match_measures(&ma, &mb);
    r.b_realism = kind.and_then(|k| judge_measures(&mb, k));
    r.a_synth = Some(super::synth::verdict(|n| ma.get(n)));
    r.b_synth = Some(super::synth::verdict(|n| mb.get(n)));
    r
}

pub fn match_measures(a: &Measures, b: &Measures) -> RealMatch {
    let (_, scales) = tables();
    let sc = |n: &str| scales.iter().find(|(k, _)| k == n).map(|(_, v)| *v).unwrap_or(1.0);
    let tf = |log: bool, v: f32| if log { (v + 0.05).ln() } else { v };
    let mut d = Vec::new();
    for &(n, log) in MATCH {
        let (x, y) = (a.get(n).unwrap_or(0.0), b.get(n).unwrap_or(0.0));
        let u = ((tf(log, y) - tf(log, x)) / sc(n)).clamp(-6.0, 6.0);
        d.push((u, n, x, y));
    }
    let dist = (d.iter().map(|(u, ..)| u * u).sum::<f32>() / d.len() as f32).sqrt();
    let pct = 100.0 * 2f32.powf(-(dist / sc("d50_dsp")).powi(2));
    d.sort_by(|p, q| q.0.abs().total_cmp(&p.0.abs()));
    let differences = d
        .iter()
        .filter(|(u, ..)| u.abs() > 1.0)
        .take(4)
        .map(|(u, n, x, y)| {
            format!(
                "{n}: {y:.2} vs {x:.2} in the target ({} than it, by {:.1} times what two real recordings of a kind differ)",
                if *u > 0.0 { "more" } else { "less" },
                u.abs()
            )
        })
        .collect();
    RealMatch {
        match_percent: (pct * 10.0).round() / 10.0,
        differences,
        b_realism: None,
        a_synth: None,
        b_synth: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise_hit(seed: u32) -> Vec<f32> {
        let mut s = seed;
        let n = RATE as usize / 2;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let r = (s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
                r * (-(i as f32) / (RATE as f32 * 0.03)).exp() * 0.5
            })
            .collect()
    }

    fn glass_hit() -> Vec<f32> {
        // the hand-written way: a short noise burst under long sine modes
        let mut x = noise_hit(3);
        for (f, a) in [(929.0, 0.2), (2153.0, 0.15), (2954.0, 0.12), (4092.0, 0.09)] {
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f32 / RATE as f32;
                *v += a * (2.0 * std::f32::consts::PI * f * t).sin() * (-t * 6.9 / 1.5).exp();
            }
        }
        x
    }

    #[test]
    fn tables_load_for_every_kind() {
        let (t, scales) = tables();
        for (k, _) in KINDS {
            let tab = t.iter().find(|x| x.kind == *k).unwrap_or_else(|| panic!("no table for {k}"));
            assert!(tab.n >= 30, "{k}: {}", tab.n);
            for (n, q) in &tab.q {
                assert_eq!(q.len(), 101, "{k} {n}");
            }
        }
        assert!(scales.iter().any(|(k, _)| k == "d50_dsp"));
    }

    #[test]
    fn glass_rings_and_noise_does_not() {
        let g = judge(&glass_hit(), "blade_clash").unwrap();
        assert!(!g.real_like && g.glassy, "{g:?}");
        let n = judge(&noise_hit(1), "punch").unwrap();
        assert!(!n.glassy, "{n:?}");
    }

    #[test]
    fn match_is_100_for_itself_and_low_for_glass() {
        let a = noise_hit(1);
        assert!(compare(&a, &a, None).match_percent > 99.0);
        let g = compare(&a, &glass_hit(), Some("punch"));
        assert!(g.match_percent < 30.0, "{g:?}");
        assert!(g.b_realism.is_some_and(|r| r.glassy));
    }

    #[test]
    fn words_name_kinds() {
        assert_eq!(kind_for("steel sword clash"), Some("blade_clash"));
        assert_eq!(kind_for("hammer on an anvil"), Some("metal_clang"));
        assert_eq!(kind_for("heavy punch"), Some("punch"));
        assert_eq!(kind_for("whoosh"), Some("whoosh"));
        assert_eq!(kind_for("menu music"), None);
        assert_eq!(kind_for("panel beep"), None);
    }
}
