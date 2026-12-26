//! Reading Clay: text in, a [`Model`] out.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use glam::{Affine3A, Mat3A, Quat, Vec2, Vec3};

use crate::body::Body;
use crate::camo::Camo;
use crate::dress::{Said, Value};
use crate::expr::{Env, Val, number, numbers, split};
use crate::letters::{Hand, Letters};
use crate::loft;
use crate::model::*;
use crate::shape::{Plane, Shape, Stop, hull_shape, smooth_line};
use crate::skin::Skin;
use crate::style::{self, Style};

/// What is wrong with a text, where, and what to do.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Fault {
    /// Line in the text, from 1; 0 when it is about all of it.
    pub line: usize,
    pub message: String,
    pub hint: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: ", self.line)?;
        }
        write!(f, "{}", self.message)?;
        if !self.hint.is_empty() {
            write!(f, " ({})", self.hint)?;
        }
        Ok(())
    }
}

pub const MAX_ITEMS: usize = 30_000;
/// Copies one line may make.
const MAX_COPIES: usize = 5000;
pub const MAX_PARTS: usize = 1200;
const MAX_STEPS: usize = 60_000;

#[derive(Clone, Debug)]
struct Line {
    n: usize,
    /// From the kit, not from the text.
    kit: bool,
    words: Vec<String>,
    /// How far in it stands.
    deep: usize,
}

#[derive(Clone, Debug)]
enum Node {
    Line(Line),
    For(Line, Vec<Node>),
    If(Line, Vec<Node>, Vec<Node>),
    Figure(Line, Vec<Node>),
    Room(Line, Vec<Node>),
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    pub about: String,
    pub params: Vec<(String, String)>,
    body: Vec<Node>,
}

/// Where shapes go right now: a part and a frame in the model.
#[derive(Clone, Debug)]
struct Here {
    part: usize,
    frame: Affine3A,
    /// Number of this copy, from 1, of `of`.
    n: f32,
    of: f32,
    /// 1 on the right, -1 on the left, 0 in the middle.
    side: f32,
    /// What a `let` in this part works out for this copy alone.
    own: Vec<(String, Val)>,
}

struct Scope {
    prefix: String,
    base: Option<usize>,
    frame: Affine3A,
    /// Parts made by this call start here.
    since: usize,
}

struct Reader {
    model: Model,
    defs: HashMap<String, Def>,
    globals: Env,
    /// Colours the text itself sets: kits do not change them.
    own: Vec<String>,
    steps: usize,
    depth: usize,
    /// The kit pieces being carried out right now, numbered.
    within: Vec<u32>,
    pieces: u32,
    /// Around what the piece being carried out is bent: the frame whose up
    /// is the axis, and how far from it.
    wrap: Option<(Affine3A, f32)>,
    /// The line of the text that called the piece being carried out.
    at: usize,
    /// The thin ends of the newest `branches`, in the model's frame.
    twigs: Vec<(Vec3, Vec3)>,
    /// What the person's hands do, and whether they sit.
    limbs: crate::limbs::Said,
    /// The part line before this one: its name, how far in it stands, and
    /// inside how many pieces.
    last: Option<(String, usize, usize)>,
    /// The piece being carried out is a drawing to be laid onto the skin.
    stamp: Option<Stamp>,
    /// Reads somebody who stands in a model, not a model.
    figure: bool,
}

/// How a drawing is laid on: `inlay use emblem by=0.003`.
#[derive(Clone, Copy)]
struct Stamp {
    by: f32,
    /// How far it reaches in and out to find the skin.
    deep: Option<f32>,
    painted: bool,
    /// One colour for all of it, whatever it was drawn in.
    fill: Option<usize>,
}

type Res<T> = Result<T, Fault>;

fn fault<T>(line: &Line, message: impl Into<String>, hint: impl Into<String>) -> Res<T> {
    let mut message = message.into();
    if line.kit {
        message = format!("in the kit: {message} [{}]", line.words.join(" "));
    }
    Err(Fault {
        line: if line.kit { 0 } else { line.n },
        message,
        hint: hint.into(),
    })
}

fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut cur, mut quoted) = (String::new(), false);
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn strip_comment(l: &str) -> &str {
    let mut quoted = false;
    let b = l.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => quoted = !quoted,
            b'/' if !quoted && b.get(i + 1) == Some(&b'/') => return &l[..i],
            _ => {}
        }
    }
    l
}

fn lines(text: &str, kit: bool) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut joined = false;
    for (i, l) in text.lines().enumerate() {
        let deep = l.len() - l.trim_start().len();
        let l = strip_comment(l).trim();
        let (l, more) = match l.strip_suffix('\\') {
            Some(l) => (l, true),
            None => (l, false),
        };
        // Several statements on a line, apart by ;
        let mut quoted = false;
        let pieces = l.split(|c| {
            quoted ^= c == '"';
            c == ';' && !quoted
        });
        for (k, piece) in pieces.enumerate() {
            let w = words(piece);
            if w.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if joined && k == 0 => last.words.extend(w),
                _ => out.push(Line {
                    n: i + 1,
                    kit,
                    words: w,
                    deep,
                }),
            }
        }
        joined = more;
    }
    out
}

fn tree(all: &[Line], i: &mut usize, defs: &mut Vec<Def>, inside: Option<&Line>) -> Res<(Vec<Node>, bool)> {
    let mut out = Vec::new();
    while *i < all.len() {
        let l = &all[*i];
        *i += 1;
        match l.words[0].as_str() {
            "end" => {
                if inside.is_none() {
                    return fault(l, "there is nothing for this 'end' to close", "remove it");
                }
                return Ok((out, false));
            }
            "else" if inside.is_some_and(|w| w.words[0] == "if") => return Ok((out, true)),
            "for" => {
                let (b, _) = tree(all, i, defs, Some(l))?;
                out.push(Node::For(l.clone(), b));
            }
            "figure" => {
                let (b, _) = tree(all, i, defs, Some(l))?;
                out.push(Node::Figure(l.clone(), b));
            }
            "room" => {
                let (b, _) = tree(all, i, defs, Some(l))?;
                out.push(Node::Room(l.clone(), b));
            }
            "if" => {
                let (a, other) = tree(all, i, defs, Some(l))?;
                let b = if other { tree(all, i, defs, Some(l))?.0 } else { Vec::new() };
                out.push(Node::If(l.clone(), a, b));
            }
            "def" => {
                let Some(name) = l.words.get(1) else {
                    return fault(l, "a def needs a name", "for example: def horn len=0.3");
                };
                let mut params = Vec::new();
                let mut about = String::new();
                for w in &l.words[2..] {
                    match w.split_once('=') {
                        _ if w.starts_with('"') => about = w.trim_matches('"').into(),
                        Some((k, v)) => params.push((k.to_string(), v.to_string())),
                        None => return fault(l, format!("'{w}' needs a plain value"), format!("write {w}=1")),
                    }
                }
                let (body, _) = tree(all, i, defs, Some(l))?;
                defs.push(Def {
                    name: name.clone(),
                    about,
                    params,
                    body,
                });
            }
            _ => out.push(Node::Line(l.clone())),
        }
    }
    match inside {
        Some(l) => fault(l, format!("this '{}' is never closed", l.words[0]), "add a line: end"),
        None => Ok((out, false)),
    }
}

/// A picture of small squares, `pixels ".rr. rrrr" r=red size=0.02`, as the
/// boxes it is made of: one for each block of one colour.
fn pixels(l: &Line, from: usize) -> Res<Vec<Node>> {
    let (mut rows, mut inks) = (Vec::new(), HashMap::new());
    let (mut size, mut thick, mut plane, mut at) = ("0.02", None, "front", ["0"; 3]);
    let mut rest = Vec::new();
    for w in &l.words[from..] {
        if w.starts_with('"') {
            rows.extend(w.trim_matches('"').split_whitespace().map(|r| r.chars().collect::<Vec<char>>()));
            continue;
        }
        match w.split_once('=') {
            Some((k, v)) if k.chars().count() == 1 => _ = inks.insert(k.chars().next().unwrap_or(' '), v),
            Some(("size", v)) => size = v,
            Some(("thick", v)) => thick = Some(v),
            Some(("plane", v)) => plane = v,
            Some(("at", v)) => {
                let p = split_commas(v);
                let [x, y, z] = p[..] else {
                    return fault(l, "at: give three numbers", "for example: at=0.1,0.3,0");
                };
                at = [x, y, z];
            }
            _ => rest.push(w.clone()),
        }
    }
    const HOW: &str = "for example: pixels \".rr.rr. rrrrrrr .rrrrr. ..rrr.. ...r...\" r=red size=0.02 plane=front";
    if rows.is_empty() {
        return fault(l, "pixels needs its rows in quotes, from the top", HOW);
    }
    if let Some(w) = rest.first() {
        return fault(l, format!("pixels does not know '{w}'"), HOW);
    }
    let (high, wide) = (rows.len(), rows.iter().map(Vec::len).max().unwrap_or(0));
    if high * wide > 10_000 {
        return fault(l, "a picture has 10000 squares at most", "");
    }
    let ink = |x: usize, y: usize| rows[y].get(x).copied().filter(|c| !['.', '_'].contains(c));
    let thick = thick.unwrap_or(size);
    let mut done = vec![false; high * wide];
    let mut out = Vec::new();
    for y in 0..high {
        for x in 0..wide {
            let Some(c) = ink(x, y).filter(|_| !done[y * wide + x]) else {
                continue;
            };
            let Some(colour) = inks.get(&c) else {
                return fault(
                    l,
                    format!("pixels: no colour is given for '{c}'"),
                    format!("write {c}=red, or . for nothing"),
                );
            };
            let free = |x: usize, y: usize, done: &[bool]| ink(x, y) == Some(c) && !done[y * wide + x];
            let mut w = 1;
            while x + w < wide && free(x + w, y, &done) {
                w += 1;
            }
            let mut h = 1;
            while y + h < high && (x..x + w).all(|x| free(x, y + h, &done)) {
                h += 1;
            }
            for y in y..y + h {
                done[y * wide + x..y * wide + x + w].fill(true);
            }
            // Its middle, in squares right of and up from the picture's.
            let right = x as f32 + (w as f32 - wide as f32) * 0.5;
            let up = (high as f32 - h as f32) * 0.5 - y as f32;
            let (go, big) = match plane {
                "front" => ([0.0, up, right], [0, h, w]),
                "side" => ([right, up, 0.0], [w, h, 0]),
                "top" => ([up, 0.0, right], [h, 0, w]),
                _ => return fault(l, format!("plane: '{plane}' is none of front side top"), HOW),
            };
            let place: Vec<String> = (0..3).map(|k| format!("({})+({size})*({})", at[k], go[k])).collect();
            let full: Vec<String> = big
                .iter()
                .map(|n| if *n == 0 { format!("({thick})") } else { format!("({size})*{n}") })
                .collect();
            let mut words = if from == 2 { vec![l.words[0].clone()] } else { vec![] };
            words.extend([
                "box".into(),
                format!("size={}", full.join(",")),
                format!("at={}", place.join(",")),
                format!("color={colour}"),
            ]);
            out.push(Node::Line(Line { words, ..l.clone() }));
        }
    }
    Ok(out)
}

/// The parts of a list, not split inside brackets.
fn split_commas(v: &str) -> Vec<&str> {
    let mut deep = 0;
    v.split(|c| {
        deep += (c == '(') as i32 - (c == ')') as i32;
        c == ',' && deep == 0
    })
    .collect()
}

const KIT: &[&str] = &[
    include_str!("kit/bodies.clay"),
    include_str!("kit/bits.clay"),
    include_str!("kit/things.clay"),
    include_str!("kit/cars.clay"),
    include_str!("kit/armour.clay"),
    include_str!("kit/guns.clay"),
    include_str!("kit/office.clay"),
    include_str!("kit/hats.clay"),
    include_str!("kit/details.clay"),
    include_str!("kit/frogs.clay"),
    include_str!("kit/armoured.clay"),
    include_str!("kit/robots.clay"),
    include_str!("kit/roadster.clay"),
    include_str!("kit/ornate.clay"),
];

/// The ready-made pieces, written in Clay.
pub fn kit() -> &'static [Def] {
    static K: OnceLock<Vec<Def>> = OnceLock::new();
    K.get_or_init(|| {
        let mut defs = Vec::new();
        for text in KIT {
            let l = lines(text, true);
            if let Err(e) = tree(&l, &mut 0, &mut defs, None) {
                // A broken kit is a bug here; its test says so.
                eprintln!("clay kit: {e}");
            }
        }
        defs
    })
}

pub fn kit_text() -> String {
    KIT.concat()
}

/// Settings of a line: words, points and `key=value`.
struct Args<'a> {
    line: &'a Line,
    env: &'a Env,
    flags: Vec<&'a str>,
    points: Vec<&'a str>,
    keys: Vec<(&'a str, &'a str)>,
    /// The places right after `along=`.
    along: Vec<&'a str>,
    used: std::cell::RefCell<Vec<String>>,
}

impl<'a> Args<'a> {
    fn new(line: &'a Line, from: usize, env: &'a Env) -> Args<'a> {
        let mut a = Args {
            line,
            env,
            flags: vec![],
            points: vec![],
            keys: vec![],
            along: vec![],
            used: Default::default(),
        };
        let mut along = false;
        for w in line.words.iter().skip(from) {
            if let Some((k, v)) = w.split_once('=')
                && !w.starts_with(['(', '"'])
                && !k.contains(',')
                && !v.starts_with('=')
                && !k.ends_with(['<', '>', '!'])
            {
                along = k == "along" && v.contains(',');
                if along {
                    a.along.push(v);
                }
                if matches!(k, "ellipse" | "rect") {
                    // An outline by its name stands among the points.
                    a.points.push(w);
                } else {
                    a.keys.push((k, v));
                }
            } else if w.contains(',') && !w.starts_with('"') {
                if along { a.along.push(w) } else { a.points.push(w) }
            } else if let Some(Val::Path(p)) = env.get(w) {
                a.points.extend(p.iter().map(String::as_str));
            } else {
                along = false;
                a.flags.push(w);
            }
        }
        a
    }

    fn raw(&self, key: &str) -> Option<&'a str> {
        self.used.borrow_mut().push(key.into());
        self.keys.iter().rev().find(|k| k.0 == key).map(|k| k.1)
    }

    fn bad<T>(&self, key: &str, e: String) -> Res<T> {
        fault(self.line, format!("{key}: {e}"), "")
    }

    fn nums(&self, key: &str) -> Res<Option<Vec<f32>>> {
        match self.raw(key) {
            Some(v) => numbers(v, self.env).map(Some).or_else(|e| self.bad(key, e)),
            None => Ok(None),
        }
    }

    fn num(&self, key: &str, plain: f32) -> Res<f32> {
        match self.nums(key)? {
            Some(v) if v.len() == 1 => Ok(v[0]),
            Some(_) => self.bad(key, "give one number".into()),
            None => Ok(plain),
        }
    }

    /// Three numbers; one number stands for all three when `spread`.
    fn vec(&self, key: &str, spread: bool) -> Res<Option<Vec3>> {
        match self.nums(key)? {
            Some(v) if v.len() == 3 => Ok(Some(Vec3::new(v[0], v[1], v[2]))),
            Some(v) if v.len() == 1 && spread => Ok(Some(Vec3::splat(v[0]))),
            Some(_) => self.bad(key, "give three numbers: forward,up,right".into()),
            None => Ok(None),
        }
    }

    fn flag(&self, name: &str) -> bool {
        self.used.borrow_mut().push(name.into());
        self.flags.contains(&name)
    }

    fn word(&self, key: &str) -> Option<String> {
        let v = self.raw(key)?;
        Some(match self.env.get(v) {
            Some(Val::Word(w)) => w.clone(),
            _ => v.trim_matches('"').to_string(),
        })
    }

    fn point(&self, p: &str) -> Res<Vec3> {
        match numbers(p, self.env) {
            Ok(v) if v.len() == 3 => Ok(Vec3::new(v[0], v[1], v[2])),
            Ok(_) => self.bad(p, "a place is three numbers: forward,up,right".into()),
            Err(e) => self.bad(p, e),
        }
    }

    fn flat_points(&self) -> Res<Vec<Vec2>> {
        let mut out = Vec::new();
        for p in &self.points {
            if let Some(named) = self.outline(p)? {
                out.extend(named);
                continue;
            }
            match numbers(p, self.env) {
                Ok(v) if v.len() == 2 => out.push(Vec2::new(v[0], v[1])),
                Ok(_) => return self.bad(p, "a point of an outline is two numbers".into()),
                Err(e) => return self.bad(p, e),
            }
        }
        Ok(out)
    }

    /// `ellipse=0.2,0.3` or `rect=0.2,0.3,0.05`: an outline by its name, with
    /// its two full sizes and how round its corners are. Both have the same
    /// number of points from the same place on, so one may turn into the
    /// other.
    fn outline(&self, word: &str) -> Res<Option<Vec<Vec2>>> {
        let Some((name @ ("ellipse" | "rect"), v)) = word.split_once('=') else {
            return Ok(None);
        };
        let v = numbers(v, self.env).or_else(|e| self.bad(name, e))?;
        let (a, b, round) = match v[..] {
            [a] => (a, a, 0.0),
            [a, b] => (a, b, 0.0),
            [a, b, r] if name == "rect" => (a, b, r),
            _ if name == "rect" => return self.bad(name, "two sizes, and how round its corners are: rect=0.3,0.2,0.04".into()),
            _ => return self.bad(name, "one size for a circle or two: ellipse=0.3,0.2".into()),
        };
        if a < 0.0 || b < 0.0 || round < 0.0 {
            return self.bad(name, "sizes cannot be below 0".into());
        }
        let half = Vec2::new(a, b) * 0.5;
        // A little of a corner is always left, so that no two points are one.
        let r = round.clamp(half.min_element() * 0.01, half.min_element());
        let each = 8;
        Ok(Some(
            (0..each * 4)
                .map(|k| {
                    let (q, j) = (k / each, k % each);
                    if name == "ellipse" {
                        return Vec2::from_angle((k as f32 + 0.5) / (each * 4) as f32 * std::f32::consts::TAU) * half;
                    }
                    let way = Vec2::from_angle((q as f32 + j as f32 / (each - 1) as f32) * std::f32::consts::FRAC_PI_2);
                    let side = [Vec2::ONE, Vec2::new(-1.0, 1.0), -Vec2::ONE, Vec2::new(1.0, -1.0)][q];
                    side * (half - Vec2::splat(r)) + way * r
                })
                .collect(),
        ))
    }

    /// Nothing may be left over: a typo must not pass silently.
    fn done(&self, points: bool) -> Res<()> {
        let used = self.used.borrow();
        let mut known: Vec<&str> = used.iter().map(|s| s.as_str()).collect();
        known.sort_unstable();
        known.dedup();
        let left = self
            .keys
            .iter()
            .map(|k| k.0)
            .chain(self.flags.iter().copied())
            .find(|k| !known.contains(k));
        if let Some(k) = left {
            return fault(
                self.line,
                format!("'{}' does not know '{k}'", self.line.words[0]),
                format!("it knows: {}", known.join(" ")),
            );
        }
        if !points && !self.points.is_empty() {
            return fault(
                self.line,
                format!("'{}' has no use for the place {}", self.line.words[0], self.points[0]),
                "name it: at=...",
            );
        }
        Ok(())
    }
}

/// `bend,lean,twist` in degrees: forward +, right +, turning right +.
pub fn turn(v: Vec3) -> Quat {
    Quat::from_rotation_y(-v.z.to_radians()) * Quat::from_rotation_z(-v.x.to_radians()) * Quat::from_rotation_x(v.y.to_radians())
}

/// Turns up to `dir`, keeping the front as much to the front as it can.
pub fn aim(dir: Vec3) -> Quat {
    let up = dir.normalize_or(Vec3::Y);
    Quat::from_rotation_arc(Vec3::Y, up)
}

fn direction(a: &Args, key: &str) -> Res<Option<Vec3>> {
    let Some(w) = a.raw(key) else { return Ok(None) };
    if w.contains(',') {
        return a.vec(key, false);
    }
    let mut v = Vec3::ZERO;
    for d in w.split('+') {
        v += match d {
            "front" | "forward" => Vec3::X,
            "back" => -Vec3::X,
            "up" => Vec3::Y,
            "down" => -Vec3::Y,
            "right" | "out" => Vec3::Z,
            "left" | "in" => -Vec3::Z,
            _ => {
                return a.bad(key, format!("'{d}' is not a direction")).map_err(|e: Fault| Fault {
                    hint: "use front back up down out in (joined with +), or three numbers".into(),
                    ..e
                });
            }
        };
    }
    Ok(Some(v))
}

fn mirror() -> Affine3A {
    Affine3A::from_scale(Vec3::new(1.0, 1.0, -1.0))
}

/// One place a line puts something: frame, copy number, side.
#[derive(Clone, Debug)]
struct Copy {
    frame: Affine3A,
    n: usize,
    side: f32,
}

/// Thin branch ends to put things on: where, and which way they grow, as
/// long as the branches are fine.
type Twigs = [(Vec3, Vec3)];

/// The places in the room that `over=NAME` names.
fn room<'a>(a: &'a Args) -> Option<&'a [String]> {
    match a.env.get(&format!("room {}", a.raw("over")?)) {
        Some(Val::Path(all)) => Some(all),
        _ => None,
    }
}

fn place(text: &str) -> Vec3 {
    let v: Vec<f32> = text.split(',').filter_map(|v| v.parse().ok()).collect();
    if let [x, y, z] = v[..] { Vec3::new(x, y, z) } else { Vec3::ZERO }
}

/// Sets `px py pz` for thing `k` of `n` in a room.
fn put_place(held: Option<&[String]>, e: &mut Env, k: usize, n: usize) {
    if let Some(p) = held.and_then(|h| h.get(k * h.len() / n.max(1))) {
        let p = place(p);
        for (k, v) in [("px", p.x), ("py", p.y), ("pz", p.z)] {
            e.insert(k.into(), Val::Num(v));
        }
    }
}

