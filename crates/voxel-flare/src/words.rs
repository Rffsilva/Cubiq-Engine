//! From plain words to an effect: "a small blue campfire with thick
//! smoke" becomes a few lines of Flare to use as they are or to change.
//!
//! The first thing named is the effect; what comes `with` it is laid over
//! it. Colours, sizes, how much, how fast and how long are taken from the
//! words beside each. What was understood, and what was not, is told.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use glam::{DVec3, Vec3};
use schemars::JsonSchema;
use serde::Serialize;

use crate::lang::parse_with;
use crate::{BUILTIN, Dummy, Flare, Frame, Play, Shape, View, play};

/// An effect made from words.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Design {
    /// A name for it, made of the words.
    pub name: String,
    /// The Flare text.
    pub source: String,
    /// What was taken from the words, one line each.
    pub understood: Vec<String>,
    /// Words that changed nothing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignored: Vec<String>,
    /// It gives light: best looked at by night.
    pub glows: bool,
    /// Other ready effects these words may mean, best first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<String>,
}

/// Words for kinds of things that can be left out of an effect.
const THINGS: &[(&str, &str)] = &[
    ("smoke", "smoke"),
    ("dust", "smoke"),
    ("mist", "smoke"),
    ("fog", "smoke"),
    ("spark", "spark"),
    ("ember", "spark"),
    ("glow", "glow"),
    ("light", "light"),
    ("ring", "ring"),
    ("debris", "shard"),
    ("shard", "shard"),
    ("shake", "shake"),
    ("flash", "flash"),
    ("star", "star"),
    ("flame", "flame"),
    ("lightning", "bolt"),
    ("droplet", "spray"),
    ("spray", "spray"),
    ("beam", "beam"),
    ("crack", "crack"),
];

/// How an effect should look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// As in a drawn film.
    Drawn,
    /// As in a photograph.
    Real,
}

/// Weight of a word that means one effect.
const MEANS: f32 = 3.0;
/// Weight of the words of an effect's own description.
const SAID: f32 = 0.4;
/// Below this no effect was named.
const ENOUGH: f32 = 0.6;
/// How much a drawn effect counts when no look is asked for: most plain
/// words mean the thing itself.
const DRAWN_SHARE: f32 = 0.7;

struct Entry {
    name: String,
    look: Look,
    /// Stems, and how much each says.
    words: Vec<(Vec<String>, f32)>,
    said: Vec<String>,
}

static TABLE: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    include_str!("words.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next()?.to_string();
            let look = if w.next()? == "real" { Look::Real } else { Look::Drawn };
            let words = w
                .map(|w| {
                    let (w, v) = w.strip_prefix('!').map_or((w, 1.0), |w| (w, MEANS));
                    (w.split('_').map(stem).collect(), v)
                })
                .collect();
            let text = BUILTIN.iter().find(|b| b.0 == name)?.1;
            Some(Entry {
                said: said(text),
                name,
                look,
                words,
            })
        })
        .collect()
});

/// (words, colour): the first that fits is taken.
const COLORS: &[(&str, &str)] = &[
    ("light_blue", "#7cc4ff"),
    ("pale_blue", "#a8d4f4"),
    ("sky_blue", "#6ab8f4"),
    ("ice_blue", "#a4e4ff"),
    ("dark_blue", "#1c3c9c"),
    ("deep_blue", "#1c3c9c"),
    ("navy", "#1c2c6c"),
    ("electric_blue", "#30a0ff"),
    ("blue", "#2c78ff"),
    ("azure", "#3c9cff"),
    ("light_green", "#8cf08c"),
    ("dark_green", "#1c6c34"),
    ("lime", "#a4f030"),
    ("emerald", "#18b468"),
    ("toxic", "#9cf020"),
    ("poison", "#7cc820"),
    ("acid", "#a8f020"),
    ("mint", "#8cf0c4"),
    ("green", "#2cd050"),
    ("olive", "#7c8430"),
    ("dark_red", "#8c1410"),
    ("blood", "#8c0c10"),
    ("crimson", "#c0142c"),
    ("scarlet", "#f02414"),
    ("ruby", "#d01440"),
    ("red", "#f02c20"),
    ("dark_purple", "#4c1c84"),
    ("purple", "#9c3cf0"),
    ("violet", "#8c48ff"),
    ("lilac", "#c4a0f4"),
    ("lavender", "#b8a4f0"),
    ("magenta", "#f030c8"),
    ("hot_pink", "#ff3c9c"),
    ("pink", "#ff78b8"),
    ("rose", "#f4688c"),
    ("dark_orange", "#d45c08"),
    ("orange", "#ff8420"),
    ("amber", "#ffa820"),
    ("golden", "#ffc038"),
    ("gold", "#ffc038"),
    ("yellow", "#ffdc30"),
    ("teal", "#18a49c"),
    ("turquoise", "#30d4c8"),
    ("cyan", "#30e0f4"),
    ("aqua", "#40dce4"),
    ("dark_brown", "#4c301c"),
    ("brown", "#8c603c"),
    ("rust", "#a4502c"),
    ("copper", "#c47840"),
    ("beige", "#d4c4a0"),
    ("tan", "#c4a478"),
    ("sandy", "#d0b07c"),
    ("dark_grey", "#3c3c40"),
    ("light_grey", "#b8bcc0"),
    ("grey", "#84888c"),
    ("dark_gray", "#3c3c40"),
    ("light_gray", "#b8bcc0"),
    ("gray", "#84888c"),
    ("silver", "#c4ccd4"),
    ("jet_black", "#0c0c0e"),
    ("black", "#1c1c1e"),
    ("sooty", "#2c2a28"),
    ("snow_white", "#f8fcff"),
    ("white", "#f0f4f8"),
];

