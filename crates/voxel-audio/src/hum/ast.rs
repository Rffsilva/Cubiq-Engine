//! What a Hum source says, once read: voices (how things sound), parts
//! (what they play, bar by bar), sections and the song order, and timed
//! events for sound effects.

use serde::Serialize;

/// Oscillator shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    Sine,
    Tri,
    Saw,
    Square,
    Pulse,
    Noise,
    Pink,
    Brown,
}

impl Wave {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "sine" => Wave::Sine,
            "tri" | "triangle" => Wave::Tri,
            "saw" => Wave::Saw,
            "square" => Wave::Square,
            "pulse" => Wave::Pulse,
            "noise" | "white" => Wave::Noise,
            "pink" => Wave::Pink,
            "brown" => Wave::Brown,
            _ => return None,
        })
    }
    pub fn is_noise(self) -> bool {
        matches!(self, Wave::Noise | Wave::Pink | Wave::Brown)
    }
}

/// One sound source of a voice.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Osc {
    pub wave: Wave,
    /// Octaves, semitones and cents from the note.
    pub oct: f32,
    pub semi: f32,
    pub cents: f32,
    /// Loudness, 0..1 (several oscillators add).
    pub level: f32,
    /// Copies slightly out of tune with each other (1..8): wide, thick.
    pub unison: u32,
    /// Spread of the copies, cents.
    pub detune: f32,
    /// Pulse width 0.05..0.95 (pulse and square).
    pub pw: f32,
    /// Frequency modulation: modulator at `fm_ratio` x the pitch, depth
    /// `fm_index` (0 = off), fading over `fm_decay` seconds (0 = steady).
    pub fm_ratio: f32,
    pub fm_index: f32,
    pub fm_decay: f32,
    /// A fixed pitch in Hz instead of the note's (drums).
    pub fixed: Option<f32>,
    /// One-pole tone shaping of this source alone, Hz (0 = off).
    pub lp: f32,
    pub hp: f32,
    /// This source fades out over this many seconds (0 = follows amp).
    pub decay: f32,
}

impl Default for Osc {
    fn default() -> Self {
        Self {
            wave: Wave::Sine,
            oct: 0.0,
            semi: 0.0,
            cents: 0.0,
            level: 1.0,
            unison: 1,
            detune: 0.0,
            pw: 0.5,
            fm_ratio: 1.0,
            fm_index: 0.0,
            fm_decay: 0.0,
            fixed: None,
            lp: 0.0,
            hp: 0.0,
            decay: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    Lp,
    Hp,
    Bp,
    Notch,
}

/// A resonant filter on the whole voice, with its own envelope.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Filter {
    pub kind: FilterKind,
    pub cut: f32,
    /// Resonance 0..1 (a peak at the cut-off; near 1 it whistles).
    pub res: f32,
    /// Envelope depth in octaves (+ opens, - closes) with attack/decay.
    pub env: f32,
    pub a: f32,
    pub d: f32,
    /// How much the cut-off follows the note (0..1, 1 = fully).
    pub key: f32,
}

/// Attack, decay, sustain (level 0..1) and release, seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Adsr {
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
}

impl Default for Adsr {
    fn default() -> Self {
        Self {
            a: 0.005,
            d: 0.2,
            s: 0.7,
            r: 0.15,
        }
    }
}

/// Pitch movement of each note.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Pitch {
    /// Start this many semitones away and fall/rise to the note in `time`.
    pub from: f32,
    pub time: f32,
    /// Semitones moved over the note's length (a slide).
    pub slide: f32,
    /// Vibrato speed (Hz) and depth (semitones).
    pub vib_rate: f32,
    pub vib_depth: f32,
    /// Glide from the part's previous note, seconds (0 = jump).
    pub glide: f32,
    /// One jump of this many semitones after `jump_at` seconds (a coin's
    /// second note).
    pub jump: f32,
    pub jump_at: f32,
    /// Retro arpeggio: semitone steps cycled every `arp_rate` seconds.
    pub arp: Vec<f32>,
    pub arp_rate: f32,
}

