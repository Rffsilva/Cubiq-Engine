//! What real things of a kind measure: heights against widths, how full
//! they are, where along their height the mass sits, usual colours.
//!
//! `typical.tsv` holds shared numbers over hundreds of thousands of real
//! 3D models, at least 150 a kind; nothing in it belongs to any one model.

use std::sync::OnceLock;

use glam::{IVec3, Vec3};

use crate::compare::strew;
use crate::mesh::Mesh;

/// Low, middle and high: four of five models of a kind lie between.
pub type Range = [f32; 3];

#[derive(Clone, Debug)]
pub struct Kind {
    pub name: String,
    pub models: usize,
    /// Height against the longer side on the ground.
    pub tall: Range,
    /// The shorter side on the ground against the longer.
    pub deep: Range,
    /// Share of its box that it fills, with what it closes in.
    pub full: Range,
    /// Share of its surface in each eighth of its height, from the ground.
    pub layers: [Range; 8],
    pub colours: Range,
    pub parts: Range,
    /// 0 to 1: how alike its two halves are.
    pub even: f32,
    /// Usual colours, the most usual first.
    pub palette: Vec<String>,
}

/// The same numbers of one model.
#[derive(Clone, Copy, Debug)]
pub struct Measured {
    pub tall: f32,
    pub deep: f32,
    pub full: f32,
    pub layers: [f32; 8],
}

fn numbers(s: &str, by: f32) -> Vec<f32> {
    s.split(' ').filter_map(|v| v.parse::<f32>().ok()).map(|v| v / by).collect()
}

fn range(s: &str, by: f32) -> Option<Range> {
    numbers(s, by).try_into().ok()
}

fn row(l: &str) -> Option<Kind> {
    let c: Vec<&str> = l.split('\t').collect();
    let [name, models, tall, deep, full, low, mid, high, colours, parts, even, palette] = c[..] else {
        return None;
    };
    let (low, mid, high) = (numbers(low, 100.0), numbers(mid, 100.0), numbers(high, 100.0));
    if low.len() != 8 || mid.len() != 8 || high.len() != 8 {
        return None;
    }
    Some(Kind {
        name: name.into(),
        models: models.parse().ok()?,
        tall: range(tall, 100.0)?,
        deep: range(deep, 100.0)?,
        full: range(full, 100.0)?,
        layers: std::array::from_fn(|i| [low[i], mid[i], high[i]]),
        colours: range(colours, 10.0)?,
        parts: range(parts, 1.0)?,
        even: even.parse::<f32>().ok()? / 100.0,
        palette: palette.split(',').map(|s| s.to_string()).collect(),
    })
}

/// Every kind that has been measured, in the order of the alphabet.
pub fn kinds() -> &'static [Kind] {
    static ALL: OnceLock<Vec<Kind>> = OnceLock::new();
    ALL.get_or_init(|| {
        include_str!("typical.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(row)
            .collect()
    })
}

fn exact(words: &str) -> Option<&'static Kind> {
    let all = kinds();
    let by = |w: &str| all.iter().find(|k| k.name == w);
    by(words)
        .or_else(|| by(words.strip_suffix('s')?))
        .or_else(|| by(words.strip_suffix("es")?))
}

/// The kind that words name: "an old oak chair" is a chair, "office_chair"
/// is an office chair.
pub fn kind(words: &str) -> Option<&'static Kind> {
    let words = words.to_lowercase().replace('_', " ");
    let w: Vec<&str> = words.split_whitespace().collect();
    (0..w.len()).find_map(|i| exact(&w[i..].join(" ")))
}

/// Kinds with a word in common, for when there is none of that name.
pub fn near(words: &str) -> Vec<&'static str> {
    let words = words.to_lowercase().replace('_', " ");
    let w: Vec<&str> = words.split_whitespace().filter(|w| w.len() > 2).collect();
    let alike = |k: &&Kind| w.iter().any(|w| k.name.split([' ', '-']).any(|n| n.contains(w) || w.contains(n)));
    kinds().iter().filter(alike).map(|k| k.name.as_str()).take(12).collect()
}

/// Says that a kind was not measured, and which are close.
pub fn none(words: &str) -> String {
    let near = near(words);
    match near.is_empty() {
        true => format!("no real '{words}' was measured; try a plainer word: chair, sword, dog, house"),
        false => format!("no real '{words}' was measured; there are: {}", near.join(", ")),
    }
}

/// Cells along the longest side; as the real models were measured.
const CELLS: i32 = 64;

