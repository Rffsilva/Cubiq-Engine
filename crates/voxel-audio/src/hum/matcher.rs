//! Write a recording as Hum. The recording is split into tones (stable
//! spectral peaks, followed in time: whistles, rings, engine harmonics)
//! and the noisy rest (a spectrum per frame), then the Hum is rendered,
//! measured against the recording and corrected until they match.

use super::ast::{Envelope, Ring, Shape, Song, Tone, Waveform, band_edges};
use super::compare::{Comparison, Reference};
use super::fft::fft;
use super::spectral::{band_db, band_pass, frame_len, ifft, power_frames, render_wave, ring_wave};
use crate::RATE;

const SR: f32 = RATE as f32;

/// How finely to write the recording.
#[derive(Clone, Debug)]
pub struct MatchOptions {
    /// Seconds between tone measurements.
    pub hop: f32,
    /// Noise layers: (lo Hz, hi Hz, bands, seconds between frames).
    pub layers: Vec<(f32, f32, usize, f32)>,
    /// Other layer splits to try (the closest result wins): finer time
    /// steps in the highs suit hits and clicks, the default suits the rest.
    pub also_try: Vec<Vec<(f32, f32, usize, f32)>>,
    /// Most tones followed.
    pub max_tones: usize,
    /// Render-measure-correct passes.
    pub passes: usize,
    /// Gain-curve step in seconds (0 = no envelope).
    pub envelope_hop: f32,
    /// FFT size for finding tones (longer = finer pitch, blurrier time).
    pub peak_fft: usize,
    /// Tones under this (Hz) are found with a window four times longer (0 = off).
    pub low_hz: f32,
    /// Row passes after the gain curves.
    pub settle: usize,
    /// How far (dB) a peak must stand over its neighbourhood to be a tone.
    pub prominence: f32,
    /// Under this (Hz) the recording is written as a `wave`, sample by
    /// sample (fading out to 1.5 times it): kicks, sub bass and booms keep
    /// their exact shape in time (0 = off).
    pub wave_hz: f32,
    /// Write `limit fit`: peaks over full scale fold back keeping the
    /// spectrum (loud, dense recordings) instead of clipping.
    pub fit: bool,
    /// Most hits written as struck modes (`ring:` lines; 0 = off).
    pub max_hits: usize,
    /// Most struck modes per hit.
    pub hit_modes: usize,
    /// Seconds after a hit that its modes are fitted over.
    pub hit_window: f32,
    /// Longest ring (60 dB fall) as a multiple of the window.
    pub hit_reach: f32,
    /// Share of a hit's energy its modes must explain to be written.
    pub hit_explained: f32,
    /// How many of the closest layer splits are tried again with hits.
    pub hit_splits: usize,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            hop: 0.005,
            layers: vec![(20.0, 400.0, 20, 0.02), (400.0, 22000.0, 64, 0.004)],
            also_try: vec![
                vec![(20.0, 300.0, 16, 0.02), (300.0, 2500.0, 32, 0.005), (2500.0, 22000.0, 32, 0.0015)],
                vec![(20.0, 200.0, 12, 0.008), (200.0, 1500.0, 24, 0.003), (1500.0, 22000.0, 40, 0.001)],
            ],
            max_tones: 24,
            passes: 4,
            envelope_hop: 0.0025,
            peak_fft: 2048,
            low_hz: 0.0,
            settle: 2,
            prominence: 10.0,
            wave_hz: 250.0,
            fit: true,
            max_hits: 24,
            hit_modes: 8,
            hit_window: 0.04,
            hit_reach: 2.5,
            hit_explained: 0.4,
            hit_splits: 2,
        }
    }
}

/// A recording written as Hum, with how close it came.
#[derive(Clone, Debug)]
pub struct Matched {
    pub source: String,
    pub song: Song,
    pub rendered: Vec<f32>,
    pub comparison: Comparison,
    pub tones: usize,
}

struct Peak {
    hz: f32,
    db: f32,
}

/// Stable spectral peaks per frame (amplitude dB of the sine they imply).
fn peaks(x: &[f32], hop: usize, frames: usize, win: usize, prominence: f32) -> Vec<Vec<Peak>> {
    // Zero-padded four times so low tones (kick drums, hums) still fall
    // on several bins.
    const PAD: usize = 4;
    let n = win * PAD;
    let w: Vec<f32> = (0..win)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / win as f32).cos())
        .collect();
    let wsum: f32 = w.iter().sum();
    let bin_hz = SR / n as f32;
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    let mut out = Vec::with_capacity(frames);
    for k in 0..frames {
        let c = (k * hop) as isize - (win / 2) as isize;
        re.iter_mut().for_each(|v| *v = 0.0);
        im.iter_mut().for_each(|v| *v = 0.0);
        for i in 0..win {
            let j = c + i as isize;
            re[i] = if j >= 0 && (j as usize) < x.len() {
                x[j as usize] * w[i]
            } else {
                0.0
            };
        }
        fft(&mut re, &mut im);
        let db: Vec<f32> = (0..n / 2)
            .map(|b| 20.0 * ((re[b] * re[b] + im[b] * im[b]).sqrt() * 2.0 / wsum).max(1e-9).log10())
            .collect();
        let mut ps = Vec::new();
        let half = 24 * PAD;
        for b in (20.0 / bin_hz).ceil() as usize..n / 2 - 3 {
            let v = db[b];
            if v < -80.0 || v < db[b - 1] || v < db[b + 1] || v < db[b - 2] || v < db[b + 2] {
                continue;
            }
            // Prominence over the local median: a tone stands out.
            let lo = b.saturating_sub(half);
            let hi = (b + half).min(n / 2);
            let mut around: Vec<f32> = db[lo..hi].to_vec();
            around.sort_by(f32::total_cmp);
            let med = around[around.len() / 2];
            if v - med < prominence {
                continue;
            }
            let (a, g) = (db[b - 1], db[b + 1]);
            let den = a - 2.0 * v + g;
            let d = if den.abs() > 1e-6 { 0.5 * (a - g) / den } else { 0.0 };
            let d = d.clamp(-0.5, 0.5);
            ps.push(Peak {
                hz: (b as f32 + d) * bin_hz,
                db: v - 0.25 * (a - g) * d,
            });
        }
        ps.sort_by(|a, b| b.db.total_cmp(&a.db));
        // A strong tone's side lobes are not tones of their own.
        let near = 4.0 * SR / win as f32;
        let mut kept: Vec<Peak> = Vec::new();
        for p in ps {
            if !kept.iter().any(|q| (q.hz - p.hz).abs() < near && q.db - p.db > 20.0) {
                kept.push(p);
            }
        }
        let mut ps = kept;
        ps.truncate(40);
        out.push(ps);
    }
    out
}

