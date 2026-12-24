//! Reading Hum source into a [`Song`]. Every mistake is reported with its
//! line and a hint, and reading goes on so one call shows them all.

use serde::Serialize;

use super::ast::*;
use super::presets;
use super::theory::{parse_chord, parse_key, parse_note};

/// A mistake in the source.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HumError {
    /// Line number, from 1.
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for HumError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Read a whole source. Errors come back all together.
pub fn parse(src: &str) -> Result<Song, Vec<HumError>> {
    let mut p = Parser::default();
    p.run(src);
    if p.errors.is_empty() { Ok(p.finish()) } else { Err(p.errors) }
}

#[derive(Default)]
struct Parser {
    song: Song,
    errors: Vec<HumError>,
    /// Where the next indented line goes.
    ctx: Ctx,
    /// The context before the current line (an `envelope` right after a
    /// shape's rows belongs to that shape).
    before: Ctx,
    /// Categories an override voice has set (so a preset's are replaced).
    touched: Vec<&'static str>,
    order: Option<(Vec<String>, usize)>,
    current_section: Option<usize>,
    part_opts: std::collections::HashMap<(usize, usize), PartOpts>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Ctx {
    #[default]
    Top,
    Voice(usize),
    Part(usize, usize),
    Shape(usize),
    Envelope(Option<usize>),
    Wave(usize),
}

/// Cut a `//` comment.
fn strip(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
}

/// A number with an optional unit: "2k", "300hz", "20ms", "-6db", "0.5s".
pub fn num(s: &str) -> Option<f32> {
    let l = s.trim().to_ascii_lowercase();
    let l = l.strip_prefix('+').unwrap_or(&l);
    let (body, mul) = if let Some(b) = l.strip_suffix("ms") {
        (b, 0.001)
    } else if let Some(b) = l.strip_suffix("khz") {
        (b, 1000.0)
    } else if let Some(b) = l.strip_suffix("hz") {
        (b, 1.0)
    } else if let Some(b) = l.strip_suffix("db") {
        (b, 1.0)
    } else if let Some(b) = l.strip_suffix('k') {
        (b, 1000.0)
    } else if let Some(b) = l.strip_suffix('s') {
        (b, 1.0)
    } else {
        (l, 1.0)
    };
    let v: f32 = body.parse().ok()?;
    v.is_finite().then_some(v * mul)
}

impl Parser {
    fn err(&mut self, line: usize, msg: impl Into<String>) {
        if self.errors.len() < 50 {
            self.errors.push(HumError { line, message: msg.into() });
        }
    }

    fn run(&mut self, src: &str) {
        for (i, raw) in src.lines().enumerate() {
            let ln = i + 1;
            let text = strip(raw);
            if text.trim().is_empty() {
                continue;
            }
            let indented = text.starts_with(' ') || text.starts_with('\t');
            let t = text.trim();
            if let Some(row) = t.strip_prefix('~') {
                match self.ctx {
                    Ctx::Shape(s) => self.shape_row(ln, s, row),
                    Ctx::Envelope(s) => self.envelope_row(ln, s, row),
                    Ctx::Wave(w) => self.wave_row(ln, w, row),
                    _ => self.err(ln, "rows ('~ -40 -38 ...') must follow a 'shape', 'envelope' or 'wave' line"),
                }
                continue;
            }
            if t.starts_with('|') {
                match self.ctx {
                    Ctx::Part(s, p) => self.bars(ln, s, p, t),
                    _ => self.err(
                        ln,
                        "bars ('| ... |') must follow a part line, e.g. 'part lead voice=lead' or 'lead:'",
                    ),
                }
                continue;
            }
            if indented && let Ctx::Voice(v) = self.ctx {
                for m in t.split(';') {
                    if !m.trim().is_empty() {
                        self.module(ln, v, m.trim());
                    }
                }
                continue;
            }
            self.before = self.ctx;
            self.ctx = Ctx::Top;
            self.statement(ln, t);
        }
    }

