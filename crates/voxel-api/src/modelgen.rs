//! Models from words: "a big snowy pine", "small wooden house with a red
//! roof", "glowing crystal cluster". The words pick a kind of thing, then
//! its size, shape and materials, and the kind's builder lays out shapes
//! ([`ShapePart`]) that `prefab_from_shapes` turns into a prefab. The
//! same words and seed always give the same model; another seed gives a
//! different one of the same kind.
//!
//! The parts come back too, so an agent can change one shape and build
//! again with `prefab_from_shapes`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::materials::MaterialRef;
use crate::ops::ShapeSpec;
use crate::prefabs::{MAX_SHAPE_PARTS, MAX_SHAPES_SIDE, ShapePart};

/// A kind of model, what it is for and the parts (slots) it is made of;
/// each slot has a default material that words or `materials` change.
pub struct Kind {
    pub name: &'static str,
    pub about: &'static str,
    pub words: &'static [&'static str],
    pub slots: &'static [(&'static str, &'static str)],
    build: fn(&mut Gen),
}

/// What [`KINDS`] lists, for agents.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct KindInfo {
    pub kind: String,
    pub about: String,
    /// Words that pick this kind.
    pub words: Vec<String>,
    /// Parts and their default materials.
    pub slots: BTreeMap<String, String>,
}

pub const KINDS: &[Kind] = &[
    Kind {
        name: "tree",
        about: "a round leafy tree (oak)",
        words: &["tree", "oak", "maple", "apple"],
        slots: &[("trunk", "bark"), ("leaves", "leaves")],
        build: tree,
    },
    Kind {
        name: "pine",
        about: "a pointed evergreen tree",
        words: &["pine", "fir", "spruce", "conifer", "christmas"],
        slots: &[("trunk", "bark"), ("leaves", "leaves_dark")],
        build: pine,
    },
    Kind {
        name: "palm",
        about: "a palm tree with a bent trunk",
        words: &["palm", "coconut", "tropical"],
        slots: &[("trunk", "bark"), ("leaves", "leaves"), ("fruit", "dirt")],
        build: palm,
    },
    Kind {
        name: "bush",
        about: "a low round bush",
        words: &["bush", "shrub", "hedge", "plant"],
        slots: &[("leaves", "undergrowth")],
        build: bush,
    },
    Kind {
        name: "cactus",
        about: "a desert cactus with arms",
        words: &["cactus", "saguaro", "desert"],
        slots: &[("body", "leaves")],
        build: cactus,
    },
    Kind {
        name: "mushroom",
        about: "a big mushroom with a cap",
        words: &["mushroom", "toadstool", "fungus", "shroom"],
        slots: &[("stem", "sand"), ("cap", "brick_red"), ("spots", "snow")],
        build: mushroom,
    },
    Kind {
        name: "rock",
        about: "a boulder or pile of stones",
        words: &["rock", "boulder", "stone", "stones", "pebble"],
        slots: &[("rock", "rock")],
        build: rock,
    },
    Kind {
        name: "crystal",
        about: "a cluster of pointed crystals",
        words: &["crystal", "crystals", "gem", "gems", "shard", "ore"],
        slots: &[("crystal", "window"), ("base", "rock")],
        build: crystal,
    },
    Kind {
        name: "house",
        about: "a small house with a door, windows and a roof",
        words: &["house", "home", "cottage", "hut", "cabin", "shop"],
        slots: &[
            ("walls", "brick_red"),
            ("roof", "roof"),
            ("door", "bark"),
            ("windows", "window"),
            ("floor", "concrete"),
        ],
        build: house,
    },
    Kind {
        name: "tower",
        about: "a round stone tower with battlements",
        words: &["tower", "castle", "keep", "lighthouse", "turret"],
        slots: &[("walls", "concrete"), ("top", "roof"), ("door", "bark"), ("windows", "window")],
        build: tower,
    },
    Kind {
        name: "well",
        about: "a village well with a little roof",
        words: &["well", "fountain"],
        slots: &[("walls", "rock"), ("water", "water"), ("posts", "bark"), ("roof", "roof")],
        build: well,
    },
    Kind {
        name: "crate",
        about: "a wooden crate or box",
        words: &["crate", "box", "cube", "block"],
        slots: &[("wood", "bark"), ("frame", "dirt")],
        build: crate_,
    },
    Kind {
        name: "barrel",
        about: "a barrel with bands",
        words: &["barrel", "keg", "cask", "drum"],
        slots: &[("wood", "bark"), ("bands", "asphalt")],
        build: barrel,
    },
    Kind {
        name: "chest",
        about: "a treasure chest",
        words: &["chest", "treasure", "loot", "trunk"],
        slots: &[("wood", "bark"), ("bands", "placed"), ("lock", "placed")],
        build: chest,
    },
    Kind {
        name: "lamp",
        about: "a street lamp or torch post with a glowing light",
        words: &["lamp", "lantern", "torch", "light", "streetlight", "post"],
        slots: &[("post", "asphalt"), ("light", "window")],
        build: lamp,
    },
    Kind {
        name: "fence",
        about: "a short run of fence",
        words: &["fence", "railing", "barrier"],
        slots: &[("wood", "bark")],
        build: fence,
    },
    Kind {
        name: "creature",
        about: "a simple four-legged animal (for a model; give it a rig for moving parts)",
        words: &["creature", "animal", "pig", "cow", "dog", "sheep", "beast", "critter", "wolf"],
        slots: &[
            ("body", "figure_fur_brown"),
            ("head", "figure_fur_brown"),
            ("legs", "figure_fur_dark"),
            ("eyes", "figure_dark"),
        ],
        build: creature,
    },
    Kind {
        name: "coin",
        about: "a coin, star or pickup",
        words: &["coin", "pickup", "token", "star"],
        slots: &[("coin", "placed")],
        build: coin,
    },
];

