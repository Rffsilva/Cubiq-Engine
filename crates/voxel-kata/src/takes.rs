//! Real recorded movements, found by words: the shelf `motion_design`
//! takes from. A pack is small: every number is stored as how far it is
//! from where the two before it were heading, through an adaptive coder.

use std::collections::HashMap;
use std::sync::OnceLock;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::body::{Body, Bone, numbers, turn};
use crate::motion::Motion;

/// One recording, or a stretch of one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Take {
    /// "cmu/144_06@8.0"
    pub id: String,
    /// What the people who recorded it called it, and what it was seen to be.
    pub words: String,
    /// What a judge that knows real videos sees in it: name, how sure (0-1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<(String, f32)>,
    /// Goes round without a jump.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub looped: bool,
    /// How much like real people it moves, 0-100 among recordings.
    #[serde(default)]
    pub real: f32,
    body: usize,
    fps: f64,
    frames: usize,
    at: usize,
    bytes: usize,
}

impl Take {
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.fps
    }
}

#[derive(Serialize, Deserialize)]
struct Shape {
    name: String,
    parent: Option<usize>,
    at: [f64; 3],
    tip: Option<[f64; 3]>,
}

#[derive(Serialize, Deserialize)]
struct Head {
    note: String,
    bodies: Vec<Vec<Shape>>,
    takes: Vec<Take>,
}

pub struct Pack {
    head: Head,
    data: Vec<u8>,
}

/// Steps the numbers are kept in: a fifth of a degree, two millimetres.
const DEG: f64 = 0.2;
const METRE: f64 = 0.002;

// ---- the coder: one adaptive chance per bit, 32-bit range ----

const HALF: u16 = 1 << 14;

struct Odds(Vec<[u16; 48]>);

impl Odds {
    fn new(kinds: usize) -> Self {
        Self(vec![[HALF; 48]; kinds])
    }
}

struct Put {
    lo: u32,
    hi: u32,
    out: Vec<u8>,
}

impl Put {
    fn new() -> Self {
        Self {
            lo: 0,
            hi: u32::MAX,
            out: Vec::new(),
        }
    }

    fn bit(&mut self, p: &mut u16, one: bool) {
        let mid = self.lo + ((u64::from(self.hi - self.lo) * u64::from(*p)) >> 15) as u32;
        if one {
            self.hi = mid;
            *p += (32767 - *p) >> 5;
        } else {
            self.lo = mid + 1;
            *p -= (*p - 1) >> 5;
        }
        while (self.lo ^ self.hi) >> 24 == 0 {
            self.out.push((self.hi >> 24) as u8);
            self.lo <<= 8;
            self.hi = (self.hi << 8) | 255;
        }
    }

    fn end(mut self) -> Vec<u8> {
        self.out.extend_from_slice(&self.hi.to_be_bytes()[..2]);
        self.out
    }
}

struct Get<'a> {
    lo: u32,
    hi: u32,
    x: u32,
    data: std::slice::Iter<'a, u8>,
}

impl<'a> Get<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut s = Self {
            lo: 0,
            hi: u32::MAX,
            x: 0,
            data: data.iter(),
        };
        for _ in 0..4 {
            s.more();
        }
        s
    }

    fn more(&mut self) {
        self.x = (self.x << 8) | u32::from(self.data.next().copied().unwrap_or(0));
    }

    fn bit(&mut self, p: &mut u16) -> bool {
        let mid = self.lo + ((u64::from(self.hi - self.lo) * u64::from(*p)) >> 15) as u32;
        let one = self.x <= mid;
        if one {
            self.hi = mid;
            *p += (32767 - *p) >> 5;
        } else {
            self.lo = mid + 1;
            *p -= (*p - 1) >> 5;
        }
        while (self.lo ^ self.hi) >> 24 == 0 {
            self.lo <<= 8;
            self.hi = (self.hi << 8) | 255;
            self.more();
        }
        one
    }
}

