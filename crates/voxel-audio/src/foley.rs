//! Words to sound from real recordings: the way a foley artist builds a
//! game hit, as Hum takes. "sword clash" is a short steel impact, a second
//! one a little slower under it, a punch's body and a low boom; each
//! layer is found in the sound library by words ([`Shelf::find`]), cut,
//! re-pitched and filtered, and the layers start together. The recipes
//! follow a battle mix made by hand from real takes (the layers, gains,
//! speeds and cuts per fight moment).
//!
//! [`design`] answers None when the library has nothing for the words:
//! the caller then makes the sound by synthesis instead.

use schemars::JsonSchema;
use serde::Serialize;

use crate::hum::ast::{Pick, Take, TakeSource, fmt_num};
use crate::library::Shelf;

/// One layer of a recipe.
struct Layer {
    /// The layer's name in Hum (`take NAME = ...`).
    name: &'static str,
    /// What to look for in the library (the person's other words, such as
    /// a surface, are added).
    find: &'static str,
    /// Leave out recordings longer than this, seconds.
    max_s: f32,
    gain: f32,
    delay: f32,
    /// Tape speed (0.8 = lower and longer).
    speed: f32,
    /// Keep this many seconds of each recording (0 = all).
    cut: f32,
    hp: f32,
    lp: f32,
    /// Start right on the hit.
    onset: bool,
    /// The person's own words join this layer's search.
    own_words: bool,
}

const fn l(name: &'static str, find: &'static str, gain: f32, speed: f32, cut: f32) -> Layer {
    Layer {
        name,
        find,
        max_s: 4.0,
        gain,
        delay: 0.0,
        speed,
        cut,
        hp: 0.0,
        lp: 0.0,
        onset: true,
        own_words: false,
    }
}

impl Layer {
    const fn hp(mut self, hz: f32) -> Self {
        self.hp = hz;
        self
    }
    const fn lp(mut self, hz: f32) -> Self {
        self.lp = hz;
        self
    }
    const fn at(mut self, s: f32) -> Self {
        self.delay = s;
        self
    }
    const fn own(mut self) -> Self {
        self.own_words = true;
        self
    }
    const fn long(mut self, s: f32) -> Self {
        self.max_s = s;
        self
    }
    const fn swell(mut self) -> Self {
        self.onset = false;
        self
    }
}

struct Recipe {
    name: &'static str,
    /// Any of these words picks the recipe.
    words: &'static [&'static str],
    /// The job, for `meant` (the ears check it fits), if the ears know it.
    meant: Option<&'static str>,
    /// The kind of real recording it should sound like, for the realism
    /// judge (`hum::real`), if the reference knows it.
    real: Option<&'static str>,
    layers: &'static [Layer],
}

