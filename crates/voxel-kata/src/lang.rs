//! Reading Kata: text to a [`Kata`], with every mistake reported by line.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::Serialize;

use crate::body::{Body, Bone, channel, other_side};
use crate::change::held_by;
use crate::curve::{EASES, Ease};
use crate::held::{ANGLE, Also, Grasp, Held};
use crate::play;

/// Longest movement, seconds.
pub const MAX_LENGTH: f64 = 600.0;
/// Largest source.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Problem {
    /// Line in the source, from 1.
    pub line: usize,
    pub message: String,
}

/// What a pose says about one bone or the hips' place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// Three numbers (degrees) per bone index.
    pub turns: BTreeMap<usize, DVec3>,
    /// Which way the hips face (degrees, right is +, may pass 360).
    pub facing: Option<f64>,
    /// Hips from their standing place: forward, up, right (metres).
    pub fwd: Option<f64>,
    pub up: Option<f64>,
    pub right: Option<f64>,
    /// Hands and feet put at a place: forward, up from the floor, right of
    /// the point on the floor under the hips, the way the hips face.
    pub reach: BTreeMap<usize, Place>,
    /// Forearms rolled about their own length (degrees, + palm down).
    pub rolls: BTreeMap<usize, f64>,
    /// Where held things point, by their place in the body's list.
    pub points: BTreeMap<usize, Point>,
}

/// Where a held thing points, the way the hips face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub way: Way,
    /// Where its edge faces, as near as the way it points allows.
    pub edge: Option<DVec3>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// A direction the way the hips face.
    To(DVec3),
    /// A direction the way the body faced at the start; the edge too.
    On(DVec3),
    /// At a place.
    At(Place),
}

/// Where a hand or foot is put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Forward, up from the floor, right (metres).
    pub at: DVec3,
    /// Counted from where the movement starts (`on=`), not from the point
    /// under the hips (`at=`).
    pub world: bool,
    /// The height counts from the hips (`by=`), not from the floor.
    pub hips: bool,
}

/// One hand (or foot) that keeps hold of what another holds: a sword, a
/// club, a ball.
#[derive(Clone, Debug, PartialEq)]
pub struct Grip {
    pub hand: usize,
    pub on: usize,
    pub span: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Beat {
    pub t: f64,
    pub pose: Pose,
    pub ease: Ease,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Exact {
    pub t: f64,
    pub v: DVec3,
    /// Hips: facing; forearms: roll; degrees.
    pub facing: f64,
    pub ease: Ease,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wave {
    pub bone: usize,
    pub size: DVec3,
    pub every: f64,
    pub phase: f64,
    pub span: Option<(f64, f64)>,
}

/// A moment, or a stretch of time, that effects, sounds and scripts use.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub t: f64,
    pub until: Option<f64>,
    pub name: String,
    /// The bone or held thing it happens on.
    pub on: Option<String>,
}

/// What the movement is for, and the checks that go with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meant {
    pub what: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kata {
    pub body: Body,
    pub length: Option<f64>,
    pub looped: bool,
    pub in_place: bool,
    pub mirror: bool,
    pub speed: f64,
    pub lag: f64,
    /// How much of what real people add is added (0 to 1, [`crate::life`]).
    pub life: f64,
    pub meant: Option<Meant>,
    pub beats: Vec<Beat>,
    /// Exact turns per bone.
    pub tracks: BTreeMap<usize, Vec<Exact>>,
    /// Exact hips place (from the standing place).
    pub path: Vec<Exact>,
    /// Exact directions of held things, from the way it faces at the start.
    pub aims: BTreeMap<usize, Vec<Exact>>,
    pub waves: Vec<Wave>,
    pub airs: Vec<(f64, f64)>,
    pub plants: Vec<(usize, f64, f64)>,
    pub grips: Vec<Grip>,
    pub events: Vec<Event>,
    /// Stops of the whole movement: at, for how long.
    pub freezes: Vec<(f64, f64)>,
    /// Stretches that go faster or slower: from, to, how fast.
    pub tempo: Vec<(f64, f64, f64)>,
    /// Drawn anew this many times a second and still in between, as drawn
    /// films are; none: smooth.
    pub step: Option<f64>,
    /// Judged as a drawn fight, not as a person.
    pub anime: bool,
    pub base: Option<Base>,
    /// It is this real recording as it is ([`crate::takes`]).
    pub take: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub kata: Box<Kata>,
    pub from: f64,
    pub to: Option<f64>,
}

impl Kata {
    fn new() -> Self {
        Self {
            body: Body::human(1.75),
            length: None,
            looped: false,
            in_place: false,
            mirror: false,
            speed: 1.0,
            lag: 0.0,
            life: 0.0,
            meant: None,
            beats: Vec::new(),
            tracks: BTreeMap::new(),
            aims: BTreeMap::new(),
            path: Vec::new(),
            waves: Vec::new(),
            airs: Vec::new(),
            plants: Vec::new(),
            grips: Vec::new(),
            events: Vec::new(),
            freezes: Vec::new(),
            tempo: Vec::new(),
            step: None,
            anime: false,
            base: None,
            take: None,
        }
    }

    /// A real recording that comes with the language, by its id.
    fn recorded(id: &str) -> Option<Self> {
        let pack = crate::takes::builtin();
        let t = pack.get(id)?;
        Some(Self {
            body: pack.body(t),
            length: Some(t.seconds()),
            looped: t.looped,
            take: Some(id.into()),
            ..Self::new()
        })
    }
}

/// Finds another movement by name, for `base NAME`.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

struct Reader<'a> {
    k: Kata,
    poses: BTreeMap<String, Pose>,
    problems: Vec<Problem>,
    line: usize,
    lookup: Lookup<'a>,
    depth: usize,
    /// `once`: plays through and stops, though its base goes round.
    once: bool,
    /// The text says whose body it is.
    body_said: bool,
    /// Events of its base.
    inherited: Vec<Event>,
}

pub fn parse(src: &str) -> Result<Kata, Vec<Problem>> {
    parse_with(src, &|n| crate::moves::source(n).map(str::to_string))
}

pub fn parse_with(src: &str, lookup: Lookup) -> Result<Kata, Vec<Problem>> {
    parse_deep(src, lookup, 0)
}

fn parse_deep(src: &str, lookup: Lookup, depth: usize) -> Result<Kata, Vec<Problem>> {
    if src.len() > MAX_BYTES {
        return Err(vec![Problem {
            line: 1,
            message: format!("the source is over {} MB", MAX_BYTES / 1024 / 1024),
        }]);
    }
    let mut r = Reader {
        k: Kata::new(),
        poses: BTreeMap::new(),
        problems: Vec::new(),
        line: 0,
        lookup,
        depth,
        body_said: false,
        inherited: Vec::new(),
        once: false,
    };
    r.poses.insert("stand".into(), Pose::default());
    for (n, line, indented) in join(src) {
        r.line = n;
        r.statement(&line, indented);
    }
    r.finish()
}

/// Lines without comments; indented lines continue the one above.
fn join(src: &str) -> Vec<(usize, String, bool)> {
    let mut out: Vec<(usize, String, bool)> = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let l = raw.split("//").next().unwrap_or("");
        if l.trim().is_empty() {
            continue;
        }
        let indented = l.starts_with([' ', '\t']);
        out.push((i + 1, l.trim().to_string(), indented));
    }
    out
}