/// Places in a room at least `apart` from each other and `edge` from its
/// walls, packed closely: each new one lies next to those before it.
fn packed(inside: impl Fn(Vec3) -> f32, (lo, hi): (Vec3, Vec3), apart: f32, edge: f32, seed: u32) -> Vec<Vec3> {
    let size = (hi - lo).max(Vec3::splat(1e-6));
    // Places to choose from, about 7 along `apart`.
    let step = (size.element_product() / 400_000.0).cbrt().max(apart / 7.0);
    let n = (size / step).ceil().as_ivec3().max(glam::IVec3::ONE);
    let mut all: Vec<(Vec3, f32)> = Vec::new();
    for x in 0..n.x {
        for y in 0..n.y {
            for z in 0..n.z {
                let off = |c: i32| crate::noise::hash3(x * 811 + c, y, z, seed);
                let p = lo + (Vec3::new(x as f32, y as f32, z as f32) + Vec3::new(off(1), off(2), off(3))) * size / n.as_vec3();
                if inside(p) >= edge {
                    all.push((p, f32::MAX));
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut next = all
        .iter()
        .map(|p| p.0)
        .min_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(std::cmp::Ordering::Equal));
    while let Some(p) = next {
        out.push(p);
        if out.len() > MAX_COPIES {
            break;
        }
        all.retain_mut(|q| {
            q.1 = q.1.min(q.0.distance(p));
            q.1 >= apart
        });
        next = all.iter().min_by(|a, b| a.1.total_cmp(&b.1)).map(|q| q.0);
    }
    out
}

/// Where copy `k` of `n` lies when they are strewn about: beside `at`,
/// turned, and how large.
fn strewn(a: &Args, twigs: &Twigs, k: usize, n: usize) -> Res<Option<(Vec3, Quat, f32)>> {
    let round = a.flag("round");
    let shell = a.flag("shell");
    let vary = a.num("vary", 0.0)?.clamp(0.0, 0.95);
    let seed = a.num("seed", 1.0)? as i32 as u32;
    let wild = match a.nums("wild")?.as_deref() {
        None => Vec3::new(0.0, 0.0, 180.0),
        Some([w]) => Vec3::new(*w, *w, 180.0),
        Some([b, l, t]) => Vec3::new(*b, *l, *t),
        Some(_) => return a.bad("wild", "give one number, or three: bend,lean,twist".into()),
    };
    if let Some(all) = room(a) {
        let given = a.raw("wild").is_some();
        let own = |c: i32| crate::noise::hash3(k as i32, c, 401, seed) * 2.0 - 1.0;
        let spin = if given {
            turn(wild * Vec3::new(own(5), own(6), own(7)))
        } else {
            Quat::IDENTITY
        };
        // Fewer than fit are spread over all of it.
        let p = place(&all[k * all.len() / n.max(1)]);
        return Ok(Some((p, spin, 1.0 + vary * own(4))));
    }
    let Some(over) = a.raw("over") else {
        if round || shell {
            return a.bad("over", "`round` and `shell` need a size: over=4,2,4".into());
        }
        return Ok(None);
    };
    let rnd = |c: i32| crate::noise::hash3(k as i32, c, 401, seed);
    let both = |c: i32| rnd(c) * 2.0 - 1.0;
    let any = Vec3::new(both(1), both(2), both(3));
    let size = 1.0 + vary * both(4);
    let spin = turn(wild * Vec3::new(both(5), both(6), both(7)));
    if over == "twigs" {
        if twigs.is_empty() {
            return a.bad("over", "there are no twigs yet: put a line `branches ...` before".into());
        }
        let i = ((k as f32 + rnd(8)) * twigs.len() as f32 / n as f32) as usize;
        let (p, way) = twigs[i.min(twigs.len() - 1)];
        let out = (way.normalize_or(Vec3::Y) + any * 0.8 + Vec3::Y * 0.15).normalize_or(Vec3::Y);
        return Ok(Some((p - way * rnd(9), aim(out) * spin, size)));
    }
    let half = match numbers(over, a.env) {
        Ok(v) if v.len() == 3 => Vec3::new(v[0], v[1], v[2]) * 0.5,
        Ok(v) if v.len() == 1 => Vec3::splat(v[0] * 0.5),
        Ok(_) => {
            return a.bad(
                "over",
                "give three sizes: forward,up,right, or `twigs`, or the name of a `room`".into(),
            );
        }
        Err(e) => return a.bad("over", format!("{e}; there is no room of that name before this line either")),
    };
    // Steps that never bunch up nor line up.
    let g = 1.220_744_1_f32;
    let even = |c: i32, step: f32| (crate::noise::hash3(c, 3, 402, seed) + step * k as f32 + 0.3 * rnd(c + 10) / n as f32).fract();
    let u = Vec3::new(even(0, 1.0 / g), even(1, 1.0 / (g * g)), even(2, 1.0 / (g * g * g)));
    if !round && !shell {
        return Ok(Some(((u * 2.0 - 1.0) * half, spin, size)));
    }
    let round_by = |t: f32| Vec2::from_angle(t * std::f32::consts::TAU);
    if half.min_element() <= 0.0 && round {
        // A flat disc.
        let c = round_by(u.x) * u.y.sqrt();
        let v = if half.y <= 0.0 {
            Vec3::new(c.x, 0.0, c.y)
        } else if half.x <= 0.0 {
            Vec3::new(0.0, c.x, c.y)
        } else {
            Vec3::new(c.x, c.y, 0.0)
        };
        return Ok(Some((v * half, spin, size)));
    }
    let y = u.y * 2.0 - 1.0;
    let c = round_by(u.x) * (1.0 - y * y).max(0.0).sqrt();
    let way = Vec3::new(c.x, y, c.y);
    if shell {
        let out = (way / half.max(Vec3::splat(1e-6))).normalize_or(Vec3::Y);
        return Ok(Some((way * half, aim(out) * spin, size)));
    }
    Ok(Some((way * half * u.z.cbrt(), spin, size)))
}

/// A curve through places, close enough together to walk along; one that ends
/// where it starts is closed.
fn walk(pts: &[Vec3]) -> (Vec<Vec3>, bool) {
    let last = pts.len() - 1;
    let closed = last > 2 && pts[0].distance(pts[last]) < 1e-4;
    let n = (480 / pts.len()).clamp(3, 24);
    let mut line: Vec<Vec3> = smooth_line(&pts[..if closed { last } else { last + 1 }], n, closed)
        .into_iter()
        .map(|p| p.0)
        .collect();
    if closed {
        line.push(pts[0]);
    }
    line.dedup_by(|a, b| a.distance_squared(*b) < 1e-14);
    (line, closed)
}

/// The frame at a share `t` of the way along a curve: front looks along it,
/// up stays as near to `up` as it can.
fn follow(line: &[Vec3], closed: bool, t: f32, up: Vec3, level: bool) -> Affine3A {
    let n = line.len();
    let way = |i: usize| {
        let (a, b) = match i {
            0 if closed => (n - 2, 1),
            i if i == n - 1 && closed => (n - 2, 1),
            _ => (i.saturating_sub(1), (i + 1).min(n - 1)),
        };
        (line[b] - line[a]).normalize_or(Vec3::X)
    };
    let all: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    let (mut run, mut at) = (0.0, (n - 2, 1.0));
    for i in 0..n - 1 {
        let l = line[i].distance(line[i + 1]);
        if run + l >= t * all {
            at = (i, ((t * all - run) / l.max(1e-12)).clamp(0.0, 1.0));
            break;
        }
        run += l;
    }
    let (i, k) = at;
    let front = way(i).lerp(way(i + 1), k).normalize_or(way(i));
    // Where the curve never goes straight up, up is up all along it. Else
    // it is carried on from the start without a jump.
    let steep = (0..n).any(|i| way(i).dot(up).abs() > 0.92);
    let mut top = up;
    if steep && !level {
        let first = way(0);
        if first.dot(up).abs() > 0.92 {
            top = if first.dot(up) > 0.0 { -Vec3::X } else { Vec3::X };
            if first.dot(top).abs() > 0.92 {
                top = Vec3::Y;
            }
        }
        let mut was = first;
        for i in 1..=i {
            top = Quat::from_rotation_arc(was, way(i)) * top;
            was = way(i);
        }
        top = Quat::from_rotation_arc(was, front) * top;
    }
    let (x, y) = if level {
        let flat = front - up * front.dot(up);
        (flat.try_normalize().unwrap_or(up.any_orthonormal_vector()), up)
    } else {
        (front, (top - front * top.dot(front)).normalize_or(front.any_orthonormal_vector()))
    };
    let frame = glam::Mat3::from_cols(x, y, x.cross(y));
    Affine3A::from_mat3_translation(frame, line[i].lerp(line[i + 1], k))
}

/// The curve of `along=`: places, or the name of a `path`.
fn along_path(a: &Args) -> Res<Option<(Vec<Vec3>, bool)>> {
    let Some(v) = a.raw("along") else { return Ok(None) };
    let list: Vec<&str> = match a.env.get(v) {
        Some(Val::Path(p)) => p.iter().map(String::as_str).collect(),
        _ if !a.along.is_empty() => a.along.clone(),
        _ => {
            return fault(
                a.line,
                format!("along: there is no path '{v}'"),
                format!("write a line before it: path {v} 0,0,0 0.5,0.2,0 1,0,0, or give the places: along=0,0,0 1,0,0"),
            );
        }
    };
    if list.len() < 2 {
        return a.bad("along", "a way has two or more places".into());
    }
    let pts = list.iter().map(|p| a.point(p)).collect::<Res<Vec<_>>>()?;
    let (line, closed) = walk(&pts);
    if line.len() < 2 {
        return a.bad("along", "its places are all the same".into());
    }
    Ok(Some((line, closed)))
}

/// `at turn aim scale pair copies step grow ring axis over`: where a shape,
/// a part or a kit piece goes, as many times as it says, or only copy `one`.
fn placing(a: &Args, twigs: &Twigs, one: Option<usize>) -> Res<(Vec<Copy>, usize)> {
    let at = a.vec("at", false)?.unwrap_or(Vec3::ZERO);
    let mut q = Quat::IDENTITY;
    if let Some(d) = direction(a, "aim")? {
        q = aim(d);
    }
    if let Some(t) = a.vec("turn", false)? {
        q *= turn(t);
    }
    let scale = a.vec("scale", true)?.unwrap_or(Vec3::ONE);
    if scale.min_element() <= 0.0 {
        return a.bad("scale", "must be more than 0".into());
    }
    let held = room(a).map_or(1, <[String]>::len);
    let copies = a.num("copies", held as f32)?;
    if room(a).is_some() && copies > held as f32 {
        return a.bad(
            "copies",
            format!("the room holds {held} places: ask for fewer, or make `apart=` smaller"),
        );
    }
    let ring = a.num("ring", 0.0)?;
    let most = 0.0..=MAX_COPIES as f32;
    if !most.contains(&copies) || !most.contains(&ring) {
        return a.bad("copies", format!("at most {MAX_COPIES}"));
    }
    let step = a.vec("step", false)?.unwrap_or(Vec3::ZERO);
    let twist = a.vec("spin", false)?.unwrap_or(Vec3::ZERO);
    let grow = a.num("grow", 1.0)?;
    let pair = a.flag("pair");
    let axis = direction(a, "axis")?.unwrap_or(Vec3::Y).normalize_or(Vec3::Y);
    a.flag("land");
    a.raw("land");
    let along = along_path(a)?;
    let up = direction(a, "up")?;
    let level = a.flag("level");
    if along.is_none() && (up.is_some() || level) {
        return a.bad(if level { "level" } else { "up" }, "goes with along=".into());
    }
    if along.is_some()
        && let Some(k) = a.keys.iter().find(|k| matches!(k.0, "ring" | "step" | "over"))
    {
        return a.bad(k.0, "along= says already where the copies go: leave one of the two out".into());
    }
    let count = if ring >= 1.0 { ring } else { copies }.round() as usize;
    let mut out = Vec::new();
    for i in one.map_or(0..count, |i| i..(i + 1).min(count)) {
        let k = i as f32;
        let f = if let Some((off, way, size)) = strewn(a, twigs, i, count)? {
            Affine3A::from_scale_rotation_translation(scale * size, way * q, at + off)
        } else if let Some((line, closed)) = &along {
            // From end to end; around a closed way there is no last one.
            let t = match (count, closed) {
                (n, true) => k / n as f32,
                (1, _) => 0.5,
                (n, _) => k / (n - 1) as f32,
            };
            follow(line, *closed, t, up.unwrap_or(Vec3::Y).normalize_or(Vec3::Y), level)
                * Affine3A::from_scale_rotation_translation(scale * grow.max(0.01).powf(k), turn(twist * k) * q, at)
        } else if ring >= 1.0 {
            // Around the middle of the part: `at` is the first one.
            Affine3A::from_quat(Quat::from_axis_angle(axis, k * std::f32::consts::TAU / ring))
                * Affine3A::from_scale_rotation_translation(scale, q, at + step * k)
        } else {
            let turned = turn(twist * k) * q;
            Affine3A::from_scale_rotation_translation(scale * grow.max(0.01).powf(k), turned, at + step * k)
        };
        for side in if pair { &[1.0, -1.0][..] } else { &[0.0] } {
            out.push(Copy {
                frame: if *side < 0.0 { mirror() * f } else { f },
                n: i + 1,
                side: *side,
            });
        }
    }
    Ok((out, count))
}

/// In a line with copies `n` and `i` are the number of the copy: a `let` of
/// the same name would be lost without a word.
fn own_number(line: &Line, env: &Env, name: &str) -> Res<()> {
    let used = |w: &String| {
        let v = match w.split_once('=') {
            Some(("copies" | "ring", _)) if name == "n" => return false,
            Some((_, v)) => v,
            None => w,
        };
        !w.starts_with('"') && v.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|t| t == name)
    };
    if !env.contains_key(&format!("let {name}")) || !line.words.iter().skip(1).any(used) {
        return Ok(());
    }
    let what = if name == "side" {
        "the side, 1 or -1"
    } else {
        "the number of the copy"
    };
    fault(
        line,
        format!("'{name}' is {what} in a line that makes several, but the text also has `let {name}`"),
        format!("give your own number another name, for example: let my_{name} = 5"),
    )
}

/// Like [`placing`], with `i` (from 0), `n` (from 1) and `side` worked out
/// anew for every copy.
fn placing_each(line: &Line, from: usize, env: &Env, known: &[&str], twigs: &Twigs) -> Res<(Vec<Copy>, usize)> {
    let mut first = env.clone();
    for (k, v) in [("i", 0.0), ("n", 1.0)] {
        first.entry(k.into()).or_insert(Val::Num(v));
    }
    let whole = Args::new(line, from, env);
    let held = room(&whole);
    put_place(held, &mut first, 0, 1);
    let a = Args::new(line, from, &first);
    let (all, count) = placing(&a, twigs, None)?;
    a.used.borrow_mut().extend(known.iter().map(|k| k.to_string()));
    a.done(false)?;
    let paired = all.iter().any(|c| c.side != 0.0);
    if count < 2 && !paired {
        return Ok((all, count));
    }
    if count > 1 {
        own_number(line, env, "n")?;
        own_number(line, env, "i")?;
    }
    if paired {
        own_number(line, env, "side")?;
    }
    let mine = env.contains_key("let n");
    let mut out = Vec::with_capacity(all.len());
    for (at, c) in all.iter().enumerate() {
        let mut e = env.clone();
        if count > 1 {
            e.insert("i".into(), Val::Num(c.n as f32 - 1.0));
            if !mine {
                e.insert("n".into(), Val::Num(c.n as f32));
            }
        } else {
            e.entry("n".into()).or_insert(Val::Num(1.0));
            e.entry("i".into()).or_insert(Val::Num(0.0));
        }
        if paired {
            e.insert("side".into(), Val::Num(c.side));
        }
        put_place(held, &mut e, c.n - 1, count);
        let (v, _) = placing(&Args::new(line, from, &e), twigs, Some(c.n - 1))?;
        if let Some(c) = v.into_iter().nth(if paired { at % 2 } else { 0 }) {
            out.push(c);
        }
    }
    Ok((out, count))
}

const PLACE_KEYS: &[&str] = &[
    "at", "turn", "aim", "scale", "copies", "ring", "step", "spin", "grow", "axis", "melt", "detail", "care", "over", "vary", "wild",
    "seed", "land", "along", "up", "wrap",
];

/// Words of a line that lays camouflage on what it makes.
const CAMO_KEYS: &[&str] = &["camo", "camo_size", "camo_amount", "camo_ragged", "camo_pixels", "camo_seed"];
/// Which colours of a whole piece take it.
const CAMO_ON: &[&str] = &["camo_only", "camo_not"];

/// Whether a word of a `part` or `use` line is about where and how the piece
/// is put, and not a setting of its own. `takes`: the settings it has.
fn is_place(k: &str, takes: &[&str]) -> bool {
    if k == "seed" || CAMO_KEYS.contains(&k) || CAMO_ON.contains(&k) {
        return !takes.contains(&k);
    }
    PLACE_KEYS.contains(&k)
}

/// Reads `camo=woodland camo_size=0.4` and its like. `bring`: a camouflage
/// with a name brings its first colour too. `get` finds a colour.
fn camo_of(a: &Args, bring: bool, get: impl Fn(&str) -> Res<Vec3>) -> Res<Option<Arc<Camo>>> {
    const HOW: &str = "camo=woodland (or jungle desert urban snow digital none), or 1 to 5 colours of your own: camo=#4f5c36,#5c432b";
    let Some(said) = a.word("camo") else {
        if let Some(k) = a.keys.iter().find(|k| CAMO_KEYS.contains(&k.0)) {
            return fault(a.line, format!("{} goes with camo=", k.0), HOW);
        }
        return Ok(None);
    };
    let mut c = match said.as_str() {
        "none" => Camo::new(None, vec![]),
        "digital" => Camo {
            pixels: -1.0,
            ..Camo::named("woodland", bring).unwrap_or_else(|| Camo::new(None, vec![]))
        },
        one => match Camo::named(one, bring) {
            Some(c) => c,
            None => {
                let all = one.split(',').map(&get).collect::<Res<Vec<Vec3>>>();
                let all = all.or_else(|e| fault(a.line, format!("camo: {}", e.message), HOW))?;
                if all.len() > crate::camo::MOST {
                    return fault(a.line, format!("camo: at most {} colours", crate::camo::MOST), HOW);
                }
                Camo::new(None, all)
            }
        },
    };
    let more = |key: &str| -> Res<Option<f32>> {
        match a.nums(key)?.as_deref() {
            None => Ok(None),
            Some([v]) if *v > 0.0 => Ok(Some(*v)),
            _ => a.bad(key, "metres, more than 0".into()),
        }
    };
    c.size = more("camo_size")?;
    c.pixels = more("camo_pixels")?.unwrap_or(c.pixels);
    for (key, v) in [("camo_amount", &mut c.amount), ("camo_ragged", &mut c.ragged)] {
        *v = a.num(key, *v)?;
        if !(0.0..=1.0).contains(v) {
            return a.bad(key, "from 0 to 1".into());
        }
    }
    c.seed = a.num("camo_seed", 1.0)? as i32 as u32;
    Ok(Some(Arc::new(c)))
}

pub const SHAPES: &[&str] = &[
    "ball", "box", "cyl", "tube", "lathe", "plate", "ring", "hull", "stone", "loft", "fin", "text", "skin", "real", "line", "seam",
];

/// `pick(2,red,white,blue)` is blue: a name by its number from a list, from
/// 0 and around again. `red,white,blue` goes by the number of the copy.
fn pick(text: &str, env: &Env) -> Result<Option<String>, String> {
    let (nth, list) = match text.strip_prefix("pick(").and_then(|t| t.strip_suffix(')')) {
        Some(inner) => {
            let mut all = split(inner, ',');
            let nth = number(all.remove(0), env)?;
            if all.is_empty() {
                return Err("pick() has nothing to pick from".into());
            }
            (nth, all)
        }
        None if text.contains(',') => (
            match env.get("i") {
                Some(Val::Num(i)) => *i,
                _ => 0.0,
            },
            split(text, ','),
        ),
        None => return Ok(None),
    };
    let name = list[(nth.round() as i64).rem_euclid(list.len() as i64) as usize];
    Ok(Some(match env.get(name) {
        Some(Val::Word(w)) => w.clone(),
        _ => name.to_string(),
    }))
}

/// How far a line or an inlay stands out: `by=`, or `carve=` metres in.
fn carved(a: &Args, usual: f32) -> Res<f32> {
    let Some(v) = a.nums("carve")? else { return a.num("by", usual) };
    match v[..] {
        [v] if v > 0.0 && a.raw("by").is_none() => Ok(-v),
        [v] if v > 0.0 => a.bad("carve", "is the same as by= below 0: write one of them".into()),
        _ => a.bad("carve", "how deep it is cut into the skin, more than 0 metres: carve=0.003".into()),
    }
}

/// How high the shoes are that somebody wears: of the last such line.
fn heels(nodes: &[Node], env: &Env) -> Option<f32> {
    let mut high = None;
    for n in nodes {
        let Node::Line(l) = n else { continue };
        let kind = l.words.get(1).map(String::as_str);
        if l.words[0] != "wear" || !matches!(kind, Some("heels" | "boots" | "sandals")) {
            continue;
        }
        let said = l.words.iter().find_map(|w| w.strip_prefix("high="));
        // What is wrong with the number is said at its own line.
        let said = said.and_then(|v| number(v, env).ok()).map(|v| v.clamp(0.0, 0.12));
        high = said.or((kind == Some("heels")).then_some(HEELS)).or(high);
    }
    high.filter(|h| *h > 0.0)
}

/// Metres, of `wear heels`.
pub const HEELS: f32 = 0.07;

impl Reader {
    /// A colour by its name or number, without adding it to the model.
    fn tone(&self, line: &Line, name: &str, env: &Env) -> Res<Vec3> {
        let name = match env.get(name) {
            Some(Val::Word(w)) => w.as_str(),
            _ => name,
        };
        let known = || self.model.colours.iter().find(|c| c.name == name).map(|c| c.rgb);
        match hex(name).or_else(known) {
            Some(c) => Ok(c),
            None => fault(line, format!("'{name}' is not a colour"), "use #rrggbb or a colour named before"),
        }
    }

    /// Camouflage on a whole part or piece, and which colours take it.
    fn camo_over(&self, a: &Args, env: &Env) -> Res<Option<Over>> {
        let camo = camo_of(a, true, |c| self.tone(a.line, c, env))?;
        let list = |key: &str| -> Res<Vec<String>> {
            let Some(said) = a.word(key) else { return Ok(vec![]) };
            if camo.is_none() {
                return a.bad(key, "goes with camo=".into());
            }
            let name = |n: &str| match env.get(n) {
                Some(Val::Word(w)) => w.clone(),
                _ => n.to_string(),
            };
            Ok(said.split(',').map(name).collect())
        };
        let (only, but) = (list("camo_only")?, list("camo_not")?);
        Ok(camo.map(|camo| Over { camo, only, but }))
    }

    /// The colours that camouflage names must be there.
    fn camo_known(&self, over: &Over, line: usize) -> Res<()> {
        let there = |n: &&String| !self.model.colours.iter().any(|c| c.name == **n);
        match over.only.iter().chain(&over.but).find(there) {
            None => Ok(()),
            Some(n) => Err(Fault {
                line,
                message: format!("camo_only and camo_not name colours, and there is none called '{n}'"),
                hint: format!(
                    "there are: {}",
                    self.model.colours.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" ")
                ),
            }),
        }
    }

    /// Lays the camouflage of the parts on their shapes.
    fn camo_parts(&mut self) -> Res<()> {
        for p in &self.model.parts {
            if let Some(over) = &p.camo {
                self.camo_known(over, p.line)?;
            }
        }
        self.model.camo_parts();
        Ok(())
    }

    fn colour(&mut self, line: &Line, name: &str, env: &Env) -> Res<usize> {
        let picked = pick(name, env).or_else(|e| fault(line, e, "for example: color=pick(i,red,white,blue)"))?;
        let name = picked.as_deref().unwrap_or(name);
        let name = match env.get(name) {
            Some(Val::Word(w)) => w.clone(),
            _ => name.to_string(),
        };
        if let Some(i) = self.model.colours.iter().position(|c| c.name == name) {
            return Ok(i);
        }
        if let Some(rgb) = hex(&name) {
            self.model.colours.push(Colour::plain(&name, rgb));
            return Ok(self.model.colours.len() - 1);
        }
        let names: Vec<&str> = self.model.colours.iter().map(|c| c.name.as_str()).collect();
        fault(
            line,
            format!("there is no colour '{name}'"),
            format!("add a line: color {name} #aa8866 (there are: {})", names.join(" ")),
        )
    }

    fn set_colour(&mut self, line: &Line, env: &Env) -> Res<()> {
        let Some(name) = line.words.get(1) else {
            return fault(line, "a color needs a name and a value", "for example: color skin #c98b6b");
        };
        // A piece's colours are only a proposal.
        if (line.kit || self.depth > 0) && self.own.contains(name) {
            return Ok(());
        }
        let a = Args::new(line, 2, env);
        let get = |w: &str| -> Res<Vec3> {
            if let Some(c) = hex(w) {
                return Ok(c);
            }
            let w = match env.get(w) {
                Some(Val::Word(x)) => x.as_str(),
                _ => w,
            };
            if let Some(c) = hex(w).or_else(|| self.model.colours.iter().find(|c| c.name == w).map(|c| c.rgb)) {
                return Ok(c);
            }
            fault(line, format!("'{w}' is not a colour"), "use #rrggbb or a colour named before")
        };
        let Some(base) = a.flags.first() else {
            return fault(line, "a color needs a value", format!("for example: color {name} #c98b6b"));
        };
        let mut c = Colour::plain(name, get(base)?);
        a.used.borrow_mut().push(base.to_string());
        if let Some(to) = a.word("to") {
            let along = match a.word("along").as_deref() {
                None | Some("up") => Along::Up,
                Some("down") => Along::Down,
                Some("front") => Along::Front,
                Some("back") => Along::Back,
                Some("out") => Along::Out,
                Some("tip") => Along::Tip,
                Some(w) => return fault(line, format!("along={w} is not a direction"), "use up down front back out tip"),
            };
            c.to = Some((get(&to)?, along));
        }
        c.rough = a.num("rough", c.rough)?.clamp(0.0, 1.0);
        c.metal = a.num("metal", 0.0)?.clamp(0.0, 1.0);
        c.glow = a.num("glow", 0.0)?.clamp(0.0, 1.0);
        c.clear = a.num("clear", 0.0)?;
        if !(0.0..=1.0).contains(&c.clear) {
            return a.bad("clear", "from 0, solid, to 1, not there at all; glass is 0.7".into());
        }
        if c.clear > 0.0 && c.metal > 0.5 {
            return a.bad("clear", "metal cannot be see-through: leave out metal=".into());
        }
        if a.raw("mirror").is_some() {
            c.mirror = a.num("mirror", 0.0)?;
            if c.metal <= 0.5 && c.clear <= 0.0 || !(0.0..=1.0).contains(&c.mirror) {
                return a.bad(
                    "mirror",
                    "goes with metal=1 or clear=: from 0, one plain tone, to 1, strong lights in it".into(),
                );
            }
        }
        if let Some(w) = a.word("lines") {
            c.lines = Some(get(&w)?);
        }
        if let Some(d) = direction(&a, "run")? {
            c.run = Some(d.abs().max_position());
        }
        if let Some(s) = a.word("surface") {
            let Some(k) = SURFACES.iter().find(|k| k.0 == s) else {
                let all: Vec<&str> = SURFACES.iter().map(|k| k.0).collect();
                return fault(line, format!("there is no surface '{s}'"), format!("there are: {}", all.join(" ")));
            };
            c.surface = k.1;
        }
        c.sized = a.raw("size").is_some();
        c.size = a.num("size", c.surface.usual())?.max(2e-4);
        c.deep = a.raw("depth").is_some();
        c.depth = a.num("depth", c.size * 0.12)?.max(0.0);
        for key in ["length", "lie", "sheen"] {
            if a.raw(key).is_some() && c.surface != Surface::Fur {
                return a.bad(
                    key,
                    "goes with surface=fur: how long its hairs are, how flat they lie, and how much they shine".into(),
                );
            }
        }
        if a.raw("length").is_some() {
            c.length = Some(a.num("length", 0.0)?).filter(|l| *l > 0.0);
            if c.length.is_none() {
                return a.bad("length", "of a hair in metres, more than 0: length=0.02".into());
            }
        }
        c.lie = a.num("lie", c.lie)?;
        if !(0.0..=1.0).contains(&c.lie) {
            return a.bad("lie", "from 0, upright, to 1, flat on the skin".into());
        }
        if a.raw("sheen").is_some() {
            c.sheen = Some(a.num("sheen", 0.0)?);
            if !c.sheen.is_some_and(|s| (0.0..=1.0).contains(&s)) {
                return a.bad("sheen", "from 0, dull, to 1, a glossy coat".into());
            }
        }
        for (word, kind) in [("spots", Marks::Spots), ("stripes", Marks::Stripes), ("patches", Marks::Patches)] {
            if let Some(m) = a.word(word) {
                c.marks = Some((
                    kind,
                    get(&m)?,
                    a.num("every", 0.1)?.max(1e-3),
                    a.num("amount", 0.4)?.clamp(0.0, 1.0),
                ));
            }
        }
        c.camo = camo_of(&a, false, get)?;
        a.done(false)?;
        match self.model.colours.iter_mut().find(|x| x.name == *name) {
            Some(x) => *x = c,
            None => self.model.colours.push(c),
        }
        Ok(())
    }

    fn set_style(&mut self, line: &Line, env: &Env) -> Res<()> {
        let a = Args::new(line, 1, env);
        if let Some(n) = a.flags.first() {
            let Some(s) = style::style(n) else {
                let all: Vec<&str> = style::styles().iter().map(|s| s.name.as_str()).collect();
                return fault(
                    line,
                    format!("there is no style '{n}'"),
                    format!("there are: {}; or set one yourself: style heads=4 round=0.02", all.join(" ")),
                );
            };
            self.model.style = s.clone();
        }
        for (k, v) in &a.keys {
            let v = number(v, env).or_else(|e| a.bad(k, e))?;
            if !self.model.style.set(k, v) {
                let all: Vec<&str> = style::KEYS.iter().map(|k| k.0).collect();
                return fault(line, format!("a style has no '{k}'"), format!("it has: {}", all.join(" ")));
            }
        }
        for (k, v) in style::KEYS.iter().zip(self.model.style.values) {
            self.globals.insert(format!("style_{}", k.0), Val::Num(v));
        }
        Ok(())
    }

    /// Parts called `name`, as seen from inside `scope`.
    fn find(&self, name: &str, scope: &Scope) -> Vec<usize> {
        let parts = &self.model.parts;
        let full = full_name(name, scope);
        if scope.base.is_some() || scope.since > 0 {
            let v: Vec<usize> = (scope.since..parts.len()).filter(|&i| matches(&parts[i], &full)).collect();
            if !v.is_empty() {
                return v;
            }
        }
        (0..parts.len()).filter(|&i| matches(&parts[i], name)).collect()
    }

    fn add_part(
        &mut self,
        line: &Line,
        stem: &str,
        index: String,
        side: &'static str,
        parent: Option<usize>,
        frame: Affine3A,
    ) -> Res<usize> {
        let called = |index: &str| {
            if side.is_empty() {
                format!("{stem}{index}")
            } else {
                format!("{stem}{index}_{side}")
            }
        };
        let taken = |n: &str| self.model.parts.iter().any(|p| p.name == n);
        let mut index = index;
        // The same kit piece used twice on a part: number the second.
        if line.kit && self.depth > 0 && taken(&called(&index)) {
            index = (2..)
                .map(|k| if index.is_empty() { k.to_string() } else { format!("{index}_{k}") })
                .find(|i| !taken(&called(i)))
                .unwrap_or(index);
        }
        let name = called(&index);
        if self.model.parts.iter().any(|p| p.name == name) {
            return fault(
                line,
                format!("there already is a part '{name}'"),
                "use another name, or add shapes to it with: to NAME",
            );
        }
        if self.model.parts.len() >= MAX_PARTS {
            return fault(line, format!("more than {MAX_PARTS} parts"), "use fewer copies");
        }
        self.model.parts.push(Part {
            name,
            stem: stem.into(),
            index,
            side,
            parent,
            frame,
            cling: false,
            melt: 0.0,
            detail: 1.0,
            care: parent.map_or(1.0, |p| self.model.parts[p].care),
            camo: None,
            line: if line.kit { 0 } else { line.n },
        });
        Ok(self.model.parts.len() - 1)
    }

    fn part(&mut self, line: &Line, env: &Env, scope: &Scope) -> Res<Vec<Here>> {
        let Some(name) = line.words.get(1).filter(|n| !n.contains('=')) else {
            return fault(line, "a part needs a name", "for example: part head on neck at=0,0.1,0");
        };
        if !name.trim_start_matches('~').chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return fault(line, format!("'{name}' cannot be a part's name"), "use letters, numbers and _");
        }
        // `on NAME` or `on=NAME`
        let mut l = line.clone();
        if let Some(i) = l.words.iter().position(|w| w == "on")
            && i + 1 < l.words.len()
        {
            let w = l.words.remove(i + 1);
            l.words[i] = format!("on={w}");
        }
        // `in hand_r`: on the hand, where it closes.
        let mut grasp = None;
        if let Some(i) = l.words.iter().position(|w| w == "in") {
            let word = l.words.get(i + 1).cloned().unwrap_or_default();
            grasp = match self.which(line, &word)?[..] {
                [k] => Some(k),
                _ => return fault(line, "one thing goes into one hand", "for example: part staff in hand_r"),
            };
            l.words.remove(i + 1);
            l.words[i] = format!("on={word}");
            if l.words.iter().any(|w| w == "pair" || w.starts_with("copies=")) {
                return fault(line, "one thing goes into one hand", "write a part for each hand");
            }
        }
        let kind = l.words.iter().find_map(|w| w.strip_prefix("is=")).map(str::to_string);
        // Settings for the kit piece go to it.
        let mut call = Line {
            words: vec![],
            ..l.clone()
        };
        if let Some(k) = &kind {
            let def = self.def(&l, k)?;
            let takes: Vec<&str> = def.params.iter().map(|p| p.0.as_str()).collect();
            let (mine, theirs): (Vec<String>, Vec<String>) = l.words[2..].iter().cloned().partition(|w| {
                let k = w.split('=').next().unwrap_or("");
                !w.contains('=') || w.contains(',') && !takes.contains(&k) || is_place(k, &takes) || k == "is" || k == "on"
            });
            call.words = theirs;
            l.words.truncate(2);
            l.words.extend(mine);
        }
        let a = Args::new(&l, 2, env);
        a.raw("is");
        let parents: Vec<Option<usize>> = match a.raw("on") {
            Some(p) => {
                let v = self.find(p, scope);
                if v.is_empty() {
                    let mut all: Vec<&str> = self.model.parts.iter().map(|p| p.name.as_str()).collect();
                    all.truncate(60);
                    return fault(
                        line,
                        format!("there is no part '{p}' to put '{name}' on"),
                        format!("parts so far: {}", all.join(" ")),
                    );
                }
                v.into_iter().map(Some).collect()
            }
            None => vec![scope.base],
        };
        if !line.kit {
            if let (None, Some((before, deep, inside))) = (a.raw("on"), &self.last)
                && *inside == self.depth
                && line.deep > *deep
                && before != name
            {
                let on = scope
                    .base
                    .map_or("the model itself".into(), |b| format!("'{}'", self.model.parts[b].name));
                let note = format!(
                    "line {}: part '{name}' is written under '{before}' but has no `on`, so it hangs on {on}. If it belongs to '{before}': part {name} on {before} ...",
                    line.n
                );
                if !self.model.notes.contains(&note) {
                    self.model.notes.push(note);
                }
            } else {
                self.last = Some((name.clone(), line.deep, self.depth));
            }
        }
        let stem = full_name(name, scope);
        let mut out = Vec::new();
        for (pi, parent) in parents.iter().enumerate() {
            let mut env = env.clone();
            let (mut index, mut side) = (String::new(), "");
            if let Some(p) = parent {
                let p = &self.model.parts[*p];
                index = p.index.clone();
                side = p.side;
                env.insert(
                    "n".into(),
                    Val::Num(index.split('_').next_back().and_then(|s| s.parse().ok()).unwrap_or(1.0)),
                );
                env.insert(
                    "side".into(),
                    Val::Num(match side {
                        "r" => 1.0,
                        "l" => -1.0,
                        _ => 0.0,
                    }),
                );
            }
            env.entry("n".into()).or_insert(Val::Num(1.0));
            env.entry("i".into()).or_insert(Val::Num(0.0));
            let a = Args {
                env: &env,
                line: a.line,
                flags: a.flags.clone(),
                points: a.points.clone(),
                keys: a.keys.clone(),
                along: a.along.clone(),
                used: a.used.clone(),
            };
            let melt = a.num("melt", 0.0)?;
            let detail = a.num("detail", 1.0)?.clamp(0.2, 8.0);
            let care = a.num("care", 0.0)?.clamp(0.0, 8.0);
            let _ = pi;
            let base = match (parent, scope.base) {
                // On the piece itself: in the frame the piece was put in.
                (p, b) if *p == b => scope.frame,
                (Some(p), _) => self.model.parts[*p].frame,
                (None, _) => scope.frame,
            };
            let base = match grasp {
                Some(_) => base * crate::limbs::grip(&self.model, 0.03),
                None => base,
            };
            let cling = a.flag("cling");
            let camo = self.camo_over(&a, &env)?;
            let known = [&["is", "on", "melt", "detail", "care", "cling"], CAMO_KEYS, CAMO_ON].concat();
            let (mut places, count) = placing_each(&l, 2, &env, &known, &self.twigs_in(base))?;
            if let Some(on) = self.landing(&a)? {
                self.land(base, &mut places, &on);
            }
            // Easily missed: one more pair on each side doubles what is there.
            if !side.is_empty() && a.flag("pair") && !line.kit {
                self.notes_pair(line, &stem, *parent, parents.len() * count * 2);
            }
            for c in places {
                let mut ix = index.clone();
                let mut sd = side;
                let mut extra = String::new();
                if c.side != 0.0 {
                    let s = if c.side > 0.0 { "r" } else { "l" };
                    if sd.is_empty() {
                        sd = s;
                    } else {
                        // A pair on something that is on one side already.
                        extra = if c.side > 0.0 { "a".into() } else { "b".into() };
                    }
                }
                if count > 1 {
                    ix = if ix.is_empty() { c.n.to_string() } else { format!("{ix}_{}", c.n) };
                }
                ix.push_str(&extra);
                let id = self.add_part(line, &stem, ix, sd, *parent, base * c.frame)?;
                self.model.parts[id].melt = melt;
                self.model.parts[id].cling = cling || parent.is_some_and(|p| self.model.parts[p].cling);
                self.model.parts[id].detail = detail;
                self.model.parts[id].camo = camo.clone();
                if care > 0.0 {
                    self.model.parts[id].care = care;
                }
                out.push(Here {
                    part: id,
                    frame: base * c.frame,
                    n: c.n as f32,
                    of: count as f32,
                    side: if c.side != 0.0 {
                        c.side
                    } else {
                        match sd {
                            "r" => 1.0,
                            "l" => -1.0,
                            _ => 0.0,
                        }
                    },
                    own: vec![],
                });
            }
        }
        if let (Some(hand), Some(h)) = (grasp, out.first()) {
            self.held(line, h.part, hand)?;
        }
        if let Some(k) = kind {
            for h in &out {
                let mut env = with_here(env, h);
                if h.of > 1.0 {
                    env.insert("i".into(), Val::Num(h.n - 1.0));
                }
                env.entry("i".into()).or_insert(Val::Num(0.0));
                let params = self.params(line, &call, &k, &env)?;
                self.call(line, &k, params, h.part, h.frame, stem.clone())?;
            }
        }
        Ok(out)
    }

    fn def(&self, line: &Line, name: &str) -> Res<Def> {
        if let Some(d) = self.defs.get(name) {
            return Ok(d.clone());
        }
        let mut all: Vec<&str> = self.defs.keys().map(|s| s.as_str()).collect();
        all.sort_unstable();
        fault(
            line,
            format!("there is no '{name}' in the kit or in this text"),
            format!("there are: {}", all.join(" ")),
        )
    }

    fn params(&self, line: &Line, call: &Line, name: &str, env: &Env) -> Res<Env> {
        let def = self.def(line, name)?;
        let mut out = self.globals.clone();
        if matches!(def.body.first(), Some(Node::Line(l) | Node::For(l, _) | Node::If(l, ..) | Node::Figure(l, _)) if l.kit) {
            // The kit counts its own copies.
            for k in ["n", "of", "side", "i"] {
                out.remove(&format!("let {k}"));
            }
        }
        for k in ["n", "of", "side"] {
            if let Some(v) = env.get(k) {
                out.insert(k.into(), v.clone());
            }
        }
        let given: Vec<(&str, &str)> = call.words.iter().filter_map(|w| w.split_once('=')).collect();
        if let Some(w) = call.words.iter().find(|w| !w.contains('=')) {
            return fault(line, format!("'{name}' does not know '{w}'"), "its settings look like name=value");
        }
        if let Some((k, _)) = given.iter().find(|g| !def.params.iter().any(|p| p.0 == g.0)) {
            let all: Vec<String> = def.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
            return fault(
                line,
                format!("'{name}' does not know '{k}'"),
                format!("it takes: {}", all.join(" ")),
            );
        }
        let value = |v: &str, env: &Env| -> Val {
            if v.starts_with("pick(")
                && let Ok(Some(w)) = pick(v, env)
            {
                return number(&w, env).map_or(Val::Word(w), Val::Num);
            }
            match number(v, env) {
                Ok(n) => Val::Num(n),
                Err(_) => match env.get(v) {
                    Some(x) => x.clone(),
                    None => Val::Word(v.trim_matches('"').into()),
                },
            }
        };
        for (k, plain) in &def.params {
            let v = match given.iter().rev().find(|g| g.0 == k) {
                Some((_, v)) => {
                    let x = value(v, env);
                    // A sum that does not work out is a mistake, not a word.
                    if let Val::Word(w) = &x
                        && !v.starts_with('"')
                        && !env.contains_key(*v)
                        && !w.starts_with('#')
                        && !w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        return fault(line, format!("{k}: {}", number(v, env).err().unwrap_or_default()), "");
                    }
                    x
                }
                None => value(plain, &out),
            };
            if matches!(k.as_str(), "n" | "of" | "side") {
                out.insert(format!("let {k}"), Val::Num(1.0));
            }
            out.insert(k.clone(), v);
        }
        Ok(out)
    }

    fn call(&mut self, line: &Line, name: &str, env: Env, part: usize, frame: Affine3A, prefix: String) -> Res<()> {
        let def = self.def(line, name)?;
        self.depth += 1;
        if self.depth > 24 {
            return fault(line, format!("'{name}' uses itself without end"), "");
        }
        let scope = Scope {
            prefix,
            base: Some(part),
            frame,
            since: self.model.parts.len(),
        };
        let mut env = env;
        let mut here = vec![Here {
            part,
            frame,
            n: 1.0,
            of: 1.0,
            side: 0.0,
            own: vec![],
        }];
        if let Some(Val::Num(s)) = env.get("side") {
            here[0].side = *s;
        }
        if let Some(Val::Num(s)) = env.get("n") {
            here[0].n = *s;
        }
        self.pieces += 1;
        self.within.push(self.pieces);
        let was = self.at;
        if !line.kit {
            self.at = line.n;
        }
        let first = self.model.items.len();
        let r = self.run(&def.body, &mut env, &scope, &mut here);
        self.at = was;
        if let Some(piece) = self.within.pop() {
            self.let_out(line, name, &def, first, piece);
        }
        self.depth -= 1;
        // Say where in the text it was called, not where in the kit.
        r.map_err(|e| if e.line == 0 && !line.kit { Fault { line: line.n, ..e } } else { e })
    }

    /// Paint, lines and strokes of a piece work on its own shapes. Those
    /// that stand before any shape of it have none to work on: they go onto
    /// the skin of the part that uses the piece.
    fn let_out(&mut self, line: &Line, name: &str, def: &Def, first: usize, piece: u32) {
        let first = first.min(self.model.items.len());
        let mine = &mut self.model.items[first..];
        let mut solid: Vec<usize> = Vec::new();
        let mut lost = None;
        for k in 0..mine.len() {
            if mine[k].op == Op::Add {
                solid.push(mine[k].part);
            } else if !solid.contains(&mine[k].part) {
                mine[k].within.retain(|w| *w != piece);
            } else if lost.is_none() {
                let (a, b) = mine[k].bounds();
                let room = (b - a).max_element() * 0.1;
                let part = mine[k].part;
                let meets = |o: &Item| {
                    let (c, d) = o.bounds();
                    o.op == Op::Add && o.part == part && (a - room).cmple(d).all() && (b + room).cmpge(c).all()
                };
                if !mine[..k].iter().any(meets) {
                    lost = Some(mine[k].line);
                }
            }
        }
        let kit = matches!(def.body.first(), Some(Node::Line(l) | Node::For(l, _) | Node::If(l, ..) | Node::Figure(l, _)) if l.kit);
        if let (Some(n), false) = (lost, kit) {
            let note = format!(
                "line {n}: this touches none of the shapes above it in '{name}' (used in line {}), and in a piece with shapes it works on those alone. Write it before the first shape of the piece, or in a `def` without shapes: then it works on the part that uses it",
                line.n
            );
            if !self.model.notes.contains(&note) {
                self.model.notes.push(note);
            }
        }
    }

    fn run(&mut self, nodes: &[Node], env: &mut Env, scope: &Scope, here: &mut Vec<Here>) -> Res<()> {
        for n in nodes {
            self.steps += 1;
            match n {
                Node::Room(l, body) => self.room(l, body, env, scope, here)?,
                Node::For(l, body) => {
                    // for i 1..6
                    let (Some(v), Some((a, b))) = (l.words.get(1), l.words.get(2).and_then(|r| r.split_once(".."))) else {
                        return fault(l, "a for needs a name and a range", "for example: for i 1..6");
                    };
                    let num = |t: &str| number(t, env).or_else(|e| fault(l, e, ""));
                    let (a, b) = (num(a)?.round() as i64, num(b)?.round() as i64);
                    if b - a > MAX_COPIES as i64 {
                        return fault(l, format!("more than {MAX_COPIES} rounds"), "");
                    }
                    let before = env.get(v).cloned();
                    let mark = format!("for {v}");
                    let outer = env.insert(mark.clone(), Val::Num(1.0));
                    for i in a..=b {
                        env.insert(v.clone(), Val::Num(i as f32));
                        self.run(body, env, scope, here)?;
                    }
                    if outer.is_none() {
                        env.remove(&mark);
                    }
                    match before {
                        Some(x) => env.insert(v.clone(), x),
                        None => env.remove(v),
                    };
                }
                Node::If(l, yes, no) => {
                    let text = l.words[1..].concat();
                    let e;
                    let env2 = match &here[..] {
                        [h] => {
                            e = with_here(env, h);
                            &e
                        }
                        _ => &*env,
                    };
                    let ok = condition(&text, env2).or_else(|e| fault(l, e, "for example: if n>1"))?;
                    self.run(if ok { yes } else { no }, env, scope, here)?;
                }
                Node::Figure(l, body) => self.figure(l, body, env, scope, here)?,
                // A body on heels stands higher, which the parts need to know.
                Node::Line(l) if l.words[0] == "person" => match heels(nodes, env) {
                    Some(h) if !l.words.iter().any(|w| w.starts_with("heels=")) => {
                        let mut l = l.clone();
                        l.words.push(format!("heels={h}"));
                        self.line(&l, env, scope, here)?;
                    }
                    _ => self.line(l, env, scope, here)?,
                },
                Node::Line(l) => self.line(l, env, scope, here)?,
            }
        }
        Ok(())
    }

    /// `room NAME apart=0.01` with shapes, then `end`: places to pack things
    /// into. The shapes themselves are not seen.
    fn room(&mut self, l: &Line, body: &[Node], env: &mut Env, scope: &Scope, here: &[Here]) -> Res<()> {
        let eg = "for example: room pulp apart=0.01 / ball size=0.1 / end, and then: ball size=0.009 over=pulp";
        let Some(name) = l.words.get(1).filter(|w| !w.contains('=')) else {
            return fault(l, "a room needs a name", eg);
        };
        let Some(h) = here.first().cloned() else {
            return fault(l, "a room belongs to a part", "write it below the `part` line whose shapes fill it");
        };
        let a = Args::new(l, 2, env);
        let apart = a.num("apart", 0.0)?;
        if apart <= 0.0 {
            return a.bad(
                "apart",
                format!("metres from the middle of one thing to the next, more than 0; {eg}"),
            );
        }
        let edge = a.num("edge", apart * 0.5)?;
        let seed = a.num("seed", 1.0)? as i32 as u32;
        a.done(false)?;
        let (first, parts) = (self.model.items.len(), self.model.parts.len());
        let (part, frame) = (h.part, h.frame);
        self.run(body, &mut env.clone(), scope, &mut vec![h])?;
        let items = self.model.items.split_off(first);
        if self.model.parts.len() > parts
            || items
                .iter()
                .any(|i| i.part != part || !matches!(i.op, Op::Add | Op::Cut | Op::Keep))
        {
            return fault(l, "a room is made of shapes, `cut` and `keep` alone", eg);
        }
        let solid = items.iter().filter(|i| i.op == Op::Add);
        let (lo, hi) = solid
            .map(|i| i.bounds())
            .fold((Vec3::MAX, Vec3::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        if lo.x > hi.x {
            return fault(l, format!("room '{name}' has no shape in it"), eg);
        }
        let inside = |p: Vec3| {
            -items.iter().fold(f32::MAX, |d, i| match i.op {
                Op::Add => d.min(i.distance(p)),
                Op::Cut if i.depth > 0.0 => d.max((-i.distance(p)).min(d + i.depth)),
                Op::Cut => d.max(-i.distance(p)),
                _ => d.max(i.distance(p)),
            })
        };
        let all = packed(
            inside,
            (lo, hi),
            apart * frame.matrix3.x_axis.length(),
            edge * frame.matrix3.x_axis.length(),
            seed,
        );
        if all.is_empty() || all.len() > MAX_COPIES {
            let what = if all.is_empty() {
                "nothing fits into".into()
            } else {
                format!("more than {MAX_COPIES} places in")
            };
            let hint = if all.is_empty() {
                "make `apart=` or `edge=` (how far from its walls) smaller"
            } else {
                "make `apart=` larger"
            };
            return fault(l, format!("{what} room '{name}'"), hint);
        }
        let back = frame.inverse();
        let text = |p: &Vec3| {
            let p = back.transform_point3(*p);
            format!("{},{},{}", p.x, p.y, p.z)
        };
        env.insert(format!("room {name}"), Val::Path(all.iter().map(text).collect()));
        Ok(())
    }

    fn line(&mut self, l: &Line, env: &mut Env, scope: &Scope, here: &mut Vec<Here>) -> Res<()> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return fault(l, "the text makes too much", "use fewer copies and rounds");
        }
        match l.words[0].as_str() {
            "model" => {
                if let Some(n) = l.words.get(1).filter(|w| !w.starts_with('"')) {
                    self.model.name = n.clone();
                }
                if let Some(t) = l.words.iter().find(|w| w.starts_with('"')) {
                    self.model.about = t.trim_matches('"').into();
                }
            }
            "about" => self.model.about = l.words[1..].join(" ").trim_matches('"').into(),
            "style" => {
                self.set_style(l, env)?;
                for (k, v) in &self.globals {
                    env.entry(k.clone()).and_modify(|x| *x = v.clone()).or_insert(v.clone());
                }
            }
            "color" | "colour" => self.set_colour(l, env)?,
            "let" => {
                let joined = l.words[1..].concat();
                let Some((k, v)) = joined.split_once('=') else {
                    return fault(l, "a let needs a name and a value", "for example: let h = 1.8");
                };
                let work = |env: &Env| -> Res<Val> {
                    let picked = if v.starts_with("pick(") {
                        pick(v, env).or_else(|e| fault(l, e, "for example: let c = pick(i,red,white,blue)"))?
                    } else {
                        None
                    };
                    let v = picked.as_deref().unwrap_or(v);
                    Ok(match number(v, env) {
                        Ok(n) => Val::Num(n),
                        Err(_) if v.starts_with('#') || self.model.colours.iter().any(|c| c.name == v) => Val::Word(v.into()),
                        Err(_) if matches!(env.get(v), Some(Val::Word(_))) => env[v].clone(),
                        Err(e) => return fault(l, e, ""),
                    })
                };
                // In a part with copies each copy works it out for itself.
                let mut each = Vec::new();
                for h in here.iter() {
                    each.push(work(&with_here(env, h))?);
                }
                let v = match each.first() {
                    Some(v) => v.clone(),
                    None => work(env)?,
                };
                let differ = each.iter().any(|w| *w != v);
                for (h, v) in here.iter_mut().zip(each) {
                    h.own.retain(|o| o.0 != k);
                    if differ {
                        h.own.push((k.into(), v));
                    }
                }
                env.insert(k.into(), v.clone());
                let own = matches!(k, "n" | "of" | "side" | "i");
                if own {
                    env.insert(format!("let {k}"), Val::Num(1.0));
                }
                if !l.kit && scope.base.is_none() {
                    if own {
                        self.globals.insert(format!("let {k}"), Val::Num(1.0));
                    }
                    self.globals.insert(k.into(), v);
                }
            }
            "refuse" => {
                // A piece says no to settings that cannot work.
                let mut said = l.words[1..].join(" ").trim_matches('"').to_string();
                for (k, v) in env.iter() {
                    let v = match v {
                        Val::Num(n) => n.to_string(),
                        Val::Word(w) => w.clone(),
                        Val::Path(_) => continue,
                    };
                    said = said.replace(&format!("{{{k}}}"), &v);
                }
                return Err(Fault {
                    line: if l.kit || self.depth > 0 { 0 } else { l.n },
                    message: if said.is_empty() { "refused".into() } else { said },
                    hint: String::new(),
                });
            }
            "path" => {
                let (name, places) = path(l, env)?;
                env.insert(name.clone(), Val::Path(places.clone()));
                if !l.kit && scope.base.is_none() {
                    self.globals.insert(name, Val::Path(places));
                }
            }
            "give" => {
                // A kit piece tells its sizes to the text that uses it.
                for w in &l.words[1..] {
                    let Some((k, v)) = w.split_once('=') else {
                        return fault(l, format!("'{w}' needs a value"), "for example: give head_size=h/7");
                    };
                    let v = number(v, env).or_else(|e| fault(l, e, ""))?;
                    self.globals.insert(k.into(), Val::Num(v));
                }
            }
            "hand_l" | "hand_r" | "hands" => self.hand(l, env)?,
            "hold" => self.hold(l, env, scope)?,
            "pose" if l.words.get(1).is_some_and(|w| w == "sit") => {
                if self.model.body.is_none() {
                    return fault(l, "`pose sit` is for a person", "write it below a line like: person woman age=30");
                }
                let a = Args::new(l, 2, env);
                let seat = a.nums("seat")?;
                a.done(false)?;
                self.limbs.sits = match seat.as_deref() {
                    None => Some(None),
                    Some([s]) if (0.05..=1.2).contains(s) => Some(Some(*s)),
                    _ => {
                        return fault(
                            l,
                            "seat is how high the seat is, 0.05 to 1.2 metres",
                            "for example: pose sit seat=0.45",
                        );
                    }
                };
            }
            "reach" => self.reach(l, env, scope)?,
            "aim" => self.aim(l, env)?,
            "grab" => self.grab(l, env, scope)?,
            "pose" if l.words.get(1).is_some_and(|w| crate::stance::WORDS.iter().any(|k| k.0 == w)) => {
                if self.model.body.is_none() {
                    return fault(
                        l,
                        format!("`pose {}` is for a person", l.words[1]),
                        "write it below a line like: person woman age=30",
                    );
                }
                let a = Args::new(l, 2, env);
                let side = match a.word("side").as_deref() {
                    None => None,
                    Some("left") => Some(0),
                    Some("right") => Some(1),
                    Some(w) => return fault(l, format!("side={w}: it is left or right"), "for example: pose relaxed side=left"),
                };
                a.done(false)?;
                self.limbs.stance.words.push((l.words[1].clone(), side, l.n));
            }
            "pose" if l.words.len() == 2 && self.find(&l.words[1], scope).is_empty() => {
                return fault(
                    l,
                    format!("a person cannot stand '{}'", l.words[1]),
                    format!(
                        "pose sit, or one of: {}; or a joint and its turn: pose arm_r swing=30",
                        crate::stance::words()
                    ),
                );
            }
            "pose" => {
                if l.words.len() < 3 {
                    return fault(l, "a pose needs a part and a turn", "for example: pose arm turn=-30,20,0");
                }
                let v = self.find(&l.words[1], scope);
                if v.is_empty() {
                    let all: Vec<&str> = self.model.parts.iter().map(|p| p.name.as_str()).take(60).collect();
                    return fault(
                        l,
                        format!("there is no part '{}'", l.words[1]),
                        format!("parts so far: {}", all.join(" ")),
                    );
                }
                for i in v {
                    let side = match self.model.parts[i].side {
                        "r" => 1.0,
                        "l" => -1.0,
                        _ => 0.0,
                    };
                    let h = Here {
                        part: i,
                        frame: Affine3A::IDENTITY,
                        n: 1.0,
                        of: 1.0,
                        side,
                        own: vec![],
                    };
                    let e = with_here(env, &h);
                    let a = Args::new(l, 2, &e);
                    let mut q = Quat::IDENTITY;
                    if let Some(d) = direction(&a, "aim")? {
                        q = aim(d);
                    }
                    if let Some(t) = a.vec("turn", false)? {
                        q *= turn(t);
                    }
                    // Kata's words, with Kata's directions.
                    let base = self.model.parts[i].stem.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
                    let folds = if base == "elbow" { -1.0 } else { 1.0 };
                    let hangs = matches!(base.as_str(), "arm" | "elbow" | "hand" | "leg" | "knee" | "collar");
                    let bend = a.num("bend", 0.0)? * folds + a.num("point", 0.0)? - a.num("swing", 0.0)?;
                    let lean = a.num("lean", 0.0)? - a.num("spread", 0.0)?;
                    let twist = a.num("twist", 0.0)? * if hangs { -1.0 } else { 1.0 };
                    q *= turn(Vec3::new(bend, lean, twist));
                    let shift = a.vec("at", false)?.unwrap_or(Vec3::ZERO);
                    a.done(false)?;
                    self.model.poses.push((i, Affine3A::from_rotation_translation(q, shift)));
                }
            }
            "meant" => {
                for w in &l.words[1..] {
                    let Some((k, v)) = w.split_once('=') else {
                        return fault(l, format!("'{w}' should say how many"), "for example: meant wing=6 arm=3");
                    };
                    if k == "kind" {
                        if crate::typical::kind(v).is_none() {
                            let near = crate::typical::near(v);
                            let hint = match near.is_empty() {
                                true => "leave it out".to_string(),
                                false => format!("measured are: {}", near.join(", ")),
                            };
                            return fault(l, format!("no real '{v}' was measured"), hint);
                        }
                        self.model.kind = Some(v.into());
                        continue;
                    }
                    let v = number(v, env).or_else(|e| fault(l, e, ""))?;
                    self.model.meant.push((k.into(), v.round().max(0.0) as usize));
                }
            }
            "weather" => self.weather(l, env)?,
            "pixels" => {
                let boxes = pixels(l, 1)?;
                self.run(&boxes, env, scope, here)?;
            }
            "paint" | "cut" if l.words.get(1).is_some_and(|w| w == "pixels") => {
                let boxes = pixels(l, 2)?;
                self.run(&boxes, env, scope, here)?;
            }
            "body" => {
                let Some(name) = l.words.get(1) else {
                    return fault(l, "a body needs a kind", "for example: body human height=1.8");
                };
                let call = Line {
                    words: l.words[2..].to_vec(),
                    ..l.clone()
                };
                let e = self.params(l, &call, name, env)?;
                // Its parts keep their own names: hips, chest, arm_l.
                let def = self.def(l, name)?;
                let since = self.model.parts.len();
                let sc = Scope {
                    prefix: scope.prefix.clone(),
                    base: scope.base,
                    frame: scope.frame,
                    since,
                };
                let mut e = e;
                let mut h = here.clone();
                self.depth += 1;
                if self.depth > 24 {
                    return fault(l, format!("'{name}' uses itself without end"), "");
                }
                let r = self.run(&def.body, &mut e, &sc, &mut h);
                self.depth -= 1;
                env.extend(self.globals.iter().map(|(k, v)| (k.clone(), v.clone())));
                r.map_err(|e| if e.line == 0 && !l.kit { Fault { line: l.n, ..e } } else { e })?;
                *here = h;
            }
            "animal" => self.animal(l, env, scope, here)?,
            "person" => self.person(l, env, scope, here)?,
            // A `skin` with corners is the faces of a traced model.
            "skin" | "eyes" | "hair" | "wear" if !l.words.iter().any(|w| w.starts_with("v=")) => self.dress(l, env)?,
            "output" => {
                self.model.told = true;
                self.model.smooth = match l.words.get(1).map(String::as_str) {
                    Some("smooth") => true,
                    Some("voxels") => false,
                    _ => return fault(l, "output is `smooth` or `voxels`", "for example: output smooth"),
                };
                for w in &l.words[2..] {
                    let (k, v) = w.split_once('=').unwrap_or((w, ""));
                    match k {
                        "blocky" | "lifelike" if !self.model.smooth && v.is_empty() => {
                            self.model.blocky = Some(k == "blocky");
                            continue;
                        }
                        "clean" | "colours" if self.model.smooth => {
                            return fault(
                                l,
                                "clean= and colours= are for output voxels",
                                "for example: output voxels clean=0.5 colours=12",
                            );
                        }
                        "clean" => {
                            let Some(c) = v.parse::<f32>().ok().filter(|c| (0.0..=1.0).contains(c)) else {
                                return fault(
                                    l,
                                    "clean is 0 (every detail as it falls) to 1 (tidied, the default)",
                                    "for example: output voxels clean=0.5",
                                );
                            };
                            self.model.clean = c;
                            continue;
                        }
                        "colours" => {
                            let Some(n) = v.parse::<usize>().ok().filter(|n| (2..=128).contains(n)) else {
                                return fault(l, "colours is 2 to 128", "for example: output voxels colours=12");
                            };
                            self.model.tones = Some(n);
                            continue;
                        }
                        "size" | "faces" if !self.model.smooth => {
                            return fault(l, "size= and faces= are for output smooth", "for example: output smooth size=1024");
                        }
                        _ if !self.model.smooth => {
                            return fault(
                                l,
                                format!("output voxels knows blocky, lifelike, clean= and colours=, not '{w}'"),
                                "for example: output voxels clean=0.5 colours=12",
                            );
                        }
                        _ => {}
                    }
                    let n: Option<usize> = v.parse().ok();
                    match (k, n) {
                        ("size", Some(n)) if self.model.smooth && crate::smooth::SMOOTH_SIZES.contains(&n) => {
                            self.model.smooth_size = Some(n)
                        }
                        ("faces", Some(n)) if self.model.smooth && (500..=100_000).contains(&n) => self.model.smooth_faces = Some(n),
                        ("size", _) => {
                            return fault(
                                l,
                                "size is the smooth picture's width: 256, 512, 1024, 2048 or 4096",
                                "for example: output smooth size=1024 (small things need less)",
                            );
                        }
                        ("faces", _) => return fault(l, "faces is 500 to 100000", "for example: output smooth faces=12000"),
                        _ => {
                            return fault(
                                l,
                                format!("output knows size= and faces=, not '{w}'"),
                                "for example: output smooth size=1024",
                            );
                        }
                    }
                }
            }
            "part" => *here = self.part(l, env, scope)?,
            "to" => {
                // More shapes for parts there are already.
                let Some(name) = l.words.get(1) else {
                    return fault(l, "'to' needs a part's name", "for example: to head");
                };
                let v = self.find(name, scope);
                if v.is_empty() {
                    let all: Vec<&str> = self.model.parts.iter().map(|p| p.name.as_str()).take(60).collect();
                    return fault(l, format!("there is no part '{name}'"), format!("parts so far: {}", all.join(" ")));
                }
                let of = v.len() as f32;
                *here = v
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let part = &self.model.parts[p];
                        Here {
                            part: p,
                            frame: part.frame,
                            n: part
                                .index
                                .split('_')
                                .next_back()
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(i as f32 + 1.0),
                            of,
                            side: match part.side {
                                "r" => 1.0,
                                "l" => -1.0,
                                _ => 0.0,
                            },
                            own: vec![],
                        }
                    })
                    .collect();
            }
            "bare" => {
                // Take the ready shapes off, keep the joints.
                for name in &l.words[1..] {
                    let v = self.find(name, scope);
                    if v.is_empty() {
                        return fault(l, format!("there is no part '{name}'"), "");
                    }
                    self.model.items.retain(|i| !v.contains(&i.part));
                }
            }
            "drop" => {
                for name in &l.words[1..] {
                    let v = self.find(name, scope);
                    if v.is_empty() {
                        return fault(l, format!("there is no part '{name}' to drop"), "");
                    }
                    self.drop_parts(&v);
                    here.clear();
                }
            }
            "use" => {
                let Some(name) = l.words.get(1) else {
                    return fault(l, "'use' needs a name from the kit", "for example: use eye at=0.1,0,0.04 pair");
                };
                self.start(l, scope, here)?;
                // A piece that grows by chance has a seed of its own.
                let def = self.def(l, name)?;
                let takes: Vec<&str> = def.params.iter().map(|p| p.0.as_str()).collect();
                let (mine, theirs): (Vec<String>, Vec<String>) = l.words[2..].iter().cloned().partition(|w| {
                    let k = w.split('=').next().unwrap_or("");
                    !w.contains('=') || is_place(k, &takes)
                });
                let place = Line {
                    words: [vec!["use".into()], mine].concat(),
                    ..l.clone()
                };
                let call = Line {
                    words: theirs,
                    ..l.clone()
                };
                for h in here.clone() {
                    let e = with_here(env, &h);
                    let (mut places, of) = placing_each(&place, 1, &e, &[&["wrap"], CAMO_KEYS, CAMO_ON].concat(), &self.twigs_in(h.frame))?;
                    if let Some(on) = self.landing(&Args::new(&place, 1, &e))? {
                        self.land(h.frame, &mut places, &on);
                    }
                    for c in places {
                        let mut h2 = h.clone();
                        // A single one keeps the number of the part it is in.
                        if of > 1 {
                            h2.n = c.n as f32;
                            h2.of = of as f32;
                        }
                        if c.side != 0.0 {
                            h2.side = c.side;
                        }
                        let mut e = with_here(env, &h2);
                        if of > 1 {
                            e.insert("i".into(), Val::Num(c.n as f32 - 1.0));
                        }
                        e.entry("i".into()).or_insert(Val::Num(0.0));
                        let p = self.params(l, &call, name, &e)?;
                        let bend = wrap_of(&Args::new(&place, 1, &e), self.wrap)?;
                        let was = self.wrap;
                        self.wrap = bend.map(|r| (h.frame, r)).or(was);
                        let first = self.model.items.len();
                        let stamp = self.stamp.take();
                        let done = self.call(l, name, p, h.part, h.frame * c.frame, self.model.parts[h.part].stem.clone());
                        self.wrap = was;
                        done?;
                        if let Some(over) = self.camo_over(&Args::new(&place, 1, &e), &e)? {
                            self.camo_known(&over, if l.kit { self.at } else { l.n })?;
                            over.lay(&self.model.colours, self.model.items[first..].iter_mut());
                        }
                        if let Some(s) = stamp {
                            self.stamped(l, s, first, h.part, h.frame * c.frame)?;
                            self.stamp = stamp;
                        }
                    }
                }
            }
            "branches" => {
                self.start(l, scope, here)?;
                for h in here.clone() {
                    self.branches(l, env, &h)?;
                }
            }
            w => {
                let (op, k) = match w {
                    "cut" => (Op::Cut, 1),
                    "keep" => (Op::Keep, 1),
                    "paint" => (Op::Paint, 1),
                    "raise" => (Op::Press(1.0), 1),
                    "dent" => (Op::Press(-1.0), 1),
                    "inlay" => (Op::Paint, 1),
                    _ => (Op::Add, 0),
                };
                if w == "inlay" && l.words.get(1).is_some_and(|w| w == "use") {
                    // `inlay use emblem at=... by=0.003`
                    let taken = |w: &str| w == "plain" || ["by=", "deep=", "carve=", "fill="].iter().any(|k| w.starts_with(k));
                    let (mine, rest): (Vec<String>, Vec<String>) = l.words[1..].iter().cloned().partition(|w| taken(w));
                    let mine = Line { words: mine, ..l.clone() };
                    let a = Args::new(&mine, 0, env);
                    let (by, plain) = (carved(&a, 0.0)?, a.flag("plain"));
                    let fill = match a.raw("fill") {
                        Some(_) if plain => return a.bad("fill", "colours the drawing, and `plain` leaves it as it was".into()),
                        Some(c) => Some(self.colour(l, c, env)?),
                        None => None,
                    };
                    if by == 0.0 && plain {
                        return fault(
                            l,
                            "nothing would show of this drawing",
                            "give it by=0.002 to raise it or carve=0.002 to cut it in, or leave `plain` out to paint it",
                        );
                    }
                    let deep = a.nums("deep")?.map(|d| d[0].max(1e-4));
                    self.stamp = Some(Stamp {
                        by,
                        deep,
                        painted: !plain,
                        fill,
                    });
                    let done = self.line(&Line { words: rest, ..l.clone() }, env, scope, here);
                    self.stamp = None;
                    return done;
                }
                let Some(kind) = l.words.get(k) else {
                    return fault(l, format!("'{w}' needs a shape"), format!("shapes: {}", SHAPES.join(" ")));
                };
                let Some(word) = SHAPES.iter().find(|s| *s == kind) else {
                    let mut hint = format!(
                        "lines start with: model style output color weather let part to use body person animal skin eyes hair wear hand_r hold pose meant for if def path cut keep paint inlay raise dent branches figure, or a shape: {}",
                        SHAPES.join(" ")
                    );
                    if self.defs.contains_key(kind) {
                        hint = format!("'{kind}' is in the kit: use {kind} ... or part NAME is={kind}");
                    }
                    return fault(l, format!("'{kind}' is not a word Clay knows"), hint);
                };
                self.start(l, scope, here)?;
                for h in here.clone() {
                    // Rays are a shape of their own, under the skin's.
                    if *word == "fin" && op == Op::Add && rayed(l, env) {
                        self.shape(l, k + 1, op, RAYS, env, &h)?;
                    }
                    self.shape(l, k + 1, op, word, env, &h)?;
                }
            }
        }
        Ok(())
    }

    /// `wear top #35503a neck=vee`: how the person looks.
    fn dress(&mut self, l: &Line, env: &Env) -> Res<()> {
        let what = l.words[0].as_str();
        if self.model.body.is_none() {
            return fault(
                l,
                format!("'{what}' says how a person looks, and there is none yet"),
                "write it below a line like: person woman age=30",
            );
        }
        // A colour of the text by name, or as it is.
        let colour = |w: &str| {
            let of = self.model.colours.iter().find(|c| c.name == w).map(|c| c.rgb);
            of.or_else(|| hex(w)).map(|c| {
                let [r, g, b] = (c * 255.0).round().to_array().map(|v| v as u8);
                format!("#{r:02x}{g:02x}{b:02x}")
            })
        };
        let mut said = Said {
            line: l.n,
            words: Vec::new(),
            values: Vec::new(),
        };
        for w in &l.words[1..] {
            let Some((k, v)) = w.split_once('=') else {
                // The garment or cut itself: a colour may have its name.
                if said.words.is_empty() && what != "skin" && what != "eyes" && !env.contains_key(w) {
                    said.words.push(w.clone());
                    continue;
                }
                said.words.push(match env.get(w) {
                    Some(Val::Word(w)) => colour(w).unwrap_or_else(|| w.clone()),
                    _ => colour(w).unwrap_or_else(|| w.clone()),
                });
                continue;
            };
            if said.values.iter().any(|x| x.0 == k) {
                return fault(l, format!("{k} is there twice"), "");
            }
            let value = match numbers(v, env) {
                Ok(n) => Value::Numbers(n),
                // Not a sum: words, or a colour.
                Err(_) if v.starts_with('#') || v.split(',').all(|w| w.starts_with(|c: char| c.is_ascii_alphabetic())) => {
                    // `stuff=leather` is leather, also when a colour has that name.
                    let of = |w: &str| colour(w).filter(|_| k != "stuff").unwrap_or_else(|| w.to_string());
                    Value::Words(v.split(',').map(of).collect())
                }
                Err(e) => return fault(l, format!("{k}: {e}"), ""),
            };
            said.values.push((k.into(), value));
        }
        // A colour with a pattern, or of metal, gives it to the cloth.
        const PRINTS: [&str; 6] = ["stripes", "chevron", "check", "spots", "flowers", "camo"];
        if what == "wear" {
            let named = |w: &String| {
                let w = match env.get(w) {
                    Some(Val::Word(w)) => w,
                    _ => w,
                };
                self.model.colours.iter().find(|c| c.name == *w)
            };
            if let Some(c) = l.words[1..].iter().filter(|w| !w.contains('=')).skip(1).find_map(named) {
                let has = |k: &str| said.values.iter().any(|v| v.0 == k);
                let mut more = Vec::new();
                match &c.marks {
                    Some((kind, rgb, every, amount)) if !PRINTS.iter().any(|k| has(k)) => {
                        let (word, from) = match kind {
                            Marks::Stripes => ("stripes", 0.015),
                            Marks::Spots => ("spots", 0.015),
                            _ => ("camo", 0.05),
                        };
                        more.push((word, Value::Words(vec![crate::model::to_hex(*rgb)])));
                        more.push(("every", Value::Numbers(vec![every.clamp(from, 1.0)])));
                        more.push(("amount", Value::Numbers(vec![amount.clamp(0.05, 0.95)])));
                    }
                    _ => {}
                }
                if c.metal > 0.0 {
                    more.push(("metal", Value::Numbers(vec![c.metal])));
                    more.push(("rough", Value::Numbers(vec![c.rough])));
                }
                more.retain(|(k, _)| !has(k));
                said.values.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
            }
        }
        let dress = self.model.dress.get_or_insert_default();
        let slot = match what {
            "skin" => &mut dress.skin,
            "eyes" => &mut dress.eyes,
            "hair" => &mut dress.hair,
            _ => {
                let list = dress.wear.get_or_insert_default();
                if said.words == ["none"] && said.values.is_empty() {
                    if !list.is_empty() {
                        return fault(l, "`wear none` and clothes", "leave one of them out");
                    }
                } else {
                    list.push(said);
                }
                return Ok(());
            }
        };
        if slot.is_some() {
            return fault(l, format!("there already is a line `{what}`"), "a person has one of each");
        }
        *slot = Some(said);
        Ok(())
    }

    /// Which hands of the person a word means: 0 the left, 1 the right.
    fn which(&self, l: &Line, word: &str) -> Res<Vec<usize>> {
        let v = match word {
            "hand_l" => vec![0],
            "hand_r" => vec![1],
            "hands" => vec![0, 1],
            _ => return fault(l, format!("'{word}' is no hand"), "hand_l or hand_r"),
        };
        let Some(b) = &self.model.body else {
            return fault(l, "only a person has hands that close", "write it below a line like: person man");
        };
        let there = |k: &usize| b.figure.find(["hand_l", "hand_r"][*k]).is_some_and(|j| b.part[j].is_some());
        if !v.iter().all(there) {
            return fault(l, format!("this person has no {word}"), "");
        }
        Ok(v)
    }

    /// `hand_r point thumb=0`.
    fn hand(&mut self, l: &Line, env: &Env) -> Res<()> {
        let mut words = Vec::new();
        for w in &l.words[1..] {
            words.push(match w.split_once('=') {
                Some((k, v)) => format!("{k}={}", number(v, env).or_else(|e| fault(l, format!("{k}: {e}"), ""))?),
                None => w.clone(),
            });
        }
        let hand = voxel_human::hand::Hand::parse(&words.join(" ")).or_else(|e| fault(l, e, "for example: hand_r fist"))?;
        for k in self.which(l, &l.words[0])? {
            if self.limbs.hands[k].is_some() {
                return fault(l, "this hand does something already", "one line for each hand");
            }
            self.limbs.hands[k] = Some(hand.clone());
        }
        Ok(())
    }

    /// `hold staff in hand_r`: a part made before goes into the hand.
    fn hold(&mut self, l: &Line, env: &Env, scope: &Scope) -> Res<()> {
        let example = "for example: hold staff in hand_r";
        let (Some(name), Some("in"), Some(hand)) = (l.words.get(1), l.words.get(2).map(String::as_str), l.words.get(3)) else {
            return fault(l, "hold what, in which hand?", example);
        };
        let hand = match self.which(l, hand)?[..] {
            [k] => k,
            _ => return fault(l, "one thing goes into one hand", example),
        };
        let part = match self.find(name, scope)[..] {
            [p] => p,
            [] => {
                return fault(
                    l,
                    format!("there is no part '{name}' to hold"),
                    "write its `part` lines above this one",
                );
            }
            _ => return fault(l, format!("there are several parts '{name}'"), "name one of them, such as staff1"),
        };
        let a = Args::new(l, 4, env);
        let (places, _) = placing(&a, &self.twigs, None)?;
        a.done(false)?;
        let [place] = &places[..] else {
            return fault(l, "one thing goes into one hand", example);
        };
        let Some(b) = &self.model.body else { return Ok(()) };
        let h = b.figure.find(["hand_l", "hand_r"][hand]).and_then(|j| b.part[j]).unwrap_or(0);
        if part < h || b.part.contains(&Some(part)) {
            return fault(
                l,
                format!("'{name}' cannot go into the hand"),
                "make it as a part of its own, below the `person` line",
            );
        }
        // Things keep their right and left in either hand.
        let side = if hand == 0 { mirror() } else { Affine3A::IDENTITY };
        let to = self.model.parts[h].frame * crate::limbs::grip(&self.model, 0.03) * side * place.frame;
        let by = to * self.model.parts[part].frame.inverse();
        crate::limbs::shift(&mut self.model, part, by);
        self.model.parts[part].parent = Some(h);
        self.held(l, part, hand)
    }

    fn one_hand(&self, l: &Line, word: Option<&String>, example: &str) -> Res<usize> {
        let Some(w) = word else {
            return fault(l, "which hand?", example);
        };
        match self.which(l, w)?[..] {
            [k] if self.limbs.stance.reach.iter().any(|r| r.hand == k) => {
                fault(l, "this hand goes somewhere already", "one reach, aim or grab for each hand")
            }
            [k] => Ok(k),
            _ => fault(l, "one hand at a time", example),
        }
    }

    /// `reach hand_r at=0.4,1.2,0.1 up=front+up`.
    fn reach(&mut self, l: &Line, env: &Env, _: &Scope) -> Res<()> {
        let example = "for example: reach hand_r at=0.4,1.2,0.1 up=front+up";
        let hand = self.one_hand(l, l.words.get(1), example)?;
        let a = Args::new(l, 2, env);
        let Some(at) = a.vec("at", false)? else {
            return fault(l, "reach where?", example);
        };
        let up = direction(&a, "up")?.unwrap_or(Vec3::Y);
        let elbow = direction(&a, "elbow")?;
        a.done(false)?;
        let to = crate::stance::To::At { at, up };
        self.limbs.stance.reach.push(crate::stance::Reach {
            hand,
            to,
            elbow,
            line: l.n,
        });
        Ok(())
    }

    /// `aim hand_r at=5,1.4,0`: what it holds points there.
    fn aim(&mut self, l: &Line, env: &Env) -> Res<()> {
        let example = "for example: aim hand_r at=5,1.4,0";
        let hand = self.one_hand(l, l.words.get(1), example)?;
        let a = Args::new(l, 2, env);
        let Some(at) = a.vec("at", false)? else {
            return fault(l, "aim at what place?", example);
        };
        let front = match a.word("with").as_deref() {
            None => None,
            Some("top") => Some(false),
            Some("front") => Some(true),
            Some(w) => {
                return fault(
                    l,
                    format!("with={w}: the top of the thing points there, or its front"),
                    "with=top or with=front",
                );
            }
        };
        let from = a.vec("from", false)?;
        let elbow = direction(&a, "elbow")?;
        a.done(false)?;
        let to = crate::stance::To::Aim { at, front, from };
        self.limbs.stance.reach.push(crate::stance::Reach {
            hand,
            to,
            elbow,
            line: l.n,
        });
        Ok(())
    }

    /// `grab staff with hand_l at=0,0.4,0`: a second hand on a thing.
    fn grab(&mut self, l: &Line, env: &Env, scope: &Scope) -> Res<()> {
        let example = "for example: grab staff with hand_l at=0,0.4,0";
        let (Some(name), Some("with")) = (l.words.get(1), l.words.get(2).map(String::as_str)) else {
            return fault(l, "grab what, with which hand?", example);
        };
        let hand = self.one_hand(l, l.words.get(3), example)?;
        let part = match self.find(name, scope)[..] {
            [p] => p,
            [] => {
                return fault(
                    l,
                    format!("there is no part '{name}' to grab"),
                    "write its `part` lines above this one",
                );
            }
            _ => return fault(l, format!("there are several parts '{name}'"), "name one of them, such as staff1"),
        };
        if self.limbs.held.iter().any(|h| h.0 == part && h.1 == hand) {
            return fault(l, format!("this hand holds '{name}' already"), "grab it with the other hand");
        }
        let a = Args::new(l, 4, env);
        let at = a.vec("at", false)?.unwrap_or(Vec3::ZERO);
        let down = a.flag("down");
        let elbow = direction(&a, "elbow")?;
        a.done(false)?;
        let to = crate::stance::To::Grab { part, at, down };
        self.limbs.stance.reach.push(crate::stance::Reach {
            hand,
            to,
            elbow,
            line: l.n,
        });
        Ok(())
    }

    fn held(&mut self, l: &Line, part: usize, hand: usize) -> Res<()> {
        if self.limbs.held.iter().any(|h| h.1 == hand) {
            return fault(l, "this hand holds something already", "one thing for each hand");
        }
        self.limbs.held.push((part, hand, l.n));
        Ok(())
    }

    /// Closes hands and sits down, now that all shapes are there.
    fn limbs(&mut self) -> Res<()> {
        crate::limbs::finish(&mut self.model, &self.limbs).map_err(|(line, message, hint)| Fault { line, message, hint })
    }

    /// `person woman athletic age=30`: a real body, with its joints as parts.
    fn person(&mut self, l: &Line, env: &mut Env, scope: &Scope, here: &mut Vec<Here>) -> Res<()> {
        if self.model.body.is_some() {
            return fault(
                l,
                "there already is a person",
                "more people stand in blocks of their own: figure guard at=1,0,0 turn=0,0,90 / person man / wear top #35503a / end",
            );
        }
        if scope.base.is_some() || scope.frame != Affine3A::IDENTITY {
            return fault(
                l,
                "a person stands on the model itself",
                "write the line outside of parts and pieces",
            );
        }
        let mut words = Vec::new();
        for w in &l.words[1..] {
            words.push(match w.split_once('=') {
                Some((k, v)) => format!("{k}={}", number(v, env).or_else(|e| fault(l, format!("{k}: {e}"), ""))?),
                None => w.clone(),
            });
        }
        let words = words.join(" ");
        let (words, unreal) = (words.replace("unreal", ""), words.contains("unreal"));
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let person = voxel_human::parse(&words).or_else(|e| fault(l, e, "model_language {\"example\": \"person\"} lists every word"))?;
        let figure = voxel_human::Figure::new(&person);
        // A bust is measured as the whole person it is of, and everybody
        // without heels.
        let whole = (person.bust.is_some() || person.heels > 0.0).then(|| {
            voxel_human::Figure::new(&voxel_human::Person {
                bust: None,
                heels: 0.0,
                ..person.clone()
            })
        });
        let whole = whole.as_ref().unwrap_or(&figure);
        let check = voxel_human::check(whole);
        if !check.problems.is_empty() && !unreal {
            return fault(
                l,
                format!("real people are not built like this: {}", check.problems.join("; ")),
                "make those changes smaller, or add the word unreal if it is meant",
            );
        }
        // The text's own skin, suit and eyes, else the usual ones.
        let colours = crate::body::usual(&person).map(|c| match self.model.colours.iter().position(|x| x.name == c.name) {
            Some(i) => i,
            None => {
                self.model.colours.push(c);
                self.model.colours.len() - 1
            }
        });
        let m = figure.pose(|_| Quat::IDENTITY, Vec3::ZERO);
        let mut part = Vec::new();
        let pieces = crate::body::pieces(&figure, colours.map(|c| self.model.colours[c].rgb), &[]);
        // Of a bust there is no more than what its pieces hang on.
        let mut there = vec![person.bust.is_none(); figure.joints.len()];
        for (j, ..) in &pieces {
            let mut up = Some(*j);
            while let Some(k) = up {
                there[k] = true;
                up = figure.joints[k].parent;
            }
        }
        for (j, k) in figure.joints.iter().enumerate() {
            if !there[j] {
                part.push(None);
                continue;
            }
            let at = m[j].transform_point3(k.bound);
            let (stem, side) = match (k.name.strip_suffix("_l"), k.name.strip_suffix("_r")) {
                (Some(s), _) => (s, "l"),
                (_, Some(s)) => (s, "r"),
                _ => (k.name.as_str(), ""),
            };
            let mut frame = Affine3A::from_translation(at);
            if side == "l" {
                frame *= mirror();
            }
            let up = k.parent.and_then(|p| part.get(p).copied().flatten());
            let id = self.add_part(l, stem, String::new(), side, up, frame)?;
            part.push(Some(id));
        }
        let solid: Vec<usize> = pieces.iter().map(|p| p.0).collect();
        for (j, colour, shape) in pieces {
            let mut item = Item {
                only: None,
                part: part[j].unwrap_or(0),
                op: Op::Add,
                shape,
                word: crate::body::WORD,
                frame: Affine3A::IDENTITY,
                back: Affine3A::IDENTITY,
                stretch: 1.0,
                blend: 0.0,
                hollow: 0.0,
                depth: 0.0,
                camo: None,
                colour: colours[colour],
                lay: Lay::No,
                within: self.within.clone(),
                line: l.n,
            };
            item.place(Affine3A::from_translation(m[j].transform_point3(figure.joints[j].bound)));
            self.model.items.push(item);
        }
        for (k, v) in crate::body::numbers(whole) {
            self.globals.insert(k.into(), Val::Num(v));
            env.insert(k.into(), Val::Num(v));
        }
        let with = crate::body::with(&figure, &solid);
        self.model.body = Some(Body {
            words,
            figure: std::sync::Arc::new(figure),
            check: std::sync::Arc::new(check),
            part,
            colours,
            with,
            outfit: None,
            hands: [None, None],
            open: person.open > 0.0,
        });
        here.clear();
        Ok(())
    }

    /// `figure NAME at=...` ... `end`: a person with clothes, parts and a pose
    /// of their own, who stands still in this model as one part of it.
    fn figure(&mut self, l: &Line, body: &[Node], env: &Env, scope: &Scope, here: &mut Vec<Here>) -> Res<()> {
        if self.depth > 0 {
            return fault(l, "a figure cannot stand in a figure or a piece", "write it outside of them");
        }
        let place = Line {
            words: [vec!["part".to_string()], l.words[1..].to_vec()].concat(),
            ..l.clone()
        };
        if l.words.get(1).is_none_or(|w| w.contains('=')) || l.words.iter().any(|w| w.starts_with("is=")) {
            return fault(l, "a figure needs a name", "for example: figure guard at=1,0,0 turn=0,0,90");
        }
        *here = self.part(&place, env, scope)?;
        let most = 24;
        for h in here.clone() {
            if self.model.figures.len() >= most {
                return fault(l, format!("more than {most} figures"), "use fewer copies, or models of their own");
            }
            let mut r = Reader {
                model: Model {
                    colours: self.model.colours.clone(),
                    style: self.model.style.clone(),
                    ..Model::empty()
                },
                defs: self.defs.clone(),
                globals: self.globals.clone(),
                own: self.own.clone(),
                steps: self.steps,
                depth: 1,
                within: vec![],
                pieces: 0,
                wrap: None,
                at: 0,
                twigs: vec![],
                limbs: Default::default(),
                last: None,
                stamp: None,
                figure: true,
            };
            let mut e = with_here(env, &h);
            e.entry("i".into()).or_insert(Val::Num(0.0));
            if h.of > 1.0 {
                e.insert("i".into(), Val::Num(h.n - 1.0));
            }
            let root = Scope {
                prefix: String::new(),
                base: None,
                frame: Affine3A::IDENTITY,
                since: 0,
            };
            r.run(body, &mut e, &root, &mut vec![])?;
            if r.model.told || !r.model.meant.is_empty() {
                return fault(
                    l,
                    "`output` and `meant` are about the whole model",
                    "write them outside of the figure",
                );
            }
            self.steps = r.steps;
            r.limbs()?;
            r.weather_on()?;
            r.camo_parts()?;
            crate::body::paint_small(&mut r.model);
            if !r.model.items.iter().any(|i| i.op == Op::Add) {
                return fault(
                    l,
                    "nobody is in this figure",
                    "write a line in it, for example: person woman age=30",
                );
            }
            self.model.notes.append(&mut r.model.notes);
            self.model.figures.push(Figure {
                part: h.part,
                model: r.model,
            });
        }
        Ok(())
    }

    /// `weather rust amount=0.5 only=slide,frame`: a layer of wear.
    fn weather(&mut self, l: &Line, env: &Env) -> Res<()> {
        use crate::weather::{KINDS, SUMS, Weather};
        let names = || KINDS.iter().map(|k| k.name).collect::<Vec<_>>().join(" ");
        if self.depth > self.figure as usize {
            return fault(
                l,
                "`weather` is for the whole model or a figure, not for a piece",
                "write it outside, and name what it lies on: weather rust only=slide",
            );
        }
        let a = Args::new(l, 1, env);
        let Some(name) = a.flags.first().copied() else {
            return fault(
                l,
                "weather needs a kind",
                format!("for example: weather rust amount=0.4. Kinds: {} old", names()),
            );
        };
        a.used.borrow_mut().push(name.into());
        // `old` is several at once.
        let kinds: Vec<(&str, f32)> = match name {
            "old" => vec![("fade", 0.6), ("dirt", 0.9), ("edges", 0.8), ("scratches", 0.6)],
            n => vec![(n, 1.0)],
        };
        let share = |key: &str, v: f32| -> Res<f32> {
            if (0.0..=1.0).contains(&v) {
                Ok(v)
            } else {
                a.bad(key, "from 0 to 1".into())
            }
        };
        let size = |key: &str| -> Res<Option<f32>> {
            match a.nums(key)?.as_deref() {
                None => Ok(None),
                Some([v]) if *v > 0.0 => Ok(Some(*v)),
                _ => a.bad(key, "metres, more than 0".into()),
            }
        };
        let amount = share("amount", a.num("amount", 0.5)?)?;
        for (kind, much) in kinds {
            let Some(k) = KINDS.iter().find(|k| k.name == kind) else {
                return fault(l, format!("there is no weather '{kind}'"), format!("there are: {} old", names()));
            };
            let mut w = Weather::new(k, amount * much);
            w.line = l.n;
            if let Some(c) = a.raw("color").or(a.raw("colour")) {
                let i = self.colour(l, c, env)?;
                w.rgb = Some(self.model.colours[i].rgb);
                // One colour of the text's own, unless it names two.
                w.to = None;
            }
            if let Some(c) = a.raw("to") {
                let i = self.colour(l, c, env)?;
                w.to = Some(self.model.colours[i].rgb);
            }
            w.size = size("size")?;
            w.reach = size("reach")?;
            w.depth = if a.raw("depth").is_some() {
                Some(a.num("depth", 0.0)?)
            } else {
                None
            };
            for (key, v) in SUMS.iter().zip(&mut w.sums) {
                *v = a.num(key, *v)?;
            }
            w.pits = a.num("pits", w.pits)?.max(0.0);
            if matches!(name, "edges" | "old") {
                w.chips = a.num("chips", w.chips)?;
                if !(0.0..=3.0).contains(&w.chips) {
                    return a.bad("chips", "from 0, none, to 3, many; 1 is usual".into());
                }
            }
            w.soft = a.num("soft", w.soft)?.max(0.01);
            w.strength = share("strength", a.num("strength", w.strength)?)?;
            for (key, v) in [("rough", &mut w.rough), ("metal", &mut w.metal)] {
                if a.raw(key).is_some() {
                    *v = Some(share(key, a.num(key, 0.0)?)?);
                }
            }
            w.seed = a.num("seed", 1.0)? as i32 as u32;
            let list = |key: &str| a.raw(key).map_or(vec![], |v| v.split(',').map(str::to_string).collect::<Vec<_>>());
            w.only = list("only");
            w.but = list("not");
            self.model.weather.push(w);
        }
        a.done(false)
    }

    /// Finds what `only=` and `not=` of the `weather` lines name, now that
    /// all parts are there.
    fn weather_on(&mut self) -> Res<()> {
        let m = &self.model;
        let find = |names: &[String], line: usize| {
            names
                .iter()
                .map(|n| {
                    let parts: Vec<usize> = (0..m.parts.len()).filter(|i| matches(&m.parts[*i], n)).collect();
                    match m.colours.iter().position(|c| c.name == *n) {
                        Some(c) => Ok(Only::Colour(c)),
                        None if !parts.is_empty() && self.figure => Err(Fault {
                            line,
                            message: format!("weather in a figure keeps to colours, and '{n}' is a part"),
                            hint: "name the colour of what should wear: weather rust only=steel".into(),
                        }),
                        None if !parts.is_empty() => Ok(Only::Parts(parts)),
                        None => Err(Fault {
                            line,
                            message: format!("weather: '{n}' is neither a colour nor a part of this model"),
                            hint: "for example: weather rust only=steel,slide not=grip".into(),
                        }),
                    }
                })
                .collect::<Res<Vec<Only>>>()
        };
        let found = m
            .weather
            .iter()
            .map(|w| Ok((find(&w.only, w.line)?, find(&w.but, w.line)?)))
            .collect::<Res<Vec<_>>>()?;
        for (w, (on, off)) in self.model.weather.iter_mut().zip(found) {
            (w.on, w.off) = (on, off);
        }
        Ok(())
    }

    /// Shapes before any part belong to the model itself: a part `main`.
    fn start(&mut self, l: &Line, scope: &Scope, here: &mut Vec<Here>) -> Res<()> {
        if here.is_empty() && scope.base.is_none() {
            let id = match self.model.parts.iter().position(|p| p.name == "main") {
                Some(i) => i,
                None => self.add_part(l, "main", String::new(), "", None, scope.frame)?,
            };
            here.push(Here {
                part: id,
                frame: scope.frame,
                n: 1.0,
                of: 1.0,
                side: 0.0,
                own: vec![],
            });
        }
        Ok(())
    }

    fn drop_parts(&mut self, gone: &[usize]) {
        let m = &mut self.model;
        let mut dead = vec![false; m.parts.len()];
        for i in 0..m.parts.len() {
            dead[i] = gone.contains(&i) || m.parts[i].parent.is_some_and(|p| dead[p]);
        }
        let mut map = vec![0; dead.len()];
        let mut n = 0;
        for i in 0..dead.len() {
            map[i] = n;
            n += !dead[i] as usize;
        }
        m.items.retain(|i| !dead[i.part]);
        for i in &mut m.items {
            i.part = map[i.part];
            if let Some(Only::Parts(p)) = &mut i.only {
                p.retain(|p| !dead[*p]);
                p.iter_mut().for_each(|p| *p = map[*p]);
            }
        }
        let mut k = 0;
        m.parts.retain(|_| {
            k += 1;
            !dead[k - 1]
        });
        for p in &mut m.parts {
            p.parent = p.parent.map(|x| map[x]);
        }
        for p in m.body.iter_mut().flat_map(|b| &mut b.part) {
            *p = p.filter(|p| !dead[*p]).map(|p| map[p]);
        }
        m.figures.retain(|f| !dead[f.part]);
        for f in &mut m.figures {
            f.part = map[f.part];
        }
        m.poses.retain(|p| !dead[p.0]);
        for p in &mut m.poses {
            p.0 = map[p.0];
        }
    }

    fn shape(&mut self, l: &Line, from: usize, op: Op, word: &'static str, env: &Env, h: &Here) -> Res<()> {
        let e = with_here(env, h);
        // Each copy may use i (0, 1, 2...) in its own numbers.
        let probe = Args::new(l, from, &e);
        let mut e0 = e.clone();
        e0.insert("i".into(), e.get("i").cloned().unwrap_or(Val::Num(0.0)));
        let n = Args { env: &e0, ..probe };
        let held = room(&n);
        let count = if n.keys.iter().any(|k| k.0 == "copies" || k.0 == "ring") {
            let ring = n.num("ring", 0.0)?;
            let c = if ring >= 1.0 { ring } else { n.num("copies", 1.0)? };
            if !(0.0..=MAX_COPIES as f32).contains(&c) {
                return n.bad("copies", format!("at most {MAX_COPIES}"));
            }
            c.round() as usize
        } else {
            held.map_or(1, <[String]>::len)
        };
        if count == 0 {
            return Ok(());
        }
        let lay = match (l.words[0].as_str(), word) {
            ("cut" | "keep" | "paint" | "raise" | "dent" | "inlay", "line" | "seam") => {
                return fault(
                    l,
                    format!("a {word} already lies on the skin: leave '{}' out", l.words[0]),
                    "for example: line 0,1,0.2 0,1.1,0 width=0.004 color=black, with by=-0.002 to press it in",
                );
            }
            (_, "line" | "seam") => Lay::Line,
            ("inlay", _) => Lay::Inlay,
            _ => Lay::No,
        };
        if count > 1 {
            own_number(l, &e, "i")?;
        }
        let twigs = self.twigs_in(h.frame);
        let land = self.landing(&n)?;
        let mut new: Vec<Item> = Vec::new();
        let mut spots: Vec<(Copy, Affine3A)> = Vec::new();
        let mut bends: Vec<Option<(Affine3A, f32)>> = Vec::new();
        for i in 0..count.max(1) {
            let mut ei = e.clone();
            if count > 1 {
                ei.insert("i".into(), Val::Num(i as f32));
            }
            ei.entry("i".into()).or_insert(Val::Num(0.0));
            put_place(held, &mut ei, i, count);
            let a = Args::new(l, from, &ei);
            let (places, _) = placing(&a, &twigs, Some(i))?;
            let own = if word == RAYS { a.raw("ray_color") } else { None };
            // The dark in an engraved line.
            let fill = if lay != Lay::No { a.raw("fill") } else { None };
            let colour = match own.or(fill).or(a.raw("color")).or(a.raw("colour")) {
                Some(c) => self.colour(l, c, &ei)?,
                // A real thing has colours of its own.
                None if word == "real" => self.colour(l, "#b0a89c", &ei)?,
                None => match self.model.items.iter().rev().find(|x| x.part == h.part && x.op == Op::Add) {
                    Some(x) => x.colour,
                    None => match self.model.parts[h.part]
                        .parent
                        .and_then(|p| self.model.items.iter().rev().find(|x| x.part == p))
                    {
                        Some(x) if op != Op::Paint => x.colour,
                        _ => self.colour(l, "#b0a89c", &ei)?,
                    },
                },
            };
            let blend = a.num("blend", 0.0)?.max(0.0);
            let hollow = a.num("hollow", 0.0)?.max(0.0);
            let painted = a.keys.iter().any(|k| k.0 == "color" || k.0 == "colour");
            let camo = camo_of(&a, !painted, |c| self.tone(l, c, &ei))?;
            let depth = if op == Op::Cut { a.num("depth", 0.0)? } else { 0.0 };
            if depth < 0.0 || depth == 0.0 && op == Op::Cut && a.raw("depth").is_some() {
                return a.bad(
                    "depth",
                    "how far under the skin the floor of the recess lies, more than 0 metres".into(),
                );
            }
            let depth = depth * h.frame.matrix3.x_axis.length();
            let (mut shape, own) = build(&a, word)?;
            if word == "real" {
                let mut new = [None; 3];
                for (k, c) in new.iter_mut().enumerate() {
                    if let Some(name) = a.raw(["color1", "color2", "color3"][k]) {
                        let i = self.colour(l, name, &ei)?;
                        *c = Some(self.model.colours[i].rgb);
                    }
                }
                real::recolour(&a, &mut shape, new)?;
            }
            if lay == Lay::Inlay
                && let Shape::Plate { line, half, bevel, .. } = &mut shape
                && !a.keys.iter().any(|k| k.0 == "thick")
            {
                // Deep enough to meet a bent skin all over.
                let (lo, hi) = line.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
                *half = (hi - lo).min_element() * 0.4;
                *bevel = 0.0;
            }
            let sides = a.num("sides", 0.0)?;
            if sides >= 1.0 {
                shape = match shape.with_sides(sides as usize) {
                    Some(s) => s,
                    None => return a.bad("sides", "only a ball, cyl or tube can have flat sides".into()),
                };
            }
            let mut op = op;
            if let Op::Press(way) = op {
                let by = a.num("by", 0.0)?;
                let by = if by > 0.0 { by } else { shape.thinnest() * 0.22 };
                op = Op::Press(by * way * h.frame.matrix3.x_axis.length());
            }
            // Lines and inlays may both press and paint.
            let mut ops = vec![op];
            if lay != Lay::No {
                let usual = if word == "seam" {
                    -a.nums("width")?.unwrap_or_default().into_iter().fold(0.0, f32::max) * 0.45
                } else {
                    0.0
                };
                let by = carved(&a, usual)?;
                let painted = painted || fill.is_some();
                if by == 0.0 && !painted {
                    return fault(
                        l,
                        format!("nothing would show of this {}", l.words[0]),
                        "give it a color=, or by=0.002 to raise it, or carve=0.002 fill=#201a14 to cut it in, or both",
                    );
                }
                ops.clear();
                if by != 0.0 {
                    ops.push(Op::Press(by * h.frame.matrix3.x_axis.length()));
                }
                if painted {
                    ops.push(Op::Paint);
                }
            }
            let only = match a.word("only") {
                None => None,
                Some(_) if !ops.contains(&Op::Paint) => {
                    return a.bad("only", "is for what colours: paint, or a line or inlay with color=".into());
                }
                Some(name) => Some(self.only(l, &name, h.part)?),
            };
            let bend = wrap_of(&a, self.wrap)?;
            let forks = if word == "line" || word == "seam" {
                a.num("forks", 0.0)?
            } else {
                0.0
            };
            if !(0.0..=40.0).contains(&forks) {
                return a.bad("forks", "0 to 40 side branches".into());
            }
            let fork = a.nums("fork").and_then(|f| match f.as_deref() {
                _ if forks == 0.0 => Ok((0.4, 40.0)),
                None => Ok((0.4, 40.0)),
                Some([l]) if (0.0..=2.0).contains(l) => Ok((*l, 40.0)),
                Some([l, t]) if (0.0..=2.0).contains(l) && (0.0..=90.0).contains(t) => Ok((*l, *t)),
                _ => a.bad(
                    "fork",
                    "how long a branch is as a share of the line, and how far it turns off in degrees: fork=0.4,40".into(),
                ),
            })?;
            let seed = if forks > 0.0 { a.num("seed", 1.0)? } else { 1.0 };
            // A rope or a plait in place of the tube.
            let mut twined = Vec::new();
            if word == "tube" {
                let (n, plait) = (a.num("strands", 0.0)?, a.flag("plait"));
                let lay = a.nums("lay")?;
                if n == 0.0 && !plait && lay.is_some() {
                    return a.bad("lay", "goes with strands=3 or plait: metres along the rope for one turn".into());
                }
                if n != 0.0 && !(2.0..=12.0).contains(&n) || plait && n != 0.0 && n != 3.0 {
                    return a.bad("strands", "2 to 12 that turn round each other; a plait has 3".into());
                }
                if n > 0.0 || plait {
                    if op != Op::Add {
                        return a.bad("strands", "a rope is added: leave the word before `tube` out".into());
                    }
                    let thick = match &shape {
                        Shape::Tube { stops, .. } => stops.iter().map(|s| s.wide).fold(0.0, f32::max),
                        _ => 0.0,
                    };
                    let lay = match lay.as_deref() {
                        None => thick * if plait { 6.0 } else { 7.0 },
                        Some([v]) if *v != 0.0 => *v,
                        _ => return a.bad("lay", "metres along the rope for one turn; below 0 it turns the other way".into()),
                    };
                    let n = if plait { 3 } else { n.round() as usize };
                    twined = crate::rope::strands(&shape, n, lay, plait).or_else(|e| a.bad("lay", e))?;
                    shape = twined.remove(0);
                }
            }
            // A pipe: a wall this thick, its ends open.
            let open = if matches!(word, "tube" | "cyl") { a.num("open", 0.0)? } else { 0.0 };
            let mut bore = None;
            if open != 0.0 {
                if op != Op::Add {
                    return a.bad("open", "is for a shape that is added, not for one that cuts or paints".into());
                }
                if !twined.is_empty() {
                    return a.bad("open", "a rope is no pipe: leave out open= or strands=".into());
                }
                if !(open > 0.0 && open < shape.thinnest() * 0.5) {
                    return a.bad("open", "how thick the wall is, less than half as thick as the whole".into());
                }
                let inside = match a.raw("inside") {
                    Some(c) => self.colour(l, c, &ei)?,
                    None => colour,
                };
                bore = shape.bored(open).map(|b| (b, inside));
                if let Shape::Tube { flat, .. } = &mut shape {
                    *flat = true;
                }
            }
            a.done(true)?;
            let within = if bore.is_some() {
                // Its bore cuts nothing else.
                self.pieces += 1;
                [&self.within[..], &[self.pieces]].concat()
            } else {
                self.within.clone()
            };
            for (c, op) in places
                .into_iter()
                .flat_map(|c| ops.iter().map(move |o| (c.clone(), *o)).collect::<Vec<_>>())
            {
                if self.model.items.len() + new.len() >= MAX_ITEMS {
                    return fault(l, format!("more than {MAX_ITEMS} shapes"), "use fewer copies");
                }
                let item = Item {
                    part: h.part,
                    op,
                    shape: shape.clone(),
                    word,
                    frame: Affine3A::IDENTITY,
                    back: Affine3A::IDENTITY,
                    stretch: 1.0,
                    blend,
                    hollow,
                    depth: if op == Op::Cut { depth } else { 0.0 },
                    camo: camo.clone(),
                    colour,
                    lay,
                    within: within.clone(),
                    only: only.clone().filter(|_| op == Op::Paint),
                    line: if l.kit { self.at } else { l.n },
                };
                let mut all = Vec::new();
                if forks > 0.0 {
                    let up = self.skin_way(h.part, h.frame * c.frame * own);
                    for shape in forked(&shape, forks as usize, fork, seed + i as f32 * 3.7, &up) {
                        all.push(Item { shape, ..item.clone() });
                    }
                }
                all.extend(twined.iter().map(|s| Item {
                    shape: s.clone(),
                    ..item.clone()
                }));
                if let Some((shape, colour)) = &bore {
                    all.push(Item {
                        shape: shape.clone(),
                        colour: *colour,
                        op: Op::Cut,
                        blend: 0.0,
                        ..item.clone()
                    });
                }
                all.insert(0, item);
                for item in all {
                    new.push(item);
                    spots.push((c.clone(), own));
                    bends.push(bend.map(|r| (h.frame, r)).or(self.wrap));
                }
            }
        }
        let (mut places, own): (Vec<Copy>, Vec<Affine3A>) = spots.into_iter().unzip();
        if let Some(on) = land {
            self.land(h.frame, &mut places, &on);
        }
        for (((mut item, c), own), bend) in new.into_iter().zip(places).zip(own).zip(bends) {
            let mut frame = h.frame * c.frame * own;
            // Words are never mirror writing, on the left side neither.
            if word == "text" && frame.matrix3.determinant() < 0.0 {
                frame *= Affine3A::from_scale(Vec3::new(-1.0, 1.0, 1.0));
            }
            if let Some((axis, r)) = bend {
                wrapped(&mut item, axis.inverse() * frame, r);
                item.place(axis);
                self.model.items.push(item);
                continue;
            }
            item.place(frame);
            if item.op != Op::Add && lay == Lay::No {
                self.bend_along(&mut item);
            }
            self.model.items.push(item);
        }
        Ok(())
    }

    /// Which way the skin of a part looks near a place, both in `frame`.
    fn skin_way(&self, part: usize, frame: Affine3A) -> impl Fn(Vec3) -> Vec3 + use<> {
        let solid: Vec<Item> = self
            .model
            .items
            .iter()
            .filter(|i| i.part == part && i.op == Op::Add)
            .cloned()
            .collect();
        let back = frame.inverse();
        move |p| {
            let p = frame.transform_point3(p);
            let near = solid.iter().min_by(|a, b| a.distance(p).abs().total_cmp(&b.distance(p).abs()));
            let Some(it) = near else { return Vec3::Y };
            let (lo, hi) = it.bounds();
            let e = (hi - lo).max_element() * 1e-3;
            let d = |v: Vec3| it.distance(p + v * e) - it.distance(p - v * e);
            back.transform_vector3(Vec3::new(d(Vec3::X), d(Vec3::Y), d(Vec3::Z)))
                .normalize_or(Vec3::Y)
        }
    }

    /// Turns the shapes a drawing added, from `first` on, into panes pressed
    /// and painted onto the skin of the part. `sheet` is the frame it was
    /// drawn in: it looks forward.
    fn stamped(&mut self, l: &Line, s: Stamp, first: usize, part: usize, sheet: Affine3A) -> Res<()> {
        let drawn = self.model.items.split_off(first);
        if let Some(i) = drawn
            .iter()
            .find(|i| i.part != part || !matches!(i.op, Op::Add | Op::Paint) || i.lay != Lay::No)
        {
            return fault(
                l,
                format!(
                    "a drawing to be laid on is made of plain shapes and paint, without parts, cuts and lines (this one has a {})",
                    i.word
                ),
                "put those into a line of their own: use NAME",
            );
        }
        let back = sheet.inverse();
        let flat: Vec<(Affine3A, Vec3, Vec3)> = drawn
            .iter()
            .map(|i| {
                let mut i = i.clone();
                let own = back * i.frame;
                i.place(own);
                let (lo, hi) = i.bounds();
                (own, lo, hi)
            })
            .collect();
        let (lo, hi) = flat.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), f| (a.min(f.1), b.max(f.2)));
        let deep = s.deep.unwrap_or((hi - lo).y.max((hi - lo).z) * 0.4);
        let grown = sheet.matrix3.x_axis.length();
        for (mut i, (own, lo, hi)) in drawn.into_iter().zip(flat) {
            // Drawn out through the skin, whatever its depth was.
            let k = deep / ((hi.x - lo.x) * 0.5).max(1e-6);
            let out = Affine3A::from_scale(Vec3::new(k, 1.0, 1.0)) * Affine3A::from_translation(Vec3::X * -(lo.x + hi.x) * 0.5);
            i.place(sheet * out * own);
            i.lay = Lay::Stamp;
            i.within = self.within.clone();
            i.blend = 0.0;
            i.hollow = 0.0;
            i.colour = s.fill.unwrap_or(i.colour);
            if i.op == Op::Add && s.by != 0.0 {
                self.model.items.push(Item {
                    op: Op::Press(s.by * grown),
                    only: None,
                    ..i.clone()
                });
            }
            if s.painted {
                i.op = Op::Paint;
                self.model.items.push(i);
            }
        }
        Ok(())
    }

    /// `only=NAME`: the colour or the parts that paint keeps to.
    fn only(&self, l: &Line, name: &str, part: usize) -> Res<Only> {
        let m = &self.model;
        if m.items.iter().any(|i| i.part == part && i.word == crate::body::WORD) {
            return fault(
                l,
                "only= does not work on a person's own body",
                "place the paint so that it meets only what it should",
            );
        }
        if let Some(c) = m.colours.iter().position(|c| c.name == name) {
            return Ok(Only::Colour(c));
        }
        let parts: Vec<usize> = (0..m.parts.len()).filter(|i| matches(&m.parts[*i], name)).collect();
        if parts.is_empty() {
            return fault(
                l,
                format!("only={name} is neither a colour nor a part above this line"),
                "for example: paint ball ... color=white only=fur",
            );
        }
        let near: Vec<usize> = parts.into_iter().filter(|p| m.melted(*p) == m.melted(part)).collect();
        if near.is_empty() {
            return fault(
                l,
                format!(
                    "paint on '{}' does not come to the part '{name}', which stands on its own",
                    m.parts[part].name
                ),
                format!("write `to {name}` above it, or let the parts run together with melt="),
            );
        }
        Ok(Only::Parts(near))
    }

    /// A plate that paints or cuts a curved plate and has the same `curve=`
    /// lies along it: the bend is that of the whole sheet, not one of its
    /// own over its smaller width.
    fn bend_along(&self, item: &mut Item) {
        let Shape::Plate {
            curve, plane, mid, reach, ..
        } = &mut item.shape
        else {
            return;
        };
        if *curve == 0.0 {
            return;
        }
        for host in self.model.items.iter().rev().filter(|i| i.part == item.part && i.op == Op::Add) {
            let Shape::Plate {
                curve: c,
                plane: p,
                mid: m,
                reach: r,
                ..
            } = &host.shape
            else {
                continue;
            };
            let way = host.back * item.frame;
            if c == curve && p == plane && way.matrix3.abs_diff_eq(glam::Mat3A::IDENTITY, 1e-3) {
                *mid = m - plane.flat(way.translation.into()).0.x;
                *reach = *r;
                return;
            }
        }
    }

    /// The twigs as seen from a part.
    fn twigs_in(&self, frame: Affine3A) -> Vec<(Vec3, Vec3)> {
        let back = frame.inverse();
        let there = |t: &(Vec3, Vec3)| (back.transform_point3(t.0), back.transform_vector3(t.1));
        self.twigs.iter().map(there).collect()
    }

    /// What `land` falls on: everything there is, or with `land=ground` only
    /// the parts of that name. `land=floor` is height 0.
    fn landing(&self, a: &Args) -> Res<Option<Vec<usize>>> {
        let Some(name) = a.word("land") else {
            return Ok(a.flag("land").then(|| (0..self.model.parts.len()).collect()));
        };
        let v: Vec<usize> = (0..self.model.parts.len())
            .filter(|i| matches(&self.model.parts[*i], &name))
            .collect();
        if v.is_empty() && name != "floor" {
            let all: Vec<&str> = self.model.parts.iter().map(|p| p.name.as_str()).take(60).collect();
            return a
                .bad("land", format!("there is no part '{name}' to land on"))
                .map_err(|e: Fault| Fault {
                    hint: format!("parts so far: {}; or land=floor", all.join(" ")),
                    ..e
                });
        }
        Ok(Some(v))
    }

    fn notes_pair(&mut self, line: &Line, stem: &str, parent: Option<usize>, many: usize) {
        let on = parent.map_or("", |p| self.model.parts[p].stem.as_str());
        let text = format!(
            "line {}: `pair` on '{on}', which is on both sides already, makes {many} x '{stem}'. For one on each side leave `pair` out",
            line.n
        );
        if !self.model.notes.contains(&text) {
            self.model.notes.push(text);
        }
    }

    /// Lets each copy fall straight down onto the parts `on` as they stand
    /// there already, or onto the floor.
    fn land(&self, frame: Affine3A, all: &mut [Copy], on: &[usize]) {
        let mut under = self.model.clone();
        if on.len() < under.parts.len() {
            under.items.retain(|i| on.contains(&i.part));
        }
        let f = crate::field::Field::new(&under);
        let back = frame.inverse();
        let down = |c: &Copy| {
            let p = (frame * c.frame).transform_point3(Vec3::ZERO);
            back.transform_point3(Vec3::new(p.x, f.floor(p), p.z))
        };
        let work: Vec<&Copy> = all.iter().collect();
        let to = crate::mesh::spread(work.chunks(64).collect(), |c| c.iter().map(|c| down(c)).collect::<Vec<_>>());
        for (c, p) in all.iter_mut().zip(to.into_iter().flatten()) {
            c.frame.translation = p.into();
        }
    }

    /// `branches height= crown= ...`: the wood of a tree.
    fn branches(&mut self, l: &Line, env: &Env, h: &Here) -> Res<()> {
        let e = with_here(env, h);
        let known = [
            "height", "crown", "lean", "r", "twigs", "gnarl", "droop", "seed", "color", "colour", "sides",
        ];
        let (places, _) = placing_each(l, 1, &e, &known, &[])?;
        for c in &places {
            let mut e = e.clone();
            e.insert("i".into(), Val::Num(c.n as f32 - 1.0));
            let a = Args::new(l, 1, &e);
            placing(&a, &[], Some(0))?;
            let height = a.num("height", 4.0)?;
            if height <= 0.0 {
                return a.bad("height", "must be more than 0".into());
            }
            let crown = a.vec("crown", true)?.unwrap_or(Vec3::new(0.75, 0.6, 0.75) * height);
            if crown.min_element() <= 0.0 {
                return a.bad("crown", "three sizes: forward,up,right".into());
            }
            let r = a.num("r", height * 0.04)?;
            if r <= 0.0 {
                return a.bad("r", "must be more than 0".into());
            }
            let t = crate::branch::Tree {
                height,
                crown,
                lean: a.vec("lean", false)?.unwrap_or(Vec3::ZERO),
                r,
                twigs: a.num("twigs", 100.0)?.clamp(2.0, 1100.0) as usize,
                gnarl: a.num("gnarl", 0.3)?.clamp(0.0, 2.0),
                droop: a.num("droop", 0.0)?.clamp(-1.0, 1.5),
                seed: a.num("seed", 1.0)? as i32 as u32,
            };
            let colour = match a.raw("color").or(a.raw("colour")) {
                Some(c) => self.colour(l, c, &e)?,
                None => self.colour(l, "#6b4a30", &e)?,
            };
            let sides = a.num("sides", 0.0)? as usize;
            a.done(false)?;
            let g = crate::branch::grow(&t);
            if self.model.items.len() + g.boughs.len() >= MAX_ITEMS {
                return fault(l, format!("more than {MAX_ITEMS} shapes"), "use fewer twigs");
            }
            let frame = h.frame * c.frame;
            self.twigs = g
                .twigs
                .iter()
                .map(|(p, w)| (frame.transform_point3(*p), frame.transform_vector3(*w)))
                .collect();
            for (nth, b) in g.boughs.iter().enumerate() {
                let line = if sides > 0 || b.at.len() < 3 {
                    b.at.iter().enumerate().map(|(i, p)| (*p, i as f32)).collect()
                } else {
                    smooth_line(&b.at, 2, false)
                };
                let end = (b.r.len() - 1) as f32;
                let rs: Vec<(f32, f32)> = b.r.iter().map(|r| (*r, *r)).collect();
                let stops = line
                    .iter()
                    .map(|(p, t)| {
                        let r = spread_radius(&rs, t / end).0.max(1e-4);
                        Stop {
                            at: *p,
                            wide: r,
                            thin: r,
                            side: Vec3::Z,
                        }
                    })
                    .collect();
                let mut shape = Shape::Tube {
                    stops,
                    // The trunk stands on the ground.
                    flat: nth == 0,
                };
                if sides > 0 {
                    shape = shape.clone().with_sides(sides).unwrap_or(shape);
                }
                // Thick ones flow into each other; thin ones just touch.
                let thick = b.r[0] > r * 0.16 && sides == 0;
                let mut item = Item {
                    only: None,
                    part: h.part,
                    op: Op::Add,
                    shape,
                    word: "branches",
                    frame: Affine3A::IDENTITY,
                    back: Affine3A::IDENTITY,
                    stretch: 1.0,
                    blend: if thick { b.r[0] * 0.8 } else { 0.0 },
                    hollow: 0.0,
                    depth: 0.0,
                    camo: None,
                    colour,
                    lay: Lay::No,
                    within: self.within.clone(),
                    line: if l.kit { self.at } else { l.n },
                };
                item.place(frame);
                self.model.items.push(item);
            }
        }
        Ok(())
    }
}

