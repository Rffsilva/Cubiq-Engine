//! From a Clay text to a dressed person: the lines `skin`, `eyes`, `hair`
//! and `wear` become a [`Person`], and its hair and clothes go back on the
//! Clay model, so that its voxels and pictures wear them too.

use glam::Vec3;
use serde_json::{Map as Fields, Value as Json, json};
use voxel_clay::body::{Outfit, put_on};
use voxel_clay::dress::{Said, Value};
use voxel_clay::{Model, Paint};

use super::hair::{self, Hair, Skull};
use super::shape::Shell;
use super::wear::{Kind, Map};
use super::{Person, bulk, colour, corners, pieces};

const STYLES: &str = "none crop swept bob long ponytail bun topknot curly afro braids";
const BEARDS: &str = "none moustache goatee full";
const KINDS: &str = "top jacket coat trousers jumpsuit overalls belt socks shoes boots trainers skirt sleeves";
/// `wear` keys of the piece itself, and of how it hangs.
const PIECE: [&str; 14] = [
    "loose", "arms", "legs", "low", "cut", "neck", "front", "gap", "pockets", "cuffs", "buttons", "creases", "trim", "stuff",
];
/// Words for how wide a leg or a sleeve ends beside where it starts.
const CUTS: [(&str, f32); 3] = [("tight", 0.5), ("straight", 0.8), ("wide", 1.25)];
const HANG: [&str; 8] = ["up", "length", "top", "hem", "arc", "pleats", "pleat_depth", "joints"];