/// `at=` and `on=`: a hand or foot put somewhere.
fn is_place(a: &&str) -> bool {
    a.starts_with("at=") || a.starts_with("on=")
}

/// A way for a held thing: words (front+up) or forward,up,right.
fn heading_to(v: &str, hand: &str) -> Option<DVec3> {
    direction(v, hand).or_else(|| triple(v)?.try_normalize())
}

fn num(s: &str) -> Option<f64> {
    let v: f64 = match s.strip_suffix("ms") {
        Some(m) => m.parse::<f64>().ok()? / 1000.0,
        None => s.strip_suffix('s').unwrap_or(s).parse().ok()?,
    };
    (v.is_finite() && v.abs() < 1e6).then_some(v)
}

fn triple(s: &str) -> Option<DVec3> {
    let p: Vec<f64> = s.split(',').map(num).collect::<Option<_>>()?;
    (p.len() == 3).then(|| DVec3::new(p[0], p[1], p[2]))
}

fn span(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once('-')?;
    let (a, b) = (num(a)?, num(b)?);
    (b > a).then_some((a, b))
}

/// The nearest of `all` to a misspelt word.
fn nearest<'a>(w: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    all.map(|a| (distance(w, a), a)).filter(|d| d.0 <= 2).min().map(|d| d.1)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, c) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let d = prev + usize::from(c != b[j]);
            prev = row[j + 1];
            row[j + 1] = d.min(row[j] + 1).min(prev + 1);
        }
    }
    row[b.len()]
}

const STATEMENTS: &str = "body, bone, length, loop, once, in_place, mirror, speed, lag, life, meant, base, pose, at, track, path, wave, air, plant, hold, grip, event, freeze, tempo, step, style";

/// Directions for `point=`, in the parent's frame.
fn direction(s: &str, name: &str) -> Option<DVec3> {
    let out = match crate::body::side(name) {
        crate::body::Side::Left => -DVec3::Z,
        _ => DVec3::Z,
    };
    let mut d = DVec3::ZERO;
    for w in s.split('+') {
        d += match w {
            "front" | "forward" => DVec3::X,
            "back" => -DVec3::X,
            "up" => DVec3::Y,
            "down" => -DVec3::Y,
            "side" | "out" => out,
            "across" | "in" => -out,
            "left" => -DVec3::Z,
            "right" => DVec3::Z,
            _ => return None,
        };
    }
    d.try_normalize()
}

fn hand_like(body: &Body, i: usize) -> bool {
    match crate::body::stem(&body.bones[i].name) {
        "hand" => true,
        "foot" => false,
        _ => play::limb(body, i).is_some(),
    }
}

