//! Turning a [`Song`] into samples: every note is synthesised from its
//! voice (sources, filters, envelopes, pitch movement), each part is
//! summed on its own (a stem) through its voice's effects, then mixed,
//! given the master room and a limiter so it never clips.

use serde::Serialize;

use super::ast::*;
use super::parse::HumError;
use super::theory::midi_hz;
use crate::RATE;

const SR: f32 = RATE as f32;
/// Loudest sample after the limiter (-1 dBFS).
pub const CEILING: f32 = 0.891;

/// A note as it was played, for reports.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Played {
    /// Seconds from the start.
    pub t: f32,
    /// Held for, seconds.
    pub dur: f32,
    pub midi: f32,
    pub vel: f32,
    pub part: String,
    pub voice: String,
    pub section: String,
    /// Bar in the whole song (from 1) and beat in the bar (from 1).
    pub bar: u32,
    pub beat: f32,
    /// Plays the voice's own note (a drum hit).
    pub hit: bool,
}

/// Rendered audio.
#[derive(Clone, Debug, Default)]
pub struct Rendered {
    /// Mono at [`RATE`].
    pub samples: Vec<f32>,
    /// Each part alone (after its effects and volume, before the master).
    pub stems: Vec<(String, Vec<f32>)>,
    pub played: Vec<Played>,
    /// How much the limiter had to pull down the loudest moment, dB.
    pub limited_db: f32,
    /// Share of the time (0-1) the limiter held the mix 2 dB or more down.
    pub squashed: f32,
    /// Loudness before the limiter (peak), for reports.
    pub peak_before: f32,
    /// The real recordings its takes played (for credits).
    pub takes: Vec<super::takes::UsedTake>,
}

/// Render a song. Errors: a part or event names a voice that does not
/// exist, or the song is too long. Takes (real recordings) need
/// [`render_with`] and a loader.
pub fn render(song: &Song) -> Result<Rendered, Vec<HumError>> {
    render_with(song, &super::takes::NoTakes)
}

/// Render a song whose takes are found by `loader`.
pub fn render_with(song: &Song, loader: &dyn super::takes::TakeLoader) -> Result<Rendered, Vec<HumError>> {
    if !song.voices.iter().any(|v| v.take.is_some()) {
        return render_resolved(song, &super::takes::Prepared::default());
    }
    let (song, prepared) = super::takes::resolve(song, loader)?;
    render_resolved(&song, &prepared)
}

