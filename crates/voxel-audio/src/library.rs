//! Sound libraries: folders of real recordings that Hum takes play. Each
//! library has an index (`cubiq-sounds.tsv` in its folder): every
//! recording's id, file, licence, author, source, length and tags, plus
//! cheap measures (loudness, brightness, attack, how long it rings,
//! noisiness, low end) so an agent can pick one without hearing it.
//!
//! - [`build_index`] makes or refreshes a folder's index (only new or
//!   changed files are measured again; ids stay the same). An `index.tsv`
//!   in the folder (columns `path`, `source`, `licence`, `author`, `tags`)
//!   gives each file its licence and words.
//! - [`Shelf`] is what one game can reach: its own sounds folder, its
//!   libraries and the engine's built-in recordings (`builtin/<name>`). It
//!   finds recordings by words ([`Shelf::find`]) and loads them for takes
//!   (it is a [`TakeLoader`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use schemars::JsonSchema;
use serde::Serialize;

use crate::hum::takes::{Recording, TakeCredit, TakeLoader};

/// The index file a library folder holds.
pub const INDEX_FILE: &str = "cubiq-sounds.tsv";
/// Metadata a library may ship (path, source, licence, author, tags...).
pub const META_FILE: &str = "index.tsv";
/// Files a library may hold (others are skipped, with a reason).
pub const AUDIO_EXTS: [&str; 3] = ["wav", "ogg", "flac"];
/// Ids of the engine's own recordings start with this.
pub const BUILTIN_PREFIX: &str = "builtin/";

/// One recording in a library.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Entry {
    /// What a take names it by: `take hit = <id>`.
    pub id: String,
    /// Its file, relative to the library folder.
    pub path: String,
    pub licence: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub seconds: f32,
    pub tags: Vec<String>,
    #[serde(flatten)]
    pub measures: Measures,
    #[serde(skip)]
    pub bytes: u64,
    /// What a listening model (YAMNet) heard in it: AudioSet classes and
    /// scores, best first (index column `yamnet_top3`, when the library
    /// has it).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<(String, f32)>,
    /// Probability that it was synthesized rather than recorded, 0..1
    /// (index column `synth_p`, when present).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synth_p: Option<f32>,
    /// A recording of a real sound (true) or a designed / synthesized one
    /// (false) (index column `recorded`, when present).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<bool>,
}

/// `class:score;class:score` (the `yamnet_top3` column) as pairs.
pub fn parse_classes(s: &str) -> Vec<(String, f32)> {
    s.split(';')
        .filter_map(|c| {
            let c = c.trim();
            if c.is_empty() {
                return None;
            }
            match c.rsplit_once(':') {
                Some((n, v)) if v.trim().parse::<f32>().is_ok() => Some((n.trim().to_string(), v.trim().parse().unwrap_or(0.0))),
                _ => Some((c.to_string(), 0.5)),
            }
        })
        .collect()
}

fn write_classes(c: &[(String, f32)]) -> String {
    c.iter().map(|(n, v)| format!("{n}:{v:.3}")).collect::<Vec<_>>().join(";")
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Some(true),
        "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// Cheap measures of a recording, standing in for listening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct Measures {
    /// Loudest sample, dBFS.
    pub peak_db: f32,
    /// Loudest 50 ms, RMS dBFS.
    pub loud_db: f32,
    /// Spectral centroid, Hz: under 1000 dark, over 3000 bright.
    pub bright_hz: f32,
    /// From 10% to 90% of the loudest moment, ms: under 10 a hit.
    pub attack_ms: f32,
    /// From the loudest moment until 30 dB quieter, seconds: how long it
    /// rings.
    pub ring_s: f32,
    /// Share of the energy that is noise, 0-1 (the rest stands out in
    /// narrow peaks: ringing metal, pitch): over 0.88 noisy (wind, hits,
    /// steps), under 0.65 tonal.
    pub noise: f32,
    /// Share of the energy under 200 Hz (body, thump), 0-1.
    pub low: f32,
}

impl Entry {
    /// A few words on how it sounds, from its measures.
    pub fn describe(&self) -> String {
        let m = &self.measures;
        let mut w = vec![format!("{:.2} s", self.seconds)];
        w.push(if m.attack_ms < 12.0 {
            format!("sharp attack ({:.0} ms)", m.attack_ms)
        } else if m.attack_ms < 80.0 {
            format!("quick rise ({:.0} ms)", m.attack_ms)
        } else {
            format!("slow swell ({:.0} ms)", m.attack_ms)
        });
        w.push(format!("rings {:.2} s", m.ring_s));
        w.push(if m.bright_hz < 1000.0 {
            format!("dark ({:.0} Hz)", m.bright_hz)
        } else if m.bright_hz < 3000.0 {
            format!("mid ({:.1} kHz)", m.bright_hz / 1000.0)
        } else {
            format!("bright ({:.1} kHz)", m.bright_hz / 1000.0)
        });
        w.push(
            if m.noise > 0.88 {
                "noisy"
            } else if m.noise > 0.65 {
                "part noise, part tone"
            } else {
                "tonal (rings or has pitch)"
            }
            .into(),
        );
        w.push(if m.low > 0.4 {
            format!("heavy low end ({:.0}% under 200 Hz)", m.low * 100.0)
        } else if m.low > 0.12 {
            format!("some body ({:.0}% under 200 Hz)", m.low * 100.0)
        } else {
            "little low end".into()
        });
        w.push(format!("loudest {:.0} dBFS", m.loud_db));
        w.join(", ")
    }
}

