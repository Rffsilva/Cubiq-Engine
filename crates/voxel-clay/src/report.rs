//! What a model looks like, in words and numbers: for an agent that has
//! no picture, or that wants to be sure. Counts the parts, finds pieces
//! that float, hide or are too thin, and draws it with letters.

use std::collections::BTreeMap;
use std::fmt::Write;

use glam::Vec3;

use crate::compare::lab;
use crate::draw::{View, seen, seen_solid};
use crate::field::Field;
use crate::mesh::{Mesh, spread};
use crate::model::{Item, Model, Op, to_hex};
use crate::shape::Shape;
use crate::typical;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    /// Not what was asked for.
    Wrong,
    /// Likely a mistake.
    Check,
    /// Good to know.
    Note,
}

#[derive(Clone, Debug)]
pub struct Problem {
    pub weight: Weight,
    /// A short name that stays the same: "count", "floating", "hidden".
    pub kind: &'static str,
    pub text: String,
    /// Line in the text, 0 if it is about the whole.
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct PartSeen {
    pub name: String,
    pub parent: String,
    pub lo: Vec3,
    pub hi: Vec3,
    /// Share of all that is seen from around.
    pub share: f32,
    pub colour: Vec3,
    pub shapes: usize,
}

/// How many there are of a kind of part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    pub what: String,
    /// A tail of three parts on each other is one tail...
    pub many: usize,
    /// ...in three pieces.
    pub pieces: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub name: String,
    pub size: Vec3,
    pub faces: usize,
    pub parts: Vec<PartSeen>,
    pub counts: Vec<Count>,
    pub problems: Vec<Problem>,
    /// Colour and its share of what is seen.
    pub colours: Vec<(Vec3, f32)>,
    /// 0 to 1: how alike the left and right halves are.
    pub even: f32,
    pub front: String,
    pub side: String,
    pub facts: Vec<String>,
}

/// What each letter picture is made of, part by part.
const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Looks at a finished mesh. `names` are the names of its parts; `model`
/// is what it came from, if it was written in Clay.
pub fn report(m: &Mesh, names: &[String], model: Option<&Model>) -> Report {
    let mut r = Report {
        name: model.map(|m| m.name.clone()).unwrap_or_default(),
        faces: m.faces.len(),
        ..Report::default()
    };
    if m.faces.is_empty() {
        let text = "nothing was built: there is no shape that adds anything".into();
        r.problems.push(Problem {
            weight: Weight::Wrong,
            kind: "empty",
            text,
            line: 0,
        });
        return r;
    }
    let (lo, hi) = m.bounds();
    r.size = hi - lo;
    let big = r.size.max_element();

    // From all around: which faces can be seen, and how much of each.
    let mut sights = Vec::new();
    for pitch in [-35.0, 5.0, 45.0] {
        for k in 0..6 {
            sights.push((k as f32 * 60.0 + pitch, pitch));
        }
    }
    sights.extend([(0.0, 89.0), (0.0, -89.0)]);
    let mut pixels = vec![0u32; m.faces.len()];
    let glass = m.paint.iter().any(|p| p.clear > 0.0);
    for (yaw, pitch) in sights {
        let view = View {
            width: 360,
            height: 360,
            yaw,
            pitch,
            ground: false,
            ..View::default()
        };
        let first = seen(m, &view);
        // What is behind glass can be seen too.
        let behind = if glass { seen_solid(m, &view) } else { vec![] };
        for (i, f) in first.iter().enumerate() {
            if *f != u32::MAX {
                pixels[*f as usize] += 1;
            }
            if let Some(b) = behind.get(i).filter(|b| **b != u32::MAX && *b != f) {
                pixels[*b as usize] += 1;
            }
        }
    }
    let all = pixels.iter().map(|p| *p as f32).sum::<f32>().max(1.0);

    let n = names.len();
    let mut boxes = vec![(Vec3::MAX, Vec3::MIN); n];
    let mut share = vec![0.0f32; n];
    let mut tint = vec![Vec3::ZERO; n];
    let mut bins: BTreeMap<[i32; 3], (Vec3, f32)> = BTreeMap::new();
    for (i, f) in m.faces.iter().enumerate() {
        let p = m.part[i] as usize;
        if p < n {
            for c in m.corners(i) {
                boxes[p] = (boxes[p].0.min(c), boxes[p].1.max(c));
            }
        }
        let w = pixels[i] as f32 / all;
        let c = f.iter().map(|v| m.paint[*v as usize].rgb).sum::<Vec3>() / 3.0;
        if p < n {
            share[p] += w;
            tint[p] += c * w;
        }
        if w > 0.0 {
            let b = bins.entry((c * 24.0).round().as_ivec3().to_array()).or_default();
            b.0 += c * w;
            b.1 += w;
        }
    }
    r.colours = palette(bins.into_values().map(|(c, w)| (c / w, w)).collect(), 8);
    for i in 0..n {
        let part = model.map(|m| &m.parts[i]);
        r.parts.push(PartSeen {
            name: names[i].clone(),
            parent: part.and_then(|p| p.parent).map(|p| names[p].clone()).unwrap_or_default(),
            lo: boxes[i].0,
            hi: boxes[i].1,
            share: share[i],
            colour: if share[i] > 0.0 { tint[i] / share[i] } else { Vec3::ZERO },
            shapes: model.map_or(1, |m| m.items.iter().filter(|t| t.part == i && t.op == Op::Add).count()),
        });
    }

    r.even = evenness(m);
    // The same letter for a part's copies on both sides.
    let stem = |i: usize| model.map_or(names[i].as_str(), |m| m.parts[i].stem.as_str());
    let mut kinds: Vec<(String, f32)> = Vec::new();
    for i in 0..n {
        match kinds.iter_mut().find(|k| k.0 == stem(i)) {
            Some(k) => k.1 += share[i],
            None => kinds.push((stem(i).to_string(), share[i])),
        }
    }
    kinds.sort_by(|a, b| b.1.total_cmp(&a.1));
    let letter = |f: u32| -> char {
        let p = m.part[f as usize] as usize;
        if p >= n {
            return '#';
        }
        kinds
            .iter()
            .position(|k| k.0 == stem(p))
            .and_then(|k| LETTERS.get(k))
            .map_or('+', |c| *c as char)
    };
    r.front = letters(m, 0.0, &letter);
    r.side = letters(m, 90.0, &letter);
    let key: Vec<String> = kinds
        .iter()
        .take(LETTERS.len())
        .enumerate()
        .filter(|(_, k)| k.1 > 0.0)
        .map(|(i, k)| format!("{}={}", LETTERS[i] as char, k.0))
        .collect();
    r.facts.push(format!("letters: {}", key.join(" ")));

    // Who stands in it is measured as its own shapes.
    let flat = model.map(Model::flat);
    if let Some(model) = flat.as_ref() {
        counts(&mut r, model);
        like_real(&mut r, m, model);
        floating(&mut r, m, model, big);
        loose(&mut r, m, model, big);
        hidden(&mut r, model);
        buried(&mut r, model, big);
        thin(&mut r, model, big);
        torn(&mut r, model);
        clashes(&mut r, m, model, big);
        under_cloth(&mut r, model);
        contrast(&mut r, model);
        proportions(&mut r, model);
        stands(&mut r, m, model);
        for n in &model.notes {
            r.problems.push(Problem {
                weight: Weight::Note,
                kind: "note",
                text: n.clone(),
                line: 0,
            });
        }
    }
    r.problems.sort_by_key(|p| p.weight);
    r
}