    fn statement(&mut self, ln: usize, t: &str) {
        let (head, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        let rest = rest.trim();
        match head {
            "tempo" | "bpm" => match num(rest) {
                Some(v) if (20.0..=400.0).contains(&v) => self.song.tempo = v,
                _ => self.err(ln, "tempo takes beats per minute, 20 to 400: 'tempo 120'"),
            },
            "meter" | "time" => {
                let ok = rest
                    .split_once('/')
                    .and_then(|(a, b)| Some((a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?)));
                match ok {
                    Some((a, b)) if (1..=16).contains(&a) && [2, 4, 8, 16].contains(&b) => self.song.meter = (a, b),
                    _ => self.err(ln, "meter is beats/value, like 'meter 4/4', 'meter 3/4' or 'meter 6/8'"),
                }
            }
            "key" => {
                let mut w = rest.split_whitespace();
                let tonic = w.next().unwrap_or("");
                let mode = w.next().unwrap_or("major");
                match parse_key(tonic, mode) {
                    Some(k) => self.song.key = Some(k),
                    None => self.err(
                        ln,
                        "key is a note and a mode: 'key D minor' (modes: major, minor, dorian, phrygian, lydian, mixolydian, locrian, harmonic_minor, pentatonic, minor_pentatonic, blues)",
                    ),
                }
            }
            "swing" => match num(rest) {
                Some(v) if (0.0..=0.5).contains(&v) => self.song.swing = v,
                _ => self.err(ln, "swing is 0 to 0.5 (0.33 = triplet feel): 'swing 0.2'"),
            },
            "envelope" => self.envelope(ln, rest),
            "curve" | "bright" => match points(rest) {
                Ok(p) if head == "curve" => self.song.curve = p,
                Ok(p) => self.song.bright = p,
                Err(e) => self.err(ln, format!("{head}: {e}")),
            },
            "eq" => {
                let (mut pos, mut kv) = (Vec::new(), Vec::new());
                for a in rest.split_whitespace() {
                    match a.split_once('=') {
                        Some(x) => kv.push(x),
                        None => pos.push(a),
                    }
                }
                match fx_from("eq", &pos, &kv) {
                    Ok(f) => self.song.eq = Some(f),
                    Err(e) => self.err(ln, e),
                }
            }
            "band" => {
                let v: Vec<Option<f32>> = rest.split_whitespace().map(num).collect();
                match v[..] {
                    [Some(lo), Some(hi)] if (0.0..hi).contains(&lo) && hi <= 24000.0 => self.song.band = Some((lo, hi)),
                    _ => self.err(ln, "band is the lowest and highest Hz heard: 'band 40 9000' (0 = no high-pass)"),
                }
            }
            "limit" => match rest {
                "" | "on" | "yes" | "true" => {
                    self.song.limit = true;
                    self.song.fit = false;
                }
                "off" | "no" | "false" => {
                    self.song.limit = false;
                    self.song.fit = false;
                }
                "fit" => {
                    self.song.limit = false;
                    self.song.fit = true;
                }
                _ => self.err(ln, "'limit', 'limit off' or 'limit fit'"),
            },
            "loop" => match rest {
                "" | "on" | "yes" | "true" => self.song.looped = true,
                "off" | "no" | "false" => self.song.looped = false,
                _ => self.err(ln, "'loop' or 'loop off'"),
            },
            "gain" => match num(rest) {
                Some(v) if (-60.0..=12.0).contains(&v) => self.song.gain_db = v,
                _ => self.err(ln, "gain is decibels, -60 to 12: 'gain -3'"),
            },
            "reverb" => match num(rest) {
                Some(v) if (0.0..=1.0).contains(&v) => self.song.reverb = v,
                _ => self.err(ln, "master reverb is 0 to 1: 'reverb 0.2'"),
            },
            "length" => match num(rest) {
                Some(v) if v > 0.0 && v <= super::MAX_SECONDS => self.song.length = Some(v),
                _ => self.err(ln, format!("length is seconds, up to {}: 'length 1.5'", super::MAX_SECONDS)),
            },
            "meant" => {
                if rest.is_empty() {
                    self.err(ln, "say what it is meant to be: 'meant door' or 'meant tense stealth music'");
                } else if let Err(e) = super::fit::check_line(rest) {
                    self.err(ln, e);
                } else {
                    self.song.meant = Some(rest.to_string());
                }
            }
            "voice" => self.voice(ln, rest),
            "take" => self.take(ln, rest),
            "seed" => match rest.parse::<u32>() {
                Ok(v) => self.song.seed = v,
                Err(_) => self.err(ln, "seed is a whole number, 0 or more: 'seed 3' (another seed picks other takes)"),
            },
            "section" => {
                let name = rest.split_whitespace().next().unwrap_or("");
                if name.is_empty() {
                    self.err(ln, "a section needs a name: 'section verse'");
                    return;
                }
                if self.song.sections.iter().any(|s| s.name == name) {
                    self.err(ln, format!("section '{name}' is defined twice"));
                    return;
                }
                // An implicit first section with no parts gives way.
                if self.song.sections.len() == 1 && self.song.sections[0].name.is_empty() && self.song.sections[0].parts.is_empty() {
                    self.song.sections.clear();
                }
                self.song.sections.push(Section {
                    name: name.to_string(),
                    parts: Vec::new(),
                });
                self.current_section = Some(self.song.sections.len() - 1);
            }
            "song" | "order" | "arrange" => {
                self.order = Some((rest.split_whitespace().map(str::to_string).collect(), ln));
            }
            "part" => self.part(ln, rest),
            "tone" | "tone:" => self.tone(ln, rest),
            "ring" | "ring:" => self.ring(ln, rest),
            "shape" => self.shape(ln, rest),
            "wave" => self.wave(ln, rest),
            "at" => self.at(ln, rest),
            _ => {
                // NAME: | bars |  or  NAME vol=-3: | bars |
                if let Some((h, bars)) = t.split_once(':') {
                    let mut words = h.split_whitespace();
                    let name = words.next().unwrap_or("");
                    let opts: Vec<&str> = words.collect();
                    if valid_name(name) {
                        let line = format!("{name} voice={name} {}", opts.join(" "));
                        self.part(ln, &line);
                        let b = bars.trim();
                        if !b.is_empty()
                            && let Ctx::Part(s, p) = self.ctx
                        {
                            self.bars(ln, s, p, b);
                        }
                        return;
                    }
                }
                self.err(
                    ln,
                    format!(
                        "unknown statement '{head}'. Statements: tempo, meter, key, swing, loop, gain, reverb, band, eq, curve, bright, length, seed, voice, take, section, song, part, at, or 'VOICE: | bars |'"
                    ),
                );
            }
        }
    }

    fn voice(&mut self, ln: usize, rest: &str) {
        // voice NAME [= PRESET] [: mods; ...]
        let (decl, inline) = match rest.split_once(':') {
            Some((a, b)) => (a.trim(), Some(b)),
            None => (rest, None),
        };
        let (name, preset) = match decl.split_once('=') {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (decl.trim(), None),
        };
        if !valid_name(name) {
            self.err(ln, "a voice needs a name of letters, digits, '_' or '-': 'voice lead = pluck'");
            return;
        }
        if self.song.voice(name).is_some() {
            self.err(ln, format!("voice '{name}' is defined twice"));
            return;
        }
        let mut v = match preset {
            // An earlier voice of this sound first, then a built-in.
            Some(p) => match self.song.voice(p).cloned().or_else(|| presets::voice(p)) {
                Some(mut pv) => {
                    pv.name = name.to_string();
                    pv.preset = Some(p.to_string());
                    pv
                }
                None => {
                    self.err(
                        ln,
                        format!(
                            "no voice '{p}' defined above and no built-in voice '{p}'; built-ins: {}",
                            presets::names().join(", ")
                        ),
                    );
                    Voice::new(name)
                }
            },
            None => Voice::new(name),
        };
        v.line = ln;
        self.song.voices.push(v);
        let idx = self.song.voices.len() - 1;
        self.touched.clear();
        self.ctx = Ctx::Voice(idx);
        if let Some(m) = inline {
            for m in m.split(';') {
                if !m.trim().is_empty() {
                    self.module(ln, idx, m.trim());
                }
            }
        }
    }

    fn take(&mut self, ln: usize, rest: &str) {
        // take NAME = SOURCE [SOURCE...] [: mods; ...]
        let Some((name, after)) = rest.split_once('=') else {
            self.err(
                ln,
                "a take is 'take NAME = SOURCE...': a library id (sound_find finds them) or a file in the game's sounds folder, e.g. 'take steel = sword-clash-03' or 'take door = sfx/door.ogg'",
            );
            return;
        };
        let name = name.trim();
        if !valid_name(name) {
            self.err(
                ln,
                "a take needs a name of letters, digits, '_' or '-': 'take steel = sword-clash-03'",
            );
            return;
        }
        if self.song.voice(name).is_some() {
            self.err(ln, format!("voice or take '{name}' is defined twice"));
            return;
        }
        let (srcs, inline) = split_take_modules(after);
        let sources = match take_sources(srcs) {
            Ok(s) => s,
            Err(e) => {
                self.err(ln, format!("take '{name}': {e}"));
                return;
            }
        };
        let mut v = Voice::new(name);
        v.take = Some(Take {
            sources,
            ..Take::default()
        });
        // A recording sounds as it is: no decay, a short release.
        v.amp = Adsr {
            a: 0.0,
            d: 0.0,
            s: 1.0,
            r: 0.02,
        };
        v.line = ln;
        self.song.voices.push(v);
        let idx = self.song.voices.len() - 1;
        self.touched.clear();
        self.ctx = Ctx::Voice(idx);
        if let Some(m) = inline {
            for m in m.split(';') {
                if !m.trim().is_empty() {
                    self.module(ln, idx, m.trim());
                }
            }
        }
    }

    /// Replace a preset's category the first time an override sets it.
    fn touch(&mut self, v: usize, cat: &'static str) {
        if self.touched.contains(&cat) {
            return;
        }
        self.touched.push(cat);
        let voice = &mut self.song.voices[v];
        if voice.preset.is_some() {
            match cat {
                "osc" => voice.oscs.clear(),
                "filter" => voice.filters.clear(),
                "fx" => voice.fx.clear(),
                _ => {}
            }
        }
    }

    fn module(&mut self, ln: usize, v: usize, text: &str) {
        let head = text.split_whitespace().next().unwrap_or("");
        if let Some(t) = self.song.voices[v].take.as_mut() {
            match take_module(t, text) {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => {
                    self.err(ln, e);
                    return;
                }
            }
            if matches!(head, "osc" | "noise") {
                self.err(
                    ln,
                    format!(
                        "'{head}' in take '{}': a take plays a recording; put synthesized layers in a voice of their own and play both with 'at'",
                        self.song.voices[v].name
                    ),
                );
                return;
            }
        }
        let cat = match head {
            "osc" | "noise" => Some("osc"),
            "filter" => Some("filter"),
            "drive" | "crush" | "delay" | "chorus" | "reverb" | "tremolo" | "eq" => Some("fx"),
            _ => None,
        };
        if let Some(c) = cat {
            self.touch(v, c);
        }
        if let Err(e) = module_into(&mut self.song.voices[v], text) {
            if self.song.voices[v].take.is_some() && e.starts_with("unknown voice module") {
                self.err(
                    ln,
                    format!("{e}; take modules: trim, speed, semi, reverse, fade, norm, onset, vary, pick"),
                );
            } else {
                self.err(ln, e);
            }
        }
    }

    fn section_index(&mut self) -> usize {
        match self.current_section {
            Some(s) => s,
            None => {
                self.song.sections.push(Section::default());
                self.current_section = Some(self.song.sections.len() - 1);
                self.song.sections.len() - 1
            }
        }
    }

    fn part(&mut self, ln: usize, rest: &str) {
        // part NAME voice=V vol=dB oct=N gate=G [: bars]
        let (decl, inline) = match rest.split_once(':') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        let mut words = decl.split_whitespace();
        let name = words.next().unwrap_or("").to_string();
        if !valid_name(&name) {
            self.err(ln, "a part needs a name: 'part melody voice=lead'");
            return;
        }
        let mut part = Part {
            name: name.clone(),
            voice: name.clone(),
            vol_db: 0.0,
            bars: 0,
            steps: Vec::new(),
            written: Vec::new(),
            line: ln,
        };
        let mut opts = PartOpts { oct: 4, gate: 1.0 };
        for w in words {
            let Some((k, val)) = w.split_once('=') else {
                self.err(ln, format!("'{w}': part settings are key=value (voice, vol, oct, gate)"));
                continue;
            };
            match k {
                "voice" => part.voice = val.to_string(),
                "vol" | "volume" | "level" => match num(val) {
                    Some(x) if (-60.0..=12.0).contains(&x) => part.vol_db = x,
                    _ => self.err(ln, "vol is decibels, -60 to 12"),
                },
                "oct" | "octave" => match val.parse::<i32>() {
                    Ok(o) if (0..=8).contains(&o) => opts.oct = o,
                    _ => self.err(ln, "oct is the octave for notes written without one, 0 to 8"),
                },
                "gate" => match num(val) {
                    Some(g) if (0.05..=1.0).contains(&g) => opts.gate = g,
                    _ => self.err(ln, "gate is the share of each note held, 0.05 to 1"),
                },
                _ => self.err(ln, format!("unknown part setting '{k}' (voice, vol, oct, gate)")),
            }
        }
        let s = self.section_index();
        if self.song.sections[s].parts.iter().any(|p| p.name == name) {
            self.err(
                ln,
                format!("part '{name}' is already in this section; give the second a new name with voice=..."),
            );
            return;
        }
        self.song.sections[s].parts.push(part);
        let p = self.song.sections[s].parts.len() - 1;
        self.part_opts.insert((s, p), opts);
        self.ctx = Ctx::Part(s, p);
        if let Some(b) = inline
            && !b.trim().is_empty()
        {
            self.bars(ln, s, p, b.trim());
        }
    }

    fn bars(&mut self, ln: usize, s: usize, p: usize, text: &str) {
        let opts = self.part_opts.get(&(s, p)).copied().unwrap_or(PartOpts { oct: 4, gate: 1.0 });
        let bar_beats = self.song.bar_beats();
        for bar in text.split('|') {
            let bar = bar.trim();
            if bar.is_empty() {
                continue;
            }
            let part = &mut self.song.sections[s].parts[p];
            // % repeats the previous bar; %3 three times.
            if let Some(n) = bar.strip_prefix('%') {
                let times = if n.is_empty() { Some(1) } else { n.trim().parse::<u32>().ok() };
                let Some(times) = times.filter(|t| (1..=64).contains(t)) else {
                    self.err(ln, "'%' repeats the previous bar, '%3' three times");
                    continue;
                };
                if part.bars == 0 {
                    self.err(ln, "'%' needs a bar before it");
                    continue;
                }
                let last = part.bars - 1;
                let start = last as f64 * bar_beats;
                let prev: Vec<Step> = part
                    .steps
                    .iter()
                    .filter(|st| st.beat >= start - 1e-9 && st.beat < start + bar_beats - 1e-9)
                    .cloned()
                    .collect();
                let written = part.written.last().cloned().unwrap_or_default();
                for _ in 0..times {
                    let off = (part.bars - last) as f64 * bar_beats;
                    for st in &prev {
                        let mut st = st.clone();
                        st.beat += off;
                        part.steps.push(st);
                    }
                    part.written.push(written.clone());
                    part.bars += 1;
                }
                continue;
            }
            let tokens = match tokenize(bar) {
                Ok(t) => t,
                Err(e) => {
                    self.err(ln, format!("bar '{bar}': {e}"));
                    continue;
                }
            };
            let tree = match group(&tokens) {
                Ok(t) => t,
                Err(e) => {
                    self.err(ln, format!("bar '{bar}': {e}"));
                    continue;
                }
            };
            let start = part.bars as f64 * bar_beats;
            let mut errs = Vec::new();
            let part = &mut self.song.sections[s].parts[p];
            place(&tree, start, bar_beats, opts, part, &mut errs);
            part.written.push(bar.to_string());
            part.bars += 1;
            for e in errs {
                self.err(ln, format!("bar '{bar}': {e}"));
            }
        }
    }

    fn at(&mut self, ln: usize, rest: &str) {
        // at SECONDS VOICE NOTE LENGTH [VEL]
        // (A take may leave the length out: it plays the whole cut.)
        let w: Vec<&str> = rest.split_whitespace().collect();
        if w.len() < 3 {
            self.err(
                ln,
                "'at SECONDS VOICE NOTE LENGTH [VELOCITY]', e.g. 'at 0.05 boom C2 0.8' or 'at 0 hit x 0.3' (a take may leave out the length: 'at 0 steel x')",
            );
            return;
        }
        let Some(t) = num(w[0]).filter(|t| (0.0..super::MAX_SECONDS).contains(t)) else {
            self.err(ln, "the time is seconds from the start");
            return;
        };
        let len = match w.get(3) {
            // 0: the whole take (checked when it renders).
            None => 0.0,
            Some(l) => match num(l).filter(|l| *l > 0.0 && *l <= super::MAX_SECONDS) {
                Some(l) => l,
                None => {
                    self.err(ln, "the length is seconds");
                    return;
                }
            },
        };
        let vel = match w.get(4) {
            Some(v) => match num(v) {
                Some(v) if (0.0..=1.0).contains(&v) => v,
                _ => {
                    self.err(ln, "velocity is 0 to 1");
                    return;
                }
            },
            None => 0.8,
        };
        let (notes, hit) = match leaf_notes(w[2], 4) {
            Ok(Leaf::Sound { notes, hit, .. }) => (notes, hit),
            _ => {
                self.err(
                    ln,
                    format!("'{}': a note (C4), a chord ([C4 E4] or {{Am}}) or x for the voice's own note", w[2]),
                );
                return;
            }
        };
        self.song.events.push(At {
            seconds: t,
            voice: w[1].to_string(),
            notes,
            hit,
            length: len,
            vel,
            line: ln,
        });
    }

    fn tone(&mut self, ln: usize, rest: &str) {
        // tone [NAME]: T:HZ:DB T:HZ:DB ...
        let pts = match rest.split_once(": ") {
            Some((h, p)) if !h.contains(':') => p,
            _ => rest.trim_start_matches(':'),
        };
        let mut points = Vec::new();
        for tok in pts.split_whitespace() {
            let v: Vec<Option<f32>> = tok.split(':').map(num).collect();
            match v.as_slice() {
                [Some(t), Some(hz), Some(d)] if *t >= 0.0 && *hz > 0.0 && *hz < 24000.0 => points.push([*t, *hz, *d]),
                _ => {
                    self.err(ln, format!("tone point '{tok}' should be SECONDS:HZ:DB, like 0.05:440:-12"));
                    return;
                }
            }
        }
        if points.is_empty() {
            self.err(ln, "a tone needs points: 'tone: 0:440:-20 0.1:440:-12 0.5:430:-60'");
            return;
        }
        if points.windows(2).any(|w| w[1][0] < w[0][0]) {
            self.err(ln, "tone points must go forward in time");
            return;
        }
        self.song.tones.push(Tone { points, line: ln });
    }

    fn ring(&mut self, ln: usize, rest: &str) {
        // ring: T:HZ:DB:MS:DEG ...
        let mut points = Vec::new();
        for tok in rest.trim_start_matches(':').split_whitespace() {
            let v: Vec<Option<f32>> = tok.split(':').map(num).collect();
            match v.as_slice() {
                [Some(t), Some(hz), Some(d), Some(ms), rest @ ..]
                    if *t >= 0.0 && *hz > 0.0 && *hz < 24000.0 && *ms > 0.0 && *ms <= 60000.0 && rest.len() <= 1 =>
                {
                    let deg = match rest {
                        [Some(p)] => *p,
                        [] => 0.0,
                        _ => {
                            self.err(ln, format!("ring point '{tok}' has a bad phase"));
                            return;
                        }
                    };
                    points.push([*t, *hz, *d, *ms, deg]);
                }
                _ => {
                    self.err(
                        ln,
                        format!("ring point '{tok}' should be SECONDS:HZ:DB:MS[:DEGREES], like 0.01:180:-12:40:90"),
                    );
                    return;
                }
            }
        }
        if points.is_empty() {
            self.err(ln, "a ring needs points: 'ring: 0:180:-12:40 0:410:-20:15:90'");
            return;
        }
        self.song.rings.push(Ring { points, line: ln });
    }

    fn shape(&mut self, ln: usize, rest: &str) {
        // shape hop=5ms lo=30 hi=20000 bands=64 at=0
        let mut s = Shape {
            at: 0.0,
            hop: 0.005,
            lo: 30.0,
            hi: 20000.0,
            bands: 64,
            rows: Vec::new(),
            envelope: None,
            line: ln,
        };
        for tok in rest.split_whitespace() {
            let Some((k, v)) = tok.split_once('=') else {
                self.err(ln, format!("shape: '{tok}' should be key=value (hop, lo, hi, bands, at)"));
                return;
            };
            let Some(x) = num(v) else {
                self.err(ln, format!("shape: '{v}' is not a number"));
                return;
            };
            match k {
                "hop" if (0.001..=0.1).contains(&x) => s.hop = x,
                "lo" if (10.0..20000.0).contains(&x) => s.lo = x,
                "hi" if (100.0..=24000.0).contains(&x) => s.hi = x,
                "bands" if (1.0..=256.0).contains(&x) => s.bands = x as usize,
                "at" if x >= 0.0 => s.at = x,
                _ => {
                    self.err(
                        ln,
                        format!("shape: {k}={v} is out of range (hop 1-100 ms, lo/hi Hz, bands 1-256, at >= 0)"),
                    );
                    return;
                }
            }
        }
        if s.hi <= s.lo {
            self.err(ln, "shape: hi must be above lo");
            return;
        }
        self.song.shapes.push(s);
        self.ctx = Ctx::Shape(self.song.shapes.len() - 1);
    }

    fn wave(&mut self, ln: usize, rest: &str) {
        // wave rate=600 at=0, then rows of samples.
        let mut w = Waveform {
            at: 0.0,
            rate: 600.0,
            samples: Vec::new(),
            line: ln,
        };
        for tok in rest.split_whitespace() {
            let parsed = tok.split_once('=').and_then(|(k, v)| Some((k, num(v)?)));
            match parsed {
                Some(("rate", x)) if (50.0..=24000.0).contains(&x) => w.rate = x,
                Some(("at", x)) if x >= 0.0 => w.at = x,
                _ => {
                    self.err(
                        ln,
                        format!("wave: '{tok}' should be rate=50-24000 or at=seconds: 'wave rate=600 at=0'"),
                    );
                    return;
                }
            }
        }
        self.song.waves.push(w);
        self.ctx = Ctx::Wave(self.song.waves.len() - 1);
    }

    fn wave_row(&mut self, ln: usize, w: usize, row: &str) {
        let mut v = Vec::new();
        for tok in row.split_whitespace() {
            match tok.parse::<f32>() {
                Ok(x) if x.is_finite() && x.abs() <= 4.0 => v.push(x),
                _ => {
                    self.err(ln, format!("wave: '{tok}' is not a sample (-4 to 4, 1 = full scale)"));
                    return;
                }
            }
        }
        self.song.waves[w].samples.extend(v);
    }

    fn envelope(&mut self, ln: usize, rest: &str) {
        // envelope hop=2.5ms, then rows of dB.
        let mut hop = 0.0025;
        for tok in rest.split_whitespace() {
            match tok.split_once('=') {
                Some(("hop", v)) => match num(v) {
                    Some(x) if (0.0005..=0.1).contains(&x) => hop = x,
                    _ => {
                        self.err(ln, "envelope: hop is 0.5 to 100 ms: 'envelope hop=2.5ms'");
                        return;
                    }
                },
                _ => {
                    self.err(ln, format!("envelope: '{tok}' should be hop=..."));
                    return;
                }
            }
        }
        // Right after a shape it shapes that shape; elsewhere the whole sound.
        let e = Some(Envelope {
            hop,
            db: Vec::new(),
            line: ln,
        });
        if let Ctx::Shape(s) = self.before {
            self.song.shapes[s].envelope = e;
            self.ctx = Ctx::Envelope(Some(s));
        } else {
            self.song.envelope = e;
            self.ctx = Ctx::Envelope(None);
        }
    }

    fn envelope_row(&mut self, ln: usize, s: Option<usize>, row: &str) {
        let mut v = Vec::new();
        for tok in row.split_whitespace() {
            match num(tok) {
                Some(x) if (-120.0..=40.0).contains(&x) => v.push(x),
                _ => {
                    self.err(ln, format!("envelope: '{tok}' is not a level in dB (-120 to 40)"));
                    return;
                }
            }
        }
        let e = match s {
            Some(s) => self.song.shapes[s].envelope.as_mut(),
            None => self.song.envelope.as_mut(),
        };
        if let Some(e) = e {
            e.db.extend(v);
        }
    }

    fn shape_row(&mut self, ln: usize, s: usize, row: &str) {
        let row = row.trim();
        // "~= 3": the previous row three more times.
        if let Some(n) = row.strip_prefix('=') {
            let n = n.trim().parse::<usize>().unwrap_or(1);
            if let Some(last) = self.song.shapes[s].rows.last().cloned() {
                for _ in 0..n {
                    self.song.shapes[s].rows.push(last.clone());
                }
            } else {
                self.err(ln, "'~=' repeats the previous row, but there is none yet");
            }
            return;
        }
        let want = self.song.shapes[s].bands;
        let v: Vec<f32> = row.split_whitespace().filter_map(num).collect();
        if v.len() != want {
            self.err(ln, format!("this shape has {want} bands, but the row has {} numbers", v.len()));
            return;
        }
        self.song.shapes[s].rows.push(v);
    }

    fn finish(mut self) -> Song {
        if self.song.sections.is_empty() {
            self.song.sections.push(Section::default());
        }
        // Song order.
        match self.order.take() {
            Some((names, ln)) => {
                for n in names {
                    match self.song.sections.iter().position(|s| s.name == n) {
                        Some(i) => self.song.order.push(i),
                        None => self.errors.push(HumError {
                            line: ln,
                            message: format!(
                                "no section '{n}'; sections: {}",
                                self.song.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
                            ),
                        }),
                    }
                }
            }
            None => self.song.order = (0..self.song.sections.len()).collect(),
        }
        self.song
    }
}

#[derive(Clone, Copy)]
struct PartOpts {
    oct: i32,
    gate: f32,
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Set one module line on a voice. Returns the category it set.
pub(crate) fn module_into(v: &mut Voice, text: &str) -> Result<(), String> {
    let mut words = text.split_whitespace();
    let head = words.next().unwrap_or("");
    let args: Vec<&str> = words.collect();
    let mut pos: Vec<&str> = Vec::new();
    let mut kv: Vec<(&str, &str)> = Vec::new();
    for a in &args {
        match a.split_once('=') {
            Some((k, val)) => kv.push((k, val)),
            None => pos.push(a),
        }
    }
    fn get<'a>(kv: &[(&str, &'a str)], k: &str) -> Option<&'a str> {
        kv.iter().find(|(kk, _)| *kk == k).map(|(_, v)| *v)
    }
    let n = |s: &str, what: &str| num(s).ok_or_else(|| format!("{what}: '{s}' is not a number"));
    let check_keys = |kv: &[(&str, &str)], allowed: &[&str]| -> Result<(), String> {
        for (k, _) in kv {
            if !allowed.contains(k) {
                return Err(format!("{head}: unknown setting '{k}' (settings: {})", allowed.join(", ")));
            }
        }
        Ok(())
    };
    match head {
        "osc" | "noise" => {
            let mut o = Osc::default();
            let mut rest = pos.iter();
            if head == "osc" {
                let w = rest
                    .next()
                    .ok_or("osc needs a wave: sine, tri, saw, square, pulse, noise, pink, brown")?;
                o.wave = Wave::parse(w).ok_or_else(|| format!("unknown wave '{w}': sine, tri, saw, square, pulse, noise, pink, brown"))?;
            } else {
                o.wave = Wave::Noise;
                if let Some(l) = rest.next() {
                    o.level = n(l, "noise level")?;
                }
                if let Some(c) = get(&kv, "color") {
                    o.wave = Wave::parse(c)
                        .filter(|w| w.is_noise())
                        .ok_or("noise color is white, pink or brown")?;
                }
            }
            if let Some(extra) = rest.next() {
                return Err(format!("{head}: '{extra}' should be key=value"));
            }
            check_keys(
                &kv,
                &[
                    "oct", "semi", "cents", "level", "unison", "detune", "pw", "fm", "fmdecay", "fixed", "lp", "hp", "decay", "color",
                ],
            )?;
            for (k, val) in &kv {
                match *k {
                    "oct" => o.oct = n(val, "oct")?,
                    "semi" => o.semi = n(val, "semi")?,
                    "cents" => o.cents = n(val, "cents")?,
                    "level" => o.level = n(val, "level")?,
                    "unison" => o.unison = n(val, "unison")? as u32,
                    "detune" => o.detune = n(val, "detune")?,
                    "pw" => o.pw = n(val, "pw")?,
                    "fm" => {
                        let (r, i) = val.split_once(':').ok_or("fm is ratio:depth, e.g. fm=2:3")?;
                        o.fm_ratio = n(r, "fm ratio")?;
                        o.fm_index = n(i, "fm depth")?;
                    }
                    "fmdecay" => o.fm_decay = n(val, "fmdecay")?,
                    "fixed" => o.fixed = Some(n(val, "fixed")?),
                    "lp" => o.lp = n(val, "lp")?,
                    "hp" => o.hp = n(val, "hp")?,
                    "decay" => o.decay = n(val, "decay")?,
                    _ => {}
                }
            }
            if !(0.0..=4.0).contains(&o.level)
                || !(1..=8).contains(&o.unison)
                || !(0.0..=100.0).contains(&o.detune)
                || !(0.05..=0.95).contains(&o.pw)
                || !(0.0..=64.0).contains(&o.fm_ratio)
                || !(0.0..=50.0).contains(&o.fm_index)
                || !(-6.0..=6.0).contains(&o.oct)
                || o.fixed.is_some_and(|f| !(10.0..=16000.0).contains(&f))
                || !(0.0..=20000.0).contains(&o.lp)
                || !(0.0..=20000.0).contains(&o.hp)
                || !(0.0..=20.0).contains(&o.decay)
            {
                return Err(format!(
                    "{head}: a value is out of range (level 0-4, unison 1-8, detune 0-100 cents, pw 0.05-0.95, fm ratio 0-64 depth 0-50, oct -6..6, fixed 10-16000 Hz, lp/hp 0-20000 Hz)"
                ));
            }
            v.oscs.push(o);
            if v.oscs.len() > 8 {
                return Err("a voice has at most 8 sources".into());
            }
            Ok(())
        }
        "filter" => {
            let kind = match pos.first().copied() {
                Some("lp" | "lowpass") => FilterKind::Lp,
                Some("hp" | "highpass") => FilterKind::Hp,
                Some("bp" | "bandpass") => FilterKind::Bp,
                Some("notch") => FilterKind::Notch,
                _ => return Err("filter needs a kind: lp, hp, bp or notch, e.g. 'filter lp cut=1200 res=0.3'".into()),
            };
            check_keys(&kv, &["cut", "res", "env", "a", "d", "key"])?;
            let mut f = Filter {
                kind,
                cut: 1000.0,
                res: 0.0,
                env: 0.0,
                a: 0.0,
                d: 0.3,
                key: 0.0,
            };
            if let Some(c) = pos.get(1) {
                f.cut = n(c, "cut")?;
            }
            for (k, val) in &kv {
                let x = n(val, k)?;
                match *k {
                    "cut" => f.cut = x,
                    "res" => f.res = x,
                    "env" => f.env = x,
                    "a" => f.a = x,
                    "d" => f.d = x,
                    "key" => f.key = x,
                    _ => {}
                }
            }
            if !(10.0..=20000.0).contains(&f.cut)
                || !(0.0..=1.0).contains(&f.res)
                || !(-8.0..=8.0).contains(&f.env)
                || !(0.0..=1.0).contains(&f.key)
            {
                return Err("filter: cut 10-20000 Hz, res 0-1, env -8..8 octaves, key 0-1".into());
            }
            v.filters.push(f);
            if v.filters.len() > 4 {
                return Err("a voice has at most 4 filters".into());
            }
            Ok(())
        }
        "amp" | "env" => {
            check_keys(&kv, &["a", "d", "s", "r"])?;
            let mut e = v.amp;
            let vals = [&mut e.a, &mut e.d, &mut e.s, &mut e.r];
            if pos.len() > 4 {
                return Err("amp takes attack decay sustain release: 'amp 0.01 0.2 0.6 0.3'".into());
            }
            for (slot, p) in vals.into_iter().zip(pos.iter()) {
                *slot = n(p, "amp")?;
            }
            for (k, val) in &kv {
                let x = n(val, k)?;
                match *k {
                    "a" => e.a = x,
                    "d" => e.d = x,
                    "s" => e.s = x,
                    "r" => e.r = x,
                    _ => {}
                }
            }
            if !(0.0..=10.0).contains(&e.a) || !(0.0..=20.0).contains(&e.d) || !(0.0..=1.0).contains(&e.s) || !(0.0..=10.0).contains(&e.r) {
                return Err("amp: attack 0-10 s, decay 0-20 s, sustain level 0-1, release 0-10 s".into());
            }
            v.amp = e;
            Ok(())
        }
        "pitch" => {
            check_keys(&kv, &["from", "time", "slide", "vib", "glide", "arp", "rate", "jump"])?;
            if let Some(p) = pos.first() {
                return Err(format!(
                    "pitch: '{p}' should be key=value (from, time, slide, vib, glide, jump, arp, rate)"
                ));
            }
            for (k, val) in &kv {
                match *k {
                    "from" => v.pitch.from = n(val, "from")?,
                    "time" => v.pitch.time = n(val, "time")?,
                    "slide" => v.pitch.slide = n(val, "slide")?,
                    "glide" => v.pitch.glide = n(val, "glide")?,
                    "rate" => v.pitch.arp_rate = n(val, "rate")?,
                    "vib" => {
                        let (r, d) = val.split_once('/').ok_or("vib is rate/depth: 'vib=5/0.2' (Hz / semitones)")?;
                        v.pitch.vib_rate = n(r, "vib rate")?;
                        v.pitch.vib_depth = n(d, "vib depth")?;
                    }
                    "jump" => {
                        let (a, t) = val.split_once('@').ok_or("jump is semitones@seconds: 'jump=5@0.08'")?;
                        v.pitch.jump = n(a, "jump")?;
                        v.pitch.jump_at = n(t, "jump time")?;
                    }
                    "arp" => {
                        v.pitch.arp = val.split(',').map(|x| n(x, "arp")).collect::<Result<_, _>>()?;
                        if v.pitch.arp_rate == 0.0 {
                            v.pitch.arp_rate = 0.06;
                        }
                    }
                    _ => {}
                }
            }
            let p = &v.pitch;
            if p.from.abs() > 60.0
                || p.slide.abs() > 60.0
                || p.time < 0.0
                || p.glide < 0.0
                || p.vib_rate < 0.0
                || p.vib_depth.abs() > 12.0
                || p.arp.len() > 8
            {
                return Err("pitch: from/slide within 60 semitones, vib depth within 12, arp up to 8 steps".into());
            }
            if p.from != 0.0 && p.time <= 0.0 {
                v.pitch.time = 0.05;
            }
            Ok(())
        }
        "drive" | "crush" | "delay" | "chorus" | "reverb" | "tremolo" | "eq" => {
            let fx = fx_from(head, &pos, &kv)?;
            v.fx.push(fx);
            if v.fx.len() > 8 {
                return Err("a voice has at most 8 effects".into());
            }
            Ok(())
        }
        "level" | "vol" => {
            let x = n(pos.first().ok_or("level takes decibels: 'level -6'")?, "level")?;
            if !(-60.0..=24.0).contains(&x) {
                return Err("level is -60 to 24 dB".into());
            }
            v.level_db = x;
            Ok(())
        }
        "curve" => {
            v.curve = points(&pos.join(" "))?;
            Ok(())
        }
        "note" => {
            let s = pos.first().ok_or("note takes the note an x hit plays: 'note C2'")?;
            v.note = parse_note(s, 4).ok_or_else(|| format!("'{s}' is not a note like C2 or F#3"))?;
            Ok(())
        }
        _ => Err(format!(
            "unknown voice module '{head}'. Modules: osc, noise, filter, amp, pitch, drive, crush, delay, chorus, reverb, tremolo, eq, level, curve, note"
        )),
    }
}