/// A whole number, small ones short: its length in ones, its bits, its sign.
fn number(mut bit: impl FnMut(&mut u16, Option<bool>) -> bool, o: &mut [u16; 48], v: Option<i32>) -> i32 {
    let size = v.map(|v| (32 - v.unsigned_abs().leading_zeros()) as usize);
    let mut n = 0;
    while n < 20 && bit(&mut o[n], size.map(|s| s > n)) {
        n += 1;
    }
    if n == 0 {
        return 0;
    }
    let mut a: u32 = 1;
    for k in (0..n - 1).rev() {
        let want = v.map(|v| v.unsigned_abs() >> k & 1 == 1);
        // The first bit under the top has its own chance, the rest are even.
        let one = if k + 2 == n {
            bit(&mut o[20 + n], want)
        } else {
            bit(&mut HALF.clone(), want)
        };
        a = a << 1 | u32::from(one);
    }
    if bit(&mut o[47], v.map(|v| v < 0)) { -(a as i32) } else { a as i32 }
}

fn press(m: &Motion) -> Vec<u8> {
    let bones = m.body.bones.len();
    let mut odds = Odds::new(3 + bones * 3);
    let mut put = Put::new();
    let mut last = vec![[0i32; 2]; 3 + bones * 3];
    for f in 0..m.frames() {
        let r = (m.root[f] / METRE).round();
        let mut now: Vec<i32> = vec![r.x as i32, r.y as i32, r.z as i32];
        for (b, q) in m.body.bones.iter().zip(m.turns_of(f)) {
            now.extend((numbers(&b.name, *q) / DEG).round().to_array().map(|v| v as i32));
        }
        for (c, v) in now.into_iter().enumerate() {
            let [a, b] = last[c];
            let guess = if f < 2 { b } else { 2 * b - a };
            let d = v - guess;
            number(
                |p, w| {
                    put.bit(p, w == Some(true));
                    w == Some(true)
                },
                &mut odds.0[c],
                Some(d),
            );
            last[c] = [b, v];
        }
    }
    put.end()
}

fn unpress(data: &[u8], body: &Body, frames: usize, fps: f64) -> Motion {
    let bones = body.bones.len();
    let mut odds = Odds::new(3 + bones * 3);
    let mut get = Get::new(data);
    let mut last = vec![[0i32; 2]; 3 + bones * 3];
    let (mut root, mut turns): (Vec<DVec3>, Vec<DQuat>) = (Vec::with_capacity(frames), Vec::with_capacity(frames * bones));
    for f in 0..frames {
        let mut now = [0.0; 3];
        for c in 0..3 + bones * 3 {
            let [a, b] = last[c];
            let guess = if f < 2 { b } else { 2 * b - a };
            let v = guess + number(|p, _| get.bit(p), &mut odds.0[c], None);
            last[c] = [b, v];
            now[c % 3] = f64::from(v);
            if c == 2 {
                root.push(DVec3::from(now) * METRE);
            } else if c % 3 == 2 {
                turns.push(turn(&body.bones[c / 3 - 1].name, DVec3::from(now) * DEG));
            }
        }
    }
    Motion {
        body: body.clone(),
        fps,
        root,
        turns,
        looped: false,
    }
}

/// What [`pack`] is given for one take.
pub struct New {
    pub id: String,
    pub words: String,
    pub seen: Vec<(String, f32)>,
    pub looped: bool,
    pub real: f32,
    pub motion: Motion,
}