/// The same for a model shown by a drawing of its own, whose shapes are not
/// those of the text: only what the drawing and the text's parts say.
pub fn report_drawn(m: &Mesh, names: &[String], model: &Model) -> Report {
    let mut r = report(m, names, None);
    r.name = model.name.clone();
    counts(&mut r, model);
    r
}

/// Where it differs from real things of its kind: the kind the text names
/// with `meant kind=`, or the one that the model is called after.
fn like_real(r: &mut Report, m: &Mesh, model: &Model) {
    let kind = match &model.kind {
        Some(k) => typical::kind(k),
        // A person's proportions come from a real body already.
        None if model.body.is_some() || !model.figures.is_empty() => None,
        None => typical::kind(&model.name),
    };
    let Some((kind, me)) = kind.and_then(|k| Some((k, typical::measure(m)?))) else {
        return;
    };
    let off = kind.unlike(&me);
    if off.is_empty() {
        r.facts.push(format!("measures like {} real models of: {}", kind.models, kind.name));
        return;
    }
    let (weight, end) = match model.kind {
        Some(_) => (Weight::Check, ""),
        None => (Weight::Note, " Fine if that is meant."),
    };
    r.problems.push(Problem {
        weight,
        kind: "proportions",
        text: format!("unlike {} real models of '{}': {}.{end}", kind.models, kind.name, off.join("; ")),
        line: 0,
    });
}

/// "arm3" is one more arm, "head_jaw" is a jaw, "wheel_rear" a wheel.
fn is_a(stem: &str, what: &str) -> bool {
    let s = stem.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
    s == what
        || stem == what
        || s.strip_suffix(what).is_some_and(|r| r.ends_with('_'))
        || s.strip_prefix(what).is_some_and(|r| r.starts_with('_'))
}

fn counts(r: &mut Report, m: &Model) {
    let n = m.parts.len();
    // A part with nothing on it, nor on its own parts, is not there.
    let mut there = vec![false; n];
    for t in m.items.iter().filter(|t| t.op == Op::Add) {
        there[t.part] = true;
    }
    for i in (0..n).rev() {
        if let (true, Some(p)) = (there[i], m.parts[i].parent) {
            there[p] = true;
        }
    }
    // The second piece of a tail is not a second tail.
    let count = |what: &str| -> usize {
        let mut under = vec![false; n];
        let mut k = 0;
        for i in 0..n {
            let above = m.parts[i].parent.is_some_and(|p| under[p]);
            let me = is_a(&m.parts[i].stem, what);
            under[i] = above || me;
            k += (me && !above && there[i]) as usize;
        }
        k
    };
    // But a chain of five links may be meant as five.
    let base = |i: usize| {
        let s = m.parts[i].stem.trim_end_matches(|c: char| c.is_ascii_digit());
        s.trim_end_matches('_')
    };
    let pieces = |what: &str| (0..n).filter(|i| there[*i] && base(*i) == what).count();
    let mut by: Vec<Count> = Vec::new();
    for i in 0..n {
        let what = base(i);
        if there[i] && !by.iter().any(|b| b.what == what) {
            by.push(Count {
                what: what.to_string(),
                many: count(what),
                pieces: pieces(what),
            });
        }
    }
    for (what, want) in &m.meant {
        let (have, all) = (count(what), pieces(what));
        if have == *want || all == *want {
            continue;
        }
        let text = if have == 0 {
            format!("meant {want} x {what}, but no part has that name. Add `part {what} on ...`, or name the parts you have '{what}'.")
        } else if all > have {
            format!(
                "meant {want} x {what}, but there are {have}, in {all} pieces that hang on each other. Add or take away parts named '{what}'."
            )
        } else {
            format!("meant {want} x {what}, but there are {have}. Change `copies=` or `pair`, or add or take away parts named '{what}'.")
        };
        r.problems.push(Problem {
            weight: Weight::Wrong,
            kind: "count",
            text,
            line: 0,
        });
    }
    r.counts = by;
}

/// Corners of each part's faces, at most `most` of them, evenly picked.
fn corners(m: &Mesh, parts: usize, most: usize) -> Vec<Vec<Vec3>> {
    let mut out = vec![Vec::new(); parts];
    for (i, p) in m.part.iter().enumerate() {
        if let Some(o) = out.get_mut(*p as usize) {
            o.push(m.corners(i).iter().sum::<Vec3>() / 3.0);
        }
    }
    for o in &mut out {
        let step = o.len().div_ceil(most).max(1);
        *o = o.iter().step_by(step).copied().collect();
    }
    out
}

/// How deep `p` is in (less than 0) or how far from (more) a part's shapes.
fn to_part(m: &Model, items: &[usize], p: Vec3, near: f32) -> f32 {
    let mut d = near;
    for i in items {
        let t = &m.items[*i];
        let (lo, hi) = t.bounds();
        if (lo - p).max(p - hi).max(Vec3::ZERO).length() < d {
            d = d.min(t.distance(p));
        }
    }
    d
}

fn shapes_of(m: &Model) -> Vec<Vec<usize>> {
    let mut by = vec![Vec::new(); m.parts.len()];
    for (i, t) in m.items.iter().enumerate().filter(|t| t.1.op == Op::Add) {
        by[t.part].push(i);
    }
    by
}