/// Effects on a voice's sum, in order.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "fx")]
pub enum Fx {
    Drive { amount: f32 },
    Crush { bits: f32, rate: f32 },
    Delay { seconds: f32, feedback: f32, mix: f32 },
    Chorus { amount: f32 },
    Reverb { amount: f32, size: f32 },
    Tremolo { rate: f32, depth: f32 },
    Eq { low: f32, mid: f32, high: f32 },
}

/// How a voice sounds.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Voice {
    pub name: String,
    /// The built-in voice it started from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub oscs: Vec<Osc>,
    pub filters: Vec<Filter>,
    pub amp: Adsr,
    pub pitch: Pitch,
    pub fx: Vec<Fx>,
    /// Loudness of the voice, dB.
    pub level_db: f32,
    /// The note an `x` hit plays (MIDI number).
    pub note: f32,
    /// Loudness over the sound's time (`curve 0:-30 2:0 5:-6`): (seconds
    /// from the start of the sound, dB), joined in dB, held past the ends.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<(f32, f32)>,
    /// A real recording this voice plays instead of oscillators (a `take`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take: Option<Take>,
    /// Source line.
    #[serde(skip)]
    pub line: usize,
}

impl Voice {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            take: None,
            preset: None,
            oscs: Vec::new(),
            filters: Vec::new(),
            amp: Adsr::default(),
            pitch: Pitch::default(),
            fx: Vec::new(),
            level_db: 0.0,
            note: 60.0,
            curve: Vec::new(),
            line: 0,
        }
    }
    /// True when no source follows the note (every source fixed or noise).
    pub fn unpitched(&self) -> bool {
        !self.oscs.is_empty() && self.oscs.iter().all(|o| o.fixed.is_some() || o.wave.is_noise())
    }
}

/// One recording a take may play: a library id (`blade-hit-03`,
/// `builtin:impact_metal_heavy_000`) or a WAV/OGG/FLAC file in the game's
/// sounds folder (`sfx/clang.wav`), with its own cut (`@FROM+LEN`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TakeSource {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub len: Option<f32>,
}

impl TakeSource {
    /// A file in the game's sounds folder (it has an audio extension),
    /// not a library id.
    pub fn is_file(&self) -> bool {
        let l = self.name.to_ascii_lowercase();
        [".wav", ".ogg", ".flac"].iter().any(|e| l.ends_with(e))
    }
    /// As written in Hum: `id`, `id@2.05`, `id@2.05+0.45`, quoted when it
    /// has spaces.
    pub fn text(&self) -> String {
        let mut s = if self.name.contains(char::is_whitespace) || self.name.contains(';') || self.name.contains("//") {
            format!("\"{}\"", self.name)
        } else {
            self.name.clone()
        };
        if let Some(f) = self.from {
            s.push_str(&format!("@{}", fmt_num(f)));
        }
        if let Some(l) = self.len {
            if self.from.is_none() {
                s.push_str("@0");
            }
            s.push_str(&format!("+{}", fmt_num(l)));
        }
        s
    }
}

/// How a take picks among its recordings on each play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// The next one each hit (round robin), starting at the song's seed.
    #[default]
    Cycle,
    /// One at random each hit (from the seed: still deterministic).
    Random,
}

/// A voice that plays a real recording: which ones (several = a pool, one
/// per hit), how it is cut and shaped before the voice's own filters,
/// envelope and effects.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Take {
    pub sources: Vec<TakeSource>,
    /// Default cut for sources without their own: start (s) and length (s,
    /// None = to the end).
    pub from: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub len: Option<f32>,
    /// Tape speed (0.5 = an octave lower and twice as long).
    pub speed: f32,
    /// Semitones up (+) or down (-), on top of the speed.
    pub semi: f32,
    pub reverse: bool,
    /// Fade in and out of each cut, seconds.
    pub fade_in: f32,
    pub fade_out: f32,
    /// Loudest 50 ms brought to this RMS level (dBFS); None keeps the
    /// file's own level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub norm: Option<f32>,
    /// Start right on the hit (silence before it cut), so layers line up.
    pub onset: bool,
    /// Per hit: up to this many cents up or down, this many dB.
    pub vary_cents: f32,
    pub vary_db: f32,
    pub pick: Pick,
}