/// Write a pack. `note` says where it is from and what its licence is.
pub fn pack(note: &str, takes: Vec<New>) -> Result<Vec<u8>, String> {
    let mut head = Head {
        note: note.into(),
        bodies: vec![],
        takes: vec![],
    };
    let mut bodies: Vec<Body> = vec![];
    let mut data = vec![];
    for t in takes {
        let m = t.motion;
        let body = bodies.iter().position(|b| *b == m.body).unwrap_or_else(|| {
            head.bodies.push(
                m.body
                    .bones
                    .iter()
                    .map(|b| Shape {
                        name: b.name.clone(),
                        parent: b.parent,
                        at: b.at.to_array(),
                        tip: b.tip.map(|t| t.to_array()),
                    })
                    .collect(),
            );
            bodies.push(m.body.clone());
            bodies.len() - 1
        });
        let bytes = press(&m);
        head.takes.push(Take {
            id: t.id,
            words: t.words,
            seen: t.seen,
            looped: t.looped,
            real: t.real,
            body,
            fps: m.fps,
            frames: m.frames(),
            at: data.len(),
            bytes: bytes.len(),
        });
        data.extend(bytes);
    }
    let text = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
    let mut out = b"KATA-TAKES 1\n".to_vec();
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text);
    out.extend(data);
    Ok(out)
}

/// A movement the words point to, and why.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Found {
    /// "cmu/..." is a real recording, "move/..." a written movement.
    pub id: String,
    pub words: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// How well it answers the words: 1 is all of them and nothing else.
    pub fits: f64,
    /// The asked words nothing in it answers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub misses: Vec<String>,
}

/// Words that ask for the same movement; the first stands for all.
const SAME: &[&[&str]] = &[
    &["run", "jog", "sprint", "dash"],
    &["walk", "stroll", "stride", "wander", "stepping"],
    &["jump", "leap", "bound", "hop"],
    &[
        "punch",
        "jab",
        "hook",
        "uppercut",
        "strike",
        "boxing",
        "boxer",
        "boxers",
        "combination",
    ],
    &["throw", "toss", "hurl", "pitch"],
    &["pick", "grab", "collect"],
    &["raise", "lift"],
    &["wave", "greet", "hello"],
    &["sneak", "creep", "stealth", "tiptoe", "prowl", "quiet", "quietly"],
    &["fall", "collapse", "slip"],
    &["spin", "twirl", "pirouette", "rotate", "pivot"],
    &["turn", "around"],
    &["drink", "sip", "chug"],
    &["eat", "chew"],
    &["sad", "depressed", "sorrow", "cry", "mope", "sob", "weep", "upset"],
    &["angry", "mad", "furious", "rage", "angrily", "argue", "tantrum"],
    &["happy", "joy", "cheerful", "celebrate", "cheer", "elated", "victory"],
    &["drunk", "stagger", "stumble", "wobble"],
    &["limp", "injured", "wounded", "hurt"],
    &["sword", "swordplay", "fence", "fencing", "blade", "swordfight"],
    &["soccer", "football"],
    &["putt", "putting"],
    &["handstand", "handstands"],
    &["flip", "somersault", "backflip"],
    &["climb", "ladder"],
    &["push", "shove"],
    &["wash", "clean", "wipe"],
    &["sit", "seat"],
    &["crouch", "duck", "squat"],
    &["scared", "afraid", "fear", "frightened"],
    &["old", "elderly"],
    &["child", "kid", "baby"],
    &["back", "backward", "backwards"],
    &["phone", "call", "dial", "telephone"],
    &["clap", "applaud", "applause"],
    &["chop", "axe"],
    &["dig", "shovel"],
    &["sweep", "broom"],
    &["dance", "dancer"],
    &["kick", "kicks"],
    &["lunge", "lunges"],
    &["laugh", "giggle"],
    &["shoot", "shot"],
    &["chase", "chasing"],
    &["drive", "driving", "steering"],
    &["repair", "fix", "mend"],
    &["bicycle", "bike", "cycling", "cyclist"],
    &["surf", "surfing"],
];