fn floating(r: &mut Report, mesh: &Mesh, m: &Model, big: f32) {
    let by = shapes_of(m);
    let n = m.parts.len();
    let at = corners(mesh, n, 400);
    let gap = big * 0.004;
    let reach = big * 0.5;
    let mut pairs = Vec::new();
    for a in 0..n {
        for b in 0..n {
            let near = |x: usize, y: usize| {
                (r.parts[x].lo - r.parts[y].hi)
                    .max(r.parts[y].lo - r.parts[x].hi)
                    .max(Vec3::ZERO)
                    .length()
            };
            if a != b && !by[b].is_empty() && !at[a].is_empty() && near(a, b) < reach {
                pairs.push((a, b));
            }
        }
    }
    // Also from inside: where two parts join there is no surface.
    let inner: Vec<Vec<Vec3>> = (0..n)
        .map(|i| {
            let shapes = by[i].iter().flat_map(|k| {
                let t = &m.items[*k];
                match &t.shape {
                    crate::shape::Shape::Tube { stops, .. } => stops.iter().map(|s| t.frame.transform_point3(s.at)).collect(),
                    s => {
                        let (a, b) = s.bounds();
                        vec![t.frame.transform_point3((a + b) * 0.5)]
                    }
                }
            });
            shapes
                .chain([m.parts[i].joint()])
                .filter(|p| to_part(m, &by[i], *p, gap) < gap)
                .collect()
        })
        .collect();
    let far = spread(pairs, |(a, b)| {
        (
            a,
            b,
            at[a].iter().chain(&inner[a]).fold(reach, |d, p| d.min(to_part(m, &by[b], *p, d))),
        )
    });
    let mut set: Vec<usize> = (0..n).collect();
    fn top(s: &mut [usize], i: usize) -> usize {
        let mut i = i;
        while s[i] != i {
            s[i] = s[s[i]];
            i = s[i];
        }
        i
    }
    // A real body is one, also where cloth hides its skin.
    let mut body = (0..n).filter(|p| by[*p].iter().any(|k| m.items[*k].word == crate::body::WORD));
    if let Some(first) = body.next() {
        body.for_each(|p| set[p] = first);
    }
    for (a, b, d) in &far {
        if *d < gap {
            let (a, b) = (top(&mut set, *a), top(&mut set, *b));
            set[a] = b;
        }
    }
    let mut size: BTreeMap<usize, f32> = BTreeMap::new();
    for i in 0..n {
        *size.entry(top(&mut set, i)).or_default() += r.parts[i].share;
    }
    let Some(main) = size.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|s| *s.0) else {
        return;
    };
    for i in 0..n {
        let mine = top(&mut set, i);
        if mine == main || at[i].is_empty() {
            continue;
        }
        // Speak of a loose group once, by its first part.
        if (0..i).any(|k| !at[k].is_empty() && top(&mut set, k) == mine) {
            continue;
        }
        let with = (i + 1..n).filter(|k| !at[*k].is_empty() && top(&mut set, *k) == mine).count();
        // Things may stand beside each other on the ground.
        let low = (i..n)
            .filter(|k| !at[*k].is_empty() && top(&mut set.clone(), *k) == mine)
            .map(|k| r.parts[k].lo.y)
            .fold(f32::MAX, f32::min);
        if low < mesh.bounds().0.y + big * 0.02 {
            continue;
        }
        let near = far
            .iter()
            .filter(|f| top(&mut set.clone(), f.0) == mine && top(&mut set.clone(), f.1) == main)
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let and = if with > 0 {
            format!(" (and {with} parts on it)")
        } else {
            String::new()
        };
        let text = match near {
            Some((_, b, d)) => format!(
                "'{}'{and} touches nothing: {:.3} m from '{}'. Move it closer, unless it should float.",
                m.parts[i].name, d, m.parts[*b].name
            ),
            None => format!("'{}'{and} touches nothing and is far from the rest.", m.parts[i].name),
        };
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "floating",
            text,
            line: m.parts[i].line,
        });
    }
}

fn hidden(r: &mut Report, m: &Model) {
    for (i, p) in m.parts.iter().enumerate() {
        // A real body's own pieces are where they belong.
        let has = m
            .items
            .iter()
            .any(|t| t.part == i && t.op == Op::Add && t.word != crate::body::WORD);
        if has && r.parts[i].share <= 0.0 {
            let text = format!(
                "'{}' cannot be seen from anywhere: it is inside something, or cut away. Move it out or make it bigger.",
                p.name
            );
            // A body under armour is meant to be covered.
            let holds = m.parts.iter().any(|q| q.parent == Some(i));
            r.problems.push(Problem {
                weight: if holds { Weight::Note } else { Weight::Check },
                kind: "hidden",
                text,
                line: p.line,
            });
        }
    }
}

/// Places on a shape's own surface.
fn skin_of(t: &Item) -> Vec<Vec3> {
    let (a, b) = t.shape.bounds();
    let (mid, half) = ((a + b) * 0.5, (b - a) * 0.5);
    let tube = |s: &crate::shape::Stop| t.frame.transform_point3(s.at);
    let from: Vec<Vec3> = match &t.shape {
        Shape::Tube { stops, .. } => {
            let step = stops.len().div_ceil(12);
            stops.iter().step_by(step).chain(stops.last()).map(tube).collect()
        }
        _ => vec![t.frame.transform_point3(mid)],
    };
    let e = (half.min_element() * t.stretch * 0.01).max(1e-6);
    let far = half.max_element() * t.frame.matrix3.x_axis.length() * 2.0;
    let mut out = Vec::new();
    for p in from {
        for k in 0..26 {
            // Evenly all around.
            let y = 1.0 - (k as f32 + 0.5) / 13.0;
            let (s, c) = (k as f32 * 2.399_963).sin_cos();
            let r = (1.0 - y * y).sqrt();
            let mut q = p + t
                .frame
                .transform_vector3(Vec3::new(r * c, y, r * s) * half.max(Vec3::splat(e)) * 1.2);
            for _ in 0..12 {
                let d = t.distance(q);
                if d.abs() < e {
                    break;
                }
                let way = [Vec3::X, Vec3::Y, Vec3::Z].map(|v| t.distance(q + v * e) - t.distance(q - v * e));
                q -= Vec3::from(way).normalize_or_zero() * d.clamp(-far, far) * 0.9;
            }
            if t.distance(q).abs() < e * 4.0 {
                out.push(q);
            }
        }
    }
    out
}

