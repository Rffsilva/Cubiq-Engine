//! Two or more fighters on one clock: each is an ordinary movement, and a
//! place in one may be a part of another's body (`hand_r on=b.head`). Says
//! which blows land and who goes through whom.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::Serialize;

use crate::Kata;
use crate::body::{Body, stem};
use crate::eyes::{BLOWS, Trouble, gap, look_kata};
use crate::motion::{Motion, Placed};

/// Pictures a second they are compared at.
const FPS: f64 = 60.0;
/// Each round of aiming moves the others a little: go round.
const ROUNDS: usize = 4;
/// A blow further off than this (metres) is seen to miss.
const LANDS: f64 = 0.08;
/// Trunks deeper in each other than this are named.
const DEEP: f64 = 0.04;

pub struct Fighter {
    pub name: String,
    pub source: String,
    /// Where it starts: forward and right of the scene's middle, metres.
    pub at: [f64; 2],
    /// Which way it looks: degrees to the right, as `turn`.
    pub face: f64,
    pub scale: f64,
}

impl Fighter {
    fn yaw(&self) -> DQuat {
        DQuat::from_rotation_y(-self.face.to_radians())
    }
    fn start(&self) -> DVec3 {
        DVec3::new(self.at[0], 0.0, self.at[1])
    }
    /// From its own places to the scene's.
    pub fn out(&self, v: DVec3) -> DVec3 {
        self.start() + self.yaw() * v * self.scale
    }
    fn within(&self, v: DVec3) -> DVec3 {
        self.yaw().inverse() * (v - self.start()) / self.scale
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Landed {
    pub who: String,
    pub event: String,
    /// What it strikes with.
    pub with: String,
    /// Seconds, as it plays.
    pub at: f64,
    /// The nearest part of another: "b.head".
    pub nearest: String,
    /// Metres between them, skin to skin; below 0 it goes in.
    pub gap: f64,
    pub lands: bool,
    /// Where it struck (forward, up, right), and by how much to move it.
    pub place: [f64; 3],
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Through {
    pub from: f64,
    pub to: f64,
    /// "a.sword", "b.chest".
    pub what: String,
    pub through: String,
    /// Metres deep at worst.
    pub deep: f64,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Alone {
    pub name: String,
    /// Its Kata with every place on another worked out: save and play this.
    pub source: String,
    pub seconds: f64,
    pub verdict: String,
    pub problems: Vec<Trouble>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Together {
    /// One line: which blows miss, who stands in whom.
    pub verdict: String,
    pub blows: Vec<Landed>,
    /// Bodies and weapons that go through another, worst first.
    pub through: Vec<Through>,
    /// What does not fit between them.
    pub notes: Vec<String>,
    pub fighters: Vec<Alone>,
}

type Played = (Kata, Motion, Vec<Placed>);
/// Reads one fighter's text (it may start from other movements).
pub type Read<'a> = dyn Fn(&str) -> Result<Kata, String> + 'a;

/// How thick a part is, as a share of the height.
fn thick(name: &str) -> f64 {
    match stem(name) {
        "head" => 0.055,
        "hips" | "spine" | "chest" => 0.07,
        "neck" | "leg" => 0.035,
        "arm" | "elbow" | "hand" | "knee" | "foot" | "toe" | "collar" => 0.024,
        _ => 0.02,
    }
}

fn trunk(name: &str) -> bool {
    matches!(stem(name), "hips" | "spine" | "chest" | "head")
}

/// A part as a line from its joint to the next one, or its tip.
fn line(body: &Body, p: &Placed, i: usize) -> (DVec3, DVec3) {
    let next = body.children(i).find(|&k| !matches!(stem(&body.bones[k].name), "collar" | "leg"));
    (p.at[i], next.map_or_else(|| p.end(body, i), |k| p.at[k]))
}

struct Aimed<'a> {
    who: &'a str,
    part: &'a str,
    /// How far along a held thing, 1 is its tip.
    along: f64,
    off: Option<DVec3>,
    when: Option<f64>,
}

/// `b.head`, `b.chest+0,0.1,0`, `b.head@2.4`, `b.sword*0.5`.
fn aimed(v: &str) -> Option<Aimed<'_>> {
    let (who, rest) = v.split_once('.')?;
    if !who.starts_with(|c: char| c.is_alphabetic()) {
        return None;
    }
    let (rest, when) = match rest.split_once('@') {
        Some((r, t)) => (r, Some(t.parse().ok()?)),
        None => (rest, None),
    };
    let (part, off) = match rest.split_once('+') {
        Some((p, o)) => {
            let n: Vec<f64> = o
                .split(',')
                .map(|x| x.trim_start_matches('+').parse().ok())
                .collect::<Option<_>>()?;
            let [x, y, z] = n[..] else { return None };
            (p, Some(DVec3::new(x, y, z)))
        }
        None => (rest, None),
    };
    let (part, along) = match part.split_once('*') {
        Some((p, x)) => (p, x.parse().ok()?),
        None => (part, 1.0),
    };
    Some(Aimed {
        who,
        part,
        along,
        off,
        when,
    })
}

/// Write the places on others as numbers. `sofar`: how everyone moved the
/// last time round.
fn aim(me: &Fighter, all: &[Fighter], sofar: &BTreeMap<String, Played>) -> Result<String, String> {
    let mut now = 0.0;
    let mut out = String::new();
    for (n, whole) in me.source.lines().enumerate() {
        let (code, note) = whole.find("//").map_or((whole, ""), |i| whole.split_at(i));
        let mut words = code.split_whitespace();
        let beat = words.next() == Some("at");
        if beat && let Some(t) = words.next() {
            let t = t.trim_end_matches(':').trim_end_matches('s');
            now = match t.strip_prefix('+') {
                Some(d) => now + d.parse::<f64>().unwrap_or(0.0),
                None => t.parse().unwrap_or(now),
            };
        }
        let mut limb = "";
        let mut left = code;
        while let Some(i) = left.find(|c: char| !c.is_whitespace() && c != ';' && c != ':') {
            let (gap, rest) = left.split_at(i);
            out.push_str(gap);
            let end = rest.find(|c: char| c.is_whitespace() || c == ';' || c == ':').unwrap_or(rest.len());
            let (word, more) = rest.split_at(end);
            left = more;
            let target = word.strip_prefix("on=").or_else(|| word.strip_prefix("aim_on="));
            let Some(a) = target.and_then(aimed) else {
                if !word.contains('=') {
                    limb = word;
                }
                out.push_str(word);
                continue;
            };
            let bad = |m: String| format!("{}: line {}: {word}: {m}", me.name, n + 1);
            let Some(other) = all.iter().find(|f| f.name == a.who && f.name != me.name) else {
                let have: Vec<&str> = all.iter().filter(|f| f.name != me.name).map(|f| f.name.as_str()).collect();
                return Err(bad(format!("there is no other fighter '{}' (it has: {})", a.who, have.join(", "))));
            };
            let t = match (a.when, beat) {
                (Some(t), _) => t,
                (None, true) => now,
                (None, false) => return Err(bad("in a pose, say when: on=b.head@2.4 (seconds of this text)".into())),
            };
            let mut to = other.start() + DVec3::Y * 1.2 * other.scale;
            if let (Some(own), Some((k, m, p))) = (sofar.get(&me.name), sofar.get(&other.name)) {
                let f = ((own.0.played(t) * FPS).round() as usize).min(p.len() - 1);
                let p = &p[f];
                let mut skin = 0.0;
                if let Some(h) = m.body.held.iter().find(|h| h.name == a.part) {
                    to = other.out(h.fist(p).lerp(h.tip(p), a.along));
                } else if let Some(i) = m.body.index(a.part) {
                    let (x, y) = line(&m.body, p, i);
                    to = other.out((x + y) / 2.0);
                    skin = thick(a.part) * m.body.height() * other.scale;
                } else {
                    let have: Vec<&str> = k.body.bones.iter().map(|b| b.name.as_str()).collect();
                    return Err(bad(format!("{} has no part '{}' (it has: {})", a.who, a.part, have.join(", "))));
                }
                if let Some(o) = a.off {
                    to += o;
                } else if let Some((i, from)) = (own.1.body.index(limb))
                    .filter(|_| word.starts_with("on="))
                    .and_then(|i| Some((i, crate::play::limb(&own.1.body, i)?.0)))
                {
                    // The fist reaches the skin, not the wrist the bone.
                    let g = ((own.0.played(t) * FPS).round() as usize).min(own.2.len() - 1);
                    let q = &own.2[g];
                    let (x, y) = line(&own.1.body, q, i);
                    let way = to - me.out(q.at[from]);
                    let short = skin + (x.distance(y) + thick(limb) * own.1.body.height()) * me.scale;
                    to -= way.normalize_or_zero() * short.min(way.length() * 0.9);
                }
            }
            let v = me.within(to);
            out.push_str(&word[..word.find('=').unwrap_or(0) + 1]);
            out.push_str(&format!("{:.3},{:.3},{:.3}", v.x, v.y, v.z));
        }
        out.push_str(left);
        out.push_str(note);
        out.push('\n');
    }
    Ok(out)
}

/// Put the fighters together.
pub fn together(all: &[Fighter], read: &Read<'_>) -> Result<Together, String> {
    let mut sofar: BTreeMap<String, Played> = BTreeMap::new();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..ROUNDS {
        let mut next = BTreeMap::new();
        let mut same = true;
        for f in all {
            let text = aim(f, all, &sofar)?;
            if texts.get(&f.name) == Some(&text)
                && let Some(p) = sofar.get(&f.name)
            {
                next.insert(f.name.clone(), p.clone());
                continue;
            }
            same = false;
            let k = read(&text).map_err(|e| format!("{}: {e}", f.name))?;
            let m = k.motion(FPS);
            let p = m.all_placed();
            next.insert(f.name.clone(), (k, m, p));
            texts.insert(f.name.clone(), text);
        }
        sofar = next;
        if same {
            break;
        }
    }
    let of = |f: &Fighter| &sofar[&f.name];
    let secs = |f: usize| (f as f64 / FPS * 100.0).round() / 100.0;
    let cm = |x: f64| (x * 100.0).round() / 100.0;

    // Every part of a fighter in one picture: name, line, thickness, trunk.
    let parts = |f: &Fighter, i: usize| -> Vec<(String, DVec3, DVec3, f64, bool)> {
        let (_, m, p) = of(f);
        let p = &p[i.min(p.len() - 1)];
        let tall = m.body.height() * f.scale;
        let mut v: Vec<_> = (0..m.body.bones.len())
            .map(|b| {
                let (x, y) = line(&m.body, p, b);
                let n = &m.body.bones[b].name;
                (n.clone(), f.out(x), f.out(y), thick(n) * tall, trunk(n))
            })
            .collect();
        v.extend(
            m.body
                .held
                .iter()
                .map(|h| (h.name.clone(), f.out(h.fist(p)), f.out(h.tip(p)), 0.01 * f.scale, false)),
        );
        v
    };

    let mut blows = Vec::new();
    for f in all {
        let (k, m, p) = of(f);
        for e in k.events.iter().filter(|e| BLOWS.contains(&e.name.as_str())) {
            let Some(with) = k.side_of(e) else { continue };
            let held = m.body.held.iter().position(|h| h.name == with).map(|i| m.body.bones.len() + i);
            let Some(mine) = held.or_else(|| m.body.index(&with)) else {
                continue;
            };
            let at = k.played(e.t);
            let c = ((at * FPS).round() as usize).min(p.len() - 1);
            let mut best: Option<(f64, String, DVec3)> = None;
            // A picture either way: a blow may land between two.
            for i in c.saturating_sub(1)..=c + 1 {
                let me = &parts(f, i)[mine];
                for o in all.iter().filter(|o| o.name != f.name) {
                    for q in parts(o, i) {
                        let g = gap(me.1, me.2, q.1, q.2) - me.3 - q.3;
                        if best.as_ref().is_none_or(|b| g < b.0) {
                            best = Some((g, format!("{}.{}", o.name, q.0), me.2));
                        }
                    }
                }
            }
            let Some((g, nearest, place)) = best else { continue };
            blows.push(Landed {
                who: f.name.clone(),
                event: e.name.clone(),
                with,
                at: cm(at),
                nearest,
                gap: cm(g),
                lands: g <= LANDS,
                place: place.to_array().map(cm),
            });
        }
    }
    blows.sort_by(|a, b| a.at.total_cmp(&b.at));

    let count = all.iter().map(|f| of(f).2.len()).max().unwrap_or(0);
    let mut open: BTreeMap<(usize, usize, String), Through> = BTreeMap::new();
    let mut through: Vec<Through> = Vec::new();
    for i in 0..count {
        let placed: Vec<_> = all.iter().map(|f| parts(f, i)).collect();
        let mut seen: BTreeMap<(usize, usize, String), (f64, String, String)> = BTreeMap::new();
        for x in 0..all.len() {
            for y in 0..all.len() {
                if x == y {
                    continue;
                }
                for a in &placed[x] {
                    // Two trunks once; a limb or weapon only when it goes
                    // right through the middle, not when it strikes.
                    if a.4 && y < x {
                        continue;
                    }
                    for b in placed[y].iter().filter(|b| b.4) {
                        let d = gap(a.1, a.2, b.1, b.2);
                        let deep = if a.4 { a.3 + b.3 - d } else { b.3 * 0.5 - d };
                        if deep <= if a.4 { DEEP } else { 0.0 } {
                            continue;
                        }
                        let kind = if a.4 { "body".to_string() } else { a.0.clone() };
                        let whole = if a.4 { deep } else { a.3 + b.3 - d };
                        let e = seen.entry((x, y, kind)).or_insert((0.0, String::new(), String::new()));
                        if whole > e.0 {
                            *e = (whole, format!("{}.{}", all[x].name, a.0), format!("{}.{}", all[y].name, b.0));
                        }
                    }
                }
            }
        }
        let ended: Vec<_> = open.keys().filter(|k| !seen.contains_key(*k)).cloned().collect();
        through.extend(ended.into_iter().filter_map(|k| open.remove(&k)));
        for (k, (deep, what, into)) in seen {
            let t = open.entry(k).or_insert(Through {
                from: secs(i),
                to: secs(i),
                what: what.clone(),
                through: into.clone(),
                deep: 0.0,
            });
            t.to = secs(i);
            if deep > t.deep {
                (t.deep, t.what, t.through) = (deep, what, into);
            }
        }
    }
    through.extend(open.into_values());
    through.iter_mut().for_each(|t| t.deep = cm(t.deep));
    through.sort_by(|a, b| b.deep.total_cmp(&a.deep));
    through.truncate(12);

    let mut notes = Vec::new();
    let first = &all[0];
    for f in &all[1..] {
        let stops = |f: &Fighter| -> Vec<(f64, f64)> {
            let k = &of(f).0;
            let mut v: Vec<_> = k.freezes.iter().map(|&(t, d)| (cm(k.played(t - 1e-6)), cm(d))).collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v
        };
        if stops(f) != stops(first) {
            notes.push(format!(
                "{} and {} do not freeze at the same moments ({:?} and {:?}: second, seconds long): put the freeze lines into `shared`",
                first.name,
                f.name,
                stops(first),
                stops(f)
            ));
        }
        let (a, b) = (of(first).1.length(), of(f).1.length());
        if (a - b).abs() > 0.05 {
            notes.push(format!(
                "{} lasts {a:.2} s and {} {b:.2} s: give both the same `length`",
                first.name, f.name
            ));
        }
    }

    let fighters = all
        .iter()
        .map(|f| {
            let (k, m, _) = of(f);
            let seen = look_kata(k);
            Alone {
                name: f.name.clone(),
                source: texts[&f.name].clone(),
                seconds: cm(m.length()),
                verdict: seen.verdict,
                problems: seen.problems,
            }
        })
        .collect();
    let missed: Vec<String> = blows
        .iter()
        .filter(|b| !b.lands)
        .map(|b| format!("{} {} at {:.2} s misses {} by {:.2} m", b.who, b.with, b.at, b.nearest, b.gap))
        .collect();
    let mut verdict = if blows.is_empty() {
        "No blows to check (event 0.5 hit hand_r).".to_string()
    } else if missed.is_empty() {
        format!("All {} blows land.", blows.len())
    } else {
        format!("{} of {} blows miss: {}.", missed.len(), blows.len(), missed.join("; "))
    };
    if let Some(t) = through.first() {
        verdict += &format!(
            " {} is {:.2} m inside {} at {:.2}-{:.2} s{}.",
            t.what,
            t.deep,
            t.through,
            t.from,
            t.to,
            if through.len() > 1 {
                format!(" (and {} more)", through.len() - 1)
            } else {
                String::new()
            }
        );
    }
    Ok(Together {
        verdict,
        blows,
        through,
        notes,
        fighters,
    })
}