/// Two words that are one thing.
const PAIRS: &[(&str, &str, &str)] = &[
    ("front", "crawl", "freestyle"),
    ("fre", "styl", "freestyle"),
    ("breast", "strok", "breaststroke"),
    ("break", "strok", "breaststroke"),
    ("back", "strok", "backstroke"),
    ("fly", "strok", "butterfly"),
    ("hand", "stand", "handstand"),
    ("walk", "hands", "handstand"),
    ("push", "ups", "pushups"),
    ("sit", "ups", "situps"),
    ("pull", "ups", "pullups"),
    ("push", "up", "pushups"),
    ("sit", "up", "situps"),
    ("pull", "up", "pullups"),
    ("jump", "jack", "jumpingjack"),
    ("high", "fiv", "highfive"),
    ("tai", "chi", "taichi"),
    ("tabl", "tennis", "pingpong"),
    ("get", "up", "getup"),
    ("stand", "up", "getup"),
    ("ball", "cap", "cap"),
    ("break", "danc", "breakdance"),
    ("ic", "skat", "skate"),
    ("skat", "ic", "skate"),
    ("sword", "fight", "sword"),
    ("golf", "swing", "golfswing"),
    ("driv", "golf", "golfswing"),
];

/// Words that say nothing about the movement.
const EMPTY: &[&str] = &[
    "a",
    "an",
    "the",
    "of",
    "and",
    "to",
    "on",
    "in",
    "with",
    "at",
    "by",
    "for",
    "from",
    "his",
    "her",
    "their",
    "its",
    "is",
    "are",
    "someone",
    "somebody",
    "person",
    "man",
    "woman",
    "human",
    "character",
    "subject",
    "motion",
    "movement",
    "animation",
    "one",
    "it",
    "then",
    "while",
    "unknown",
    "doing",
    "does",
    "do",
    "like",
    "as",
    "style",
    "along",
    "after",
    "over",
    "across",
    "past",
    "through",
    "off",
    "out",
    "into",
    "onto",
    "something",
    "some",
    "again",
    "other",
    "each",
    "both",
    "under",
    "against",
    "between",
    "sequence",
    "normal",
    "various",
    "repeated",
    "opposite",
    "direction",
    "very",
    "plays",
    "play",
    "playing",
    "act",
    "acting",
    "moves",
    "move",
];

/// Words that say how or where, not what: they count for less.
const MANNER: &[&str] = &[
    "fast",
    "slow",
    "quick",
    "quickly",
    "slowly",
    "hard",
    "heavy",
    "big",
    "small",
    "little",
    "large",
    "deep",
    "far",
    "low",
    "high",
    "long",
    "short",
    "medium",
    "wide",
    "forward",
    "left",
    "right",
    "front",
    "up",
    "down",
    "back",
    "head",
    "hand",
    "hands",
    "foot",
    "feet",
    "leg",
    "legs",
    "arm",
    "arms",
    "body",
    "ground",
    "floor",
    "room",
    "air",
    "place",
    "spot",
    "wall",
    "water",
    "careful",
    "carefully",
    "wildly",
    "politely",
    "gently",
    "tired",
    "roll",
];

/// Verbs that say little without what they are done to: "making pizza"
/// asks for the pizza, and nothing that is only made answers it. As
/// [`shortest`] leaves them.
const LOOSE: &[&str] = &[
    "bring", "card", "chang", "cut", "get", "giv", "go", "hav", "hold", "ic", "keep", "mak", "open", "paper", "practic", "practis",
    "prepar", "put", "set", "start", "tak", "thing", "tim", "try", "us", "using", "work",
];

/// What is left of how well a movement fits when it is of the thing asked
/// for, but not of what is done to it.
const OTHER_DEED: f64 = 0.85;

/// Where the other names of a ready move start in what is said of it.
const ALSO: &str = " Also: ";

/// What being taken for the thing asked can add to how well it fits.
const TAKEN_FOR: f64 = 0.35;

/// What a judge that watched people in real films calls each movement of
/// this crate: every name it knows with its words, and per movement the
/// 30 likeliest names, the best first.
struct Named {
    names: Vec<Vec<String>>,
    of: HashMap<&'static str, Vec<u16>>,
}

fn named_by_judge() -> &'static Named {
    static NAMED: OnceLock<Named> = OnceLock::new();
    NAMED.get_or_init(|| {
        let mut lines = include_str!("named.tsv").lines();
        Named {
            names: lines.next().unwrap_or("").split('\t').map(terms).collect(),
            of: lines
                .filter_map(|l| l.split_once('\t'))
                .map(|(id, n)| (id, n.split(' ').filter_map(|x| x.parse().ok()).collect()))
                .collect(),
        }
    })
}