/// What a word does to size, number, pace and strength.
const CHANGES: &[(&str, [f32; 4])] = &[
    ("tiny", [0.35, 0.7, 1.0, 1.0]),
    ("miniature", [0.3, 0.7, 1.0, 1.0]),
    ("mini", [0.4, 0.8, 1.0, 1.0]),
    ("small", [0.6, 0.85, 1.0, 1.0]),
    ("little", [0.6, 0.85, 1.0, 1.0]),
    ("short", [0.7, 1.0, 1.0, 1.0]),
    ("low", [0.75, 1.0, 1.0, 1.0]),
    ("big", [1.6, 1.15, 1.0, 1.0]),
    ("large", [1.6, 1.15, 1.0, 1.0]),
    ("tall", [1.5, 1.1, 1.0, 1.0]),
    ("towering", [2.6, 1.3, 0.85, 1.0]),
    ("wide", [1.4, 1.2, 1.0, 1.0]),
    ("huge", [2.5, 1.3, 0.85, 1.0]),
    ("massive", [2.6, 1.4, 0.8, 1.0]),
    ("enormous", [3.0, 1.4, 0.8, 1.0]),
    ("giant", [3.0, 1.4, 0.8, 1.0]),
    ("gigantic", [3.5, 1.5, 0.75, 1.0]),
    ("colossal", [4.0, 1.5, 0.7, 1.0]),
    ("epic", [2.0, 1.4, 1.0, 1.0]),
    ("dense", [1.0, 1.6, 1.0, 1.0]),
    ("thick", [1.1, 1.5, 1.0, 1.0]),
    ("heavy", [1.15, 1.6, 1.0, 1.0]),
    ("lots", [1.0, 1.7, 1.0, 1.0]),
    ("many", [1.0, 1.7, 1.0, 1.0]),
    ("countless", [1.0, 2.2, 1.0, 1.0]),
    ("billowing", [1.25, 1.4, 1.0, 1.0]),
    ("swarm", [1.0, 1.8, 1.0, 1.0]),
    ("few", [1.0, 0.4, 1.0, 1.0]),
    ("sparse", [1.0, 0.45, 1.0, 0.9]),
    ("light", [0.9, 0.6, 1.0, 0.8]),
    ("thin", [0.8, 0.6, 1.0, 0.7]),
    ("wispy", [0.9, 0.5, 1.0, 0.6]),
    ("faint", [1.0, 0.7, 1.0, 0.45]),
    ("dim", [1.0, 1.0, 1.0, 0.55]),
    ("dying", [0.5, 0.5, 0.8, 0.8]),
    ("subtle", [0.85, 0.6, 0.9, 0.55]),
    ("delicate", [0.7, 0.7, 0.8, 0.8]),
    ("weak", [0.7, 0.6, 0.9, 0.7]),
    ("soft", [1.0, 0.9, 0.8, 0.8]),
    ("slow", [1.0, 1.0, 0.55, 1.0]),
    ("lazy", [1.0, 0.9, 0.55, 1.0]),
    ("gentle", [0.85, 0.8, 0.7, 0.9]),
    ("gently", [0.85, 0.8, 0.7, 0.9]),
    ("calm", [0.85, 0.8, 0.65, 0.9]),
    ("fast", [1.0, 1.1, 1.6, 1.0]),
    ("quick", [1.0, 1.0, 1.6, 1.0]),
    ("rapid", [1.0, 1.1, 1.6, 1.0]),
    ("sudden", [1.0, 1.0, 1.5, 1.0]),
    ("strong", [1.25, 1.4, 1.15, 1.0]),
    ("powerful", [1.5, 1.4, 1.15, 1.0]),
    ("intense", [1.2, 1.5, 1.2, 1.0]),
    ("fierce", [1.3, 1.4, 1.3, 1.0]),
    ("raging", [1.6, 1.5, 1.3, 1.0]),
    ("wild", [1.3, 1.4, 1.3, 1.0]),
    ("violent", [1.4, 1.5, 1.4, 1.0]),
    ("roaring", [1.4, 1.4, 1.2, 1.0]),
    ("furious", [1.4, 1.5, 1.4, 1.0]),
];

