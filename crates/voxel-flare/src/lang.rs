//! The text form of effects and of sets.

use std::collections::BTreeMap;
use std::fmt;

/// The reference agents read (`flare_language`).
pub const LANGUAGE: &str = include_str!("LANGUAGE.md");

/// Most lines one effect may hold, those of effects it uses included.
pub const MAX_LINES: usize = 96;
/// Height of a body that does not say its own.
pub(crate) const HEIGHT: f32 = 1.75;
/// Most things one line may start.
const MAX_RATE: f32 = 400.0;
const MAX_COUNT: f32 = 400.0;

/// What is wrong, where, and what to write instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// Line, from 1 (0: the whole text).
    pub line: usize,
    pub message: String,
    pub hint: String,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: ", self.line)?;
        }
        f.write_str(&self.message)
    }
}

type Res<T> = Result<T, Fault>;

fn fault<T>(line: usize, message: impl Into<String>, hint: impl Into<String>) -> Res<T> {
    Err(Fault {
        line,
        message: message.into(),
        hint: hint.into(),
    })
}

/// A number, or a pair to draw one from for each thing (`2..5`). `body`
/// numbers (`1.5h`) are shares of the height of the body they are on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Num {
    pub lo: f32,
    pub hi: f32,
    pub body: bool,
}

impl Num {
    pub const fn new(v: f32) -> Self {
        Self { lo: v, hi: v, body: false }
    }

    pub fn pick(&self, roll: f32, height: f32) -> f32 {
        (self.lo + (self.hi - self.lo) * roll) * if self.body { height } else { 1.0 }
    }

    fn most(&self) -> f32 {
        self.lo.abs().max(self.hi.abs())
    }
}

/// How a value gets from one stop to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Even,
    /// Starts slowly.
    In,
    /// Starts at full speed and settles.
    Out,
    /// Slow, fast, slow.
    Both,
    /// Nearly there at once, then creeps.
    Snap,
    /// Shoots past and comes back.
    Pop,
    /// Stays, then jumps.
    Hold,
}

impl Ease {
    pub fn at(self, x: f32) -> f32 {
        let y = 1.0 - x;
        match self {
            Self::Even => x,
            Self::In => x * x * x,
            Self::Out => 1.0 - y * y * y,
            Self::Both => x * x * (3.0 - 2.0 * x),
            Self::Snap => 1.0 - y.powi(8),
            Self::Pop => 1.0 + 2.7 * (x - 1.0).powi(3) + 1.7 * (x - 1.0) * (x - 1.0),
            Self::Hold => {
                if x < 1.0 {
                    0.0
                } else {
                    1.0
                }
            }
        }
    }
}

/// A value over a life: stops at shares of it, `1>3>0:out`, `0@0>2@0.1>0`.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve<T> {
    pub stops: Vec<(f32, T)>,
    pub ease: Ease,
}

impl<T: Copy> Curve<T> {
    /// The stops around share `x` of the life and how far between them.
    pub fn around(&self, x: f32) -> (T, T, f32) {
        let s = &self.stops;
        let i = s.partition_point(|(t, _)| *t <= x);
        if i == 0 {
            return (s[0].1, s[0].1, 0.0);
        }
        if i == s.len() {
            return (s[i - 1].1, s[i - 1].1, 0.0);
        }
        let ((a, va), (b, vb)) = (s[i - 1], s[i]);
        (va, vb, self.ease.at(((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0)))
    }
}

pub type Value = Curve<Num>;

impl Curve<Num> {
    pub fn flat(v: f32) -> Self {
        Self {
            stops: vec![(0.0, Num::new(v))],
            ease: Ease::Even,
        }
    }

    pub fn line(v: &[f32]) -> Self {
        let n = (v.len() - 1).max(1) as f32;
        Self {
            stops: v.iter().enumerate().map(|(i, v)| (i as f32 / n, Num::new(*v))).collect(),
            ease: Ease::Even,
        }
    }

    pub fn at(&self, x: f32, roll: f32, height: f32) -> f32 {
        let (a, b, f) = self.around(x);
        let (a, b) = (a.pick(roll, height), b.pick(roll, height));
        a + (b - a) * f
    }

    pub fn most(&self) -> f32 {
        self.stops
            .iter()
            .map(|s| s.1.most() * if s.1.body { 1.75 } else { 1.0 })
            .fold(0.0, f32::max)
    }
}

/// A colour: one of the effect's own by name, or fixed. Linear, with opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// Index into [`Flare::colors`].
    Named(usize),
    Fixed([f32; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Glow,
    Disc,
    Ring,
    Star,
    Flame,
    Smoke,
    Spark,
    Slash,
    Trail,
    Beam,
    Bolt,
    Shard,
    Orb,
    Crack,
    Lines,
    Gleam,
    /// Water torn to foam and drops.
    Spray,
    Bubble,
    /// Falling water or hanging light.
    Curtain,
    /// Plates over a glow: lava, coals.
    Crust,
    /// A water surface.
    Pool,
    /// A whole body drawn from energy: afterimages, giant spirits.
    Figure,
    Light,
    Flash,
    Impact,
    Dim,
    /// A painted picture in place of the world, behind those it is about.
    Backdrop,
    Blur,
    Split,
    Focus,
    Shake,
}

pub const KINDS: &[(&str, Kind)] = &[
    ("glow", Kind::Glow),
    ("disc", Kind::Disc),
    ("ring", Kind::Ring),
    ("star", Kind::Star),
    ("flame", Kind::Flame),
    ("smoke", Kind::Smoke),
    ("spark", Kind::Spark),
    ("slash", Kind::Slash),
    ("trail", Kind::Trail),
    ("beam", Kind::Beam),
    ("bolt", Kind::Bolt),
    ("shard", Kind::Shard),
    ("orb", Kind::Orb),
    ("crack", Kind::Crack),
    ("lines", Kind::Lines),
    ("gleam", Kind::Gleam),
    ("spray", Kind::Spray),
    ("bubble", Kind::Bubble),
    ("curtain", Kind::Curtain),
    ("crust", Kind::Crust),
    ("pool", Kind::Pool),
    ("figure", Kind::Figure),
    ("light", Kind::Light),
    ("flash", Kind::Flash),
    ("impact", Kind::Impact),
    ("dim", Kind::Dim),
    ("backdrop", Kind::Backdrop),
    ("blur", Kind::Blur),
    ("split", Kind::Split),
    ("focus", Kind::Focus),
    ("shake", Kind::Shake),
];

impl Kind {
    pub fn word(self) -> &'static str {
        KINDS.iter().find(|k| k.1 == self).map_or("", |k| k.0)
    }

    /// Changes the whole picture instead of drawing something in it.
    pub fn is_screen(self) -> bool {
        matches!(
            self,
            Self::Flash | Self::Impact | Self::Dim | Self::Backdrop | Self::Blur | Self::Split | Self::Focus | Self::Shake
        )
    }
}

/// Which way a drawing faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Eye,
    /// Flat on the ground.
    Ground,
    /// Square across the direction, like a hoop something flies through.
    Dir,
    /// Stands along the direction and turns about it towards the eye.
    Stand,
}

