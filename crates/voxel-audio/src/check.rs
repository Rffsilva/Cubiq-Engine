//! Checking sounds without hearing them: how loud, how harsh, whether
//! they clip or click, and (from a game's sound log) how often the same
//! sound repeats. Each problem comes as plain words with what to do.

use schemars::JsonSchema;
use serde::Serialize;

use crate::analysis::spectrum;

/// Above this a sound is "harsh": share of its energy over
/// [`HARSH_HZ`].
pub const HARSH_SHARE: f32 = 0.35;
/// Where harshness starts, Hz (hiss, screech, piercing tones).
pub const HARSH_HZ: f32 = 3000.0;
/// A sample this loud or more counts as clipped.
pub const CLIP: f32 = 0.99;

/// Facts about one sound and its problems.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SoundCheck {
    pub name: String,
    pub seconds: f32,
    /// Loudest sample, decibels below full scale (0 is the maximum).
    pub peak_db: f32,
    /// Loudness of the loudest 50 ms, dB below full scale: how loud it
    /// feels when it hits.
    pub loudness_db: f32,
    /// Share of the energy above 3 kHz, 0..1: high is harsh (hiss,
    /// screech, piercing beeps).
    pub harsh: f32,
    /// Brightness: the energy-weighted mean frequency, Hz.
    pub centroid_hz: f32,
    /// Samples at full scale (distortion).
    pub clipped: usize,
    /// Plain-word problems with what to do; empty when it looks fine.
    pub problems: Vec<String>,
}

