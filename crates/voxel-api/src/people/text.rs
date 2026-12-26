//! From a Clay text to a dressed person: the lines `skin`, `eyes`, `hair`
//! and `wear` become a [`Person`], and its hair and clothes go back on the
//! Clay model, so that its voxels and pictures wear them too.

use glam::Vec3;
use serde_json::{Map as Fields, Value as Json, json};
use voxel_clay::body::{FINE, LOOSE, Outfit, put_on};
use voxel_clay::dress::{Said, Value};
use voxel_clay::{Model, Paint};
use voxel_human::Figure;
use voxel_human::bust::Bust;

use super::hair::{self, Hair, Skull};
use super::print::CAMO;
use super::shape::Shell;
use super::wear::{Kind, Map};
use super::{Person, bulk, colour, corners, pieces, under_helmet};

const STYLES: &str = "none crop swept bob long ponytail bun topknot curly afro braids dreads";
const BEARDS: &str = "none moustache goatee full";
const KINDS: &str = "top jacket coat dress skirt trousers jumpsuit overalls belt socks shoes boots trainers heels flats sandals sleeves gloves hood helmet plate vest backpack cape";
const PLACES: &str = "chest shoulders forearms thighs shins";
const PRINTS: [&str; 6] = ["stripes", "chevron", "check", "spots", "flowers", "camo"];
/// `wear` keys about a pattern.
const PRINTED: [&str; 10] = [
    "stripes", "chevron", "check", "spots", "flowers", "camo", "every", "amount", "run", "pixels",
];
/// `wear` keys of the piece itself, and of how it hangs.
const PIECE: [&str; 37] = [
    "loose", "arms", "legs", "low", "cut", "neck", "front", "gap", "pockets", "cuffs", "buttons", "creases", "trim", "stuff", "stripes",
    "chevron", "check", "every", "amount", "run", "rough", "metal", "edge", "face", "flare", "folds", "high", "ragged", "seams", "panels",
    "spots", "flowers", "camo", "pixels", "pouches", "roll", "size",
];
/// Words for where a dress or a skirt ends, from the floor (0) to the hips.
const ENDS: [(&str, f32); 4] = [("short", 0.66), ("knee", 0.50), ("calf", 0.30), ("ankle", 0.09)];