impl Default for Take {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            from: 0.0,
            len: None,
            speed: 1.0,
            semi: 0.0,
            reverse: false,
            fade_in: 0.002,
            fade_out: 0.01,
            norm: Some(-12.0),
            onset: false,
            vary_cents: 0.0,
            vary_db: 0.0,
            pick: Pick::Cycle,
        }
    }
}

impl Take {
    /// The take's own lines in Hum (the declaration and its take
    /// modules, without the voice modules), for writing sources.
    pub fn text(&self, name: &str) -> String {
        let d = Take::default();
        let mut mods = Vec::new();
        if self.from != d.from || self.len.is_some() {
            match self.len {
                Some(l) => mods.push(format!("trim {} {}", fmt_num(self.from), fmt_num(l))),
                None => mods.push(format!("trim {}", fmt_num(self.from))),
            }
        }
        if self.speed != d.speed {
            mods.push(format!("speed {}", fmt_num(self.speed)));
        }
        if self.semi != d.semi {
            mods.push(format!("semi {}", fmt_num(self.semi)));
        }
        if self.reverse {
            mods.push("reverse".into());
        }
        if self.fade_in != d.fade_in || self.fade_out != d.fade_out {
            mods.push(format!("fade {} {}", fmt_num(self.fade_in), fmt_num(self.fade_out)));
        }
        if self.norm != d.norm {
            match self.norm {
                Some(n) => mods.push(format!("norm {}", fmt_num(n))),
                None => mods.push("norm off".into()),
            }
        }
        if self.onset {
            mods.push("onset".into());
        }
        if self.vary_cents != 0.0 || self.vary_db != 0.0 {
            mods.push(format!("vary {} {}", fmt_num(self.vary_cents), fmt_num(self.vary_db)));
        }
        if self.pick != d.pick {
            mods.push("pick random".into());
        }
        let srcs: Vec<String> = self.sources.iter().map(TakeSource::text).collect();
        let mut s = format!("take {name} = {}", srcs.join(" "));
        if !mods.is_empty() {
            s.push_str(": ");
            s.push_str(&mods.join("; "));
        }
        s
    }
}

/// A number as short as it reads exactly (0.45, 2, -12).
pub fn fmt_num(x: f32) -> String {
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// One sounding thing in a part: a note, a chord or a hit.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    /// Start, in beats from the start of the part's bar 1.
    pub beat: f64,
    /// Length in beats (to where the next thing starts, or held).
    pub beats: f64,
    /// MIDI notes (several = a chord).
    pub notes: Vec<f32>,
    /// 0..1.
    pub vel: f32,
    /// Share of the length the note is held (staccato < 1).
    pub gate: f32,
    /// Was written as a hit (`x`): plays the voice's own note.
    pub hit: bool,
}

/// What one voice plays in a section.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Part {
    pub name: String,
    pub voice: String,
    pub vol_db: f32,
    /// Bars written (shorter parts repeat to fill their section).
    pub bars: u32,
    pub steps: Vec<Step>,
    /// The bars as written, one string each, for reports.
    pub written: Vec<String>,
    #[serde(skip)]
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Section {
    pub name: String,
    pub parts: Vec<Part>,
}

impl Section {
    /// Bars the section lasts: its longest part.
    pub fn bars(&self) -> u32 {
        self.parts.iter().map(|p| p.bars).max().unwrap_or(0)
    }
}