const RECIPES: &[Recipe] = &[
    Recipe {
        name: "sword clash: steel on steel, a slower steel under it, a punch's body and a low boom",
        words: &["clash", "clang", "parry", "sword", "blade", "katana", "sabre", "saber", "steel"],
        meant: None,
        real: Some("blade_clash"),
        layers: &[
            l("steel", "sword clash blade", 0.0, 1.0, 0.35).hp(300.0).own(),
            l("steel2", "sword clash blade", -6.0, 0.82, 0.35).hp(300.0).at(0.004),
            l("body", "punch heavy impact", -4.0, 0.8, 0.0),
            l("boom", "low frequency explosion", -9.0, 0.85, 0.6).lp(300.0),
        ],
    },
    Recipe {
        name: "block: a forearm or fist on a guard: punch body, crack, slap and a faint steel tick",
        words: &["block", "guard", "deflect"],
        meant: None,
        real: None,
        layers: &[
            l("body", "punch heavy impact", 0.0, 0.85, 0.0),
            l("crack", "hits punches hit", -2.0, 1.0, 0.28),
            l("slap", "wet towel body", -6.0, 1.0, 0.0),
            l("tick", "sword clash blade", -11.0, 1.0, 0.12).hp(1200.0),
        ],
    },
    Recipe {
        name: "punch: a heavy punch, the crack of the hit, a flesh slap and a low thump",
        words: &["punch", "fist", "hit", "strike", "smack", "kick", "jab", "blow", "melee"],
        meant: None,
        real: Some("punch"),
        layers: &[
            l("body", "punch heavy impact", 0.0, 0.9, 0.0).own(),
            l("crack", "hits punches hit", -3.0, 1.0, 0.28),
            l("slap", "wet towel body", -7.0, 1.0, 0.0),
            l("thump", "punch heavy impact", -5.0, 0.7, 0.0).lp(300.0),
        ],
    },
    Recipe {
        name: "explosion: a low boom, a crunch on top and a rumbling tail",
        words: &["explosion", "explode", "boom", "blast", "bomb", "grenade", "detonate"],
        meant: Some("explosion"),
        real: Some("explosion"),
        layers: &[
            l("low", "low frequency explosion", 0.0, 0.85, 0.0),
            l("crunch", "explosion crunch", -3.0, 0.85, 0.0).own(),
            l("tail", "earth spell impact", -6.0, 1.0, 2.4).long(4.0),
        ],
    },
    Recipe {
        name: "whoosh: a swing through the air",
        words: &["whoosh", "swoosh", "swish", "swing", "woosh", "swipe", "slash"],
        meant: None,
        real: Some("whoosh"),
        layers: &[l("air", "swish swoosh whoosh", 0.0, 1.0, 0.0).own().swell()],
    },
    Recipe {
        name: "landing: a heavy body, the foot on the ground, a slap, a low thud and a little debris",
        words: &["land", "landing", "thud", "fall", "drop"],
        meant: Some("landing"),
        real: Some("bodyfall"),
        layers: &[
            l("body", "punch heavy impact", -7.0, 0.75, 0.0).lp(900.0),
            l("foot", "shoe land", 0.0, 1.0, 0.0).own(),
            l("slap", "wet towel floor", -9.0, 1.0, 0.0).lp(3000.0),
            l("thud", "kick impact", -12.0, 0.65, 0.0).lp(250.0),
            l("debris", "rock falling", -12.0, 1.0, 0.6).at(0.03),
        ],
    },
    Recipe {
        name: "footstep: one step (the surface from your words)",
        words: &["step", "footstep", "footsteps", "walk", "foot"],
        meant: Some("footstep"),
        real: Some("footstep"),
        layers: &[l("step", "footstep shoe walk", 0.0, 1.0, 0.22).own().long(1.5)],
    },
    Recipe {
        name: "running step: a quick step",
        words: &["run", "running", "sprint", "dash"],
        meant: None,
        real: Some("footstep"),
        layers: &[
            l("air", "swish swoosh whoosh", 0.0, 1.0, 0.0).swell(),
            l("step", "shoe run", -4.0, 1.0, 0.0).own().long(1.5),
        ],
    },
    Recipe {
        name: "break: rock breaking, a deep crack and debris falling after",
        words: &["break", "smash", "crack", "shatter", "crumble", "rubble"],
        meant: None,
        real: None,
        layers: &[
            l("break", "rock breaking", 0.0, 1.0, 0.0).own(),
            l("crack", "deep break", -4.0, 0.8, 0.0),
            l("debris", "rock falling", -10.0, 1.0, 0.0).at(0.05),
        ],
    },
    Recipe {
        name: "zap: an electric zap with sparks",
        words: &["zap", "electric", "electricity", "spark", "sparks", "lightning", "shock"],
        meant: None,
        real: Some("electricity"),
        layers: &[
            l("zap", "electro zap", 0.0, 1.0, 0.0).own(),
            l("sparks", "electric sparks", -8.0, 1.0, 0.5).hp(1500.0),
        ],
    },
    Recipe {
        name: "fire: a burst of flame with a swing of air",
        words: &["fire", "flame", "burn", "fireball", "torch"],
        meant: None,
        real: Some("fire"),
        layers: &[
            l("fire", "fire staff flame", 0.0, 1.0, 1.2).own().long(12.0).swell(),
            l("air", "swish swoosh whoosh", -6.0, 0.9, 0.0).swell(),
        ],
    },
];