/// A part's name inside a kit piece: "tip" in "wing" is "wing_tip". With a
/// ~ it stands beside it instead: "~elbow" in "arm2" is "elbow2".
/// Whether a `fin` line asks for rays.
/// Side branches of a line, thinner and running to a point, to its two sides
/// in turn. `up` tells which way the skin looks.
fn forked(line: &Shape, n: usize, (long, turn): (f32, f32), seed: f32, up: &impl Fn(Vec3) -> Vec3) -> Vec<Shape> {
    let Shape::Tube { stops, .. } = line else { return vec![] };
    let mut far = vec![0.0f32];
    for w in stops.windows(2) {
        far.push(far[far.len() - 1] + w[0].at.distance(w[1].at));
    }
    let all = far[far.len() - 1];
    let by_chance = |k: usize, m: f32| crate::noise::hash1(seed * 17.3 + k as f32 * 5.1 + m);
    (0..n)
        .map(|k| {
            let t = (k as f32 + 0.6 + (by_chance(k, 0.1) - 0.5) * 0.6) / (n as f32 + 0.4) * 0.92;
            let i = far.iter().position(|f| *f >= t * all).unwrap_or(1).clamp(1, stops.len() - 1);
            let s = stops[i];
            let mut way = (stops[i].at - stops[i - 1].at).normalize_or(Vec3::X);
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let up = up(s.at);
            way = Quat::from_axis_angle(up, (side * turn * (0.75 + 0.5 * by_chance(k, 0.2))).to_radians()) * way;
            let length = long * all * (1.0 - t * 0.6) * (0.65 + 0.6 * by_chance(k, 0.3));
            let steps = 12;
            let mut at = s.at;
            let stops = (0..=steps)
                .map(|j| {
                    let u = j as f32 / steps as f32;
                    let stop = Stop {
                        at,
                        wide: (s.wide * 0.8 * (1.0 - u * u)).max(1e-6),
                        thin: (s.thin * 0.8 * (1.0 - u * u)).max(1e-6),
                        side: s.side,
                    };
                    // It bends back towards the way of the line, and wanders.
                    let bend = -side * turn * 0.75 / steps as f32 + (by_chance(k * 31 + j, 0.4) - 0.5) * 14.0;
                    way = Quat::from_axis_angle(up, bend.to_radians()) * way;
                    at += way * length / steps as f32;
                    stop
                })
                .collect();
            Shape::Tube { stops, flat: false }
        })
        .collect()
}