/// Measure a recording (mono, any rate).
pub fn measure(x: &[f32], rate: u32) -> Measures {
    let sr = rate.max(1) as f32;
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let db = |v: f32| 20.0 * v.max(1e-9).log10();
    let env = |ms: f32| -> Vec<f32> {
        let n = ((ms * 0.001 * sr) as usize).max(1);
        x.chunks(n)
            .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
            .collect()
    };
    let loud = crate::hum::takes::loudest_rms(x, (0.05 * sr) as usize);
    let e5 = env(5.0);
    let pk = e5
        .iter()
        .enumerate()
        .fold((0, 0.0f32), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
    let i10 = e5[..=pk.0.min(e5.len().saturating_sub(1))]
        .iter()
        .position(|v| *v >= 0.1 * pk.1)
        .unwrap_or(0);
    let i90 = e5[..=pk.0.min(e5.len().saturating_sub(1))]
        .iter()
        .position(|v| *v >= 0.9 * pk.1)
        .unwrap_or(0);
    let attack_ms = (i90.saturating_sub(i10) as f32) * 5.0;
    let e10 = env(10.0);
    let p10 = e10
        .iter()
        .enumerate()
        .fold((0, 0.0f32), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
    let thr = p10.1 * 10f32.powf(-30.0 / 20.0);
    let ring = e10[p10.0..].iter().position(|v| *v < thr).unwrap_or(e10.len() - p10.0) as f32 * 0.01;
    // The average spectrum of the louder frames of the first 10 s.
    let n = 2048usize;
    let win = crate::hum::fft::hann(n);
    let end = x.len().min((10.0 * sr) as usize);
    let mut spec = vec![0.0f64; n / 2];
    let frames: Vec<usize> = (0..end.saturating_sub(n) + 1).step_by(n).collect();
    let energies: Vec<f32> = frames
        .iter()
        .map(|&s| x[s..(s + n).min(x.len())].iter().map(|v| v * v).sum())
        .collect();
    let top = energies.iter().cloned().fold(0.0f32, f32::max);
    for (k, &s) in frames.iter().enumerate() {
        if x.len() < n || energies[k] < top * 1e-4 {
            continue;
        }
        let m = crate::hum::fft::magnitudes(x, s, n, &win);
        for (a, b) in spec.iter_mut().zip(&m) {
            *a += (*b as f64) * (*b as f64);
        }
    }
    let hz = |i: usize| i as f64 * sr as f64 / n as f64;
    let total: f64 = spec.iter().sum::<f64>().max(1e-30);
    let bright = spec.iter().enumerate().map(|(i, p)| hz(i) * p).sum::<f64>() / total;
    let low = spec.iter().enumerate().filter(|(i, _)| hz(*i) < 200.0).map(|(_, p)| p).sum::<f64>() / total;
    // Tonal share: energy in narrow peaks standing 10 dB over the
    // spectrum around them (ringing metal, pitch); the rest is noise.
    let band: Vec<f64> = spec
        .iter()
        .enumerate()
        .filter(|(i, _)| (150.0..12000.0).contains(&hz(*i)))
        .map(|(_, p)| p + 1e-30)
        .collect();
    let noise = if band.is_empty() {
        0.0
    } else {
        let mut peaks = 0.0f64;
        for i in 0..band.len() {
            let lo = i.saturating_sub(15);
            let hi = (i + 16).min(band.len());
            let mut w: Vec<f64> = band[lo..hi].to_vec();
            w.sort_by(f64::total_cmp);
            if band[i] > 10.0 * w[w.len() / 2] {
                peaks += band[i];
            }
        }
        1.0 - peaks / band.iter().sum::<f64>()
    };
    let r1 = |v: f32| (v * 10.0).round() / 10.0;
    let r3 = |v: f32| (v * 1000.0).round() / 1000.0;
    Measures {
        peak_db: r1(db(peak)),
        loud_db: r1(db(loud)),
        bright_hz: bright.round() as f32,
        attack_ms: r1(attack_ms),
        ring_s: (ring * 100.0).round() / 100.0,
        noise: r3(noise as f32),
        low: r3(low as f32),
    }
}

// ------------------------------------------------------------- a library

/// One folder of recordings and its index.
#[derive(Clone, Debug)]
pub struct Library {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    /// Search words per entry (stemmed): file name, tags, folders, source.
    words: Vec<Words>,
    by_id: HashMap<String, usize>,
}

#[derive(Clone, Debug, Default)]
struct Words {
    name: HashSet<String>,
    tags: HashSet<String>,
    dirs: HashSet<String>,
    source: HashSet<String>,
}

impl Library {
    fn new(root: PathBuf, entries: Vec<Entry>) -> Self {
        let words = entries
            .iter()
            .map(|e| {
                let p = Path::new(&e.path);
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                let dirs = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                Words {
                    name: split_words(stem).into_iter().collect(),
                    tags: e.tags.iter().flat_map(|t| split_words(t)).collect(),
                    dirs: split_words(&dirs).into_iter().collect(),
                    source: split_words(&e.source).into_iter().collect(),
                }
            })
            .collect();
        let by_id = entries.iter().enumerate().map(|(i, e)| (e.id.clone(), i)).collect();
        Self {
            root,
            entries,
            words,
            by_id,
        }
    }

    /// Read a library: a folder holding its index, or an index file kept
    /// elsewhere (its `# root:` line names the folder). Kept in memory
    /// until the file changes.
    pub fn open(at: &Path) -> Result<Arc<Library>, String> {
        let (p, root) = if at.is_file() {
            let text = std::fs::read_to_string(at).map_err(|e| format!("{}: {e}", at.display()))?;
            let root = index_root(&text).unwrap_or_else(|| at.parent().unwrap_or(Path::new(".")).to_path_buf());
            (at.to_path_buf(), root)
        } else {
            (at.join(INDEX_FILE), at.to_path_buf())
        };
        let root = root.as_path();
        let meta = std::fs::metadata(&p).map_err(|_| {
            format!(
                "'{}' has no index ({INDEX_FILE}): make it with sound_library {{\"index\": \"{}\"}} or `cubiq sound-index {}`",
                root.display(),
                root.display(),
                root.display()
            )
        })?;
        let stamp = (meta.len(), meta.modified().ok());
        type Cache = Mutex<HashMap<PathBuf, ((u64, Option<std::time::SystemTime>), Arc<Library>)>>;
        static CACHE: OnceLock<Cache> = OnceLock::new();
        let cache = CACHE.get_or_init(Default::default);
        if let Ok(c) = cache.lock()
            && let Some((s, l)) = c.get(&p)
            && *s == stamp
        {
            return Ok(l.clone());
        }
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let lib = Arc::new(Library::new(root.to_path_buf(), read_index(&text)?));
        if let Ok(mut c) = cache.lock() {
            c.insert(p.clone(), (stamp, lib.clone()));
        }
        Ok(lib)
    }

    /// The engine's own recordings (Kenney, CC0), ids `builtin/<name>`.
    pub fn builtin() -> Arc<Library> {
        static LIB: OnceLock<Arc<Library>> = OnceLock::new();
        LIB.get_or_init(|| {
            let entries = crate::recorded::file_names()
                .filter_map(|n| {
                    let bytes = crate::recorded::file_bytes(n)?;
                    let (x, rate) = crate::decode_native(bytes).ok()?;
                    let pack = if n.starts_with("impact_") || (n.starts_with("footstep_") && n.matches('_').count() == 2) {
                        "Kenney Impact Sounds"
                    } else {
                        "Kenney RPG Audio"
                    };
                    Some(Entry {
                        id: format!("{BUILTIN_PREFIX}{n}"),
                        path: format!("{n}.ogg"),
                        licence: "CC0-1.0".into(),
                        author: "Kenney".into(),
                        source: format!("{pack} (www.kenney.nl), built into Cubiq"),
                        seconds: x.len() as f32 / rate as f32,
                        tags: split_words(n),
                        measures: measure(&x, rate),
                        bytes: bytes.len() as u64,
                        classes: Vec::new(),
                        synth_p: None,
                        recorded: None,
                    })
                })
                .collect();
            Arc::new(Library::new(PathBuf::from("builtin"), entries))
        })
        .clone()
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.by_id.get(id).map(|i| &self.entries[*i])
    }
}

/// Lowercase words of a name: split at anything not a letter or digit and
/// at camelCase, digits-only and one-letter words dropped, stemmed.
pub fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if cur.len() > 1 && !cur.chars().all(|c| c.is_ascii_digit()) {
            out.push(stem(cur));
        }
        cur.clear();
    };
    for c in s.chars() {
        if c.is_alphanumeric() {
            if c.is_uppercase() && prev_lower {
                flush(&mut cur, &mut out);
            }
            if c.is_ascii_digit() != cur.chars().last().is_some_and(|l| l.is_ascii_digit()) && !cur.is_empty() {
                flush(&mut cur, &mut out);
            }
            prev_lower = c.is_lowercase();
            cur.extend(c.to_lowercase());
        } else {
            flush(&mut cur, &mut out);
            prev_lower = false;
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// A crude English stem: "swooshes" and "swoosh", "hits" and "hit" meet.
pub fn stem(w: &str) -> String {
    let w = w.to_lowercase();
    for (suf, keep) in [("ies", "y"), ("sses", "ss"), ("shes", "sh"), ("ches", "ch"), ("ing", ""), ("s", "")] {
        if let Some(b) = w.strip_suffix(suf)
            && b.len() >= 3
            && !(suf == "s" && (b.ends_with('s') || b.ends_with('u')))
        {
            return format!("{b}{keep}");
        }
    }
    w
}

// ------------------------------------------------------------- index files

const COLUMNS: [&str; 18] = [
    "id",
    "path",
    "licence",
    "author",
    "source",
    "seconds",
    "tags",
    "peak_db",
    "loud_db",
    "bright_hz",
    "attack_ms",
    "ring_s",
    "noise",
    "low",
    "bytes",
    "yamnet_top3",
    "synth_p",
    "recorded",
];

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

/// An index as text (a TSV with a header).
pub fn write_index(entries: &[Entry]) -> String {
    let mut s = COLUMNS.join("\t");
    s.push('\n');
    for e in entries {
        let m = &e.measures;
        let row = [
            clean(&e.id),
            clean(&e.path),
            clean(&e.licence),
            clean(&e.author),
            clean(&e.source),
            format!("{:.3}", e.seconds),
            clean(&e.tags.join(" ")),
            m.peak_db.to_string(),
            m.loud_db.to_string(),
            m.bright_hz.to_string(),
            m.attack_ms.to_string(),
            m.ring_s.to_string(),
            m.noise.to_string(),
            m.low.to_string(),
            e.bytes.to_string(),
            clean(&write_classes(&e.classes)),
            e.synth_p.map(|p| p.to_string()).unwrap_or_default(),
            e.recorded.map(|r| if r { "1" } else { "0" }.to_string()).unwrap_or_default(),
        ];
        s.push_str(&row.join("\t"));
        s.push('\n');
    }
    s
}

/// The `# root: FOLDER` line of an index kept outside its folder.
pub fn index_root(text: &str) -> Option<PathBuf> {
    text.lines()
        .take_while(|l| l.starts_with('#'))
        .find_map(|l| l.strip_prefix("# root:"))
        .map(|r| PathBuf::from(r.trim()))
}

/// Read an index written by [`write_index`].
pub fn read_index(text: &str) -> Result<Vec<Entry>, String> {
    let mut lines = text.lines().skip_while(|l| l.starts_with('#'));
    let head: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
    let col = |n: &str| head.iter().position(|h| *h == n);
    let (Some(ci), Some(cp)) = (col("id"), col("path")) else {
        return Err(format!("not a {INDEX_FILE}: it needs the columns id and path"));
    };
    let mut out = Vec::new();
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = l.split('\t').collect();
        let get = |n: &str| col(n).and_then(|i| f.get(i)).copied().unwrap_or("");
        let num = |n: &str| get(n).parse::<f32>().unwrap_or(0.0);
        out.push(Entry {
            id: f.get(ci).copied().unwrap_or("").to_string(),
            path: f.get(cp).copied().unwrap_or("").to_string(),
            licence: match get("licence") {
                "" => "unknown".into(),
                l => l.into(),
            },
            author: get("author").into(),
            source: get("source").into(),
            seconds: num("seconds"),
            tags: get("tags").split_whitespace().map(str::to_string).collect(),
            measures: Measures {
                peak_db: num("peak_db"),
                loud_db: num("loud_db"),
                bright_hz: num("bright_hz"),
                attack_ms: num("attack_ms"),
                ring_s: num("ring_s"),
                noise: num("noise"),
                low: num("low"),
            },
            bytes: get("bytes").parse().unwrap_or(0),
            classes: parse_classes(get("yamnet_top3")),
            synth_p: get("synth_p").trim().parse().ok(),
            recorded: parse_bool(get("recorded")),
        });
    }
    Ok(out)
}

/// What [`build_index`] did.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct IndexReport {
    /// The index file written.
    pub folder: String,
    /// Recordings in the index now.
    pub recordings: usize,
    /// Measured this time (new or changed files).
    pub measured: usize,
    /// Kept from the old index (unchanged files).
    pub kept: usize,
    /// Gone from the folder since the last index.
    pub removed: usize,
    /// Files left out, with why (first 20).
    pub skipped: Vec<String>,
    pub skipped_count: usize,
    /// Recordings by licence.
    pub licences: std::collections::BTreeMap<String, usize>,
    pub hours: f32,
}

/// Settings for [`build_index`].
#[derive(Clone, Debug)]
pub struct IndexOptions {
    /// Licence for files the folder's `index.tsv` does not name.
    pub licence: Option<String>,
    pub author: Option<String>,
    pub source: Option<String>,
    /// Threads measuring at once.
    pub threads: usize,
    /// Write the index here instead of into the folder (a folder that is
    /// shared or read-only); the file names its folder on a `# root:` line.
    pub index_file: Option<PathBuf>,
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            licence: None,
            author: None,
            source: None,
            threads: 2,
            index_file: None,
        }
    }
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            o.push(c);
        } else if !o.ends_with('-') && !o.is_empty() {
            o.push('-');
        }
    }
    o.trim_end_matches('-').to_string()
}