/// Render a song whose takes are loaded and cut ([`super::takes::resolve`]).
pub fn render_resolved(song: &Song, prepared: &super::takes::Prepared) -> Result<Rendered, Vec<HumError>> {
    let mut errors = Vec::new();
    for s in &song.sections {
        for p in &s.parts {
            if song.voice(&p.voice).is_none() {
                errors.push(HumError {
                    line: p.line,
                    message: format!(
                        "part '{}' plays voice '{}', which is not defined; add 'voice {} = pluck' (or another built-in)",
                        p.name, p.voice, p.voice
                    ),
                });
            }
        }
    }
    for e in &song.events {
        match song.voice(&e.voice) {
            None => errors.push(HumError {
                line: e.line,
                message: format!("no voice '{}'", e.voice),
            }),
            Some(v) if e.length <= 0.0 && v.take.is_none() => errors.push(HumError {
                line: e.line,
                message: format!(
                    "'{}' is a voice, not a take: give the length, 'at {} {} x 0.3'",
                    e.voice, e.seconds, e.voice
                ),
            }),
            _ => {}
        }
    }
    for v in &song.voices {
        if v.take.is_some() && !prepared.cuts.contains_key(&v.name) {
            errors.push(HumError {
                line: v.line,
                message: format!(
                    "take '{}' plays a recording, and this render has no sound library: write the sound with sound_write",
                    v.name
                ),
            });
        }
    }
    let score = song.length.map(|l| l as f64).unwrap_or_else(|| song.score_seconds());
    if score > super::MAX_SECONDS as f64 + 1e-6 {
        errors.push(HumError {
            line: 1,
            message: format!(
                "the song lasts {score:.1} s; a sound is at most {} s. Use fewer bars, a faster tempo, or loop a shorter piece",
                super::MAX_SECONDS
            ),
        });
    }
    if score <= 0.0 {
        errors.push(HumError {
            line: 1,
            message: "nothing plays: add a part with bars ('lead: | C4 E4 G4 C5 |') or an 'at' event".into(),
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // Lay out every note.
    let bs = song.beat_seconds();
    let bar_beats = song.bar_beats();
    struct Bus<'a> {
        name: String,
        voice: &'a Voice,
        vol: f32,
        notes: Vec<(f64, f64, Vec<f32>, f32, bool)>,
    }
    let mut buses: Vec<Bus> = Vec::new();
    let mut played = Vec::new();
    let mut sec_start = 0.0f64;
    let mut bar_base = 0u32;
    for &si in &song.order {
        let sec = &song.sections[si];
        let sec_beats = sec.bars() as f64 * bar_beats;
        for p in &sec.parts {
            let voice = song.voice(&p.voice).expect("checked");
            let bi = match buses.iter().position(|b| b.name == p.name) {
                Some(i) => i,
                None => {
                    buses.push(Bus {
                        name: p.name.clone(),
                        voice,
                        vol: db(p.vol_db + voice.level_db),
                        notes: Vec::new(),
                    });
                    buses.len() - 1
                }
            };
            let part_beats = p.bars as f64 * bar_beats;
            if part_beats <= 0.0 {
                continue;
            }
            let mut rep = 0.0;
            while rep < sec_beats - 1e-9 {
                for st in &p.steps {
                    let beat = rep + st.beat;
                    if beat >= sec_beats - 1e-9 {
                        continue;
                    }
                    let b = swing(beat, song.swing);
                    let t = sec_start + b * bs;
                    let dur = (st.beats * st.gate as f64 * bs).max(0.005);
                    let notes = if st.hit { vec![voice.note] } else { st.notes.clone() };
                    for n in &notes {
                        played.push(Played {
                            t: t as f32,
                            dur: dur as f32,
                            midi: *n,
                            vel: st.vel,
                            part: p.name.clone(),
                            voice: voice.name.clone(),
                            section: sec.name.clone(),
                            bar: bar_base + (beat / bar_beats) as u32 + 1,
                            beat: (beat % bar_beats) as f32 + 1.0,
                            hit: st.hit,
                        });
                    }
                    buses[bi].notes.push((t, dur, notes, st.vel, st.hit));
                }
                rep += part_beats;
            }
        }
        sec_start += sec_beats * bs;
        bar_base += sec.bars();
    }
    for e in &song.events {
        let voice = song.voice(&e.voice).expect("checked");
        let name = format!("at:{}", e.voice);
        let bi = match buses.iter().position(|b| b.name == name) {
            Some(i) => i,
            None => {
                buses.push(Bus {
                    name: name.clone(),
                    voice,
                    vol: db(voice.level_db),
                    notes: Vec::new(),
                });
                buses.len() - 1
            }
        };
        let notes = if e.hit { vec![voice.note] } else { e.notes.clone() };
        for n in &notes {
            played.push(Played {
                t: e.seconds,
                dur: e.length,
                midi: *n,
                vel: e.vel,
                part: name.clone(),
                voice: voice.name.clone(),
                section: String::new(),
                bar: 0,
                beat: 0.0,
                hit: e.hit,
            });
        }
        buses[bi].notes.push((e.seconds as f64, e.length as f64, notes, e.vel, e.hit));
    }
    played.sort_by(|a, b| a.t.total_cmp(&b.t));

    // Render with room for tails.
    let tail = 3.0f64;
    let total = ((score + tail).min(super::MAX_SECONDS as f64 + tail) * SR as f64) as usize;
    let mut mix = vec![0.0f32; total];
    let mut stems = Vec::new();
    for (bi, bus) in buses.iter().enumerate() {
        let mut buf = vec![0.0f32; total];
        let mut prev_midi: Option<(f32, f64)> = None;
        if let (Some(tk), Some(cuts)) = (&bus.voice.take, prepared.cuts.get(&bus.voice.name)) {
            let mut hit = 0usize;
            for (t, dur, notes, vel, _hit) in &bus.notes {
                for n in notes {
                    if !cuts.is_empty() {
                        let (which, cents, db_off) = super::takes::pick(tk, cuts.len(), song.seed, &bus.name, hit);
                        take_note(
                            bus.voice,
                            tk,
                            &cuts[which],
                            *n + cents / 100.0,
                            *vel,
                            *dur as f32,
                            db(db_off),
                            &mut buf,
                            (*t * SR as f64) as usize,
                        );
                    }
                    hit += 1;
                }
            }
        }
        for (ni, (t, dur, notes, vel, _hit)) in bus.notes.iter().enumerate() {
            if bus.voice.take.is_some() {
                break;
            }
            let glide_from = match prev_midi {
                Some((m, end)) if bus.voice.pitch.glide > 0.0 && *t - end < 0.06 => Some(m),
                _ => None,
            };
            for (k, n) in notes.iter().enumerate() {
                let seed = (bi as u32).wrapping_mul(7919) ^ (ni as u32).wrapping_mul(104_729) ^ (k as u32).wrapping_mul(31);
                note(
                    bus.voice,
                    *n,
                    *vel,
                    *dur as f32,
                    glide_from,
                    seed,
                    &mut buf,
                    (*t * SR as f64) as usize,
                );
            }
            if let Some(last) = notes.last() {
                prev_midi = Some((*last, *t + *dur));
            }
        }
        // Block DC (pulse waves are lopsided): a 10 Hz high-pass.
        let r = 1.0 - std::f32::consts::TAU * 10.0 / SR;
        let (mut px, mut py) = (0.0f32, 0.0f32);
        for v in buf.iter_mut() {
            let y = *v - px + r * py;
            px = *v;
            py = y;
            *v = y;
        }
        let tempo_s = bs as f32;
        for fx in &bus.voice.fx {
            apply_fx(fx, &mut buf, tempo_s, bi as u32);
        }
        apply_curve(&bus.voice.curve, &mut buf);
        for x in buf.iter_mut() {
            *x *= bus.vol * 0.5;
        }
        for (m, x) in mix.iter_mut().zip(&buf) {
            *m += x;
        }
        stems.push((bus.name.clone(), buf));
    }
    // The exact layer: written tones and noise shapes.
    for t in &song.tones {
        super::spectral::render_tone(t, &mut mix);
    }
    for r in &song.rings {
        super::spectral::render_ring(r, &mut mix);
    }
    for (i, s) in song.shapes.iter().enumerate() {
        match &s.envelope {
            None => super::spectral::render_shape(s, i as u64 + 1, &mut mix),
            Some(e) => {
                let mut own = vec![0.0f32; mix.len()];
                super::spectral::render_shape(s, i as u64 + 1, &mut own);
                let start = ((s.at * crate::RATE as f32).round() as usize).min(own.len());
                super::spectral::apply_envelope(e, &mut own[start..]);
                for (m, x) in mix.iter_mut().zip(&own) {
                    *m += x;
                }
            }
        }
    }
    if let Some(e) = &song.envelope {
        super::spectral::apply_envelope(e, &mut mix);
    }
    // Waves are written exactly: no gain curve changes them.
    for w in &song.waves {
        super::spectral::render_wave(w, &mut mix);
    }
    if song.reverb > 0.0 {
        apply_fx(
            &Fx::Reverb {
                amount: song.reverb,
                size: 0.7,
            },
            &mut mix,
            0.5,
            99,
        );
    }
    if let Some((lo, hi)) = song.band {
        band_limit(&mut mix, lo, hi);
    }
    if let Some(eq) = &song.eq {
        apply_fx(eq, &mut mix, 0.5, 98);
    }
    if !song.bright.is_empty() {
        // Split at about 2 kHz; the top follows the curve.
        let a = 1.0 - (-std::f32::consts::TAU * 2000.0 / SR).exp();
        let mut gains = vec![1.0f32; mix.len()];
        apply_curve(&song.bright, &mut gains);
        let mut low = 0.0f32;
        for (v, g) in mix.iter_mut().zip(gains) {
            low += a * (*v - low);
            *v = low + (*v - low) * g;
        }
    }
    apply_curve(&song.curve, &mut mix);
    let g = db(song.gain_db);
    for x in mix.iter_mut() {
        *x *= g;
    }

    // Length: loops wrap their tail onto the start; one-shots end when
    // they fall silent.
    let len = (score * SR as f64) as usize;
    let (mut out, stems) = if song.looped {
        let wrap = |v: &Vec<f32>| {
            let mut o = v[..len.min(v.len())].to_vec();
            for (i, x) in v.iter().enumerate().skip(len) {
                o[(i - len) % len] += x;
            }
            o
        };
        (wrap(&mix), stems.iter().map(|(n, s)| (n.clone(), wrap(s))).collect::<Vec<_>>())
    } else {
        let end = if song.length.is_some() {
            len
        } else {
            let thr = 0.0005;
            let last = mix.iter().rposition(|x| x.abs() > thr).map(|i| i + 1).unwrap_or(len);
            last.max(len).min((super::MAX_SECONDS * SR) as usize)
        };
        let cut = |v: &Vec<f32>| {
            let mut o = v[..end.min(v.len())].to_vec();
            // A short fade so the end never clicks.
            let f = (0.01 * SR) as usize;
            let n = o.len();
            for i in 0..f.min(n) {
                o[n - 1 - i] *= i as f32 / f as f32;
            }
            o
        };
        (cut(&mix), stems.iter().map(|(n, s)| (n.clone(), cut(s))).collect())
    };
    let peak_before = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let (limited_db, squashed) = if song.limit {
        limit(&mut out)
    } else {
        if song.fit {
            super::spectral::fit_peaks(&mut out, 1.0);
        }
        for v in out.iter_mut() {
            *v = v.clamp(-1.0, 1.0);
        }
        (0.0, 0.0)
    };
    Ok(Rendered {
        samples: out,
        stems,
        played,
        limited_db,
        squashed,
        peak_before,
        takes: prepared.used.clone(),
    })
}

/// A voice's loudness curve over the sound's time (dB, joined in dB).
fn apply_curve(curve: &[(f32, f32)], x: &mut [f32]) {
    if curve.is_empty() {
        return;
    }
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / SR;
        let k = curve.partition_point(|p| p.0 <= t);
        let d = if k == 0 {
            curve[0].1
        } else if k == curve.len() {
            curve[k - 1].1
        } else {
            let (a, b) = (curve[k - 1], curve[k]);
            let f = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 1.0 };
            a.1 + (b.1 - a.1) * f
        };
        *v *= db(d);
    }
}