/// The words of a text, each as the word that stands for its kind.
pub fn terms(text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let mut out: Vec<String> = vec![];
    let mut before = String::new();
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        if w.is_empty() || EMPTY.contains(&w) || w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let short = shortest(w);
        if let Some(p) = PAIRS.iter().find(|p| p.0 == before && (p.1 == short || p.1 == w)) {
            out.pop();
            before = p.2.into();
            out.push(before.clone());
            continue;
        }
        before = short;
        out.push(kind(w));
    }
    let mut once: Vec<String> = vec![];
    for w in out {
        if !once.contains(&w) {
            once.push(w);
        }
    }
    // Who throws a punch throws nothing.
    if once.iter().any(|w| w == "punch") {
        once.retain(|w| w != "throw");
    }
    once
}

/// The words of a text without their endings, no word standing for another.
fn said(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !EMPTY.contains(w))
        .map(shortest)
        .collect()
}

/// A word without its ending: "clapping", "claps" and "clap" are one.
fn shortest(w: &str) -> String {
    // What is mixed in a bowl has nothing to do with a bat.
    // Nor staring with a star, or burping with a burpee.
    match w {
        "batter" => return w.into(),
        "stare" | "stares" | "staring" => return "stare".into(),
        "burp" | "burps" | "burping" => return "belch".into(),
        _ => {}
    }
    if let Some(s) = w.strip_suffix("ies") {
        return format!("{s}y");
    }
    let s = ["ing", "es", "s", "ed", "er"]
        .iter()
        .find_map(|e| w.strip_suffix(e).filter(|s| s.len() > 2 && !s.ends_with('s')))
        .unwrap_or(w);
    let b = s.as_bytes();
    let twice = s != w && b.len() > 3 && b[b.len() - 1] == b[b.len() - 2] && !matches!(b[b.len() - 1], b'l' | b's');
    s[..s.len() - usize::from(twice)].trim_end_matches('e').to_string()
}

fn kind(w: &str) -> String {
    let short = shortest(w);
    SAME.iter()
        .find(|g| g.contains(&w))
        .or_else(|| {
            SAME.iter()
                .find(|g| g.iter().any(|x| shortest(x) == short && !x.starts_with("box")))
        })
        .map_or(short, |g| shortest(g[0]))
}

impl Pack {
    pub fn open(bytes: &[u8]) -> Result<Self, String> {
        let rest = bytes.strip_prefix(b"KATA-TAKES 1\n").ok_or("not a pack of Kata takes")?;
        let (n, rest) = rest.split_at_checked(4).ok_or("the pack is cut short")?;
        let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
        let (text, data) = rest.split_at_checked(n).ok_or("the pack is cut short")?;
        let head: Head = serde_json::from_slice(text).map_err(|e| e.to_string())?;
        if head
            .takes
            .iter()
            .any(|t| t.body >= head.bodies.len() || t.at + t.bytes > data.len())
        {
            return Err("the pack is cut short".into());
        }
        Ok(Self { head, data: data.to_vec() })
    }

    /// Where the takes are from, and their licence.
    pub fn note(&self) -> &str {
        &self.head.note
    }

    /// Who recorded a take and what it may be used for: the line of the
    /// note that starts with the front of its id.
    pub fn source(&self, id: &str) -> &str {
        let of = |l: &&str| {
            l.split_once(':')
                .is_some_and(|(front, _)| !front.is_empty() && id.starts_with(front))
        };
        self.head.note.lines().find(of).unwrap_or(&self.head.note)
    }

    pub fn takes(&self) -> &[Take] {
        &self.head.takes
    }

    pub fn get(&self, id: &str) -> Option<&Take> {
        self.head.takes.iter().find(|t| t.id == id)
    }