/// Every kind, for agents.
pub fn kinds() -> Vec<KindInfo> {
    KINDS
        .iter()
        .map(|k| KindInfo {
            kind: k.name.into(),
            about: k.about.into(),
            words: k.words.iter().map(|w| w.to_string()).collect(),
            slots: k.slots.iter().map(|(s, m)| (s.to_string(), m.to_string())).collect(),
        })
        .collect()
}

/// Words for materials, applied to the slots they fit.
const MATERIAL_WORDS: &[(&[&str], &str, &[&str])] = &[
    (
        &["snowy", "snow", "frozen", "icy", "winter"],
        "snow",
        &["leaves", "roof", "top", "cap", "rock"],
    ),
    (
        &["golden", "gold", "yellow"],
        "placed",
        &["coin", "crystal", "bands", "lock", "cap", "body", "light"],
    ),
    (&["stone", "stony"], "rock", &["walls", "body", "base"]),
    (&["mossy", "ancient", "old", "ruined"], "moss_rock", &["walls", "rock", "base"]),
    (&["brick"], "brick_red", &["walls"]),
    (&["concrete", "modern", "grey", "gray"], "concrete", &["walls"]),
    (&["wooden", "wood", "log"], "bark", &["walls", "post", "posts"]),
    (&["red"], "brick_red", &["roof", "cap", "top", "body"]),
    (&["blue"], "lattice_b", &["roof", "crystal", "cap", "top", "body", "walls"]),
    (&["orange"], "lattice_a", &["roof", "cap", "top", "body", "leaves"]),
    (&["dark", "black", "evil"], "asphalt", &["walls", "roof", "body", "crystal", "top"]),
    (&["sandy", "sand", "desert", "beige"], "sand", &["walls", "body", "rock"]),
];

/// Settings words turn into; every field can be given directly too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct ModelSpec {
    /// A kind from `KINDS` ("tree", "house", "crystal", ...).
    pub kind: String,
    /// Size in metres of the main dimension (height for most). 0: the kind's.
    pub size: f64,
    /// Taller (above 1) or squatter (below 1), 0.5 to 2.
    pub tall: f64,
    /// Material per slot, over the kind's defaults (any project material).
    pub materials: BTreeMap<String, MaterialRef>,
}

impl Default for ModelSpec {
    fn default() -> Self {
        Self {
            kind: "tree".into(),
            size: 0.0,
            tall: 1.0,
            materials: BTreeMap::new(),
        }
    }
}

/// A model laid out as shapes, ready for `prefab_from_shapes`.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Model {
    pub kind: String,
    /// Width, height, depth of the shapes, metres.
    pub size_m: [f64; 3],
    /// Material per slot as used.
    pub materials: BTreeMap<String, MaterialRef>,
    /// The words that changed something.
    pub used: Vec<String>,
    pub parts: Vec<ShapePart>,
}