/// A sound made from recordings.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Designed {
    /// The Hum source: takes and when they start.
    pub source: String,
    /// What the words did.
    pub used: Vec<String>,
    /// Each layer and the recordings it may play.
    pub layers: Vec<DesignedLayer>,
    /// The kind of real recording it should sound like (blade_clash,
    /// punch, explosion, whoosh, bodyfall, footstep, electricity, fire),
    /// for the realism judge; None when the recipe has none.
    pub real_kind: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DesignedLayer {
    pub take: String,
    /// What was looked for.
    pub find: String,
    /// The recordings found (ids), one per play in turn.
    pub ids: Vec<String>,
}

/// How loud a designed effect is made, LUFS.
const TARGET_LUFS: f32 = -12.0;

/// Recordings per layer: a few, so repeated plays (seeds) differ.
const POOL: usize = 4;

/// Make a sound effect from words out of the shelf's recordings, or None
/// when the library has nothing for them.
pub fn design(words: &str, shelf: &Shelf, seed: u32) -> Option<Designed> {
    let raw: Vec<String> = words
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    let has = |w: &[&str]| raw.iter().any(|r| w.contains(&r.as_str()));
    let recipe = RECIPES
        .iter()
        .map(|r| (r, raw.iter().filter(|w| r.words.contains(&w.as_str())).count()))
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(r, n)| (*n, std::cmp::Reverse(RECIPES.iter().position(|x| std::ptr::eq(x, *r)))))
        .map(|(r, _)| r);
    // Changes, as for synthesized sounds.
    let heavy = has(&["heavy", "big", "huge", "giant", "deep", "low"]);
    let light = has(&["light", "small", "tiny", "high", "little"]);
    let short = has(&["short", "quick", "snappy", "tight"]);
    let long = has(&["long", "slow", "lingering"]);
    let room = has(&["echo", "cave", "hall", "room", "reverb", "distant"]);
    let speed_k = if heavy {
        0.85
    } else if light {
        1.15
    } else {
        1.0
    };
    let cut_k = if short {
        0.6
    } else if long {
        1.5
    } else {
        1.0
    };
    let modifiers = [
        "heavy",
        "big",
        "huge",
        "giant",
        "deep",
        "low",
        "light",
        "small",
        "tiny",
        "high",
        "little",
        "short",
        "quick",
        "snappy",
        "tight",
        "long",
        "slow",
        "lingering",
        "echo",
        "cave",
        "hall",
        "room",
        "reverb",
        "distant",
        "a",
        "an",
        "the",
        "of",
        "on",
        "with",
        "and",
        "sound",
    ];
    let own: Vec<&str> = raw
        .iter()
        .map(String::as_str)
        .filter(|w| !modifiers.contains(w) && !recipe.is_some_and(|r| r.words.contains(w)))
        .collect();
    let generic = [Layer {
        name: "take",
        find: "",
        max_s: 8.0,
        gain: 0.0,
        delay: 0.0,
        speed: 1.0,
        cut: 0.0,
        hp: 0.0,
        lp: 0.0,
        onset: true,
        own_words: true,
    }];
    let layers: &[Layer] = recipe.map(|r| r.layers).unwrap_or(&generic);
    let mut used = vec![match recipe {
        Some(r) => format!("recipe {}", r.name),
        None => format!("no recipe for '{words}': the recordings that best match the words"),
    }];
    let mut lines: Vec<String> = Vec::new();
    let mut ats: Vec<String> = Vec::new();
    let mut out_layers = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for (i, ly) in layers.iter().enumerate() {
        let mut q = ly.find.to_string();
        if ly.own_words || recipe.is_none() {
            for w in &own {
                q.push(' ');
                q.push_str(w);
            }
        }
        if q.trim().is_empty() {
            q = words.to_string();
        }
        let max = if long { ly.max_s * 2.0 } else { ly.max_s };
        let found = shelf.find(&q, 24, Some(max));
        // Different recordings than other layers took, a few of them.
        let ids: Vec<String> = found
            .iter()
            .map(|f| f.id.clone())
            .filter(|id| !taken.contains(id) || ly.name.ends_with('2'))
            .take(POOL)
            .collect();
        if ids.is_empty() {
            if i == 0 {
                return None;
            }
            used.push(format!("layer {}: nothing found for '{q}', left out", ly.name));
            continue;
        }
        // A layer that repeats an earlier one plays its recordings in
        // another order.
        let mut ids = ids;
        if ly.name.ends_with('2') {
            let k = 1.min(ids.len() - 1);
            ids.rotate_left(k);
        }
        taken.extend(ids.iter().cloned());
        let mut t = Take {
            sources: ids
                .iter()
                .map(|id| TakeSource {
                    name: id.clone(),
                    from: None,
                    len: None,
                })
                .collect(),
            onset: ly.onset,
            pick: Pick::Cycle,
            vary_cents: 25.0,
            vary_db: 1.0,
            ..Take::default()
        };
        let speed = (ly.speed * speed_k).clamp(0.25, 4.0);
        if (speed - 1.0).abs() > 1e-3 {
            t.speed = (speed * 100.0).round() / 100.0;
        }
        if ly.cut > 0.0 {
            let c = (ly.cut * cut_k * 100.0).round() / 100.0;
            t.len = Some(c);
            t.fade_out = ((c * 0.4).min(0.15) * 1000.0).round() / 1000.0;
        }
        let mut line = t.text(ly.name);
        if ly.hp > 0.0 {
            line.push_str(&format!("\n  filter hp cut={}", fmt_num(ly.hp)));
        }
        if ly.lp > 0.0 {
            line.push_str(&format!("\n  filter lp cut={}", fmt_num(ly.lp)));
        }
        let gain = ly.gain + if heavy && ly.lp > 0.0 { 2.0 } else { 0.0 };
        if gain != 0.0 {
            line.push_str(&format!("\n  level {}", fmt_num(gain)));
        }
        lines.push(format!("// {}: {}", ly.name, q.trim()));
        lines.push(line);
        ats.push(format!("at {} {} x", fmt_num(ly.delay), ly.name));
        used.push(format!("{}: {} ({})", ly.name, ids.join(", "), q.trim()));
        out_layers.push(DesignedLayer {
            take: ly.name.into(),
            find: q.trim().to_string(),
            ids,
        });
    }
    if heavy {
        used.push("heavy: slower (lower) and more low end".into());
    } else if light {
        used.push("light: faster (higher)".into());
    }
    if short {
        used.push("short: shorter cuts".into());
    } else if long {
        used.push("long: longer cuts".into());
    }
    let mut head = format!("// {words}: made from real recordings (sound_find shows them); change any line\n");
    if let Some(m) = recipe.and_then(|r| r.meant) {
        head.push_str(&format!("meant {m}\n"));
    }
    if seed != 0 {
        head.push_str(&format!("seed {seed}\n"));
    }
    if room {
        head.push_str("reverb 0.2\n");
        used.push("echo: a room around it".into());
    }
    let mut body = String::new();
    for l in lines {
        body.push_str(&l);
        body.push('\n');
    }
    for a in ats {
        body.push_str(&a);
        body.push('\n');
    }
    let with_gain = |g: f32| {
        if g == 0.0 {
            format!("{head}{body}")
        } else {
            format!("{head}gain {}\n{body}", fmt_num(g))
        }
    };
    // Bring it to game-effect loudness (about -12 LUFS) without leaning
    // on the limiter: listen, move the gain, listen again.
    let mut g = 0.0f32;
    for _ in 0..3 {
        let Ok((_, r, heard)) = crate::hum::hear_with(&with_gain(g), shelf) else {
            break;
        };
        let lufs = heard.listening.facts.loudness_lufs;
        if lufs <= -100.0 {
            break;
        }
        // At most 3 dB into the limiter.
        let room = 20.0 * (crate::hum::render::CEILING / r.peak_before.max(1e-6)).log10() + 3.0;
        let step = (TARGET_LUFS - lufs + r.limited_db.min(3.0)).min(room);
        if step.abs() < 0.5 {
            break;
        }
        g = (g + step).clamp(-30.0, 12.0).round();
    }
    if g != 0.0 {
        used.push(format!("gain {}: about {TARGET_LUFS} LUFS, a game effect's loudness", fmt_num(g)));
    }
    let src = with_gain(g);
    Some(Designed {
        source: src,
        used,
        layers: out_layers,
        real_kind: recipe.and_then(|r| r.real),
    })
}