/// A direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// Away from the middle it started around.
    Out,
    /// To the middle; without a speed it arrives as its life ends.
    In,
    Up,
    Down,
    /// The way the game said, else the way the body faces.
    Ahead,
    /// The way the place faces or travels.
    Forward,
    Back,
    /// Where the place looks: a head where its face does, a hand or a blade
    /// where it points.
    Front,
    /// To the target.
    Target,
    Any,
    /// Forward, up, right.
    Fixed([f32; 3]),
}

/// Where in the area things start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    Ball,
    /// Only on the skin of the ball.
    Shell,
    /// A flat disc on the ground.
    Floor,
    /// The rim of that disc.
    Rim,
    /// All over the body it is on.
    Body,
    /// Along the blade, hand or foot it is on.
    Blade,
}

/// What a backdrop shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// Wedges bursting from the place, drawn anew 12 times a second.
    Burst = 0,
    /// Speed lines racing the other way than `dir`.
    Lines = 1,
    /// Fire from below and sparks rising.
    Embers = 2,
    /// Broad strokes of a dry brush across `dir`'s line.
    Brush = 3,
    /// One flat colour.
    Plain = 4,
}

const PAINTS: &[(&str, Paint)] = &[
    ("burst", Paint::Burst),
    ("lines", Paint::Lines),
    ("embers", Paint::Embers),
    ("brush", Paint::Brush),
    ("plain", Paint::Plain),
];

/// What a change of the whole picture spares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Nothing,
    /// Bodies keep their colours while the rest dims.
    Body,
    /// Effects keep their colours in an impact frame.
    Effects,
}

/// One line of an effect.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Line of the text, from 1.
    pub at_line: usize,
    pub kind: Kind,
    /// Seconds after the start; `t1` ends a stretch.
    pub t0: f32,
    pub t1: f32,
    pub count: Num,
    /// Things a second over the stretch.
    pub rate: f32,
    /// Starts `count` again every so many seconds over the stretch.
    pub every: f32,
    pub life: Num,
    /// One thing (or `count` of them) that stays for its whole stretch.
    pub lasting: bool,
    /// The place it starts from, by name; empty: `here`.
    pub on: String,
    /// Follows that place while it lives (None: one still thing does, many or flying things do not).
    pub follow: Option<bool>,
    /// How much of the place's own movement it goes along with, 0 to 1.
    pub along: f32,
    /// Forward, up, right of it.
    pub pos: [Num; 3],
    /// Where that place has got to when the stretch (or the life of one
    /// lasting thing) ends.
    pub pos_to: Option<[Num; 3]>,
    pub area: Num,
    pub within: Within,
    /// Pushes it away from the eye, metres.
    pub behind: f32,
    pub dir: Way,
    pub spread: f32,
    pub speed: Option<Num>,
    pub drag: f32,
    /// Metres a second squared, up.
    pub rise: Num,
    /// Degrees a second round the place's up.
    pub orbit: Num,
    /// Stops at the height of the ground under where it began.
    pub lands: bool,
    pub size: Value,
    /// Length over breadth.
    pub stretch: Value,
    pub face: Face,
    /// Degrees; None: any.
    pub turn: Option<Num>,
    pub spin: Num,
    pub core: Option<Curve<Ink>>,
    pub color: Curve<Ink>,
    pub edge: Option<Curve<Ink>>,
    pub fade: Value,
    pub eaten: Value,
    pub rough: Value,
    pub width: Value,
    pub cells: f32,
    pub points: Num,
    pub twist: Value,
    pub outline: f32,
    pub soft: f32,
    pub add: f32,
    pub warp: Value,
    /// Drawings a second (0: as the effect says).
    pub boil: f32,
    /// How fast the inside moves.
    pub flow: f32,
    pub on_top: bool,
    /// Lifelike instead of drawn.
    pub real: bool,
    /// Beams and bolts: where they go; empty: along `dir`.
    pub to: String,
    /// Length of a beam or bolt without `to` (metres), or of a trail (seconds).
    pub long: Num,
    /// Beams: their far end is this many times as broad.
    pub open: f32,
    /// Beams, bolts, arcs: from which share to which share is drawn.
    pub from: Value,
    pub reach: Value,
    /// Slashes on nothing: degrees of the arc and its tilt from level.
    pub arc: Num,
    pub tilt: Num,
    /// How far a bolt strays, share of its length.
    pub jag: f32,
    /// Figures: seconds ago.
    pub ago: f32,
    /// Figures: what their limbs are made of.
    pub of: Kind,
    /// Backdrops: what is painted.
    pub paint: Paint,
    /// Screen lines, flashes, lights: how strongly.
    pub amount: Value,
    /// Metres beyond which the screen no longer notices.
    pub near: f32,
    pub ink: Ink,
    pub paper: Ink,
    /// Brightness where paper begins; below 0: the middle of the picture's own.
    pub cut: f32,
    /// Impact frames: the tone all bodies get (none: by their brightness).
    pub bodies: Option<Ink>,
    pub keep: Keep,
    pub hole: f32,
    pub seed: u32,
    /// Sizes and distances of an effect used by another one.
    pub scale: f32,
}

/// One effect.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Flare {
    pub name: String,
    pub about: String,
    /// Seconds the text describes. A looping effect repeats them.
    pub seconds: f64,
    pub loops: bool,
    /// Drawings a second: 0 smooth (every picture new), 24 as drawn films,
    /// 12 "on twos".
    pub drawn: f32,
    /// Named colours, linear.
    pub colors: Vec<(String, [f32; 4])>,
    pub lines: Vec<Line>,
}

impl Flare {
    /// Seconds from start until nothing shows; None while it loops until stopped.
    pub fn length(&self) -> Option<f64> {
        (!self.loops).then_some(self.seconds)
    }

    /// Whether it treats every body in the picture apart (an impact frame
    /// that keeps silhouettes, a dimming that spares them).
    pub fn sees_bodies(&self) -> bool {
        self.lines.iter().any(|l| l.bodies.is_some() || l.keep == Keep::Body)
    }

    /// Whether it may put something in the world's place.
    pub fn has_backdrop(&self) -> bool {
        self.lines.iter().any(|l| l.kind == Kind::Backdrop)
    }

    /// Longest any line goes on after it was last started.
    pub fn tail(&self) -> f64 {
        self.lines.iter().map(|l| l.life.hi as f64).fold(0.0, f64::max)
    }
}

/// sRGB hex to linear.
pub fn hex(s: &str) -> Option<[f32; 4]> {
    let s = s.strip_prefix('#')?;
    if !s.is_ascii() {
        return None;
    }
    let long: String = match s.len() {
        3 => s.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => s.into(),
        _ => return None,
    };
    let b = |i: usize| {
        long.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .map(|v| v as f32 / 255.0)
    };
    let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    Some([l(b(0)?), l(b(2)?), l(b(4)?), if long.len() == 8 { b(6)? } else { 1.0 }])
}

