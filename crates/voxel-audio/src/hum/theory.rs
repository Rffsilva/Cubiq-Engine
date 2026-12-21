//! Music theory the language and the ears share: note names, scales,
//! chords, keys and how rough two pitches sound together.

const PC: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

pub fn pc_name(pc: i32) -> &'static str {
    PC[pc.rem_euclid(12) as usize]
}

pub fn note_name(midi: i32) -> String {
    format!("{}{}", pc_name(midi), midi.div_euclid(12) - 1)
}

pub fn midi_hz(midi: f32) -> f32 {
    440.0 * ((midi - 69.0) / 12.0).exp2()
}

pub fn hz_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// Pitch class of a letter with accidentals: "C", "c#", "Bb", "F##".
fn pitch_class(s: &str) -> Option<(i32, usize)> {
    let b = s.as_bytes();
    let base = match b.first()?.to_ascii_uppercase() {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let mut pc = base;
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            b'#' => pc += 1,
            b'b' if i >= 1 => pc -= 1,
            _ => break,
        }
        i += 1;
    }
    Some((pc, i))
}

/// A note like "C4", "F#3", "Bb5", "c" (octave from `default_oct`).
pub fn parse_note(s: &str, default_oct: i32) -> Option<f32> {
    let (pc, i) = pitch_class(s)?;
    let rest = &s[i..];
    let oct = if rest.is_empty() { default_oct } else { rest.parse::<i32>().ok()? };
    if !(-1..=9).contains(&oct) {
        return None;
    }
    Some(((oct + 1) * 12 + pc) as f32)
}

