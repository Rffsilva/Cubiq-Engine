//! How a thing looks: colours, letters, boxes, room and movement, each a
//! `name=value` a screen or a look may set. Styles lie over each other:
//! what one leaves unsaid shows through from below.

use std::collections::BTreeMap;

use crate::paint::{self, Rgba};

/// Named colours of a look and a screen.
pub type Colours = BTreeMap<String, Rgba>;

#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Plain(Rgba),
    /// The colour a value holds, times an opacity.
    Value(String, f32),
}

/// A colour, or up to three running into each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub stops: Vec<Ink>,
    /// Where the middle one of three sits.
    pub mid: f32,
    /// Degrees: 0 runs down, 90 to the right.
    pub angle: f32,
    /// From the middle outwards.
    pub round: bool,
}

impl Paint {
    pub fn plain(c: Rgba) -> Self {
        Self {
            stops: vec![Ink::Plain(c)],
            mid: 0.5,
            angle: 0.0,
            round: false,
        }
    }

    /// The three colours of a shape's fill.
    pub fn three(&self, value: &dyn Fn(&str) -> Option<Rgba>) -> [Rgba; 3] {
        let c = |i: usize| match &self.stops[i.min(self.stops.len() - 1)] {
            Ink::Plain(c) => *c,
            Ink::Value(n, a) => {
                let mut c = value(n).unwrap_or([1.0, 1.0, 1.0, 1.0]);
                c[3] *= a;
                c
            }
        };
        match self.stops.len() {
            1 => [c(0); 3],
            2 => {
                let (a, b) = (c(0), c(1));
                [a, blend(a, b, 0.5), b]
            }
            _ => [c(0), c(1), c(2)],
        }
    }

    fn mixed(a: &Self, b: &Self, t: f32) -> Self {
        let plain = |p: &Self| p.stops.iter().all(|s| matches!(s, Ink::Plain(_)));
        if !plain(a) || !plain(b) {
            return if t < 0.5 { a.clone() } else { b.clone() };
        }
        let (x, y) = (a.three(&|_| None), b.three(&|_| None));
        let far = if t < 0.5 { a } else { b };
        Self {
            stops: (0..3).map(|i| Ink::Plain(blend(x[i], y[i], t))).collect(),
            mid: far.mid,
            angle: far.angle,
            round: far.round,
        }
    }
}

/// From one colour to another; a clear one lends its opacity only.
/// How much light a colour gives, 0 to 1.
pub fn light(c: [f32; 3]) -> f32 {
    let l = |v: f32| if v <= 0.04 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
}

/// How far apart two lights are, 1 to 21.
pub fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What is seen of a colour laid over another.
pub fn over(a: Rgba, b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] * a[3] + b[i] * (1.0 - a[3]))
}

/// The contrast letters of a height need: it nearly fails and it reads well.
pub fn wanted(size: f32) -> (f32, f32) {
    if size >= 30.0 { (2.0, 3.0) } else { (2.6, 4.2) }
}

/// The nearest colour to `c` that reads on every ground it may lie on: darker
/// or lighter, and less see-through, only as far as it takes.
pub fn readable(c: Rgba, grounds: &[[f32; 3]], want: f32) -> Rgba {
    let far = |c: Rgba| {
        let each = grounds.iter().map(|g| contrast(light(over(c, *g)), light(*g)));
        each.fold(f32::MAX, f32::min)
    };
    if far(c) >= want {
        return c;
    }
    let toward = |end: f32, t: f32| [lerp(c[0], end, t), lerp(c[1], end, t), lerp(c[2], end, t), lerp(c[3], 1.0, t)];
    // The way it already leans first.
    let mean = |f: &dyn Fn([f32; 3]) -> f32| grounds.iter().map(|g| f(*g)).sum::<f32>();
    let up = mean(&|g| light(over(c, g))) >= mean(&light);
    let ends = if up { [1.0, 0.0] } else { [0.0, 1.0] };
    ends.into_iter()
        .find_map(|e| (1..=24).map(|k| toward(e, k as f32 / 24.0)).find(|c| far(*c) >= want))
        .unwrap_or_else(|| {
            let [a, b] = ends.map(|e| toward(e, 1.0));
            if far(b) > far(a) { b } else { a }
        })
}

