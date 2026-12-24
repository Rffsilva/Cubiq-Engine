//! Exact checks from the source: because a Hum song says every note, the
//! engine can name each clash, note outside the key, muddy low chord,
//! buried melody and pair of parts fighting for the same frequencies, by
//! bar, beat and part, instead of guessing them from the audio.

use schemars::JsonSchema;
use serde::Serialize;

use super::ast::{Fx, Key, Song, Voice, Wave};
use super::listen::{Problem, pair_tension};
use super::render::{Played, Rendered};
use super::theory::{estimate_chord, estimate_key, midi_hz, note_name};
use crate::RATE;

/// One part, measured.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PartFacts {
    pub part: String,
    pub voice: String,
    pub notes: usize,
    /// Lowest and highest note ("-" for drums).
    pub range: String,
    pub notes_per_bar: f32,
    /// Loudness of the part alone, LUFS-like (dB).
    pub loudness_db: f32,
    /// Where most of its energy is: "bass 60-250 Hz".
    pub main_band: String,
}

/// What the source says, checked.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Critique {
    /// Bars, tempo, key, length, sections.
    pub summary: String,
    /// The chord sounding in each bar, from the written notes.
    pub chords: Vec<String>,
    pub parts: Vec<PartFacts>,
    /// Found in the score: each names bar, beat and part. Worst first.
    pub issues: Vec<Problem>,
}

const BANDS: [(&str, f32, f32); 7] = [
    ("sub", 20.0, 80.0),
    ("bass", 80.0, 250.0),
    ("low-mid", 250.0, 500.0),
    ("mid", 500.0, 2000.0),
    ("upper-mid", 2000.0, 4000.0),
    ("presence", 4000.0, 8000.0),
    ("air", 8000.0, 20000.0),
];

fn interval_name(d: i32) -> &'static str {
    match d.abs() {
        1 => "a semitone",
        2 => "a whole tone",
        6 => "a tritone",
        10 => "a minor seventh",
        11 => "a major seventh",
        13 => "a minor ninth (a semitone plus an octave)",
        14 => "a major ninth",
        23 => "a major seventh plus an octave",
        25 => "a semitone plus two octaves",
        _ => "a tight interval",
    }
}

fn where_(p: &Played) -> String {
    if p.bar == 0 {
        format!("at {:.2}s", p.t)
    } else {
        format!("bar {} beat {}", p.bar, trim(p.beat))
    }
}