/// A colour that needs no naming.
fn plain(s: &str) -> Option<[f32; 4]> {
    match s {
        "white" => Some([1.0; 4]),
        "black" => Some([0.0, 0.0, 0.0, 1.0]),
        "clear" => Some([0.0; 4]),
        _ => hex(s),
    }
}

const KEYS: &[&str] = &[
    "count", "rate", "every", "life", "on", "follow", "pos", "area", "within", "behind", "dir", "spread", "speed", "drag", "rise", "orbit",
    "lands", "size", "stretch", "face", "turn", "spin", "core", "color", "edge", "fade", "eaten", "rough", "width", "cells", "points",
    "twist", "outline", "soft", "add", "warp", "boil", "flow", "top", "to", "long", "from", "reach", "arc", "tilt", "jag", "ago", "of",
    "amount", "near", "ink", "paper", "cut", "hole", "seed", "open", "bodies", "keep", "look",
];

/// The word of `list` most like `w`.
fn nearest<'a>(w: &str, list: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let dist = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut last = row[0];
            row[0] = i + 1;
            for j in 0..b.len() {
                let d = (last + usize::from(ca != b[j])).min(row[j] + 1).min(row[j + 1] + 1);
                last = row[j + 1];
                row[j + 1] = d;
            }
        }
        row[b.len()]
    };
    list.map(|k| (dist(w, k), k)).min().filter(|(d, _)| *d <= 2).map(|x| x.1)
}

struct Ctx<'a> {
    n: usize,
    colors: &'a [(String, [f32; 4])],
}

impl Ctx<'_> {
    fn num(&self, key: &str, s: &str, lo: f32, hi: f32) -> Res<Num> {
        let one = |s: &str| -> Option<(f32, bool)> {
            let (t, h) = s.strip_suffix('h').map_or((s, false), |t| (t, true));
            t.parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| (v, h))
        };
        let (a, b) = s.split_once("..").unwrap_or((s, s));
        let (Some((a, ha)), Some((b, hb))) = (one(a), one(b)) else {
            return fault(
                self.n,
                format!("{key}: '{s}' is not a number"),
                "write 1.5, a pair to draw from 1..3, or 0.5h for half the body's height",
            );
        };
        for v in [a, b] {
            if !(lo..=hi).contains(&v) {
                return fault(self.n, format!("{key}: {v} is out of range"), format!("use {lo} to {hi}"));
            }
        }
        Ok(Num {
            lo: a.min(b),
            hi: a.max(b),
            body: ha || hb,
        })
    }

    fn real(&self, key: &str, s: &str, lo: f32, hi: f32) -> Res<f32> {
        Ok(self.num(key, s, lo, hi)?.lo)
    }

    fn curve<T>(&self, key: &str, s: &str, one: impl Fn(&str) -> Res<T>) -> Res<Curve<T>> {
        let (body, ease) = match s.rsplit_once(':') {
            None => (s, Ease::Even),
            Some((b, e)) => (
                b,
                match e {
                    "even" => Ease::Even,
                    "in" => Ease::In,
                    "out" => Ease::Out,
                    "both" => Ease::Both,
                    "snap" => Ease::Snap,
                    "pop" => Ease::Pop,
                    "hold" => Ease::Hold,
                    _ => {
                        return fault(self.n, format!("{key}: no easing '{e}'"), "in, out, both, snap, pop, hold or even");
                    }
                },
            ),
        };
        let parts: Vec<&str> = body.split('>').collect();
        let mut at: Vec<Option<f32>> = Vec::new();
        let mut vals = Vec::new();
        for p in &parts {
            let (v, t) = p.split_once('@').map_or((*p, None), |(v, t)| (v, Some(t)));
            vals.push(one(v)?);
            at.push(match t {
                None => None,
                Some(t) => Some(self.real(&format!("{key}@"), t, 0.0, 1.0)?),
            });
        }
        // Stops without a time spread evenly between those that have one.
        let last = at.len() - 1;
        at[0].get_or_insert(0.0);
        if last > 0 {
            at[last].get_or_insert(1.0);
        }
        let mut i = 0;
        while i < last {
            let j = (i + 1..=last).find(|j| at[*j].is_some()).unwrap_or(last);
            let (a, b) = (at[i].unwrap_or(0.0), at[j].unwrap_or(1.0));
            if b < a {
                return fault(
                    self.n,
                    format!("{key}: the shares after @ go backwards"),
                    "0@0>3@0.2>0@1: they only grow",
                );
            }
            for (k, t) in at.iter_mut().enumerate().take(j).skip(i + 1) {
                *t = Some(a + (b - a) * (k - i) as f32 / (j - i) as f32);
            }
            i = j;
        }
        Ok(Curve {
            stops: at.into_iter().map(|t| t.unwrap_or(0.0)).zip(vals).collect(),
            ease,
        })
    }

    fn value(&self, key: &str, s: &str, lo: f32, hi: f32) -> Res<Value> {
        self.curve(key, s, |v| self.num(key, v, lo, hi))
    }

    fn ink(&self, key: &str, s: &str) -> Res<Ink> {
        if s.starts_with('#') {
            return match hex(s) {
                Some(c) => Ok(Ink::Fixed(c)),
                None => fault(
                    self.n,
                    format!("{key}: '{s}' is not a colour"),
                    "#rrggbb, or #rrggbbaa with opacity",
                ),
            };
        }
        if let Some(i) = self.colors.iter().position(|c| c.0 == s) {
            return Ok(Ink::Named(i));
        }
        plain(s).map(Ink::Fixed).map_or_else(
            || {
                fault(
                    self.n,
                    format!("{key}: there is no colour '{s}'"),
                    format!("name it first with `color {s} #rrggbb`, or write #rrggbb here"),
                )
            },
            Ok,
        )
    }

    fn inks(&self, key: &str, s: &str) -> Res<Curve<Ink>> {
        self.curve(key, s, |v| self.ink(key, v))
    }
}