fn rayed(l: &Line, env: &Env) -> bool {
    l.words.iter().any(|w| {
        w.strip_prefix("rays=")
            .is_some_and(|v| v == "tips" || number(v, env).map_or(true, |n| n >= 1.0))
    })
}

fn full_name(name: &str, scope: &Scope) -> String {
    match name.strip_prefix('~') {
        Some(n) => format!("{n}{}", scope.prefix.trim_start_matches(|c: char| !c.is_ascii_digit())),
        None if scope.prefix.is_empty() => name.to_string(),
        None => format!("{}_{name}", scope.prefix),
    }
}

fn matches(p: &Part, name: &str) -> bool {
    if p.name == name || p.stem == name {
        return true;
    }
    // "wing2" both sides, "wing_r" all on the right.
    name.strip_prefix(p.stem.as_str())
        .is_some_and(|rest| rest == p.index || !p.side.is_empty() && rest.strip_prefix('_') == Some(p.side))
}

fn with_here(env: &Env, h: &Here) -> Env {
    let mut e = env.clone();
    for (k, v) in [("n", h.n), ("of", h.of), ("side", h.side)] {
        // The text's own `let n` comes first.
        if !env.contains_key(&format!("let {k}")) {
            e.insert(k.into(), Val::Num(v));
        }
    }
    // `i` counts copies from 0, but for a `let i` or a round of `for i`.
    if h.of > 1.0 && !env.contains_key("let i") && !env.contains_key("for i") {
        e.insert("i".into(), Val::Num(h.n - 1.0));
    }
    for (k, v) in &h.own {
        e.insert(k.clone(), v.clone());
    }
    e
}