/// Most recordings one take may pick from.
pub const MAX_TAKE_SOURCES: usize = 32;

/// A take line after its `=`: the sources, and the modules after a `:`
/// (a colon followed by a space or the end, outside quotes; `builtin/x`
/// and paths keep their own characters).
fn split_take_modules(s: &str) -> (&str, Option<&str>) {
    let mut quoted = false;
    let b = s.as_bytes();
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted && b.get(i + 1).is_none_or(|n| n.is_ascii_whitespace()) => return (&s[..i], Some(&s[i + 1..])),
            _ => {}
        }
    }
    (s, None)
}

/// `id`, `id@2.05`, `id@2.05+0.45`, `"my file.wav"@1+0.3`, separated by spaces.
fn take_sources(s: &str) -> Result<Vec<TakeSource>, String> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let (name, after) = if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').ok_or("a quoted name needs its closing quote")?;
            (&r[..end], &r[end + 1..])
        } else {
            let end = rest.find(|c: char| c.is_whitespace() || c == '@').unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        };
        if name.trim().is_empty() {
            return Err("an empty recording name".into());
        }
        let mut src = TakeSource {
            name: name.to_string(),
            from: None,
            len: None,
        };
        let cut_end = after.find(char::is_whitespace).unwrap_or(after.len());
        let cut = &after[..cut_end];
        if let Some(c) = cut.strip_prefix('@') {
            let (f, l) = match c.split_once('+') {
                Some((f, l)) => (f, Some(l)),
                None => (c, None),
            };
            let f = num(f)
                .filter(|f| *f >= 0.0)
                .ok_or_else(|| format!("'{name}@{c}': the cut is @FROM or @FROM+LENGTH in seconds, e.g. '{name}@2.05+0.45'"))?;
            src.from = Some(f);
            if let Some(l) = l {
                src.len = Some(
                    num(l)
                        .filter(|l| *l > 0.0 && *l <= super::MAX_SECONDS)
                        .ok_or_else(|| format!("'{name}@{c}': the length after '+' is seconds, more than 0"))?,
                );
            }
        } else if !cut.is_empty() {
            return Err(format!("'{name}{cut}': put a space between recordings"));
        }
        out.push(src);
        rest = after[cut_end..].trim_start();
    }
    if out.is_empty() {
        return Err("name at least one recording: a library id (sound_find finds them) or a file in the game's sounds folder".into());
    }
    if out.len() > MAX_TAKE_SOURCES {
        return Err(format!("at most {MAX_TAKE_SOURCES} recordings in one take"));
    }
    Ok(out)
}

