//! Art styles: the same model, made the way that style makes things. A
//! style changes proportions (big heads), forms (round, chiselled, a few
//! flat faces) and how colour is laid on.

use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub name: String,
    pub about: String,
    pub values: [f32; KEYS.len()],
}

/// Every setting of a style: name, plain value, what it does.
pub const KEYS: &[(&str, f32, &str)] = &[
    (
        "heads",
        7.0,
        "how many heads tall a body is (8 heroic, 7 real, 4 cartoon, 2.5 chibi)",
    ),
    ("limbs", 1.0, "thickness of arms and legs"),
    ("hands", 1.0, "size of hands"),
    ("feet", 1.0, "size of feet"),
    ("eyes", 1.0, "size of eyes"),
    ("shoulders", 1.0, "width of the shoulders"),
    ("bold", 1.0, "thickness of small things: buttons, horns, handles"),
    (
        "round",
        0.0,
        "how far edges are rounded off, as a share of the model's size (0.01 soft, 0.03 toy)",
    ),
    (
        "facets",
        0.0,
        "size of flat faces as a share of the model's size (0.05 low-poly, 0 smooth)",
    ),
    ("wobble", 0.0, "uneven, made by hand (0.01 a little)"),
    ("detail", 1.0, "how strong surfaces such as scales and bark are (0 none)"),
    ("shade", 0.25, "darkness painted into corners (0 none, 1 strong)"),
    ("light", 0.1, "lighter at the top, darker at the bottom (0 none, 0.5 strong)"),
    ("edges", 0.0, "worn, lighter edges (0 none, 1 strong)"),
    ("grain", 0.03, "uneven colour (0 flat, 0.15 dirty)"),
    (
        "patina",
        0.8,
        "small marks of use on smooth models: grit, stains, dirt in narrow corners, pale edges (0 spotless, 1 natural)",
    ),
    ("steps", 0.0, "colour in this many steps (0 smooth, 3 cartoon)"),
    ("sat", 1.0, "how colourful"),
    ("bright", 1.0, "how light"),
    ("contrast", 1.0, "difference between light and dark colours"),
    ("warm", 0.0, "shift to warm (+) or cold (-) colours"),
    ("gloss", 0.0, "shinier (+) or duller (-) than the colours say"),
    ("outline", 0.0, "dark line around things in pictures (1 thin, 3 thick)"),
    (
        "bands",
        0.0,
        "light falls in this many steps in pictures (0 smooth, 2 or 3 cartoon)",
    ),
    (
        "mono",
        0.0,
        "one material for all: 1 stone, 2 bronze, 3 clay, 4 wood, 5 ink on paper, 6 gold, 7 ice",
    ),
    (
        "block",
        0.0,
        "made of cubes this big, as a share of the model's size (0.03 chunky, 0 none)",
    ),
];

const TABLE: &str = include_str!("kit/styles.txt");

impl Default for Style {
    fn default() -> Self {
        Style {
            name: "plain".into(),
            about: String::new(),
            values: std::array::from_fn(|i| KEYS[i].1),
        }
    }
}

impl Style {
    pub fn get(&self, key: &str) -> f32 {
        KEYS.iter().position(|k| k.0 == key).map_or(0.0, |i| self.values[i])
    }

    pub fn set(&mut self, key: &str, v: f32) -> bool {
        match KEYS.iter().position(|k| k.0 == key) {
            Some(i) => {
                self.values[i] = v;
                true
            }
            None => false,
        }
    }
}

/// The ready styles.
pub fn styles() -> &'static [Style] {
    static S: OnceLock<Vec<Style>> = OnceLock::new();
    S.get_or_init(|| {
        let mut out: Vec<Style> = Vec::new();
        for l in TABLE.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            let (head, about) = l.split_once('"').unwrap_or((l, ""));
            let mut words = head.split_whitespace();
            let name = words.next().unwrap_or_default().to_string();
            let mut s = Style::default();
            for w in words {
                if let Some((k, v)) = w.split_once('=') {
                    let known = s.set(k, v.parse().unwrap_or(0.0));
                    debug_assert!(known, "styles.txt: no style setting {k}");
                }
            }
            s.name = name;
            s.about = about.trim_end_matches('"').into();
            out.push(s);
        }
        out
    })
}

pub fn style(name: &str) -> Option<&'static Style> {
    styles().iter().find(|s| s.name == name)
}