const SMALL: &[&str] = &[
    "a", "an", "the", "of", "some", "very", "its", "his", "her", "their", "is", "are", "being", "it", "that", "which", "this", "to",
    "really", "kind", "sort", "bit", "effect", "vfx", "like", "as", "by", "s", "one", "be", "make", "me", "please", "looking", "shot",
];
/// Say nothing alone, but belong to phrases ("blow up").
const QUIET: &[&str] = &["up", "out", "down", "off", "several", "someone", "go", "going"];
const WITH: &[&str] = &["with", "and", "plus", "throwing", "giving", "leaving", "trailing", "spitting", "&"];
const PLACE: &[&str] = &[
    "from", "in", "on", "over", "under", "at", "into", "against", "behind", "around", "round", "through", "across", "above", "below",
    "near", "inside", "during", "when", "while", "where", "after", "before", "for", "between", "beside", "along", "onto",
];
const WITHOUT: &[&str] = &["without", "no", "not", "never"];
const DRAWN: &[&str] = &[
    "anime",
    "manga",
    "cartoon",
    "cartoonish",
    "drawn",
    "comic",
    "toon",
    "cel",
    "stylized",
    "stylised",
];
const REAL: &[&str] = &["realistic", "real", "lifelike", "photorealistic", "photoreal", "natural"];

/// Cuts a word to its stem, the same for the table and for what is asked.
fn stem(w: &str) -> String {
    // "Hollow Falls" is a place with a waterfall, not something that falls.
    if w == "falls" {
        return w.into();
    }
    let mut s = w.to_string();
    let vowel = |s: &str| s.chars().any(|c| "aeiouy".contains(c));
    if s.len() > 4 && s.ends_with("ies") {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.len() > 3 && s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") {
        s.pop();
    }
    if let Some(cut) = s.strip_suffix("ly").filter(|c| c.len() >= 4) {
        s = cut.to_string();
    }
    for end in ["ing", "ed"] {
        if let Some(cut) = s.strip_suffix(end).filter(|c| c.len() >= 3 && vowel(c)) {
            s = cut.to_string();
            let b = s.as_bytes();
            if b.len() > 3 && b[b.len() - 1] == b[b.len() - 2] && !b"ls".contains(&b[b.len() - 1]) {
                s.pop();
            }
            break;
        }
    }
    if s.len() > 3 && s.ends_with('e') {
        s.pop();
    }
    s
}

fn split(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(',', " and ")
        .split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '&'))
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// The words an effect says about itself.
fn said(text: &str) -> Vec<String> {
    let about = text.lines().find(|l| l.starts_with("flare")).unwrap_or_default();
    let mut w: Vec<String> = split(&about.replace(['_', '"'], " "))
        .iter()
        .skip(1)
        .filter(|w| w.len() > 3 && !SMALL.contains(&w.as_str()) && !PLACE.contains(&w.as_str()))
        .map(|w| stem(w))
        .collect();
    w.sort();
    w.dedup();
    w
}

/// A stretch of the words that speaks of one thing.
#[derive(Default)]
struct Part {
    words: Vec<String>,
    /// Joined to the one before by `with` or `and`.
    with: bool,
    /// Where it is: says little about what it is.
    place: bool,
    /// Asked not to be there.
    not: bool,
}