/// Shapes that sank wholly into others, and strokes, paint and cuts that
/// come to no surface: they do nothing, and it is easy not to notice.
fn buried(r: &mut Report, m: &Model, big: f32) {
    if m.items.len() > 1500 {
        return;
    }
    let f = Field::new(m);
    let deep = big * 5e-4;
    let mut group = vec![vec![]; m.items.len()];
    for (g, x) in f.groups.iter().enumerate() {
        x.items.iter().for_each(|i| group[*i].push(g));
    }
    let body = |t: &Item| t.word == crate::body::WORD;
    let list: Vec<usize> = (0..m.items.len()).filter(|i| !body(&m.items[*i])).collect();
    // On a real person the strokes work the body, not these shapes.
    let person = |t: &Item| m.items.iter().any(|x| x.part == t.part && body(x));
    // For each shape: does it do nothing, and what covers it?
    let lost: Vec<bool> = spread(list.clone(), |i| {
        let t = &m.items[i];
        match t.op {
            Op::Add => {
                // What is blended in swells what covers it; a part nobody
                // sees has been told already.
                if t.blend > 0.0 || r.parts[t.part].share <= 0.0 || m.parts[t.part].melt > 0.0 {
                    return false;
                }
                let at = skin_of(t);
                // Within others by their own measure, and no cut opens them.
                let within = |p: &Vec3| {
                    let mut all = m.items.iter().enumerate();
                    all.any(|(k, o)| k != i && o.op == Op::Add && o.distance_within(*p, big) < -deep) && f.solid(*p, big) < -deep
                };
                if at.is_empty() || !at.iter().all(within) {
                    return false;
                }
                // Filling of the same colour as what covers it is no loss.
                let over = m.items.iter().enumerate().filter(|(k, o)| *k != i && o.op == Op::Add);
                let over = over.min_by(|a, b| a.1.distance(at[0]).total_cmp(&b.1.distance(at[0])));
                over.is_some_and(|o| (m.colours[o.1.colour].rgb - m.colours[t.colour].rgb).abs().max_element() > 0.06)
            }
            Op::Keep => false,
            _ if person(t) => false,
            _ if group[i].iter().any(|g| f.reaches(&f.groups[*g], i)) => false,
            // A notch may be too narrow to have been felt: is any skin in it?
            Op::Cut => !group[i].iter().any(|g| {
                let on = |k: &&usize| **k != i && m.items[**k].op == Op::Add;
                f.groups[*g]
                    .items
                    .iter()
                    .filter(on)
                    .any(|k| skin_of(&m.items[*k]).iter().any(|p| t.distance(*p) < 0.0))
            }),
            _ => true,
        }
    });
    let mut lines: BTreeMap<(usize, bool), (usize, usize)> = BTreeMap::new();
    for (i, gone) in list.iter().zip(&lost) {
        let t = &m.items[*i];
        // What a ready-made piece hides in itself is its own matter.
        let whole = |w: u32| {
            list.iter()
                .zip(&lost)
                .all(|(k, l)| m.items[*k].within.first() != Some(&w) || m.items[*k].op != Op::Add || *l)
        };
        if !gone || t.within.first().is_some_and(|w| t.op != Op::Add || !whole(*w)) {
            continue;
        }
        let e = lines.entry((t.line, t.op == Op::Add)).or_insert((0, *i));
        e.0 += 1;
    }
    let mut told = 0;
    for ((line, adds), (n, i)) in lines {
        let t = &m.items[i];
        let part = &m.parts[t.part].name;
        let all = m.items.iter().filter(|o| o.line == line && (o.op == Op::Add) == adds).count();
        // One leaf of many may well be hidden by the rest.
        if line == 0 || n * 4 < all || told >= 12 {
            continue;
        }
        told += 1;
        let (a, b) = f.lies(i).bounds();
        let mid = (a + b) * 0.5;
        let some = if all > n {
            format!("{n} of the {all} shapes of this line: ")
        } else {
            String::new()
        };
        let text = if adds {
            format!(
                "{some}the {} in '{part}' is wholly inside something else and cannot be seen, near {}. Move it out until it stands proud, or lay it on the skin with `inlay`.",
                t.word,
                place(mid)
            )
        } else {
            let what = match t.op {
                _ if t.lay == crate::model::Lay::Line => format!("the {}", t.word),
                _ if t.lay.is_pane() => "the inlay".to_string(),
                Op::Cut => "the cut".to_string(),
                Op::Paint => "the paint".to_string(),
                Op::Press(by) if by < 0.0 => "the dent".to_string(),
                _ => "the raise".to_string(),
            };
            format!(
                "{some}{what} in '{part}' touches no surface of that part, near {}, so it does nothing. It only works on what stands above it in the same part.",
                place(mid)
            )
        };
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: if adds { "buried" } else { "misses" },
            text,
            line,
        });
    }
}

/// Shapes thinner than what the model is drawn with.
fn thin(r: &mut Report, m: &Model, big: f32) {
    let field = Field::new(m);
    // As voxels it is thinner than a third of one, unless it is only for
    // the smooth look.
    let voxel = if m.smooth { 0.0 } else { (big / 512.0).max(1.0 / 64.0) };
    let mut worst: BTreeMap<usize, (f32, f32, bool, &str, String)> = BTreeMap::new();
    for g in &field.groups {
        let finest = crate::mesh::finest(&field, g);
        for t in g.items.iter().map(|i| &m.items[*i]).filter(|t| t.op == Op::Add) {
            if matches!(t.shape, Shape::Skin(_)) {
                continue;
            }
            let w = 2.0
                * match &t.shape {
                    Shape::Tube { stops, .. } => stops.iter().map(|s| s.wide.min(s.thin)).fold(0.0, f32::max) * t.stretch,
                    s => s.thinnest() * 0.5 * t.stretch,
                };
            // A flat or straight one on its own gets faces as fine as it is thin.
            let (a, b) = t.shape.bounds();
            let own = g.items.len() == 1 && (b - a).min_element() * t.stretch < w * 3.0;
            let face = if own { 0.0 } else { finest };
            let least = face.max(voxel * 0.3);
            if w < least {
                let e = worst
                    .entry(t.line)
                    .or_insert((w, least, w < face, t.word, m.parts[t.part].name.clone()));
                if w < e.0 {
                    (e.0, e.1, e.2) = (w, least, w < face);
                }
            }
        }
    }
    let (gone, fine): (Vec<_>, Vec<_>) = worst.into_iter().partition(|w| w.1.2);
    for (line, (w, least, _, word, part)) in gone.into_iter().take(6) {
        let text = format!(
            "the {word} in '{part}' is only {:.1} mm thick on a model of {big:.2} m: it may break up or vanish. Make it at least {:.1} mm.",
            w * 1000.0,
            least * 1000.0
        );
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "thin",
            text,
            line,
        });
    }
    // One word is enough on what only voxels cannot show.
    if let Some((line, (_, least, ..))) = fine.iter().min_by(|a, b| a.1.0.total_cmp(&b.1.0)) {
        let lines: Vec<String> = fine.iter().take(12).map(|l| l.0.to_string()).collect();
        r.problems.push(Problem {
            weight: Weight::Note,
            kind: "thin",
            text: format!(
                "fine as faces, but in voxels of 1/64 m these may break up, being under {:.1} mm: the shapes of line {}{}.",
                least * 1000.0,
                lines.join(", "),
                if fine.len() > 12 { " and more" } else { "" }
            ),
            line: *line,
        });
    }
}