fn hex(c: Vec3) -> String {
    let [r, g, b] = (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0).round().to_array().map(|v| v as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn no<T>(s: &Said, what: impl std::fmt::Display) -> Result<T, String> {
    Err(format!("line {}: {what}", s.line))
}

fn number(s: &Said, key: &str, v: &Value) -> Result<f32, String> {
    match v {
        Value::Numbers(n) if n.len() == 1 => Ok(n[0]),
        _ => no(s, format!("{key} is one number")),
    }
}

fn word(s: &Said, key: &str, v: &Value) -> Result<String, String> {
    match v {
        Value::Words(w) if w.len() == 1 => Ok(w[0].clone()),
        _ => no(s, format!("{key} is one word or colour")),
    }
}

/// The colour among a line's plain words, which are at most the kind and
/// the colour.
fn painted(s: &Said, words: &[String]) -> Result<Option<String>, String> {
    match words {
        [] => Ok(None),
        [c] if c.starts_with('#') => Ok(Some(c.clone())),
        [c, ..] => no(
            s,
            format!("'{c}' is not a colour: write #7a2a2a, or the name of a `color` line above"),
        ),
    }
}

/// What the text says; the rest stays as [`Person`] has it.
pub fn person(m: &Model) -> Result<Option<Person>, String> {
    let (Some(body), Some(dress)) = (&m.body, &m.dress) else {
        return Ok(None);
    };
    let mut p = json!({"body": body.words, "skin": hex(m.colours[body.colours[0]].rgb)});
    if let Some(s) = &dress.skin {
        if let Some(c) = painted(s, &s.words)? {
            p["skin"] = c.into();
        }
        for (k, v) in &s.values {
            p[k.as_str()] = match k.as_str() {
                "lips" => word(s, k, v)?.into(),
                "brows" | "stubble" | "freckles" => json!(number(s, k, v)?),
                _ => {
                    return no(
                        s,
                        format!("skin has no '{k}': a colour, lips=#colour brows= stubble= freckles= (0 to 1)"),
                    );
                }
            };
        }
    }
    if let Some(s) = &dress.eyes {
        if let Some((k, _)) = s.values.first() {
            return no(s, format!("eyes are only a colour, without '{k}'"));
        }
        match painted(s, &s.words)? {
            Some(c) => p["eyes"] = c.into(),
            None => return no(s, "eyes need a colour, for example: eyes #4a6b3a"),
        }
    }
    if let Some(s) = &dress.hair {
        let mut words = &s.words[..];
        if let Some(style) = words.first().filter(|w| !w.starts_with('#')) {
            if !STYLES.split(' ').any(|k| k == style) {
                return no(s, format!("there is no hair '{style}': {STYLES}"));
            }
            p["hair"] = style.as_str().into();
            words = &words[1..];
        }
        if let Some(c) = painted(s, words)? {
            p["hair_colour"] = c.into();
        }
        for (k, v) in &s.values {
            match k.as_str() {
                "length" => p["hair_length"] = json!(number(s, k, v)?.clamp(0.0, 1.2)),
                "beard" => {
                    let w = word(s, k, v)?;
                    if !BEARDS.split(' ').any(|b| b == w) {
                        return no(s, format!("there is no beard '{w}': {BEARDS}"));
                    }
                    p["beard"] = w.into();
                }
                "beard_length" => p["beard_length"] = json!(number(s, k, v)?.clamp(0.0, 0.5)),
                "beard_color" => p["beard_colour"] = word(s, k, v)?.into(),
                _ => {
                    let keys = "a style, a colour, length= (metres, what hangs), beard= beard_length= beard_color=";
                    return no(s, format!("hair has no '{k}': {keys}"));
                }
            }
        }
    }
    if let Some(wear) = &dress.wear {
        p["wear"] = wear.iter().map(piece).collect::<Result<Vec<Json>, String>>()?.into();
    }
    let p: Person = serde_json::from_value(p).map_err(|e| e.to_string())?;
    if let (Some(c), Some(s)) = (&p.beard_colour, &dress.hair) {
        colour(c).or_else(|e| no(s, e))?;
    }
    for (i, w) in p.wear.iter().enumerate() {
        for c in std::iter::once(&w.colour).chain(&w.trim).chain(&w.buttons) {
            colour(c).or_else(|e| match dress.wear.as_ref().and_then(|l| l.get(i)) {
                Some(s) => no(s, e),
                None => Err(e),
            })?;
        }
    }
    Ok(Some(p))
}

fn piece(s: &Said) -> Result<Json, String> {
    let example = "for example: wear top #7a2a2a neck=vee";
    let Some(kind) = s.words.first() else {
        return no(s, format!("wear what? {KINDS}; {example}"));
    };
    if !KINDS.split(' ').any(|k| k == kind) {
        return no(
            s,
            format!("'{kind}' cannot be worn: {KINDS}; make other things from shapes in a part"),
        );
    }
    let Some(c) = painted(s, &s.words[1..])? else {
        return no(s, format!("the {kind} needs a colour, {example}"));
    };
    let mut out = json!({"kind": kind, "colour": c});
    let hangs = matches!(kind.as_str(), "skirt" | "sleeves");
    let mut hang = Fields::new();
    for (k, v) in &s.values {
        let key = k.as_str();
        if PIECE.contains(&key) {
            let sort: Kind = serde_json::from_value(kind.as_str().into()).map_err(|e| e.to_string())?;
            let fits = match key {
                "neck" | "front" | "gap" | "pockets" | "buttons" | "cuffs" => sort.top(),
                "cut" => sort.top() || sort.legs(),
                _ => true,
            };
            if !fits {
                return no(
                    s,
                    format!(
                        "{key} is for {}, not for {kind}",
                        if key == "cut" {
                            "what has sleeves or legs"
                        } else {
                            "a top, jacket, coat or jumpsuit"
                        }
                    ),
                );
            }
            out[key] = match key {
                "cut" => match v {
                    Value::Words(w) => match w.first().and_then(|w| CUTS.iter().find(|c| c.0 == w)) {
                        Some(c) => json!(c.1),
                        None => return no(s, "cut is tight, straight, wide, or how wide it ends beside its start: 0.5 to 2"),
                    },
                    _ => json!(number(s, k, v)?.clamp(0.3, 2.0)),
                },
                "pockets" => match number(s, k, v)? {
                    n if n == 0.0 || n == 1.0 || n == 2.0 || n == 4.0 => json!(n as u32),
                    _ => return no(s, "pockets is 0, 1, 2 (on the chest) or 4 (two more at the hips)"),
                },
                "neck" | "trim" | "stuff" | "front" | "buttons" => {
                    let w = word(s, k, v)?;
                    let of = match key {
                        "neck" => "round vee crossed high collar lapels hood",
                        "front" => "plain buttons zip open",
                        "stuff" => "cloth silk leather",
                        _ => "",
                    };
                    if !of.is_empty() && !of.split(' ').any(|o| o == w) {
                        return no(s, format!("{k} is one of: {of}"));
                    }
                    w.into()
                }
                _ => json!(number(s, k, v)?),
            };
        } else if HANG.contains(&key) && hangs {
            let value = match (key, v) {
                ("joints", Value::Words(w)) => json!(w),
                ("top" | "hem" | "arc", Value::Numbers(n)) if n.len() == 2 => json!(n),
                ("top" | "hem" | "arc", _) => return no(s, format!("{k} is two numbers, for example: {k}=0.13,0.16")),
                ("pleats", _) => json!(number(s, k, v)?.round().clamp(0.0, 400.0) as u32),
                ("joints", _) => return no(s, "joints are the starts of names, for example: joints=skirt,hem"),
                _ => json!(number(s, k, v)?),
            };
            hang.insert(k.clone(), value);
        } else if HANG.contains(&key) {
            return no(s, format!("only a skirt and sleeves hang: {k} is not for {kind}"));
        } else {
            return no(
                s,
                format!(
                    "{kind} has no '{k}': {}{}{}",
                    PIECE.join(" "),
                    if hangs { " " } else { "" },
                    if hangs { HANG.join(" ") } else { String::new() }
                ),
            );
        }
    }
    if !hang.is_empty() {
        out["hang"] = hang.into();
    }
    Ok(out)
}

/// Makes hair and clothes for the person of a Clay model that names any,
/// and puts them on.
pub fn dress(m: &mut Model) -> Result<(), String> {
    for f in &mut m.figures {
        dress(&mut f.model)?;
    }
    let Some(p) = person(m)? else { return Ok(()) };
    let Some(body) = &m.body else { return Ok(()) };
    let (f, own) = (body.figure.clone(), body.colours);
    let srgb = |c: Vec3| c.max(Vec3::ZERO).powf(1.0 / 2.2).min(Vec3::ONE);
    for (i, c) in [(own[0], &p.skin), (own[2], &p.eyes)] {
        let c = srgb(colour(c)?);
        m.colours[i].rgb = c;
        // A colour of its own for the eyes stays as the text fades it.
        if i == own[0] {
            m.colours[i].to = m.colours[i].to.filter(|_| m.dress.as_ref().is_some_and(|d| d.skin.is_none()));
        }
    }
    let all = corners(&f);
    let mut out = Outfit::default();
    let mut add = |s: &Shell, c: Vec3, rough: f32, strands: bool| {
        let n = out.at.len() as u32;
        for v in &s.corners {
            out.at.push(v.at);
            out.normal.push(v.normal);
            out.joint.push(v.joint);
            out.weight.push(v.weight);
            let tint = if strands { v.tint } else { Vec3::ONE };
            out.paint.push(Paint {
                rgb: srgb(c * tint),
                rough,
                ..Paint::default()
            });
        }
        let layer = out.layer.last().map_or(0, |l| l + 1);
        out.layer.extend(s.faces.iter().map(|_| layer));
        out.faces.extend(s.faces.iter().map(|t| t.map(|i| i + n)));
    };
    let map = Map::new(&f);
    for q in pieces(&p, &f, &all, &map)? {
        add(&q.shell[0], q.look.colour.into(), q.look.rough, false);
    }
    for (c, shell) in bulk(&p, &f, &all)? {
        add(&shell[0], c, 0.8, true);
    }
    if p.hair != Hair::None {
        // Here no strands are painted on the skin under them.
        add(&hair::scalp(&f, &Skull::new(&f)), colour(&p.hair_colour)?, 0.8, true);
        let long = p.hair_length.unwrap_or(p.hair.length());
        let s = hair::grow(&f, &Skull::new(&f), p.hair, long, 1);
        add(&s, colour(&p.hair_colour)?, 0.5, true);
    }
    // Skin that is well under cloth is not drawn.
    out.hides = all.iter().map(|c| p.wear.iter().any(|w| map.inside(w, c) > 0.02)).collect();
    put_on(m, out, p.covered());
    Ok(())
}