/// A pure tone that follows a path of (seconds, Hz, dB) points: the
/// exact way to write a recorded partial (a bird's whistle, an engine
/// harmonic, the ring of an anvil).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tone {
    pub points: Vec<[f32; 3]>,
    #[serde(skip)]
    pub line: usize,
}

/// Struck modes: each point is a sine that starts at once and dies away
/// exponentially, written (seconds, Hz, dB, ms to fall 60 dB, start
/// phase in degrees, as a cosine). The exact way to write a click, a
/// knock or a drum hit, whose waveform the noise shapes cannot keep.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ring {
    pub points: Vec<[f32; 5]>,
    #[serde(skip)]
    pub line: usize,
}

/// Noise whose spectrum is written frame by frame: `bands` log-spaced
/// bands from `lo` to `hi` Hz, one row of dB levels every `hop` seconds
/// from `at`. The exact way to write the noisy part of a recording.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shape {
    pub at: f32,
    pub hop: f32,
    pub lo: f32,
    pub hi: f32,
    pub bands: usize,
    #[serde(skip)]
    pub rows: Vec<Vec<f32>>,
    /// Gain over time for this shape alone (`envelope` right after it).
    #[serde(skip)]
    pub envelope: Option<Envelope>,
    #[serde(skip)]
    pub line: usize,
}

impl Shape {
    /// Band edges, Hz (`bands + 1` of them).
    pub fn edges(&self) -> Vec<f32> {
        band_edges(self.lo, self.hi, self.bands)
    }
    pub fn seconds(&self) -> f32 {
        self.at + self.rows.len() as f32 * self.hop
    }
}

/// A low waveform written sample by sample (`rate` samples a second from
/// `at`, amplitude 1 = full scale), joined smoothly (band-limited to half
/// the rate). The exact way to write the deep part of a recording (kick
/// drums, sub bass, booms), whose shape in time no band can hold.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Waveform {
    pub at: f32,
    pub rate: f32,
    #[serde(skip)]
    pub samples: Vec<f32>,
    #[serde(skip)]
    pub line: usize,
}

impl Waveform {
    pub fn seconds(&self) -> f32 {
        self.at + self.samples.len() as f32 / self.rate
    }
}

/// `n` log-spaced bands from `lo` to `hi`: their `n + 1` edges.
pub fn band_edges(lo: f32, hi: f32, n: usize) -> Vec<f32> {
    let n = n.max(1);
    (0..=n).map(|i| lo * (hi / lo).powf(i as f32 / n as f32)).collect()
}

/// A sound at a time in seconds (for effects made of layers).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct At {
    pub seconds: f32,
    pub voice: String,
    pub notes: Vec<f32>,
    pub hit: bool,
    pub length: f32,
    pub vel: f32,
    #[serde(skip)]
    pub line: usize,
}

/// A key: tonic (0 = C) and scale steps.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Key {
    pub tonic: i32,
    pub mode: String,
    pub steps: Vec<i32>,
}

impl Key {
    pub fn name(&self) -> String {
        format!("{} {}", super::theory::pc_name(self.tonic), self.mode)
    }
    pub fn contains(&self, midi: i32) -> bool {
        self.steps.contains(&(midi - self.tonic).rem_euclid(12))
    }
}