fn condition(text: &str, env: &Env) -> Result<bool, String> {
    // Words compare too: if kind==bat
    for (op, want) in [("==", true), ("!=", false)] {
        if let Some((a, b)) = text.split_once(op) {
            let word = |t: &str| match env.get(t) {
                Some(Val::Word(w)) => Some(w.clone()),
                Some(_) => None,
                None => t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_').then(|| t.to_string()),
            };
            if matches!(env.get(a), Some(Val::Word(_))) || matches!(env.get(b), Some(Val::Word(_))) {
                return Ok((word(a) == word(b)) == want);
            }
        }
    }
    number(text, env).map(|v| v != 0.0)
}

fn spread_radius(r: &[(f32, f32)], t: f32) -> (f32, f32) {
    // r=0.1,0.08,0.02 is spread over the whole length.
    if r.len() == 1 {
        return r[0];
    }
    let x = t.clamp(0.0, 1.0) * (r.len() - 1) as f32;
    let i = (x as usize).min(r.len() - 2);
    let f = x - i as f32;
    (r[i].0 + (r[i + 1].0 - r[i].0) * f, r[i].1 + (r[i + 1].1 - r[i].1) * f)
}

/// The shape, and how it sits in its own frame.
fn build(a: &Args, word: &str) -> Res<(Shape, Affine3A)> {
    let none = Affine3A::IDENTITY;
    let shift = |v: Vec3| Affine3A::from_translation(v);
    let need = |key: &str, what: &str| fault::<f32>(a.line, format!("a {word} needs {key}"), what.to_string());
    let positive = |key: &str, v: f32| -> Res<f32> { if v > 0.0 { Ok(v) } else { a.bad(key, "must be more than 0".into()) } };
    // `base`: the middle of the underside instead of the middle.
    match word {
        "ball" => {
            let r = match (a.vec("size", true)?, a.vec("r", true)?) {
                (Some(s), _) => s * 0.5,
                (_, Some(r)) => r,
                _ => return need("size", "for example: ball size=0.3,0.4,0.3 or r=0.2").map(|_| unreachable()),
            };
            positive("size", r.min_element())?;
            Ok((Shape::Ball { r }, none))
        }
        "box" => {
            let Some(s) = a.vec("size", true)? else {
                return need("size", "for example: box size=1,0.5,0.3").map(|_| unreachable());
            };
            positive("size", s.min_element())?;
            let top = match a.nums("top")? {
                None => Vec2::ONE,
                Some(v) if v.len() == 1 => Vec2::splat(v[0]),
                Some(v) if v.len() == 2 => Vec2::new(v[0], v[1]),
                Some(_) => {
                    return a.bad(
                        "top",
                        "one or two numbers: how big the top is, 1 = same, 0 = a point or ridge".into(),
                    );
                }
            };
            let up = if a.flag("base") { s.y * 0.5 } else { 0.0 };
            let round = a.num("round", 0.0)?.max(0.0);
            Ok((
                Shape::Box {
                    h: s * 0.5,
                    round,
                    top: top.max(Vec2::ZERO),
                },
                shift(Vec3::Y * up),
            ))
        }
        "cyl" => {
            let r = match a.nums("r")? {
                Some(v) if v.len() == 1 => (v[0], v[0]),
                Some(v) if v.len() == 2 => (v[0], v[1]),
                _ => return need("r", "for example: cyl r=0.2 height=1, or r=0.2,0.1 for bottom and top").map(|_| unreachable()),
            };
            positive("r", r.0.max(r.1))?;
            let round = a.num("round", 0.0)?.clamp(0.0, r.0.max(r.1));
            let (h, own) = if a.points.len() == 2 {
                let (p, q) = (a.point(a.points[0])?, a.point(a.points[1])?);
                a.raw("height");
                a.flag("base");
                ((q - p).length(), Affine3A::from_rotation_translation(aim(q - p), p))
            } else {
                let h = a.num("height", 0.0)?;
                if h <= 0.0 {
                    return need("height", "or two places: cyl 0,0,0 0,1,0 r=0.2").map(|_| unreachable());
                }
                (h, shift(Vec3::Y * if a.flag("base") { 0.0 } else { -h * 0.5 }))
            };
            positive("height", h)?;
            Ok((
                Shape::Cyl {
                    r0: r.0.max(0.0),
                    r1: r.1.max(0.0),
                    h,
                    round,
                },
                own,
            ))
        }
        "tube" => {
            if a.points.len() < 2 {
                return need(
                    "two or more places, or the name of a path written above it",
                    "for example: tube 0,0,0 0,0.5,0.1 0,1,0 r=0.1,0.02",
                )
                .map(|_| unreachable());
            }
            let pts = a.points.iter().map(|p| a.point(p)).collect::<Res<Vec<_>>>()?;
            let Some(r) = a.raw("r") else {
                return need(
                    "r",
                    "how thick: r=0.1, or r=0.1,0.02 from start to end, or 0.1x0.03 for wide and thin",
                )
                .map(|_| unreachable());
            };
            let mut rs = Vec::new();
            for t in split(r, ',') {
                let v = split(t, 'x').into_iter().map(|t| number(t, a.env)).collect::<Result<Vec<_>, _>>();
                // Names with an x in them are not two numbers.
                let v = match v {
                    Ok(v) => v,
                    Err(_) => vec![number(t, a.env).or_else(|e| a.bad("r", e))?],
                };
                rs.push(match v[..] {
                    [r] => (r, r),
                    [w, t] => (w, t),
                    _ => return a.bad("r", "write 0.1 or 0.1x0.03".into()),
                });
            }
            if rs.iter().any(|r| r.0 < 0.0 || r.1 < 0.0) || rs.iter().all(|r| r.0 <= 0.0) {
                return a.bad("r", "must be more than 0".into());
            }
            let side = direction(a, "wide")?.unwrap_or(Vec3::Z);
            let closed = a.flag("closed");
            // With few sides every place is a corner.
            let straight = a.flag("straight") || a.num("sides", 0.0)? >= 1.0;
            let round = a.num("round", 0.0)?;
            if round < 0.0 {
                return a.bad("round", "how round the corners are, in metres".into());
            }
            let line = if round > 0.0 {
                round_corners(&pts, round, closed)
            } else if straight {
                let mut v: Vec<(Vec3, f32)> = pts.iter().enumerate().map(|(i, p)| (*p, i as f32)).collect();
                if closed {
                    v.push((pts[0], pts.len() as f32));
                }
                v
            } else {
                let mut v = smooth_line(&pts, if pts.len() > 12 { 3 } else { 6 }, closed);
                if closed {
                    v.push((pts[0], pts.len() as f32));
                }
                v
            };
            // Thickness changes evenly from place to place.
            let end = if closed { pts.len() } else { pts.len() - 1 } as f32;
            let mut line = line;
            if line.len() == 2 && rs.len() > 2 {
                let (p, q) = (line[0].0, line[1].0);
                let k = (rs.len() - 1) * 3;
                line = (0..=k)
                    .map(|i| (p + (q - p) * (i as f32 / k as f32), i as f32 / k as f32))
                    .collect();
            }
            let stops = line
                .iter()
                .map(|(p, t)| {
                    let (w, th) = spread_radius(&rs, t / end);
                    Stop {
                        at: *p,
                        wide: w.max(1e-4),
                        thin: th.max(1e-4),
                        side,
                    }
                })
                .collect();
            let flat = a.flag("flat");
            Ok((Shape::Tube { stops, flat }, none))
        }
        "lathe" => {
            let mut line = a.flat_points()?;
            if line.len() < 2 {
                return need("two or more points radius,height", "for example: lathe 0.2,0 0.3,0.2 0.1,0.5").map(|_| unreachable());
            }
            if line.iter().any(|p| p.x < 0.0) {
                return a.bad("lathe", "a radius cannot be below 0 (points are radius,height)".into());
            }
            if a.flag("smooth") {
                line = smooth_line(&line, 6, false)
                    .into_iter()
                    .map(|p| Vec2::new(p.0.x.max(0.0), p.0.y))
                    .collect();
            }
            // Close it along the middle, unless it already comes back.
            let (first, last) = (line[0], line[line.len() - 1]);
            if (first - last).length() < 1e-5 {
                line.pop();
            } else {
                if last.x > 1e-6 {
                    line.push(Vec2::new(0.0, last.y));
                }
                if first.x > 1e-6 {
                    line.insert(0, Vec2::new(0.0, first.y));
                }
            }
            let oval = positive("oval", a.num("oval", 1.0)?)?;
            Ok((Shape::Lathe { line }, Affine3A::from_scale(Vec3::new(1.0, 1.0, oval))))
        }
        "plate" => {
            let mut line = a.flat_points()?;
            if a.flag("mirror") {
                let front = a.word("plane").as_deref() == Some("front");
                mirrored(&mut line, !front as usize);
            }
            if line.len() < 3 {
                return need("three or more points", "for example: plate 0,0 1,0 0.5,1 thick=0.02 plane=front").map(|_| unreachable());
            }
            let plane = match a.word("plane").as_deref() {
                None | Some("side") => Plane::Side,
                Some("front") => Plane::Front,
                Some("top") => Plane::Top,
                Some(w) => {
                    return a.bad(
                        "plane",
                        format!("'{w}' is not one: side (forward,up), front (right,up) or top (forward,right)"),
                    );
                }
            };
            let thick = positive("thick", a.num("thick", 0.02)?)?;
            if a.flag("smooth") {
                line = smooth_line(&line, 5, true).into_iter().map(|p| p.0).collect();
            }
            let bevel = a.num("bevel", 0.0)?.clamp(0.0, thick * 0.5);
            let (lo, hi) = line.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
            Ok((
                Shape::Plate {
                    line,
                    half: thick * 0.5,
                    bevel,
                    curve: a.num("curve", 0.0)?,
                    plane,
                    mid: (lo + hi) * 0.5,
                    reach: (hi - lo) * 0.5,
                },
                none,
            ))
        }
        "ring" => {
            let r = a.nums("r")?.unwrap_or_default();
            let (big, other) = match r[..] {
                [r] => (r, r),
                [f, r] => (f, r),
                _ => {
                    return need(
                        "r",
                        "one number, or two for an oval: r=0.3,0.2 is half as long forward and half as wide right",
                    )
                    .map(|_| unreachable());
                }
            };
            positive("r", big.min(other))?;
            let t = a.nums("thick")?.unwrap_or(vec![big.min(other) * 0.2]);
            let (w, h) = (t[0] * 0.5, t.get(1).copied().unwrap_or(t[0]) * 0.5);
            positive("thick", w.min(h))?;
            let arc = a.num("arc", 360.0)?.clamp(1.0, 360.0);
            if (big - other).abs() > 1e-6 {
                // Half the arc to each side of the front.
                let n = 48;
                let stops = (0..=n)
                    .map(|k| {
                        let (s, c) = ((k as f32 / n as f32 - 0.5) * arc.to_radians()).sin_cos();
                        Stop {
                            at: Vec3::new(c * big, 0.0, s * other),
                            wide: h,
                            thin: w,
                            side: Vec3::Y,
                        }
                    })
                    .collect();
                return Ok((Shape::Tube { stops, flat: false }, none));
            }
            Ok((
                Shape::Ring {
                    big,
                    wide: w,
                    tall: h,
                    arc,
                },
                none,
            ))
        }
        "line" | "seam" => {
            let pts = a.points.iter().map(|p| a.point(p)).collect::<Res<Vec<_>>>()?;
            if pts.len() < 2 {
                return need(
                    "two or more places, or the name of a path written above it",
                    "for example: line 0,1,0.2 0.1,1.1,0 width=0.004 color=black",
                )
                .map(|_| unreachable());
            }
            if a.raw("width").is_none() {
                return need("width", "in metres, for example: width=0.004").map(|_| unreachable());
            }
            let widths = a.nums("width")?.unwrap_or_default();
            if widths.iter().any(|w| *w < 0.0) {
                return a.bad("width", "must not be below 0".into());
            }
            positive("width", widths.iter().copied().fold(0.0, f32::max))?;
            let taper = match a.nums("taper")?.as_deref() {
                None => (0.0, 0.0),
                Some([t]) if *t >= 0.0 => (*t, *t),
                Some([t, u]) if *t >= 0.0 && *u >= 0.0 => (*t, *u),
                _ => {
                    return a.bad(
                        "taper",
                        "metres over which an end runs to a point: one number, or two for start and end".into(),
                    );
                }
            };
            let closed = a.flag("closed") && pts.len() > 2;
            // Close together, so that each bit of it finds the skin.
            let spans = pts.len() - 1 + closed as usize;
            let n = 120usize.div_ceil(spans).clamp(3, 40);
            let mut line: Vec<Vec3> = if a.flag("straight") || pts.len() == 2 {
                (0..spans)
                    .flat_map(|i| {
                        let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
                        (0..n).map(move |k| p.lerp(q, k as f32 / n as f32))
                    })
                    .chain((!closed).then(|| pts[pts.len() - 1]))
                    .collect()
            } else {
                smooth_line(&pts, n, closed).into_iter().map(|p| p.0).collect()
            };
            if closed {
                line.push(pts[0]);
                if taper != (0.0, 0.0) {
                    return a.bad("taper", "a closed line has no ends".into());
                }
            }
            let widths: Vec<(f32, f32)> = widths.into_iter().map(|w| (w, w)).collect();
            let mut far = vec![0.0f32];
            for w in line.windows(2) {
                far.push(far[far.len() - 1] + w[0].distance(w[1]));
            }
            let long = far[far.len() - 1].max(1e-9);
            let stop = |(at, far): (Vec3, f32)| {
                let end = |t: f32, d: f32| if t > 0.0 { (d / t).min(1.0) } else { 1.0 };
                let half = spread_radius(&widths, far / long).0 * 0.5 * end(taper.0, far).min(end(taper.1, long - far));
                Stop {
                    at,
                    wide: half.max(1e-6),
                    thin: half.max(1e-6),
                    side: Vec3::Z,
                }
            };
            Ok((
                Shape::Tube {
                    stops: line.into_iter().zip(far.iter().copied()).map(stop).collect(),
                    flat: false,
                },
                none,
            ))
        }
        "fin" => Ok((fin_shape(a, None)?, none)),
        RAYS => Ok((fin_shape(a, Some(()))?, none)),
        "loft" => loft_shape(a).map(|s| (s, none)),
        "real" => real::shape(a),
        "text" => {
            let said = a.flags.iter().find_map(|f| match a.env.get(*f) {
                _ if f.starts_with('"') => Some((*f, f.trim_matches('"').to_string())),
                Some(Val::Word(w)) => Some((*f, w.clone())),
                _ => None,
            });
            let Some((flag, said)) = said else {
                return need(
                    "words in quotes",
                    "for example: text \"FIRST AID\" height=0.1 thick=0.01 face=front",
                )
                .map(|_| unreachable());
            };
            a.used.borrow_mut().push(flag.into());
            // Sums between braces: text "NO {i+1}".
            let mut words = String::new();
            let mut rest = said.as_str();
            while let Some((before, after)) = rest.split_once('{') {
                let Some((sum, after)) = after.split_once('}') else {
                    return a.bad("text", "a { without its }".into());
                };
                let v = number(&sum.replace(' ', ""), a.env).or_else(|e| a.bad("text", e))?;
                words += &format!("{before}{}", (v * 100.0).round() / 100.0);
                rest = after;
            }
            words += rest;
            let height = positive("height", a.num("height", 0.1)?)?;
            let hand = Hand {
                height,
                thick: positive("thick", a.num("thick", height * 0.12)?)?,
                bold: a.num("bold", 0.18)?.clamp(0.04, 0.32),
                space: a.num("space", 0.15)?.clamp(0.0, 3.0),
                width: match a.num("width", 0.0)? {
                    w if w > 0.0 => Some(w),
                    _ => None,
                },
                bevel: a.num("bevel", 0.0)?.max(0.0),
            };
            let letters = Letters::new(&words, hand).or_else(|e| a.bad("text", e))?;
            // Which way they look: to the reader, and what is up for them.
            let (out, up) = match a.word("face").as_deref() {
                None | Some("front") => (Vec3::X, Vec3::Y),
                Some("back") => (-Vec3::X, Vec3::Y),
                Some("right") => (Vec3::Z, Vec3::Y),
                Some("left") => (-Vec3::Z, Vec3::Y),
                Some("up") => (Vec3::Y, -Vec3::X),
                Some("down") => (-Vec3::Y, Vec3::X),
                Some(w) => return a.bad("face", format!("'{w}' is not a side: front back right left up down")),
            };
            let own = Affine3A::from_mat3(glam::Mat3::from_cols(up.cross(out), up, out));
            Ok((Shape::Text(std::sync::Arc::new(letters)), own))
        }
        "hull" => {
            let pts = a.points.iter().map(|p| a.point(p)).collect::<Res<Vec<_>>>()?;
            let round = a.num("round", 0.0)?.max(0.0);
            match hull_shape(pts, round) {
                Some(s) => Ok((s, none)),
                None => a.bad("hull", "give four or more places that are not all in one plane".into()),
            }
        }
        "stone" => {
            let Some(size) = a.vec("size", true)? else {
                return need("size", "for example: stone size=1,0.8,1.2 seed=3").map(|_| unreachable());
            };
            positive("size", size.min_element())?;
            let blocky = a.num("blocky", 0.6)?;
            if !(0.0..=1.0).contains(&blocky) {
                return a.bad("blocky", "from 0 (broken any way) to 1 (nearly a box)".into());
            }
            let (chips, steps) = (a.num("chips", 7.0)?, a.num("steps", 0.0)?);
            if !(0.0..=20.0).contains(&chips) {
                return a.bad("chips", "0 to 20 corners to knock off".into());
            }
            if !(0.0..=8.0).contains(&steps) {
                return a.bad("steps", "0 to 8 lower blocks around it".into());
            }
            // Each copy is another stone.
            let nth = |k: &str| if let Some(Val::Num(v)) = a.env.get(k) { *v } else { 0.0 };
            let copy = (nth("i") * 131.0 + (nth("side") < 0.0) as u8 as f32 * 67.0) as i32;
            let r = crate::rock::Rock {
                size,
                seed: ((a.num("seed", 1.0)? * 1000.0) as i32).wrapping_add(copy) as u32,
                blocky,
                chips: chips as usize,
                steps: steps as usize,
                round: a.num("round", size.min_element() * 0.05)?.max(0.0),
            };
            let up = if a.flag("base") { size.y * 0.5 } else { 0.0 };
            match crate::rock::rock(&r) {
                Some(s) => Ok((s, shift(Vec3::Y * up))),
                None => a.bad("seed", "this stone broke to nothing; take another seed".into()),
            }
        }
        _ => skin(a).map(|s| (s, none)),
    }
}