/// Keep only `lo`..`hi` Hz: 24 dB an octave each side (two Butterworth
/// sections), `lo` 0 = no high-pass.
fn band_limit(x: &mut [f32], lo: f32, hi: f32) {
    fn biquad(x: &mut [f32], b: [f32; 3], a: [f32; 2]) {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for v in x.iter_mut() {
            let y = b[0] * *v + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
            x2 = x1;
            x1 = *v;
            y2 = y1;
            y1 = y;
            *v = y;
        }
    }
    // Q of the two sections of a 4th-order Butterworth.
    for q in [0.541_196_1f32, 1.306_563] {
        if hi < SR * 0.49 {
            let w = std::f32::consts::TAU * hi / SR;
            let (c, al) = (w.cos(), w.sin() / (2.0 * q));
            let a0 = 1.0 + al;
            let b = (1.0 - c) / 2.0 / a0;
            biquad(x, [b, 2.0 * b, b], [-2.0 * c / a0, (1.0 - al) / a0]);
        }
        if lo > 0.0 {
            let w = std::f32::consts::TAU * lo / SR;
            let (c, al) = (w.cos(), w.sin() / (2.0 * q));
            let a0 = 1.0 + al;
            let b = (1.0 + c) / 2.0 / a0;
            biquad(x, [b, -2.0 * b, b], [-2.0 * c / a0, (1.0 - al) / a0]);
        }
    }
}