/// What a line means before its settings: each kind looks right with none.
fn usual(kind: Kind, n: usize, main: Ink) -> Line {
    let v = Curve::<Num>::flat;
    let mut l = Line {
        at_line: n,
        kind,
        t0: 0.0,
        t1: 0.0,
        count: Num::new(1.0),
        rate: 0.0,
        every: 0.0,
        lasting: false,
        life: Num::new(0.4),
        on: String::new(),
        follow: None,
        along: 1.0,
        pos: [Num::new(0.0); 3],
        pos_to: None,
        area: Num::new(0.0),
        within: Within::Ball,
        behind: 0.0,
        dir: Way::Forward,
        spread: 0.0,
        speed: None,
        drag: 0.0,
        rise: Num::new(0.0),
        orbit: Num::new(0.0),
        lands: false,
        size: v(1.0),
        stretch: v(1.0),
        face: Face::Eye,
        turn: Some(Num::new(0.0)),
        spin: Num::new(0.0),
        core: None,
        color: Curve {
            stops: vec![(0.0, main)],
            ease: Ease::Even,
        },
        edge: None,
        fade: v(1.0),
        eaten: Curve::line(&[0.0, 0.0, 1.0]),
        rough: v(0.0),
        width: v(0.0),
        cells: 0.0,
        points: Num::new(0.0),
        twist: v(0.0),
        outline: 0.0,
        soft: 0.0,
        add: 0.0,
        warp: v(0.0),
        boil: 0.0,
        flow: 1.0,
        on_top: false,
        real: false,
        to: String::new(),
        long: Num::new(8.0),
        open: 1.0,
        from: v(0.0),
        reach: v(1.0),
        arc: Num::new(0.0),
        tilt: Num::new(0.0),
        jag: 0.12,
        ago: 0.0,
        of: Kind::Beam,
        paint: Paint::Burst,
        amount: v(1.0),
        near: 40.0,
        ink: Ink::Fixed([0.0, 0.0, 0.0, 1.0]),
        paper: Ink::Fixed([1.0; 4]),
        cut: -1.0,
        bodies: None,
        keep: Keep::Nothing,
        hole: 0.35,
        seed: 0,
        scale: 1.0,
    };
    match kind {
        Kind::Glow => {
            l.size = v(1.5);
            l.add = 1.0;
            l.eaten = v(0.0);
            l.fade = Curve::line(&[1.0, 0.7, 0.0]);
        }
        Kind::Disc => l.rough = v(0.2),
        Kind::Ring => {
            l.size = Curve {
                ease: Ease::Out,
                ..Curve::line(&[0.3, 4.0])
            };
            l.width = Curve::line(&[0.5, 0.12]);
        }
        Kind::Star => {
            l.life = Num::new(0.16);
            l.size = Curve {
                ease: Ease::Out,
                ..Curve::line(&[1.2, 2.2])
            };
            l.turn = None;
            l.behind = -0.3;
        }
        Kind::Flame => {
            l.face = Face::Stand;
            l.dir = Way::Up;
            l.stretch = v(1.5);
            l.rough = v(0.4);
        }
        Kind::Smoke => {
            l.life = Num {
                lo: 0.6,
                hi: 1.0,
                body: false,
            };
            l.size = Curve {
                ease: Ease::Out,
                ..Curve::line(&[0.4, 1.2])
            };
            l.dir = Way::Out;
            l.drag = 4.0;
            l.outline = 0.03;
            l.color.stops[0].1 = Ink::Fixed([0.62, 0.56, 0.47, 1.0]);
            l.turn = Some(Num {
                lo: -25.0,
                hi: 25.0,
                body: false,
            });
        }
        Kind::Spark => {
            l.count = Num::new(12.0);
            l.dir = Way::Out;
            l.size = Curve::line(&[0.07, 0.03]);
            l.stretch = Curve::line(&[12.0, 4.0]);
            l.speed = Some(Num {
                lo: 5.0,
                hi: 11.0,
                body: false,
            });
            l.drag = 4.0;
            l.eaten = v(0.0);
        }
        Kind::Spray => {
            l.face = Face::Stand;
            l.dir = Way::Up;
            l.life = Num::new(0.7);
            l.eaten = Curve::line(&[0.0, 0.2, 1.0]);
            l.color.stops[0].1 = Ink::Fixed([0.42, 0.52, 0.58, 0.9]);
        }
        Kind::Curtain => {
            l.face = Face::Stand;
            l.dir = Way::Up;
            l.life = Num::new(2.0);
            l.size = v(2.0);
            l.stretch = v(2.0);
            l.rough = v(0.4);
            l.fade = Curve::line(&[0.0, 1.0, 1.0, 0.0]);
            l.eaten = v(0.0);
        }
        Kind::Crust | Kind::Pool => {
            l.face = Face::Ground;
            l.life = Num::new(3.0);
            l.size = v(3.0);
            l.rough = v(0.4);
            l.eaten = v(0.0);
            l.fade = Curve::line(&[1.0, 1.0, 0.0]);
        }
        Kind::Bubble => {
            l.life = Num::new(3.0);
            l.size = v(0.12);
            l.eaten = v(0.0);
        }
        Kind::Slash | Kind::Trail => {
            l.life = Num::new(0.16);
            l.long = Num::new(0.2);
            l.size = v(0.25);
        }
        Kind::Beam => {
            l.face = Face::Dir;
            l.life = Num::new(1.0);
            l.size = Curve {
                stops: vec![
                    (0.0, Num::new(0.4)),
                    (0.08, Num::new(1.2)),
                    (0.8, Num::new(1.0)),
                    (1.0, Num::new(0.0)),
                ],
                ease: Ease::Out,
            };
            l.reach = Curve {
                stops: vec![(0.0, Num::new(0.0)), (0.15, Num::new(1.0))],
                ease: Ease::Even,
            };
            l.eaten = v(0.0);
            l.rough = v(0.3);
        }
        Kind::Bolt => {
            l.life = Num::new(0.2);
            l.size = v(0.35);
            l.long = Num::new(1.5);
            l.dir = Way::Any;
            l.rough = v(0.6);
            l.points = Num::new(2.0);
            l.eaten = Curve::line(&[0.0, 0.1, 0.6]);
        }
        Kind::Shard => {
            l.count = Num::new(10.0);
            l.color.stops[0].1 = Ink::Fixed([0.25, 0.21, 0.17, 1.0]);
            l.dir = Way::Up;
            l.spread = 70.0;
            l.speed = Some(Num {
                lo: 3.0,
                hi: 8.0,
                body: false,
            });
            l.rise = Num::new(-14.0);
            l.life = Num {
                lo: 0.5,
                hi: 1.0,
                body: false,
            };
            l.size = Curve {
                stops: vec![(
                    0.0,
                    Num {
                        lo: 0.08,
                        hi: 0.3,
                        body: false,
                    },
                )],
                ease: Ease::Even,
            };
            l.turn = None;
            l.spin = Num {
                lo: -500.0,
                hi: 500.0,
                body: false,
            };
        }
        Kind::Orb => {
            l.life = Num::new(1.0);
            l.eaten = v(0.0);
            l.rough = v(0.2);
        }
        Kind::Crack => {
            l.face = Face::Ground;
            l.life = Num::new(2.0);
            l.size = Curve {
                stops: vec![(0.0, Num::new(0.5)), (0.08, Num::new(3.0))],
                ease: Ease::Out,
            };
            l.eaten = v(0.0);
            l.fade = Curve::line(&[1.0, 1.0, 1.0, 0.0]);
            l.turn = None;
        }
        Kind::Lines => {
            l.size = v(5.0);
            l.boil = 12.0;
            l.eaten = v(0.0);
        }
        Kind::Gleam => {
            l.life = Num::new(0.25);
            l.size = Curve::line(&[0.0, 1.6, 0.0]);
            l.stretch = v(1.0);
            l.eaten = v(0.0);
            l.turn = Some(Num::new(20.0));
        }
        Kind::Figure => {
            l.life = Num::new(0.3);
            l.size = v(1.0);
            l.fade = Curve::line(&[0.7, 0.0]);
            l.eaten = v(0.0);
        }
        Kind::Light => {
            l.size = v(8.0);
            l.amount = Curve::line(&[1.0, 0.0]);
        }
        Kind::Flash => {
            l.life = Num::new(0.12);
            l.amount = Curve::line(&[0.8, 0.0]);
            l.color.stops[0].1 = Ink::Fixed([1.0; 4]);
        }
        Kind::Impact => {
            l.life = Num::new(0.084);
        }
        Kind::Dim => {
            l.life = Num::new(1.0);
            l.amount = Curve::line(&[0.0, 0.7, 0.7, 0.0]);
        }
        Kind::Backdrop => {
            l.life = Num::new(0.5);
            l.eaten = v(0.0);
            l.dir = Way::Ahead;
            // As the picture needs it: bursts are drawn anew, the rest moves.
            l.boil = -1.0;
        }
        Kind::Blur => {
            l.life = Num::new(0.25);
            l.amount = Curve::line(&[0.12, 0.0]);
        }
        Kind::Split => {
            l.life = Num::new(0.2);
            l.amount = Curve::line(&[0.012, 0.0]);
        }
        Kind::Focus => {
            l.life = Num::new(0.4);
            l.color.stops[0].1 = Ink::Fixed([1.0; 4]);
            l.boil = 12.0;
        }
        Kind::Shake => {
            l.amount = Curve {
                ease: Ease::Out,
                ..Curve::line(&[0.02, 0.0])
            };
        }
    }
    l
}