/// A take's own module (trim, speed, semi, reverse, fade, norm, onset,
/// vary, pick). Ok(false): not a take module (a voice module, then).
fn take_module(t: &mut Take, text: &str) -> Result<bool, String> {
    let mut words = text.split_whitespace();
    let head = words.next().unwrap_or("");
    let args: Vec<&str> = words.collect();
    let n = |s: &str, what: &str| num(s).ok_or_else(|| format!("{what}: '{s}' is not a number"));
    let one = |what: &str, hint: &str| -> Result<f32, String> {
        match args[..] {
            [a] => n(a, what),
            _ => Err(format!("{what} takes one number: '{hint}'")),
        }
    };
    match head {
        "trim" => {
            let mut from = None;
            let mut len = None;
            let mut pos = Vec::new();
            for a in &args {
                match a.split_once('=') {
                    Some(("from", v)) => from = Some(n(v, "trim from")?),
                    Some(("len", v)) => len = Some(n(v, "trim len")?),
                    Some((k, _)) => return Err(format!("trim: unknown setting '{k}' (from, len)")),
                    None => pos.push(n(a, "trim")?),
                }
            }
            if let Some(f) = pos.first() {
                from = Some(*f);
            }
            if let Some(l) = pos.get(1) {
                len = Some(*l);
            }
            if pos.len() > 2 || (from.is_none() && len.is_none()) {
                return Err(
                    "trim takes the start and the length in seconds: 'trim 2.05 0.45' (or 'trim 0.1': from there to the end)".into(),
                );
            }
            let from = from.unwrap_or(0.0);
            if from < 0.0 || len.is_some_and(|l| l <= 0.0 || l > super::MAX_SECONDS) {
                return Err(format!(
                    "trim: the start is 0 or more, the length more than 0 and at most {} s",
                    super::MAX_SECONDS
                ));
            }
            t.from = from;
            t.len = len;
        }
        "speed" => {
            let x = one("speed", "speed 0.8")?;
            if !(0.25..=4.0).contains(&x) {
                return Err("speed is 0.25 to 4 (tape speed: 0.5 is an octave lower and twice as long)".into());
            }
            t.speed = x;
        }
        "semi" => {
            let x = one("semi", "semi -3")?;
            if x.abs() > 36.0 {
                return Err("semi is -36 to 36 semitones".into());
            }
            t.semi = x;
        }
        "reverse" | "rev" => match args[..] {
            [] | ["on"] => t.reverse = true,
            ["off"] => t.reverse = false,
            _ => return Err("'reverse' (the cut plays backwards: a swell into a hit) or 'reverse off'".into()),
        },
        "fade" => {
            let v: Vec<f32> = args.iter().map(|a| n(a, "fade")).collect::<Result<_, _>>()?;
            match v[..] {
                [i] => t.fade_in = i,
                [i, o] => {
                    t.fade_in = i;
                    t.fade_out = o;
                }
                _ => return Err("fade takes seconds in and out: 'fade 0.005 0.1'".into()),
            }
            if !(0.0..=10.0).contains(&t.fade_in) || !(0.0..=10.0).contains(&t.fade_out) {
                return Err("fade times are 0 to 10 s".into());
            }
        }
        "norm" => match args[..] {
            ["off"] => t.norm = None,
            [a] => {
                let x = n(a, "norm")?;
                if !(-40.0..=0.0).contains(&x) {
                    return Err("norm is -40 to 0 dBFS (the loudest 50 ms brought to that level), or 'norm off'".into());
                }
                t.norm = Some(x);
            }
            _ => return Err("norm takes a level, 'norm -12', or 'norm off' (keep the file's own level)".into()),
        },
        "onset" => match args[..] {
            [] | ["on"] => t.onset = true,
            ["off"] => t.onset = false,
            _ => return Err("'onset' (start right on the hit) or 'onset off'".into()),
        },
        "vary" => {
            let v: Vec<f32> = args.iter().map(|a| n(a, "vary")).collect::<Result<_, _>>()?;
            match v[..] {
                [c] => t.vary_cents = c,
                [c, d] => {
                    t.vary_cents = c;
                    t.vary_db = d;
                }
                _ => return Err("vary takes cents and dB: 'vary 40 2' (each hit up to 40 cents and 2 dB away)".into()),
            }
            if !(0.0..=1200.0).contains(&t.vary_cents) || !(0.0..=24.0).contains(&t.vary_db) {
                return Err("vary: 0 to 1200 cents, 0 to 24 dB".into());
            }
        }
        "pick" => match args[..] {
            ["cycle"] => t.pick = Pick::Cycle,
            ["random"] => t.pick = Pick::Random,
            _ => return Err("pick is 'cycle' (the next recording each hit) or 'random'".into()),
        },
        _ => return Ok(false),
    }
    Ok(true)
}