/// A way from inside one shape to inside the other that stays in both, or
/// nearly: they touch.
fn touch(a: &Item, b: &Item, gap: f32) -> bool {
    let ((al, ah), (bl, bh)) = (a.bounds(), b.bounds());
    let (lo, hi) = (al.max(bl) - gap, ah.min(bh) + gap);
    if (lo - hi).max_element() > 0.0 {
        return false;
    }
    let step = |t: &Item, p: Vec3| {
        let d = t.distance(p);
        if d < gap * 0.5 {
            return (d, p);
        }
        let e = (d * 0.01).max(gap * 0.02);
        let s = [Vec3::X, Vec3::Y, Vec3::Z].map(|v| t.distance(p + v * e) - t.distance(p - v * e));
        (d, p - Vec3::from(s).normalize_or_zero() * (d - gap * 0.25))
    };
    (0..27).any(|i| {
        let at = Vec3::new((i % 3) as f32, (i / 3 % 3) as f32, (i / 9) as f32) * 0.4 + 0.1;
        let mut p = lo + (hi - lo) * at;
        for _ in 0..24 {
            let (_, q) = step(a, p);
            let (d, q) = step(b, q);
            if d < gap && a.distance(q) < gap {
                return true;
            }
            p = q;
        }
        false
    })
}

/// Loose shapes in a part that itself hangs on the rest.
fn loose(r: &mut Report, mesh: &Mesh, m: &Model, big: f32) {
    let items: Vec<&Item> = m.items.iter().filter(|t| t.op == Op::Add).collect();
    // Strewn leaves and the like: too many to look at one by one.
    if items.len() > 1500 {
        return;
    }
    let gap = big * 0.004;
    // What a person wears and its hair lie on the skin, not in it.
    let slack = |a: &Item, b: &Item| {
        let body = |t: &Item| t.word == crate::body::WORD;
        // What melts together reaches a little further.
        let gap = gap + a.blend.max(b.blend) * 0.25;
        if body(a) != body(b) { gap.max(0.05) } else { gap }
    };
    let boxes: Vec<(Vec3, Vec3)> = items.iter().map(|t| t.bounds()).collect();
    let mut set: Vec<usize> = (0..items.len()).collect();
    fn top(s: &[usize], mut i: usize) -> usize {
        while s[i] != i {
            i = s[i];
        }
        i
    }
    for a in 0..items.len() {
        for b in 0..a {
            let far = slack(items[a], items[b]);
            if (boxes[a].0 - boxes[b].1).max(boxes[b].0 - boxes[a].1).max_element() > far {
                continue;
            }
            let (x, y) = (top(&set, a), top(&set, b));
            let person = items[a].word == crate::body::WORD && items[b].word == crate::body::WORD;
            if x != y && (person || touch(items[a], items[b], far)) {
                set[x] = y;
            }
        }
    }
    let bulk = |i: usize| {
        let s = boxes[i].1 - boxes[i].0;
        s.x * s.y + s.y * s.z + s.z * s.x
    };
    let mut size: BTreeMap<usize, (f32, f32)> = BTreeMap::new();
    for i in 0..items.len() {
        let e = size.entry(top(&set, i)).or_insert((0.0, f32::MAX));
        e.0 += bulk(i);
        e.1 = e.1.min(boxes[i].0.y);
    }
    let Some(main) = size.iter().max_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|s| *s.0) else {
        return;
    };
    let ground = mesh.bounds().0.y + big * 0.02;
    let mut lines: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    for (i, t) in items.iter().enumerate() {
        let e = lines.entry(t.line).or_insert((0, i));
        let k = top(&set, i);
        // A part that is loose as a whole has been told already.
        let held = items.iter().enumerate().any(|(j, o)| o.part == t.part && top(&set, j) == main);
        if k != main && size[&k].1 > ground && held {
            if e.0 == 0 {
                e.1 = i;
            }
            e.0 += 1;
        }
    }
    for (line, (n, i)) in lines.into_iter().filter(|l| l.1.0 > 0).take(6) {
        let t = items[i];
        let all = items.iter().filter(|o| o.line == line).count();
        let who = match (n, all) {
            (1, 1) => format!("the {} in '{}' touches", t.word, m.parts[t.part].name),
            _ => format!(
                "{n} of the {all} shapes of this line (a {} in '{}') touch",
                t.word, m.parts[t.part].name
            ),
        };
        let mid = (boxes[i].0 + boxes[i].1) * 0.5;
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "floating",
            text: format!(
                "{who} nothing that holds on to the rest, near {:.2},{:.2},{:.2}. Move it closer, unless it should float.",
                mid.x, mid.y, mid.z
            ),
            line,
        });
    }
}