fn db(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

/// Delay off-beats: eighths by `swing` of half a beat, sixteenths by a
/// quarter.
fn swing(beat: f64, swing: f32) -> f64 {
    if swing <= 0.0 {
        return beat;
    }
    let frac = beat.fract();
    let s = swing as f64;
    if (frac - 0.5).abs() < 1e-6 {
        beat + s * 0.5
    } else if (frac - 0.25).abs() < 1e-6 || (frac - 0.75).abs() < 1e-6 {
        beat + s * 0.25
    } else {
        beat
    }
}

/// A look-ahead peak limiter to [`CEILING`]: the gain falls smoothly
/// over 5 ms before a peak and recovers over 80 ms. Returns the most it
/// pulled down, dB.
/// Pull peaks under the ceiling: (most pulled down, dB; share of the time
/// held 2 dB or more down).
fn limit(x: &mut [f32]) -> (f32, f32) {
    let n = x.len();
    let look = (0.005 * SR) as usize;
    let need: Vec<f32> = x.iter().map(|v| if v.abs() > CEILING { CEILING / v.abs() } else { 1.0 }).collect();
    if need.iter().all(|g| *g >= 1.0) {
        return (0.0, 0.0);
    }
    // Lowest need over [o, o + look].
    let mut h = vec![1.0f32; n];
    let mut dq: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    for i in 0..n + look {
        if i < n {
            while dq.back().is_some_and(|&j| need[j] >= need[i]) {
                dq.pop_back();
            }
            dq.push_back(i);
        }
        if i >= look {
            let o = i - look;
            while dq.front().is_some_and(|&j| j < o) {
                dq.pop_front();
            }
            h[o] = dq.front().map(|&j| need[j]).unwrap_or(1.0);
        }
    }
    // Average over the last `look` samples: a ramp that reaches each
    // peak's gain exactly at the peak; then a slow release.
    let rel = (-1.0 / (0.08 * SR)).exp();
    let mut sum = 0.0f64;
    let mut g = 1.0f32;
    let mut most = 1.0f32;
    let mut held = 0usize;
    for i in 0..n {
        sum += h[i] as f64;
        if i > look {
            sum -= h[i - look - 1] as f64;
        }
        let cnt = (i.min(look) + 1) as f64;
        // Before the window is full, count the missing samples as 1.
        let avg = ((sum + (look + 1) as f64 - cnt) / (look + 1) as f64) as f32;
        let target = avg;
        g = if target < g { target } else { target + (g - target) * rel };
        x[i] = (x[i] * g).clamp(-CEILING, CEILING);
        most = most.min(g);
        if g < 0.794 {
            held += 1;
        }
    }
    (-20.0 * most.log10(), held as f32 / n.max(1) as f32)
}

// ---- One note -----------------------------------------------------------

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        // xorshift32
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// A topology-preserving state-variable filter.
#[derive(Default, Clone, Copy)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Returns (low, band, high).
    fn tick(&mut self, x: f32, g: f32, k: f32) -> (f32, f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - k * v1 - v2)
    }
}