/// `0:-30 2:0 5:-6`: (seconds, dB) points, in time order.
fn points(text: &str) -> Result<Vec<(f32, f32)>, String> {
    let mut pts: Vec<(f32, f32)> = Vec::new();
    for t in text.split_whitespace() {
        let (a, b) = t.split_once(':').ok_or("give TIME:DB points: 'curve 0:-30 2:0 5:-6'")?;
        let a = num(a).ok_or_else(|| format!("'{a}' is not a time in seconds"))?;
        let b = num(b).ok_or_else(|| format!("'{b}' is not decibels"))?;
        if a < 0.0 || pts.last().is_some_and(|p| a < p.0) {
            return Err("times must start at 0 or later and not go back".into());
        }
        if !(-90.0..=24.0).contains(&b) {
            return Err("levels are -90 to 24 dB".into());
        }
        pts.push((a, b));
    }
    if pts.is_empty() {
        return Err("give TIME:DB points: 'curve 0:-30 2:0 5:-6'".into());
    }
    Ok(pts)
}

fn fx_from(head: &str, pos: &[&str], kv: &[(&str, &str)]) -> Result<Fx, String> {
    let n = |s: &str| num(s).ok_or_else(|| format!("{head}: '{s}' is not a number"));
    let get = |k: &str, i: usize, d: f32| -> Result<f32, String> {
        if let Some((_, v)) = kv.iter().find(|(kk, _)| *kk == k) {
            return n(v);
        }
        match pos.get(i) {
            Some(p) => n(p),
            None => Ok(d),
        }
    };
    let fx = match head {
        "drive" => Fx::Drive {
            amount: get("amount", 0, 0.3)?,
        },
        "crush" => Fx::Crush {
            bits: get("bits", 0, 8.0)?,
            rate: get("rate", 1, 0.0)?,
        },
        "delay" => {
            let t = kv
                .iter()
                .find(|(k, _)| *k == "time")
                .map(|(_, v)| *v)
                .or(pos.first().copied())
                .unwrap_or("0.25");
            // Whole-note fractions ("3/16") or seconds; negative = beats marker.
            let seconds = match t.split_once('/') {
                Some((a, b)) => -(n(a)? / n(b)?.max(1.0) * 4.0),
                None => n(t)?,
            };
            Fx::Delay {
                seconds,
                feedback: get("fb", 1, 0.3)?,
                mix: get("mix", 2, 0.25)?,
            }
        }
        "chorus" => Fx::Chorus {
            amount: get("amount", 0, 0.3)?,
        },
        "reverb" => Fx::Reverb {
            amount: get("amount", 0, 0.25)?,
            size: get("size", 1, 0.6)?,
        },
        "tremolo" => Fx::Tremolo {
            rate: get("rate", 0, 5.0)?,
            depth: get("depth", 1, 0.5)?,
        },
        "eq" => Fx::Eq {
            low: get("low", 0, 0.0)?,
            mid: get("mid", 1, 0.0)?,
            high: get("high", 2, 0.0)?,
        },
        _ => unreachable!(),
    };
    let ok = match &fx {
        Fx::Drive { amount } => (0.0..=1.0).contains(amount),
        Fx::Crush { bits, rate } => (1.0..=16.0).contains(bits) && (0.0..=48000.0).contains(rate),
        Fx::Delay { seconds, feedback, mix } => {
            seconds.abs() <= 2.0 && *seconds != 0.0 && (0.0..=0.95).contains(feedback) && (0.0..=1.0).contains(mix)
        }
        Fx::Chorus { amount } => (0.0..=1.0).contains(amount),
        Fx::Reverb { amount, size } => (0.0..=1.0).contains(amount) && (0.0..=1.0).contains(size),
        Fx::Tremolo { rate, depth } => (0.0..=40.0).contains(rate) && (0.0..=1.0).contains(depth),
        Fx::Eq { low, mid, high } => [low, mid, high].iter().all(|x| x.abs() <= 24.0),
    };
    if !ok {
        return Err(format!(
            "{head}: out of range (drive 0-1; crush bits 1-16 rate 0-48000; delay time up to 2 s or a fraction like 3/16, fb 0-0.95, mix 0-1; chorus 0-1; reverb 0-1 size 0-1; tremolo rate 0-40 depth 0-1; eq -24..24 dB)"
        ));
    }
    Ok(fx)
}