/// Words of a line; "quoted words" stay together.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut c = s.chars().peekable();
    while let Some(ch) = c.next() {
        match ch {
            '"' => quoted = !quoted,
            '/' if !quoted && c.peek() == Some(&'/') => break,
            ch if ch.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            ch => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The text of a ready effect.
fn ready(name: &str) -> Option<String> {
    crate::BUILTIN.iter().find(|b| b.0 == name).map(|b| b.1.to_string())
}

/// Reads an effect; `use` finds ready effects.
pub fn parse(text: &str) -> Res<Flare> {
    parse_with(text, &ready)
}

/// Reads an effect; `find` gives the text of effects it uses.
pub fn parse_with(text: &str, find: &dyn Fn(&str) -> Option<String>) -> Res<Flare> {
    parse_deep(text, find, 0)
}

fn parse_deep(text: &str, find: &dyn Fn(&str) -> Option<String>, depth: usize) -> Res<Flare> {
    let mut f = Flare {
        drawn: 0.0,
        ..Default::default()
    };
    let mut seconds = None;
    let mut real = false;
    // Colours first, so that a line may use one named below it.
    for (i, raw) in text.lines().enumerate() {
        let w = words(raw);
        if w.first().map(String::as_str) != Some("color") {
            continue;
        }
        match (w.get(1), w.get(2).and_then(|c| plain(c)), w.len()) {
            (Some(name), Some(c), 3) => {
                if f.colors.iter().any(|x| &x.0 == name) {
                    return fault(i + 1, format!("the colour '{name}' is named twice"), "keep one of them");
                }
                f.colors.push((name.clone(), c));
            }
            _ => return fault(i + 1, "a colour needs a name and a value", "color main #3aa0ff"),
        }
    }
    let own = f.colors.len();
    // The length too: a looping effect used in this one fills it.
    let round = text.lines().map(words).find_map(|w| match (w.first()?.as_str(), w.get(1)) {
        ("loop" | "seconds", Some(s)) => s.parse::<f32>().ok().filter(|s| *s > 0.0),
        _ => None,
    });
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let w = words(raw);
        let Some(first) = w.first() else { continue };
        let ctx = Ctx {
            n,
            colors: &f.colors[..own],
        };
        match first.as_str() {
            "color" => {}
            "flare" => {
                let Some(name) = w.get(1) else {
                    return fault(n, "flare needs a name", "flare heavy_hit \"a heavy punch lands\"");
                };
                f.name = name.clone();
                f.about = w.get(2..).unwrap_or_default().join(" ");
            }
            "seconds" | "loop" => {
                let s = w.get(1).map(|s| ctx.real(first, s, 0.02, 60.0)).transpose()?;
                let Some(s) = s else {
                    return fault(n, format!("{first} needs a number"), format!("{first} 1.2"));
                };
                f.loops = first == "loop";
                seconds = Some(s as f64);
            }
            "look" => real = look(n, w.get(1).map_or("", String::as_str))?,
            "drawn" => {
                f.drawn = match w.get(1).map(String::as_str) {
                    Some("smooth") => 0.0,
                    Some(s) => ctx.real("drawn", s, 2.0, 60.0)?,
                    None => return fault(n, "drawn needs a number", "drawn 24, drawn 12 (on twos) or drawn smooth"),
                }
            }
            "at" => {
                let line = read_line(&ctx, &w)?;
                match line {
                    Read::Line(l) => f.lines.push(*l),
                    Read::Use(u) => {
                        if depth >= 4 {
                            return fault(n, "effects use each other too deeply", "at most 4 inside each other");
                        }
                        let name = &u.name;
                        let Some(text) = find(name) else {
                            return fault(n, format!("there is no effect '{name}' to use"), "flare_list shows them");
                        };
                        let inner = parse_deep(&text, find, depth + 1).map_err(|e| Fault {
                            line: n,
                            message: format!("in '{name}', {e}"),
                            hint: e.hint,
                        })?;
                        // Its colours: those named on the line, else ours of
                        // the same name, else its own.
                        if let Some((c, _)) = u.colors.iter().find(|c| !inner.colors.iter().any(|i| i.0 == c.0)) {
                            let have: Vec<&str> = inner.colors.iter().map(|c| c.0.as_str()).collect();
                            return fault(
                                n,
                                format!("'{name}' has no colour '{c}'"),
                                if have.is_empty() {
                                    "it names none".into()
                                } else {
                                    format!("its colours: {}", have.join(", "))
                                },
                            );
                        }
                        let map: Vec<usize> = inner
                            .colors
                            .iter()
                            .map(|c| {
                                let given = u.colors.iter().find(|g| g.0 == c.0).map(|g| g.1);
                                let ours = f.colors[..own].iter().position(|o| o.0 == c.0);
                                match (given, ours) {
                                    (None, Some(i)) if !u.own_colors => i,
                                    _ => {
                                        f.colors.push((format!("{name}.{}", c.0), given.unwrap_or(c.1)));
                                        f.colors.len() - 1
                                    }
                                }
                            })
                            .collect();
                        // A loop goes on for the stretch, or as long as this effect.
                        let long = match u.stretch {
                            Some(s) => Some(s),
                            None => round.filter(|_| inner.loops),
                        };
                        let widen = long.map_or(1.0 / u.pace, |s| s / inner.seconds as f32);
                        for mut l in inner.lines.into_iter().filter(|l| !u.without.contains(&l.kind)) {
                            u.fit(&mut l, widen);
                            l.at_line = n;
                            recolor(&mut l, &map);
                            f.lines.push(l);
                        }
                    }
                }
            }
            other => {
                let hint = nearest(other, ["flare", "color", "seconds", "loop", "drawn", "look", "at"].into_iter()).map_or(
                    "a line starts with flare, color, seconds, loop, drawn, look or at".to_string(),
                    |k| format!("did you mean '{k}'?"),
                );
                let hint = if KINDS.iter().any(|k| k.0 == other) {
                    format!("say when: `at 0 {other} ...`")
                } else {
                    hint
                };
                return fault(n, format!("'{other}' does not start a line"), hint);
            }
        }
        if f.lines.len() > MAX_LINES {
            return fault(
                n,
                format!("more than {MAX_LINES} lines"),
                "raise count= instead of repeating a line",
            );
        }
    }
    if f.lines.is_empty() {
        return fault(
            0,
            "the effect shows nothing",
            "add a line such as `at 0 star size=1>2 color=#ffcc33`",
        );
    }
    if real {
        f.lines.iter_mut().for_each(|l| l.real = true);
    }
    let end = f.lines.iter().map(|l| (l.t1 + l.life.hi) as f64).fold(0.0, f64::max);
    if f.loops {
        for l in &f.lines {
            if l.t0 as f64 > seconds.unwrap_or(1.0) {
                return fault(l.at_line, "starts after the loop is over", "make the loop longer or start sooner");
            }
        }
    }
    f.seconds = seconds.unwrap_or(end);
    Ok(f)
}

/// Whether a look is the lifelike one.
fn look(n: usize, word: &str) -> Res<bool> {
    match word {
        "real" => Ok(true),
        "drawn" => Ok(false),
        _ => fault(n, format!("there is no look '{word}'"), "look real or look drawn"),
    }
}

fn recolor(l: &mut Line, map: &[usize]) {
    let fix = |i: &mut Ink| {
        if let Ink::Named(n) = i {
            *n = map.get(*n).copied().unwrap_or(0);
        }
    };
    for c in [Some(&mut l.color), l.core.as_mut(), l.edge.as_mut()].into_iter().flatten() {
        c.stops.iter_mut().for_each(|s| fix(&mut s.1));
    }
    fix(&mut l.ink);
    fix(&mut l.paper);
    if let Some(b) = &mut l.bodies {
        fix(b);
    }
}

enum Read {
    Line(Box<Line>),
    Use(Box<Use>),
}

/// Another effect inside this one, and how it differs there.
struct Use {
    name: String,
    t0: f32,
    /// Seconds a loop is kept going.
    stretch: Option<f32>,
    scale: f32,
    /// Times as many things.
    count: f32,
    /// Times as fast.
    pace: f32,
    fade: f32,
    real: Option<bool>,
    on: String,
    pos: [f32; 3],
    colors: Vec<(String, [f32; 4])>,
    /// Kinds of its lines left out.
    without: Vec<Kind>,
    /// Its colours stay its own.
    own_colors: bool,
}

impl Use {
    /// Changes one of its lines; `widen` stretches its times.
    fn fit(&self, l: &mut Line, widen: f32) {
        let times = |n: &mut Num, by: f32| (n.lo, n.hi) = (n.lo * by, n.hi * by);
        l.t0 = l.t0 * widen + self.t0;
        l.t1 = l.t1 * widen + self.t0;
        // Its places are measured in its own size.
        let moved = |p: &mut [Num; 3]| {
            for (p, by) in p.iter_mut().zip(self.pos) {
                let by = by / (self.scale * l.scale);
                let by = if p.body { by / HEIGHT } else { by };
                (p.lo, p.hi) = (p.lo + by, p.hi + by);
            }
        };
        if self.pos != [0.0; 3] {
            moved(&mut l.pos);
            if let Some(p) = &mut l.pos_to {
                moved(p);
            }
        }
        if l.on.is_empty() || l.on == "here" {
            l.on.clone_from(&self.on);
        }
        l.scale *= self.scale;
        if let Some(real) = self.real {
            l.real = real;
        }
        if self.count != 1.0 && !l.kind.is_screen() && l.kind != Kind::Light {
            l.rate = (l.rate * self.count).min(MAX_RATE);
            // A single thing is the effect's middle: it stays one.
            if l.rate == 0.0 && l.count.hi > 1.0 {
                times(&mut l.count, self.count);
                l.count.lo = l.count.lo.clamp(1.0, MAX_COUNT);
                l.count.hi = l.count.hi.clamp(1.0, MAX_COUNT);
            }
        }
        times(&mut l.life, if l.lasting { widen } else { 1.0 / self.pace });
        if self.pace != 1.0 {
            let p = self.pace;
            if let Some(s) = &mut l.speed {
                times(s, p);
            }
            times(&mut l.rise, p * p);
            times(&mut l.orbit, p);
            times(&mut l.spin, p);
            l.drag *= p;
            l.flow *= p;
            l.every /= p;
            l.rate = (l.rate * p).min(MAX_RATE);
        }
        for s in &mut l.fade.stops {
            times(&mut s.1, self.fade);
        }
    }
}

fn read_line(c: &Ctx, w: &[String]) -> Res<Read> {
    let n = c.n;
    let (Some(when), Some(kind)) = (w.get(1), w.get(2)) else {
        return fault(
            n,
            "at needs a time and what to draw",
            "at 0.1 star size=1>2, or at 0-0.6 spark rate=40",
        );
    };
    let (a, b) = when.split_once('-').map_or((when.as_str(), None), |(a, b)| (a, Some(b)));
    let t0 = c.real("at", a, 0.0, 60.0)?;
    let t1 = match b {
        None => t0,
        Some(b) => c.real("at", b, 0.0, 60.0)?,
    };
    if t1 < t0 {
        return fault(n, "the stretch ends before it starts", "at 0.2-0.6");
    }
    if kind == "use" {
        let Some(name) = w.get(3) else {
            return fault(n, "use needs the name of an effect", "at 0.2 use dust_ring scale=1.5");
        };
        let mut u = Use {
            name: name.clone(),
            t0,
            stretch: (t1 > t0).then_some(t1 - t0),
            scale: 1.0,
            count: 1.0,
            pace: 1.0,
            fade: 1.0,
            real: None,
            on: String::new(),
            pos: [0.0; 3],
            colors: Vec::new(),
            without: Vec::new(),
            own_colors: false,
        };
        for o in &w[4..] {
            match o.split_once('=') {
                Some(("scale", v)) => u.scale = c.real("scale", v, 0.02, 100.0)?,
                Some(("count", v)) => u.count = c.real("count", v, 0.05, 20.0)?,
                Some(("pace", v)) => u.pace = c.real("pace", v, 0.05, 20.0)?,
                Some(("fade", v)) => u.fade = c.real("fade", v, 0.0, 1.0)?,
                Some(("look", v)) => u.real = Some(look(n, v)?),
                Some(("on", v)) => u.on = v.into(),
                Some(("without", v)) => {
                    for w in v.split(',') {
                        match KINDS.iter().find(|k| k.0 == w) {
                            Some(k) => u.without.push(k.1),
                            None => return fault(n, format!("there is no '{w}' to leave out"), "without=smoke,spark"),
                        }
                    }
                }
                Some(("colors", "own")) => u.own_colors = true,
                Some(("pos", v)) => {
                    let p: Vec<f32> = v
                        .split(',')
                        .filter_map(|s| s.parse().ok())
                        .filter(|v: &f32| v.is_finite())
                        .collect();
                    u.pos = match p[..] {
                        [a, b, c] => [a, b, c],
                        _ => return fault(n, "pos needs three numbers", "pos=forward,up,right in metres: pos=1.5,0,0"),
                    };
                }
                Some((k, v)) if plain(v).is_some() => u.colors.extend(plain(v).map(|v| (k.to_string(), v))),
                _ => {
                    return fault(
                        n,
                        format!("use does not take '{o}'"),
                        "scale=, count= (times as many), pace= (times as fast), fade=, look=, on=, pos=, without=smoke (kinds left out), a colour of it \
                         (main=#ff4020) or colors=own; else colours of the same name are taken from this effect",
                    );
                }
            }
        }
        return Ok(Read::Use(Box::new(u)));
    }
    let Some(kind) = KINDS.iter().find(|k| k.0 == kind).map(|k| k.1) else {
        let list = KINDS.iter().map(|k| k.0).collect::<Vec<_>>().join(", ");
        return fault(
            n,
            format!("there is no '{kind}'"),
            nearest(kind, KINDS.iter().map(|k| k.0)).map_or(format!("one of: use, {list}"), |k| format!("did you mean '{k}'?")),
        );
    };
    let named = |name: &str| c.colors.iter().position(|x| x.0 == name).map(Ink::Named);
    let main = named("main")
        .or((!c.colors.is_empty()).then_some(Ink::Named(0)))
        .unwrap_or(Ink::Fixed([1.0, 0.62, 0.12, 1.0]));
    let mut l = usual(kind, n, main);
    (l.t0, l.t1) = (t0, t1);
    let one = |i: Ink| Curve {
        stops: vec![(0.0, i)],
        ease: Ease::Even,
    };
    if !matches!(kind, Kind::Smoke | Kind::Shard | Kind::Spray) {
        l.core = named("core").map(one);
        // Dust and stones shade their own colour.
        l.edge = named("edge").map(one);
    }
    let mut own_life = false;
    let mut tone = None;
    for o in &w[3..] {
        let Some((k, v)) = o.split_once('=') else {
            match o.as_str() {
                "top" => l.on_top = true,
                "real" => l.real = true,
                "lands" => l.lands = true,
                "follow" => l.follow = Some(true),
                _ => {
                    return fault(
                        n,
                        format!("'{o}' is not a setting"),
                        "settings are written key=value; follow, lands, real and top stand alone",
                    );
                }
            }
            continue;
        };
        let word = |hint: &str| -> Fault {
            Fault {
                line: n,
                message: format!("{k}: '{v}' is not known"),
                hint: hint.into(),
            }
        };
        match k {
            "count" => l.count = c.num(k, v, 0.0, MAX_COUNT)?,
            "rate" => {
                l.rate = c.real(k, v, 0.0, MAX_RATE)?;
            }
            "every" => l.every = c.real(k, v, 0.01, 60.0)?,
            "life" => {
                own_life = true;
                l.life = c.num(k, v, 0.01, 30.0)?;
            }
            "on" => l.on = v.into(),
            "follow" => match v {
                "no" => l.follow = Some(false),
                _ if v.parse::<f32>().is_ok() => (l.follow, l.along) = (Some(true), c.real(k, v, 0.0, 1.0)?),
                _ => l.follow = Some(true),
            },
            "pos" => {
                let p: Vec<&str> = v.split(',').collect();
                if p.len() != 3 {
                    return fault(n, "pos needs three numbers", "pos=forward,up,right in metres: pos=0.3,1.2,0");
                }
                let mut to = l.pos;
                for (i, s) in p.into_iter().enumerate() {
                    let (a, b) = s.split_once('>').map_or((s, None), |(a, b)| (a, Some(b)));
                    l.pos[i] = c.num(k, a, -500.0, 500.0)?;
                    to[i] = match b {
                        Some(b) => c.num(k, b, -500.0, 500.0)?,
                        None => l.pos[i],
                    };
                }
                l.pos_to = v.contains('>').then_some(to);
            }
            "area" => l.area = c.num(k, v, 0.0, 200.0)?,
            "within" => {
                l.within = match v {
                    "ball" => Within::Ball,
                    "shell" => Within::Shell,
                    "floor" => Within::Floor,
                    "rim" => Within::Rim,
                    "body" => Within::Body,
                    "blade" => Within::Blade,
                    _ => return Err(word("ball, shell, floor, rim, body or blade")),
                }
            }
            "behind" => l.behind = c.real(k, v, -20.0, 20.0)?,
            "dir" => {
                l.dir = match v {
                    "out" => Way::Out,
                    "in" => Way::In,
                    "up" => Way::Up,
                    "down" => Way::Down,
                    "ahead" => Way::Ahead,
                    "forward" => Way::Forward,
                    "back" => Way::Back,
                    "front" => Way::Front,
                    "target" => Way::Target,
                    "any" => Way::Any,
                    _ => {
                        let p: Vec<f32> = v.split(',').filter_map(|s| s.parse().ok()).collect();
                        match p[..] {
                            [a, b, c] if a * a + b * b + c * c > 1e-6 => Way::Fixed([a, b, c]),
                            _ => {
                                return Err(word(
                                    "out, in, up, down, ahead, forward, back, front, target, any, or three numbers forward,up,right: dir=-1,0.5,0",
                                ));
                            }
                        }
                    }
                }
            }
            "spread" => l.spread = c.real(k, v, 0.0, 180.0)?,
            "speed" => l.speed = Some(c.num(k, v, 0.0, 300.0)?),
            "drag" => l.drag = c.real(k, v, 0.0, 50.0)?,
            "rise" => l.rise = c.num(k, v, -200.0, 200.0)?,
            "orbit" => l.orbit = c.num(k, v, -7200.0, 7200.0)?,
            "lands" => l.lands = v != "no",
            "size" => l.size = c.value(k, v, 0.0, 500.0)?,
            "stretch" => l.stretch = c.value(k, v, 0.02, 200.0)?,
            "face" => {
                l.face = match v {
                    "eye" => Face::Eye,
                    "ground" => Face::Ground,
                    "dir" => Face::Dir,
                    "stand" => Face::Stand,
                    _ => {
                        return Err(word(
                            "eye, ground, dir (a hoop across the direction) or stand (along the direction)",
                        ));
                    }
                }
            }
            "turn" => l.turn = if v == "any" { None } else { Some(c.num(k, v, -3600.0, 3600.0)?) },
            "spin" => l.spin = c.num(k, v, -7200.0, 7200.0)?,
            "core" => l.core = Some(c.inks(k, v)?),
            "color" => l.color = c.inks(k, v)?,
            "edge" => l.edge = Some(c.inks(k, v)?),
            "fade" => l.fade = c.value(k, v, 0.0, 1.0)?,
            "eaten" => l.eaten = c.value(k, v, 0.0, 1.0)?,
            "rough" => l.rough = c.value(k, v, 0.0, 1.0)?,
            "width" => l.width = c.value(k, v, 0.0, 1.0)?,
            "cells" => l.cells = c.real(k, v, 0.0, 64.0)?,
            "points" => l.points = c.num(k, v, 0.0, 200.0)?,
            "twist" => l.twist = c.value(k, v, -5.0, 5.0)?,
            "outline" => l.outline = c.real(k, v, 0.0, 0.3)?,
            "soft" => l.soft = c.real(k, v, 0.0, 1.0)?,
            "add" => l.add = c.real(k, v, 0.0, 1.0)?,
            "warp" => l.warp = c.value(k, v, -5.0, 5.0)?,
            "boil" => l.boil = c.real(k, v, 0.0, 60.0)?,
            "flow" => l.flow = c.real(k, v, -20.0, 20.0)?,
            "top" => l.on_top = v != "no",
            "look" => l.real = look(n, v)?,
            "to" => l.to = v.into(),
            "long" => l.long = c.num(k, v, 0.01, 1000.0)?,
            "open" => l.open = c.real(k, v, 0.0, 50.0)?,
            "from" => l.from = c.value(k, v, 0.0, 1.0)?,
            "reach" => l.reach = c.value(k, v, 0.0, 1.0)?,
            "arc" => l.arc = c.num(k, v, -720.0, 720.0)?,
            "tilt" => l.tilt = c.num(k, v, -360.0, 360.0)?,
            "jag" => l.jag = c.real(k, v, 0.0, 1.0)?,
            "ago" => l.ago = c.real(k, v, 0.0, 1.0)?,
            "of" if kind == Kind::Backdrop => {
                l.paint = PAINTS
                    .iter()
                    .find(|p| p.0 == v)
                    .map(|p| p.1)
                    .ok_or_else(|| word("burst, lines, embers, brush or plain"))?;
            }
            "of" => {
                l.of = match v {
                    "beam" => Kind::Beam,
                    "flame" => Kind::Flame,
                    "smoke" => Kind::Smoke,
                    "bolt" => Kind::Bolt,
                    "glow" => Kind::Glow,
                    _ => return Err(word("beam, flame, smoke, bolt or glow")),
                }
            }
            "amount" => l.amount = c.value(k, v, 0.0, 50.0)?,
            "near" => l.near = c.real(k, v, 0.5, 5000.0)?,
            "ink" => l.ink = c.ink(k, v)?,
            "paper" => l.paper = c.ink(k, v)?,
            "cut" => l.cut = if v == "auto" { -1.0 } else { c.real(k, v, 0.0, 1.0)? },
            "bodies" => {
                l.bodies = Some(match v {
                    "ink" => l.ink,
                    "paper" => l.paper,
                    _ => c.ink(k, v)?,
                });
                tone = matches!(v, "ink" | "paper").then(|| v.to_string());
            }
            "keep" => {
                l.keep = match v {
                    "body" | "bodies" => Keep::Body,
                    "effects" => Keep::Effects,
                    "nothing" => Keep::Nothing,
                    _ => return Err(word("body (dim) or effects (impact)")),
                }
            }
            "hole" => l.hole = c.real(k, v, 0.0, 2.0)?,
            "seed" => l.seed = c.real(k, v, 0.0, 1e6)? as u32,
            _ => {
                return fault(
                    n,
                    format!("there is no setting '{k}'"),
                    nearest(k, KEYS.iter().copied()).map_or(format!("settings: {}", KEYS.join(", ")), |k| format!("did you mean '{k}'?")),
                );
            }
        }
    }
    // Whichever order they were written in.
    match tone.as_deref() {
        Some("ink") => l.bodies = Some(l.ink),
        Some("paper") => l.bodies = Some(l.paper),
        _ => {}
    }
    let given = |k: &str| w[3..].iter().any(|o| o.split_once('=').is_some_and(|x| x.0 == k));
    if kind == Kind::Slash && !given("arc") && !given("on") {
        l.arc = Num::new(150.0);
    }
    if kind == Kind::Slash && l.arc.lo != 0.0 {
        if !given("size") {
            l.size = Value::flat(1.5);
        }
        if !given("life") {
            l.life = Num::new(0.25);
        }
    }
    let ribbon = matches!(kind, Kind::Trail) || (kind == Kind::Slash && l.arc.lo == 0.0 && l.arc.hi == 0.0);
    // A stretch of one long thing lives as long as the stretch.
    if l.t1 > l.t0 && l.rate == 0.0 && l.every == 0.0 && !ribbon {
        if own_life {
            return fault(
                n,
                "a stretch and a life together say two things",
                "give rate= or every= with the stretch, or `at 0 ... life=0.6`",
            );
        }
        l.life = Num::new(l.t1 - l.t0);
        l.lasting = true;
        l.t1 = l.t0;
    }
    if l.t1 == l.t0 && (l.rate > 0.0 || l.every > 0.0) {
        return fault(n, "rate and every need a stretch of time", "at 0-0.8 spark rate=40");
    }
    let many = if l.rate > 0.0 {
        l.rate * (l.t1 - l.t0).min(l.life.hi * 2.0)
    } else if l.every > 0.0 {
        l.count.hi * (l.life.hi / l.every).ceil()
    } else {
        l.count.hi
    };
    if many > MAX_COUNT * 2.0 {
        return fault(n, "too many at once", "fewer, bigger shapes read better: lower rate, count or life");
    }
    Ok(Read::Line(Box::new(l)))
}

/// Which effect shows for each event of a character's movements:
/// `on hit: impact_blue`. An event may start several.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Set {
    pub name: String,
    pub about: String,
    pub on: BTreeMap<String, Vec<String>>,
    /// Colours that replace the effects' own (`color main #ff8020`), linear.
    pub colors: BTreeMap<String, [f32; 3]>,
}