/// `wrap=0.04`: how far from the axis a flat thing is bent around it.
fn wrap_of(a: &Args, outer: Option<(Affine3A, f32)>) -> Res<Option<f32>> {
    if a.raw("wrap").is_none() {
        return Ok(None);
    }
    let r = a.num("wrap", 0.0)?;
    if r <= 0.0 || !r.is_finite() {
        return a.bad("wrap", "the radius it goes around, in metres: wrap=0.04".into());
    }
    if outer.is_some() {
        return a.bad("wrap", "this is in a piece that is wrapped already".into());
    }
    Ok(Some(r))
}

/// Bends a shape around the up axis: `own` lays it on the flat sheet.
fn wrapped(item: &mut Item, own: Affine3A, r: f32) {
    if let Shape::Tube { stops, flat } = &item.shape {
        item.shape = Shape::Tube {
            stops: crate::shape::tube_around(stops, own, r),
            flat: *flat,
        };
        return;
    }
    let m = &own.matrix3;
    item.shape = Shape::Wrap(Box::new(crate::shape::Wrap {
        what: item.shape.clone(),
        back: own.inverse(),
        stretch: m.x_axis.length().min(m.y_axis.length()).min(m.z_axis.length()),
        r,
        deep: item.op == Op::Paint || matches!(item.op, Op::Press(_)),
    }));
}