/// Peaks from the main window, with the lows (under `low_hz`) taken from a
/// window four times longer, which can tell a 30 Hz thump from silence.
fn all_peaks(x: &[f32], hop: usize, frames: usize, o: &MatchOptions) -> Vec<Vec<Peak>> {
    let mut pk = peaks(x, hop, frames, o.peak_fft, o.prominence);
    if o.low_hz > 0.0 {
        let low = peaks(x, hop, frames, o.peak_fft * 4, o.prominence);
        for (p, l) in pk.iter_mut().zip(low) {
            p.retain(|q| q.hz >= o.low_hz);
            p.extend(l.into_iter().filter(|q| q.hz < o.low_hz));
        }
    }
    pk
}

struct Track {
    pts: Vec<(usize, f32, f32)>,
    missed: usize,
}

/// Follow peaks from frame to frame into tones.
fn track(peaks: &[Vec<Peak>], min_frames: usize) -> Vec<Vec<(usize, f32, f32)>> {
    let mut live: Vec<Track> = Vec::new();
    let mut done = Vec::new();
    for (k, ps) in peaks.iter().enumerate() {
        let mut used = vec![false; ps.len()];
        // Loudest tracks pick first.
        live.sort_by(|a, b| {
            let la = a.pts.last().map(|p| p.2).unwrap_or(-200.0);
            let lb = b.pts.last().map(|p| p.2).unwrap_or(-200.0);
            lb.total_cmp(&la)
        });
        for t in live.iter_mut() {
            let last = *t.pts.last().expect("track has points");
            let tol = (last.1 * 0.03).max(12.0);
            let best = ps
                .iter()
                .enumerate()
                .filter(|(i, p)| !used[*i] && (p.hz - last.1).abs() < tol)
                .min_by(|a, b| (a.1.hz - last.1).abs().total_cmp(&(b.1.hz - last.1).abs()));
            match best {
                Some((i, p)) => {
                    used[i] = true;
                    t.pts.push((k, p.hz, p.db));
                    t.missed = 0;
                }
                None => t.missed += 1,
            }
        }
        let (keep, ended): (Vec<Track>, Vec<Track>) = live.into_iter().partition(|t| t.missed <= 2);
        live = keep;
        done.extend(ended);
        for (i, p) in ps.iter().enumerate() {
            if !used[i] {
                live.push(Track {
                    pts: vec![(k, p.hz, p.db)],
                    missed: 0,
                });
            }
        }
    }
    done.extend(live);
    done.into_iter().map(|t| t.pts).filter(|p| p.len() >= min_frames).collect()
}