/// Check one mono sound at `rate`.
pub fn check(name: &str, mono: &[f32], rate: u32) -> SoundCheck {
    let seconds = mono.len() as f32 / rate as f32;
    let peak = mono.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let db = |v: f32| if v > 1e-6 { 20.0 * v.log10() } else { -120.0 };
    let block = (rate as usize / 20).max(1);
    let loud = mono
        .chunks(block)
        .map(|b| (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt())
        .fold(0.0f32, f32::max);
    let clipped = mono.iter().filter(|x| x.abs() >= CLIP).count();
    // Spectrum over up to 64 frames of 1024 samples.
    const N: usize = 512;
    let (mut hi, mut all, mut num) = (0.0f64, 0.0f64, 0.0f64);
    for frame in mono.as_chunks::<{ N * 2 }>().0.iter().take(64) {
        for (k, m) in spectrum(frame, N).iter().enumerate() {
            let f = k as f32 * rate as f32 / (N * 2) as f32;
            let e = (*m as f64) * (*m as f64);
            all += e;
            num += e * f as f64;
            if f >= HARSH_HZ {
                hi += e;
            }
        }
    }
    let harsh = if all > 0.0 { (hi / all) as f32 } else { 0.0 };
    let centroid_hz = if all > 0.0 { (num / all) as f32 } else { 0.0 };
    let mut problems = Vec::new();
    if peak < 1e-4 {
        problems.push("silent: nothing to hear".into());
    }
    if clipped > 0 {
        problems.push(format!(
            "distorted: {clipped} samples at full volume (clipping); lower its volume to a peak of about -3 dB"
        ));
    } else if db(loud) > -6.0 {
        problems.push(format!(
            "very loud: its loudest moment is {:.0} dB; keep game sounds under about -9 dB so music and other sounds fit",
            db(loud)
        ));
    }
    if peak >= 1e-4 && db(loud) < -40.0 {
        problems.push(format!("very quiet ({:.0} dB): players may not hear it", db(loud)));
    }
    if harsh > HARSH_SHARE && peak >= 1e-4 {
        problems.push(format!(
            "harsh: {:.0}% of its energy is above 3 kHz (hiss, screech or a piercing tone) and tires the ear; make it lower, softer or shorter",
            harsh * 100.0
        ));
    }
    let edge = (rate as usize / 1000).max(1);
    let starts_hard = mono.first().is_some_and(|x| x.abs() > 0.2) || mono.iter().take(edge).any(|x| x.abs() > 0.5);
    let ends_hard = mono.last().is_some_and(|x| x.abs() > 0.05);
    if starts_hard || ends_hard {
        problems.push(format!(
            "clicks at its {}: it starts or stops at a loud sample; fade it in and out over a few milliseconds",
            match (starts_hard, ends_hard) {
                (true, true) => "start and end",
                (true, false) => "start",
                _ => "end",
            }
        ));
    }
    SoundCheck {
        name: name.to_string(),
        seconds,
        peak_db: db(peak),
        loudness_db: db(loud),
        harsh,
        centroid_hz,
        clipped,
        problems,
    }
}

/// How often one sound played in a game.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Repeats {
    pub name: String,
    pub plays: usize,
    pub per_minute: f32,
    /// Shortest time between two plays, seconds.
    pub shortest_gap_s: Option<f32>,
    /// Most plays within any 2 seconds.
    pub most_in_2s: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Repetition of each sound from a game's log: (time in seconds, name)
/// over `seconds` of play. Most played first.
pub fn repeats(log: &[(f32, String)], seconds: f32) -> Vec<Repeats> {
    let mut by: std::collections::BTreeMap<&str, Vec<f32>> = std::collections::BTreeMap::new();
    for (t, n) in log {
        by.entry(n.as_str()).or_default().push(*t);
    }
    let minutes = (seconds / 60.0).max(1.0 / 60.0);
    let mut out: Vec<Repeats> = by
        .into_iter()
        .map(|(name, mut ts)| {
            ts.sort_by(f32::total_cmp);
            let gap = ts
                .windows(2)
                .map(|w| w[1] - w[0])
                .fold(None, |m: Option<f32>, g| Some(m.map_or(g, |m| m.min(g))));
            let mut most = 0;
            let mut j = 0;
            for i in 0..ts.len() {
                while ts[i] - ts[j] >= 2.0 {
                    j += 1;
                }
                most = most.max(i - j + 1);
            }
            let per_minute = ts.len() as f32 / minutes;
            // Footsteps are meant to repeat; they are judged by bursts only.
            let steady = ["step", "land", "swim"].contains(&name);
            let problem = if most >= 8 {
                Some(format!(
                    "{most} plays within 2 seconds: a machine-gun of one sound; play it less often or skip repeats that come too fast"
                ))
            } else if !steady && per_minute > 30.0 && ts.len() >= 10 {
                Some(format!(
                    "{per_minute:.0} plays a minute: players will tire of it; give it variants (sound_design makes more) or play it less"
                ))
            } else {
                None
            };
            Repeats {
                name: name.to_string(),
                plays: ts.len(),
                per_minute,
                shortest_gap_s: gap,
                most_in_2s: most,
                problem,
            }
        })
        .collect();
    out.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| a.name.cmp(&b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, amp: f32, secs: f32) -> Vec<f32> {
        let n = (48000.0 * secs) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / 48000.0;
                // Short fades, so there are no clicks.
                let fade = (i.min(n - 1 - i) as f32 / 240.0).min(1.0);
                amp * fade * (std::f32::consts::TAU * hz * t).sin()
            })
            .collect()
    }

    #[test]
    fn soft_low_tones_pass_and_loud_harsh_ones_do_not() {
        let ok = check("hum", &tone(220.0, 0.3, 0.5), 48000);
        assert!(ok.problems.is_empty(), "{ok:?}");
        assert!(ok.harsh < 0.05);
        let bad = check("screech", &tone(6000.0, 1.0, 0.5), 48000);
        assert!(bad.harsh > 0.9, "{bad:?}");
        assert!(bad.problems.iter().any(|p| p.starts_with("distorted")), "{bad:?}");
        assert!(bad.problems.iter().any(|p| p.starts_with("harsh")), "{bad:?}");
        let mut click = tone(220.0, 0.3, 0.2);
        click[0] = 0.6;
        assert!(
            check("click", &click, 48000)
                .problems
                .iter()
                .any(|p| p.starts_with("clicks at its start"))
        );
    }

    #[test]
    fn repeats_find_bursts_and_overuse() {
        let mut log: Vec<(f32, String)> = (0..10).map(|i| (i as f32 * 0.1, "coin".to_string())).collect();
        log.extend((0..40).map(|i| (i as f32 * 1.4, "beep".to_string())));
        log.extend((0..100).map(|i| (i as f32 * 0.3, "step".to_string())));
        let r = repeats(&log, 60.0);
        let get = |n: &str| r.iter().find(|x| x.name == n).unwrap();
        assert!(get("coin").problem.as_deref().unwrap().contains("within 2 seconds"));
        assert!(get("beep").problem.as_deref().unwrap().contains("a minute"));
        assert!(get("step").problem.is_none(), "footsteps repeat on purpose");
        assert_eq!(r[0].name, "step");
    }
}
