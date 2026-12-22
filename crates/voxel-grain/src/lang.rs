//! The text form of a recipe.

use std::fmt;
use std::sync::Arc;

/// The reference agents read (`texture_language`).
pub const LANGUAGE: &str = include_str!("language.md");

const MAX_OPS: usize = 32;

/// What is wrong with a recipe, where, and what to write instead.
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

fn fault<T>(line: usize, message: impl Into<String>, hint: impl Into<String>) -> Result<T, Fault> {
    Err(Fault {
        line,
        message: message.into(),
        hint: hint.into(),
    })
}

/// Multiplies the material's colour, per channel, in linear light.
pub type Tint = [f32; 3];

/// A grey picture used as a pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    pub w: u32,
    pub h: u32,
    /// Linear RGB, 0 to 1.
    pub px: Vec<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pattern {
    Flat,
    Noise {
        octaves: u32,
        ridged: bool,
    },
    Cells {
        gap: f32,
    },
    Dots {
        size: f32,
    },
    Bricks {
        gap: f32,
        shift: f32,
        bevel: f32,
    },
    Scales,
    Waves,
    Strokes {
        length: f32,
        width: f32,
        angle: f32,
        spread: f32,
        count: f32,
    },
    Weave,
    Picture(Arc<Photo>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    All,
    Low,
    High,
}

/// One line: a pattern and what it does to height, colour and roughness.
#[derive(Clone, Debug, PartialEq)]
pub struct Op {
    pub pattern: Pattern,
    /// Size of one feature, metres, across and up.
    pub cell: [f32; 2],
    /// Metres added where the pattern is 1.
    pub height: f32,
    pub low: Tint,
    pub high: Tint,
    /// Brightness difference from one cell, brick or stroke to the next.
    pub vary: f32,
    pub rough: f32,
    pub amount: f32,
    /// Metres the pattern is bent by, and the size of the bends.
    pub warp: f32,
    pub warp_cell: f32,
    pub place: Where,
    pub contrast: f32,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub about: String,
    /// Metres one tile covers.
    pub size: f32,
    /// How much hollows darken, 0 to 1.
    pub shade: f32,
    /// Linear colour of the material it is made for.
    pub base: Option<[f32; 3]>,
    /// Keep the average colour equal to the material's.
    pub level: bool,
    pub ops: Vec<Op>,
}

const PATTERNS: &str = "flat noise ridges cells dots bricks planks scales waves strokes weave picture";
const COMMON: &[&str] = &[
    "cell",
    "height",
    "low",
    "high",
    "vary",
    "rough",
    "amount",
    "warp",
    "warp_cell",
    "in",
    "contrast",
    "seed",
];

pub fn linear(v: u8) -> f32 {
    let x = v as f32 / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn hex(line: usize, s: &str) -> Result<[f32; 3], Fault> {
    let h = s.trim_start_matches('#');
    match u32::from_str_radix(h, 16) {
        Ok(v) if h.len() == 6 => Ok([linear((v >> 16) as u8), linear((v >> 8) as u8), linear(v as u8)]),
        _ => fault(line, format!("'{s}' is not a colour"), "write #rrggbb"),
    }
}

fn number(line: usize, key: &str, s: &str, lo: f32, hi: f32) -> Result<f32, Fault> {
    match s.parse::<f32>() {
        Ok(v) if v.is_finite() && (lo..=hi).contains(&v) => Ok(v),
        Ok(v) => fault(line, format!("{key}={v} is out of range"), format!("{key} goes from {lo} to {hi}")),
        Err(_) => fault(
            line,
            format!("{key}: '{s}' is not a number"),
            format!("write {key}=0.1, for example"),
        ),
    }
}

/// `0.24` or `0.24x0.08`.
fn pair(line: usize, key: &str, s: &str, lo: f32, hi: f32) -> Result<[f32; 2], Fault> {
    match s.split_once('x') {
        Some((a, b)) => Ok([number(line, key, a, lo, hi)?, number(line, key, b, lo, hi)?]),
        None => {
            let v = number(line, key, s, lo, hi)?;
            Ok([v, v])
        }
    }
}

struct Args<'a> {
    line: usize,
    pattern: &'a str,
    words: Vec<(&'a str, &'a str)>,
}

impl<'a> Args<'a> {
    fn get(&self, key: &str) -> Option<&'a str> {
        self.words.iter().find(|w| w.0 == key).map(|w| w.1)
    }
    fn num(&self, key: &str, default: f32, lo: f32, hi: f32) -> Result<f32, Fault> {
        self.get(key).map_or(Ok(default), |s| number(self.line, key, s, lo, hi))
    }
    fn only(&self, own: &[&str]) -> Result<(), Fault> {
        for (i, (k, _)) in self.words.iter().enumerate() {
            if !own.contains(k) && !COMMON.contains(k) {
                let all: Vec<&str> = own.iter().chain(COMMON).copied().collect();
                return fault(
                    self.line,
                    format!("{} has no '{k}'", self.pattern),
                    format!("it takes: {}", all.join(" ")),
                );
            }
            if self.words[..i].iter().any(|w| w.0 == *k) {
                return fault(self.line, format!("'{k}' is given twice"), "keep one");
            }
        }
        Ok(())
    }
    /// A tint: a number, three numbers, or a colour against `base`.
    fn tint(&self, key: &str, base: Option<[f32; 3]>) -> Result<Tint, Fault> {
        let Some(s) = self.get(key) else { return Ok([1.0; 3]) };
        if s.starts_with('#') {
            let Some(b) = base else {
                return fault(
                    self.line,
                    format!("{key}={s} is a colour, but there is no base to compare it with"),
                    "add a line 'base #rrggbb' with the colour the material will have, or write a number (1 = the material's colour, 0.5 = half as bright)",
                );
            };
            let c = hex(self.line, s)?;
            return Ok(std::array::from_fn(|i| (c[i] / b[i].max(0.004)).min(crate::TINT_MAX)));
        }
        let v: Vec<&str> = s.split(',').collect();
        match v.len() {
            1 => Ok([number(self.line, key, v[0], 0.0, crate::TINT_MAX)?; 3]),
            3 => {
                let mut t = [0.0; 3];
                for i in 0..3 {
                    t[i] = number(self.line, key, v[i], 0.0, crate::TINT_MAX)?;
                }
                Ok(t)
            }
            _ => fault(
                self.line,
                format!("{key}={s} is not a tint"),
                "write one number, three with commas, or #rrggbb",
            ),
        }
    }
}