/// Make or refresh the index of a folder of recordings: every WAV, Ogg
/// and FLAC file under it gets an id, its licence and words (from the
/// folder's `index.tsv` when it has one) and its measures. Files measured
/// before and unchanged keep their row; ids never change.
pub fn build_index(root: &Path, o: &IndexOptions) -> Result<IndexReport, String> {
    if !root.is_dir() {
        return Err(format!("'{}' is not a folder", root.display()));
    }
    // Old rows, by path.
    let index_path = o.index_file.clone().unwrap_or_else(|| root.join(INDEX_FILE));
    let old: HashMap<String, Entry> = std::fs::read_to_string(&index_path)
        .ok()
        .and_then(|t| read_index(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    // What the library says about its files.
    let mut meta: HashMap<String, HashMap<String, String>> = HashMap::new();
    if let Ok(t) = std::fs::read_to_string(root.join(META_FILE)) {
        let mut lines = t.lines();
        let head: Vec<String> = lines
            .next()
            .unwrap_or_default()
            .split('\t')
            .map(|h| h.trim().to_lowercase())
            .collect();
        if let Some(pi) = head.iter().position(|h| h == "path") {
            for l in lines {
                let f: Vec<&str> = l.split('\t').collect();
                if let Some(p) = f.get(pi) {
                    let row = head
                        .iter()
                        .zip(&f)
                        .map(|(h, v)| (if h == "license" { "licence".to_string() } else { h.clone() }, v.to_string()))
                        .collect();
                    meta.insert(p.to_string(), row);
                }
            }
        }
    }
    // Every file.
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            if AUDIO_EXTS.contains(&ext.as_str()) {
                let bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
                files.push((rel, bytes));
            } else if ["mp3", "aif", "aiff", "m4a", "opus", "wma"].contains(&ext.as_str()) {
                skipped.push(format!("{rel}: .{ext} is not read (convert to WAV, OGG or FLAC)"));
            }
        }
    }
    files.sort();
    // Ids: kept from the old index, new ones from the file name (its
    // folder in front when two files share a name, then -2, -3...).
    let mut taken: HashSet<String> = files.iter().filter_map(|(p, _)| old.get(p).map(|e| e.id.clone())).collect();
    let mut ids = Vec::with_capacity(files.len());
    for (p, _) in &files {
        if let Some(e) = old.get(p) {
            ids.push(e.id.clone());
            continue;
        }
        let path = Path::new(p);
        let stem = slug(&path.file_stem().and_then(|s| s.to_str()).unwrap_or("sound").replace('.', "-"));
        let parent = path
            .parent()
            .and_then(|d| d.file_name())
            .and_then(|d| d.to_str())
            .map(slug)
            .unwrap_or_default();
        let mut id = if stem.is_empty() { "sound".to_string() } else { stem.clone() };
        if taken.contains(&id) && !parent.is_empty() {
            id = format!("{parent}-{stem}");
        }
        let base = id.clone();
        let mut k = 2;
        while taken.contains(&id) {
            id = format!("{base}-{k}");
            k += 1;
        }
        taken.insert(id.clone());
        ids.push(id);
    }
    // Measure what is new or changed, on a few threads.
    let todo: Vec<usize> = (0..files.len())
        .filter(|&i| old.get(&files[i].0).is_none_or(|e| e.bytes != files[i].1 || e.bytes == 0))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    type Measured = Result<(f32, Measures), String>;
    let results: Mutex<HashMap<usize, Measured>> = Mutex::new(HashMap::new());
    std::thread::scope(|s| {
        for _ in 0..o.threads.clamp(1, 16) {
            s.spawn(|| {
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(&i) = todo.get(k) else { break };
                    let r = std::fs::read(root.join(&files[i].0))
                        .map_err(|e| e.to_string())
                        .and_then(|b| crate::decode_native(&b))
                        .map(|(x, rate)| (x.len() as f32 / rate as f32, measure(&x, rate)));
                    if let Ok(mut m) = results.lock() {
                        m.insert(i, r);
                    }
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_default();
    let mut entries = Vec::new();
    let mut rep = IndexReport {
        folder: root.display().to_string(),
        ..Default::default()
    };
    for (i, (p, bytes)) in files.iter().enumerate() {
        let (seconds, measures) = match results.remove(&i) {
            Some(Ok(r)) => {
                rep.measured += 1;
                r
            }
            Some(Err(e)) => {
                skipped.push(format!("{p}: {e}"));
                continue;
            }
            None => {
                rep.kept += 1;
                let e = &old[p];
                (e.seconds, e.measures)
            }
        };
        let m = meta.get(p);
        let get = |k: &str| m.and_then(|m| m.get(k)).filter(|v| !v.trim().is_empty()).cloned();
        let mut tags: Vec<String> = get("tags")
            .map(|t| t.split_whitespace().map(str::to_lowercase).collect())
            .unwrap_or_default();
        for w in split_words(Path::new(p).file_stem().and_then(|s| s.to_str()).unwrap_or("")) {
            if !tags.contains(&w) {
                tags.push(w);
            }
        }
        let licence = get("licence").or_else(|| o.licence.clone()).unwrap_or_else(|| "unknown".into());
        *rep.licences.entry(licence.clone()).or_default() += 1;
        rep.hours += seconds / 3600.0;
        entries.push(Entry {
            id: ids[i].clone(),
            path: p.clone(),
            licence,
            author: get("author").or_else(|| o.author.clone()).unwrap_or_default(),
            source: get("source").or_else(|| o.source.clone()).unwrap_or_default(),
            seconds,
            tags,
            measures,
            bytes: *bytes,
            classes: get("yamnet_top3")
                .map(|c| parse_classes(&c))
                .or_else(|| old.get(p).map(|e| e.classes.clone()))
                .unwrap_or_default(),
            synth_p: get("synth_p")
                .and_then(|v| v.trim().parse().ok())
                .or_else(|| old.get(p).and_then(|e| e.synth_p)),
            recorded: get("recorded")
                .and_then(|v| parse_bool(&v))
                .or_else(|| old.get(p).and_then(|e| e.recorded)),
        });
    }
    let still: HashSet<&String> = files.iter().map(|(p, _)| p).collect();
    rep.removed = old.keys().filter(|p| !still.contains(p)).count();
    rep.recordings = entries.len();
    rep.hours = (rep.hours * 100.0).round() / 100.0;
    rep.skipped_count = skipped.len();
    skipped.truncate(20);
    rep.skipped = skipped;
    let mut text = write_index(&entries);
    if o.index_file.is_some() {
        let abs = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        text = format!("# root: {}\n{text}", abs.display());
    }
    let tmp = index_path.with_extension("tsv.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &index_path).map_err(|e| format!("{}: {e}", index_path.display()))?;
    rep.folder = index_path.display().to_string();
    Ok(rep)
}

// ------------------------------------------------------------- the shelf

/// Words that mean much the same in sound libraries.
const SYNONYMS: &[&[&str]] = &[
    &["sword", "blade", "katana", "sabre", "saber", "knife", "dagger", "seax", "steel"],
    &["clash", "clang", "parry", "block", "impact", "hit"],
    &["hit", "impact", "strike", "smack", "knock", "thump", "punch"],
    &["punch", "fist", "jab", "hit"],
    &["kick", "hit"],
    &["whoosh", "swoosh", "swish", "swosh", "swing", "woosh", "swhoosh", "swsh", "whsh"],
    &["explosion", "explode", "boom", "blast", "bomb", "detonation"],
    &["step", "footstep", "foot", "walk", "feet", "shoe"],
    &["run", "running", "sprint"],
    &["land", "landing", "thud", "fall", "drop"],
    &["fire", "flame", "burn", "blaze", "torch"],
    &["zap", "electric", "electricity", "spark", "lightning", "shock", "electro"],
    &["metal", "steel", "iron", "plate"],
    &["wood", "wooden", "plank", "timber"],
    &["glass", "shatter", "window"],
    &["stone", "rock", "rubble", "debris", "gravel", "concrete"],
    &["water", "splash", "liquid", "drip"],
    &["magic", "spell", "arcane"],
    &["scream", "yell", "shout", "cry"],
    &["cloth", "clothing", "fabric", "rustle"],
    &["slap", "flesh", "body", "towel"],
    &["coin", "money", "gold"],
    &["door", "gate", "hatch"],
    &["wind", "air", "gust", "breeze"],
    &["break", "crack", "smash", "snap"],
];

const STOP: &[&str] = &[
    "a", "an", "the", "of", "with", "on", "in", "and", "or", "to", "for", "sound", "sounds", "sfx", "effect", "noise", "some",
];

/// One recording found for some words.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Found {
    /// Write it in a take: `take NAME = <id>`.
    pub id: String,
    pub licence: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub seconds: f32,
    pub tags: Vec<String>,
    /// How it sounds, from its measures.
    pub description: String,
    pub measures: Measures,
    /// Where it lives: "game", "builtin" or the library folder.
    pub library: String,
    /// Its file in that library.
    pub file: String,
    /// How well it matches the words (higher is better).
    pub score: f32,
    /// What a listening model heard in it (AudioSet classes, best first),
    /// when the library's index has it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<(String, f32)>,
    /// Probability that it is synthesized, when the index has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synth_p: Option<f32>,
    /// A recording of a real sound (true) or a designed one (false), when
    /// the index says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<bool>,
    /// The searched words (stemmed) found in its name, tags or folders
    /// themselves (not only a near word).
    #[serde(skip)]
    pub hits: Vec<String>,
}

impl Found {
    fn of(e: &Entry, library: &str, score: f32, hits: Vec<String>) -> Self {
        Found {
            id: e.id.clone(),
            licence: e.licence.clone(),
            author: e.author.clone(),
            source: e.source.clone(),
            seconds: e.seconds,
            tags: e.tags.clone(),
            description: e.describe(),
            measures: e.measures,
            library: library.to_string(),
            file: e.path.clone(),
            score: (score * 100.0).round() / 100.0,
            classes: e.classes.clone(),
            synth_p: e.synth_p,
            recorded: e.recorded,
            hits,
        }
    }

    /// The best score it has for any of these AudioSet classes (0 when
    /// none, or when the index has no classes).
    pub fn class_score(&self, classes: &[&str]) -> f32 {
        self.classes
            .iter()
            .filter(|(c, _)| classes.iter().any(|x| x.eq_ignore_ascii_case(c)))
            .map(|(_, v)| *v)
            .fold(0.0, f32::max)
    }

    /// Recorded rather than synthesized, as far as the index says: 1 for
    /// a recording, 0 for a designed sound, 0.5 when it does not say.
    pub fn recorded_score(&self) -> f32 {
        match (self.recorded, self.synth_p) {
            (Some(false), _) => 0.0,
            (_, Some(p)) => (1.0 - p).clamp(0.0, 1.0),
            (Some(true), None) => 1.0,
            (None, None) => 0.5,
        }
    }
}

/// Every recording one game can reach: its own sounds folder (files by
/// path), its libraries (ids) and the engine's built-in recordings.
#[derive(Clone, Default)]
pub struct Shelf {
    /// The game's sounds folder (`assets/sounds`): takes name files there
    /// by path ("sfx/clang.wav").
    pub game_sounds: Option<PathBuf>,
    pub libraries: Vec<Arc<Library>>,
    /// The engine's own recordings, `builtin/<name>`.
    pub builtin: bool,
    /// Folders named but not usable, with why.
    pub problems: Vec<String>,
}

impl Shelf {
    /// A shelf of these library folders (those without an index are
    /// listed in `problems`).
    pub fn new(game_sounds: Option<PathBuf>, folders: &[PathBuf], builtin: bool) -> Self {
        let mut s = Shelf {
            game_sounds,
            builtin,
            ..Default::default()
        };
        for f in folders {
            match Library::open(f) {
                Ok(l) => s.libraries.push(l),
                Err(e) => s.problems.push(e),
            }
        }
        s
    }

    /// Libraries to search: the game's, then the shared ones, then the
    /// engine's own.
    fn all(&self) -> Vec<Arc<Library>> {
        let mut v = self.libraries.clone();
        if self.builtin {
            v.push(Library::builtin());
        }
        v
    }

    /// Is there any library (besides the engine's own few recordings)?
    pub fn has_library(&self) -> bool {
        !self.libraries.is_empty()
    }

    /// The recording an id names, and its library.
    pub fn entry(&self, id: &str) -> Option<(Arc<Library>, Entry)> {
        for l in self.all() {
            if let Some(e) = l.get(id) {
                let e = e.clone();
                return Some((l, e));
            }
        }
        None
    }

    /// The recordings best matching some words, best first. `max_seconds`
    /// leaves out longer ones.
    pub fn find(&self, words: &str, limit: usize, max_seconds: Option<f32>) -> Vec<Found> {
        let raw: Vec<String> = words
            .split(|c: char| !c.is_alphanumeric())
            .map(str::to_lowercase)
            .filter(|w| !w.is_empty() && !STOP.contains(&w.as_str()))
            .collect();
        let has = |w: &[&str]| raw.iter().any(|r| w.contains(&r.as_str()));
        let short = has(&["short", "quick", "tiny", "brief", "snappy", "hit", "impact", "punch", "clash"]);
        let long = has(&["long", "loop", "ambience", "ambient", "bed", "drone"]);
        let low = has(&["low", "deep", "heavy", "big", "huge", "bass", "body", "thump"]);
        let bright = has(&["bright", "high", "sharp", "light", "small", "thin", "crisp"]);
        // Some things are noise by nature, some ring.
        let noisy = has(&[
            "whoosh", "swoosh", "swish", "swing", "wind", "step", "footstep", "splash", "fire", "rustle", "cloth", "slap",
        ]);
        let ringing = has(&["bell", "chime", "clang", "ring", "gong", "anvil"]);
        let modifiers = [
            "short", "quick", "tiny", "brief", "snappy", "long", "loop", "low", "deep", "heavy", "big", "huge", "bright", "high", "sharp",
            "light", "small", "thin", "crisp", "soft", "loud",
        ];
        // Each word with its near words (worth less).
        let terms: Vec<Vec<(String, f32)>> = raw
            .iter()
            .filter(|w| !modifiers.contains(&w.as_str()) || raw.len() == 1)
            .map(|w| {
                let s = stem(w);
                let mut t = vec![(s.clone(), 1.0)];
                for g in SYNONYMS {
                    if g.iter().any(|x| stem(x) == s) {
                        for x in *g {
                            let xs = stem(x);
                            if !t.iter().any(|(y, _)| *y == xs) {
                                t.push((xs, 0.6));
                            }
                        }
                    }
                }
                t
            })
            .collect();
        let mut out = Vec::new();
        for lib in self.all() {
            let lname = if lib.root == Path::new("builtin") {
                "builtin".to_string()
            } else {
                lib.root.display().to_string()
            };
            for (e, w) in lib.entries.iter().zip(&lib.words) {
                if max_seconds.is_some_and(|m| e.seconds > m) {
                    continue;
                }
                let mut score = 0.0f32;
                let mut matched = 0;
                let mut hits = Vec::new();
                for t in &terms {
                    let mut best = 0.0f32;
                    if let Some((x, _)) = t.first()
                        && (w.name.contains(x) || w.tags.contains(x) || w.dirs.contains(x))
                    {
                        hits.push(x.clone());
                    }
                    for (x, k) in t {
                        let s = if w.name.contains(x) {
                            3.0
                        } else if w.tags.contains(x) {
                            2.5
                        } else if w.dirs.contains(x) {
                            1.5
                        } else if w.source.contains(x) {
                            0.5
                        } else {
                            0.0
                        };
                        best = best.max(s * k);
                    }
                    if best > 0.0 {
                        matched += 1;
                    }
                    score += best;
                }
                if matched == 0 && !terms.is_empty() {
                    continue;
                }
                if !terms.is_empty() {
                    score += 3.0 * matched as f32 / terms.len() as f32;
                }
                let m = &e.measures;
                if short {
                    score += if e.seconds < 1.5 {
                        1.0
                    } else if e.seconds > 4.0 {
                        -1.5
                    } else {
                        0.0
                    };
                }
                if long {
                    score += if e.seconds > 3.0 { 1.0 } else { -0.5 };
                }
                if low {
                    score += 2.0 * m.low - if m.bright_hz > 3000.0 { 0.5 } else { 0.0 };
                }
                if bright {
                    score += (m.bright_hz / 4000.0).min(1.5) - m.low;
                }
                if noisy {
                    score += 1.5 * m.noise - m.low;
                }
                if ringing {
                    score += 1.0 - m.noise;
                }
                if e.seconds > 20.0 && !long {
                    score -= 1.0;
                }
                if e.licence.to_ascii_uppercase().starts_with("CC0") {
                    score += 0.1;
                }
                out.push(Found::of(e, &lname, score, hits));
            }
        }
        dedupe(out, limit)
    }

    /// The recordings a listening model heard as one of these AudioSet
    /// classes ("Knock", "Dog", "Rain"...), best first: by the class's
    /// score, recordings before designed sounds. Empty when the indexes
    /// have no classes (`yamnet_top3`).
    pub fn find_heard(&self, classes: &[&str], limit: usize, max_seconds: Option<f32>) -> Vec<Found> {
        let mut out = Vec::new();
        for lib in self.all() {
            let lname = if lib.root == Path::new("builtin") {
                "builtin".to_string()
            } else {
                lib.root.display().to_string()
            };
            for e in &lib.entries {
                if max_seconds.is_some_and(|m| e.seconds > m) || e.classes.is_empty() {
                    continue;
                }
                let mut best = 0.0f32;
                for (rank, (c, v)) in e.classes.iter().enumerate() {
                    if classes.iter().any(|x| x.eq_ignore_ascii_case(c)) {
                        best = best.max(*v * if rank == 0 { 1.0 } else { 0.8 });
                    }
                }
                if best < 0.1 {
                    continue;
                }
                let mut f = Found::of(e, &lname, 0.0, Vec::new());
                let score = 4.0 * best + f.recorded_score();
                f.score = (score * 100.0).round() / 100.0;
                out.push(f);
            }
        }
        dedupe(out, limit)
    }
}

/// Best first; the same recording in two packs (same length, loudness and
/// brightness) is listed once.
fn dedupe(mut out: Vec<Found>, limit: usize) -> Vec<Found> {
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    let mut kept: Vec<Found> = Vec::new();
    for f in out {
        if kept.len() >= limit {
            break;
        }
        let same = kept.iter().any(|k| {
            (k.seconds - f.seconds).abs() < 0.02
                && (k.measures.loud_db - f.measures.loud_db).abs() < 0.6
                && (k.measures.bright_hz - f.measures.bright_hz).abs() <= 0.08 * k.measures.bright_hz.max(1.0)
        });
        if !same {
            kept.push(f);
        }
    }
    kept
}

type AudioCache = Mutex<(usize, HashMap<PathBuf, (u64, Arc<[f32]>)>)>;

/// Decoded recordings kept for the next render (up to about 256 MB).
fn decoded(path: &Path) -> Result<Arc<[f32]>, String> {
    static CACHE: OnceLock<AudioCache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let size = std::fs::metadata(path)
        .map(|m| m.len())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if let Ok(c) = cache.lock()
        && let Some((s, x)) = c.1.get(path)
        && *s == size
    {
        return Ok(x.clone());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let x: Arc<[f32]> = crate::decode_audio(&bytes).map_err(|e| format!("{}: {e}", path.display()))?.into();
    if let Ok(mut c) = cache.lock() {
        if c.0 + x.len() * 4 > 256 << 20 {
            c.1.clear();
            c.0 = 0;
        }
        c.0 += x.len() * 4;
        c.1.insert(path.to_path_buf(), (size, x.clone()));
    }
    Ok(x)
}

impl TakeLoader for Shelf {
    fn load(&self, name: &str) -> Result<Recording, String> {
        let is_file = {
            let l = name.to_ascii_lowercase();
            AUDIO_EXTS.iter().any(|e| l.ends_with(&format!(".{e}")))
        };
        if is_file {
            let Some(dir) = &self.game_sounds else {
                return Err(format!(
                    "'{name}' is a file, and there is no game open: open a project, or use a library id (sound_find)"
                ));
            };
            let rel = Path::new(name);
            if rel.is_absolute() || rel.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                return Err(format!(
                    "'{name}': files are named relative to the game's assets/sounds folder, inside it"
                ));
            }
            let p = dir.join(rel);
            if !p.is_file() {
                return Err(format!(
                    "there is no file '{name}' in the game's sounds folder ({}): put the recording there (sound_import, or copy a WAV/OGG/FLAC), or use a library id from sound_find",
                    dir.display()
                ));
            }
            let samples = decoded(&p)?;
            return Ok(Recording {
                samples,
                credit: TakeCredit {
                    id: name.to_string(),
                    file: name.to_string(),
                    licence: "game".into(),
                    library: "game".into(),
                    ..Default::default()
                },
            });
        }
        if let Some(n) = name.strip_prefix(BUILTIN_PREFIX) {
            let bytes = crate::recorded::file_bytes(n)
                .ok_or_else(|| format!("no built-in recording '{n}'; sound_find {{\"words\": \"...\"}} lists them (ids builtin/...)"))?;
            let samples: Arc<[f32]> = crate::decode_ogg(bytes)?.into();
            let e = Library::builtin().get(name).cloned();
            return Ok(Recording {
                samples,
                credit: TakeCredit {
                    id: name.to_string(),
                    file: format!("{n}.ogg"),
                    licence: "CC0-1.0".into(),
                    author: "Kenney".into(),
                    source: e.map(|e| e.source).unwrap_or_default(),
                    library: "builtin".into(),
                },
            });
        }
        let Some((lib, e)) = self.entry(name) else {
            let mut msg = format!("no recording '{name}' in the sound libraries");
            if self.libraries.is_empty() {
                msg.push_str(
                    ": this game has no sound library; install the Cubiq sound library with sound_library {\"install\": true}, add one with sound_library {\"add\": \"/path/to/recordings\"} (or set CUBIQ_SOUND_LIBRARY), use a file in assets/sounds, or a builtin/ id",
                );
            } else {
                let near = self.find(name, 3, None);
                if near.is_empty() {
                    msg.push_str("; find one with sound_find {\"words\": \"...\"}");
                } else {
                    msg.push_str(&format!(
                        "; close ones: {} (sound_find finds more)",
                        near.iter().map(|f| f.id.as_str()).collect::<Vec<_>>().join(", ")
                    ));
                }
            }
            for p in &self.problems {
                msg.push_str(&format!("; {p}"));
            }
            return Err(msg);
        };
        let samples = decoded(&lib.root.join(&e.path)).map_err(|err| {
            format!(
                "'{name}' is in the index but its file cannot be read ({err}): refresh the index with sound_library {{\"index\": \"{}\"}}",
                lib.root.display()
            )
        })?;
        Ok(Recording {
            samples,
            credit: TakeCredit {
                id: e.id.clone(),
                file: e.path.clone(),
                licence: e.licence.clone(),
                author: e.author.clone(),
                source: e.source.clone(),
                library: lib.root.display().to_string(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, path: &str, tags: &str, seconds: f32, low: f32, bright: f32) -> Entry {
        Entry {
            id: id.into(),
            path: path.into(),
            licence: "CC0-1.0".into(),
            author: "A".into(),
            source: "Pack".into(),
            seconds,
            tags: tags.split_whitespace().map(str::to_string).collect(),
            measures: Measures {
                low,
                bright_hz: bright,
                noise: 0.9,
                loud_db: -12.0 - seconds,
                ..Default::default()
            },
            bytes: 10,
            classes: Vec::new(),
            synth_p: None,
            recorded: None,
        }
    }

    #[test]
    fn names_split_into_search_words() {
        assert_eq!(split_words("FGHTImpt_PunchHarder_OS_01"), vec!["fghtimpt", "punch", "harder", "os"]);
        assert_eq!(split_words("swooshes/Sword Clash 03.wav"), vec!["swoosh", "sword", "clash", "wav"]);
        assert_eq!(stem("hits"), "hit");
        assert_eq!(stem("glass"), "glass");
    }

    #[test]
    fn an_index_reads_back_and_words_rank_recordings() {
        let entries = vec![
            entry(
                "sword-clash-01",
                "blades/Sword Clash 01.wav",
                "sword clash steel",
                0.8,
                0.02,
                7000.0,
            ),
            entry("punch-heavy", "bodies/punch_heavy.wav", "punch impact", 0.5, 0.7, 300.0),
            entry("punch-light", "bodies/punch_light.wav", "punch impact", 0.4, 0.1, 2500.0),
            entry("forest-loop", "amb/forest.ogg", "forest ambience birds", 60.0, 0.1, 3000.0),
            entry("swosh-15", "swoshes/swosh-15.flac", "swish bamboo stick", 0.4, 0.05, 2000.0),
        ];
        let text = write_index(&entries);
        let back = read_index(&text).unwrap();
        assert_eq!(back, entries);
        let shelf = Shelf {
            libraries: vec![Arc::new(Library::new(PathBuf::from("/lib"), back))],
            ..Default::default()
        };
        let ids = |w: &str| shelf.find(w, 5, None).into_iter().map(|f| f.id).collect::<Vec<_>>();
        assert_eq!(ids("sword clash")[0], "sword-clash-01");
        // A near word finds it too (blade means sword).
        assert_eq!(ids("blade hit")[0], "sword-clash-01");
        // "heavy" prefers the one with the low end, "light" the bright one.
        assert_eq!(ids("heavy punch")[0], "punch-heavy");
        assert_eq!(ids("light punch")[0], "punch-light");
        // Swoosh, whoosh and swish are one family.
        assert_eq!(ids("whoosh")[0], "swosh-15");
        assert!(ids("forest").contains(&"forest-loop".to_string()));
        assert!(shelf.find("forest", 5, Some(10.0)).is_empty());
        assert!(ids("helicopter").is_empty());
        let f = &shelf.find("punch", 1, None)[0];
        assert!(f.description.contains("s,"), "{}", f.description);
    }

    #[test]
    fn measures_tell_a_thump_from_a_hiss() {
        let sr = 48000.0;
        let thump: Vec<f32> = (0..24000)
            .map(|i| (std::f32::consts::TAU * 60.0 * i as f32 / sr).sin() * (-(i as f32) / 4000.0).exp())
            .collect();
        let mut s = 1u32;
        let hiss: Vec<f32> = (0..48000)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                s as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        let (t, h) = (measure(&thump, 48000), measure(&hiss, 48000));
        assert!(t.low > 0.8 && h.low < 0.05, "{t:?} {h:?}");
        assert!(h.bright_hz > 8000.0 && t.bright_hz < 300.0);
        assert!(h.noise > 0.9, "{h:?}");
        assert!(t.attack_ms < 10.0 && t.ring_s < 0.5);
    }
}