/// Cuts that come out again on the far side: through one wall of something
/// hollow and the next too, or only just through.
fn torn(r: &mut Report, m: &Model) {
    let mut told: Vec<usize> = Vec::new();
    for (k, cut) in m.items.iter().enumerate() {
        // A pipe's own bore, and rows of holes in a thin sheet, are meant.
        if cut.op != Op::Cut || cut.depth > 0.0 || told.contains(&cut.line) || told.len() >= 6 {
            continue;
        }
        let adds: Vec<&Item> = m.items[..k]
            .iter()
            .filter(|o| o.op == Op::Add && o.part == cut.part && cut.within.iter().all(|w| o.within.contains(w)))
            .collect();
        if adds.iter().any(|o| o.line == cut.line) {
            continue;
        }
        let carved: Vec<&Item> = m.items[..k].iter().filter(|o| o.op == Op::Cut && o.part == cut.part).collect();
        let solid = |p: Vec3| {
            adds.iter().any(|o| {
                let d = o.shape.distance(o.back.transform_point3(p)) * o.stretch;
                d < 0.0 && (o.hollow <= 0.0 || d > -o.hollow)
            }) && !carved.iter().any(|o| o.line != cut.line && o.distance(p) < 0.0)
        };
        let (lo, hi) = cut.shape.bounds();
        let mid = (lo + hi) * 0.5;
        // Rings and bent tubes have nothing in their middle.
        if cut.shape.distance(mid) > 0.0 {
            continue;
        }
        for axis in 0..3 {
            let n = 160;
            let at = |i: usize| {
                let mut p = mid;
                p[axis] = lo[axis] + (hi - lo)[axis] * (i as f32 + 0.5) / n as f32;
                cut.frame.transform_point3(p)
            };
            let full: Vec<bool> = (0..n).map(|i| solid(at(i))).collect();
            // Stretches of solid along the cut, by their first and last step.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for i in (0..n).filter(|i| full[*i]) {
                match runs.last_mut() {
                    Some(l) if l.1 + 1 == i => l.1 = i,
                    _ => runs.push((i, i)),
                }
            }
            let (Some(first), Some(last)) = (runs.first(), runs.last()) else {
                continue;
            };
            let (before, after) = (first.0, n - 1 - last.1);
            let long = last.1 - first.0 + 1;
            // It goes in from outside on one side, and out on the other.
            if before == 0 || after == 0 {
                continue;
            }
            let wide = (0..3)
                .filter(|a| *a != axis)
                .map(|a| (hi - lo)[a] * cut.stretch)
                .fold(f32::MAX, f32::min);
            let deep = long as f32 / n as f32 * at(0).distance(at(n - 1));
            let two = runs.len() > 1 && runs[1].0 - runs[0].1 > n / 20;
            let barely = deep > wide * 0.5 && before.min(after) * 8 < long && before.max(after) > before.min(after) * 3;
            if two || barely {
                let p = at(if before < after || two { last.1 } else { first.0 });
                let how = if two {
                    "through a second wall behind the first"
                } else {
                    "just out on the far side"
                };
                r.problems.push(Problem {
                    weight: Weight::Check,
                    kind: "torn",
                    text: format!(
                        "this cut goes right through '{}' and {how}, near {:.2},{:.2},{:.2}. Make it shorter if only one opening is meant.",
                        m.parts[cut.part].name, p.x, p.y, p.z
                    ),
                    line: cut.line,
                });
                told.push(cut.line);
                break;
            }
        }
    }
}

/// Parts that run through others they do not hang on.
/// Things made from shapes on somebody's body that the clothes hide or cut
/// through: plates over a thigh or a shoulder, badges.
fn under_cloth(r: &mut Report, model: &Model) {
    let posed = model.posed();
    let m = &posed;
    let Some(body) = &m.body else { return };
    let cloths = body.soft_cloths(m);
    if cloths.is_empty() {
        return;
    }
    for (layer, name, line) in body.outfit.iter().flat_map(|o| &o.plates) {
        let (share, deep) = body.plate_under(m, *layer, &cloths);
        // Wholly covered is a plate under a coat.
        if (0.10..0.85).contains(&share) {
            r.problems.push(Problem {
                weight: Weight::Check,
                kind: "under cloth",
                text: format!(
                    "cloth cuts through the plate on the {name}: {:.0}% of it is under the cloth, up to {deep:.3} m deep. Write the cloth after the plate to hang it over, or make it closer or shorter (cut=tight, flare=, length=).",
                    share * 100.0
                ),
                line: *line,
            });
        }
    }
    let real: Vec<bool> = (0..m.parts.len())
        .map(|p| m.items.iter().any(|i| i.part == p && i.word == crate::body::WORD))
        .collect();
    // What is held stands clear or not as the hand does.
    let on_body = |mut p: usize| loop {
        if m.parts[p].cling || m.parts[p].stem == "hand" {
            return false;
        }
        if real[p] {
            return true;
        }
        match m.parts[p].parent {
            Some(up) => p = up,
            None => return false,
        }
    };
    // By part: places on the outside of its shapes, how many are under the
    // cloth, how deep, and the first line.
    let mut found: BTreeMap<usize, (usize, usize, f32, usize)> = BTreeMap::new();
    let list: Vec<&Item> = m
        .items
        .iter()
        .filter(|i| i.op == Op::Add && i.word != crate::body::WORD && on_body(i.part))
        .collect();
    let places = body.figure.posed(&body.moves(m)).0;
    let skins = body.skins(m, &places);
    let skin = |k: usize, p: Vec3| {
        let near = skins[k].1.nearest_within(p, 0.10);
        near.map_or(1.0, |(d, f, _)| {
            let v = skins[k].0[f].map(|i| places[i as usize]);
            let out = (v[1] - v[0]).cross(v[2] - v[0]);
            if (p - v[0]).dot(out) < 0.0 { -d } else { d }
        })
    };
    let all = spread(list, |i| {
        let k = crate::body::limb(m, i.part);
        let mut out = (0, 0, 0.0f32);
        for p in skin_of(i) {
            // Only the side that looks away from the body, under the piece
            // that hides it most.
            let Some(away) = crate::body::away(&skins[k], &places, p) else {
                continue;
            };
            if i.distance(p + away * 0.004) <= 0.0 {
                continue;
            }
            let over = cloths.iter().filter_map(|c| c.1.lies(k, p, away, 0.05));
            let Some(up) = over.reduce(f32::min) else { continue };
            // What is sunk in the body itself is meant to be.
            if skin(k, p) < -0.004 {
                continue;
            }
            out.0 += 1;
            if up < -0.002 {
                out.1 += 1;
                out.2 = out.2.max(-up);
            }
        }
        (i.part, i.line, out)
    });
    for (part, line, (n, under, deep)) in all {
        let e = found.entry(part).or_insert((0, 0, 0.0, line));
        (e.0, e.1, e.2) = (e.0 + n, e.1 + under, e.2.max(deep));
    }
    for (part, (n, under, deep, line)) in found {
        let share = under as f32 / n.max(1) as f32;
        if under < 3 || share < 0.15 {
            continue;
        }
        let name = &m.parts[part].name;
        let how = if share > 0.85 {
            format!("'{name}' is almost all under the clothes")
        } else {
            format!("cloth cuts through '{name}': {:.0}% of its outside is under it", share * 100.0)
        };
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "under cloth",
            text: format!(
                "{how}, up to {:.3} m deep. Move it out by that much, write `cling` after its part to lay it on the cloth, or make the cloth closer (loose=, cut=tight).",
                deep
            ),
            line,
        });
    }
}