/// Read words into a spec. Returns the spec and the words it used.
pub fn spec_from_words(text: &str) -> (ModelSpec, Vec<String>) {
    let t = text.to_lowercase();
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &[&str]| w.iter().any(|x| words.contains(x));
    let mut used = Vec::new();
    // The last kind word wins over earlier ones: "a tree house" is a house.
    let kind = words
        .iter()
        .rev()
        .find_map(|w| KINDS.iter().find(|k| k.words.contains(w)))
        .unwrap_or(&KINDS[0]);
    used.push(format!("kind: {}", kind.name));
    let mut spec = ModelSpec {
        kind: kind.name.into(),
        ..ModelSpec::default()
    };
    let base = base_size(kind.name);
    let sizes: &[(&[&str], f64, &str)] = &[
        (&["tiny", "mini", "little"], 0.4, "tiny"),
        (&["small", "short"], 0.7, "small"),
        (&["big", "large", "tall"], 1.5, "big"),
        (&["huge", "giant", "enormous", "massive"], 2.2, "huge"),
    ];
    for (ws, f, what) in sizes {
        if has(ws) {
            spec.size = (base * f).min(MAX_SHAPES_SIDE);
            used.push(format!("{what} ({:.1} m)", spec.size));
            break;
        }
    }
    if has(&["tall", "thin", "slender", "skinny"]) {
        spec.tall = 1.4;
        used.push("taller".into());
    } else if has(&["squat", "wide", "fat", "stubby", "chunky"]) {
        spec.tall = 0.7;
        used.push("squatter".into());
    }
    if has(&["glowing", "glow", "lit", "magic", "magical"]) {
        for slot in ["crystal", "light", "windows", "spots"] {
            if kind.slots.iter().any(|(s, _)| *s == slot) {
                spec.materials.insert(slot.into(), MaterialRef::Name("window".into()));
            }
        }
        used.push("glowing".into());
    }
    for (ws, mat, slots) in MATERIAL_WORDS {
        // A red animal is not laid in brick.
        let mat = match *mat {
            "brick_red" if kind.name == "creature" => "figure_cloth_red",
            "asphalt" if kind.name == "creature" => "figure_fur_dark",
            "sand" if kind.name == "creature" => "figure_cloth_sand",
            m => m,
        };
        if let Some(w) = ws.iter().find(|w| words.contains(w)) {
            let mut hit = false;
            for slot in *slots {
                if kind.slots.iter().any(|(s, _)| s == slot) && !spec.materials.contains_key(*slot) {
                    // "red roof" names the slot; plain "red" takes the first
                    // slot that fits.
                    let named = t.contains(&format!("{w} {slot}"));
                    if named || !hit {
                        spec.materials.insert((*slot).into(), MaterialRef::Name(mat.into()));
                        used.push(format!("{w}: {slot} {mat}"));
                        hit = true;
                    }
                }
            }
        }
    }
    (spec, used)
}

fn base_size(kind: &str) -> f64 {
    match kind {
        "tree" => 6.0,
        "pine" => 7.0,
        "palm" => 6.5,
        "bush" => 1.2,
        "cactus" => 3.0,
        "mushroom" => 2.0,
        "rock" => 1.6,
        "crystal" => 2.0,
        "house" => 5.0,
        "tower" => 10.0,
        "well" => 2.6,
        "crate" => 0.9,
        "barrel" => 1.1,
        "chest" => 0.8,
        "lamp" => 3.2,
        "fence" => 1.2,
        "creature" => 1.2,
        "coin" => 0.6,
        _ => 2.0,
    }
}

/// A small deterministic random source.
struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x2545_F491_4F6C_DD1D)
    }
    /// 0 to 1.
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    /// a to b.
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
}