fn parts(words: &[String]) -> Vec<Part> {
    let mut out = vec![Part::default()];
    for w in words {
        let s = w.as_str();
        let next = Part {
            with: WITH.contains(&s),
            place: PLACE.contains(&s),
            not: WITHOUT.contains(&s),
            ..Default::default()
        };
        if next.with || next.place || next.not {
            out.push(next);
        } else if !SMALL.contains(&s)
            && let Some(p) = out.last_mut()
        {
            p.words.push(w.clone());
        }
    }
    out.retain(|p| !p.words.is_empty());
    out
}

/// Where `phrase` stands in `words`, and marks it.
fn take(words: &[String], used: &mut [bool], phrase: &str) -> bool {
    let p: Vec<&str> = phrase.split('_').collect();
    let same = |(w, p): (&String, &&str)| w == p || w.strip_suffix("ly") == Some(*p);
    let hit = words.windows(p.len()).position(|w| w.iter().zip(&p).all(same));
    if let Some(i) = hit {
        used[i..i + p.len()].fill(true);
    }
    hit.is_some()
}

/// How well an entry answers these stems, and which it used.
fn score(e: &Entry, stems: &[String]) -> (f32, Vec<bool>) {
    let mut each = vec![0.0f32; stems.len()];
    let mut extra = 0.0;
    for (phrase, v) in &e.words {
        for (i, w) in stems.windows(phrase.len()).enumerate() {
            if w == phrase.as_slice() {
                // Two words that belong together say more than either alone.
                extra += 1.5 * v * (phrase.len() - 1) as f32;
                // The last word of a phrase is what it is about.
                let last = i + phrase.len() == stems.len();
                each[i..i + phrase.len()].iter_mut().for_each(|x| *x = x.max(*v));
                extra += if last && *v == MEANS { 0.5 } else { 0.0 };
            }
        }
    }
    for (x, w) in each.iter_mut().zip(stems) {
        if *x == 0.0 && e.said.contains(w) {
            *x = SAID;
        }
    }
    let used = each.iter().map(|x| *x > 0.0).collect();
    (each.iter().sum::<f32>() + extra, used)
}

type Hsv = [f32; 3];

fn hsv(hex: &str) -> Option<Hsv> {
    let n = u32::from_str_radix(hex.strip_prefix('#')?.get(..6)?, 16).ok()?;
    let c = [16, 8, 0].map(|s| (n >> s & 255) as f32 / 255.0);
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = hi - lo;
    let h = if d < 1e-6 {
        0.0
    } else if hi == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if hi == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    Some([h / 6.0, if hi > 0.0 { d / hi } else { 0.0 }, hi])
}

fn hex([h, s, v]: Hsv) -> String {
    let f = |n: f32| {
        let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
        let x = v * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0));
        (x.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", f(5.0), f(3.0), f(1.0))
}

type Colors = Vec<(String, String)>;

fn colors_of(text: &str) -> Colors {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()? == "color").then_some(())?;
            Some((w.next()?.to_string(), w.next()?.to_string()))
        })
        .collect()
}

/// The colours of an effect turned to others, light and dark as they were.
fn dye(own: &Colors, to: &[&str]) -> Colors {
    let find = |n: &str| own.iter().find(|c| c.0 == n).and_then(|c| hsv(&c.1));
    let main = find("main").unwrap_or([0.1, 0.8, 1.0]);
    let [first, second] = [to.first(), to.get(1)].map(|c| c.and_then(|c| hsv(c)));
    let Some(to) = first else { return own.clone() };
    let like = |c: Hsv, to: Hsv| -> Hsv {
        // How far it leans from the main colour, a little of it.
        let turn = if c[1] < 0.08 || main[1] < 0.08 || to[1] < 0.08 {
            0.0
        } else {
            ((c[0] - main[0] + 0.5).rem_euclid(1.0) - 0.5) * 0.35
        };
        let wash = if main[1] < 0.15 {
            if c[2] > main[2] { 0.55 } else { 1.1 }
        } else {
            c[1] / main[1]
        };
        [to[0] + turn, (to[1] * wash).min(1.0), (to[2] * c[2] / main[2].max(0.05)).min(1.0)]
    };
    let mut out: Colors = own
        .iter()
        .map(|(n, c)| {
            let new = match (n.as_str(), hsv(c)) {
                ("main", _) => to,
                ("edge", Some(_)) if second.is_some() => second.unwrap_or(to),
                (_, Some(c)) => like(c, to),
                _ => to,
            };
            (n.clone(), hex(new))
        })
        .collect();
    if find("main").is_none() {
        out.insert(0, ("main".into(), hex(to)));
    }
    out
}