impl Reader<'_> {
    fn bad(&mut self, m: impl Into<String>) {
        if self.problems.len() < 40 {
            self.problems.push(Problem {
                line: self.line,
                message: m.into(),
            });
        }
    }

    fn time(&mut self, s: &str, what: &str) -> Option<f64> {
        match num(s) {
            Some(t) if (0.0..=MAX_LENGTH).contains(&t) => Some(t),
            _ => {
                self.bad(format!("{what}: '{s}' is not a time in seconds (0 to {MAX_LENGTH})"));
                None
            }
        }
    }

    /// Bones a word names: one, or a pair ("arms", "knees", "feet").
    fn bones(&mut self, w: &str) -> Vec<usize> {
        if let Some(i) = self.k.body.index(w) {
            return vec![i];
        }
        let single = match w {
            "feet" => "foot",
            _ => w.strip_suffix('s').unwrap_or(w),
        };
        let pair: Vec<usize> = ["_l", "_r"]
            .iter()
            .filter_map(|s| self.k.body.index(&format!("{single}{s}")))
            .collect();
        if pair.len() == 2 {
            return pair;
        }
        let names: Vec<String> = self.k.body.bones.iter().map(|b| b.name.clone()).collect();
        let hint = nearest(w, names.iter().map(String::as_str)).map_or(String::new(), |n| format!(", did you mean '{n}'?"));
        let list = if names.len() > 40 {
            String::new()
        } else {
            format!(" (bones: {}; pairs: arms, elbows, hands, legs, knees, feet)", names.join(" "))
        };
        self.bad(format!("there is no bone '{w}'{hint}{list}"));
        Vec::new()
    }

    fn statement(&mut self, line: &str, indented: bool) {
        // Indented lines belong to the pose or beat above.
        let first = line.split([' ', ':']).next().unwrap_or("");
        if indented && !STATEMENTS.split(", ").any(|s| s == first) {
            self.bad(format!("'{first}': an indented line must follow a pose or an at line"));
            return;
        }
        let rest = line[first.len()..].trim();
        match first {
            "body" => self.body(rest),
            "bone" => self.bone(rest),
            "length" => self.k.length = self.time(rest, "length").filter(|t| *t > 0.0),
            "loop" if rest.trim() == "off" => self.once = true,
            "loop" if rest.trim().is_empty() => (self.k.looped, self.once) = (true, false),
            "loop" => self.bad("loop stands alone, or say `loop off`"),
            "once" => self.once = true,
            "in_place" => self.k.in_place = true,
            "mirror" => self.k.mirror = true,
            "speed" => match num(rest) {
                Some(s) if (0.05..=20.0).contains(&s) => self.k.speed = s,
                _ => self.bad("speed is a factor from 0.05 to 20: 1.2 is a fifth faster"),
            },
            "lag" => match num(rest) {
                Some(s) if (0.0..=0.2).contains(&s) => self.k.lag = s,
                _ => self.bad("lag is seconds per joint, 0 to 0.2 (0.03 is natural)"),
            },
            "life" => match if rest.is_empty() { Some(1.0) } else { num(rest) } {
                Some(_) if !crate::life::knows(&self.k.body) => {
                    self.bad("life was learned from people: it needs body human with its usual bones")
                }
                Some(s) if (0.0..=1.0).contains(&s) => self.k.life = s,
                _ => self.bad("life is how much of what real people add is added, 0 to 1"),
            },
            "meant" => {
                if rest.is_empty() {
                    self.bad("meant needs a word for what the movement is: meant kick");
                } else {
                    self.k.meant = Some(Meant { what: rest.to_lowercase() });
                }
            }
            "base" => self.base(rest),
            "pose" => self.pose(rest),
            "at" => self.at(rest),
            "track" => self.track(rest),
            "path" => self.path(rest),
            "wave" => self.wave(rest),
            "air" => match span(rest) {
                Some(s) => self.k.airs.push(s),
                None => self.bad("air needs a span in seconds: air 0.3-0.7"),
            },
            "plant" => {
                let mut w = rest.split_whitespace();
                let (b, s) = (w.next().unwrap_or(""), w.next().and_then(span));
                let bones = self.bones(b);
                match s {
                    Some((a, z)) => self.k.plants.extend(bones.into_iter().map(|b| (b, a, z))),
                    None => self.bad("plant needs a hand or foot and a span: plant foot_l 0-0.4"),
                }
            }
            "hold" => self.hold(rest),
            "grip" if rest.split_whitespace().nth(1).is_some_and(|w| self.thing(w).is_some()) => self.other_hand(rest),
            "grip" => {
                let w: Vec<&str> = rest.split_whitespace().collect();
                let ends = (w.len() == 2 || w.len() == 3 && span(w[2]).is_some()).then(|| (self.bones(w[0]), self.bones(w[1])));
                match ends.as_ref().map(|(a, b)| (a.as_slice(), b.as_slice())) {
                    Some((&[hand], &[on])) if hand != on => self.k.grips.push(Grip {
                        hand,
                        on,
                        span: w.get(2).and_then(|s| span(s)),
                    }),
                    _ => self.bad("grip needs two hands and maybe a span: grip hand_l hand_r 0.2-1.1 (the first keeps its place on what the second holds)"),
                }
            }
            "event" => {
                let w: Vec<&str> = rest.split_whitespace().collect();
                let when = w
                    .first()
                    .and_then(|t| num(t).map(|t| (t, None)).or_else(|| span(t).map(|(a, b)| (a, Some(b)))));
                match (when, w.get(1)) {
                    (Some((t, until)), Some(n)) if w.len() <= 3 && t >= 0.0 => {
                        let on = w.get(2).map(|o| o.to_string());
                        if let Some(o) = &on
                            && self.thing(o).is_none()
                            && self.bones(o).len() > 1
                        {
                            self.bad(format!("event: '{o}' is two bones, name one ({o}_l) or write a line for each"));
                        }
                        self.k.events.push(Event {
                            t,
                            until,
                            name: n.to_string(),
                            on,
                        })
                    }
                    _ => self.bad(
                        "event needs a time or a span, a name, and maybe the bone or held thing it is on: event 0.42 hit hand_r, event 0.3-0.5 trail sword",
                    ),
                }
            }
            "freeze" => {
                let w: Vec<Option<f64>> = rest.split_whitespace().map(num).collect();
                match w[..] {
                    [Some(t), Some(d)] if t >= 0.0 && (0.0..=10.0).contains(&d) => self.k.freezes.push((t, d)),
                    _ => self.bad("freeze needs a time and how long, seconds: freeze 0.42 0.08"),
                }
            }
            "tempo" => {
                let w: Vec<&str> = rest.split_whitespace().collect();
                match (w.first().and_then(|s| span(s)), w.get(1).and_then(|s| num(s)), w.len()) {
                    (Some((a, b)), Some(f), 2) if (0.05..=20.0).contains(&f) => {
                        if self.k.tempo.iter().any(|x| a < x.1 - 1e-9 && x.0 < b - 1e-9) {
                            self.bad("two tempo spans overlap");
                        }
                        self.k.tempo.push((a, b, f));
                    }
                    _ => self.bad("tempo needs a span and a factor from 0.05 to 20: tempo 0.3-0.5 0.25 is a quarter as fast"),
                }
            }
            "step" => match num(rest) {
                Some(s) if (4.0..=30.0).contains(&s) => self.k.step = Some(s),
                _ => self.bad("step is poses a second, 4 to 30: step 12 is drawn on twos"),
            },
            "style" => match rest {
                "anime" => self.k.anime = true,
                "real" => self.k.anime = false,
                _ => self.bad("style is anime or real"),
            },
            _ => {
                let hint = nearest(first, STATEMENTS.split(", ")).map_or(String::new(), |n| format!(", did you mean '{n}'?"));
                self.bad(format!("'{first}' is not a statement{hint} (statements: {STATEMENTS})"));
            }
        }
    }

    fn body(&mut self, rest: &str) {
        let mut w = rest.split_whitespace();
        let kind = w.next().unwrap_or("human").to_string();
        let mut height = None;
        let mut person = false;
        for a in w {
            match a.split_once('=') {
                None if kind == "custom" && a == "human" => person = true,
                Some(("height", v)) => match num(v) {
                    Some(h) if (0.02..=50.0).contains(&h) => height = Some(h),
                    _ => self.bad("height is metres, 0.02 to 50"),
                },
                _ => self.bad(format!("body: '{a}' is not a setting (height=1.75)")),
            }
        }
        match Body::named(&kind, height) {
            Some(b) => {
                self.k.body = b;
                self.body_said = true;
                if person {
                    self.k.body.kind = "human".into();
                }
            }
            None => self.bad(format!("there is no body '{kind}': human, dog, or custom with your own bone lines")),
        }
    }

    fn bone(&mut self, rest: &str) {
        let mut w = rest.split_whitespace();
        let Some(name) = w.next() else {
            self.bad("bone needs a name: bone tail parent=hips at=-0.1,0,0 tip=-0.3,0,0");
            return;
        };
        let was = self.k.body.index(name);
        let mut b = match was {
            Some(i) => self.k.body.bones[i].clone(),
            None => Bone {
                name: name.into(),
                parent: None,
                at: DVec3::ZERO,
                tip: None,
            },
        };
        for a in w {
            match a.split_once('=') {
                Some(("parent", p)) => match self.k.body.index(p) {
                    Some(i) if was.is_none_or(|w| i < w) => b.parent = Some(i),
                    _ => self.bad(format!("bone '{name}': the parent '{p}' must come before it")),
                },
                Some(("at", v)) => match triple(v) {
                    Some(v) => b.at = v,
                    None => self.bad("at is forward,up,right in metres: at=0,-0.4,0"),
                },
                Some(("tip", v)) => match triple(v) {
                    Some(v) => b.tip = Some(v),
                    None => self.bad("tip is forward,up,right in metres"),
                },
                _ => self.bad(format!("bone: '{a}' is not a setting (parent=, at=, tip=)")),
            }
        }
        match was {
            Some(i) => self.k.body.bones[i] = b,
            None => self.k.body.bones.push(b),
        }
    }

    /// The held thing of this name.
    fn thing(&self, w: &str) -> Option<usize> {
        self.k.body.held.iter().position(|h| h.name == w)
    }

    /// `NAME HAND [length= butt= angle= blade reverse]`.
    fn hold(&mut self, rest: &str) {
        let mut w = rest.split_whitespace();
        let (name, hand) = (w.next().unwrap_or("").to_string(), w.next().unwrap_or(""));
        let hand = match self.k.body.index(hand) {
            Some(i) if hand_like(&self.k.body, i) => i,
            _ => {
                self.bad("hold needs a name and a hand: hold sword hand_r length=0.75 butt=0.25 blade");
                return;
            }
        };
        if self.k.body.index(&name).is_some() || self.thing(&name).is_some() {
            self.bad(format!("'{name}' is already the name of a bone or of something held"));
            return;
        }
        let (mut length, mut butt, mut angle, mut blade, mut reverse) = (0.7, 0.1, ANGLE, false, false);
        for a in w {
            match (a, a.split_once('=').map(|(k, v)| (k, num(v)))) {
                ("blade", _) => blade = true,
                ("reverse", _) => reverse = true,
                (_, Some(("length", Some(v)))) if (0.01..=20.0).contains(&v) => length = v,
                (_, Some(("butt", Some(v)))) if (0.0..=20.0).contains(&v) => butt = v,
                (_, Some(("angle", Some(v)))) if (0.0..=180.0).contains(&v) => angle = v,
                _ => self.bad(format!(
                    "hold: '{a}' is not a setting (length= and butt= metres from the fist to the tip and to the other end, angle= degrees from the straight fingers, blade, reverse)"
                )),
            }
        }
        let grasp = self.grasp(angle, reverse);
        self.k.body.held.push(Held {
            name,
            hand,
            grasp,
            length,
            butt,
            blade,
            also: Vec::new(),
        });
    }

    fn grasp(&self, angle: f64, reverse: bool) -> Grasp {
        Grasp::new(self.k.body.height(), angle, reverse)
    }

    /// `HAND THING [at=] [angle=] [reverse] [span]`.
    fn other_hand(&mut self, rest: &str) {
        let mut w = rest.split_whitespace();
        let (hand, thing) = (w.next().unwrap_or(""), w.next().and_then(|w| self.thing(w)));
        let hand = self.k.body.index(hand).filter(|&i| hand_like(&self.k.body, i));
        let (Some(hand), Some(thing)) = (hand, thing) else {
            self.bad("grip needs a hand and what it takes hold of: grip hand_l sword at=-0.15");
            return;
        };
        if self.k.body.held[thing].hand == hand {
            self.bad(format!("{} holds it already", self.k.body.bones[hand].name));
            return;
        }
        let (mut at, mut angle, mut reverse, mut when) = (-0.12, ANGLE, false, None);
        for a in w {
            match (a, a.split_once('=').map(|(k, v)| (k, num(v)))) {
                ("reverse", _) => reverse = true,
                (_, Some(("at", Some(v)))) => at = v,
                (_, Some(("angle", Some(v)))) if (0.0..=180.0).contains(&v) => angle = v,
                _ if span(a).is_some() => when = span(a),
                _ => self.bad(format!(
                    "grip: '{a}' is not a setting (at= metres from the first hand towards the tip, angle= degrees, reverse, or a span 0.2-1.1)"
                )),
            }
        }
        let grasp = self.grasp(angle, reverse);
        self.k.body.held[thing].also.push(Also {
            hand,
            at,
            grasp,
            span: when,
        });
    }

    fn base(&mut self, rest: &str) {
        let mut w = rest.split_whitespace();
        let name = w.next().unwrap_or("").to_string();
        let (mut from, mut to) = (0.0, None);
        for a in w {
            match a.split_once('=') {
                Some(("from", v)) => from = self.time(v, "from").unwrap_or(0.0),
                Some(("to", v)) => to = self.time(v, "to"),
                _ => self.bad(format!("base: '{a}' is not a setting (from=, to= seconds)")),
            }
        }
        if self.depth > 3 {
            self.bad("movements may be based on each other at most 3 deep");
            return;
        }
        let found = match Kata::recorded(&name) {
            Some(k) => Some(Ok(k)),
            None => (self.lookup)(&name).map(|src| parse_deep(&src, self.lookup, self.depth + 1)),
        };
        match found {
            Some(k) => match k {
                Ok(k) => {
                    let mut body = k.body.clone();
                    let shared = self.k.body.bones.iter().filter(|b| body.index(&b.name).is_some()).count();
                    if self.body_said && shared * 2 >= body.bones.len() {
                        // The movement is put on the body the text names.
                        body = self.k.body.clone();
                        body.held = held_by(&k.body, &body);
                    }
                    let mine = std::mem::replace(&mut self.k.body, body).held;
                    // Its hands hold on at its own times.
                    for o in self.k.body.held.iter_mut().flat_map(|h| &mut h.also) {
                        o.span = o.span.map(|(a, b)| (k.played(a) - from, k.played(b) - from));
                    }
                    self.k.body.held.extend(mine);
                    self.k.looped |= k.looped && to.is_none() && from == 0.0;
                    self.k.anime |= k.anime;
                    self.k.step = self.k.step.or(k.step);
                    // Its moments come along, at the times they play.
                    let upto = to.unwrap_or(f64::MAX) + 1e-6;
                    self.inherited.extend(k.events.iter().filter_map(|e| {
                        let t = k.played(e.t);
                        (t >= from - 1e-6 && t <= upto).then(|| Event {
                            t: (t - from).max(0.0),
                            until: e.until.map(|u| k.played(u).min(upto) - from),
                            name: e.name.clone(),
                            on: k.side_of(e),
                        })
                    }));
                    self.k.base = Some(Base {
                        kata: Box::new(k),
                        from,
                        to,
                    });
                }
                Err(e) => self.bad(format!("base '{name}' has problems of its own: {}", e[0].message)),
            },
            None => self.bad(format!("there is no movement '{name}' (motion_language lists the built-in ones)")),
        }
    }

    /// `NAME [= OTHER]: settings` with settings separated by `;`.
    fn pose(&mut self, rest: &str) {
        let (head, body) = rest.split_once(':').unwrap_or((rest, ""));
        let (name, from) = match head.split_once('=') {
            Some((a, b)) => (a.trim(), Some(b.trim())),
            None => (head.trim(), None),
        };
        if name.is_empty() || name.contains(' ') {
            self.bad("a pose needs one name: pose guard: knees bend=20; elbows bend=100");
            return;
        }
        if name == "same" || name == "mirror" || Ease::parse(name).is_some() {
            self.bad(format!(
                "a pose cannot be called '{name}': that word already says how a beat arrives"
            ));
            return;
        }
        let (from, flip) = match from.and_then(|f| f.strip_prefix("mirror ")) {
            Some(f) => (Some(f.trim()), true),
            None => (from, false),
        };
        let mut p = match from {
            None => Pose::default(),
            Some(f) => match self.poses.get(f) {
                Some(p) => p.clone(),
                None => {
                    self.bad(format!("there is no pose '{f}' above this line"));
                    Pose::default()
                }
            },
        };
        if flip {
            p = mirrored(&self.k.body, &p);
        }
        self.settings(body, &mut p);
        self.poses.insert(name.to_string(), p);
    }

    /// Angles first and places last, in whatever order they are written.
    fn settings(&mut self, text: &str, p: &mut Pose) {
        self.settings_of(text, p, false);
        self.settings_of(text, p, true);
    }

    fn settings_of(&mut self, text: &str, p: &mut Pose, places: bool) {
        for part in text.split(';') {
            let mut w = part.split_whitespace();
            let Some(who) = w.next() else { continue };
            if let Some(i) = self.thing(who) {
                if places {
                    self.pointing(p, i, w);
                }
                continue;
            }
            if places && !w.clone().any(|a| is_place(&a)) {
                continue;
            }
            let bones = self.bones(who);
            for a in w.filter(|a| is_place(a) == places) {
                let Some((k, v)) = a.split_once('=') else {
                    self.bad(format!("'{who} {a}': settings look like bend=30"));
                    continue;
                };
                for &b in &bones {
                    self.setting(p, b, k, v);
                }
            }
        }
    }

    /// `sword to=front+up edge=down`, `sword aim=1.2,1.5,0`.
    fn pointing<'b>(&mut self, p: &mut Pose, i: usize, w: impl Iterator<Item = &'b str>) {
        let (name, hand) = {
            let h = &self.k.body.held[i];
            (h.name.clone(), self.k.body.bones[h.hand].name.clone())
        };
        let mut way = p.points.get(&i).map(|x| x.way);
        let mut edge = None;
        for a in w {
            match a.split_once('=') {
                Some(("to", "free")) => {
                    p.points.remove(&i);
                    return;
                }
                Some(("to", v)) if heading_to(v, &hand).is_some() => way = heading_to(v, &hand).map(Way::To),
                Some(("to_on", v)) if heading_to(v, &hand).is_some() => way = heading_to(v, &hand).map(Way::On),
                Some(("edge", v)) if heading_to(v, &hand).is_some() => edge = heading_to(v, &hand),
                Some((k @ ("aim" | "aim_on"), v)) if triple(v).is_some() => {
                    way = triple(v).map(|at| Way::At(Place { at, world: k == "aim_on", hips: false }));
                }
                _ => self.bad(format!(
                    "{name}: '{a}' is not a setting (to=front+up or to=forward,up,right the way the hips face, to_on= the same the way the body faced at the start; edge=down; aim=1.2,1.5,0 at a place counted like at=, aim_on= like on=; to=free lets it go with the hand)"
                )),
            }
        }
        match way {
            Some(way) => {
                p.points.insert(i, Point { way, edge });
            }
            None => self.bad(format!("{name}: say where it points first: {name} to=front+up edge=down")),
        }
    }

    /// A thing goes with a hand that is turned by its own angles.
    fn free_hand(&self, p: &mut Pose, b: usize) {
        p.points.retain(|&i, _| self.k.body.held[i].hand != b);
    }

    fn setting(&mut self, p: &mut Pose, b: usize, k: &str, v: &str) {
        let name = self.k.body.bones[b].name.clone();
        let hips = b == 0;
        if let Some(c) = channel(k) {
            match num(v) {
                Some(x) => p.turns.entry(b).or_default()[c] = x,
                None => self.bad(format!("{name} {k}: '{v}' is not a number of degrees")),
            }
            // A twist only steers the elbow or knee of a limb that is put
            // somewhere; anything else takes the limb over.
            if c != 2 {
                self.free_limb(p, b);
            }
            self.free_hand(p, b);
            return;
        }
        match k {
            "roll" if crate::held::rolls(&self.k.body, b) => match num(v) {
                Some(x) => {
                    p.rolls.insert(b, x);
                    let hands: Vec<usize> = self.k.body.children(b).collect();
                    hands.into_iter().for_each(|h| self.free_hand(p, h));
                }
                None => self.bad(format!("{name} roll: '{v}' is not a number of degrees")),
            },
            "turn" | "fwd" | "up" | "right" if hips => {
                let Some(x) = num(v) else {
                    self.bad(format!("hips {k}: '{v}' is not a number"));
                    return;
                };
                *match k {
                    "turn" => &mut p.facing,
                    "fwd" => &mut p.fwd,
                    "up" => &mut p.up,
                    _ => &mut p.right,
                } = Some(x);
            }
            "to" => match heading_to(v, &name) {
                Some(d) => {
                    // Shortest turn from where the bone points at rest.
                    let rest = self.rest_direction(b);
                    let q = arc(rest, d, DVec3::Z);
                    p.turns.insert(b, crate::body::numbers(&name, q));
                    self.free_limb(p, b);
                }
                None => self.bad(format!(
                    "{name} to={v}: directions are front, back, up, down, out, in, left, right, joined with + (front+up), or forward,up,right (1,0.4,0)"
                )),
            },
            "at" | "on" | "by" => match triple(v) {
                Some(at) if play::limb(&self.k.body, b).is_some() => {
                    p.reach.insert(b, Place { at, world: k == "on", hips: k == "by" });
                }
                Some(_) => self.bad(format!("only hands and feet can be put at a place, not {name}")),
                None => self.bad(format!(
                    "{name} {k}= needs forward,up,right in metres, up from the floor: {k}=0.5,1.3,0.1"
                )),
            },
            _ => {
                let w = crate::body::words(&name);
                let extra = if hips {
                    ", turn, fwd, up, right"
                } else {
                    ", to, roll (elbows: + turns the palm down), at and on (hands and feet)"
                };
                self.bad(format!("{name} has no '{k}': use {}, {}, {}{extra}", w[0], w[1], w[2]));
            }
        }
    }

    /// An arm or leg moved by its angles is no longer put at the place a
    /// pose above gave it.
    fn free_limb(&self, p: &mut Pose, b: usize) {
        p.reach
            .retain(|&r, _| play::limb(&self.k.body, r).is_none_or(|(up, mid)| b != up && b != mid));
    }

    fn rest_direction(&self, b: usize) -> DVec3 {
        let body = &self.k.body;
        let end = body.bones[b].tip.or_else(|| body.children(b).next().map(|c| body.bones[c].at));
        end.and_then(DVec3::try_normalize).unwrap_or(DVec3::Y)
    }

    /// `T [POSE] [ease]: changes`.
    fn at(&mut self, rest: &str) {
        let (head, body) = rest.split_once(':').unwrap_or((rest, ""));
        let mut w = head.split_whitespace();
        let ts = w.next().unwrap_or("");
        let last = self.k.beats.last().map_or(0.0, |b| b.t);
        let t = match ts.strip_prefix('+') {
            Some(d) => self.time(d, "at").map(|d| last + d),
            None => self.time(ts, "at"),
        };
        let mut name = String::new();
        let mut ease = Ease::Flow;
        let mut flip = false;
        for x in w {
            if let Some(e) = Ease::parse(x) {
                ease = e;
            } else if x == "mirror" && name.is_empty() {
                flip = true;
            } else if name.is_empty() {
                name = x.to_string();
            } else {
                self.bad(format!(
                    "'{x}' after the pose '{name}': a beat has one pose and one ease (flow, stop, snap, out, linear, overshoot, cut)"
                ));
            }
        }
        let mut pose = if name.is_empty() || name == "same" {
            self.k.beats.last().map(|b| b.pose.clone()).unwrap_or_default()
        } else if let Some(p) = self.poses.get(&name) {
            let mut p = p.clone();
            // Where the hips are and face carries on when the pose does
            // not say.
            if let Some(b) = self.k.beats.last() {
                p.fwd = p.fwd.or(b.pose.fwd);
                p.right = p.right.or(b.pose.right);
                p.facing = p.facing.or(b.pose.facing);
            }
            p
        } else {
            let all: Vec<String> = self.poses.keys().cloned().chain(EASES.iter().map(|e| e.0.to_string())).collect();
            let hint = nearest(&name, all.iter().map(String::as_str)).map_or(String::new(), |n| format!(", did you mean '{n}'?"));
            self.bad(format!(
                "'{name}' is neither a pose above this line nor an ease{hint} (eases: flow stop snap out linear overshoot cut)"
            ));
            Pose::default()
        };
        if flip {
            let carried = (pose.fwd, pose.right, pose.facing);
            pose = mirrored(&self.k.body, &pose);
            // The place and facing carried on from above stay.
            if self
                .poses
                .get(&name)
                .is_some_and(|p| (p.fwd, p.right, p.facing) == (None, None, None))
            {
                (pose.fwd, pose.right, pose.facing) = carried;
            }
        }
        self.settings(body, &mut pose);
        if let Some(t) = t {
            if t < last && !self.k.beats.is_empty() {
                self.bad(format!("at {t}: beats must be in time order (the one above is at {last})"));
                return;
            }
            self.k.beats.push(Beat { t, pose, ease, name });
        }
    }

    /// `four`: a fourth number, the hips' facing or a forearm's roll.
    fn keys(&mut self, text: &str, four: bool) -> Vec<Exact> {
        let mut out: Vec<Exact> = Vec::new();
        for k in text.split_whitespace() {
            let parsed = (|| {
                let (t, v) = k.split_once(':')?;
                let (v, ease) = match v.split_once('/') {
                    Some((v, e)) => (v, Ease::parse(e)?),
                    None => (v, Ease::Flow),
                };
                let n: Vec<f64> = v.split(',').map(num).collect::<Option<_>>()?;
                if n.is_empty() || n.len() > if four { 4 } else { 3 } {
                    return None;
                }
                let g = |i: usize| n.get(i).copied().unwrap_or(0.0);
                Some(Exact {
                    t: num(t).filter(|t| (0.0..=MAX_LENGTH).contains(t))?,
                    v: DVec3::new(g(0), g(1), g(2)),
                    facing: g(3),
                    ease,
                })
            })();
            match parsed {
                Some(k) if out.last().is_none_or(|l| l.t < k.t) => out.push(k),
                Some(_) => self.bad(format!("key '{k}' is not after the one before it")),
                None => self.bad(format!("'{k}' is not a key: TIME:A,B,C, for example 0.25:40,0,10 or 0.3:90/snap")),
            }
        }
        out
    }

    fn track(&mut self, rest: &str) {
        let Some((who, keys)) = rest.split_once(' ') else {
            self.bad("track needs a bone and keys: track elbow_r 0:90 0.3:10/snap");
            return;
        };
        let who = who.trim_end_matches(':');
        if let Some(i) = self.thing(who) {
            let k = self.keys(keys, false);
            if k.iter().any(|k| k.v.length() < 1e-6) {
                self.bad(format!(
                    "track {who}: each key is a way it points, forward,up,right: 0:1,0,0 0.3:0,1,0"
                ));
            }
            self.k.aims.entry(i).or_default().extend(k);
            return;
        }
        for b in self.bones(who) {
            let four = b == 0 || crate::held::rolls(&self.k.body, b);
            let k = self.keys(keys, four);
            self.k.tracks.entry(b).or_default().extend(k);
        }
    }

    fn path(&mut self, rest: &str) {
        let k = self.keys(rest, false);
        self.k.path.extend(k);
    }

    fn wave(&mut self, rest: &str) {
        let mut w = rest.split_whitespace();
        let bones = match w.next() {
            Some(b) => self.bones(b),
            None => Vec::new(),
        };
        let (mut size, mut every, mut phase, mut on) = (DVec3::ZERO, 1.0, 0.0, None);
        for a in w {
            match a.split_once('=') {
                Some(("every", v)) => every = num(v).filter(|e| *e >= 0.02).unwrap_or(1.0),
                Some(("phase", v)) => phase = num(v).unwrap_or(0.0),
                Some(("on", v)) => on = span(v),
                Some((c, v)) if channel(c).is_some() => size[channel(c).unwrap_or(0)] = num(v).unwrap_or(0.0),
                _ => self.bad(format!(
                    "wave: '{a}' is not a setting (bend= lean= twist= degrees, every= seconds, phase= 0-1, on=0.2-1.5)"
                )),
            }
        }
        for bone in bones {
            self.k.waves.push(Wave {
                bone,
                size,
                every,
                phase,
                span: on,
            });
        }
    }

    fn finish(mut self) -> Result<Kata, Vec<Problem>> {
        self.line = 1;
        self.k.looped &= !self.once;
        // Naming a moment of the base again puts it elsewhere.
        let mut more = std::mem::take(&mut self.inherited);
        more.retain(|e| self.k.events.iter().all(|x| x.name != e.name));
        self.k.events.append(&mut more);
        for p in self.k.body.check() {
            self.bad(p);
        }
        let k = &self.k;
        let still =
            k.beats.is_empty() && k.tracks.is_empty() && k.aims.is_empty() && k.path.is_empty() && k.base.is_none() && k.waves.is_empty();
        let len = k.seconds();
        if still {
            self.bad("nothing moves yet: add poses and `at` lines (at 0 stand)");
        }
        if len > MAX_LENGTH {
            self.bad(format!("the movement is {len:.0} s long; the most is {MAX_LENGTH} s"));
        }
        for (b, _, _) in self.k.plants.clone() {
            if play::limb(&self.k.body, b).is_none() {
                self.bad(format!("only hands and feet can be planted, not {}", self.k.body.bones[b].name));
            }
        }
        if self.k.base.is_none() && !self.k.beats.is_empty() && self.k.path.is_empty() {
            for (a, b) in self.k.airs.clone() {
                for t in [a, b] {
                    let near = self
                        .k
                        .beats
                        .iter()
                        .map(|b| b.t)
                        .min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs()));
                    if let Some(n) = near.filter(|n| (n - t).abs() > 0.1) {
                        self.bad(format!(
                            "air {a}-{b}: it must leave and land on a beat, the pose the body has then; the nearest to {t} is at {n}"
                        ));
                    }
                }
            }
        }
        if self.problems.is_empty() { Ok(self.k) } else { Err(self.problems) }
    }
}