/// `path NAME 0,0,0 0.5,0.2,0 ...` or `path NAME helix r=0.2 height=1
/// turns=3`: places by one name.
fn path(l: &Line, env: &Env) -> Res<(String, Vec<String>)> {
    let example = "for example: path spine 0,1,0 0.5,1.2,0 1,1,0, or: path coil helix r=0.1 height=0.5 turns=6";
    let Some(name) = l.words.get(1).filter(|w| !w.contains([',', '='])) else {
        return fault(l, "a path needs a name", example);
    };
    let taken = [
        "helix", "spiral", "smooth", "straight", "closed", "flat", "base", "pair", "round", "shell", "land", "level", "cling", "follow",
        "mirror", "up", "down", "front", "back", "left", "right", "in", "out", "tip", "twigs",
    ];
    if taken.contains(&name.as_str()) || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return fault(
            l,
            format!("a path cannot be called '{name}'"),
            "take a word that means nothing else, for example: spine",
        );
    }
    let a = Args::new(l, 2, env);
    let at = a.vec("at", false)?.unwrap_or(Vec3::ZERO);
    let mut pts: Vec<Vec3>;
    let spiral = a.flag("spiral");
    if a.flag("helix") || spiral {
        let r = match a.nums("r")?.as_deref() {
            Some([r]) if !spiral => (*r, *r),
            Some([p, q]) => (*p, *q),
            _ if spiral => return fault(l, "a spiral needs r", "how far from its middle it starts and ends: r=0.01,0.1"),
            _ => {
                return fault(
                    l,
                    "a helix needs r",
                    "how far from its middle, at the start and the end: r=0.2 or r=0.2,0.1",
                );
            }
        };
        let turns = a.num("turns", 1.0)?;
        if r.0 < 0.0 || r.1 < 0.0 || r.0.max(r.1) <= 0.0 || !(0.05..=60.0).contains(&turns) {
            return fault(l, "a helix has r more than 0, and 0.05 to 60 turns", example);
        }
        let height = a.num("height", 0.0)?;
        let from = a.num("from", 0.0)?;
        let way = if a.flag("left") { -360.0 } else { 360.0 };
        let n = (turns * 12.0).ceil().max(4.0) as usize;
        pts = (0..=n)
            .map(|k| {
                let t = k as f32 / n as f32;
                let (s, c) = (from + way * turns * t).to_radians().sin_cos();
                let r = r.0 + (r.1 - r.0) * t;
                at + Vec3::new(c * r, height * t, s * r)
            })
            .collect();
    } else {
        pts = a.points.iter().map(|p| a.point(p).map(|p| p + at)).collect::<Res<Vec<_>>>()?;
        if pts.len() < 2 {
            return fault(l, "a path needs two or more places", example);
        }
        if a.flag("closed") {
            pts.push(pts[0]);
        }
        if a.flag("straight") {
            // Places close together leave a smooth line no room to swing out.
            let ends = pts.clone();
            pts = ends
                .windows(2)
                .flat_map(|w| (0..10).map(|k| w[0].lerp(w[1], k as f32 / 10.0)))
                .collect();
            pts.push(ends[ends.len() - 1]);
        }
    }
    a.done(true)?;
    Ok((
        name.clone(),
        pts.iter().map(|p| format!("{:.6},{:.6},{:.6}", p.x, p.y, p.z)).collect(),
    ))
}