/// Envelope level of an ADSR at `t` for a note released at `off`.
fn adsr(e: &Adsr, t: f32, off: f32) -> f32 {
    let a = e.a.max(0.001);
    let held = |t: f32| -> f32 {
        if t < a {
            t / a
        } else {
            let d = e.d.max(0.001);
            e.s + (1.0 - e.s) * (-(t - a) * 4.6 / d).exp()
        }
    };
    if t < off {
        held(t)
    } else {
        let r = e.r.max(0.003);
        let l = held(off);
        let u = (t - off) / r;
        if u >= 1.0 {
            0.0
        } else {
            l * (-(u * 4.6)).exp() * (1.0 - u).clamp(0.0, 1.0).powf(0.25)
        }
    }
}

/// How long a note sounds, seconds (held + release, or the natural decay
/// of a percussive envelope).
fn note_seconds(v: &Voice, dur: f32) -> f32 {
    let e = &v.amp;
    let held = if e.s < 0.001 { dur.min(e.a + e.d * 1.6) } else { dur };
    held + e.r.max(0.003)
}

#[allow(clippy::too_many_arguments)]
fn note(v: &Voice, midi: f32, vel: f32, dur: f32, glide_from: Option<f32>, seed: u32, out: &mut [f32], start: usize) {
    if v.oscs.is_empty() {
        return;
    }
    let len = (note_seconds(v, dur) * SR) as usize;
    let mut rng = Rng(seed.wrapping_mul(2_654_435_761).max(1));
    // Per oscillator, per unison copy: phases.
    struct OscState {
        phases: Vec<f32>,
        mod_phases: Vec<f32>,
        lp: f32,
        hp_lp: f32,
        pink: [f32; 3],
        brown: f32,
    }
    let mut st: Vec<OscState> = v
        .oscs
        .iter()
        .map(|o| OscState {
            phases: (0..o.unison)
                .map(|i| if o.unison > 1 { (rng.next() + 1.0) * 0.5 } else { i as f32 * 0.0 })
                .collect(),
            mod_phases: vec![0.0; o.unison as usize],
            lp: 0.0,
            hp_lp: 0.0,
            pink: [0.0; 3],
            brown: 0.0,
        })
        .collect();
    let mut filters: Vec<Svf> = vec![Svf::default(); v.filters.len()];
    let mut fcoef: Vec<(f32, f32)> = vec![(0.0, 0.0); v.filters.len()];
    let amp = vel.powf(1.4);
    let p = &v.pitch;
    let total_level: f32 = v.oscs.iter().map(|o| o.level).sum::<f32>().max(1.0);
    for i in 0..len {
        let idx = start + i;
        if idx >= out.len() {
            break;
        }
        let t = i as f32 / SR;
        // Pitch.
        let mut m = midi;
        if p.from != 0.0 && t < p.time {
            let x = 1.0 - t / p.time;
            m += p.from * x * x;
        }
        if p.slide != 0.0 {
            // Keeps going through the release, up to twice the slide.
            m += p.slide * (t / dur.max(0.01)).min(2.0);
        }
        if p.jump != 0.0 && t >= p.jump_at {
            m += p.jump;
        }
        if p.vib_depth != 0.0 && p.vib_rate > 0.0 {
            m += p.vib_depth * (std::f32::consts::TAU * p.vib_rate * t).sin() * (t / 0.15).min(1.0);
        }
        if !p.arp.is_empty() && p.arp_rate > 0.0 {
            m += p.arp[(t / p.arp_rate) as usize % p.arp.len()];
        }
        if let Some(g) = glide_from
            && t < p.glide
        {
            m += (g - midi) * (1.0 - t / p.glide);
        }
        let mut s = 0.0f32;
        for (o, os) in v.oscs.iter().zip(st.iter_mut()) {
            let base = match o.fixed {
                // Fixed sources follow the pitch envelope, not the note.
                Some(hz) => hz * ((m - midi) / 12.0).exp2(),
                None => midi_hz(m + o.oct * 12.0 + o.semi + o.cents / 100.0),
            };
            let mut x = 0.0f32;
            if o.wave.is_noise() {
                let w = rng.next();
                x = match o.wave {
                    Wave::Pink => {
                        os.pink[0] = 0.99765 * os.pink[0] + w * 0.099_046;
                        os.pink[1] = 0.963 * os.pink[1] + w * 0.296_516_4;
                        os.pink[2] = 0.57 * os.pink[2] + w * 1.052_691_3;
                        (os.pink[0] + os.pink[1] + os.pink[2] + w * 0.1848) * 0.25
                    }
                    Wave::Brown => {
                        os.brown = (os.brown + w * 0.04).clamp(-1.0, 1.0) * 0.998;
                        os.brown * 2.5
                    }
                    _ => w,
                };
            } else {
                let n = o.unison as usize;
                let fm_env = if o.fm_decay > 0.0 { (-t * 4.6 / o.fm_decay).exp() } else { 1.0 };
                for u in 0..n {
                    let spread = if n > 1 { (u as f32 / (n - 1) as f32 - 0.5) * o.detune } else { 0.0 };
                    let f = (base * (spread / 1200.0).exp2()).min(SR * 0.45);
                    let dt = f / SR;
                    let mut ph = os.phases[u];
                    if o.fm_index > 0.0 {
                        let mp = os.mod_phases[u];
                        let modv = (std::f32::consts::TAU * mp).sin();
                        os.mod_phases[u] = (mp + f * o.fm_ratio / SR).fract();
                        ph = (ph + o.fm_index * fm_env * modv / std::f32::consts::TAU).rem_euclid(1.0);
                    }
                    let y = match o.wave {
                        Wave::Sine => (std::f32::consts::TAU * ph).sin(),
                        Wave::Tri => 1.0 - 4.0 * (ph - 0.5).abs(),
                        Wave::Saw => 2.0 * ph - 1.0 - blep(ph, dt),
                        Wave::Square | Wave::Pulse => {
                            let pw = o.pw;
                            let sq = if ph < pw { 1.0 } else { -1.0 };
                            sq + blep(ph, dt) - blep((ph + 1.0 - pw).fract(), dt)
                        }
                        _ => 0.0,
                    };
                    x += y;
                    os.phases[u] = (os.phases[u] + dt).fract();
                }
                x /= (n as f32).sqrt();
            }
            if o.lp > 0.0 {
                let a = 1.0 - (-std::f32::consts::TAU * o.lp / SR).exp();
                os.lp += a * (x - os.lp);
                x = os.lp;
            }
            if o.hp > 0.0 {
                let a = 1.0 - (-std::f32::consts::TAU * o.hp / SR).exp();
                os.hp_lp += a * (x - os.hp_lp);
                x -= os.hp_lp;
            }
            if o.decay > 0.0 {
                x *= (-t * 4.6 / o.decay).exp();
            }
            s += x * o.level;
        }
        s /= total_level;
        s = voice_filters(v, &mut filters, &mut fcoef, i, t, midi, vel, s);
        out[idx] += s * adsr(&v.amp, t, dur) * amp;
    }
}