// ---- Bars --------------------------------------------------------------

#[derive(Debug, Clone)]
enum Tok {
    Open,
    /// ')' with its '*n' repeat.
    Close(u32),
    Word(String),
}

fn tokenize(bar: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = bar.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    let suffix = |i: &mut usize| -> String {
        let mut s = String::new();
        while *i < c.len() && !c[*i].is_whitespace() && c[*i] != '(' && c[*i] != ')' {
            s.push(c[*i]);
            *i += 1;
        }
        s
    };
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if ch == ')' {
            i += 1;
            let s = suffix(&mut i);
            let rep = match s.strip_prefix('*') {
                Some(n) => n
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (1..=32).contains(n))
                    .ok_or("after ')' only '*N' (1-32)")?,
                None if s.is_empty() => 1,
                None => return Err(format!("'{s}' after ')': only '*N' may follow a group")),
            };
            out.push(Tok::Close(rep));
        } else if ch == '[' || ch == '{' {
            let close = if ch == '[' { ']' } else { '}' };
            let mut s = String::new();
            while i < c.len() && c[i] != close {
                s.push(c[i]);
                i += 1;
            }
            if i >= c.len() {
                return Err(format!("'{ch}' is not closed with '{close}'"));
            }
            s.push(close);
            i += 1;
            s.push_str(&suffix(&mut i));
            out.push(Tok::Word(s));
        } else {
            out.push(Tok::Word(suffix(&mut i)));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum Node {
    Leaf(String, u32),
    Group(Vec<Node>, u32),
}

fn group(toks: &[Tok]) -> Result<Vec<Node>, String> {
    fn inner(toks: &[Tok], i: &mut usize, depth: usize) -> Result<(Vec<Node>, u32), String> {
        let mut out = Vec::new();
        while *i < toks.len() {
            let t = toks[*i].clone();
            *i += 1;
            match t {
                Tok::Open => {
                    if depth > 6 {
                        return Err("groups nest at most 6 deep".into());
                    }
                    let (nodes, rep) = inner(toks, i, depth + 1)?;
                    if nodes.is_empty() {
                        return Err("an empty group '()'".into());
                    }
                    out.push(Node::Group(nodes, rep));
                }
                Tok::Close(rep) => {
                    if depth == 0 {
                        return Err("')' without '('".into());
                    }
                    return Ok((out, rep));
                }
                Tok::Word(w) => {
                    let (w, rep) = match w.rsplit_once('*') {
                        Some((a, n)) if !a.is_empty() => (
                            a.to_string(),
                            n.parse::<u32>()
                                .ok()
                                .filter(|n| (1..=32).contains(n))
                                .ok_or_else(|| format!("'{w}': '*N' repeats 1-32 times"))?,
                        ),
                        _ => (w, 1),
                    };
                    out.push(Node::Leaf(w, rep));
                }
            }
        }
        if depth > 0 {
            return Err("'(' is not closed".into());
        }
        Ok((out, 1))
    }
    let mut i = 0;
    Ok(inner(toks, &mut i, 0)?.0)
}

enum Leaf {
    Rest,
    Hold,
    Sound { notes: Vec<f32>, hit: bool, vel: f32, gate: f32 },
}

fn leaf_notes(w: &str, oct: i32) -> Result<Leaf, String> {
    match w {
        "." | "~" => return Ok(Leaf::Rest),
        "-" | "_" => return Ok(Leaf::Hold),
        _ => {}
    }
    // Suffixes: ! accent, ? soft, ' short, @0.6 velocity.
    let mut body = w;
    let mut vel = 0.8f32;
    let mut gate = 1.0f32;
    if let Some((b, v)) = body.rsplit_once('@') {
        vel = num(v)
            .filter(|v| (0.0..=1.0).contains(v))
            .ok_or_else(|| format!("'{w}': @ velocity is 0 to 1"))?;
        body = b;
    }
    loop {
        if let Some(b) = body.strip_suffix('!') {
            vel = 1.0;
            body = b;
        } else if let Some(b) = body.strip_suffix('?') {
            vel = 0.45;
            body = b;
        } else if let Some(b) = body.strip_suffix('\'') {
            gate = 0.45;
            body = b;
        } else {
            break;
        }
    }
    if body == "x" || body == "X" || body == "o" {
        if body == "X" {
            vel = 1.0;
        }
        return Ok(Leaf::Sound {
            notes: Vec::new(),
            hit: true,
            vel,
            gate,
        });
    }
    let notes = if let Some(inner) = body.strip_prefix('[').and_then(|b| b.strip_suffix(']')) {
        let mut v = Vec::new();
        for n in inner.split_whitespace() {
            v.push(parse_note(n, oct).ok_or_else(|| format!("'{n}' in '{body}' is not a note"))?);
        }
        if v.is_empty() {
            return Err("an empty chord '[]'".into());
        }
        v
    } else if let Some(sym) = body.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
        parse_chord(sym, oct - 1).ok_or_else(|| {
            format!("'{sym}' is not a chord symbol (C, Cm, Cdim, Caug, Csus2, Csus4, C5, C6, Cm6, C7, Cmaj7, Cm7, Cm7b5, Cdim7, Cadd9, C9, Cm9; '/3' sets the octave)")
        })?
    } else {
        vec![
            parse_note(body, oct)
                .ok_or_else(|| format!("'{w}' is not a note (C4, F#3, Bb), a chord ([C4 E4 G4] or {{Am}}), x (hit), . (rest), - (hold)"))?,
        ]
    };
    Ok(Leaf::Sound {
        notes,
        hit: false,
        vel,
        gate,
    })
}