/// What a piece may be told, for those that take only a few things.
fn few(kind: Kind) -> Option<&'static [&'static str]> {
    match kind {
        Kind::Plate => Some(&["loose", "edge", "trim", "stuff", "rough", "metal"]),
        Kind::Helmet => Some(&["loose", "edge", "trim", "stuff", "rough", "metal", "face"]),
        Kind::Hood => Some(&["loose", "creases", "stuff", "rough", "metal"]),
        Kind::Heels | Kind::Sandals => Some(&["high", "loose", "trim", "stuff", "rough", "metal"]),
        Kind::Flats => Some(&["loose", "trim", "stuff", "rough", "metal"]),
        Kind::Gloves => Some(&["loose", "cuffs", "stuff", "rough", "metal"]),
        Kind::Vest => Some(&["loose", "pouches", "trim", "stuff", "rough", "metal"]),
        Kind::Backpack => Some(&["size", "roll", "trim", "stuff", "rough", "metal"]),
        Kind::Cape => Some(&["length", "folds", "flare", "buttons", "stuff", "rough", "metal"]),
        _ => None,
    }
}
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
        [c, more, ..] if c.starts_with('#') => no(s, format!("'{more}' says nothing here: after the colour comes name=value")),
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
                "lips" | "shadow" => word(s, k, v)?.into(),
                "brow_color" => {
                    p["brow_colour"] = word(s, k, v)?.into();
                    continue;
                }
                "brows" | "stubble" | "freckles" | "lashes" | "liner" | "blush" => {
                    let n = number(s, k, v)?;
                    if !(0.0..=1.0).contains(&n) {
                        return no(s, format!("{k} is 0 to 1"));
                    }
                    json!(n)
                }
                _ => {
                    return no(
                        s,
                        format!(
                            "skin has no '{k}': a colour, lips= shadow= brow_color= (#colours), brows= lashes= liner= blush= stubble= freckles= (0 to 1)"
                        ),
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
                "wave" | "fringe" => {
                    let n = number(s, k, v)?;
                    if !(0.0..=1.0).contains(&n) {
                        return no(s, format!("{k} is 0 to 1"));
                    }
                    p[k.as_str()] = json!(n);
                }
                "parting" => {
                    p["parting"] = json!(match v {
                        Value::Words(w) if w == &["left"] => -1.0,
                        Value::Words(w) if w == &["middle"] => 0.0,
                        Value::Words(w) if w == &["right"] => 1.0,
                        _ => return no(s, "parting is left, middle or right"),
                    });
                }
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
                    let keys = "a style, a colour, length= (metres, what hangs), wave= fringe= (0 to 1), parting= (left middle right), beard= beard_length= beard_color=";
                    return no(s, format!("hair has no '{k}': {keys}"));
                }
            }
        }
    }
    let mut lines = Vec::new();
    if let Some(wear) = &dress.wear {
        let mut all = Vec::new();
        for s in wear {
            for piece in piece(s)? {
                all.push(piece);
                lines.push(s.line);
            }
        }
        p["wear"] = all.into();
    }
    for (key, hand) in ["hand_l", "hand_r"].iter().zip(&body.hands) {
        if let Some(h) = hand {
            p[*key] = h.as_str().into();
        }
    }
    let p: Person = serde_json::from_value(p).map_err(|e| e.to_string())?;
    if let Some(s) = &dress.skin {
        for c in p.lips.iter().chain(&p.shadow).chain(&p.brow_colour) {
            colour(c).or_else(|e| no(s, e))?;
        }
    }
    if let (Some(c), Some(s)) = (&p.beard_colour, &dress.hair) {
        colour(c).or_else(|e| no(s, e))?;
    }
    for (i, w) in p.wear.iter().enumerate() {
        let print = w.print.iter().flat_map(|p| std::iter::once(&p.colour).chain(&p.more));
        for c in std::iter::once(&w.colour)
            .chain(&w.trim)
            .chain(&w.buttons)
            .chain(&w.seams)
            .chain(&w.panels)
            .chain(&w.roll)
            .chain(print)
        {
            colour(c).map_err(|e| match lines.get(i) {
                Some(l) => format!("line {l}: {e}"),
                None => e,
            })?;
        }
    }
    Ok(Some(p))
}