/// A voice's filters on one sample of a note (coefficients every 16
/// samples).
#[allow(clippy::too_many_arguments)]
#[inline]
fn voice_filters(v: &Voice, filters: &mut [Svf], fcoef: &mut [(f32, f32)], i: usize, t: f32, midi: f32, vel: f32, mut s: f32) -> f32 {
    {
        for (fi, f) in v.filters.iter().enumerate() {
            if i.is_multiple_of(16) {
                let fenv = if f.env != 0.0 {
                    let a = f.a.max(0.0005);
                    let e = if t < a { t / a } else { (-(t - a) * 4.6 / f.d.max(0.001)).exp() };
                    f.env * e
                } else {
                    0.0
                };
                let oct = fenv + f.key * (midi - 60.0) / 12.0 + 0.5 * (vel - 0.8);
                let fc = (f.cut * oct.exp2()).clamp(20.0, SR * 0.45);
                let g = (std::f32::consts::PI * fc / SR).tan();
                let k = 2.0 - 1.96 * f.res;
                fcoef[fi] = (g, k);
            }
            let (g, k) = fcoef[fi];
            let (lo, band, hi) = filters[fi].tick(s, g, k);
            s = match f.kind {
                FilterKind::Lp => lo,
                FilterKind::Hp => hi,
                FilterKind::Bp => band * k,
                FilterKind::Notch => lo + hi,
            };
        }
    }
    s
}

/// One hit of a take: its cut read at the note's speed (the voice's
/// `note` plays it as recorded; pitch moves change the speed), through
/// the voice's filters and envelope.
#[allow(clippy::too_many_arguments)]
fn take_note(v: &Voice, tk: &Take, cut: &[f32], midi: f32, vel: f32, dur: f32, gain: f32, out: &mut [f32], start: usize) {
    let base = tk.speed as f64 * ((tk.semi as f64) / 12.0).exp2();
    let mut filters: Vec<Svf> = vec![Svf::default(); v.filters.len()];
    let mut fcoef: Vec<(f32, f32)> = vec![(0.0, 0.0); v.filters.len()];
    // At the default velocity (0.8) a take plays at its `norm` level: the
    // half every voice is mixed at is given back.
    let amp = (vel / 0.8).powf(1.4) * 2.0 * gain;
    let p = &v.pitch;
    let end = dur + v.amp.r.max(0.003);
    let mut pos = 0.0f64;
    let mut i = 0usize;
    while pos < cut.len() as f64 {
        let idx = start + i;
        if idx >= out.len() {
            break;
        }
        let t = i as f32 / SR;
        if t >= end {
            break;
        }
        let mut m = midi;
        if p.from != 0.0 && t < p.time {
            let x = 1.0 - t / p.time;
            m += p.from * x * x;
        }
        if p.slide != 0.0 {
            m += p.slide * (t / dur.max(0.01)).min(2.0);
        }
        if p.jump != 0.0 && t >= p.jump_at {
            m += p.jump;
        }
        if p.vib_depth != 0.0 && p.vib_rate > 0.0 {
            m += p.vib_depth * (std::f32::consts::TAU * p.vib_rate * t).sin() * (t / 0.15).min(1.0);
        }
        if !p.arp.is_empty() && p.arp_rate > 0.0 {
            m += p.arp[(t / p.arp_rate) as usize % p.arp.len()];
        }
        let s = super::takes::read(cut, pos);
        let s = voice_filters(v, &mut filters, &mut fcoef, i, t, midi, vel, s);
        out[idx] += s * adsr(&v.amp, t, dur) * amp;
        pos += base * (((m - v.note) as f64) / 12.0).exp2();
        i += 1;
    }
}