/// What a builder writes into: shapes in units of the kind's size (1 = the
/// whole height), scaled to metres afterwards.
struct Gen {
    rng: Rng,
    /// Height stretch (`tall`).
    tall: f64,
    parts: Vec<(&'static str, ShapeSpec, bool)>,
}

impl Gen {
    fn fill(&mut self, slot: &'static str, s: ShapeSpec) {
        self.parts.push((slot, s, false));
    }
    fn carve(&mut self, s: ShapeSpec) {
        self.parts.push(("", s, true));
    }
    fn sphere(&mut self, slot: &'static str, c: [f64; 3], r: f64) {
        self.fill(slot, ShapeSpec::Sphere { center: c, radius: r });
    }
    fn cube(&mut self, slot: &'static str, min: [f64; 3], max: [f64; 3]) {
        self.fill(slot, ShapeSpec::Box { min, max });
    }
    fn cyl(&mut self, slot: &'static str, base: [f64; 3], h: f64, r: f64) {
        self.fill(
            slot,
            ShapeSpec::Cylinder {
                base,
                height: h,
                radius: r,
            },
        );
    }
    fn cap(&mut self, slot: &'static str, a: [f64; 3], b: [f64; 3], r: f64) {
        self.fill(slot, ShapeSpec::Capsule { a, b, radius: r });
    }
    /// A cone as stacked shrinking cylinders.
    fn cone(&mut self, slot: &'static str, base: [f64; 3], h: f64, r: f64, steps: usize) {
        for i in 0..steps {
            let f = i as f64 / steps as f64;
            self.cyl(
                slot,
                [base[0], base[1] + h * f, base[2]],
                h / steps as f64,
                r * (1.0 - f) + r * 0.08,
            );
        }
    }
}

fn tree(g: &mut Gen) {
    let t = g.tall;
    let h = 0.45 * t;
    g.cyl("trunk", [0.0, 0.0, 0.0], h + 0.1, 0.05);
    let n = 4 + (g.rng.f() * 3.0) as usize;
    g.sphere("leaves", [0.0, h + 0.18, 0.0], 0.24);
    for i in 0..n {
        let a = i as f64 / n as f64 * std::f64::consts::TAU + g.rng.range(-0.3, 0.3);
        let d = g.rng.range(0.14, 0.22);
        let y = h + g.rng.range(0.05, 0.3);
        let r = g.rng.range(0.13, 0.19);
        g.sphere("leaves", [a.cos() * d, y, a.sin() * d], r);
    }
    // A branch or two showing under the crown.
    let a = g.rng.range(0.0, std::f64::consts::TAU);
    g.cap("trunk", [0.0, h * 0.7, 0.0], [a.cos() * 0.15, h * 0.95, a.sin() * 0.15], 0.025);
}

fn pine(g: &mut Gen) {
    let t = g.tall;
    g.cyl("trunk", [0.0, 0.0, 0.0], 0.3 * t, 0.035);
    let layers = 4 + (g.rng.f() * 2.0) as usize;
    for i in 0..layers {
        let f = i as f64 / layers as f64;
        let y = (0.18 + 0.7 * f) * t;
        let r = 0.26 * (1.0 - f) + 0.05;
        g.cone("leaves", [0.0, y, 0.0], 0.24 * t, r, 3);
    }
}

fn palm(g: &mut Gen) {
    let lean = g.rng.range(0.12, 0.22);
    let a = g.rng.range(0.0, std::f64::consts::TAU);
    let (dx, dz) = (a.cos(), a.sin());
    let top = [dx * lean, 0.8 * g.tall, dz * lean];
    let mid = [dx * lean * 0.3, 0.42 * g.tall, dz * lean * 0.3];
    g.cap("trunk", [0.0, 0.0, 0.0], mid, 0.04);
    g.cap("trunk", mid, top, 0.035);
    for i in 0..6 {
        let b = i as f64 / 6.0 * std::f64::consts::TAU;
        let tip = [top[0] + b.cos() * 0.32, top[1] - 0.12, top[2] + b.sin() * 0.32];
        let up = [top[0] + b.cos() * 0.16, top[1] + 0.04, top[2] + b.sin() * 0.16];
        g.cap("leaves", top, up, 0.03);
        g.cap("leaves", up, tip, 0.025);
    }
    g.sphere("fruit", [top[0] + 0.03, top[1] - 0.05, top[2]], 0.035);
    g.sphere("fruit", [top[0] - 0.03, top[1] - 0.05, top[2] + 0.02], 0.035);
}

fn bush(g: &mut Gen) {
    let n = 3 + (g.rng.f() * 3.0) as usize;
    g.sphere("leaves", [0.0, 0.4, 0.0], 0.45);
    for _ in 0..n {
        let a = g.rng.range(0.0, std::f64::consts::TAU);
        let d = g.rng.range(0.3, 0.55);
        let r = g.rng.range(0.25, 0.38);
        g.sphere("leaves", [a.cos() * d, 0.3 * g.tall, a.sin() * d], r);
    }
    g.carve(ShapeSpec::Box {
        min: [-2.0, -2.0, -2.0],
        max: [2.0, 0.0, 2.0],
    });
}

fn cactus(g: &mut Gen) {
    let h = g.tall;
    g.cap("body", [0.0, 0.0, 0.0], [0.0, 0.9 * h, 0.0], 0.09);
    let arms = 1 + (g.rng.f() * 2.0) as usize;
    for i in 0..arms {
        let side = if i == 0 { 1.0 } else { -1.0 };
        let y = g.rng.range(0.3, 0.55) * h;
        let out = side * 0.22;
        g.cap("body", [0.0, y, 0.0], [out, y, 0.0], 0.06);
        let up = g.rng.range(0.2, 0.3) * h;
        g.cap("body", [out, y, 0.0], [out, y + up, 0.0], 0.06);
    }
    g.carve(ShapeSpec::Box {
        min: [-2.0, -2.0, -2.0],
        max: [2.0, 0.0, 2.0],
    });
}

fn mushroom(g: &mut Gen) {
    let h = 0.55 * g.tall;
    g.cyl("stem", [0.0, 0.0, 0.0], h, 0.1);
    g.sphere("cap", [0.0, h, 0.0], 0.4);
    g.carve(ShapeSpec::Box {
        min: [-1.0, h - 0.45, -1.0],
        max: [1.0, h - 0.02, 1.0],
    });
    g.cyl("stem", [0.0, h - 0.1, 0.0], 0.1, 0.1);
    for _ in 0..5 {
        let a = g.rng.range(0.0, std::f64::consts::TAU);
        let e = g.rng.range(0.4, 1.1);
        let (r, y) = (0.4 * e.cos(), 0.4 * e.sin());
        g.sphere("spots", [a.cos() * r, h + y, a.sin() * r], 0.05);
    }
}

fn rock(g: &mut Gen) {
    let n = 2 + (g.rng.f() * 3.0) as usize;
    g.sphere("rock", [0.0, 0.25, 0.0], 0.45);
    for _ in 0..n {
        let a = g.rng.range(0.0, std::f64::consts::TAU);
        let d = g.rng.range(0.2, 0.45);
        let y = g.rng.range(0.1, 0.35) * g.tall;
        let r = g.rng.range(0.2, 0.35);
        g.sphere("rock", [a.cos() * d, y, a.sin() * d], r);
    }
    g.carve(ShapeSpec::Box {
        min: [-2.0, -2.0, -2.0],
        max: [2.0, 0.0, 2.0],
    });
}

fn crystal(g: &mut Gen) {
    g.sphere("base", [0.0, 0.0, 0.0], 0.28);
    let n = 3 + (g.rng.f() * 4.0) as usize;
    for i in 0..n {
        let a = g.rng.range(0.0, std::f64::consts::TAU);
        let lean = if i == 0 { 0.0 } else { g.rng.range(0.15, 0.35) };
        let len = if i == 0 { 0.95 } else { g.rng.range(0.4, 0.7) } * g.tall;
        let r = if i == 0 { 0.09 } else { g.rng.range(0.05, 0.08) };
        let tip = [a.cos() * lean, 0.05 + len, a.sin() * lean];
        let base = [a.cos() * lean * 0.2, 0.05, a.sin() * lean * 0.2];
        g.cap("crystal", base, tip, r);
        // Sharpen the tip with a thinner capsule beyond it.
        let f = 1.08;
        g.cap("crystal", tip, [tip[0] * f, tip[1] + 0.06, tip[2] * f], r * 0.45);
    }
    g.carve(ShapeSpec::Box {
        min: [-2.0, -2.0, -2.0],
        max: [2.0, 0.0, 2.0],
    });
}

fn house(g: &mut Gen) {
    // Units: 1 = 5 m. Walls 0.56 high, 1.0 wide, 0.8 deep.
    let wall_h = 0.52 * g.tall;
    let (w, d) = (0.5, 0.4);
    g.cube("floor", [-w - 0.02, 0.0, -d - 0.02], [w + 0.02, 0.03, d + 0.02]);
    g.cube("walls", [-w, 0.03, -d], [w, wall_h, d]);
    g.carve(ShapeSpec::Box {
        min: [-w + 0.04, 0.03, -d + 0.04],
        max: [w - 0.04, wall_h - 0.01, d - 0.04],
    });
    // Door at the front (+z) and windows.
    g.cube("door", [-0.09, 0.03, d - 0.03], [0.09, 0.42 * g.tall.min(1.0), d]);
    for x in [-0.3, 0.3] {
        g.cube("windows", [x - 0.07, wall_h * 0.45, d - 0.03], [x + 0.07, wall_h * 0.75, d]);
        g.cube("windows", [x - 0.07, wall_h * 0.45, -d], [x + 0.07, wall_h * 0.75, -d + 0.03]);
    }
    // A gable roof from stepped boxes along x.
    let steps = 6;
    let rise = 0.36;
    for i in 0..steps {
        let f = i as f64 / steps as f64;
        let half = (d + 0.08) * (1.0 - f);
        let y = wall_h + rise * f;
        g.cube("roof", [-w - 0.08, y, -half], [w + 0.08, y + rise / steps as f64 + 0.005, half]);
    }
    if g.rng.f() < 0.6 {
        let x = g.rng.range(-0.3, 0.3);
        g.cube("walls", [x - 0.05, wall_h + 0.1, -0.12], [x + 0.05, wall_h + rise + 0.08, -0.02]);
    }
}

fn tower(g: &mut Gen) {
    let h = 0.8 * g.tall;
    let r = 0.16;
    g.cyl("walls", [0.0, 0.0, 0.0], h, r);
    g.carve(ShapeSpec::Cylinder {
        base: [0.0, 0.02, 0.0],
        height: h,
        radius: r - 0.03,
    });
    g.cyl("walls", [0.0, h - 0.02, 0.0], 0.03, r + 0.03);
    g.cube("door", [-0.04, 0.0, r - 0.04], [0.04, 0.11, r + 0.005]);
    let floors = ((h / 0.2) as usize).max(2);
    for i in 1..floors {
        let y = i as f64 * h / floors as f64;
        let a = i as f64 * 2.1;
        let (x, z) = (a.cos() * r, a.sin() * r);
        g.cyl("windows", [x * 0.95, y, z * 0.95], 0.05, 0.022);
    }
    if g.rng.f() < 0.5 {
        g.cone("top", [0.0, h + 0.01, 0.0], 0.28, r + 0.05, 5);
    } else {
        // Battlements.
        for i in 0..8 {
            let a = i as f64 / 8.0 * std::f64::consts::TAU;
            let (x, z) = (a.cos() * (r + 0.01), a.sin() * (r + 0.01));
            g.cube("top", [x - 0.025, h + 0.01, z - 0.025], [x + 0.025, h + 0.07, z + 0.025]);
        }
    }
}

fn well(g: &mut Gen) {
    g.cyl("walls", [0.0, 0.0, 0.0], 0.3, 0.35);
    g.carve(ShapeSpec::Cylinder {
        base: [0.0, 0.08, 0.0],
        height: 0.4,
        radius: 0.27,
    });
    g.cyl("water", [0.0, 0.08, 0.0], 0.1, 0.27);
    for x in [-0.3, 0.3] {
        g.cube("posts", [x - 0.03, 0.3, -0.03], [x + 0.03, 0.85 * g.tall, 0.03]);
    }
    g.cap("posts", [-0.3, 0.72 * g.tall, 0.0], [0.3, 0.72 * g.tall, 0.0], 0.025);
    for i in 0..4 {
        let f = i as f64 / 4.0;
        let half = 0.32 * (1.0 - f);
        let y = 0.85 * g.tall + 0.15 * f;
        g.cube("roof", [-0.42, y, -half], [0.42, y + 0.045, half]);
    }
}

fn crate_(g: &mut Gen) {
    let s = 0.5;
    g.cube("wood", [-s, 0.0, -s], [s, 2.0 * s * g.tall, s]);
    let top = 2.0 * s * g.tall;
    let e = 0.08;
    for (x, z) in [(-s, -s), (s, -s), (-s, s), (s, s)] {
        g.cube("frame", [x - e / 2.0, 0.0, z - e / 2.0], [x + e / 2.0, top, z + e / 2.0]);
    }
    for y in [0.0, top] {
        g.cube(
            "frame",
            [-s - e / 2.0, y - e / 2.0, -s - e / 2.0],
            [s + e / 2.0, y + e / 2.0, -s + e / 2.0],
        );
        g.cube(
            "frame",
            [-s - e / 2.0, y - e / 2.0, s - e / 2.0],
            [s + e / 2.0, y + e / 2.0, s + e / 2.0],
        );
    }
    g.carve(ShapeSpec::Box {
        min: [-2.0, -2.0, -2.0],
        max: [2.0, 0.0, 2.0],
    });
}

fn barrel(g: &mut Gen) {
    let h = 1.0 * g.tall;
    g.cyl("wood", [0.0, 0.0, 0.0], h, 0.36);
    g.cyl("wood", [0.0, h * 0.2, 0.0], h * 0.6, 0.4);
    for y in [0.12, h - 0.18] {
        g.cyl("bands", [0.0, y, 0.0], 0.06, 0.39);
    }
}

fn chest(g: &mut Gen) {
    let (w, d, h) = (0.6, 0.38, 0.55 * g.tall);
    g.cube("wood", [-w, 0.0, -d], [w, h, d]);
    // Rounded lid.
    g.fill(
        "wood",
        ShapeSpec::Capsule {
            a: [-w, h, 0.0],
            b: [w, h, 0.0],
            radius: d,
        },
    );
    g.carve(ShapeSpec::Box {
        min: [-w - 1.0, -2.0, -2.0],
        max: [-w, 2.0, 2.0],
    });
    g.carve(ShapeSpec::Box {
        min: [w, -2.0, -2.0],
        max: [w + 1.0, 2.0, 2.0],
    });
    for x in [-w * 0.6, w * 0.6] {
        g.cube("bands", [x - 0.05, 0.0, -d - 0.02], [x + 0.05, h + d - 0.02, d + 0.02]);
    }
    g.cube("lock", [-0.08, h - 0.12, d], [0.08, h + 0.06, d + 0.06]);
}

fn lamp(g: &mut Gen) {
    let h = 0.85 * g.tall;
    g.cyl("post", [0.0, 0.0, 0.0], 0.04, 0.07);
    g.cyl("post", [0.0, 0.0, 0.0], h, 0.025);
    g.cap("post", [0.0, h, 0.0], [0.16, h + 0.04, 0.0], 0.02);
    g.cube("light", [0.12, h - 0.1, -0.04], [0.2, h, 0.04]);
    g.cube("post", [0.11, h, -0.05], [0.21, h + 0.03, 0.05]);
}

fn fence(g: &mut Gen) {
    let posts = 4;
    let gap = 0.7;
    let h = 0.9 * g.tall;
    for i in 0..posts {
        let x = i as f64 * gap;
        g.cube("wood", [x - 0.05, 0.0, -0.05], [x + 0.05, h, 0.05]);
        g.cube("wood", [x - 0.03, h, -0.03], [x + 0.03, h + 0.05, 0.03]);
    }
    let end = (posts - 1) as f64 * gap;
    for y in [h * 0.35, h * 0.75] {
        g.cube("wood", [0.0, y - 0.04, -0.025], [end, y + 0.04, 0.025]);
    }
}

fn creature(g: &mut Gen) {
    let leg = 0.35 * g.tall;
    let body_r = g.rng.range(0.26, 0.32);
    let len = g.rng.range(0.25, 0.4);
    g.cap("body", [-len, leg + body_r * 0.7, 0.0], [len, leg + body_r * 0.7, 0.0], body_r);
    for (x, z) in [(-len, -0.15), (-len, 0.15), (len, -0.15), (len, 0.15)] {
        g.cyl("legs", [x * 0.8, 0.0, z], leg + 0.1, 0.06);
    }
    let hx = len + body_r * 0.9;
    let hy = leg + body_r * 1.4;
    g.sphere("head", [hx, hy, 0.0], 0.2);
    g.sphere("head", [hx + 0.17, hy - 0.05, 0.0], 0.1);
    for z in [-0.09, 0.09] {
        g.sphere("eyes", [hx + 0.15, hy + 0.06, z], 0.035);
        g.cap("head", [hx - 0.05, hy + 0.15, z * 1.3], [hx - 0.08, hy + 0.27, z * 1.6], 0.04);
    }
    g.cap(
        "body",
        [-len - body_r * 0.8, leg + body_r, 0.0],
        [-len - body_r * 1.3, leg + body_r * 1.5, 0.0],
        0.035,
    );
}

fn coin(g: &mut Gen) {
    // Upright disc facing z.
    g.fill(
        "coin",
        ShapeSpec::Capsule {
            a: [0.0, 0.5, -0.05],
            b: [0.0, 0.5, 0.05],
            radius: 0.5,
        },
    );
    g.carve(ShapeSpec::Box {
        min: [-1.0, -1.0, 0.07],
        max: [1.0, 2.0, 1.0],
    });
    g.carve(ShapeSpec::Box {
        min: [-1.0, -1.0, -1.0],
        max: [1.0, 2.0, -0.07],
    });
}

fn scale_shape(s: &ShapeSpec, k: f64) -> ShapeSpec {
    let m = |v: [f64; 3]| [v[0] * k, v[1] * k, v[2] * k];
    match *s {
        ShapeSpec::Sphere { center, radius } => ShapeSpec::Sphere {
            center: m(center),
            radius: radius * k,
        },
        ShapeSpec::Box { min, max } => ShapeSpec::Box { min: m(min), max: m(max) },
        ShapeSpec::Cylinder { base, height, radius } => ShapeSpec::Cylinder {
            base: m(base),
            height: height * k,
            radius: radius * k,
        },
        ShapeSpec::Capsule { a, b, radius } => ShapeSpec::Capsule {
            a: m(a),
            b: m(b),
            radius: radius * k,
        },
    }
}

fn bounds(s: &ShapeSpec) -> ([f64; 3], [f64; 3]) {
    match *s {
        ShapeSpec::Sphere { center: c, radius: r } => ([c[0] - r, c[1] - r, c[2] - r], [c[0] + r, c[1] + r, c[2] + r]),
        ShapeSpec::Box { min, max } => (
            [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])],
            [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])],
        ),
        ShapeSpec::Cylinder {
            base: b,
            height: h,
            radius: r,
        } => ([b[0] - r, b[1], b[2] - r], [b[0] + r, b[1] + h, b[2] + r]),
        ShapeSpec::Capsule { a, b, radius: r } => (
            [a[0].min(b[0]) - r, a[1].min(b[1]) - r, a[2].min(b[2]) - r],
            [a[0].max(b[0]) + r, a[1].max(b[1]) + r, a[2].max(b[2]) + r],
        ),
    }
}