    /// Whose skeleton the take moves.
    pub fn body(&self, t: &Take) -> Body {
        let bones = self.head.bodies[t.body]
            .iter()
            .map(|b| Bone {
                name: b.name.clone(),
                parent: b.parent,
                at: b.at.into(),
                tip: b.tip.map(DVec3::from),
            })
            .collect();
        Body {
            kind: "human".into(),
            bones,
            held: vec![],
        }
    }

    pub fn motion(&self, t: &Take) -> Motion {
        let body = self.body(t);
        let mut m = unpress(&self.data[t.at..t.at + t.bytes], &body, t.frames, t.fps);
        m.looped = t.looped;
        m
    }

    /// The takes the words ask for, the best first.
    pub fn find(&self, words: &str, limit: usize) -> Vec<Found> {
        self.find_with(words, &[], limit)
    }

    /// Also among movements known by name and what is said of them.
    pub fn find_with(&self, words: &str, named: &[(String, String)], limit: usize) -> Vec<Found> {
        let ask = terms(words);
        if ask.is_empty() {
            return vec![];
        }
        let has: Vec<Vec<(String, f64)>> = self
            .head
            .takes
            .iter()
            .map(|t| {
                let mut v: Vec<(String, f64)> = terms(&t.words).into_iter().map(|w| (w, 1.0)).collect();
                for (name, sure) in &t.seen {
                    for w in terms(name) {
                        let s = f64::from(*sure).sqrt().min(0.9);
                        match v.iter_mut().find(|x| x.0 == w) {
                            Some(x) => x.1 = x.1.max(s),
                            None => v.push((w, s)),
                        }
                    }
                }
                v
            })
            .chain(named.iter().map(|(n, d)| {
                let mut v: Vec<(String, f64)> = terms(n).into_iter().map(|w| (w, 1.0)).collect();
                let d = d.trim_end_matches("Written by hand");
                let (d, also) = d.split_once(ALSO).unwrap_or((d, ""));
                // What a saying starts with is what it is; the rest is detail.
                for (i, w) in terms(d).into_iter().enumerate() {
                    if !v.iter().any(|x| x.0 == w) {
                        v.push((w, if i < 4 { 0.8 } else { 0.4 }));
                    }
                }
                // Another name counts whole or hardly at all.
                for name in also.split(',').map(terms) {
                    let whole = name.iter().all(|w| ask.contains(w));
                    for w in name {
                        let sure = if whole { 0.95 } else { 0.3 };
                        match v.iter_mut().find(|x| x.0 == w) {
                            Some(x) => x.1 = x.1.max(sure),
                            None => v.push((w, sure)),
                        }
                    }
                }
                v
            }))
            .collect();
        let rare = |w: &str| {
            let n = has.iter().filter(|h| h.iter().any(|x| x.0 == w)).count();
            let r = ((has.len() + 1) as f64 / (n + 1) as f64).ln().max(0.3);
            if LOOSE.contains(&w) {
                0.5
            } else if MANNER.iter().any(|m| shortest(m) == w) {
                r * 0.3
            } else {
                r
            }
        };
        let ask: Vec<(String, f64)> = ask
            .into_iter()
            .map(|w| {
                let r = rare(&w);
                (w, r)
            })
            .collect();
        let all: f64 = ask.iter().map(|a| a.1).sum();
        // "Pushes a car": what is done comes first, and a car that is driven
        // answers it less than anything that is pushed.
        let done = ask
            .first()
            .filter(|a| ask.len() > 1 && a.1 > 1.0 && !LOOSE.contains(&a.0.as_str()))
            .map(|a| a.0.as_str());
        let done = done.filter(|w| has.iter().any(|h| h.iter().any(|x| x.0 == *w)));
        let own: Vec<String> = said(words).into_iter().filter(|w| ask.iter().any(|a| a.0 == kind(w))).collect();
        // The names of the judge that say the same as the words.
        let judge = named_by_judge();
        let alike: Vec<f64> = judge
            .names
            .iter()
            .map(|n| {
                let both: f64 = ask.iter().filter(|a| n.contains(&a.0)).map(|a| a.1).sum();
                if both == 0.0 {
                    return 0.0;
                }
                both / (all + n.iter().filter(|w| !ask.iter().any(|a| a.0 == **w)).map(|w| rare(w)).sum::<f64>())
            })
            .collect();
        let best = alike.iter().copied().fold(0.0, f64::max);
        let meant = |n: u16| best >= 0.4 && alike.get(usize::from(n)).is_some_and(|a| *a >= best * 0.9);
        let mut out: Vec<(f64, usize)> = has
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let got: f64 = ask.iter().map(|(w, r)| r * h.iter().find(|x| x.0 == *w).map_or(0.0, |x| x.1)).sum();
                (got > 0.0).then(|| {
                    // What was not asked for counts against it a little; a
                    // take that moves less like people, too.
                    let more = h.iter().filter(|x| x.1 >= 1.0 && !ask.iter().any(|a| a.0 == x.0)).count() as f64;
                    let real = self.head.takes.get(i).map_or(20.0, |t| f64::from(t.real));
                    // Drawn fights are for who asks for them.
                    let drawn = self.head.takes.get(i).is_none() && named[i - self.head.takes.len()].1.starts_with("Anime");
                    let drawn = if drawn && !words.to_lowercase().contains("anime") {
                        0.5
                    } else {
                        1.0
                    };
                    // "Walks a dog" is not "a dog walks".
                    let next = |a: &str, b: &str| h.windows(2).any(|w| w[0].0 == a && w[1].0 == b);
                    let order = if ask.windows(2).any(|w| next(&w[0].0, &w[1].0)) {
                        1.03
                    } else {
                        1.0
                    };
                    // Of two words for one thing, the one that was said.
                    let text = self
                        .head
                        .takes
                        .get(i)
                        .map_or_else(|| &named[i - self.head.takes.len()].1, |t| &t.words);
                    let has = said(text);
                    let same = own.iter().filter(|w| has.contains(w)).count() as f64 / own.len().max(1) as f64;
                    let order = order * (1.0 + 0.08 * same);
                    // Of movements that answer the words alike, the one
                    // that is taken for it by who only sees it move.
                    let place = match self.head.takes.get(i) {
                        Some(t) => judge.of.get(t.id.as_str()),
                        None => judge.of.get(format!("move/{}", named[i - self.head.takes.len()].0).as_str()),
                    }
                    .and_then(|n| n.iter().position(|n| meant(*n)));
                    let order = match done {
                        Some(w) if !h.iter().any(|x| x.0 == w) => order * OTHER_DEED,
                        _ => order,
                    };
                    let order = order * place.map_or(1.0, |p| 1.0 + TAKEN_FOR * (1.0 - (p / 3) as f64 / 10.0));
                    (got / all * drawn * order / (1.0 + 0.06 * more) * (0.9 + 0.1 * real / 100.0), i)
                })
            })
            .collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.truncate(limit);
        out.into_iter()
            .map(|(fits, i)| {
                let (id, words, seconds) = match self.head.takes.get(i) {
                    Some(t) => (t.id.clone(), t.words.clone(), Some((t.seconds() * 100.0).round() / 100.0)),
                    None => {
                        let (n, d) = &named[i - self.head.takes.len()];
                        (format!("move/{n}"), d.clone(), None)
                    }
                };
                Found {
                    id,
                    words,
                    seconds,
                    fits: (fits.min(1.0) * 100.0).round() / 100.0,
                    misses: ask
                        .iter()
                        .filter(|a| !has[i].iter().any(|x| x.0 == a.0))
                        .map(|a| a.0.clone())
                        .collect(),
                }
            })
            .collect()
    }
}