/// A whole Hum source, read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Song {
    pub tempo: f32,
    /// Beats in a bar and the note value of a beat (4/4, 3/4, 6/8).
    pub meter: (u32, u32),
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    pub swing: f32,
    /// The end runs into the start (music that repeats).
    pub looped: bool,
    pub gain_db: f32,
    /// Master room, 0..1.
    pub reverb: f32,
    /// Fixed length in seconds (otherwise from the score).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    /// What it is meant to be ("door", "tense stealth"), with optional
    /// checks ("len=0-0.2"): the ears check that it fits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meant: Option<String>,
    pub voices: Vec<Voice>,
    pub sections: Vec<Section>,
    /// Section order (indexes into `sections`).
    pub order: Vec<usize>,
    pub events: Vec<At>,
    /// Exact layers (recordings written as Hum): tones and noise shapes.
    pub tones: Vec<Tone>,
    pub rings: Vec<Ring>,
    pub shapes: Vec<Shape>,
    /// Low waveforms written sample by sample.
    pub waves: Vec<Waveform>,
    /// Pull peaks under the ceiling (on by default; `limit off` keeps a
    /// written recording exact).
    pub limit: bool,
    /// With `limit fit` (and the limiter off): peaks over full scale are
    /// folded back while every moment keeps its spectrum, the way a loud,
    /// dense recording fits under full scale, instead of clipping harshly.
    pub fit: bool,
    /// Only this band is heard (`band 40 9000`: a high-pass and a
    /// low-pass on the whole sound), Hz.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band: Option<(f32, f32)>,
    /// The whole mix's loudness over time (`curve 0:-6 4:0`): (seconds,
    /// dB), joined in dB, held past the ends.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<(f32, f32)>,
    /// The whole mix's brightness over time (`bright 0:-12 8:0`): dB on
    /// everything above about 2 kHz, joined in dB.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bright: Vec<(f32, f32)>,
    /// Tone of the whole mix (`eq low=+2 mid=0 high=-3`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq: Option<Fx>,
    /// Loudness over time for the whole sound (`envelope hop=2.5ms` and
    /// `~` rows of dB): sharpens hits that the noise shapes blur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub envelope: Option<Envelope>,
    /// Picks and variations of takes start from this (`seed 3`): another
    /// seed, another take of the same sound.
    pub seed: u32,
}

/// A gain curve: one dB value every `hop` seconds, joined smoothly.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Envelope {
    pub hop: f32,
    pub db: Vec<f32>,
    pub line: usize,
}

impl Default for Song {
    fn default() -> Self {
        Self {
            tempo: 120.0,
            meter: (4, 4),
            key: None,
            swing: 0.0,
            looped: false,
            gain_db: 0.0,
            reverb: 0.0,
            length: None,
            meant: None,
            envelope: None,
            voices: Vec::new(),
            sections: Vec::new(),
            order: Vec::new(),
            events: Vec::new(),
            tones: Vec::new(),
            rings: Vec::new(),
            shapes: Vec::new(),
            waves: Vec::new(),
            limit: true,
            fit: false,
            band: None,
            curve: Vec::new(),
            bright: Vec::new(),
            eq: None,
            seed: 0,
        }
    }
}

impl Song {
    /// Quarter-note beats in a bar.
    pub fn bar_beats(&self) -> f64 {
        self.meter.0 as f64 * 4.0 / self.meter.1 as f64
    }
    pub fn beat_seconds(&self) -> f64 {
        60.0 / self.tempo as f64
    }
    pub fn voice(&self, name: &str) -> Option<&Voice> {
        self.voices.iter().find(|v| v.name == name)
    }
    /// Total bars in song order.
    pub fn bars(&self) -> u32 {
        self.order.iter().map(|i| self.sections[*i].bars()).sum()
    }
    /// Length of the score in seconds (before tails), events included.
    pub fn score_seconds(&self) -> f64 {
        let bars = self.bars() as f64 * self.bar_beats() * self.beat_seconds();
        let ev = self.events.iter().map(|e| (e.seconds + e.length) as f64).fold(0.0, f64::max);
        let tones = self
            .tones
            .iter()
            .filter_map(|t| t.points.last())
            .map(|p| p[0] as f64)
            .fold(0.0, f64::max);
        let shapes = self.shapes.iter().map(|s| s.seconds() as f64).fold(0.0, f64::max);
        let rings = self
            .rings
            .iter()
            .flat_map(|r| r.points.iter())
            .map(|p| (p[0] + p[3] * 0.001) as f64)
            .fold(0.0, f64::max);
        let waves = self.waves.iter().map(|w| w.seconds() as f64).fold(0.0, f64::max);
        bars.max(ev).max(tones).max(shapes).max(rings).max(waves)
    }
}