/// Keep only the points needed to redraw a path within tolerance.
fn simplify(pts: &[[f32; 3]], hz_tol: f32, db_tol: f32) -> Vec<[f32; 3]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    let mut anchor = 0usize;
    let mut j = 2usize;
    while j < pts.len() {
        let (a, b) = (pts[anchor], pts[j]);
        let ok = (anchor + 1..j).all(|m| {
            let p = pts[m];
            let u = if b[0] > a[0] { (p[0] - a[0]) / (b[0] - a[0]) } else { 0.0 };
            let hz = a[1] + (b[1] - a[1]) * u;
            let db = a[2] + (b[2] - a[2]) * u;
            (hz - p[1]).abs() <= p[1] * hz_tol && (db - p[2]).abs() <= db_tol
        });
        if !ok {
            anchor = j - 1;
            out.push(pts[anchor]);
        }
        j += 1;
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// The lows of `x`: all under `hz`, fading out to 1.5 times it (with
/// `hear`, at the level hearing gives them).
fn low_part(x: &[f32], hz: f32, hear: bool) -> Vec<f32> {
    let n = x.len().next_power_of_two().max(2);
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    re[..x.len()].copy_from_slice(x);
    fft(&mut re, &mut im);
    let bin_hz = SR / n as f32;
    for b in 0..n {
        let f = b.min(n - b) as f32 * bin_hz;
        let u = ((1.5 * hz - f) / (0.5 * hz)).clamp(0.0, 1.0);
        let mut g = 0.5 - 0.5 * (std::f32::consts::PI * u).cos();
        if hear {
            let r = (f / 20.0).powi(2);
            g *= r / (1.0 + r * r).sqrt();
        }
        re[b] *= g;
        im[b] *= g;
    }
    ifft(&mut re, &mut im);
    re.truncate(x.len());
    re
}

/// The lows of `x` (all under `hz`, fading out to 1.5 times it) as a
/// waveform at four times `hz`, and that waveform rendered.
///
/// With `hear`, the lows get the level hearing gives them (under 20 Hz
/// removed) but keep the phase they have in `x`: a recording that only
/// passes full scale once heard (a clipped bass that loses its DC) is
/// copied from before, where it still fits.
fn low_wave(x: &[f32], hz: f32, hear: bool) -> Option<(Waveform, Vec<f32>)> {
    if hz <= 0.0 || x.is_empty() {
        return None;
    }
    let re = low_part(x, hz, hear);
    let rate = (4.0 * hz).round();
    let count = (x.len() as f32 * rate / SR).ceil() as usize + 1;
    let q = |v: f32| (v * 1e5).round() / 1e5;
    let mut samples: Vec<f32> = (0..count)
        .map(|k| {
            let t = k as f64 * SR as f64 / rate as f64;
            let i = t.floor() as usize;
            let f = (t - i as f64) as f32;
            let a = re.get(i).copied().unwrap_or(0.0);
            let b = re.get(i + 1).copied().unwrap_or(0.0);
            q(a + (b - a) * f)
        })
        .collect();
    let last = samples.iter().rposition(|v| *v != 0.0)?;
    samples.truncate(last + 1);
    let w = Waveform {
        at: 0.0,
        rate,
        samples,
        line: 0,
    };
    let mut y = vec![0.0f32; x.len()];
    render_wave(&w, &mut y);
    Some((w, y))
}

fn render_song(song: &Song) -> Vec<f32> {
    super::render(song).map(|r| r.samples).unwrap_or_default()
}

/// Write a recording (mono at [`RATE`]) as Hum and refine it, trying
/// each layer split and keeping the closest.
pub fn match_audio(target: &[f32], o: &MatchOptions) -> Matched {
    // A recording that passes full scale once heard (a clipped bass that
    // loses its DC) cannot be copied sample by sample past the clip: its
    // wave is written from before hearing, and from after as well.
    let peak = super::compare::audible(target).iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let hear = peak > 1.0;
    let plain = MatchOptions { max_hits: 0, ..o.clone() };
    let mut tried: Vec<(f32, Vec<(f32, f32, usize, f32)>, bool)> = Vec::new();
    let mut best: Option<Matched> = None;
    // Struck modes do not depend on the layer split: found once for each
    // way of taking the wave.
    let mut hits: [Option<Vec<Ring>>; 2] = [None, None];
    let mut ways = vec![hear];
    if o.wave_hz > 0.0 && hear {
        ways.push(false);
    }
    for (w, layers) in std::iter::once(&o.layers).chain(&o.also_try).enumerate() {
        let alt = MatchOptions {
            layers: layers.clone(),
            also_try: Vec::new(),
            ..plain.clone()
        };
        // The other way of taking the wave is tried on the first split only.
        for &h in if w == 0 { &ways[..] } else { &ways[..1] } {
            let m = match_once(target, &alt, h, &mut None);
            tried.push((m.comparison.similarity, layers.clone(), h));
            if best.as_ref().is_none_or(|b| m.comparison.similarity > b.comparison.similarity) {
                best = Some(m);
            }
        }
    }
    let mut best = best.expect("one layer split at least");
    // Hits written as struck modes, on the closest layer splits: kept
    // only when closer than without.
    if o.max_hits > 0 {
        tried.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, layers, h) in tried.into_iter().take(o.hit_splits) {
            let with_hits = MatchOptions {
                layers,
                also_try: Vec::new(),
                ..o.clone()
            };
            let m = match_once(target, &with_hits, h, &mut hits[h as usize]);
            if m.song.rings.is_empty() {
                break;
            }
            if m.comparison.similarity > best.comparison.similarity {
                best = m;
            }
        }
    }
    best
}