fn place(nodes: &[Node], start: f64, span: f64, opts: PartOpts, part: &mut Part, errs: &mut Vec<String>) {
    if nodes.is_empty() {
        return;
    }
    let slot = span / nodes.len() as f64;
    for (i, n) in nodes.iter().enumerate() {
        let at = start + i as f64 * slot;
        match n {
            Node::Group(children, rep) => {
                let sub = slot / *rep as f64;
                for r in 0..*rep {
                    place(children, at + r as f64 * sub, sub, opts, part, errs);
                }
            }
            Node::Leaf(w, rep) => {
                let sub = slot / *rep as f64;
                for r in 0..*rep {
                    let t = at + r as f64 * sub;
                    match leaf_notes(w, opts.oct) {
                        Ok(Leaf::Rest) => {}
                        Ok(Leaf::Hold) => {
                            // Extend the last step if it reaches here.
                            if let Some(last) = part.steps.last_mut()
                                && (last.beat + last.beats - t).abs() < 1e-6
                            {
                                last.beats += sub;
                            }
                        }
                        Ok(Leaf::Sound { notes, hit, vel, gate }) => part.steps.push(Step {
                            beat: t,
                            beats: sub,
                            notes,
                            vel,
                            gate: gate * opts.gate,
                            hit,
                        }),
                        Err(e) => errs.push(e),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_envelope_right_after_a_shape_shapes_only_that_shape() {
        let src = "length 0.1\nlimit off\nenvelope hop=10ms\n~ 0 -1\nshape hop=20ms lo=100 hi=1000 bands=2\n~ -40 -40\n~= 4\nenvelope hop=10ms\n~ -3 -6\n";
        let song = super::super::parse(src).expect("parses");
        assert_eq!(song.envelope.as_ref().map(|e| e.db.clone()), Some(vec![0.0, -1.0]));
        assert_eq!(song.shapes[0].rows.len(), 5);
        assert_eq!(song.shapes[0].envelope.as_ref().map(|e| e.db.clone()), Some(vec![-3.0, -6.0]));
    }
}