fn clashes(r: &mut Report, mesh: &Mesh, m: &Model, big: f32) {
    let by = shapes_of(m);
    let n = m.parts.len();
    let at = corners(mesh, n, 300);
    let up = |i: usize| m.parts[i].parent;
    let kin = |a: usize, b: usize| {
        let (pa, pb) = (up(a), up(b));
        pa == Some(b)
            || pb == Some(a)
            || (pa.is_some() && pa == pb)
            || pa.and_then(up) == Some(b)
            || pb.and_then(up) == Some(a)
            || (pa.is_some() && pa == pb.and_then(up))
            || (pb.is_some() && pb == pa.and_then(up))
    };
    let mut pairs = Vec::new();
    for a in 0..n {
        for b in 0..n {
            let apart = (r.parts[a].lo - r.parts[b].hi).max(r.parts[b].lo - r.parts[a].hi).max_element();
            if a != b && !kin(a, b) && at[a].len() > 8 && !by[b].is_empty() && apart < 0.0 {
                pairs.push((a, b));
            }
        }
    }
    let mut hits: Vec<(usize, usize, f32, f32)> = spread(pairs, |(a, b)| {
        let d: Vec<f32> = at[a].iter().map(|p| to_part(m, &by[b], *p, 0.0)).collect();
        let inside = d.iter().filter(|d| **d < -big * 0.012).count() as f32 / d.len() as f32;
        (a, b, inside, -d.iter().fold(0.0f32, |a, b| a.min(*b)))
    });
    hits.retain(|h| h.2 > 0.04);
    hits.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut told: Vec<(&str, &str)> = Vec::new();
    for (a, b, share, deep) in hits {
        let (sa, sb) = (m.parts[a].stem.as_str(), m.parts[b].stem.as_str());
        if told.contains(&(sa, sb)) || told.contains(&(sb, sa)) || told.len() >= 6 {
            continue;
        }
        told.push((sa, sb));
        let text = format!(
            "'{}' runs into '{}': {:.0}% of it is inside, {:.3} m deep. Pose or move one of them if that is not meant.",
            m.parts[a].name,
            m.parts[b].name,
            share * 100.0,
            deep
        );
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "clash",
            text,
            line: m.parts[a].line,
        });
    }
}

fn contrast(r: &mut Report, m: &Model) {
    if m.style.get("mono") > 0.0 {
        return;
    }
    let light = |c: Vec3| lab(c).x;
    let ls: Vec<(f32, f32)> = r.colours.iter().map(|c| (light(c.0), c.1)).collect();
    let (lo, hi) = ls.iter().fold((f32::MAX, f32::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
    // A thing of one colour is meant to be so.
    let many = r
        .colours
        .iter()
        .any(|a| r.colours.iter().any(|b| (lab(a.0) - lab(b.0)).length() > 18.0));
    if many && hi - lo < 14.0 {
        let text = format!(
            "all colours are about as light as each other ({lo:.0} to {hi:.0} of 100): it will read as one blob. Make one main colour much lighter or darker."
        );
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "flat colours",
            text,
            line: 0,
        });
    }
    let mean: f32 = ls.iter().map(|l| l.0 * l.1).sum::<f32>() / ls.iter().map(|l| l.1).sum::<f32>().max(1e-6);
    if mean < 14.0 {
        let text = format!("very dark (average lightness {mean:.0} of 100): details will be lost.");
        r.problems.push(Problem {
            weight: Weight::Check,
            kind: "dark",
            text,
            line: 0,
        });
    }
}

fn proportions(r: &mut Report, m: &Model) {
    let tall = |stem: &str| {
        let b = r
            .parts
            .iter()
            .zip(&m.parts)
            .filter(|(s, p)| p.stem == stem && s.shapes > 0 && s.lo.x <= s.hi.x);
        b.fold(None, |a: Option<(f32, f32)>, (s, _)| {
            Some(a.map_or((s.lo.y, s.hi.y), |a| (a.0.min(s.lo.y), a.1.max(s.hi.y))))
        })
    };
    if let (Some(h), Some(f)) = (tall("head"), tall("foot"))
        && h.1 > h.0
    {
        r.facts.push(format!(
            "the head is {:.2} m tall; from sole to crown it is {:.1} heads",
            h.1 - h.0,
            (h.1 - f.0) / (h.1 - h.0)
        ));
    }
}