/// Where hits start (sample): a jump of 10 dB in 1 ms energy over the
/// quietest of the 3 ms before, within 40 dB of the loudest moment.
fn hit_starts(x: &[f32], most: usize) -> Vec<usize> {
    const F: usize = 48;
    let e: Vec<f32> = x.chunks(F).map(|c| c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).collect();
    let top = e.iter().cloned().fold(0.0f32, f32::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let mut found: Vec<(usize, f32)> = Vec::new();
    let mut last: Option<usize> = None;
    for k in 0..e.len() {
        let now = e[k].max(e.get(k + 1).copied().unwrap_or(0.0));
        let before = e[k.saturating_sub(3)..k].iter().cloned().fold(f32::MAX, f32::min);
        let before = if k == 0 { 0.0 } else { before };
        if now < top * 1e-4 || now < 10.0 * before || last.is_some_and(|l| k < l + 5) {
            continue;
        }
        // The first sample that reaches a quarter of the hit's peak.
        let a = (k * F).saturating_sub(F);
        let b = (k * F + 5 * F).min(x.len());
        let peak = x[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let s = (a..b).find(|&i| x[i].abs() >= 0.25 * peak).unwrap_or(a);
        found.push((s.saturating_sub(1), now));
        last = Some(k);
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.truncate(most);
    let mut s: Vec<usize> = found.into_iter().map(|f| f.0).collect();
    s.sort_unstable();
    s
}

/// The damped sine that removes the most energy from `seg` (its start):
/// (energy removed, Hz, ms to fall 60 dB, cos coef, sin coef).
fn best_mode(seg: &[f32], decays: &[f32]) -> (f32, f32, f32, f32, f32) {
    let l = seg.len();
    let nfft = (l * 4).next_power_of_two().max(4096);
    let bin_hz = SR / nfft as f32;
    let mut re = vec![0.0f32; nfft];
    let mut im = vec![0.0f32; nfft];
    re[..l].copy_from_slice(seg);
    fft(&mut re, &mut im);
    let mag: Vec<f32> = (0..nfft / 2).map(|b| re[b] * re[b] + im[b] * im[b]).collect();
    let mut cand: Vec<(f32, f32)> = (2..nfft / 2 - 1)
        .filter(|&b| b as f32 * bin_hz >= 25.0 && mag[b] >= mag[b - 1] && mag[b] > mag[b + 1])
        .map(|b| {
            let (a, v, g) = (mag[b - 1].max(1e-30).ln(), mag[b].max(1e-30).ln(), mag[b + 1].max(1e-30).ln());
            let den = a - 2.0 * v + g;
            let d = if den.abs() > 1e-9 {
                (0.5 * (a - g) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            ((b as f32 + d) * bin_hz, mag[b])
        })
        .collect();
    cand.sort_by(|a, b| b.1.total_cmp(&a.1));
    cand.truncate(3);
    let damp: Vec<Vec<f32>> = decays
        .iter()
        .map(|ms| {
            let k = (-1000f32.ln() / (ms * 0.001 * SR)).exp();
            let mut a = 1.0f32;
            (0..l)
                .map(|_| {
                    let v = a;
                    a *= k;
                    v
                })
                .collect()
        })
        .collect();
    let mut best = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &(f0, _) in &cand {
        for df in [-0.3f32, 0.0, 0.3] {
            let hz = f0 + df * bin_hz;
            if hz <= 20.0 {
                continue;
            }
            let w = std::f32::consts::TAU * hz / SR;
            let (cs, sn): (Vec<f32>, Vec<f32>) = (0..l).map(|i| ((w * i as f32).cos(), (w * i as f32).sin())).unzip();
            let xc: Vec<f32> = seg.iter().zip(&cs).map(|(x, c)| x * c).collect();
            let xs: Vec<f32> = seg.iter().zip(&sn).map(|(x, c)| x * c).collect();
            let c2: Vec<f32> = cs.iter().map(|c| c * c).collect();
            let s2: Vec<f32> = sn.iter().map(|c| c * c).collect();
            let csv: Vec<f32> = cs.iter().zip(&sn).map(|(c, s)| c * s).collect();
            for (di, d) in damp.iter().enumerate().take(decays.len()) {
                let (mut cc, mut ss, mut csx, mut pc, mut ps) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for i in 0..l {
                    let (e, e2) = (d[i], d[i] * d[i]);
                    cc += e2 * c2[i];
                    ss += e2 * s2[i];
                    csx += e2 * csv[i];
                    pc += e * xc[i];
                    ps += e * xs[i];
                }
                let det = cc * ss - csx * csx;
                if det.abs() < 1e-12 {
                    continue;
                }
                let a = (pc * ss - ps * csx) / det;
                let b = (ps * cc - pc * csx) / det;
                let gain = a * pc + b * ps;
                if gain > best.0 {
                    best = (gain, hz, decays[di], a, b);
                }
            }
        }
    }
    best
}

/// Fit struck modes to the hits of `r` (greedy over all hits: the damped
/// sine that removes the most energy, again and again), subtracting them
/// from `r`. One point list per hit, already rounded as written.
fn fit_rings(r: &mut [f32], o: &MatchOptions) -> Vec<Vec<[f32; 5]>> {
    let starts = hit_starts(r, o.max_hits);
    let win = (o.hit_window * SR) as usize;
    let decays: Vec<f32> = (0..24)
        .map(|i| (1.5 * 2f32.powf(i as f32 / 1.5) * 10.0).round() / 10.0)
        .filter(|d| *d <= o.hit_window * 1000.0 * o.hit_reach)
        .collect();
    let n = r.len();
    let span = |t0: usize| (t0, (t0 + win).min(n));
    let e0: Vec<f32> = starts
        .iter()
        .map(|&t0| {
            let (a, b) = span(t0);
            r[a..b].iter().map(|v| v * v).sum::<f32>()
        })
        .collect();
    let mut pts: Vec<Vec<[f32; 5]>> = vec![Vec::new(); starts.len()];
    let mut cache: Vec<Option<(f32, f32, f32, f32, f32)>> = starts
        .iter()
        .map(|&t0| {
            let (a, b) = span(t0);
            (b - a >= 96).then(|| best_mode(&r[a..b], &decays))
        })
        .collect();
    // Lazy: a hit a new mode overlaps is measured again only when it
    // comes up as the best.
    let mut stale = vec![false; starts.len()];
    loop {
        let Some((h, m)) = cache
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.map(|c| (i, c)))
            .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
        else {
            break;
        };
        if stale[h] {
            let (a, b) = span(starts[h]);
            cache[h] = Some(best_mode(&r[a..b], &decays));
            stale[h] = false;
            continue;
        }
        if m.0 < 0.02 * e0[h] || pts[h].len() >= o.hit_modes {
            cache[h] = None;
            continue;
        }
        let (_, hz, ms, a, b) = m;
        // a cos + b sin = amp cos(wt - phi), phi = atan2(b, a).
        let amp = (a * a + b * b).sqrt();
        let p = [
            (starts[h] as f32 / SR * 1e5).round() / 1e5,
            (hz * 100.0).round() / 100.0,
            (20.0 * amp.max(1e-9).log10() * 10.0).round() / 10.0,
            ms,
            (-b.atan2(a).to_degrees()).round(),
        ];
        let s0 = (p[0] * SR).round() as usize;
        let wave = ring_wave(p[1], 10f32.powf(p[2] / 20.0), p[3], p[4], r.len() - s0);
        let s1 = s0 + wave.len();
        for (v, w) in r[s0..].iter_mut().zip(wave) {
            *v -= w;
        }
        pts[h].push(p);
        for (i, &t0) in starts.iter().enumerate() {
            let (a, b) = span(t0);
            if a < s1 && b > s0 {
                stale[i] = true;
            }
        }
    }
    // A hit the modes explain only in part is noise: the shapes keep it.
    let mut kept = Vec::new();
    for (h, p) in pts.into_iter().enumerate() {
        let (a, b) = span(starts[h]);
        let left: f32 = r[a..b].iter().map(|v| v * v).sum();
        if !p.is_empty() && left <= (1.0 - o.hit_explained) * e0[h] {
            kept.push(p);
        }
    }
    kept
}

/// `hits`: struck modes found on an earlier try (they do not depend on
/// the layer split), filled in on the first.
fn match_once(target: &[f32], o: &MatchOptions, hear: bool, hits: &mut Option<Vec<Ring>>) -> Matched {
    let max = (super::MAX_SECONDS * SR) as usize;
    let heard = super::compare::audible(&target[..target.len().min(max)]);
    let x = &heard[..];
    let reference = Reference::new(x);
    let seconds = x.len() as f32 / SR;
    let hop = (o.hop * SR).round().max(1.0) as usize;
    let frames = x.len() / hop + 1;

    // The lows, sample by sample; the rest is written from what they leave.
    let wave = if hear {
        low_wave(&target[..x.len()], o.wave_hz, true)
    } else {
        low_wave(x, o.wave_hz, false)
    };
    let wave_y = wave.as_ref().map(|w| w.1.clone()).unwrap_or_else(|| vec![0.0; x.len()]);
    let rest = |y: &[f32]| -> Vec<f32> { y.iter().zip(&wave_y).map(|(a, b)| a - b).collect() };
    // What the wave leaves: from before hearing the wave holds the lows of
    // `x` in level but not in phase, so take them out of `x` as they are.
    let xr = if hear && wave.is_some() {
        x.iter().zip(low_part(x, o.wave_hz, false)).map(|(a, b)| a - b).collect()
    } else {
        rest(x)
    };

    // Tones.
    // Hits next: struck modes keep the waveform, and the tones and the
    // noise are fitted to what they leave, sample by sample.
    let mut rings = Vec::new();
    let mut struck = vec![0.0f32; x.len()];
    if o.max_hits > 0 {
        rings = hits
            .get_or_insert_with(|| {
                let mut r = xr.clone();
                fit_rings(&mut r, o).into_iter().map(|points| Ring { points, line: 0 }).collect()
            })
            .clone();
        for ring in &rings {
            super::spectral::render_ring(ring, &mut struck);
        }
    }
    let unstruck = |y: &[f32]| -> Vec<f32> { y.iter().zip(&struck).map(|(a, b)| a - b).collect() };
    let left = unstruck(x);
    let pk = all_peaks(&unstruck(&xr), hop, frames, o);
    let mut tracks = track(&pk, (0.04 / o.hop).ceil() as usize);
    tracks.sort_by(|a, b| {
        let e = |t: &Vec<(usize, f32, f32)>| t.iter().map(|p| 10f32.powf(p.2 / 10.0)).sum::<f32>();
        e(b).total_cmp(&e(a))
    });
    tracks.truncate(o.max_tones);
    let mut tones: Vec<Vec<[f32; 3]>> = tracks
        .iter()
        .map(|t| t.iter().map(|(k, hz, db)| [*k as f32 * o.hop, *hz, *db]).collect())
        .collect();

    // Noise: what the tones leave, written as one shape per layer (long
    // frames for the lows, short ones for the highs).
    let mut song = Song {
        length: Some(seconds),
        limit: false,
        waves: wave.map(|w| vec![w.0]).unwrap_or_default(),
        fit: o.fit,
        ..Song::default()
    };
    struct Layer {
        lo: f32,
        hi: f32,
        bands: usize,
        hop_s: f32,
        hop: usize,
        n: usize,
        frames: usize,
        edges: Vec<f32>,
        target_db: Vec<Vec<f32>>,
        rows: Vec<Vec<f32>>,
        env: Option<Envelope>,
    }
    let mut layers: Vec<Layer> = o
        .layers
        .iter()
        .map(|&(lo, hi, bands, hop_s)| {
            let hop = (hop_s * SR).round().max(1.0) as usize;
            let n = frame_len(hop);
            let frames = x.len() / hop + 1;
            let edges = band_edges(lo, hi, bands);
            let tp = power_frames(x, n, hop, frames);
            Layer {
                lo,
                hi,
                bands,
                hop_s,
                hop,
                n,
                frames,
                target_db: tp.iter().map(|p| band_db(p, n, &edges)).collect(),
                rows: Vec::new(),
                env: None,
                edges,
            }
        })
        .collect();
    let set = |song: &mut Song, tones: &[Vec<[f32; 3]>], layers: &[Layer]| {
        song.tones = tones
            .iter()
            .map(|t| Tone {
                points: t.clone(),
                line: 0,
            })
            .collect();
        song.shapes = layers
            .iter()
            .filter(|l| !l.rows.is_empty())
            .map(|l| Shape {
                at: 0.0,
                hop: l.hop_s,
                lo: l.lo,
                hi: l.hi,
                bands: l.bands,
                rows: l.rows.clone(),
                envelope: l.env.clone(),
                line: 0,
            })
            .collect();
    };
    set(&mut song, &tones, &layers);
    let tone_only = if tones.is_empty() && song.waves.is_empty() {
        vec![0.0; x.len()]
    } else {
        render_song(&song)
    };
    song.rings = rings;
    for l in layers.iter_mut() {
        let tp = power_frames(&left, l.n, l.hop, l.frames);
        let op = power_frames(&tone_only, l.n, l.hop, l.frames);
        l.rows = (0..l.frames)
            .map(|k| {
                let r: Vec<f32> = tp[k].iter().zip(&op[k]).map(|(a, b)| (a - b).max(a * 0.01)).collect();
                band_db(&r, l.n, &l.edges)
            })
            .collect();
    }

    // Render, measure, correct.
    for pass in 0..o.passes {
        set(&mut song, &tones, &layers);
        let y = render_song(&song);
        for l in layers.iter_mut() {
            let gp = power_frames(&y, l.n, l.hop, l.frames);
            for k in 0..l.frames {
                let got = band_db(&gp[k], l.n, &l.edges);
                for b in 0..l.bands {
                    // Add or remove the power that is missing or extra
                    // (in power, so tones under the noise are not
                    // corrected twice).
                    let (t, g) = (10f32.powf(l.target_db[k][b] / 10.0), 10f32.powf(got[b] / 10.0));
                    let r = 10f32.powf(l.rows[k][b] / 10.0);
                    let new = (r + 0.8 * (t - g)).max(r * 0.05).max(1e-14);
                    l.rows[k][b] = (10.0 * new.log10()).clamp(-140.0, 20.0);
                }
            }
        }
        // Tones: match each point's level to the recording's peak.
        if pass < 2 && !tones.is_empty() {
            let gp = all_peaks(&unstruck(&rest(&y)), hop, frames, o);
            for t in tones.iter_mut() {
                for p in t.iter_mut() {
                    let k = ((p[0] / o.hop).round() as usize).min(frames - 1);
                    let tol = (p[1] * 0.03).max(12.0);
                    if let Some(g) = gp[k]
                        .iter()
                        .filter(|q| (q.hz - p[1]).abs() < tol)
                        .max_by(|a, b| a.db.total_cmp(&b.db))
                    {
                        let want = pk[k]
                            .iter()
                            .filter(|q| (q.hz - p[1]).abs() < tol)
                            .map(|q| q.db)
                            .fold(f32::MIN, f32::max);
                        if want > f32::MIN {
                            p[2] += (want - g.db).clamp(-6.0, 6.0);
                        }
                    }
                }
            }
        }
    }
    // Round rows (0.5 dB) and floor silence.
    for l in layers.iter_mut() {
        for r in l.rows.iter_mut() {
            for v in r.iter_mut() {
                *v = if *v < -110.0 { -120.0 } else { (*v * 2.0).round() / 2.0 };
            }
        }
    }
    let tones: Vec<Vec<[f32; 3]>> = tones.iter().map(|t| simplify(t, 0.003, 0.75)).collect();
    set(&mut song, &tones, &layers);
    let mut rendered = render_song(&song);
    let mut comparison = reference.compare(&rendered);
    // Loudness over time: the shapes blur hits over their frame, so each
    // shape gets a fine gain curve that puts its hits and gaps back where
    // the recording has them (in its own band). Kept only when the whole
    // match gets closer.
    if o.envelope_hop > 0.0 && !layers.is_empty() {
        let hop = (o.envelope_hop * SR).round().max(1.0) as usize;
        let env = |y: &[f32]| -> Vec<f32> {
            (0..y.len().div_ceil(hop))
                .map(|k| {
                    let c = k * hop;
                    let (a, b) = (c.saturating_sub(hop), (c + hop).min(y.len()));
                    y[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a).max(1) as f32
                })
                .collect()
        };
        let targets: Vec<Vec<f32>> = layers.iter().map(|l| env(&band_pass(&xr, l.lo, l.hi))).collect();
        let mut trial = layers.iter().map(|l| l.env.clone()).collect::<Vec<_>>();
        for (i, t) in targets.iter().enumerate() {
            trial[i] = Some(Envelope {
                hop: hop as f32 / SR,
                db: vec![0.0; t.len()],
                line: 0,
            });
        }
        let saved: Vec<Option<Envelope>> = layers.iter().map(|l| l.env.clone()).collect();
        for _ in 0..2 {
            for (l, e) in layers.iter_mut().zip(&trial) {
                l.env = e.clone();
            }
            set(&mut song, &tones, &layers);
            let y = rest(&render_song(&song));
            for (i, l) in layers.iter().enumerate() {
                let ge = env(&band_pass(&y, l.lo, l.hi));
                let te = &targets[i];
                let top = te.iter().cloned().fold(0.0f32, f32::max).max(1e-12);
                let e = trial[i].as_mut().expect("envelope");
                for k in 0..te.len() {
                    let (t, g) = (te[k].max(top * 1e-8), ge.get(k).copied().unwrap_or(0.0).max(top * 1e-10));
                    e.db[k] = (e.db[k] + 10.0 * (t / g).log10()).clamp(-60.0, 12.0);
                }
            }
        }
        for (l, e) in layers.iter_mut().zip(trial) {
            l.env = e.map(|mut e| {
                e.db.iter_mut().for_each(|v| *v = (*v * 2.0).round() / 2.0);
                e
            });
        }
        set(&mut song, &tones, &layers);
        let y = render_song(&song);
        let c = reference.compare(&y);
        if c.similarity > comparison.similarity {
            rendered = y;
            comparison = c;
        } else {
            for (l, e) in layers.iter_mut().zip(saved) {
                l.env = e;
            }
            set(&mut song, &tones, &layers);
        }
    }
    // The gain curves move power between frames: settle the rows again
    // under them (kept only when that is closer).
    if layers.iter().any(|l| l.env.is_some()) {
        let saved: Vec<Vec<Vec<f32>>> = layers.iter().map(|l| l.rows.clone()).collect();
        for _ in 0..o.settle {
            set(&mut song, &tones, &layers);
            let y = render_song(&song);
            for l in layers.iter_mut() {
                let gp = power_frames(&y, l.n, l.hop, l.frames);
                for k in 0..l.frames {
                    let got = band_db(&gp[k], l.n, &l.edges);
                    for b in 0..l.bands {
                        let (t, g) = (10f32.powf(l.target_db[k][b] / 10.0), 10f32.powf(got[b] / 10.0));
                        let r = 10f32.powf(l.rows[k][b] / 10.0);
                        let new = (r + 0.5 * (t - g)).max(r * 0.05).max(1e-14);
                        l.rows[k][b] = ((20.0 * new.log10()).round() / 2.0).clamp(-140.0, 20.0);
                    }
                }
            }
        }
        set(&mut song, &tones, &layers);
        let y = render_song(&song);
        let c = reference.compare(&y);
        if c.similarity > comparison.similarity {
            rendered = y;
            comparison = c;
        } else {
            for (l, r) in layers.iter_mut().zip(saved) {
                l.rows = r;
            }
            set(&mut song, &tones, &layers);
        }
    }
    // Then one gain curve over everything, kept if it helps too.
    if o.envelope_hop > 0.0 {
        let hop = (o.envelope_hop * SR).round().max(1.0) as usize;
        let env = |y: &[f32]| -> Vec<f32> {
            (0..y.len().div_ceil(hop))
                .map(|k| {
                    let c = k * hop;
                    let (a, b) = (c.saturating_sub(hop), (c + hop).min(y.len()));
                    y[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a).max(1) as f32
                })
                .collect()
        };
        let te = env(&xr);
        let top = te.iter().cloned().fold(0.0f32, f32::max).max(1e-12);
        let mut e = Envelope {
            hop: hop as f32 / SR,
            db: vec![0.0; te.len()],
            line: 0,
        };
        let mut trial = song.clone();
        for _ in 0..2 {
            trial.envelope = Some(e.clone());
            let ge = env(&rest(&render_song(&trial)));
            for k in 0..te.len() {
                let (t, g) = (te[k].max(top * 1e-8), ge.get(k).copied().unwrap_or(0.0).max(top * 1e-10));
                e.db[k] = (e.db[k] + 10.0 * (t / g).log10()).clamp(-60.0, 12.0);
            }
        }
        e.db.iter_mut().for_each(|v| *v = (*v * 2.0).round() / 2.0);
        trial.envelope = Some(e);
        let y = render_song(&trial);
        let c = reference.compare(&y);
        if c.similarity > comparison.similarity {
            song = trial;
            rendered = y;
            comparison = c;
        }
    }
    // Folding peaks back (`limit fit`) only matters when the copy goes
    // over full scale; keep whichever way of fitting is closer.
    if o.fit {
        let mut trial = song.clone();
        trial.fit = false;
        let y = render_song(&trial);
        let c = reference.compare(&y);
        if c.similarity > comparison.similarity {
            song = trial;
            rendered = y;
            comparison = c;
        }
    }
    let source = write(&song, &comparison);
    Matched {
        source,
        tones: song.tones.len(),
        song,
        rendered,
        comparison,
    }
}

/// The song as Hum text.
pub fn write(song: &Song, c: &Comparison) -> String {
    let mut s = String::new();
    s += &format!(
        "// Written from a recording: {} tone(s) plus a noise shape. Match {:.0}/100 ({}).\n",
        song.tones.len(),
        c.similarity,
        c.summary
    );
    if let Some(l) = song.length {
        s += &format!("length {l:.3}\n");
    }
    if !song.limit {
        s += if song.fit { "limit fit\n" } else { "limit off\n" };
    }
    if let Some(e) = &song.envelope {
        write_envelope(&mut s, e);
    }
    for t in &song.tones {
        s += "tone:";
        for p in &t.points {
            s += &format!(" {:.3}:{:.1}:{:.1}", p[0], p[1], p[2]);
        }
        s += "\n";
    }
    for w in &song.waves {
        s += &format!("wave rate={} at={}\n", w.rate, w.at);
        for row in w.samples.chunks(30) {
            s += "~";
            for v in row {
                let t = format!("{v:.5}");
                let t = t.trim_end_matches('0').trim_end_matches('.');
                s += " ";
                s += if t == "-0" { "0" } else { t };
            }
            s += "\n";
        }
    }
    for r in &song.rings {
        s += "ring:";
        for p in &r.points {
            s += &format!(" {:.5}:{:.2}:{:.1}:{}:{:.0}", p[0], p[1], p[2], p[3], p[4]);
        }
        s += "\n";
    }
    for sh in &song.shapes {
        s += &format!(
            "shape hop={}ms lo={} hi={} bands={} at={}\n",
            ms(sh.hop),
            sh.lo,
            sh.hi,
            sh.bands,
            sh.at
        );
        let mut prev: Option<&Vec<f32>> = None;
        let mut rep = 0usize;
        let flush = |s: &mut String, rep: &mut usize| {
            if *rep > 0 {
                *s += &format!("~= {rep}\n");
                *rep = 0;
            }
        };
        for r in &sh.rows {
            if prev == Some(r) {
                rep += 1;
                continue;
            }
            flush(&mut s, &mut rep);
            s += "~";
            for v in r {
                if v.fract() == 0.0 {
                    s += &format!(" {v:.0}");
                } else {
                    s += &format!(" {v:.1}");
                }
            }
            s += "\n";
            prev = Some(r);
        }
        flush(&mut s, &mut rep);
        if let Some(e) = &sh.envelope {
            write_envelope(&mut s, e);
        }
    }
    s
}

/// Seconds as milliseconds, exact to the microsecond, without trailing zeros.
fn ms(s: f32) -> String {
    let v = format!("{:.3}", s * 1000.0);
    v.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn write_envelope(s: &mut String, e: &Envelope) {
    *s += &format!("envelope hop={}ms\n", ms(e.hop));
    for row in e.db.chunks(40) {
        *s += "~";
        for v in row {
            if v.fract() == 0.0 {
                *s += &format!(" {v:.0}");
            } else {
                *s += &format!(" {v:.1}");
            }
        }
        *s += "\n";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> Vec<f32> {
        let mut seed = 7u32;
        (0..(0.8 * SR) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = (seed >> 9) as f32 / (1u32 << 23) as f32 - 1.0;
                0.3 * (std::f32::consts::TAU * 440.0 * t).sin() * (-t * 4.0).exp() + 0.1 * n * (-t * 20.0).exp()
            })
            .collect()
    }

    #[test]
    fn a_recording_comes_back_close_and_the_text_renders_the_same() {
        let x = ring();
        let m = match_audio(&x, &MatchOptions::default());
        assert!(m.comparison.similarity > 80.0, "{}", m.comparison.summary);
        assert!(m.tones >= 1);
        // The written text is the sound: parsing and rendering it again
        // gives what the matcher measured.
        let song = crate::hum::parse(&m.source).expect("the written source parses");
        let again = render_song(&song);
        let c = crate::hum::compare::compare(&m.rendered, &again);
        assert!(c.similarity > 97.0, "{}", c.summary);
    }

    #[test]
    fn a_kick_keeps_its_thump_as_a_wave() {
        // A sub kick: a sine gliding 110 -> 40 Hz, falling fast.
        let mut ph = 0.0f32;
        let x: Vec<f32> = (0..(0.4 * SR) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                ph += (40.0 + 70.0 * (-t * 30.0).exp()) / SR;
                0.8 * (std::f32::consts::TAU * ph).sin() * (-t * 9.0).exp()
            })
            .collect();
        let m = match_audio(&x, &MatchOptions::default());
        assert!(m.comparison.similarity > 90.0, "{}", m.comparison.summary);
        assert!(m.source.contains("\nwave rate="), "{}", &m.source[..300]);
        let song = crate::hum::parse(&m.source).expect("the written source parses");
        let c = crate::hum::compare::compare(&m.rendered, &render_song(&song));
        assert!(c.similarity > 97.0, "{}", c.summary);
    }

    #[test]
    fn a_knock_is_found_as_struck_modes_and_ring_lines_render_it() {
        let mut x = vec![0.0f32; (0.3 * SR) as usize];
        let s0 = (0.05 * SR) as usize;
        let w = super::super::spectral::ring_wave(180.0, 0.4, 40.0, 30.0, x.len() - s0);
        x[s0..].iter_mut().zip(&w).for_each(|(o, v)| *o += v);
        let e: f32 = x.iter().map(|v| v * v).sum();
        let mut r = x.clone();
        let hits = fit_rings(&mut r, &MatchOptions::default());
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!((hits[0][0][1] - 180.0).abs() < 3.0, "{hits:?}");
        let left: f32 = r.iter().map(|v| v * v).sum();
        assert!(left < 0.1 * e, "{left} of {e}");
        // The written line renders the same knock.
        let song = crate::hum::parse("length 0.3\nlimit off\nring: 0.05:180:-7.96:40:30\n").expect("parses");
        assert_eq!(song.rings.len(), 1);
        let y = render_song(&song);
        let c = crate::hum::compare::compare(&x, &y);
        assert!(c.similarity > 97.0, "{}", c.summary);
    }

    #[test]
    fn compare_ranks_a_copy_above_a_different_sound() {
        let x = ring();
        let same = crate::hum::compare::compare(&x, &x);
        assert!(same.similarity > 99.0, "{}", same.summary);
        let other: Vec<f32> = (0..x.len())
            .map(|i| 0.3 * (std::f32::consts::TAU * 1200.0 * i as f32 / SR).sin())
            .collect();
        let diff = crate::hum::compare::compare(&x, &other);
        assert!(diff.similarity < 60.0, "{}", diff.summary);
    }
}