// ---- Effects ------------------------------------------------------------

fn apply_fx(fx: &Fx, x: &mut [f32], beat_s: f32, seed: u32) {
    match *fx {
        Fx::Drive { amount } => {
            let g = 1.0 + amount * 8.0;
            let norm = g.tanh() * (1.0 + amount * 1.5);
            for v in x.iter_mut() {
                *v = (g * *v).tanh() / norm;
            }
        }
        Fx::Crush { bits, rate } => {
            let q = 2f32.powf(bits - 1.0);
            let hold = if rate > 0.0 { (SR / rate).max(1.0) } else { 1.0 };
            let mut acc = 0.0f32;
            let mut held = 0.0f32;
            for v in x.iter_mut() {
                acc += 1.0;
                if acc >= hold {
                    acc -= hold;
                    held = (*v * q).round() / q;
                }
                *v = held;
            }
        }
        Fx::Delay { seconds, feedback, mix } => {
            let secs = if seconds < 0.0 { -seconds * beat_s } else { seconds };
            let d = ((secs * SR) as usize).max(1);
            let mut buf = vec![0.0f32; d];
            let mut damp = 0.0f32;
            for (i, v) in x.iter_mut().enumerate() {
                let j = i % d;
                let echo = buf[j];
                damp += 0.35 * (echo - damp);
                buf[j] = *v + damp * feedback;
                *v += echo * mix;
            }
        }
        Fx::Chorus { amount } => {
            let max = (0.03 * SR) as usize;
            let mut buf = vec![0.0f32; max];
            for (i, v) in x.iter_mut().enumerate() {
                buf[i % max] = *v;
                let t = i as f32 / SR;
                let mut wet = 0.0;
                for (k, rate) in [0.6f32, 0.83].iter().enumerate() {
                    let ms = 12.0 + 4.0 * (std::f32::consts::TAU * rate * t + k as f32 * 1.7).sin();
                    let dl = ms * 0.001 * SR;
                    let pos = i as f32 - dl;
                    if pos >= 0.0 {
                        let a = pos.floor() as usize;
                        let fr = pos - a as f32;
                        let s0 = buf[a % max];
                        let s1 = buf[(a + 1) % max];
                        wet += s0 + (s1 - s0) * fr;
                    }
                }
                *v = *v * (1.0 - amount * 0.3) + wet * 0.5 * amount;
            }
        }
        Fx::Reverb { amount, size } => reverb(x, amount, size, seed),
        Fx::Tremolo { rate, depth } => {
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f32 / SR;
                *v *= 1.0 - depth * (0.5 + 0.5 * (std::f32::consts::TAU * rate * t).sin());
            }
        }
        Fx::Eq { low, mid, high } => {
            let (gl, gm, gh) = (db(low) - 1.0, db(mid) - 1.0, db(high) - 1.0);
            let a1 = 1.0 - (-std::f32::consts::TAU * 250.0 / SR).exp();
            let a2 = 1.0 - (-std::f32::consts::TAU * 4000.0 / SR).exp();
            let (mut l1, mut l2) = (0.0f32, 0.0f32);
            for v in x.iter_mut() {
                l1 += a1 * (*v - l1);
                l2 += a2 * (*v - l2);
                let lowb = l1;
                let midb = l2 - l1;
                let highb = *v - l2;
                *v += gl * lowb + gm * midb + gh * highb;
            }
        }
    }
}