/// Chord qualities: name and semitones above the root.
pub const CHORDS: [(&str, &[i32]); 17] = [
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
    ("5", &[0, 7]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("m7b5", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("add9", &[0, 4, 7, 14]),
    ("9", &[0, 4, 7, 10, 14]),
    ("m9", &[0, 3, 7, 10, 14]),
];

/// A chord symbol like "Am7", "F#", "Bbmaj7/3" (octave of the root after
/// '/', default `default_oct`). Returns MIDI notes, closed position.
pub fn parse_chord(s: &str, default_oct: i32) -> Option<Vec<f32>> {
    let (sym, oct) = match s.split_once('/') {
        Some((a, o)) => (a, o.parse::<i32>().ok()?),
        None => (s, default_oct),
    };
    let (pc, i) = pitch_class(sym)?;
    let q = &sym[i..];
    let q = match q {
        "M" | "maj" => "",
        "min" | "-" => "m",
        "M7" => "maj7",
        "o" => "dim",
        "+" => "aug",
        "sus" => "sus4",
        other => other,
    };
    let (_, iv) = CHORDS.iter().find(|(n, _)| *n == q)?;
    let root = (oct + 1) * 12 + pc;
    Some(iv.iter().map(|x| (root + x) as f32).collect())
}

/// Scales by mode name: semitone steps from the tonic.
pub fn scale(mode: &str) -> Option<Vec<i32>> {
    Some(match mode {
        "major" | "ionian" => vec![0, 2, 4, 5, 7, 9, 11],
        "minor" | "aeolian" => vec![0, 2, 3, 5, 7, 8, 10],
        "dorian" => vec![0, 2, 3, 5, 7, 9, 10],
        "phrygian" => vec![0, 1, 3, 5, 7, 8, 10],
        "lydian" => vec![0, 2, 4, 6, 7, 9, 11],
        "mixolydian" => vec![0, 2, 4, 5, 7, 9, 10],
        "locrian" => vec![0, 1, 3, 5, 6, 8, 10],
        "harmonic" | "harmonic_minor" => vec![0, 2, 3, 5, 7, 8, 11],
        "pentatonic" | "major_pentatonic" => vec![0, 2, 4, 7, 9],
        "minor_pentatonic" => vec![0, 3, 5, 7, 10],
        "blues" => vec![0, 3, 5, 6, 7, 10],
        "chromatic" => (0..12).collect(),
        _ => return None,
    })
}

pub fn parse_key(tonic: &str, mode: &str) -> Option<super::ast::Key> {
    let (pc, i) = pitch_class(tonic)?;
    if i != tonic.len() {
        return None;
    }
    Some(super::ast::Key {
        tonic: pc.rem_euclid(12),
        mode: mode.to_string(),
        steps: scale(mode)?,
    })
}

/// Krumhansl-Kessler key profiles.
const MAJOR_PROFILE: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn correlate(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let ma = a.iter().sum::<f32>() / 12.0;
    let mb = b.iter().sum::<f32>() / 12.0;
    let (mut n, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        n += (a[i] - ma) * (b[i] - mb);
        da += (a[i] - ma).powi(2);
        db += (b[i] - mb).powi(2);
    }
    if da * db > 0.0 { n / (da * db).sqrt() } else { 0.0 }
}

/// The likeliest key for a pitch-class weight vector, with how sure
/// (correlation, -1..1).
pub fn estimate_key(chroma: &[f32; 12]) -> (super::ast::Key, f32) {
    let mut best = (0, "major", f32::MIN);
    for t in 0..12 {
        for (mode, prof) in [("major", &MAJOR_PROFILE), ("minor", &MINOR_PROFILE)] {
            let mut rot = [0.0; 12];
            for i in 0..12 {
                rot[(i + t) % 12] = prof[i];
            }
            let c = correlate(chroma, &rot);
            if c > best.2 {
                best = (t as i32, mode, c);
            }
        }
    }
    (parse_key(pc_name(best.0), best.1).expect("key"), best.2)
}

/// The chord that best fits a pitch-class weight vector: name and a
/// fit 0..1. None when there is too little to tell.
pub fn estimate_chord(chroma: &[f32; 12]) -> Option<(String, f32)> {
    let total: f32 = chroma.iter().sum();
    if total <= 1e-6 {
        return None;
    }
    let mut best: Option<(String, f32)> = None;
    for root in 0..12 {
        for (q, iv) in CHORDS.iter().take(7).chain(CHORDS.iter().skip(9).take(3)) {
            let tones: Vec<usize> = iv.iter().map(|x| ((root + x) % 12) as usize).collect();
            let inside: f32 = tones.iter().map(|t| chroma[*t]).sum();
            // Reward energy on chord tones, punish energy elsewhere, and
            // prefer simpler chords a little.
            let mut score = (inside - 0.6 * (total - inside)) / total;
            score -= 0.02 * (tones.len() as f32 - 3.0).max(0.0);
            if q.is_empty() || *q == "m" {
                score += 0.03;
            }
            // The root should be present.
            score += 0.1 * chroma[root as usize] / total;
            if best.as_ref().is_none_or(|b| score > b.1) {
                best = Some((format!("{}{}", pc_name(root), q), score));
            }
        }
    }
    best.filter(|b| b.1 > 0.2)
}

/// Roughness of two pure tones (Plomp-Levelt, Sethares' fit), 0..1.
pub fn pair_roughness(f1: f32, f2: f32, a1: f32, a2: f32) -> f32 {
    let (lo, hi) = if f1 < f2 { (f1, f2) } else { (f2, f1) };
    let s = 0.24 / (0.021 * lo + 19.0);
    let d = hi - lo;
    a1.min(a2) * ((-3.5 * s * d).exp() - (-5.75 * s * d).exp())
}

/// How tense an interval is, 0 (unison, octave, fifth) .. 1 (minor
/// second, major seventh, tritone), by semitones.
pub fn interval_tension(semis: i32) -> f32 {
    match semis.rem_euclid(12) {
        0 => 0.0,
        7 => 0.05,
        5 => 0.15,
        3 | 4 | 8 | 9 => 0.2,
        2 | 10 => 0.55,
        6 => 0.8,
        1 | 11 => 1.0,
        _ => 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_and_chords() {
        assert_eq!(parse_note("A4", 4), Some(69.0));
        assert_eq!(parse_note("C#3", 4), Some(49.0));
        assert_eq!(parse_note("Bb", 3), Some(58.0));
        assert_eq!(parse_chord("Am", 3), Some(vec![57.0, 60.0, 64.0]));
        assert_eq!(parse_chord("Gmaj7/2", 3), Some(vec![43.0, 47.0, 50.0, 54.0]));
        assert_eq!(note_name(61), "C#4");
    }

    #[test]
    fn keys_and_chords_from_weights() {
        let mut c = [0.0; 12];
        for p in [0, 2, 4, 5, 7, 9, 11, 0, 4, 7] {
            c[p] += 1.0;
        }
        assert_eq!(estimate_key(&c).0.name(), "C major");
        let mut am = [0.0; 12];
        am[9] = 1.0;
        am[0] = 0.8;
        am[4] = 0.9;
        assert_eq!(estimate_chord(&am).unwrap().0, "Am");
    }
}