/// A line that goes straight, with a bow of radius `r` at each corner, as a
/// bent pipe has. The second number counts the places.
fn round_corners(pts: &[Vec3], r: f32, closed: bool) -> Vec<(Vec3, f32)> {
    let n = pts.len();
    let mut out = Vec::new();
    for i in 0..n {
        let t = i as f32;
        if !closed && (i == 0 || i == n - 1) {
            out.push((pts[i], t));
            continue;
        }
        let (a, p, b) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (la, lb) = (a.distance(p).max(1e-9), b.distance(p).max(1e-9));
        let (u, v) = ((a - p) / la, (b - p) / lb);
        let half = u.angle_between(v) * 0.5;
        if half > 1.55 || half < 0.02 {
            out.push((p, t));
            continue;
        }
        // Not more than half of a side goes into a bow.
        let cut = (r / half.tan()).min(la.min(lb) * 0.499);
        let r = cut * half.tan();
        let mid = p + (u + v).normalize_or(Vec3::Y) * (r / half.sin());
        let (from, to) = (p + u * cut - mid, p + v * cut - mid);
        let open = from.angle_between(to);
        let steps = 8;
        for k in 0..=steps {
            let s = k as f32 / steps as f32;
            // Turned from one end of the bow to the other.
            let way = (from * ((1.0 - s) * open).sin() + to * (s * open).sin()) / open.sin().max(1e-6);
            let along = if s < 0.5 {
                -cut / la * (1.0 - 2.0 * s)
            } else {
                cut / lb * (2.0 * s - 1.0)
            };
            out.push((mid + way, (t + along).max(0.0)));
        }
    }
    out
}

/// The other half of an outline, mirrored left to right; points on the
/// middle line stay one.
fn mirrored(line: &mut Vec<Vec2>, side: usize) {
    let other: Vec<Vec2> = line
        .iter()
        .rev()
        .filter(|p| p[side].abs() > 1e-6)
        .map(|p| if side == 0 { Vec2::new(-p.x, p.y) } else { Vec2::new(p.x, -p.y) })
        .collect();
    line.extend(other);
}

/// One number for each corner of an outline; the twins of a mirrored one
/// have those of their first half.
fn corner_list(r: &[f32], line: &[Vec2], side: usize) -> Vec<f32> {
    let twin = |p: Vec2| (0..r.len()).find(|j| (line[*j][side] + p[side]).abs() < 1e-5 && (line[*j][1 - side] - p[1 - side]).abs() < 1e-5);
    let of = |i: usize| r.get(i).copied().or_else(|| twin(line[i]).map(|j| r[j]));
    (0..line.len())
        .map(|i| if r.len() == 1 { r[0] } else { of(i).unwrap_or(0.0) })
        .collect()
}

/// `loft 0,0,0 -1,0 0,0.2 1,0 0,-0.2 0,1,0 ...`: a place of three numbers,
/// then the points of the outline there, two numbers each, or its name with
/// sizes. A place without points has the outline before it.
fn loft_shape(a: &Args) -> Res<Shape> {
    let mut stops: Vec<loft::Stop> = Vec::new();
    for p in &a.points {
        let named = a.outline(p)?;
        if let Some(line) = named {
            match stops.last_mut() {
                Some(s) => s.line.extend(line),
                None => return a.bad(p, "the place of an outline comes first: three numbers".into()),
            }
            continue;
        }
        match numbers(p, a.env).or_else(|e| a.bad(p, e))?[..] {
            [f, u, r] => stops.push(loft::Stop {
                at: Vec3::new(f, u, r),
                line: vec![],
            }),
            [x, y] => match stops.last_mut() {
                Some(s) => s.line.push(Vec2::new(x, y)),
                None => return a.bad(p, "the place of an outline comes first: three numbers".into()),
            },
            _ => return a.bad(p, "three numbers for a place, two for a point of its outline".into()),
        }
    }
    let example = "for example: loft 0,0,0 -0.1,0 0,0.02 0.1,0 0,-0.02 0,0.5,0 size=1,0.3 twist=0,30";
    if stops.len() < 2 {
        return fault(a.line, "a loft needs two or more places with their outlines", example);
    }
    // One outline may stand after the last place, as behind a path's name.
    if stops[0].line.is_empty()
        && let Some(s) = stops.iter().find(|s| !s.line.is_empty())
    {
        stops[0].line = s.line.clone();
    }
    // The way from the first to the last place says how the outlines lie,
    // or the way it sets out, when they turn with it.
    let follow = a.flag("follow");
    let way = if follow {
        stops[1].at - stops[0].at
    } else {
        stops[stops.len() - 1].at - stops[0].at
    }
    .abs();
    let plane = match a.word("plane").as_deref() {
        Some("side") => Plane::Side,
        Some("front") => Plane::Front,
        Some("top") => Plane::Top,
        Some(w) => {
            return a.bad(
                "plane",
                format!("'{w}' is not one: side (forward,up), front (right,up) or top (forward,right)"),
            );
        }
        None => [Plane::Front, Plane::Top, Plane::Side][way.max_position()],
    };
    let mirror = a.flag("mirror");
    let given = stops.iter().map(|s| s.line.len()).max().unwrap_or(0);
    for i in 0..stops.len() {
        match stops[i].line.len() {
            0 if i > 0 => {
                stops[i].line = stops[i - 1].line.clone();
                continue;
            }
            0..3 if !mirror || stops[i].line.len() < 2 => {
                return fault(
                    a.line,
                    format!("outline {} of this loft needs three or more points", i + 1),
                    example,
                );
            }
            _ => {}
        }
        if mirror {
            mirrored(&mut stops[i].line, (plane != Plane::Front) as usize);
        }
    }
    if !follow && way[plane.across()] < 1e-5 {
        return a.bad(
            "loft",
            "its places all lie in the plane of the outlines: say another plane=, or `follow` to turn the outlines along the way".into(),
        );
    }
    // Lists run from the first place to the last.
    let list =
        |key: &str, plain: f32| -> Res<Vec<(f32, f32)>> { Ok(a.nums(key)?.unwrap_or(vec![plain]).into_iter().map(|v| (v, v)).collect()) };
    let (sizes, twists) = (list("size", 1.0)?, list("twist", 0.0)?);
    if sizes.iter().any(|s| s.0 < 0.0) || sizes.iter().all(|s| s.0 <= 0.0) {
        return a.bad("size", "one number for each place, 0 for a point at the end".into());
    }
    let end = (stops.len() - 1) as f32;
    let straight = a.flag("straight");
    let taut = a.flag("taut");
    if taut && (straight || follow) {
        return a.bad("taut", "goes with neither `straight` nor `follow`".into());
    }
    let round = a.nums("round")?;
    if let Some(r) = &round {
        if r.iter().any(|r| *r < 0.0) || r.len() > 1 && r.len() != given {
            return a.bad(
                "round",
                format!("how round the corners are, in metres: one number, or one for each of the {given} points of an outline"),
            );
        }
        if a.flag("smooth") {
            return a.bad("round", "`smooth` rounds all of it already".into());
        }
    }
    let form = |line: &mut [Vec2], t: f32| {
        let k = spread_radius(&sizes, t).0;
        let turn = Vec2::from_angle(spread_radius(&twists, t).0.to_radians());
        for p in line {
            *p = turn.rotate(*p * k);
        }
    };
    let made = if follow {
        if stops.windows(2).any(|w| w[0].at.distance(w[1].at) < 1e-6) {
            return a.bad("loft", "two places of the way are the same".into());
        }
        loft::follow(&stops, plane, a.flag("smooth"), straight, form)
    } else {
        for (i, s) in stops.iter_mut().enumerate() {
            let round = round.as_ref().map(|r| corner_list(r, &s.line, (plane != Plane::Front) as usize));
            form(&mut s.line, i as f32 / end);
            if let Some(r) = round {
                s.line = loft::rounded(&s.line, &r);
            }
        }
        let way = match (straight, taut) {
            (true, _) => loft::Way::Straight,
            (_, true) => loft::Way::Taut,
            _ => loft::Way::Soft,
        };
        loft::loft(&stops, plane, a.flag("smooth"), way)
    };
    match made {
        Some(f) => Ok(Shape::Loft {
            form: std::sync::Arc::new(f),
            plane,
        }),
        None => a.bad("loft", "there is nothing inside these outlines".into()),
    }
}

/// The rays of a `fin`, a shape with a colour of its own.
const RAYS: &str = "fin rays";

/// `fin ROOT... to EDGE... rays=9 ray=0.003`: a thin skin between two lines.
fn fin_shape(a: &Args, rays: Option<()>) -> Res<Shape> {
    let example = "for example: fin 0,0.1,0 -0.2,0.1,0 to 0.02,0.2,0 -0.1,0.24,0 -0.24,0.18,0 rays=9 ray=0.003";
    // `to` stands between the places: count those before it.
    let mut n = 0;
    let mut ends = Vec::new();
    for w in &a.line.words {
        if w == "to" {
            ends.push(n);
        } else if let Some(Val::Path(p)) = a.env.get(w) {
            n += p.len();
        } else if w.contains(',') && !w.contains('=') && !w.starts_with('"') {
            n += 1;
        }
    }
    a.flag("to");
    let pts = a.points.iter().map(|p| a.point(p)).collect::<Res<Vec<Vec3>>>()?;
    let Some(before) = ends.first().copied().filter(|b| *b >= 1 && pts.len() >= b + 2) else {
        return fault(
            a.line,
            "a fin needs one or more places it is held at, `to`, and two or more places of its free edge",
            example,
        );
    };
    let (root, edge) = (pts[..before].to_vec(), pts[before..].to_vec());
    let two = |key: &str, plain: (f32, f32), taper: f32| -> Res<(f32, f32)> {
        let v = match a.nums(key)?.as_deref() {
            None => plain,
            Some([x]) => (*x, x * taper),
            Some([x, y]) => (*x, *y),
            _ => return a.bad(key, "one number, or two: at the root and at the edge".into()),
        };
        if v.0 <= 0.0 || v.1 <= 0.0 {
            a.bad(key, "must be more than 0".into())
        } else {
            Ok(v)
        }
    };
    let long = root
        .iter()
        .chain(&edge)
        .fold((Vec3::MAX, Vec3::MIN), |(x, y), p| (x.min(*p), y.max(*p)));
    let long = (long.1 - long.0).max_element();
    let thick = two("thick", (long * 0.01, long * 0.004), 0.5)?;
    let ray = two("ray", (long * 0.02, long * 0.006), 0.35)?;
    let tips = a.word("rays").as_deref() == Some("tips");
    let count = if tips { edge.len() as f32 } else { a.num("rays", 0.0)? };
    if !(0.0..=200.0).contains(&count) {
        return a.bad("rays", "0 to 200, or rays=tips for one to each place of the edge".into());
    }
    let share = |key: &str, plain: f32| -> Res<f32> {
        let v = a.num(key, plain)?;
        if (0.0..=0.9).contains(&v) {
            Ok(v)
        } else {
            a.bad(key, "a share of the length of the rays, 0 to 0.9".into())
        }
    };
    let far = |key: &str| -> Res<Vec3> {
        match a.nums(key)?.as_deref() {
            None => Ok(Vec3::ZERO),
            Some([x, y, z]) => Ok(Vec3::new(*x, *y, *z)),
            _ => a.bad(key, "say how far and which way, forward,up,right in metres: 0.1,0,0".into()),
        }
    };
    if ends.len() > 1 {
        const LONE: [&str; 11] = [
            "rays",
            "ray",
            "ray_color",
            "sag",
            "notch",
            "spines",
            "torn",
            "belly",
            "wave",
            "bow",
            "arch",
        ];
        if let Some(k) = LONE.iter().find(|k| a.raw(k).is_some()) {
            return a.bad(
                k,
                "goes with one `to`: a sheet through several lines has its folds in their places".into(),
            );
        }
        ends.push(pts.len());
        let mut from = 0;
        let mut lines = Vec::new();
        for (i, end) in ends.iter().enumerate() {
            if end - from < 2 {
                return fault(
                    a.line,
                    format!("line {} of this sheet needs two or more places", i + 1),
                    "for example: fin 0,1,-1 0,1,1 to 0.3,1,-1 0.3,1,1 to 0.4,0,-1 0.3,0,0 0.4,0,1",
                );
            }
            lines.push(pts[from..*end].to_vec());
            from = *end;
        }
        return match crate::fin::sheet_through(&lines, thick, a.flag("straight")) {
            Some(form) => Ok(Shape::Loft {
                form: std::sync::Arc::new(form),
                plane: Plane::Side,
            }),
            None => fault(a.line, "there is nothing between these places", example),
        };
    }
    let rayed = count >= 1.0;
    if !rayed
        && let Some(k) = ["ray", "ray_color", "sag", "notch", "spines", "torn"]
            .iter()
            .find(|k| a.raw(k).is_some())
    {
        return a.bad(k, "goes with rays=: say how many".into());
    }
    let f = crate::fin::Fin {
        root,
        edge,
        straight: a.flag("straight"),
        rays: count.round() as usize,
        tips,
        thick,
        notch: share(
            "notch",
            if tips {
                0.2
            } else if rayed {
                0.04
            } else {
                0.0
            },
        )?,
        spines: share("spines", 0.0)?,
        belly: far("belly")?,
        sag: far("sag")?,
        wave: a.num("wave", 0.0)?,
        bow: a.num("bow", 0.0)?,
        arch: far("arch")?,
        torn: share("torn", 0.0)?,
    };
    a.raw("ray_color");
    match if rays.is_some() { f.rays(ray) } else { f.skin() } {
        Some(form) => Ok(Shape::Loft {
            form: std::sync::Arc::new(form),
            plane: Plane::Side,
        }),
        None => fault(a.line, "there is nothing between these places", example),
    }
}

fn unreachable<T>() -> T {
    unreachable!("the line before always fails")
}

/// `skin unit=0.001 v=0,0,0,10,0,0,... c=#aabbcc,... f=0,1,2:0,...`
fn skin(a: &Args) -> Res<Shape> {
    let unit = a.num("unit", 0.001)?;
    let ints = |key: &str| -> Res<Vec<i32>> {
        let Some(t) = a.raw(key) else {
            return fault(a.line, format!("a skin needs {key}="), "skins are written by the matcher");
        };
        t.split(',')
            .map(|v| v.parse().or_else(|_| a.bad(key, format!("'{v}' is not a whole number"))))
            .collect()
    };
    let v = ints("v")?;
    let points: Vec<Vec3> = v
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) * unit)
        .collect();
    let colours: Vec<[u8; 3]> = a
        .raw("c")
        .unwrap_or("#b0a89c")
        .split(',')
        .map(|c| match hex(c) {
            Some(c) => Ok((c * 255.0).round().to_array().map(|v| v as u8)),
            None => a.bad("c", format!("'{c}' is not a colour")),
        })
        .collect::<Res<_>>()?;
    let mut faces = Vec::new();
    // Corners are point or point:colour; a colour holds until the next.
    let mut col = 0u32;
    let mut cur = Vec::new();
    for t in a.raw("f").unwrap_or("").split(',').filter(|t| !t.is_empty()) {
        let (p, c) = t.split_once(':').unwrap_or((t, ""));
        if !c.is_empty() {
            col = c.parse().or_else(|_| a.bad("f", format!("'{t}' is not a corner")))?;
        }
        let p: u32 = p.parse().or_else(|_| a.bad("f", format!("'{t}' is not a corner")))?;
        if p as usize >= points.len() || col as usize >= colours.len() {
            return a.bad("f", format!("corner '{t}' points at nothing"));
        }
        cur.push((p, col));
        if cur.len() == 3 {
            faces.push([cur[0], cur[1], cur[2]]);
            cur.clear();
        }
    }
    if faces.is_empty() {
        return a.bad("f", "no faces".into());
    }
    let half = a.num("half", 0.004)?;
    Ok(Shape::Skin(std::sync::Arc::new(Skin::new(
        points,
        faces,
        colours,
        half,
        a.num("crease", 40.0)?,
    ))))
}

/// Works a text out into a model. `style` replaces the text's own style.
#[path = "lang/animal.rs"]
pub mod animal;
#[path = "lang/real.rs"]
pub mod real;

pub fn parse_with(text: &str, style: Option<&Style>) -> Result<Model, Fault> {
    if text.len() > 12_000_000 {
        return Err(Fault {
            line: 0,
            message: "the text is longer than 12 MB".into(),
            hint: String::new(),
        });
    }
    let all = lines(text, false);
    let mut defs = Vec::new();
    let (nodes, _) = tree(&all, &mut 0, &mut defs, None)?;
    let mut r = Reader {
        model: Model::empty(),
        defs: kit().iter().map(|d| (d.name.clone(), d.clone())).collect(),
        globals: Env::new(),
        own: vec![],
        steps: 0,
        depth: 0,
        within: vec![],
        pieces: 0,
        wrap: None,
        at: 0,
        twigs: vec![],
        limbs: Default::default(),
        last: None,
        stamp: None,
        figure: false,
    };
    r.defs.extend(defs.into_iter().map(|d| (d.name.clone(), d)));
    let plain = Line {
        n: 0,
        kit: true,
        words: vec!["style".into()],
        deep: 0,
    };
    r.set_style(&plain, &Env::new())?;
    let mut env = r.globals.clone();
    let scope = Scope {
        prefix: String::new(),
        base: None,
        frame: Affine3A::IDENTITY,
        since: 0,
    };
    // Style and colours first, wherever they stand.
    let mut rest = Vec::new();
    for n in nodes {
        match &n {
            Node::Line(l) if l.words[0] == "style" && style.is_some() => {}
            Node::Line(l) if l.words[0] == "style" => r.line(l, &mut env, &scope, &mut vec![])?,
            Node::Line(l) if matches!(l.words[0].as_str(), "color" | "colour") => {
                r.set_colour(l, &env)?;
                r.own.push(l.words[1].clone());
            }
            _ => rest.push(n),
        }
    }
    if let Some(s) = style {
        r.model.style = s.clone();
        for (k, v) in style::KEYS.iter().zip(s.values) {
            r.globals.insert(format!("style_{}", k.0), Val::Num(v));
        }
        env.extend(r.globals.clone());
    }
    r.run(&rest, &mut env, &scope, &mut vec![])?;
    r.limbs()?;
    r.weather_on()?;
    r.camo_parts()?;
    crate::body::paint_small(&mut r.model);
    if r.model.body.is_some() {
        let on_body = |i: &&Item| {
            i.word != crate::body::WORD
                && (matches!(i.op, Op::Cut | Op::Keep) || i.op == Op::Add && i.blend > 0.0)
                && r.model
                    .items
                    .iter()
                    .find(|x| x.part == i.part && x.op == Op::Add)
                    .is_some_and(|x| x.word == crate::body::WORD)
        };
        if let Some(i) = r.model.items.iter().find(on_body) {
            r.model.notes.push(format!(
                "line {}: `cut`, `keep` and `blend` do not change a person's own body; `raise`, `dent` and `paint` do. Put the shape in a part of its own",
                i.line
            ));
        }
    }
    if !r.model.items.iter().any(|i| i.op == Op::Add) && r.model.figures.is_empty() {
        return Err(Fault {
            line: 0,
            message: "the text makes no shapes".into(),
            hint: "add a shape, for example: ball size=1".into(),
        });
    }
    // Paint and cuts on skins and kits keep the order they were written in.
    let _ = Mat3A::IDENTITY;
    Ok(r.model)
}

pub fn parse(text: &str) -> Result<Model, Fault> {
    parse_with(text, None)
}