/// Would it stand on its own?
fn stands(r: &mut Report, mesh: &Mesh, m: &Model) {
    let (lo, hi) = mesh.bounds();
    let mut m = m.clone();
    m.clean = 0.0;
    let v = crate::voxels::voxels(&m, (hi - lo).max_element() / 40.0, false);
    if v.cells.is_empty() {
        return;
    }
    let mid = v.cells.iter().map(|c| v.origin + (c.0.as_vec3() + 0.5) * v.cell).sum::<Vec3>() / v.cells.len() as f32;
    let foot: Vec<Vec3> = mesh.at.iter().filter(|p| p.y < lo.y + (hi.y - lo.y) * 0.025).copied().collect();
    // Outside if some way out from the middle has all of the feet behind it.
    let mut worst = (f32::MAX, 0.0f32);
    for k in 0..48 {
        let (s, c) = (k as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
        let reach = foot.iter().map(|p| (p.x - mid.x) * c + (p.z - mid.z) * s).fold(f32::MIN, f32::max);
        if reach < worst.0 {
            worst = (reach, k as f32 * 7.5);
        }
    }
    r.facts.push(format!("weight sits at {} (forward,up,right)", place(mid)));
    if worst.0 < 0.0 {
        let way = match worst.1 as i32 {
            46..=134 => "to its right",
            135..=225 => "backwards",
            226..=314 => "to its left",
            _ => "forwards",
        };
        let text = format!(
            "on the ground it would fall over {way}: its weight is {:.2} m outside its feet. Fine if it flies, swims or hangs.",
            -worst.0
        );
        r.problems.push(Problem {
            weight: Weight::Note,
            kind: "balance",
            text,
            line: 0,
        });
    }
}

/// Share of the left half's outline that the right half has too.
fn evenness(m: &Mesh) -> f32 {
    let v = View {
        width: 160,
        height: 160,
        pitch: 0.0,
        ground: false,
        ..View::default()
    };
    let (mut same, mut any) = (0, 0);
    // The frame is even around the middle plane.
    let (lo, hi) = m.bounds();
    let z = lo.z.abs().max(hi.z.abs());
    let frame = Some((Vec3::new(lo.x, lo.y, -z), Vec3::new(hi.x, hi.y, z)));
    for yaw in [0.0, 180.0] {
        let p = seen(m, &View { yaw, frame, ..v });
        for y in 0..160 {
            for x in 0..80 {
                let (a, b) = (p[y * 160 + x] != u32::MAX, p[y * 160 + 159 - x] != u32::MAX);
                same += (a && b) as u32;
                any += (a || b) as u32;
            }
        }
    }
    same as f32 / any.max(1) as f32
}

/// The model from one side, a letter for each part; letters are twice as
/// tall as wide.
fn letters(m: &Mesh, yaw: f32, name: &impl Fn(u32) -> char) -> String {
    const K: usize = 6;
    let (w, h) = (64usize, 30usize);
    let (pw, ph) = (w * K, h * K * 2);
    let p = seen(
        m,
        &View {
            width: pw,
            height: ph,
            yaw,
            pitch: 0.0,
            ground: false,
            ..View::default()
        },
    );
    let mut rows: Vec<String> = Vec::new();
    for y in 0..h {
        let mut row = String::new();
        for x in 0..w {
            let mut by: BTreeMap<char, usize> = BTreeMap::new();
            for j in 0..K * 2 {
                for i in 0..K {
                    let f = p[(y * K * 2 + j) * pw + x * K + i];
                    if f != u32::MAX {
                        *by.entry(name(f)).or_default() += 1;
                    }
                }
            }
            let full: usize = by.values().sum();
            row.push(if full * 5 < K * K * 2 {
                ' '
            } else {
                by.into_iter().max_by_key(|b| b.1).map_or(' ', |b| b.0)
            });
        }
        rows.push(row.trim_end().to_string());
    }
    let left = rows
        .iter()
        .filter(|r| !r.is_empty())
        .map(|r| r.len() - r.trim_start().len())
        .min()
        .unwrap_or(0);
    let rows: Vec<&str> = rows.iter().map(|r| r.get(left..).unwrap_or("")).collect();
    let from = rows.iter().position(|r| !r.is_empty()).unwrap_or(0);
    let to = rows.iter().rposition(|r| !r.is_empty()).map_or(0, |r| r + 1);
    rows[from.min(to)..to].join("\n")
}

/// The few colours that say most, biggest first.
pub fn palette(all: Vec<(Vec3, f32)>, most: usize) -> Vec<(Vec3, f32)> {
    let mut all: Vec<(Vec3, Vec3, f32)> = all.into_iter().map(|(c, w)| (c, lab(c), w)).collect();
    all.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut out: Vec<(Vec3, Vec3, f32)> = Vec::new();
    for (c, l, w) in all {
        match out
            .iter_mut()
            .filter(|o| (o.1 - l).length() < 15.0)
            .min_by(|a, b| (a.1 - l).length().total_cmp(&(b.1 - l).length()))
        {
            Some(o) => {
                let t = w / (o.2 + w);
                *o = (o.0.lerp(c, t), o.1.lerp(l, t), o.2 + w);
            }
            None => out.push((c, l, w)),
        }
    }
    out.sort_by(|a, b| b.2.total_cmp(&a.2));
    out.truncate(most);
    out.into_iter().map(|(c, _, w)| (c, w)).collect()
}

fn place(p: Vec3) -> String {
    format!("{:.2},{:.2},{:.2}", p.x, p.y, p.z)
}

impl Report {
    pub fn wrong(&self) -> usize {
        self.problems.iter().filter(|p| p.weight == Weight::Wrong).count()
    }

    /// `parts`: list every part; `letters`: draw it.
    pub fn text(&self, parts: bool, letters: bool) -> String {
        let mut o = String::new();
        let s = self.size;
        let _ = writeln!(
            o,
            "{}: {:.2} m tall, {:.2} m front to back, {:.2} m wide; {} parts, {} faces",
            if self.name.is_empty() { "model" } else { &self.name },
            s.y,
            s.x,
            s.z,
            self.parts.len(),
            self.faces
        );
        let to_do = self.problems.iter().filter(|p| p.weight != Weight::Note).count();
        let _ = writeln!(
            o,
            "verdict: {}",
            match (self.wrong(), to_do) {
                (0, 0) => "nothing wrong found; now look at the picture for taste".to_string(),
                (0, n) => format!("{n} to check"),
                (w, n) => format!("{w} wrong, {} to check", n - w),
            }
        );
        for p in &self.problems {
            let w = match p.weight {
                Weight::Wrong => "WRONG",
                Weight::Check => "check",
                Weight::Note => "note",
            };
            let at = if p.line > 0 { format!(" (line {})", p.line) } else { String::new() };
            let _ = writeln!(o, "- {w}, {}{at}: {}", p.kind, p.text);
        }
        if !self.counts.is_empty() {
            let _ = writeln!(
                o,
                "counted: {}",
                self.counts
                    .iter()
                    .map(|c| match c.pieces > c.many {
                        true => format!("{} {} ({} pieces)", c.many, c.what, c.pieces),
                        false => format!("{} {}", c.many, c.what),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let _ = writeln!(
            o,
            "colours seen: {}",
            self.colours
                .iter()
                .map(|c| format!("{} {:.0}%", to_hex(c.0), c.1 * 100.0))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = writeln!(o, "left and right halves are {:.0}% alike", self.even * 100.0);
        for f in self.facts.iter().filter(|f| letters || !f.starts_with("letters")) {
            let _ = writeln!(o, "{f}");
        }
        if parts {
            let _ = writeln!(
                o,
                "parts (on what; from corner to corner as forward,up,right; share of what is seen; main colour):"
            );
            for p in self.parts.iter().filter(|p| p.lo.x <= p.hi.x) {
                let on = if p.parent.is_empty() {
                    String::new()
                } else {
                    format!(" on {}", p.parent)
                };
                let _ = writeln!(
                    o,
                    "  {}{on}: {} to {}; {:.1}%; {}",
                    p.name,
                    place(p.lo),
                    place(p.hi),
                    p.share * 100.0,
                    to_hex(p.colour)
                );
            }
        }
        if letters {
            let _ = writeln!(o, "from the front:\n{}\nfrom its right side:\n{}", self.front, self.side);
        }
        o
    }
}