/// The takes that come with the language.
pub fn builtin() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| {
        Pack::open(include_bytes!("takes.bin")).unwrap_or(Pack {
            head: Head {
                note: String::new(),
                bodies: vec![],
                takes: vec![],
            },
            data: vec![],
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_gives_back_what_went_in() {
        let k = crate::parse(crate::moves::source("cartwheel").unwrap()).unwrap();
        let m = k.motion(30.0);
        let new = |id: &str, words: &str| New {
            id: id.into(),
            words: words.into(),
            seen: vec![],
            looped: false,
            real: 50.0,
            motion: m.clone(),
        };
        let bytes = pack("test", vec![new("a", "cartwheel"), new("b", "walks, then a cartwheel")]).unwrap();
        let p = Pack::open(&bytes).unwrap();
        assert!(bytes.len() < m.frames() * 2 * 60, "{} bytes for {} frames", bytes.len(), m.frames());
        for t in p.takes() {
            let n = p.motion(t);
            assert_eq!(n.frames(), m.frames());
            for f in 0..m.frames() {
                for (a, b) in m.placed(f).at.iter().zip(n.placed(f).at) {
                    assert!(a.distance(b) < 0.02, "{a} {b}");
                }
            }
        }
        let f = p.find("doing cartwheels", 5);
        assert_eq!(f[0].id, "a");
        assert!(p.find("swimming", 5).is_empty());
    }

    #[test]
    fn of_movements_that_fit_alike_the_one_taken_for_it_comes_first() {
        let judge = named_by_judge();
        assert!(judge.names.len() > 600 && judge.of.len() > 1900);
        assert!(
            judge
                .of
                .values()
                .all(|n| n.len() == 30 && n.iter().all(|i| usize::from(*i) < judge.names.len()))
        );
        // Written down as "basketball" both, but only one is seen dribbling
        // by who does not know what it was called.
        let place = |id: &str, name: &str| {
            let n = judge.names.iter().position(|n| *n == terms(name)).unwrap();
            judge.of[id].iter().position(|x| usize::from(*x) == n)
        };
        let first = &builtin().find("dribbles a basketball", 1)[0];
        assert!(place(&first.id, "dribbling basketball").is_some_and(|p| p < 20), "{first:?}");
    }

    #[test]
    fn a_wrong_movement_is_worse_than_none() {
        let named: Vec<(String, String)> = crate::moves::MOVES.iter().map(|m| (m.0.into(), m.1.into())).collect();
        let first = |w: &str| builtin().find_with(w, &named, 1).into_iter().next();
        for (words, want) in [
            ("pushing a car", "push"),
            ("playing the saxophone", "clarinet"),
            ("slicing an onion", "slice_food"),
            ("plays dodgeball", "chest_pass"),
            ("making a sandcastle", "build_sand"),
            ("skipping a stone", "skim_stone"),
        ] {
            let f = first(words).unwrap();
            assert!(f.fits >= 0.3 && (f.id.contains(want) || f.words.contains(want)), "{words}: {f:?}");
        }
        // Everything is made or used; that alone answers nothing.
        for words in ["making cheese", "using a stapler", "getting a tattoo", "opening a refrigerator"] {
            assert!(first(words).is_none_or(|f| f.fits < 0.3), "{words}: {:?}", first(words));
        }
    }

    #[test]
    fn plain_words_find_real_recordings() {
        let p = builtin();
        assert!(p.takes().len() > 1000 && p.note().contains("Carnegie Mellon"));
        for (words, want) in [
            ("climbs a ladder", "climb ladder"),
            ("tiptoes past", "tiptoe"),
            ("digs a hole with a shovel", "digging a hole"),
            ("claps and applauds", ""),
            ("throws a baseball", "baseball pitch"),
            ("walks like a zombie", "zombie walk"),
            ("wipes a window", "window"),
            ("yawns and stretches", "stretch and yawn"),
        ] {
            let f = p.find(words, 1);
            match f.first() {
                Some(f) => assert!(!want.is_empty() && f.words.contains(want), "{words}: {f:?}"),
                None => assert!(want.is_empty(), "nothing for {words}"),
            }
        }
        let t = p.get(&p.find("climbs a ladder", 1)[0].id).unwrap();
        let m = p.motion(t);
        assert!((m.length() - t.seconds()).abs() < 0.1 && m.body.height() > 1.6);
    }
}