/// Measures a mesh the way the real models were.
pub fn measure(m: &Mesh) -> Option<Measured> {
    let spots = strew(m, 60_000);
    let (lo, hi) = spots.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), s| (a.min(s.0), b.max(s.0)));
    let size = hi - lo;
    let long = size.max_element();
    if spots.is_empty() || long <= 0.0 || !long.is_finite() {
        return None;
    }
    let cell = long / CELLS as f32;
    let dims = (size / cell).ceil().as_ivec3().clamp(IVec3::ONE, IVec3::splat(CELLS));
    // One cell of air all around, so that air is one piece.
    let wide = dims + 2;
    let at = |c: IVec3| ((c.y * wide.z + c.z) * wide.x + c.x) as usize;
    const SKIN: u8 = 1;
    const AIR: u8 = 2;
    let mut is = vec![0u8; (wide.x * wide.y * wide.z) as usize];
    let mut layers = [0f32; 8];
    let mut skin = 0f32;
    for s in &spots {
        let c = ((s.0 - lo) / cell).as_ivec3().clamp(IVec3::ZERO, dims - 1);
        let i = at(c + 1);
        if is[i] == 0 {
            is[i] = SKIN;
            skin += 1.0;
            layers[(c.y * 8 / dims.y).min(7) as usize] += 1.0;
        }
    }
    is[0] = AIR;
    let mut air = 1usize;
    let mut todo = vec![IVec3::ZERO];
    let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    while let Some(c) = todo.pop() {
        for d in sides {
            let q = c + d;
            if q.cmpge(IVec3::ZERO).all() && q.cmplt(wide).all() && is[at(q)] == 0 {
                is[at(q)] = AIR;
                air += 1;
                todo.push(q);
            }
        }
    }
    let ground = size.x.max(size.z).max(long * 1e-3);
    Some(Measured {
        tall: size.y / ground,
        deep: size.x.min(size.z) / ground,
        full: (is.len() - air) as f32 / (dims.x * dims.y * dims.z) as f32,
        layers: layers.map(|l| l / skin),
    })
}

/// "0.6 to 2", without digits that say nothing.
fn from_to(r: Range) -> String {
    let n = |v: f32| if v >= 9.95 { format!("{v:.0}") } else { format!("{v:.2}") };
    format!("{} to {} (middle {})", n(r[0]), n(r[2]), n(r[1]))
}

impl Kind {
    /// What it measures, in words.
    pub fn text(&self) -> String {
        let bars: Vec<String> = (0..8)
            .rev()
            .map(|i| {
                let [low, mid, high] = self.layers[i].map(|v| v * 100.0);
                let bar = "#".repeat((mid / 2.0).round() as usize);
                format!(
                    "  {:>3}-{:>3}% of its height: {mid:2.0}% ({low:.0} to {high:.0}) {bar}",
                    i * 100 / 8,
                    (i + 1) * 100 / 8
                )
            })
            .collect();
        format!(
            "{}: {} real models measured; four of five lie between the first and last number\n\
             height / longer side on the ground: {}\n\
             shorter / longer side on the ground: {}\n\
             share of its box it fills: {}\n\
             colours: {:.0} to {:.0}; separate parts: about {:.0} to {:.0}; two halves {:.0}% alike\n\
             usual colours: {}\n\
             where its surface is, from the top down:\n{}\n",
            self.name,
            self.models,
            from_to(self.tall),
            from_to(self.deep),
            from_to(self.full),
            self.colours[0],
            self.colours[2],
            self.parts[0],
            self.parts[2],
            self.even * 100.0,
            self.palette.join(" "),
            bars.join("\n")
        )
    }

    /// Where a model is far from what four of five real ones are.
    pub fn unlike(&self, m: &Measured) -> Vec<String> {
        let mut out = Vec::new();
        let mut say = |v: f32, r: Range, low: &str, high: &str, what: &str| {
            // Just outside is still a normal one.
            if v < r[0] * 0.85 {
                out.push(format!("{low}: {what} is {v:.2}, of real ones {}", from_to(r)));
            } else if v > r[2] * 1.15 {
                out.push(format!("{high}: {what} is {v:.2}, of real ones {}", from_to(r)));
            }
        };
        say(
            m.tall,
            self.tall,
            "low and wide",
            "tall and narrow",
            "its height against its longer side",
        );
        say(m.deep, self.deep, "narrow", "wide", "its shorter side against its longer");
        say(m.full, self.full, "thin", "bulky", "the share of its box it fills");
        // Things that lie flat have no seat or crown to compare.
        if self.tall[1] < 0.3 {
            return out;
        }
        for (i, (v, r)) in m.layers.iter().zip(&self.layers).enumerate() {
            let where_ = format!("{} to {}% of its height", i * 100 / 8, (i + 1) * 100 / 8);
            let (v, r) = (v * 100.0, r.map(|v| v * 100.0));
            if v + 5.0 < r[0] {
                out.push(format!(
                    "little at {where_}: {v:.0}% of its surface, of real ones {:.0} to {:.0}%",
                    r[0], r[2]
                ));
            } else if v > r[2] + 8.0 {
                out.push(format!(
                    "much at {where_}: {v:.0}% of its surface, of real ones {:.0} to {:.0}%",
                    r[0], r[2]
                ));
            }
        }
        out
    }
}