/// Breadth and height of an effect at its fullest, metres.
fn extent(f: &Flare) -> (f64, f64) {
    let eye = DVec3::new(0.4, 1.4, 14.0);
    let view = View {
        eye,
        forward: Vec3::NEG_Z,
        right: Vec3::X,
        up: Vec3::Y,
        hfov: 1.4,
        aspect: 16.0 / 9.0,
    };
    let long = f.length().unwrap_or(f.seconds + f.tail()).min(8.0);
    let (mut wide, mut high) = (0.0f64, 0.0f64);
    for i in 0..24 {
        let mut out = Frame::default();
        play(f, &Play::default(), long * (i as f64 + 0.5) / 24.0, &view, &Dummy, &mut out);
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        // Soft light and what flies off are not its size, unless it is all there is.
        let loose = [Shape::Glow, Shape::Streak, Shape::Shard].map(|s| s as u32);
        let solid = out.quads.iter().any(|q| !loose.contains(&q.shape));
        for q in out.quads.iter().filter(|q| !solid || !loose.contains(&q.shape)) {
            for c in q.corner {
                let p = Vec3::new(c[0], c[1], c[2]);
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        if hi.x > lo.x {
            wide = wide.max((hi.x - lo.x) as f64);
            high = high.max((hi.y - lo.y) as f64);
        }
    }
    (wide, high)
}

/// What the words around one thing ask of it.
struct Asked {
    scale: f32,
    count: f32,
    pace: f32,
    fade: f32,
    colors: Vec<&'static str>,
}

impl Default for Asked {
    fn default() -> Self {
        Self {
            scale: 1.0,
            count: 1.0,
            pace: 1.0,
            fade: 1.0,
            colors: Vec::new(),
        }
    }
}

impl Asked {
    fn read(&mut self, words: &[String], used: &mut [bool], tell: &mut Vec<String>) {
        let mut at: Vec<(usize, &str, &str)> = Vec::new();
        let mut seen = vec![false; words.len()];
        for (name, c) in COLORS {
            let mut mark = vec![false; words.len()];
            if take(words, &mut mark, name) {
                let i = mark.iter().position(|m| *m).unwrap_or(0);
                if !(0..words.len()).any(|i| mark[i] && seen[i]) {
                    at.push((i, name, c));
                    (0..words.len()).for_each(|i| seen[i] |= mark[i]);
                }
            }
        }
        at.sort_by_key(|a| a.0);
        for (_, name, c) in at {
            if !self.colors.contains(&c) {
                self.colors.push(c);
            }
            tell.push(format!("{}: colour {c}", name.replace('_', " ")));
        }
        (0..words.len()).for_each(|i| used[i] |= seen[i]);
        for (name, [scale, count, pace, fade]) in CHANGES {
            // "light" beside a colour is part of it, and "heavy" may name the effect.
            let mut mark = seen.clone();
            if *name == "light" && words.last().is_some_and(|w| w == name) {
                continue;
            }
            if take(words, &mut mark, name) && mark != seen {
                self.scale *= scale;
                self.count *= count;
                self.pace *= pace;
                self.fade *= fade;
                (0..words.len()).for_each(|i| used[i] |= mark[i]);
                let mut s = Vec::new();
                for (what, v) in [("size", scale), ("number", count), ("pace", pace), ("strength", fade)] {
                    if *v != 1.0 {
                        s.push(format!("{what} x{v}"));
                    }
                }
                tell.push(format!("{name}: {}", s.join(", ")));
            }
        }
    }
}

/// "3 metres tall", "2 seconds": taken out of the words.
fn numbers(words: &mut Vec<String>) -> (Option<(f64, bool)>, Option<f64>) {
    let (mut size, mut long) = (None, None);
    let mut i = 0;
    while i < words.len() {
        // "3m", "2s" and "3 m" alike.
        let w = words[i].clone();
        let end = w.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(w.len());
        let Some(n) = w[..end].parse::<f64>().ok().filter(|n| *n > 0.0 && n.is_finite()) else {
            i += 1;
            continue;
        };
        let glued = end < w.len();
        let unit = if glued {
            w[end..].to_string()
        } else {
            words.get(i + 1).cloned().unwrap_or_default()
        };
        let mut last = if glued { i } else { i + 1 };
        let by = match unit.as_str() {
            "m" | "metre" | "metres" | "meter" | "meters" => 1.0,
            "cm" | "centimetres" | "centimeters" => 0.01,
            "ft" | "feet" | "foot" => 0.3048,
            "s" | "sec" | "second" | "seconds" => {
                long = Some(n);
                if words.get(last + 1).is_some_and(|w| w == "long") {
                    last += 1;
                }
                words.drain(i..=last);
                continue;
            }
            _ => {
                i += 1;
                continue;
            }
        };
        let across = match words.get(last + 1).map(String::as_str) {
            Some("wide" | "across" | "broad" | "long") => Some(true),
            Some("tall" | "high") => Some(false),
            _ => None,
        };
        last += usize::from(across.is_some());
        size = Some((n * by, across.unwrap_or(false)));
        words.drain(i..=last.min(words.len() - 1));
    }
    (size, long)
}

fn short(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Makes an effect from words. `more` are effects beside the ready ones
/// (name, text), known by what they say about themselves.
pub fn design(text: &str, look: Option<Look>, more: &[(String, String)]) -> Result<Design, String> {
    let mut words = split(text);
    if words.is_empty() || words.len() > 80 {
        return Err("say in a few words what it is: \"a small blue campfire with thick smoke\"".into());
    }
    let find = |name: &str| {
        let own = more.iter().find(|m| m.0 == name).map(|m| m.1.clone());
        own.or_else(|| BUILTIN.iter().find(|b| b.0 == name).map(|b| b.1.to_string()))
    };
    let mut out = Design {
        name: words
            .iter()
            .filter(|w| ![SMALL, WITH, PLACE].iter().any(|l| l.contains(&w.as_str())))
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join("_"),
        ..Default::default()
    };
    out.name.retain(|c| c.is_ascii_alphanumeric() || c == '_');
    if out.name.is_empty() {
        out.name = "effect".into();
    }
    let mut look = look;
    let mut at = 0;
    words.retain(|w| {
        at += 1;
        let l = match w.as_str() {
            // "a spiral drawn in the dark" is not about its look.
            "drawn" if at > 2 => return true,
            w if DRAWN.contains(&w) => Look::Drawn,
            w if REAL.contains(&w) => Look::Real,
            _ => return true,
        };
        look = look.or(Some(l));
        false
    });
    let (size, long) = numbers(&mut words);
    let own: Vec<Entry> = more
        .iter()
        .map(|(name, text)| Entry {
            name: name.clone(),
            look: if text.contains("look real") { Look::Real } else { Look::Drawn },
            // Each word of its name, and the whole name before all else.
            words: (name.split('_').map(|w| (vec![stem(w)], 2.0)))
                .chain([(name.split('_').map(stem).collect(), MEANS)])
                .collect(),
            said: said(text),
        })
        .collect();
    let entries: Vec<&Entry> = own
        .iter()
        .chain(TABLE.iter().filter(|e| !own.iter().any(|o| o.name == e.name)))
        .collect();

    let parts = parts(&words);
    let stems: Vec<Vec<String>> = parts.iter().map(|p| p.words.iter().map(|w| stem(w)).collect()).collect();
    let mut used: Vec<Vec<bool>> = stems.iter().map(|s| vec![false; s.len()]).collect();
    // Which effect a part names, with the look asked for before the other.
    let rank = |i: usize| -> Vec<(f32, usize)> {
        let mut r: Vec<(f32, usize)> = (0..entries.len())
            .map(|k| {
                let fits = match look {
                    Some(l) if l != entries[k].look => 0.6,
                    None if entries[k].look == Look::Drawn && k >= own.len() => DRAWN_SHARE,
                    _ => 1.0,
                };
                (score(entries[k], &stems[i]).0 * fits, k)
            })
            .filter(|r| r.0 >= ENOUGH)
            .collect();
        r.sort_by(|a, b| b.0.total_cmp(&a.0));
        r
    };
    // The first part that names something is the effect; places help choose.
    let ranks: Vec<Vec<(f32, usize)>> = (0..parts.len()).map(rank).collect();
    let main = (0..parts.len())
        .filter(|&i| !parts[i].not)
        .find(|&i| !parts[i].place && ranks[i].first().is_some_and(|r| r.0 >= 1.8))
        .or_else(|| (0..parts.len()).filter(|&i| !parts[i].not).find(|&i| !ranks[i].is_empty()));
    let Some(main) = main else {
        return Err(format!(
            "no effect is named in '{text}'. Name what is seen (fire, smoke, lightning, splash, explosion, aura, sword slash...), or start from one of flare_list"
        ));
    };
    let mut total: BTreeMap<usize, f32> = ranks[main].iter().map(|r| (r.1, r.0)).collect();
    for i in (0..parts.len()).filter(|&i| i != main && !parts[i].not) {
        // What comes with it is another thing; where it is tells what it is.
        let share = if parts[i].with { 0.15 } else { 0.5 };
        for (v, k) in &ranks[i] {
            if !parts[i].with || total.contains_key(k) {
                *total.entry(*k).or_default() += v * share;
            }
        }
    }
    let mut best: Vec<(usize, f32)> = total.into_iter().collect();
    best.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let base = best[0].0;
    out.others = best.iter().skip(1).take(4).map(|b| entries[b.0].name.clone()).collect();

    // "without smoke": the lines that draw it are left out.
    let mut without: Vec<&str> = Vec::new();
    let has = read_kinds(&find(&entries[base].name).unwrap_or_default());
    for (i, p) in parts.iter().enumerate().filter(|p| p.1.not) {
        for (j, w) in stems[i].iter().enumerate() {
            if let Some((_, kind)) = THINGS.iter().find(|t| stem(t.0) == *w)
                && has.iter().any(|h| h == kind)
                && has.iter().any(|h| h != kind && !without.contains(&h.as_str()))
            {
                used[i][j] = true;
                if !without.contains(kind) {
                    without.push(kind);
                }
                out.understood.push(format!("without {}: no {kind} lines", p.words[j]));
            }
        }
    }

    let mut asked: BTreeMap<usize, Asked> = BTreeMap::new();
    let mut order = vec![base];
    for i in 0..parts.len() {
        if parts[i].not {
            continue;
        }
        let kin = |k: usize| k == base || best.iter().take(6).any(|b| b.0 == k);
        // An explosion has its smoke; other smoke is laid over it.
        let drawn_already = |i: usize| {
            stems[i]
                .iter()
                .any(|w| THINGS.iter().any(|t| stem(t.0) == *w && has.iter().any(|h| h == t.1)))
                && !parts[i]
                    .words
                    .iter()
                    .any(|w| COLORS.iter().any(|c| c.0 == w) || CHANGES.iter().any(|c| c.0 == w))
        };
        // What comes with it, unless it is the same thing said again.
        let layer = (i != main && parts[i].with)
            .then(|| {
                ranks[i]
                    .first()
                    .filter(|r| r.0 >= 1.8 && !kin(r.1) && !drawn_already(i))
                    .map(|r| r.1)
            })
            .flatten();
        let to = layer.unwrap_or(base);
        for (u, s) in used[i].iter_mut().zip(score(entries[to], &stems[i]).1) {
            *u |= s;
        }
        if let Some(k) = layer
            && !order.contains(&k)
        {
            if order.len() > 3 {
                continue;
            }
            order.push(k);
        }
        // "over a blue sea" does not make it blue; "in blue" does.
        let bare = stems[i]
            .iter()
            .all(|w| COLORS.iter().any(|c| c.0.split('_').any(|c| stem(c) == *w)));
        if !parts[i].place || bare {
            // A word that names the effect (black in "black hole") is spent.
            let mut free = parts[i].words.clone();
            for (phrase, _) in entries[to].words.iter().filter(|w| w.0.len() > 1 && w.1 == MEANS) {
                if let Some(at) = stems[i].windows(phrase.len()).position(|w| w == phrase.as_slice()) {
                    free[at..at + phrase.len()].fill(String::new());
                }
            }
            // A light trail is not a slight one.
            if entries[to].words.iter().any(|w| w.0.iter().any(|w| w == "light")) {
                free.iter_mut().filter(|w| *w == "light").for_each(String::clear);
            }
            asked.entry(to).or_default().read(&free, &mut used[i], &mut out.understood);
        }
    }

    // Write it.
    let text_of = |k: usize| find(&entries[k].name).ok_or_else(|| format!("there is no effect '{}'", entries[k].name));
    let base_text = text_of(base)?;
    let read = |t: &str| parse_with(t, &find).map_err(|e| e.to_string());
    let shown = read(&base_text)?;
    let mut a = asked.remove(&base).unwrap_or_default();
    let mut lines = vec![format!("flare {} \"{}\"", out.name, text.replace('"', "'").replace('\n', " "))];
    let (wide, high) = extent(&shown);
    if let Some((metres, across)) = size {
        let now = if across { wide } else { high };
        a.scale = (metres / now.max(0.05)).clamp(0.03, 90.0) as f32;
        out.understood.push(format!("{metres} m {}", if across { "wide" } else { "high" }));
    }
    let usual = shown.seconds as f32 / a.pace;
    let mut stretch = String::new();
    match (shown.loops, long) {
        (true, None) => lines.push(format!("loop {}", short(usual))),
        (true, Some(s)) => {
            lines.push(format!("seconds {}", short(s as f32)));
            stretch = format!("-{}", short((s - shown.tail() / a.pace as f64).max(s * 0.6) as f32));
        }
        (false, Some(s)) => a.pace = (shown.seconds / s).clamp(0.05, 20.0) as f32,
        _ => {}
    }
    if let Some(s) = long {
        out.understood.push(format!("{s} seconds long"));
    }
    let own_colors = colors_of(&base_text);
    for (n, c) in if a.colors.is_empty() {
        own_colors
    } else {
        dye(&own_colors, &a.colors)
    } {
        lines.push(format!("color {n} {c}"));
    }
    for (i, &k) in order.iter().enumerate() {
        let e = entries[k];
        let mut l = format!("at 0{stretch} use {}", e.name);
        let mut ask = if i == 0 {
            std::mem::take(&mut a)
        } else {
            asked.remove(&k).unwrap_or_default()
        };
        if i > 0 {
            let t = text_of(k)?;
            let f = read(&t)?;
            if !f.loops {
                l = format!("at 0 use {}", e.name);
            }
            // Beside the effect it comes with: as large as that one.
            let (w, h) = extent(&f);
            let fit = ((wide * high.max(0.1)).sqrt() / (w * h.max(0.1)).sqrt().max(0.05)).clamp(0.2, 5.0) as f32;
            let first = a_scale(&lines);
            ask.scale *= fit * first;
            let above = e.name.starts_with("smoke") || e.name.starts_with("steam");
            if above && !entries[base].name.starts_with("smoke") {
                l += &format!(" pos=0,{},0", short(high as f32 * first * 0.7));
            }
            if ask.colors.is_empty() {
                l += " colors=own";
            } else {
                for (n, c) in dye(&colors_of(&t), &ask.colors) {
                    l += &format!(" {n}={c}");
                }
            }
        }
        for (n, v) in [("scale", ask.scale), ("count", ask.count), ("pace", ask.pace), ("fade", ask.fade)] {
            if (v - 1.0).abs() > 0.02 {
                l += &format!(" {n}={}", short(v.clamp(0.05, if n == "scale" { 90.0 } else { 20.0 })));
            }
        }
        if i == 0 && !without.is_empty() {
            l += &format!(" without={}", without.join(","));
        }
        if let Some(want) = look.filter(|l| *l != e.look) {
            l += if want == Look::Real { " look=real" } else { " look=drawn" };
        }
        out.understood
            .insert(i, format!("{}: {}", if i == 0 { "the effect" } else { "with it" }, e.name));
        lines.push(l);
    }
    out.source = lines.join("\n") + "\n";
    for (i, p) in parts.iter().enumerate() {
        let rest = p
            .words
            .iter()
            .zip(&used[i])
            .filter(|(w, u)| !**u && !QUIET.contains(&w.as_str()))
            .map(|(w, _)| w.clone());
        if p.not {
            out.ignored.extend(rest.map(|w| format!("without {w}")));
        } else {
            out.ignored.extend(rest);
        }
    }
    out.ignored.dedup();
    let made = read(&out.source).map_err(|e| format!("{e} in\n{}", out.source))?;
    out.glows = made.lines.iter().any(|l| l.kind == crate::Kind::Light);
    Ok(out)
}

/// What an effect draws, by the words of its lines.
fn read_kinds(text: &str) -> Vec<String> {
    let mut k: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("at "))
        .filter_map(|l| l.split_whitespace().nth(2).map(String::from))
        .collect();
    k.sort();
    k.dedup();
    k
}

/// The scale the first effect got.
fn a_scale(lines: &[String]) -> f32 {
    let of = |l: &String| l.split_whitespace().find_map(|w| w.strip_prefix("scale=")?.parse().ok());
    lines.iter().find_map(of).unwrap_or(1.0)
}