/// Read a recipe that uses no picture files.
pub fn parse(text: &str) -> Result<Recipe, Fault> {
    parse_with(text, &mut |f| Err(format!("pictures cannot be read here ({f})")))
}

/// Read a recipe; `open` returns the bytes of a picture file it names.
pub fn parse_with(text: &str, open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Result<Recipe, Fault> {
    let mut r = Recipe {
        name: String::new(),
        about: String::new(),
        size: 1.0,
        shade: 0.4,
        base: None,
        level: true,
        ops: Vec::new(),
    };
    let mut sized = false;
    if text.len() > 20_000 {
        return fault(0, "the text is over 20,000 characters", "a texture is at most 32 pattern lines");
    }
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let l = raw.split("//").next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let (word, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        let rest = rest.trim();
        match word {
            "texture" => {
                let (n, about) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                r.name = n.to_string();
                r.about = about.trim().trim_matches('"').to_string();
            }
            "size" => {
                if !r.ops.is_empty() {
                    return fault(line, "size comes before the patterns", "move the line up");
                }
                r.size = number(line, "size", rest, 0.05, 16.0)?;
                sized = true;
            }
            "base" => r.base = Some(hex(line, rest)?),
            "shade" => r.shade = number(line, "shade", rest, 0.0, 1.0)?,
            "level" => {
                r.level = match rest {
                    "on" => true,
                    "off" => false,
                    _ => return fault(line, format!("level '{rest}'"), "write 'level on' or 'level off'"),
                }
            }
            _ => {
                let mut words = Vec::new();
                for w in rest.split_whitespace() {
                    match w.split_once('=') {
                        Some(kv) => words.push(kv),
                        None => {
                            return fault(
                                line,
                                format!("'{w}' is not key=value"),
                                format!("for example: {word} cell=0.1 height=0.005"),
                            );
                        }
                    }
                }
                let a = Args {
                    line,
                    pattern: word,
                    words,
                };
                r.ops.push(op(&a, r.base, r.size, r.ops.len() as u32, open)?);
                if r.ops.len() > MAX_OPS {
                    return fault(
                        line,
                        format!("more than {MAX_OPS} patterns"),
                        "leave out the ones that change little",
                    );
                }
            }
        }
    }
    if r.ops.is_empty() {
        return fault(0, "there is no pattern", format!("patterns: {PATTERNS}"));
    }
    if !sized {
        return fault(
            0,
            "there is no size",
            "start with 'size 1': the metres one tile covers before it repeats",
        );
    }
    Ok(r)
}

fn op(a: &Args, base: Option<[f32; 3]>, size: f32, index: u32, open: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Result<Op, Fault> {
    let line = a.line;
    let mut default_cell = [size / 8.0; 2];
    let pattern = match a.pattern {
        "flat" => {
            a.only(&[])?;
            Pattern::Flat
        }
        "noise" | "ridges" => {
            a.only(&["octaves"])?;
            Pattern::Noise {
                octaves: a.num("octaves", 4.0, 1.0, 8.0)? as u32,
                ridged: a.pattern == "ridges",
            }
        }
        "cells" => {
            a.only(&["gap"])?;
            Pattern::Cells {
                gap: a.num("gap", 0.15, 0.0, 1.0)?,
            }
        }
        "dots" => {
            a.only(&["fill"])?;
            Pattern::Dots {
                size: a.num("fill", 0.6, 0.05, 1.0)?,
            }
        }
        "bricks" | "planks" => {
            a.only(&["gap", "shift", "bevel"])?;
            let plank = a.pattern == "planks";
            default_cell = if plank { [size, size / 8.0] } else { [size / 4.0, size / 12.0] };
            Pattern::Bricks {
                gap: a.num("gap", if plank { 0.004 } else { 0.01 }, 0.0, 0.5)?,
                shift: a.num("shift", if plank { 0.37 } else { 0.5 }, 0.0, 1.0)?,
                bevel: a.num("bevel", 0.004, 0.0, 0.5)?,
            }
        }
        "scales" => {
            a.only(&[])?;
            Pattern::Scales
        }
        "waves" => {
            a.only(&[])?;
            default_cell = [size, size / 8.0];
            Pattern::Waves
        }
        "strokes" => {
            a.only(&["length", "width", "angle", "spread", "cover"])?;
            let length = a.num("length", size / 8.0, 0.002, 4.0)?.min(size * 0.5);
            Pattern::Strokes {
                length,
                width: a.num("width", length / 10.0, 0.0005, 1.0)?.min(size * 0.25),
                angle: a.num("angle", 90.0, -360.0, 360.0)?.to_radians(),
                spread: a.num("spread", 25.0, 0.0, 180.0)?.to_radians(),
                count: a.num("cover", 3.0, 0.05, 20.0)?,
            }
        }
        "weave" => {
            a.only(&[])?;
            Pattern::Weave
        }
        "picture" => {
            a.only(&["file"])?;
            let Some(f) = a.get("file") else {
                return fault(line, "picture needs a file", "picture file=assets/import/wood.jpg");
            };
            let bytes = open(f).map_err(|e| Fault {
                line,
                message: format!("cannot read '{f}': {e}"),
                hint: "give the path of a .png, .jpg or .webp inside the project".into(),
            })?;
            Pattern::Picture(Arc::new(photo(line, f, &bytes)?))
        }
        p => {
            return fault(
                line,
                format!("there is no pattern '{p}'"),
                format!("patterns: {PATTERNS}; also: texture size base shade level"),
            );
        }
    };
    let cell = match a.get("cell") {
        Some(s) => pair(line, "cell", s, 0.001, 16.0)?,
        None => default_cell,
    };
    let warp = a.num("warp", 0.0, 0.0, 2.0)?;
    Ok(Op {
        pattern,
        height: a.num("height", 0.0, -0.5, 0.5)?,
        low: a.tint("low", base)?,
        high: a.tint("high", base)?,
        vary: a.num("vary", 0.0, 0.0, 1.0)?,
        rough: a.num("rough", 0.0, -1.0, 1.0)?,
        amount: a.num("amount", 1.0, 0.0, 1.0)?,
        warp,
        warp_cell: a.num("warp_cell", (warp * 4.0).max(0.01), 0.002, 8.0)?,
        place: match a.get("in") {
            None | Some("all") => Where::All,
            Some("low") => Where::Low,
            Some("high") => Where::High,
            Some(w) => return fault(line, format!("in={w}"), "in=low (hollows), in=high (raised parts) or in=all"),
        },
        contrast: a.num("contrast", 1.0, 0.1, 20.0)?,
        seed: a.num("seed", index as f32 + 1.0, 0.0, 100_000.0)? as u32,
        cell,
    })
}

fn photo(line: usize, file: &str, bytes: &[u8]) -> Result<Photo, Fault> {
    let mut rd = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| Fault {
            line,
            message: format!("'{file}': {e}"),
            hint: "use .png, .jpg or .webp".into(),
        })?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(8192);
    lim.max_image_height = Some(8192);
    rd.limits(lim);
    let img = rd.decode().map_err(|e| Fault {
        line,
        message: format!("'{file}' is not a picture this can read: {e}"),
        hint: "use .png, .jpg or .webp, at most 8192 pixels a side".into(),
    })?;
    // More than 1024 adds nothing to a tile of at most 512.
    let img = if img.width().max(img.height()) > 1024 {
        img.thumbnail(1024, 1024)
    } else {
        img
    }
    .to_rgb8();
    Ok(Photo {
        w: img.width(),
        h: img.height(),
        px: img.pixels().map(|p| p.0.map(linear)).collect(),
    })
}