impl Kata {
    /// Seconds before `speed` is applied.
    pub fn seconds(&self) -> f64 {
        if let Some(l) = self.length {
            return l;
        }
        let mut t: f64 = 0.0;
        for b in &self.beats {
            t = t.max(b.t);
        }
        for k in self.tracks.values().chain(self.aims.values()).chain(std::iter::once(&self.path)) {
            t = t.max(k.last().map_or(0.0, |k| k.t));
        }
        if let Some(b) = &self.base {
            t = t.max(b.to.unwrap_or(b.kata.seconds() / b.kata.speed) - b.from);
        }
        if t <= 0.0 {
            t = self.waves.iter().map(|w| w.every).fold(0.0, f64::max);
        }
        t.max(0.05)
    }
}

/// The shortest turn taking direction `a` to `b`; for opposite directions
/// about `axis`.
pub fn arc(a: DVec3, b: DVec3, axis: DVec3) -> DQuat {
    let (a, b) = (a.normalize_or_zero(), b.normalize_or_zero());
    if a.dot(b) < -0.999_999 {
        return DQuat::from_axis_angle(axis, std::f64::consts::PI);
    }
    DQuat::from_rotation_arc(a, b)
}

/// The pose with left and right swapped.
pub fn mirrored(body: &Body, p: &Pose) -> Pose {
    let flip = |b: usize| body.index(&other_side(&body.bones[b].name)).unwrap_or(b);
    let middle = |b: usize| flip(b) == b;
    Pose {
        turns: p
            .turns
            .iter()
            .map(|(&b, v)| (flip(b), if middle(b) { DVec3::new(v.x, -v.y, -v.z) } else { *v }))
            .collect(),
        facing: p.facing.map(|x| -x),
        fwd: p.fwd,
        up: p.up,
        right: p.right.map(|x| -x),
        reach: p
            .reach
            .iter()
            .map(|(&b, v)| {
                let at = DVec3::new(v.at.x, v.at.y, -v.at.z);
                (flip(b), Place { at, ..*v })
            })
            .collect(),
        rolls: p.rolls.iter().map(|(&b, v)| (flip(b), *v)).collect(),
        // A thing stays in its hand and points the other way.
        points: p
            .points
            .iter()
            .map(|(&i, v)| {
                let z = |v: DVec3| DVec3::new(v.x, v.y, -v.z);
                let way = match v.way {
                    Way::To(d) => Way::To(z(d)),
                    Way::On(d) => Way::On(z(d)),
                    Way::At(p) => Way::At(Place { at: z(p.at), ..p }),
                };
                (i, Point { way, edge: v.edge.map(z) })
            })
            .collect(),
    }
}