/// The pieces of a line: one, or a plate for each place it names.
fn piece(s: &Said) -> Result<Vec<Json>, String> {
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
    let mut rest = &s.words[1..];
    let mut places = Vec::new();
    if kind == "plate" {
        while let Some(w) = rest.first().filter(|w| !w.starts_with('#')) {
            if !PLACES.split(' ').any(|p| p == w) {
                return no(
                    s,
                    format!("a plate cannot be on '{w}': {PLACES}; for example: wear plate chest #9aa2ad"),
                );
            }
            if places.contains(w) {
                return no(s, format!("{w} is there twice"));
            }
            places.push(w.clone());
            rest = &rest[1..];
        }
        if places.is_empty() {
            return no(
                s,
                format!("a plate where? {PLACES}; for example: wear plate chest shoulders #9aa2ad"),
            );
        }
    }
    // A camouflage with a name brings the colour of the cloth.
    let camo = s.values.iter().find(|v| v.0 == "camo").and_then(|v| match &v.1 {
        Value::Words(w) if w.len() == 1 => CAMO.iter().find(|c| c.0 == w[0] || w[0] == "digital").map(|c| c.1[0].to_string()),
        _ => None,
    });
    let Some(c) = painted(s, rest)?.or(camo) else {
        return no(s, format!("the {kind} needs a colour, {example}"));
    };
    let mut out = json!({"kind": kind, "colour": c});
    let hangs = matches!(kind.as_str(), "skirt" | "sleeves");
    let mut hang = Fields::new();
    // A skirt is cut on the body, unless the text gives its shape itself.
    let own = s.values.iter().any(|(k, _)| HANG.contains(&k.as_str()) && k != "length");
    let round = kind == "dress" || kind == "skirt" && !own;
    if kind == "cape" {
        out["ends"] = json!(ENDS[2].1);
    }
    if round {
        out["flare"] = json!(0.10);
        out["ends"] = json!(ENDS[1].1);
        out["creases"] = json!(0.25);
        if kind == "dress" {
            out["arms"] = json!(0.0);
        }
    }
    let sort: Kind = serde_json::from_value(kind.as_str().into()).map_err(|e| e.to_string())?;
    let printed: Vec<&str> = PRINTS.into_iter().filter(|p| s.values.iter().any(|v| v.0 == *p)).collect();
    if let [a, b, ..] = printed[..] {
        return no(s, format!("a piece has one pattern: {a} or {b}"));
    }
    for (k, v) in &s.values {
        let key = k.as_str();
        // A plate and a shoe are not printed on; all other pieces are.
        let print = PRINTED.contains(&key) && sort != Kind::Plate && !sort.shoe();
        if let Some(of) = few(sort).filter(|of| !of.contains(&key) && !print) {
            return no(s, format!("{kind} has no '{k}': {}", of.join(" ")));
        }
        if PIECE.contains(&key) {
            let fits = match key {
                "pockets" => sort.top() || sort == Kind::Trousers,
                "cuffs" => sort.top() || sort == Kind::Gloves,
                "neck" | "front" | "gap" | "buttons" => sort.top(),
                "edge" | "face" => few(sort).is_some(),
                "flare" | "folds" if sort == Kind::Cape => true,
                "flare" | "folds" | "ragged" => round,
                "pouches" => matches!(sort, Kind::Vest | Kind::Belt),
                "roll" | "size" => sort == Kind::Backpack,
                "high" => matches!(sort, Kind::Heels | Kind::Boots | Kind::Sandals),
                "seams" | "panels" => matches!(sort, Kind::Top | Kind::Trousers | Kind::Jumpsuit),
                k if PRINTED.contains(&k) => print,
                "cut" => sort.top() || sort.legs(),
                _ => true,
            };
            if !fits {
                return no(
                    s,
                    format!(
                        "{key} is for {}, not for {kind}",
                        match key {
                            "cut" => "what has sleeves or legs",
                            "pockets" => "trousers, a top, jacket, coat or jumpsuit",
                            "edge" => "a plate or a helmet",
                            "face" => "a helmet",
                            "flare" | "folds" | "ragged" => "a dress, or a skirt without up= top= hem= arc= pleats= joints=",
                            "high" => "heels, boots and sandals",
                            "seams" | "panels" => "a top, trousers or a jumpsuit",
                            "pouches" => "a vest or a belt",
                            "roll" | "size" => "a backpack",
                            _ if PRINTED.contains(&key) => "cloth",
                            _ => "a top, jacket, coat or jumpsuit",
                        }
                    ),
                );
            }
            if ["every", "amount", "run", "pixels"].contains(&key) && printed.is_empty() {
                return no(
                    s,
                    format!("{k} is about a pattern: stripes= chevron= check= spots= flowers= and a colour, or camo=woodland"),
                );
            }
            match key {
                "camo" => {
                    let names = CAMO.map(|c| c.0).join(" ");
                    let says = || format!("camo is one of {names} digital, or 1 to 4 colours: camo=#4f5c36,#5c432b,#22231e");
                    let Value::Words(all) = v else { return no(s, says()) };
                    out["print"]["pattern"] = key.into();
                    let more: Vec<String> = match &all[..] {
                        [one] if one == "digital" => {
                            if out["print"].get("pixels").is_none() {
                                out["print"]["pixels"] = json!(0.018);
                            }
                            CAMO[0].1[1..].iter().map(|c| c.to_string()).collect()
                        }
                        [one] if !one.starts_with('#') => match CAMO.iter().find(|c| c.0 == one) {
                            Some(c) => c.1[1..].iter().map(|c| c.to_string()).collect(),
                            None => return no(s, format!("there is no camo '{one}': {}", says())),
                        },
                        all if (1..=4).contains(&all.len()) && all.iter().all(|c| c.starts_with('#')) => all.to_vec(),
                        _ => return no(s, says()),
                    };
                    out["print"]["colour"] = more[0].as_str().into();
                    out["print"]["more"] = more[1..].into();
                    if out["print"].get("every").is_none() {
                        out["print"]["every"] = json!(0.16);
                    }
                    continue;
                }
                "pixels" => {
                    let n = number(s, k, v)?;
                    if printed != ["camo"] || !(0.008..=0.1).contains(&n) {
                        return no(s, "pixels is how large the squares of a camo are, 0.008 to 0.1 metres");
                    }
                    out["print"][key] = json!(n);
                    continue;
                }
                "stripes" | "chevron" | "check" | "spots" | "flowers" => {
                    out["print"]["pattern"] = key.into();
                    out["print"]["colour"] = word(s, k, v)?.into();
                    continue;
                }
                "every" => {
                    let n = number(s, k, v)?;
                    if !(0.015..=1.0).contains(&n) {
                        return no(s, "every is 0.015 to 1 metre from one line to the next");
                    }
                    out["print"][key] = json!(n);
                    continue;
                }
                "amount" => {
                    let n = number(s, k, v)?;
                    if !(0.05..=0.95).contains(&n) {
                        return no(s, "amount is how much of the cloth the lines take, 0.05 to 0.95");
                    }
                    out["print"][key] = json!(n);
                    continue;
                }
                "run" => {
                    let w = word(s, k, v)?;
                    if printed != ["stripes"] || !["up", "round"].contains(&w.as_str()) {
                        return no(s, "run is for stripes: run=up, or run=round (as they are)");
                    }
                    out["print"]["up"] = (w == "up").into();
                    continue;
                }
                _ => {}
            }
            out[key] = match key {
                "cut" => match v {
                    Value::Words(w) => match w.first().and_then(|w| CUTS.iter().find(|c| c.0 == w)) {
                        Some(c) => json!(c.1),
                        None => return no(s, "cut is tight, straight, wide, or how wide it ends beside its start: 0.5 to 2"),
                    },
                    _ => json!(number(s, k, v)?.clamp(0.3, 2.0)),
                },
                "flare" => match number(s, k, v)? {
                    n if (0.0..=0.6).contains(&n) => json!(n),
                    _ => return no(s, "flare is how much further the hem stands out than the hips, 0 to 0.6 metres"),
                },
                "folds" => match number(s, k, v)? {
                    n if (0.0..=40.0).contains(&n) => json!(n.round() as u32),
                    _ => return no(s, "folds is how many go round the hem, 0 to 40"),
                },
                "ragged" => match number(s, k, v)? {
                    n if (0.0..=1.0).contains(&n) => json!(n),
                    _ => return no(s, "ragged is how far the hem is torn, 0 to 1"),
                },
                "pouches" => match number(s, k, v)? {
                    n if (0.0..=8.0).contains(&n) => json!(n.round() as u32),
                    _ => return no(s, "pouches is how many are side by side in front, 0 to 8"),
                },
                "size" => match number(s, k, v)? {
                    n if (0.4..=1.6).contains(&n) => json!(n),
                    _ => return no(s, "size of a backpack is 0.4 to 1.6; 1 is 42 cm high"),
                },
                "high" => match number(s, k, v)? {
                    n if (0.0..=0.12).contains(&n) => json!(n),
                    _ => return no(s, "high is how high the heels are, 0 to 0.12 metres"),
                },
                "pockets" if sort == Kind::Trousers => match number(s, k, v)? {
                    n if [0.0, 2.0, 4.0, 6.0].contains(&n) => json!(n as u32),
                    _ => {
                        return no(
                            s,
                            "pockets of trousers are 0, 2 (in front), 4 (two more behind) or 6 (two more on the thighs)",
                        );
                    }
                },
                "pockets" => match number(s, k, v)? {
                    n if n == 0.0 || n == 1.0 || n == 2.0 || n == 4.0 => json!(n as u32),
                    _ => return no(s, "pockets is 0, 1, 2 (on the chest) or 4 (two more at the hips)"),
                },
                "neck" | "trim" | "stuff" | "front" | "buttons" | "face" | "seams" | "panels" | "roll" => {
                    let w = word(s, k, v)?;
                    let of = match key {
                        "neck" => "round vee crossed high collar lapels hood",
                        "front" => "plain buttons zip open",
                        "stuff" => "cloth silk leather metal",
                        "face" => "open nasal cheeks closed combat",
                        _ => "",
                    };
                    if !of.is_empty() && !of.split(' ').any(|o| o == w) {
                        return no(s, format!("{k} is one of: {of}"));
                    }
                    w.into()
                }
                _ => json!(number(s, k, v)?),
            };
        } else if key == "length" && (round || sort == Kind::Cape) {
            match v {
                Value::Words(w) => match w.first().and_then(|w| ENDS.iter().find(|e| e.0 == w)) {
                    Some(e) => out["ends"] = json!(e.1),
                    None => {
                        return no(
                            s,
                            "length is short, knee, calf, ankle, or metres from the waist (of a cape: the neck) down",
                        );
                    }
                },
                _ => match number(s, k, v)? {
                    n if (0.3..=1.4).contains(&n) => {
                        out["ends"] = Json::Null;
                        out["long"] = json!(n);
                    }
                    _ => {
                        return no(
                            s,
                            "length is 0.3 to 1.4 metres from the waist (of a cape: the neck) down, or short, knee, calf, ankle",
                        );
                    }
                },
            }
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
    if places.is_empty() {
        return Ok(vec![out]);
    }
    let on = |p: String| {
        let mut out = out.clone();
        out["on"] = p.into();
        out
    };
    Ok(places.into_iter().map(on).collect())
}

/// The line of a plate, which may name several places.
fn plate_line(said: &[Said], p: &Person, i: usize) -> Option<usize> {
    let nth = p.wear[..i].iter().filter(|w| w.kind == Kind::Plate).count();
    let lines = said.iter().filter(|s| s.words.first().is_some_and(|w| w == "plate"));
    let places = lines.flat_map(|s| s.words[1..].iter().filter(|w| !w.starts_with('#')).map(|_| s.line));
    places.into_iter().nth(nth)
}

/// Makes hair and clothes for the person of a Clay model that names any,
/// and puts them on.
pub fn dress(m: &mut Model) -> Result<(), String> {
    for f in &mut m.figures {
        dress(&mut f.model)?;
    }
    let Some(p) = person(m)? else { return Ok(()) };
    let Some(body) = &m.body else { return Ok(()) };
    let (mine, own) = (body.figure.clone(), body.colours);
    // Clothes of a bust are made for the whole person and then cut too.
    let mut who = voxel_human::parse(&body.words)?;
    let stand = who.bust.take();
    let f = match stand {
        Some(_) => std::sync::Arc::new(Figure::new(&who)),
        None => mine.clone(),
    };
    let bust = stand.map(|s| Bust::new(&f, s));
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
    let add = |out: &mut Outfit, s: &Shell, c: Vec3, (rough, metal): (f32, f32), same: bool| {
        let n = out.at.len() as u32;
        for v in &s.corners {
            out.at.push(v.at);
            out.normal.push(v.normal);
            out.joint.push(v.joint);
            out.weight.push(v.weight);
            out.paint.push(Paint {
                rgb: srgb(c * v.tint),
                rough,
                metal,
                ..Paint::default()
            });
        }
        let layer = out.layer.iter().rev().find(|l| **l < LOOSE).map_or(0, |l| l + !same as u32);
        out.layer.extend(s.faces.iter().map(|_| layer));
        out.faces.extend(s.faces.iter().map(|t| t.map(|i| i + n)));
    };
    let mut map = Map::new(&f);
    map.fine = true;
    if stand.is_none() {
        let posed = m.posed();
        map.stands = posed.body.as_ref().filter(|_| !m.poses.is_empty()).map(|b| b.moves(&posed));
    }
    let mut cloth = 0;
    for q in pieces(&p, &f, &all, &map)? {
        cloth += (!q.same && !q.fine) as u32;
        let first = out.layer.len();
        add(&mut out, &q.shell[0], q.look.colour.into(), (q.look.rough, q.look.metal), q.same);
        if q.fine {
            out.layer[first..].fill(FINE);
            continue;
        }
        if q.sole {
            out.soles.extend(out.layer.last());
        }
        let last = out.layer.last().copied();
        if let Some(l) = last {
            out.garments.resize(l as usize + 1, None);
            out.garments[l as usize] = p.wear[q.wear].garment(q.wear);
        }
        if let (true, Some(l)) = (q.trim, last) {
            out.trims.push(l);
        }
        if let (Some(i), Some(l)) = (q.plate, last) {
            let on = p.wear[i].on.unwrap_or(super::armour::Place::Chest).name();
            let line = m.dress.as_ref().and_then(|d| d.wear.as_ref()).and_then(|w| plate_line(w, &p, i));
            out.plates.push((l, on, line.unwrap_or(0)));
        }
    }
    out.cloth = out.layer.iter().filter(|l| **l < LOOSE).max().map_or(0, |l| l + 1);
    // Voxels are coarse: there hair leaves the eyes and the mouth free.
    let eye = f.find("eye_l").map_or(Vec3::ZERO, |j| f.joints[j].bound);
    let face = |at: Vec3| {
        let (low, side) = (at.y - eye.y, at.z.abs() / eye.z.abs());
        at.x > eye.x - 0.050 && (-0.17..0.030).contains(&low) && side < if low > -0.10 { 2.5 } else { 1.9 }
    };
    let made = bulk(&p, &f, &all, true)?;
    let hair = made.len() - (p.beard != super::hair::Beard::None) as usize;
    for (i, (c, shell)) in made.iter().enumerate() {
        let first = out.layer.len();
        add(&mut out, &shell[0], *c, (0.8, 0.0), false);
        for t in first..out.layer.len() {
            if i < hair && out.faces[t].iter().any(|v| face(out.at[*v as usize])) {
                out.layer[t] = LOOSE;
            }
        }
    }
    if p.hair != Hair::None {
        // Here no strands are painted on the skin under them.
        let skull = Skull::new(&f);
        add(
            &mut out,
            &under_helmet(&p, &skull, hair::scalp(&f, &skull)),
            colour(&p.hair_colour)?,
            (0.8, 0.0),
            false,
        );
        let long = p.hair_length.unwrap_or(p.hair.length());
        if !super::locks::made_of(p.hair) {
            let s = under_helmet(&p, &skull, hair::grow(&f, &skull, p.hair, long, 1));
            add(&mut out, &s, colour(&p.hair_colour)?, (0.5, 0.0), false);
        }
    }
    for (shell, c) in super::paint::features(&f, &all, &p)? {
        let n = out.layer.len();
        add(&mut out, &shell, c, (0.8, 0.0), false);
        out.layer[n..].fill(FINE);
    }
    let mut seen = corners(&mine);
    if let Some(b) = &bust {
        out.bust(b, cloth);
        seen.iter_mut().for_each(|c| c.at.y -= b.up);
    }
    out.tint = super::paint::complexion(&f, &seen, colour(&p.skin)?, &p)?
        .into_iter()
        .map(|c| {
            if c == super::paint::THROAT {
                voxel_clay::body::THROAT
            } else {
                srgb(c)
            }
        })
        .collect();
    // Skin that is well under cloth is not drawn.
    let worn: Vec<_> = p.wear.iter().map(|w| map.settled(w)).collect();
    out.hides = seen.iter().map(|c| worn.iter().any(|w| map.inside(w, c) > 0.02)).collect();
    put_on(m, out, p.covered());
    Ok(())
}