pub fn parse_set(text: &str) -> Res<Set> {
    let mut s = Set::default();
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let w = words(raw);
        match w.first().map(String::as_str) {
            None => {}
            Some("set") => {
                let Some(name) = w.get(1) else {
                    return fault(n, "set needs a name", "set blue_fighter \"cool and fast\"");
                };
                s.name = name.clone();
                s.about = w[2..].join(" ");
            }
            Some("color") => match (w.get(1), w.get(2).and_then(|c| plain(c))) {
                (Some(name), Some(c)) => {
                    s.colors.insert(name.clone(), [c[0], c[1], c[2]]);
                }
                _ => return fault(n, "a colour needs a name and a value", "color main #3aa0ff"),
            },
            Some("on") => {
                let rest = w[1..].join(" ");
                let Some((event, list)) = rest.split_once(':') else {
                    return fault(n, "on needs an event and its effects", "on hit: impact dust_ring");
                };
                let list: Vec<String> = list.split([' ', ',']).filter(|x| !x.is_empty()).map(Into::into).collect();
                if event.trim().is_empty() || list.is_empty() {
                    return fault(n, "on needs an event and its effects", "on hit: impact dust_ring");
                }
                s.on.entry(event.trim().into()).or_default().extend(list);
            }
            Some(o) => return fault(n, format!("'{o}' does not start a line of a set"), "set, color or on"),
        }
    }
    if s.on.is_empty() {
        return fault(0, "the set names no event", "on hit: impact");
    }
    Ok(s)
}