/// Lay out a model. Errors name the field that is wrong.
pub fn build(spec: &ModelSpec, seed: u32) -> Result<Model, (String, String)> {
    let kind = KINDS.iter().find(|k| k.name == spec.kind).ok_or_else(|| {
        (
            "kind".to_string(),
            format!(
                "no kind '{}'; kinds: {}",
                spec.kind,
                KINDS.iter().map(|k| k.name).collect::<Vec<_>>().join(", ")
            ),
        )
    })?;
    if !(spec.tall.is_finite() && (0.5..=2.0).contains(&spec.tall)) {
        return Err(("tall".into(), "0.5 to 2".into()));
    }
    if !(spec.size.is_finite() && (spec.size == 0.0 || (0.2..=MAX_SHAPES_SIDE).contains(&spec.size))) {
        return Err(("size".into(), format!("0.2 to {MAX_SHAPES_SIDE} metres (0: the kind's size)")));
    }
    for slot in spec.materials.keys() {
        if !kind.slots.iter().any(|(s, _)| s == slot) {
            return Err((
                format!("materials.{slot}"),
                format!(
                    "a {} has no part '{slot}'; its parts: {}",
                    kind.name,
                    kind.slots.iter().map(|(s, _)| *s).collect::<Vec<_>>().join(", ")
                ),
            ));
        }
    }
    let mut g = Gen {
        rng: Rng::new(seed),
        tall: spec.tall,
        parts: Vec::new(),
    };
    (kind.build)(&mut g);
    // Units are "of the size": scale so the main dimension is the size,
    // then shrink if any side passes the limit.
    let size = if spec.size > 0.0 { spec.size } else { base_size(kind.name) };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (_, s, carve) in &g.parts {
        if *carve {
            continue;
        }
        let (a, b) = bounds(s);
        for i in 0..3 {
            lo[i] = lo[i].min(a[i]);
            hi[i] = hi[i].max(b[i]);
        }
    }
    let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let main = ext[1].max(1e-6);
    let mut k = size / main;
    let widest = ext.iter().cloned().fold(0.0, f64::max) * k;
    if widest > MAX_SHAPES_SIDE - 0.25 {
        k *= (MAX_SHAPES_SIDE - 0.25) / widest;
    }
    let mut materials: BTreeMap<String, MaterialRef> = kind
        .slots
        .iter()
        .map(|(s, m)| (s.to_string(), MaterialRef::Name(m.to_string())))
        .collect();
    for (s, m) in &spec.materials {
        materials.insert(s.clone(), m.clone());
    }
    let parts: Vec<ShapePart> = g
        .parts
        .iter()
        .map(|(slot, s, carve)| ShapePart {
            shape: scale_shape(s, k),
            material: if *carve { None } else { Some(materials[*slot].clone()) },
            carve: *carve,
        })
        .collect();
    debug_assert!(parts.len() <= MAX_SHAPE_PARTS, "{} has {} parts", kind.name, parts.len());
    Ok(Model {
        kind: kind.name.into(),
        size_m: ext.map(|e| (e * k * 100.0).round() / 100.0),
        materials,
        used: Vec::new(),
        parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_builds_within_limits_for_many_seeds() {
        for k in KINDS {
            for tall in [0.5, 1.0, 2.0] {
                for seed in 0..12 {
                    let spec = ModelSpec {
                        kind: k.name.into(),
                        tall,
                        size: if seed % 3 == 0 { MAX_SHAPES_SIDE } else { 0.0 },
                        ..ModelSpec::default()
                    };
                    let m = build(&spec, seed).unwrap();
                    assert!(m.parts.len() <= MAX_SHAPE_PARTS, "{} {}", k.name, m.parts.len());
                    assert!(
                        m.size_m.iter().all(|s| *s <= MAX_SHAPES_SIDE && *s > 0.05),
                        "{} {:?}",
                        k.name,
                        m.size_m
                    );
                    assert!(m.parts.iter().any(|p| !p.carve));
                }
            }
        }
    }

    #[test]
    fn words_pick_kind_size_and_materials() {
        let (s, used) = spec_from_words("a big snowy pine");
        assert_eq!(s.kind, "pine");
        assert!(s.size > 7.0, "{used:?}");
        assert_eq!(s.materials["leaves"], MaterialRef::Name("snow".into()));
        let (s, _) = spec_from_words("small wooden tree house with a red roof");
        assert_eq!(s.kind, "house");
        assert_eq!(s.materials["roof"], MaterialRef::Name("brick_red".into()));
        assert_eq!(s.materials["walls"], MaterialRef::Name("bark".into()));
        let (s, _) = spec_from_words("a red dog");
        assert_eq!(s.materials["body"], MaterialRef::Name("figure_cloth_red".into()));
        let (s, _) = spec_from_words("glowing blue crystal");
        assert_eq!(s.kind, "crystal");
        assert_eq!(s.materials["crystal"], MaterialRef::Name("window".into()));
        let m = build(&s, 4).unwrap();
        assert_eq!(build(&s, 4).unwrap().parts, m.parts);
        assert_ne!(build(&s, 5).unwrap().parts, m.parts);
    }

    #[test]
    fn bad_specs_name_the_field() {
        let e = build(
            &ModelSpec {
                kind: "spaceship".into(),
                ..ModelSpec::default()
            },
            0,
        )
        .unwrap_err();
        assert_eq!(e.0, "kind");
        let mut s = ModelSpec::default();
        s.materials.insert("wheels".into(), "rock".into());
        assert_eq!(build(&s, 0).unwrap_err().0, "materials.wheels");
    }
}