/// A small Freeverb: eight damped combs into four allpasses.
fn reverb(x: &mut [f32], amount: f32, size: f32, seed: u32) {
    const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
    const ALLP: [usize; 4] = [556, 441, 341, 225];
    let spread = (seed % 7) as usize * 3;
    let scale = 48000.0 / 44100.0;
    let fb = 0.7 + 0.28 * size;
    let damp = 0.3;
    let mut combs: Vec<(Vec<f32>, usize, f32)> = COMBS
        .iter()
        .map(|c| (vec![0.0; ((*c + spread) as f32 * scale) as usize], 0, 0.0))
        .collect();
    let mut alls: Vec<(Vec<f32>, usize)> = ALLP
        .iter()
        .map(|c| (vec![0.0; ((*c + spread) as f32 * scale) as usize], 0))
        .collect();
    for v in x.iter_mut() {
        let input = *v * 0.015;
        let mut out = 0.0f32;
        for (buf, pos, store) in combs.iter_mut() {
            let y = buf[*pos];
            *store = y * (1.0 - damp) + *store * damp;
            buf[*pos] = input + *store * fb;
            *pos = (*pos + 1) % buf.len();
            out += y;
        }
        for (buf, pos) in alls.iter_mut() {
            let b = buf[*pos];
            buf[*pos] = out + b * 0.5;
            out = b - out;
            *pos = (*pos + 1) % buf.len();
        }
        *v = *v * (1.0 - amount * 0.35) + out * amount * 3.0;
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse::parse;
    use super::*;

    #[test]
    fn a_melody_renders_its_notes() {
        let song = parse("tempo 120\nvoice lead = pluck\nlead: | C4 E4 G4 C5 |\n").unwrap();
        let r = render(&song).unwrap();
        assert_eq!(r.played.len(), 4);
        assert!((r.played[1].t - 0.5).abs() < 1e-4);
        assert!(r.samples.iter().any(|x| x.abs() > 0.05));
        assert!(r.samples.iter().all(|x| x.abs() <= CEILING + 1e-6));
    }

    #[test]
    fn loops_are_exactly_their_length() {
        let song = parse("tempo 120\nloop\nvoice p = pad\np: | {C} | {Am} |\n").unwrap();
        let r = render(&song).unwrap();
        assert_eq!(r.samples.len(), (4.0 * SR) as usize);
    }

    #[test]
    fn missing_voice_is_an_error_with_its_line() {
        let song = parse("tempo 120\n\nfoo: | C4 |\n").unwrap();
        let e = render(&song).unwrap_err();
        assert_eq!(e[0].line, 3);
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_curve_swells_a_voice_over_time() {
        let src = "limit off\nvoice bed\n  noise 1\n  amp 0.001 0.1 1 0.1\n  curve 0:-40 1:0\nat 0 bed x 1.2\n";
        let r = render(&parse(src).unwrap()).unwrap();
        let s = SR as usize;
        let (early, late) = (rms(&r.samples[..s / 10]), rms(&r.samples[s * 9 / 10..s]));
        assert!(late > 30.0 * early, "{early} {late}");
    }

    #[test]
    fn a_voice_starts_from_one_defined_above() {
        let song = parse("voice a\n  osc saw\n  filter lp cut=900\n  level -9\nvoice b = a: level -3\nat 0 b C4 0.2\n").unwrap();
        let b = song.voice("b").unwrap();
        assert_eq!(b.oscs.len(), 1);
        assert_eq!(b.filters.len(), 1);
        assert_eq!(b.level_db, -3.0);
        assert_eq!(song.voice("a").unwrap().level_db, -9.0);
    }

    #[test]
    fn band_keeps_only_its_band() {
        let src = |b: &str| format!("limit off\n{b}\nvoice n\n  noise 1\n  amp 0.001 0.1 1 0.1\nat 0 n x 1\n");
        let full = render(&parse(&src("")).unwrap()).unwrap().samples;
        let cut = render(&parse(&src("band 500 1000")).unwrap()).unwrap().samples;
        // White noise keeps about a fortieth of its power in 500-1000 Hz.
        let r = rms(&cut) / rms(&full);
        assert!((0.08..0.3).contains(&r), "{r}");
        assert!(parse("band 900 100\n").is_err());
    }

    #[test]
    fn a_master_curve_fades_the_whole_mix_in() {
        let src = "limit off\ncurve 0:-40 1:0\nvoice a\n  noise 1\n  amp 0.001 0.1 1 0.1\nvoice b = a\nat 0 a x 1.2\nat 0 b x 1.2\n";
        let r = render(&parse(src).unwrap()).unwrap();
        let s = SR as usize;
        assert!(rms(&r.samples[s * 9 / 10..s]) > 30.0 * rms(&r.samples[..s / 10]));
    }

    #[test]
    fn a_too_loud_mix_is_reported_squashed() {
        let src = "gain 12\nvoice a\n  noise 1\n  amp 0.001 0.1 1 0.1\nat 0 a x 1\n";
        let (_, r, heard) = crate::hum::hear(src).unwrap();
        assert!(r.squashed > 0.5, "{}", r.squashed);
        assert!(heard.score.issues.iter().any(|i| i.kind == "squashed"));
    }
}