pub fn blend(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let (a, b) = match (a[3] <= 0.0, b[3] <= 0.0) {
        (true, false) => ([b[0], b[1], b[2], 0.0], b),
        (false, true) => (a, [a[0], a[1], a[2], 0.0]),
        _ => (a, b),
    };
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// A length: units (pixels of a 1080-high screen) or a share of the parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    Units(f32),
    Share(f32),
}

impl Len {
    pub fn of(self, parent: f32) -> f32 {
        match self {
            Len::Units(u) => u,
            Len::Share(s) => s * parent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Start,
    Middle,
    End,
    Fill,
    /// Room shared between the children.
    Apart,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub shape: u32,
    pub size: f32,
    pub which: u32,
}

macro_rules! style {
    ($($(#[$d:meta])* $n:ident : $t:ty),* $(,)?) => {
        /// Everything a style may say.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Style { $($(#[$d])* pub $n: Option<$t>),* }
        impl Style {
            /// Lay another style over this one.
            pub fn over(&mut self, o: &Style) { $(if o.$n.is_some() { self.$n = o.$n.clone(); })* }
        }
    };
}

style! {
    font: String, size: f32, color: Paint, track: f32, lead: f32, upper: bool, readable: bool,
    /// Drawn line round the letters: width, paint.
    outline: (f32, Paint),
    /// Of the letters: right, down, softness, paint.
    drop: ([f32; 3], Paint),
    halo: (f32, Paint),
    text_align: Side,
    fill: Paint, line: (f32, Paint), corner: Corner,
    shadow: ([f32; 3], Paint), glow: (f32, Paint), inner: (f32, Paint),
    /// Pattern number, size, paint.
    pattern: (u32, f32, Paint),
    rough: f32, lean: f32, turn: f32, frost: f32, opacity: f32,
    /// A second line inside the edge: width, gap, paint.
    double: (f32, f32, Paint),
    /// Marks at the four corners: length, width, paint.
    brackets: (f32, f32, Paint),
    /// A band along a side: side (0 left 1 top 2 right 3 bottom), width, paint.
    stripe: (u32, f32, Paint),
    /// Small diamonds in the middle of the sides or at the corners: size, paint, corners.
    studs: (f32, Paint, bool),
    pad: [f32; 4], gap: f32, w: Len, h: Len, min_w: f32, max_w: f32, min_h: f32,
    grow: f32, across: Side, along: Side,
    /// Bars, rings: the filled part, the part just lost, pieces, room between them.
    full: Paint, ghost: Paint, pieces: f32, piece_gap: f32, thick: f32,
    icon_size: f32, icon_color: Paint,
    scale: f32, shift: [f32; 2],
    /// Seconds a change of state takes.
    ease: f32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Style {
    /// Between two styles of the same thing: how it looks on its way from
    /// one state to another.
    pub fn between(a: &Style, b: &Style, t: f32) -> Style {
        if t <= 0.0 {
            return a.clone();
        }
        if t >= 1.0 {
            return b.clone();
        }
        let mut o = if t < 0.5 { a.clone() } else { b.clone() };
        let clear = Paint::plain(paint::CLEAR);
        let p = |x: &Option<Paint>, y: &Option<Paint>| match (x, y) {
            (None, None) => None,
            (Some(x), Some(y)) if x == y => Some(x.clone()),
            (x, y) => Some(Paint::mixed(x.as_ref().unwrap_or(&clear), y.as_ref().unwrap_or(&clear), t)),
        };
        let wp = |x: &Option<(f32, Paint)>, y: &Option<(f32, Paint)>| match (x, y) {
            (None, None) => None,
            (x, y) => {
                let w = |v: &Option<(f32, Paint)>, o: &Option<(f32, Paint)>| v.as_ref().or(o.as_ref()).map_or(0.0, |v| v.0);
                let c = |v: &Option<(f32, Paint)>| v.as_ref().map(|v| v.1.clone());
                p(&c(x), &c(y)).map(|c| (lerp(w(x, y), w(y, x), t), c))
            }
        };
        let n = |x: Option<f32>, y: Option<f32>, d: f32| match (x, y) {
            (None, None) => None,
            _ => Some(lerp(x.unwrap_or(d), y.unwrap_or(d), t)),
        };
        o.color = match (&a.color, &b.color) {
            (Some(_), Some(_)) => p(&a.color, &b.color),
            (x, y) => y.clone().or(x.clone()),
        };
        o.fill = p(&a.fill, &b.fill);
        o.icon_color = match (&a.icon_color, &b.icon_color) {
            (Some(_), Some(_)) => p(&a.icon_color, &b.icon_color),
            (x, y) => y.clone().or(x.clone()),
        };
        o.line = wp(&a.line, &b.line);
        o.glow = wp(&a.glow, &b.glow);
        o.inner = wp(&a.inner, &b.inner);
        o.halo = wp(&a.halo, &b.halo);
        o.size = n(a.size, b.size, 24.0);
        o.track = n(a.track, b.track, 0.0);
        o.opacity = n(a.opacity, b.opacity, 1.0);
        o.scale = n(a.scale, b.scale, 1.0);
        o.lean = n(a.lean, b.lean, 0.0);
        o.turn = n(a.turn, b.turn, 0.0);
        o.rough = n(a.rough, b.rough, 0.0);
        o.shift = match (a.shift, b.shift) {
            (None, None) => None,
            (x, y) => {
                let (x, y) = (x.unwrap_or_default(), y.unwrap_or_default());
                Some([lerp(x[0], y[0], t), lerp(x[1], y[1], t)])
            }
        };
        let fade = |x: &Option<Paint>, k: f32| {
            x.clone().map(|mut p| {
                p.stops.iter_mut().for_each(|s| match s {
                    Ink::Plain(c) => c[3] *= k,
                    Ink::Value(_, a) => *a *= k,
                });
                p
            })
        };
        // Marks that only one of the two has fade in and out.
        match (&a.stripe, &b.stripe) {
            (None, Some(s)) => o.stripe = Some((s.0, s.1, fade(&Some(s.2.clone()), t).unwrap())),
            (Some(s), None) => o.stripe = Some((s.0, s.1, fade(&Some(s.2.clone()), 1.0 - t).unwrap())),
            _ => {}
        }
        match (&a.brackets, &b.brackets) {
            (None, Some(s)) => o.brackets = Some((s.0, s.1, fade(&Some(s.2.clone()), t).unwrap())),
            (Some(s), None) => o.brackets = Some((s.0, s.1, fade(&Some(s.2.clone()), 1.0 - t).unwrap())),
            _ => {}
        }
        match (&a.pattern, &b.pattern) {
            (None, Some(s)) => o.pattern = Some((s.0, s.1, fade(&Some(s.2.clone()), t).unwrap())),
            (Some(s), None) => o.pattern = Some((s.0, s.1, fade(&Some(s.2.clone()), 1.0 - t).unwrap())),
            _ => {}
        }
        o
    }
}

impl Style {
    /// Put the colours that come from values in place.
    pub fn resolve(&mut self, value: &dyn Fn(&str) -> Option<Rgba>) {
        let paints = [
            self.color.as_mut(),
            self.fill.as_mut(),
            self.full.as_mut(),
            self.ghost.as_mut(),
            self.icon_color.as_mut(),
            self.outline.as_mut().map(|x| &mut x.1),
            self.drop.as_mut().map(|x| &mut x.1),
            self.halo.as_mut().map(|x| &mut x.1),
            self.line.as_mut().map(|x| &mut x.1),
            self.shadow.as_mut().map(|x| &mut x.1),
            self.glow.as_mut().map(|x| &mut x.1),
            self.inner.as_mut().map(|x| &mut x.1),
            self.pattern.as_mut().map(|x| &mut x.2),
            self.double.as_mut().map(|x| &mut x.2),
            self.brackets.as_mut().map(|x| &mut x.2),
            self.stripe.as_mut().map(|x| &mut x.2),
            self.studs.as_mut().map(|x| &mut x.1),
        ];
        for s in paints.into_iter().flatten().flat_map(|p| p.stops.iter_mut()) {
            if let Ink::Value(name, a) = s {
                let mut c = value(name).unwrap_or([1.0; 4]);
                c[3] *= *a;
                *s = Ink::Plain(c);
            }
        }
    }
}

/// The names of all settings, for hints.
pub const KEYS: &[&str] = &[
    "font",
    "size",
    "color",
    "track",
    "lead",
    "upper",
    "readable",
    "outline",
    "drop",
    "halo",
    "text",
    "fill",
    "line",
    "corner",
    "shadow",
    "glow",
    "inner",
    "pattern",
    "rough",
    "lean",
    "turn",
    "frost",
    "opacity",
    "double",
    "brackets",
    "stripe",
    "studs",
    "pad",
    "gap",
    "w",
    "h",
    "min_w",
    "max_w",
    "min_h",
    "grow",
    "across",
    "along",
    "full",
    "ghost",
    "pieces",
    "piece_gap",
    "thick",
    "icon_size",
    "icon_color",
    "scale",
    "shift",
    "ease",
];

/// "#rgb", "#rrggbb", "#rrggbbaa", a named colour, each with "/40" for 40%
/// opacity, or "{value}".
pub fn ink(s: &str, colours: &Colours) -> Result<Ink, String> {
    let (name, a) = match s.split_once('/') {
        Some((n, a)) => (
            n,
            a.parse::<f32>()
                .ok()
                .filter(|a| (0.0..=100.0).contains(a))
                .ok_or_else(|| format!("'{s}': after '/' comes an opacity from 0 to 100"))?
                / 100.0,
        ),
        None => (s, 1.0),
    };
    if let Some(v) = name.strip_prefix('{').and_then(|n| n.strip_suffix('}')) {
        return Ok(Ink::Value(v.into(), a));
    }
    let mut c = match name {
        "white" => [1.0; 4],
        "black" => [0.0, 0.0, 0.0, 1.0],
        "clear" | "none" => paint::CLEAR,
        _ => match name.strip_prefix('#') {
            Some(h) => hex(h).ok_or_else(|| format!("'{name}' is not a colour: #rgb, #rrggbb or #rrggbbaa"))?,
            None => *colours.get(name).ok_or_else(|| {
                let near = crate::lang::near(name, colours.keys().map(|k| k.as_str()));
                format!("no colour '{name}'{near}")
            })?,
        },
    };
    c[3] *= a;
    Ok(Ink::Plain(c))
}

pub fn hex(h: &str) -> Option<Rgba> {
    if !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(|v| v as f32 / 255.0);
    match h.len() {
        3 => {
            let d = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(|v| v as f32 / 15.0);
            Some([d(0)?, d(1)?, d(2)?, 1.0])
        }
        6 => Some([b(0)?, b(2)?, b(4)?, 1.0]),
        8 => Some([b(0)?, b(2)?, b(4)?, b(6)?]),
        _ => None,
    }
}

/// `a`, `a>b`, `a>b@0.3>c`, then `:90`, `:right`, `:diag` or `:round`.
pub fn paint(s: &str, colours: &Colours) -> Result<Paint, String> {
    let (stops, way) = match s.rsplit_once(':') {
        Some((a, b)) if !a.contains('{') || a.contains('}') => (a, Some(b)),
        _ => (s, None),
    };
    let mut p = Paint::plain(paint::CLEAR);
    p.stops.clear();
    for (i, part) in stops.split('>').enumerate() {
        let (c, at) = match part.split_once('@') {
            Some((c, a)) => (c, Some(a)),
            None => (part, None),
        };
        p.stops.push(ink(c, colours)?);
        if let Some(a) = at {
            if i != 1 {
                return Err(format!("'{s}': only the middle colour of three has a place (a>b@0.3>c)"));
            }
            p.mid = number(a, 0.0, 1.0)?;
        }
    }
    if p.stops.len() > 3 {
        return Err(format!("'{s}': three colours at most"));
    }
    match way {
        None | Some("down") => {}
        Some("right") => p.angle = 90.0,
        Some("diag") => p.angle = 45.0,
        Some("round") => p.round = true,
        Some(a) => p.angle = number(a, -360.0, 360.0).map_err(|_| format!("'{a}': a way is down, right, diag, round or degrees"))?,
    }
    Ok(p)
}

pub fn number(s: &str, lo: f32, hi: f32) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v >= lo && *v <= hi)
        .ok_or_else(|| format!("'{s}' is not a number from {lo} to {hi}"))
}

fn length(s: &str) -> Result<Len, String> {
    match s.strip_suffix('%') {
        Some(p) => Ok(Len::Share(number(p, 0.0, 400.0)? / 100.0)),
        None if s == "full" => Ok(Len::Share(1.0)),
        None => Ok(Len::Units(number(s, 0.0, 8000.0)?)),
    }
}

pub fn side(s: &str) -> Result<Side, String> {
    Ok(match s {
        "start" | "left" | "top" => Side::Start,
        "middle" | "center" => Side::Middle,
        "end" | "right" | "bottom" => Side::End,
        "fill" | "stretch" => Side::Fill,
        "apart" => Side::Apart,
        _ => return Err(format!("'{s}': start, middle, end, fill or apart")),
    })
}

impl Style {
    /// Set one property. Ok(false): no such property.
    pub fn set(&mut self, key: &str, v: &str, c: &Colours) -> Result<bool, String> {
        let parts: Vec<&str> = v.split(',').collect();
        let want = |n: usize, how: &str| {
            if parts.len() == n {
                Ok(())
            } else {
                Err(format!("'{key}={v}': write {key}={how}"))
            }
        };
        let n = |s: &str| number(s, -8000.0, 8000.0);
        let pos = |s: &str| number(s, 0.0, 8000.0);
        let one = |s: &str| number(s, 0.0, 1.0);
        let off = v == "none";
        match key {
            "font" => self.font = Some(v.into()),
            "size" => self.size = Some(number(v, 4.0, 600.0)?),
            "color" => self.color = Some(paint(v, c)?),
            "track" => self.track = Some(number(v, -0.2, 2.0)?),
            "lead" => self.lead = Some(number(v, 0.5, 4.0)?),
            "upper" => self.upper = Some(v != "no"),
            "readable" => self.readable = Some(v != "no"),
            "text" => self.text_align = Some(side(v)?),
            "outline" if off => self.outline = Some((0.0, Paint::plain(paint::CLEAR))),
            "outline" => {
                want(2, "WIDTH,COLOUR")?;
                self.outline = Some((pos(parts[0])?, paint(parts[1], c)?));
            }
            "drop" | "shadow" => {
                let s = if off {
                    ([0.0; 3], Paint::plain(paint::CLEAR))
                } else {
                    want(4, "RIGHT,DOWN,SOFT,COLOUR")?;
                    ([n(parts[0])?, n(parts[1])?, pos(parts[2])?], paint(parts[3], c)?)
                };
                if key == "drop" {
                    self.drop = Some(s);
                } else {
                    self.shadow = Some(s);
                }
            }
            "halo" | "glow" | "inner" | "line" => {
                let s = if off {
                    (0.0, Paint::plain(paint::CLEAR))
                } else {
                    want(2, "WIDTH,COLOUR")?;
                    (pos(parts[0])?, paint(parts[1], c)?)
                };
                match key {
                    "halo" => self.halo = Some(s),
                    "glow" => self.glow = Some(s),
                    "inner" => self.inner = Some(s),
                    _ => self.line = Some(s),
                }
            }
            "fill" => self.fill = Some(paint(v, c)?),
            "corner" => self.corner = Some(corner(&parts)?),
            "pattern" if off => self.pattern = Some((0, 1.0, Paint::plain(paint::CLEAR))),
            "pattern" => {
                want(3, "KIND,SIZE,COLOUR")?;
                let k = paint::PATTERNS
                    .iter()
                    .position(|p| *p == parts[0])
                    .ok_or_else(|| format!("no pattern '{}': {}", parts[0], paint::PATTERNS[1..].join(", ")))?;
                self.pattern = Some((k as u32, number(parts[1], 0.5, 500.0)?, paint(parts[2], c)?));
            }
            "rough" => self.rough = Some(number(v, 0.0, 60.0)?),
            "lean" => self.lean = Some(number(v, -60.0, 60.0)?),
            "turn" => self.turn = Some(number(v, -360.0, 360.0)?),
            "frost" => self.frost = Some(one(v)?),
            "opacity" => self.opacity = Some(one(v)?),
            "double" | "brackets" => {
                let s = if off {
                    (0.0, 0.0, Paint::plain(paint::CLEAR))
                } else {
                    want(
                        3,
                        if key == "double" {
                            "WIDTH,GAP,COLOUR"
                        } else {
                            "LENGTH,WIDTH,COLOUR"
                        },
                    )?;
                    (pos(parts[0])?, pos(parts[1])?, paint(parts[2], c)?)
                };
                if key == "double" {
                    self.double = Some(s);
                } else {
                    self.brackets = Some(s);
                }
            }
            "stripe" if off => self.stripe = Some((0, 0.0, Paint::plain(paint::CLEAR))),
            "stripe" => {
                want(3, "SIDE,WIDTH,COLOUR")?;
                let s = ["left", "top", "right", "bottom"]
                    .iter()
                    .position(|s| *s == parts[0])
                    .ok_or("a stripe's side is left, top, right or bottom")?;
                self.stripe = Some((s as u32, pos(parts[1])?, paint(parts[2], c)?));
            }
            "studs" if off => self.studs = Some((0.0, Paint::plain(paint::CLEAR), false)),
            "studs" => {
                if !(2..=3).contains(&parts.len()) {
                    return Err(format!("'{key}={v}': write studs=SIZE,COLOUR or studs=SIZE,COLOUR,corners"));
                }
                self.studs = Some((pos(parts[0])?, paint(parts[1], c)?, parts.get(2) == Some(&"corners")));
            }
            "pad" => {
                let p: Vec<f32> = parts.iter().map(|p| n(p)).collect::<Result<_, _>>()?;
                self.pad = Some(match p[..] {
                    [a] => [a; 4],
                    [x, y] => [x, y, x, y],
                    [l, t, r, b] => [l, t, r, b],
                    _ => return Err(format!("'pad={v}': one number, ACROSS,DOWN or LEFT,TOP,RIGHT,BOTTOM")),
                });
            }
            "gap" => self.gap = Some(number(v, -400.0, 2000.0)?),
            "w" => self.w = Some(length(v)?),
            "h" => self.h = Some(length(v)?),
            "min_w" => self.min_w = Some(pos(v)?),
            "max_w" => self.max_w = Some(pos(v)?),
            "min_h" => self.min_h = Some(pos(v)?),
            "grow" => self.grow = Some(number(v, 0.0, 100.0)?),
            "across" => self.across = Some(side(v)?),
            "along" => self.along = Some(side(v)?),
            "full" => self.full = Some(paint(v, c)?),
            "ghost" => self.ghost = Some(paint(v, c)?),
            "pieces" => self.pieces = Some(number(v, 0.0, 200.0)?),
            "piece_gap" => self.piece_gap = Some(pos(v)?),
            "thick" => self.thick = Some(pos(v)?),
            "icon_size" => self.icon_size = Some(pos(v)?),
            "icon_color" => self.icon_color = Some(paint(v, c)?),
            "scale" => self.scale = Some(number(v, 0.01, 10.0)?),
            "shift" => {
                want(2, "RIGHT,DOWN")?;
                self.shift = Some([n(parts[0])?, n(parts[1])?]);
            }
            "ease" => self.ease = Some(number(v, 0.0, 5.0)?),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn corner(parts: &[&str]) -> Result<Corner, String> {
    let shape = match parts[0] {
        "none" | "square" => {
            return Ok(Corner {
                shape: paint::BOX,
                size: 0.0,
                which: 15,
            });
        }
        "round" => paint::BOX,
        "cut" => paint::CUT,
        "notch" => paint::NOTCH,
        "pill" => {
            return Ok(Corner {
                shape: paint::BOX,
                size: 4000.0,
                which: 15,
            });
        }
        "ellipse" => {
            return Ok(Corner {
                shape: paint::ELLIPSE,
                size: 0.0,
                which: 15,
            });
        }
        "diamond" => {
            return Ok(Corner {
                shape: paint::DIAMOND,
                size: 0.0,
                which: 15,
            });
        }
        "point" => paint::HEX,
        o => {
            return Err(format!(
                "no corner '{o}': round, cut, notch, point (each with ,SIZE), pill, ellipse, diamond or square"
            ));
        }
    };
    let size = number(parts.get(1).ok_or_else(|| format!("write corner={},SIZE", parts[0]))?, 0.0, 2000.0)?;
    let mut which = 0;
    for p in &parts[2..] {
        which |= match *p {
            "tl" => 1,
            "tr" => 2,
            "br" => 4,
            "bl" => 8,
            "top" => 3,
            "bottom" => 12,
            "left" => 9,
            "right" => 6,
            o => return Err(format!("'{o}': corners are tl, tr, br, bl, top, bottom, left, right")),
        };
    }
    Ok(Corner {
        shape,
        size,
        which: if which == 0 { 15 } else { which },
    })
}