fn trim(b: f32) -> String {
    let s = format!("{b:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn issue(sev: &str, kind: &str, what: String, fix: String) -> Problem {
    Problem {
        severity: sev.into(),
        kind: kind.into(),
        what,
        fix,
    }
}

/// Band energies of a stem, as shares 0..1, and its loudness in dB.
fn stem_profile(x: &[f32]) -> ([f32; 7], f32) {
    use super::fft::{hann, magnitudes};
    let n = 4096;
    let w = hann(n);
    let bin = RATE as f32 / n as f32;
    let mut e = [0.0f64; 7];
    let mut i = 0;
    let mut frames = 0;
    while i + n <= x.len().max(n) && frames < 200 {
        let m = magnitudes(x, i, n, &w);
        for (k, v) in m.iter().enumerate() {
            let f = k as f32 * bin;
            if let Some(b) = BANDS.iter().position(|(_, lo, hi)| f >= *lo && f < *hi) {
                e[b] += (*v as f64).powi(2);
            }
        }
        i += n * (x.len() / n / 200 + 1);
        frames += 1;
    }
    let total: f64 = e.iter().sum::<f64>().max(1e-18);
    let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt();
    let db = if rms > 1e-9 { 20.0 * rms.log10() as f32 } else { -120.0 };
    (e.map(|v| (v / total) as f32), db)
}

/// Check a song against its render.
pub fn critique(song: &Song, r: &Rendered) -> Critique {
    let mut issues = Vec::new();
    let pitched: Vec<&Played> = r
        .played
        .iter()
        .filter(|p| !p.hit && !song.voice(&p.voice).is_some_and(|v| v.unpitched()))
        .collect();

    // Key: written, or the best fit of the notes (weighted by length).
    let key: Option<Key> = match &song.key {
        Some(k) => Some(k.clone()),
        None if pitched.len() >= 4 => {
            let mut c = [0.0f32; 12];
            for p in &pitched {
                c[(p.midi.round() as i32).rem_euclid(12) as usize] += p.dur;
            }
            Some(estimate_key(&c).0)
        }
        None => None,
    };

    // Chords per bar from the written notes.
    let bars = song.bars();
    let mut chords = Vec::new();
    for b in 1..=bars {
        let mut c = [0.0f32; 12];
        let in_bar: Vec<&&Played> = pitched.iter().filter(|p| p.bar == b).collect();
        for p in &in_bar {
            c[(p.midi.round() as i32).rem_euclid(12) as usize] += p.dur;
        }
        if let Some(low) = in_bar.iter().min_by(|a, b| a.midi.total_cmp(&b.midi)) {
            c[(low.midi.round() as i32).rem_euclid(12) as usize] += low.dur * 0.5;
        }
        chords.push(estimate_chord(&c).map(|x| x.0).unwrap_or_else(|| "-".into()));
    }

    // Notes outside the key.
    if let Some(k) = &key {
        let outside: Vec<&&Played> = pitched.iter().filter(|p| !k.contains(p.midi.round() as i32)).collect();
        if !outside.is_empty() {
            let share = outside.len() as f32 / pitched.len().max(1) as f32;
            let list = outside
                .iter()
                .take(6)
                .map(|p| format!("{} {} in {}", where_(p), note_name(p.midi.round() as i32), p.part))
                .collect::<Vec<_>>()
                .join("; ");
            issues.push(issue(
                if share > 0.12 { "warn" } else { "note" },
                "off_key",
                format!(
                    "{} of {} notes are outside {}{}: {list}",
                    outside.len(),
                    pitched.len(),
                    k.name(),
                    if song.key.is_none() { " (the key they mostly fit)" } else { "" }
                ),
                format!("move them to a neighbouring note in {} unless the colour is wanted", k.name()),
            ));
        }
    }

    // Clashes: notes that start while another rubs against them.
    let mut clash_list: Vec<(f32, String)> = Vec::new();
    let mut mud_list: Vec<String> = Vec::new();
    for (i, a) in pitched.iter().enumerate() {
        for b in pitched.iter().skip(i + 1) {
            if b.t > a.t + a.dur {
                break;
            }
            // Overlap at least 0.1 s, and b starts while a sounds.
            let overlap = (a.t + a.dur).min(b.t + b.dur) - b.t.max(a.t);
            if overlap < 0.1 {
                continue;
            }
            let (ma, mb) = (a.midi.round() as i32, b.midi.round() as i32);
            let d = (ma - mb).abs();
            let t = pair_tension(ma, mb);
            let low = ma.min(mb);
            if low < 48 && d > 0 && d < 7 && d != 5 && mud_list.len() < 6 {
                mud_list.push(format!(
                    "{}: {} ({}) and {} ({}) are {} semitones apart below C3",
                    where_(b),
                    note_name(ma),
                    a.part,
                    note_name(mb),
                    b.part,
                    d
                ));
                continue;
            }
            if t >= 0.55 {
                // A passing note on a weak sixteenth matters less.
                let strong = (b.beat.fract() < 0.01) || overlap > 0.3;
                if strong {
                    clash_list.push((
                        t,
                        format!(
                            "{}: {} in {} against {} in {}, {}",
                            where_(b),
                            note_name(mb),
                            b.part,
                            note_name(ma),
                            a.part,
                            interval_name(ma - mb)
                        ),
                    ));
                }
            }
        }
    }
    if !clash_list.is_empty() {
        clash_list.sort_by(|a, b| b.0.total_cmp(&a.0));
        let n = clash_list.len();
        issues.push(issue(
            if n >= 4 { "bad" } else { "warn" },
            "clash",
            format!(
                "{n} clashing note pair(s): {}",
                clash_list.iter().take(5).map(|c| c.1.clone()).collect::<Vec<_>>().join("; ")
            ),
            "change one note of each pair to a chord tone (or move it a beat later), or keep the two parts apart in time".into(),
        ));
    }
    if !mud_list.is_empty() {
        issues.push(issue(
            "warn",
            "muddy",
            format!("low notes too close together blur into mud: {}", mud_list.join("; ")),
            "below C3 keep only the root (and maybe a fifth): move chords up an octave (oct=) or write {Am/3} instead of {Am/2}".into(),
        ));
    }

    // Parts: loudness, band, range.
    let mut parts = Vec::new();
    let mut profiles = Vec::new();
    for (name, stem) in &r.stems {
        let (shares, db) = stem_profile(stem);
        let played: Vec<&Played> = r.played.iter().filter(|p| &p.part == name).collect();
        let voice = played.first().map(|p| p.voice.clone()).unwrap_or_default();
        let is_drum = played.iter().all(|p| p.hit) || song.voice(&voice).is_some_and(|v| v.unpitched());
        let range = if is_drum || played.is_empty() {
            "-".to_string()
        } else {
            let lo = played.iter().map(|p| p.midi).fold(f32::MAX, f32::min);
            let hi = played.iter().map(|p| p.midi).fold(f32::MIN, f32::max);
            format!("{}-{}", note_name(lo.round() as i32), note_name(hi.round() as i32))
        };
        let main = shares
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        parts.push(PartFacts {
            part: name.clone(),
            voice: voice.clone(),
            notes: played.len(),
            range,
            notes_per_bar: if bars > 0 { played.len() as f32 / bars as f32 } else { 0.0 },
            loudness_db: (db * 10.0).round() / 10.0,
            main_band: format!("{} {}-{} Hz", BANDS[main].0, BANDS[main].1, BANDS[main].2),
        });
        profiles.push((name.clone(), shares, db, is_drum, played));
    }

    // Parts fighting for the same frequencies at similar loudness.
    let mut fights = Vec::new();
    for i in 0..profiles.len() {
        for j in i + 1..profiles.len() {
            let (a, b) = (&profiles[i], &profiles[j]);
            // Drums against the bass are normal; only pitched parts count.
            if a.3 || b.3 || a.2 < -60.0 || b.2 < -60.0 || (a.2 - b.2).abs() > 4.0 {
                continue;
            }
            let overlap: f32 = (0..7).map(|k| a.1[k].min(b.1[k])).sum();
            // Do they sound at the same time?
            let together = a.4.iter().any(|x| b.4.iter().any(|y| (x.t - y.t).abs() < 0.05));
            if overlap > 0.7 && together {
                let k = (0..7)
                    .max_by(|x, y| a.1[*x].min(b.1[*x]).total_cmp(&b.1[*y].min(a.1[*y])))
                    .unwrap_or(0);
                fights.push(format!(
                    "{} and {} ({:.0}% of their sound in the same bands, mostly {} {}-{} Hz)",
                    a.0,
                    b.0,
                    overlap * 100.0,
                    BANDS[k].0,
                    BANDS[k].1,
                    BANDS[k].2
                ));
            }
        }
    }
    if !fights.is_empty() {
        issues.push(issue(
            "warn",
            "masking",
            format!("parts cover each other: {}", fights.join("; ")),
            "move one an octave away (oct= on the part), filter one ('filter hp cut=...' or 'lp'), or lower one by 4-6 dB so the other leads".into(),
        ));
    }

    // Is the melody buried?
    let melody = profiles
        .iter()
        .filter(|p| !p.3 && p.4.len() >= bars as usize)
        .filter(|p| p.0.contains("lead") || p.0.contains("melody") || p.0.contains("tune"))
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .or_else(|| {
            profiles.iter().filter(|p| !p.3 && p.4.len() >= bars as usize).max_by(|a, b| {
                let ma = a.4.iter().map(|x| x.midi).sum::<f32>() / a.4.len().max(1) as f32;
                let mb = b.4.iter().map(|x| x.midi).sum::<f32>() / b.4.len().max(1) as f32;
                ma.total_cmp(&mb)
            })
        });
    if let Some(m) = melody {
        let louder: Vec<&str> = profiles
            .iter()
            .filter(|p| p.0 != m.0 && !p.3 && p.2 > m.2 + 3.0)
            .map(|p| p.0.as_str())
            .collect();
        if !louder.is_empty() {
            issues.push(issue(
                "warn",
                "buried",
                format!(
                    "the melody ({}) is quieter than {} by more than 3 dB: it gets lost",
                    m.0,
                    louder.join(", ")
                ),
                format!("raise {}'s vol or lower the others", m.0),
            ));
        }
    }

    // Mechanical velocities.
    for p in &profiles {
        let onsets: std::collections::BTreeSet<i64> = p.4.iter().map(|x| (x.t * 1000.0) as i64).collect();
        if onsets.len() >= 16 {
            let v0 = p.4[0].vel;
            if p.4.iter().all(|x| (x.vel - v0).abs() < 1e-3) && !p.3 {
                issues.push(issue(
                    "note",
                    "mechanical",
                    format!("every note in {} has the same strength: can sound robotic", p.0),
                    "accent some notes with ! and soften others with ? (on the beat louder, off-beats softer)".into(),
                ));
            }
        }
    }

    // Extremes of pitch.
    let shrill: Vec<String> = pitched
        .iter()
        .filter(|p| p.midi > 96.0)
        .take(3)
        .map(|p| format!("{} {}", where_(p), note_name(p.midi.round() as i32)))
        .collect();
    if !shrill.is_empty() {
        issues.push(issue(
            "note",
            "shrill",
            format!("notes above C7 are piercing: {}", shrill.join(", ")),
            "move them down an octave or two".into(),
        ));
    }

    // Endings.
    if let (Some(k), Some(last)) = (&key, pitched.iter().max_by(|a, b| (a.t + a.dur).total_cmp(&(b.t + b.dur)))) {
        let first_chord = chords.first().cloned().unwrap_or_default();
        let last_chord = chords.last().cloned().unwrap_or_default();
        if song.looped {
            if bars >= 4 && first_chord == last_chord && first_chord != "-" {
                issues.push(issue(
                    "note",
                    "seam_chord",
                    format!("the loop ends on the chord it starts with ({first_chord}): no pull back to the top"),
                    "end the last bar on a chord that leads home (the fifth, e.g. E or E7 before Am)".into(),
                ));
            }
        } else if bars >= 2 && (last.midi.round() as i32 - k.tonic).rem_euclid(12) != 0 {
            issues.push(issue(
                "note",
                "unfinished",
                format!(
                    "it ends on {}, not on {}: it sounds unfinished",
                    note_name(last.midi.round() as i32),
                    super::theory::pc_name(k.tonic)
                ),
                "end the melody (or the last chord's root) on the key note".into(),
            ));
        }
    }

    // A melody that repeats one stop-start rhythm in every bar (notes,
    // a held note, a rest, the same each time) sounds sleepy and boring;
    // a running line of even notes is fine (it drives).
    if bars >= 4 {
        let bar_s = (song.bar_beats() * song.beat_seconds()) as f32;
        // The melody: the pitched part that sits highest on average.
        let mut avg: std::collections::BTreeMap<&str, (f32, f32)> = std::collections::BTreeMap::new();
        for p in r.played.iter().filter(|p| !p.hit) {
            let e = avg.entry(p.part.as_str()).or_insert((0.0, 0.0));
            e.0 += p.midi;
            e.1 += 1.0;
        }
        let melody = avg
            .iter()
            .max_by(|a, b| (a.1.0 / a.1.1).total_cmp(&(b.1.0 / b.1.1)))
            .map(|(k, _)| *k);
        if let Some(part) = melody {
            let mut rhythms: Vec<Vec<i32>> = Vec::new();
            let mut stop_start = true;
            for b in 1..=bars {
                let notes: Vec<&Played> = r.played.iter().filter(|p| p.part == part && p.bar == b && !p.hit).collect();
                let mut starts: Vec<i32> = notes.iter().map(|p| (p.beat * 4.0).round() as i32).collect();
                starts.sort_unstable();
                starts.dedup();
                if starts.len() < 3 {
                    rhythms.clear();
                    break;
                }
                let held: f32 = notes.iter().map(|p| p.dur).sum::<f32>() / notes.len().max(1) as f32 * starts.len() as f32;
                let min = notes.iter().map(|p| p.dur).fold(f32::MAX, f32::min);
                let max = notes.iter().map(|p| p.dur).fold(0.0f32, f32::max);
                if held >= bar_s * 0.9 && max < min * 1.8 {
                    stop_start = false;
                }
                rhythms.push(starts);
            }
            if rhythms.len() >= 4 && stop_start && rhythms.iter().all(|r| *r == rhythms[0]) {
                issues.push(issue(
                    "warn",
                    "same_rhythm",
                    format!("'{part}' plays the same stop-start rhythm in all {bars} bars: it sounds sleepy and boring"),
                    "vary the melody's rhythm between bars (a run of eighths in one, a long note in another), or answer it with a second phrase".into(),
                ));
            }
        }
    }

    // Everything the same bar again and again.
    let all_one_bar = song
        .sections
        .iter()
        .all(|s| s.parts.iter().all(|p| p.bars <= 1 || p.written.iter().all(|w| *w == p.written[0])));
    if all_one_bar && bars >= 4 {
        issues.push(issue(
            "warn",
            "repetitive",
            format!("every part repeats one bar for all {bars} bars"),
            "write 4 different bars (a chord change per bar) or add a second section".into(),
        ));
    }

    // How much happens: distinct note starts a second. Under two, a loop
    // drifts and bores (tuned to a person's ratings).
    let secs_all = r.samples.len() as f32 / RATE as f32;
    if bars >= 2 && song.events.is_empty() && secs_all >= 6.0 {
        let mut starts: Vec<i64> = r.played.iter().map(|p| (p.t * 100.0).round() as i64).collect();
        starts.sort_unstable();
        starts.dedup();
        let rate = starts.len() as f32 / secs_all;
        if rate < 2.0 {
            issues.push(issue(
                "warn",
                "sparse",
                format!("little happens: {rate:.1} new notes a second; it drifts and gets boring"),
                "add a moving part (a broken-chord arp on eighths, hats or shaker), or give the melody more notes".into(),
            ));
        }
    }

    // A sound effect made of bare oscillators with no movement, layering or
    // space sounds cheap (a raw beep), even when nothing is wrong with it.
    let music = bars >= 2 && (song.looped || song.score_seconds() >= 3.0) && song.events.is_empty();
    if !music {
        let used: Vec<&Voice> = song.voices.iter().filter(|v| r.played.iter().any(|p| p.voice == v.name)).collect();
        let space = song.reverb > 0.0
            || used.iter().any(|v| {
                v.fx.iter()
                    .any(|f| matches!(f, Fx::Reverb { .. } | Fx::Delay { .. } | Fx::Chorus { .. } | Fx::Tremolo { .. }))
            });
        let motion = used.iter().any(|v| {
            v.filters.iter().any(|f| f.env.abs() > 0.0)
                || v.pitch.vib_depth > 0.0
                || !v.pitch.arp.is_empty()
                || v.oscs.iter().any(|o| o.unison > 1 || o.fm_index > 0.0)
        });
        let sources: usize = used.iter().map(|v| v.oscs.len()).sum();
        let textured = used.iter().any(|v| {
            v.oscs.iter().any(|o| matches!(o.wave, Wave::Noise | Wave::Pink | Wave::Brown))
                && v.oscs.iter().any(|o| !matches!(o.wave, Wave::Noise | Wave::Pink | Wave::Brown))
        }) || used.len() >= 2;
        // A real recording is never a bare oscillator.
        let real = used.iter().any(|v| v.take.is_some());
        if !used.is_empty() && !space && !motion && !(textured && sources >= 3) && !real {
            issues.push(issue(
                "warn",
                "plain",
                format!("plain: {sources} bare oscillator(s) with no layering, movement or space; it sounds like a cheap beep"),
                "layer it (a noise transient for the attack, a sub or octave layer for body), add movement \
                 (filter env=, a pitch move), and a touch of space (reverb 0.15 or delay)"
                    .into(),
            ));
        }
        let tonal = |o: &&crate::hum::ast::Osc| !matches!(o.wave, Wave::Noise | Wave::Pink | Wave::Brown);
        let buzzy = |o: &&crate::hum::ast::Osc| matches!(o.wave, Wave::Saw | Wave::Square | Wave::Pulse);
        // The pitch an oscillator plays: its fixed pitch, else the notes.
        let hz_of = |v: &Voice, o: &crate::hum::ast::Osc| -> Vec<f32> {
            if let Some(f) = o.fixed {
                return vec![f];
            }
            r.played
                .iter()
                .filter(|p| p.voice == v.name && !p.hit)
                .map(|p| midi_hz(p.midi + o.oct * 12.0 + o.semi))
                .collect()
        };
        let short = r.played.iter().all(|p| p.dur < 1.0);
        for v in &used {
            let has_tone = v.oscs.iter().any(|o| tonal(&o));
            let notes_of: Vec<&Played> = r.played.iter().filter(|p| p.voice == v.name).collect();
            let brief = !notes_of.is_empty() && notes_of.iter().all(|p| p.dur < 0.3);
            // A room on a brief tone blurs it: it reads muddy, not spacious.
            if has_tone && brief && v.fx.iter().any(|f| matches!(f, Fx::Reverb { .. })) {
                issues.push(issue(
                    "warn",
                    "smeared",
                    format!(
                        "'{}' puts reverb on a short tone: the tail blurs it, so it sounds muddy instead of crisp",
                        v.name
                    ),
                    "leave short tonal effects dry (or a short, quiet delay); keep reverb for long sounds and noise hits".into(),
                ));
            }
            // Any tone layer at 200-300 Hz in a short effect thickens the
            // low mids: boxy.
            if brief {
                for o in v.oscs.iter().filter(tonal) {
                    let hz = hz_of(v, o);
                    if o.level >= 0.2 && hz.iter().any(|h| (200.0..300.0).contains(h)) {
                        issues.push(issue(
                            "warn",
                            "muddy",
                            format!(
                                "'{}' has a tone layer at {:.0} Hz under a short effect: it thickens the boxy low mids",
                                v.name, hz[0]
                            ),
                            "drop low layers from short effects, or keep them above 500 Hz".into(),
                        ));
                        break;
                    }
                }
            }
            // Fast, deep vibrato is a warble: it reads as out of tune.
            if has_tone && v.pitch.vib_rate > 10.0 && v.pitch.vib_depth > 0.5 {
                let bad = v.pitch.vib_rate > 15.0 && v.pitch.vib_depth > 0.7;
                issues.push(issue(
                    if bad { "bad" } else { "warn" },
                    "warble",
                    format!(
                        "'{}' wobbles {:.1} semitones {:.0} times a second: a warble that sounds out of tune",
                        v.name, v.pitch.vib_depth, v.pitch.vib_rate
                    ),
                    "keep vibrato slow and shallow (vib=5/0.3), or use a clean pitch move instead".into(),
                ));
            }
            // A small slide on a short tone sags: it sounds like a wrong
            // note, not a gesture. Bold moves (a fifth or more) read well.
            if has_tone && brief && v.pitch.slide != 0.0 && v.pitch.slide.abs() < 5.0 {
                // On a raw saw the sag and the buzz together sound cheap.
                let saw = v.oscs.iter().any(|o| o.wave == Wave::Saw && o.level >= 0.7);
                issues.push(issue(
                    if saw { "bad" } else { "warn" },
                    "sag",
                    format!(
                        "'{}' slides only {:.1} semitones in a short note: it sags like a wrong note instead of moving",
                        v.name, v.pitch.slide
                    ),
                    "slide boldly (7-12 semitones) or not at all; a clean jump between two notes also works".into(),
                ));
            }
            // A pitched sine/tri sweep inside a noise hit is a 'boing': a
            // tone where the ear expects a thud (deep bodies under 80 Hz
            // are felt, not heard as a note).
            // Only for hits (short notes with a fast attack), and only when
            // the tone is loud enough next to the noise to poke out.
            let noise_osc = |o: &crate::hum::ast::Osc| matches!(o.wave, Wave::Noise | Wave::Pink | Wave::Brown);
            let noise_db = used
                .iter()
                .filter(|u| u.oscs.iter().any(|o| noise_osc(o) && o.level >= 0.3))
                .map(|u| u.level_db)
                .fold(f32::NEG_INFINITY, f32::max);
            let own_noise: f32 = v.oscs.iter().filter(|o| noise_osc(o)).map(|o| o.level).sum();
            let own_tone: f32 = v.oscs.iter().filter(tonal).map(|o| o.level).sum();
            if noise_db > f32::NEG_INFINITY
                && v.level_db >= noise_db - 12.0
                && own_noise < 0.3 * own_tone.max(1e-6)
                && brief
                && v.amp.a <= 0.02
                && (v.pitch.from != 0.0 || v.pitch.slide != 0.0)
                && v.oscs
                    .iter()
                    .filter(tonal)
                    .any(|o| hz_of(v, o).iter().any(|h| *h >= 80.0) && o.level >= 0.3)
                && v.oscs.iter().filter(tonal).all(|o| matches!(o.wave, Wave::Sine | Wave::Tri))
            {
                issues.push(issue(
                    "bad",
                    "boing",
                    format!(
                        "'{}' is a pitched sweep inside a noise hit: it pokes out as a 'boing' note where a thud belongs",
                        v.name
                    ),
                    "drop the body under 80 Hz, or make it noise (noise lp=300) instead of a tone".into(),
                ));
            }
            // A fast drop in from far above ('from' over 5 semitones in
            // under 50 ms) is a chirp that reads as off-key on a blip.
            if has_tone && v.pitch.from.abs() >= 5.0 && v.pitch.time > 0.0 && v.pitch.time < 0.05 {
                issues.push(issue(
                    "bad",
                    "chirp",
                    format!(
                        "'{}' drops in from {:+.0} semitones in {:.0} ms: a chirp that sounds off-key",
                        v.name,
                        v.pitch.from,
                        v.pitch.time * 1000.0
                    ),
                    "start on the note (no 'from'), or use a clean two-note jump (pitch jump=7@0.05)".into(),
                ));
            }
            // A pitch sweep squeezed into a tiny note never lands: it reads
            // as an off-key glitch.
            let tiny = !notes_of.is_empty() && notes_of.iter().all(|p| p.dur < 0.05);
            if has_tone && tiny && (v.pitch.slide != 0.0 || (v.pitch.from != 0.0 && v.pitch.time > 0.0)) {
                issues.push(issue(
                    "bad",
                    "unsettled",
                    format!(
                        "'{}' sweeps its pitch inside a note under 50 ms: the pitch never lands, so it sounds off-key and cheap",
                        v.name
                    ),
                    "hold the note at least 80 ms, or drop the sweep and use a clean jump between two notes".into(),
                ));
            }
            // Detuned copies beat against each other; on a short sound
            // that reads as smeared and out of tune, not thick.
            let reverb_smear = has_tone && brief && v.fx.iter().any(|f| matches!(f, Fx::Reverb { .. }));
            if !reverb_smear && short && v.oscs.iter().filter(tonal).any(|o| o.unison > 1 && o.detune > 0.0) {
                issues.push(issue(
                    "warn",
                    "smeared",
                    format!(
                        "'{}' uses detuned copies (unison) on a short sound: it smears, sounding muddy and slightly out of tune",
                        v.name
                    ),
                    "drop unison/detune on short effects; layer a clean octave or a noise tick instead".into(),
                ));
            }
            for o in v.oscs.iter().filter(buzzy) {
                let hz = hz_of(v, o);
                let lp = v
                    .filters
                    .iter()
                    .filter(|f| f.kind == crate::hum::ast::FilterKind::Lp)
                    .map(|f| f.cut)
                    .fold(f32::MAX, f32::min)
                    .min(if o.lp > 0.0 { o.lp } else { f32::MAX });
                // What the filters let through: a band-pass passes about an
                // octave each side of its cut-off.
                let hp = v
                    .filters
                    .iter()
                    .map(|f| match f.kind {
                        crate::hum::ast::FilterKind::Hp => f.cut,
                        crate::hum::ast::FilterKind::Bp => f.cut / 2.0,
                        _ => 0.0,
                    })
                    .fold(o.hp.max(0.0), f32::max);
                let lp_band = v
                    .filters
                    .iter()
                    .filter(|f| f.kind == crate::hum::ast::FilterKind::Bp)
                    .map(|f| f.cut * 2.0)
                    .fold(lp, f32::min);
                // A square or saw from 120 to 280 Hz puts its strongest
                // harmonics in the boxy 250-600 Hz range, unless the filters
                // keep it out of that range (a growl through a narrow band).
                let kept_out = hp >= 500.0 || lp_band <= 250.0;
                if o.level >= 0.5 && !kept_out && hz.iter().any(|h| (120.0..280.0).contains(h)) {
                    issues.push(issue(
                        "bad",
                        "muddy",
                        format!(
                            "'{}' is a buzzy {:?} tone at {:.0} Hz: its harmonics pile up at 250-600 Hz, a boxy, muddy sound",
                            v.name, o.wave, hz[0]
                        ),
                        "move it up an octave or more, or use a sine/tri body with a brighter layer on top".into(),
                    ));
                }
                // A loud raw saw above 1 kHz with its filter open is shrill.
                if o.wave == Wave::Saw && o.level >= 0.7 && hz.iter().any(|h| *h >= 1000.0 && lp > h * 4.0) {
                    issues.push(issue(
                        "bad",
                        "harsh",
                        format!(
                            "'{}' is a raw saw at {:.0} Hz with the filter open: piercing and buzzy",
                            v.name, hz[0]
                        ),
                        "close the filter to about 2-3x the pitch (filter lp cut=), use square or tri, or start lower".into(),
                    ));
                }
            }
        }
        // A noise hit that is over in a few ms has no body: a thin tick.
        let all_noise_tiny = used
            .iter()
            .filter(|v| v.oscs.iter().any(|o| matches!(o.wave, Wave::Noise | Wave::Pink | Wave::Brown)))
            .all(|v| r.played.iter().filter(|p| p.voice == v.name).all(|p| p.dur < 0.035));
        let any_noise = used
            .iter()
            .any(|v| v.oscs.iter().any(|o| matches!(o.wave, Wave::Noise | Wave::Pink | Wave::Brown)));
        let longest = r.played.iter().map(|p| p.dur).fold(0.0f32, f32::max);
        // (Only when tones are no more than sine/tri bodies: a buzzy tone
        // carries a short sound by itself.)
        let buzzy_tone = used.iter().any(|v| v.oscs.iter().any(|o| buzzy(&o)));
        if any_noise && all_noise_tiny && longest < 0.07 && !buzzy_tone {
            issues.push(issue(
                "bad",
                "thin_hit",
                format!(
                    "every layer is over in {:.0} ms: a thin tick with no body or weight",
                    longest * 1000.0
                ),
                "hold the main noise 60-150 ms with a quick decay, and give it a low-mid layer (noise lp=800)".into(),
            ));
        }

        // One flat pitch and nothing moving: a dull, boring blip.
        let pitches: std::collections::BTreeSet<i32> = r.played.iter().filter(|p| !p.hit).map(|p| p.midi.round() as i32).collect();
        let moves = used.iter().any(|v| {
            let p = &v.pitch;
            p.from != 0.0 || p.slide != 0.0 || p.jump != 0.0 || p.vib_depth > 0.0 || !p.arp.is_empty()
        });
        let fixed_tonal = used.iter().any(|v| v.oscs.iter().filter(tonal).any(|o| o.fixed.is_some()));
        if !moves && (pitches.len() <= 1 || fixed_tonal) && used.iter().any(|v| v.oscs.iter().any(|o| tonal(&o))) {
            issues.push(issue(
                "warn",
                "static",
                "static: one flat pitch and nothing moves; it sounds dull and boring".into(),
                "give it a pitch move: a quick jump up (pitch jump=7@0.05), a short slide, or two notes".into(),
            ));
        }
    }

    let rank = |s: &str| match s {
        "bad" => 0,
        "warn" => 1,
        _ => 2,
    };
    issues.sort_by_key(|x| rank(&x.severity));
    let secs = r.samples.len() as f32 / RATE as f32;
    let names: Vec<&str> = song
        .order
        .iter()
        .map(|i| song.sections[*i].name.as_str())
        .filter(|n| !n.is_empty())
        .collect();
    let summary = format!(
        "{} bars of {}/{} at {:.0} bpm{}, {:.2} s{}{}; {} notes in {} parts",
        bars,
        song.meter.0,
        song.meter.1,
        song.tempo,
        key.as_ref().map(|k| format!(" in {}", k.name())).unwrap_or_default(),
        secs,
        if song.looped { ", loops" } else { "" },
        if names.is_empty() {
            String::new()
        } else {
            format!(", sections {}", names.join(" "))
        },
        r.played.len(),
        r.stems.len()
    );
    Critique {
        summary,
        chords,
        parts,
        issues,
    }
}

#[cfg(test)]
mod issue_64 {
    fn kinds(src: &str) -> Vec<String> {
        let song = crate::hum::parse(src).unwrap();
        let r = crate::hum::render(&song).unwrap();
        super::critique(&song, &r).issues.iter().map(|i| i.kind.clone()).collect()
    }

    #[test]
    fn a_growl_through_a_high_band_is_not_muddy() {
        let k = kinds(
            "voice g\n  osc saw\n  noise 0.9 color=pink\n  filter hp cut=700\n  filter bp cut=1500 res=0.4\n  amp 0.05 0.8 0.6 0.2\n  tremolo 24 0.5\nat 0 g E3 1.0\n",
        );
        assert!(!k.iter().any(|x| x == "muddy"), "{k:?}");
        // The same saw open is still muddy.
        let k = kinds("voice g\n  osc saw\n  amp 0.05 0.8 0.6 0.2\nat 0 g E3 1.0\n");
        assert!(k.iter().any(|x| x == "muddy"), "{k:?}");
    }

    #[test]
    fn a_quiet_slow_slide_over_noise_is_not_a_boing() {
        let k = kinds(
            "voice n\n  noise 1 color=pink lp=1500\n  amp 0.05 0.6 0.4 0.2\nvoice t\n  osc tri\n  level -30\n  pitch slide=-7\n  amp 0.04 0.6 0.4 0.2\nat 0 n x 0.8\nat 0 t A4 0.8\n",
        );
        assert!(!k.iter().any(|x| x == "boing"), "{k:?}");
        // A loud, fast sine sweep inside a short noise hit still is.
        let k = kinds(
            "voice n\n  noise 1\n  amp 0.001 0.1 0 0.05\nvoice t\n  osc sine\n  pitch from=12 time=0.1\n  amp 0.002 0.15 0 0.05\nat 0 n x 0.15\nat 0 t A3 0.15\n",
        );
        assert!(k.iter().any(|x| x == "boing"), "{k:?}");
    }
}
