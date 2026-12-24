//! Words to sound from real recordings: the way a foley artist builds a
//! game hit, as Hum takes. "sword clash" is a short steel impact, a second
//! one a little slower under it, a punch's body and a low boom; each
//! layer is found in the sound library by words ([`Shelf::find`]), cut,
//! re-pitched and filtered, and the layers start together. The recipes
//! follow a battle mix made by hand from real takes (the layers, gains,
//! speeds and cuts per fight moment).
//!
//! The recipe is the one whose words weigh most (stemmed; a word that
//! names the thing, like "anvil" or "door", outweighs a broad one like
//! "hit" or "blade"). Besides the fight recipes there are generic ones
//! (doors, glass, bells, water, weather, wood, metal, guns, animals,
//! vehicles, voices, machines, cloth, scrapes...): they take the 1-3
//! recordings whose names, tags or folders match the words, or that a
//! listening model heard as what the words name (the AudioSet classes in
//! the index's `yamnet_top3`, when it has them), recordings before
//! designed sounds, and shape them lightly. Several versions (other
//! recordings first, fewer layers) are rendered and judged like real
//! recordings of the kind ([`crate::hum::real`], [`crate::hum::synth`]
//! and the class match); the best is kept.
//!
//! [`design_or_explain`] says plainly when the library has nothing that
//! fits ([`NoFit`]): what was searched and what to do. It never falls back
//! to synthesis by itself; the caller may synthesize when asked to, or
//! when the words are abstract ([`is_abstract`]: an interface beep, a
//! power-up, magic).

use schemars::JsonSchema;
use serde::Serialize;

use crate::hum::ast::{Pick, Take, TakeSource, fmt_num};
use crate::library::{Found, Shelf};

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
    /// Words that pick the recipe, each with its weight: a word that
    /// names the thing (anvil, door, bell) counts fully, a broad one (hit,
    /// blade) only a little, so "metal pipe hit" is a metal hit, not a
    /// punch. Compared stemmed ("falls" is "fall").
    words: &'static [(&'static str, f32)],
    /// What a recording of it is heard as (AudioSet class names), for
    /// libraries whose index says what a listening model heard.
    classes: &'static [&'static str],
    /// The job, for `meant` (the ears check it fits), if the ears know it.
    meant: Option<&'static str>,
    /// The kind of real recording it should sound like, for the realism
    /// judge (`hum::real`), if the reference knows it.
    real: Option<&'static str>,
    layers: &'static [Layer],
    /// A generic recipe: the person's own words lead the search, and a
    /// recording must match them (by name, tags, folder or what it was
    /// heard as) to be used at all.
    generic: bool,
}

const fn fight(
    name: &'static str,
    words: &'static [(&'static str, f32)],
    classes: &'static [&'static str],
    real: Option<&'static str>,
    layers: &'static [Layer],
) -> Recipe {
    Recipe {
        name,
        words,
        classes,
        meant: None,
        real,
        layers,
        generic: false,
    }
}

const fn generic(
    name: &'static str,
    words: &'static [(&'static str, f32)],
    classes: &'static [&'static str],
    real: Option<&'static str>,
    layers: &'static [Layer],
) -> Recipe {
    Recipe {
        name,
        words,
        classes,
        meant: None,
        real,
        layers,
        generic: true,
    }
}

/// One recording, shaped lightly: the generic recipes' layer.
const ONE: &[Layer] = &[l("take", "", 0.0, 1.0, 0.0).own().long(8.0)];
/// One short hit.
const ONE_HIT: &[Layer] = &[l("take", "", 0.0, 1.0, 0.6).own().long(3.0)];
/// A longer sound (rain, engines, crowds): up to 4 s of it.
const ONE_BED: &[Layer] = &[l("take", "", 0.0, 1.0, 4.0).own().long(30.0).swell()];

const RECIPES: &[Recipe] = &[
    fight(
        "sword clash: a short steel impact, a slower steel under it and a little body (short, like real clashes)",
        &[
            ("clash", 1.2),
            ("clang", 0.7),
            ("parry", 1.2),
            ("katana", 1.0),
            ("sabre", 1.0),
            ("saber", 1.0),
            ("sword", 0.5),
            ("dagger", 0.5),
            ("blade", 0.4),
            ("steel", 0.4),
            ("block", 0.3),
            ("axe", 0.2),
        ],
        &["Clang", "Chink, clink", "Ding", "Sword"],
        Some("blade_clash"),
        &[
            l("steel", "sword clash blade", 0.0, 1.0, 0.2).hp(300.0).own(),
            l("steel2", "sword clash blade", -9.0, 0.85, 0.14).hp(300.0).at(0.004),
            l("body", "punch heavy impact", -12.0, 0.9, 0.12),
        ],
    ),
    fight(
        "metal hit: metal struck (an anvil, a pipe, armour, a shield), ringing a little",
        &[
            ("metal", 1.0),
            ("pipe", 1.0),
            ("anvil", 1.3),
            ("hammer", 0.6),
            ("armor", 0.9),
            ("armour", 0.9),
            ("shield", 0.9),
            ("helmet", 1.0),
            ("bucket", 1.0),
            ("pan", 1.0),
            ("pot", 0.9),
            ("iron", 0.9),
            ("mace", 0.6),
            ("clang", 0.8),
            ("clanking", 0.6),
            ("bang", 0.4),
            ("hit", 0.2),
            ("spoon", 0.4),
        ],
        &["Clang", "Ding", "Bang", "Anvil", "Hammer"],
        Some("metal_clang"),
        &[
            l("metal", "metal clang hit", 0.0, 1.0, 0.6).own(),
            l("thud", "metal impact heavy", -10.0, 0.9, 0.2).lp(2000.0),
        ],
    ),
    fight(
        "punch: a heavy punch, the crack of the hit and a low thump",
        &[
            ("punch", 1.0),
            ("fist", 1.0),
            ("jab", 1.0),
            ("uppercut", 1.3),
            ("kick", 0.9),
            ("knee", 0.8),
            ("elbow", 0.8),
            ("headbutt", 1.3),
            ("smack", 0.8),
            ("slap", 1.0),
            ("hit", 0.35),
            ("strike", 0.35),
            ("blow", 0.4),
            ("melee", 0.6),
            ("bash", 0.6),
            ("stomach", 0.3),
            ("face", 0.3),
            ("bag", 0.3),
            ("palm", 0.5),
            ("forearm", 0.6),
            ("stab", 0.8),
            ("stabs", 0.8),
            ("flesh", 0.6),
            ("block", 0.5),
        ],
        &["Whack, thwack", "Slap, smack", "Thump, thud", "Thunk"],
        Some("punch"),
        &[
            l("body", "punch heavy impact", 0.0, 0.9, 0.3).own(),
            l("crack", "hits punches hit", -5.0, 1.0, 0.18),
            l("thump", "punch heavy impact", -9.0, 0.75, 0.25).lp(300.0),
        ],
    ),
    fight(
        "explosion: a low boom, a crunch on top and a rumbling tail",
        &[
            ("explosion", 1.2),
            ("explode", 1.2),
            ("boom", 1.0),
            ("blast", 1.0),
            ("bomb", 1.0),
            ("grenade", 1.0),
            ("detonate", 1.0),
            ("shockwave", 1.0),
            ("eruption", 0.8),
            ("volcano", 0.8),
            ("firework", 0.8),
            ("fireworks", 0.8),
            ("firecracker", 0.8),
        ],
        &["Explosion", "Boom", "Burst, pop"],
        Some("explosion"),
        &[
            l("low", "low frequency explosion", 0.0, 0.85, 0.0),
            l("crunch", "explosion crunch", -3.0, 0.85, 0.0).own(),
            l("tail", "earth spell impact", -8.0, 1.0, 2.0).long(4.0),
        ],
    ),
    generic(
        "gun: a shot",
        &[
            ("gun", 1.2),
            ("gunshot", 1.3),
            ("pistol", 1.2),
            ("rifle", 1.2),
            ("shot", 0.6),
            ("shoot", 0.8),
            ("cannon", 1.0),
            ("bullet", 0.9),
            ("machine", 0.2),
        ],
        &["Gunshot, gunfire", "Machine gun", "Cap gun", "Artillery fire", "Explosion"],
        Some("explosion"),
        ONE_HIT,
    ),
    fight(
        "whoosh: a swing through the air",
        &[
            ("whoosh", 1.2),
            ("swoosh", 1.2),
            ("swish", 1.2),
            ("swing", 1.1),
            ("woosh", 1.2),
            ("swipe", 1.0),
            ("slash", 0.8),
            ("miss", 0.8),
            ("thrust", 0.9),
            ("spin", 0.4),
            ("spinning", 0.4),
            ("flying", 0.6),
            ("past", 0.4),
            ("arrow", 0.5),
        ],
        &["Whoosh, swoosh, swish", "Arrow"],
        Some("whoosh"),
        &[l("air", "swish swoosh whoosh", 0.0, 1.0, 0.0).own().swell()],
    ),
    Recipe {
        name: "landing: a body on the ground: the fall, a slap and a low thud",
        words: &[
            ("land", 1.0),
            ("landing", 1.0),
            ("thud", 1.0),
            ("fall", 1.0),
            ("bodyfall", 1.3),
            ("drop", 0.7),
            ("dropping", 0.7),
            ("dropped", 0.7),
            ("body", 0.5),
            ("slam", 0.6),
            ("down", 0.8),
            ("tumble", 1.0),
            ("roll", 0.8),
            ("dodge", 0.6),
            ("ground", 0.3),
            ("dirt", 0.3),
            ("gravel", 0.3),
            ("mud", 0.3),
        ],
        classes: &["Thump, thud", "Thunk"],
        meant: Some("landing"),
        real: Some("bodyfall"),
        layers: &[
            l("foot", "shoe land", 0.0, 1.0, 0.35).own(),
            l("body", "punch heavy impact", -8.0, 0.75, 0.3).lp(900.0),
            l("slap", "wet towel floor", -10.0, 1.0, 0.25).lp(3000.0),
        ],
        generic: false,
    },
    Recipe {
        name: "footstep: one step (the surface from your words)",
        words: &[
            ("step", 1.2),
            ("footstep", 2.0),
            ("footsteps", 2.0),
            ("walk", 1.1),
            ("walking", 1.1),
            ("foot", 1.0),
            ("boots", 1.2),
            ("boot", 1.2),
            ("heels", 0.9),
            ("staircase", 0.6),
        ],
        classes: &["Walk, footsteps"],
        meant: Some("footstep"),
        real: Some("footstep"),
        layers: &[l("step", "footstep shoe walk", 0.0, 1.0, 0.22).own().long(1.5)],
        generic: false,
    },
    fight(
        "running step: a quick step",
        &[("run", 1.0), ("running", 1.0), ("sprint", 1.0), ("sprinting", 1.0), ("dash", 0.8)],
        &["Run", "Walk, footsteps"],
        Some("footstep"),
        &[l("step", "shoe run step", 0.0, 1.0, 0.25).own().long(1.5)],
    ),
    fight(
        "bone break: a crack of bone",
        &[("bone", 1.3), ("snap", 0.5), ("crack", 0.4)],
        &["Crack", "Breaking", "Snap"],
        None,
        &[l("crack", "bone break snap", 0.0, 1.0, 0.0).own()],
    ),
    generic(
        "glass: glass clinking or breaking",
        &[
            ("glass", 1.2),
            ("glasses", 1.2),
            ("shatter", 1.0),
            ("shatters", 1.0),
            ("window", 0.8),
            ("bottle", 0.9),
            ("clink", 1.0),
            ("clinking", 1.0),
            ("wine", 0.5),
            ("ice", 0.5),
        ],
        &["Glass", "Chink, clink", "Shatter", "Breaking"],
        None,
        ONE,
    ),
    fight(
        "break: something breaking, a deep crack and debris after",
        &[
            ("break", 1.0),
            ("breaks", 1.0),
            ("breaking", 1.0),
            ("smash", 1.0),
            ("smashed", 1.0),
            ("crack", 0.8),
            ("crumble", 1.0),
            ("crumbling", 1.0),
            ("rubble", 1.0),
            ("snap", 0.7),
            ("snapping", 0.7),
            ("landslide", 0.8),
            ("crash", 0.7),
            ("rumble", 0.6),
            ("earthquake", 1.0),
            ("avalanche", 1.0),
        ],
        &["Breaking", "Crack", "Smash, crash", "Crumbling", "Shatter"],
        None,
        &[
            l("break", "break crack destruction", 0.0, 1.0, 0.0).own(),
            l("debris", "rock falling debris", -10.0, 1.0, 0.8).at(0.05),
        ],
    ),
    fight(
        "zap: an electric zap with sparks",
        &[
            ("zap", 1.2),
            ("electric", 1.1),
            ("electricity", 1.1),
            ("spark", 1.0),
            ("sparks", 1.0),
            ("lightning", 0.5),
            ("shock", 0.8),
            ("static", 0.6),
        ],
        &["Zap", "Buzz", "Crackle", "Static", "Electricity"],
        Some("electricity"),
        &[
            l("zap", "electro zap electric", 0.0, 1.0, 0.0).own(),
            l("sparks", "electric sparks", -8.0, 1.0, 0.5).hp(1500.0),
        ],
    ),
    fight(
        "fire: a burst of flame",
        &[
            ("fire", 1.0),
            ("flame", 1.0),
            ("flames", 1.0),
            ("burn", 1.0),
            ("burning", 1.0),
            ("fireball", 1.2),
            ("torch", 1.0),
            ("campfire", 1.2),
            ("crackling", 0.6),
        ],
        &["Fire", "Crackle"],
        Some("fire"),
        &[l("fire", "fire flame burn", 0.0, 1.0, 1.5).own().long(12.0).swell()],
    ),
    generic(
        "door: a door (knock, slam, creak, open or close)",
        &[
            ("door", 1.2),
            ("knock", 1.0),
            ("knocking", 1.0),
            ("hinge", 1.0),
            ("gate", 0.8),
            ("drawer", 1.0),
            ("cupboard", 1.0),
            ("latch", 0.8),
            ("creak", 0.6),
            ("slam", 0.6),
        ],
        &[
            "Door",
            "Knock",
            "Slam",
            "Creak",
            "Squeak",
            "Sliding door",
            "Cupboard open or close",
            "Drawer open or close",
        ],
        None,
        ONE,
    ),
    generic(
        "bell: a bell, chime or gong",
        &[
            ("bell", 1.3),
            ("bells", 1.3),
            ("chime", 1.2),
            ("chimes", 1.2),
            ("gong", 1.3),
            ("ding", 0.8),
            ("doorbell", 1.3),
            ("ringing", 0.4),
        ],
        &[
            "Bell",
            "Church bell",
            "Ding",
            "Chime",
            "Wind chime",
            "Gong",
            "Jingle bell",
            "Bicycle bell",
            "Doorbell",
        ],
        None,
        ONE,
    ),
    generic(
        "water: water splashing, pouring, dripping or flowing",
        &[
            ("water", 1.2),
            ("splash", 1.1),
            ("splashing", 1.1),
            ("pour", 1.0),
            ("pouring", 1.0),
            ("drip", 1.0),
            ("dripping", 1.0),
            ("drop", 0.3),
            ("wave", 1.0),
            ("waves", 1.0),
            ("sea", 0.9),
            ("stream", 1.0),
            ("river", 1.0),
            ("waterfall", 1.2),
            ("bubble", 1.0),
            ("bubbles", 1.0),
            ("boiling", 1.0),
            ("pond", 0.8),
            ("puddle", 0.8),
            ("splatter", 0.9),
            ("blood", 0.5),
            ("liquid", 0.8),
            ("flush", 0.8),
            ("tap", 0.4),
            ("shower", 0.9),
            ("gargling", 0.7),
        ],
        &[
            "Water",
            "Splash, splatter",
            "Pour",
            "Drip",
            "Stream",
            "Waves, surf",
            "Bubble",
            "Liquid",
            "Trickle, dribble",
        ],
        None,
        ONE,
    ),
    generic(
        "weather: rain, thunder or wind",
        &[
            ("rain", 1.2),
            ("drizzle", 1.2),
            ("thunder", 1.2),
            ("thunderstorm", 1.3),
            ("storm", 1.0),
            ("wind", 1.1),
            ("gust", 1.0),
            ("breeze", 1.0),
            ("hail", 1.0),
            ("lightning", 0.9),
        ],
        &[
            "Rain",
            "Rain on surface",
            "Raindrop",
            "Thunder",
            "Thunderstorm",
            "Wind",
            "Wind noise (microphone)",
        ],
        None,
        ONE_BED,
    ),
    generic(
        "wood: wood struck, knocked or chopped",
        &[
            ("wood", 1.1),
            ("wooden", 1.1),
            ("staff", 0.5),
            ("crate", 0.6),
            ("plank", 1.0),
            ("log", 0.8),
            ("chop", 0.8),
            ("chopping", 0.8),
            ("branch", 0.6),
            ("stick", 0.6),
            ("tree", 0.4),
        ],
        &["Wood", "Knock", "Whack, thwack", "Wood block", "Chop"],
        None,
        ONE_HIT,
    ),
    generic(
        "animal: the animal the words name",
        &[
            ("dog", 1.3),
            ("bark", 1.0),
            ("cat", 1.3),
            ("meow", 1.3),
            ("purr", 1.0),
            ("bird", 1.2),
            ("birds", 1.2),
            ("horse", 1.2),
            ("cow", 1.3),
            ("sheep", 1.3),
            ("goat", 1.3),
            ("pig", 1.3),
            ("duck", 1.3),
            ("goose", 1.3),
            ("frog", 1.3),
            ("cricket", 1.3),
            ("crickets", 1.3),
            ("cicada", 1.3),
            ("cicadas", 1.3),
            ("insect", 1.2),
            ("insects", 1.2),
            ("bee", 1.3),
            ("mosquito", 1.3),
            ("owl", 1.3),
            ("crow", 1.2),
            ("pigeon", 1.3),
            ("lion", 1.3),
            ("wolf", 1.3),
            ("snake", 1.3),
            ("mouse", 0.9),
            ("rooster", 1.3),
            ("hen", 1.3),
            ("chicken", 1.3),
            ("elephant", 1.3),
            ("monkey", 1.3),
            ("monkeys", 1.3),
            ("bear", 1.2),
            ("whale", 1.3),
            ("seagull", 1.3),
            ("seagulls", 1.3),
            ("woodpecker", 1.3),
            ("growl", 1.0),
            ("growling", 1.0),
            ("howl", 1.0),
            ("howling", 1.0),
            ("roar", 1.0),
            ("chirp", 1.0),
            ("chirping", 1.0),
            ("animal", 1.2),
            ("animals", 1.2),
            ("creature", 1.0),
            ("monster", 1.0),
            ("bleating", 1.2),
            ("neighing", 1.2),
            ("quacking", 1.2),
            ("croaking", 1.2),
            ("oinking", 1.2),
            ("mooing", 1.2),
            ("hooting", 1.2),
            ("cawing", 1.2),
            ("cooing", 1.2),
            ("squeak", 0.3),
        ],
        &[
            "Animal",
            "Dog",
            "Bark",
            "Cat",
            "Meow",
            "Bird",
            "Horse",
            "Livestock, farm animals, working animals",
            "Insect",
            "Roar",
            "Growling",
            "Howl",
        ],
        None,
        ONE,
    ),
    generic(
        "vehicle: an engine, a car or another vehicle",
        &[
            ("car", 1.2),
            ("engine", 1.2),
            ("truck", 1.2),
            ("bus", 1.2),
            ("motorcycle", 1.3),
            ("train", 1.2),
            ("subway", 1.2),
            ("helicopter", 1.3),
            ("airplane", 1.3),
            ("plane", 1.2),
            ("jet", 1.2),
            ("boat", 1.2),
            ("motor", 1.0),
            ("tires", 1.0),
            ("tire", 0.8),
            ("siren", 1.3),
            ("horn", 0.9),
            ("traffic", 1.2),
            ("vehicle", 1.2),
            ("revving", 1.0),
            ("idling", 1.0),
            ("bicycle", 1.0),
            ("skateboard", 1.0),
        ],
        &[
            "Vehicle",
            "Car",
            "Engine",
            "Truck",
            "Motorcycle",
            "Train",
            "Aircraft",
            "Helicopter",
            "Boat, Water vehicle",
            "Siren",
            "Vehicle horn, car horn, honking",
        ],
        None,
        ONE_BED,
    ),
    generic(
        "voices: people (a shout, a cry, laughter, a crowd)",
        &[
            ("crowd", 1.2),
            ("cheer", 1.1),
            ("cheering", 1.1),
            ("applause", 1.2),
            ("clapping", 1.0),
            ("laugh", 1.2),
            ("laughing", 1.2),
            ("scream", 1.2),
            ("screaming", 1.2),
            ("shout", 1.2),
            ("shouting", 1.2),
            ("yell", 1.2),
            ("cry", 1.0),
            ("crying", 1.0),
            ("grunt", 1.2),
            ("groan", 1.2),
            ("pain", 0.6),
            ("breathing", 1.0),
            ("cough", 1.2),
            ("coughing", 1.2),
            ("sneeze", 1.2),
            ("sneezing", 1.2),
            ("whisper", 1.2),
            ("whispering", 1.2),
            ("voice", 1.2),
            ("speech", 1.2),
            ("talk", 1.0),
            ("murmur", 1.1),
            ("gasp", 1.0),
            ("gasping", 1.0),
            ("snoring", 1.2),
            ("burp", 1.2),
            ("hiccup", 1.2),
            ("war", 0.5),
            ("children", 0.8),
            ("baby", 0.8),
            ("man", 0.4),
            ("woman", 0.4),
            ("soldiers", 0.5),
        ],
        &[
            "Speech",
            "Shout",
            "Yell",
            "Screaming",
            "Laughter",
            "Crowd",
            "Cheering",
            "Grunt",
            "Groan",
            "Human voice",
        ],
        None,
        ONE,
    ),
    generic(
        "machine: a machine, motor, tool or mechanism",
        &[
            ("machine", 1.0),
            ("mechanism", 1.1),
            ("gear", 1.1),
            ("gears", 1.1),
            ("drill", 1.2),
            ("saw", 1.0),
            ("chainsaw", 1.3),
            ("fan", 1.0),
            ("printer", 1.2),
            ("clock", 1.1),
            ("ticking", 1.0),
            ("typewriter", 1.3),
            ("keyboard", 1.2),
            ("typing", 1.1),
            ("ratchet", 1.2),
            ("switch", 1.0),
            ("button", 1.0),
            ("click", 0.9),
            ("clicking", 0.9),
            ("lever", 1.0),
            ("blender", 1.3),
            ("vacuum", 1.3),
            ("mower", 1.3),
            ("jackhammer", 1.3),
            ("register", 0.8),
            ("camera", 1.0),
            ("shutter", 1.0),
            ("alarm", 1.0),
            ("buzzer", 1.1),
            ("phone", 1.0),
            ("dial", 1.0),
            ("tone", 0.6),
            ("dryer", 1.1),
            ("shaver", 1.1),
            ("conditioner", 1.1),
            ("microwave", 1.2),
            ("reel", 0.8),
        ],
        &[
            "Mechanisms",
            "Gears",
            "Clicking",
            "Tick",
            "Ratchet, pawl",
            "Power tool",
            "Drill",
            "Machine gun",
            "Typing",
            "Computer keyboard",
            "Alarm",
            "Buzzer",
        ],
        None,
        ONE,
    ),
    generic(
        "cloth and paper: rustling, tearing, flapping",
        &[
            ("cloth", 1.2),
            ("fabric", 1.2),
            ("cape", 1.0),
            ("flag", 1.0),
            ("flapping", 0.9),
            ("flap", 0.9),
            ("rustle", 1.1),
            ("rustling", 1.1),
            ("tear", 1.0),
            ("tearing", 1.0),
            ("rip", 1.0),
            ("cut", 0.8),
            ("cuts", 0.8),
            ("cutting", 0.8),
            ("paper", 1.2),
            ("bag", 0.7),
            ("plastic", 0.7),
            ("crumpling", 1.1),
            ("leaves", 0.9),
            ("page", 1.0),
            ("envelope", 1.0),
            ("zipper", 1.2),
            ("scissors", 1.0),
            ("wings", 0.8),
            ("cards", 0.8),
        ],
        &[
            "Rustle",
            "Tearing",
            "Crumpling, crinkling",
            "Flap",
            "Zipper (clothing)",
            "Rustling leaves",
        ],
        None,
        ONE,
    ),
    generic(
        "scrape: something scraped, dragged or drawn",
        &[
            ("scrape", 1.2),
            ("scraping", 1.2),
            ("drawn", 0.9),
            ("draw", 0.7),
            ("sheath", 1.2),
            ("unsheathe", 1.2),
            ("drag", 1.0),
            ("dragged", 1.0),
            ("grind", 1.0),
            ("grinding", 1.0),
            ("slide", 0.8),
            ("sliding", 0.8),
            ("sanding", 1.3),
            ("sweeping", 1.0),
            ("digging", 1.0),
            ("shovel", 1.0),
            ("squeak", 0.7),
            ("squeaky", 0.7),
            ("creak", 1.2),
            ("creaking", 1.2),
        ],
        &["Scrape", "Squeal", "Grind", "Rub", "Creak", "Squeak"],
        None,
        ONE,
    ),
    generic(
        "small things: coins, keys, chains, cutlery, dishes",
        &[
            ("coin", 1.2),
            ("coins", 1.2),
            ("key", 1.1),
            ("keys", 1.1),
            ("jangle", 1.0),
            ("jangling", 1.0),
            ("chain", 1.1),
            ("mail", 0.6),
            ("jingle", 1.0),
            ("cutlery", 1.2),
            ("dishes", 1.2),
            ("plate", 0.9),
            ("clatter", 1.0),
            ("clattering", 1.0),
            ("clanking", 0.8),
            ("rattle", 1.0),
            ("dice", 1.2),
            ("chips", 0.8),
        ],
        &[
            "Jingle, tinkle",
            "Coin (dropping)",
            "Clatter",
            "Keys jangling",
            "Dishes, pots, and pans",
            "Cutlery, silverware",
            "Rattle",
        ],
        None,
        ONE,
    ),
    generic(
        "pop: a pop or burst",
        &[
            ("pop", 1.1),
            ("popping", 1.1),
            ("balloon", 1.1),
            ("cork", 1.1),
            ("burst", 0.8),
            ("bounce", 0.8),
            ("bouncing", 0.8),
            ("ball", 0.6),
        ],
        &["Burst, pop", "Pop", "Bouncing"],
        None,
        ONE_HIT,
    ),
    generic(
        "food and drink: eating, drinking, cooking",
        &[
            ("eat", 1.1),
            ("eating", 1.1),
            ("chew", 1.2),
            ("chewing", 1.2),
            ("crunchy", 1.0),
            ("bite", 1.0),
            ("drink", 1.1),
            ("drinking", 1.1),
            ("gulp", 1.2),
            ("gulping", 1.2),
            ("slurp", 1.2),
            ("slurping", 1.2),
            ("soup", 1.0),
            ("soda", 1.2),
            ("can", 0.7),
            ("fizz", 1.2),
            ("fizzing", 1.2),
            ("sizzle", 1.2),
            ("sizzling", 1.2),
            ("frying", 1.2),
            ("bacon", 1.0),
            ("popcorn", 1.2),
            ("cereal", 1.0),
            ("kettle", 1.2),
            ("vegetables", 0.8),
            ("food", 1.0),
        ],
        &[
            "Chewing, mastication",
            "Biting",
            "Gargling",
            "Sizzle",
            "Frying (food)",
            "Liquid",
            "Hiss",
        ],
        None,
        ONE,
    ),
    generic(
        "hiss: steam, air or gas hissing, a whistle",
        &[
            ("hiss", 1.1),
            ("hissing", 1.1),
            ("steam", 1.2),
            ("leak", 1.0),
            ("leaking", 1.0),
            ("spray", 1.1),
            ("air", 0.4),
            ("whistle", 1.1),
            ("whistling", 1.0),
        ],
        &["Hiss", "Steam", "Spray", "Whistle", "Steam whistle"],
        None,
        ONE,
    ),
    generic(
        "body: a heartbeat, a stomach",
        &[
            ("heartbeat", 1.3),
            ("heart", 1.1),
            ("stomach", 0.7),
            ("rumbling", 0.6),
            ("pulse", 1.0),
        ],
        &["Heart sounds, heartbeat", "Stomach rumble"],
        None,
        ONE,
    ),
    generic(
        "ball games: a ball struck, bounced or rolling into pins",
        &[
            ("ball", 0.9),
            ("basketball", 1.2),
            ("tennis", 1.2),
            ("golf", 1.2),
            ("baseball", 1.2),
            ("bowling", 1.3),
            ("pins", 0.8),
            ("puck", 1.2),
            ("bat", 0.5),
        ],
        &["Bouncing", "Whack, thwack", "Knock", "Bang"],
        None,
        ONE_HIT,
    ),
    generic(
        "writing and scratching: a pencil, chalk, a record scratched",
        &[
            ("pencil", 1.2),
            ("pen", 1.0),
            ("writing", 1.1),
            ("chalk", 1.2),
            ("scratch", 1.0),
            ("scratching", 1.0),
            ("vinyl", 1.2),
            ("record", 0.6),
        ],
        &["Writing", "Scratch", "Scratching (performance technique)"],
        None,
        ONE,
    ),
    generic(
        "string: a bow string or a plucked string released",
        &[
            ("bow", 0.9),
            ("string", 1.0),
            ("twang", 1.3),
            ("bowstring", 1.3),
            ("pluck", 1.0),
            ("release", 0.3),
        ],
        &["Plucked string instrument", "Arrow"],
        None,
        ONE_HIT,
    ),
    generic(
        "magic: a spell, a magic sound",
        &[
            ("magic", 1.2),
            ("spell", 1.2),
            ("cast", 0.6),
            ("arcane", 1.1),
            ("heal", 1.0),
            ("teleport", 1.0),
            ("portal", 1.0),
            ("ice", 0.4),
        ],
        &["Sound effect", "Whoosh, swoosh, swish"],
        None,
        ONE,
    ),
];

/// Words that name things a person does not hear in the world: interface
/// sounds, retro game sounds, magic. A sound for them may be synthesized
/// when no recording fits.
const ABSTRACT: &[&str] = &[
    "beep",
    "blip",
    "bleep",
    "boop",
    "ui",
    "menu",
    "button",
    "select",
    "confirm",
    "cancel",
    "notification",
    "coin",
    "pickup",
    "powerup",
    "laser",
    "jump",
    "retro",
    "arcade",
    "chiptune",
    "8bit",
    "synth",
    "synthetic",
    "magic",
    "spell",
    "scifi",
    "teleport",
    "portal",
    "bonus",
    "victory",
    "blaster",
    "phaser",
    "warp",
    "heal",
    "buff",
    "debuff",
    "glitch",
];

/// Everyday words and the AudioSet classes (what a listening model like
/// YAMNet names) a recording of them is heard as. Used with libraries
/// whose index carries `yamnet_top3`.
const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("knock", &["Knock", "Door", "Tap"]),
    ("door", &["Door", "Knock", "Slam", "Creak", "Sliding door"]),
    ("slam", &["Slam", "Door", "Bang"]),
    ("creak", &["Creak", "Squeak", "Door"]),
    ("hinge", &["Creak", "Squeak", "Door"]),
    ("drawer", &["Drawer open or close", "Cupboard open or close"]),
    ("cupboard", &["Cupboard open or close", "Door"]),
    ("glass", &["Glass", "Chink, clink", "Shatter"]),
    ("shatter", &["Shatter", "Glass", "Breaking"]),
    ("clink", &["Chink, clink", "Glass"]),
    ("bottle", &["Glass", "Shatter", "Chink, clink"]),
    ("bell", &["Bell", "Church bell", "Ding", "Jingle bell", "Bicycle bell"]),
    ("chime", &["Chime", "Wind chime", "Bell"]),
    ("gong", &["Gong", "Bell"]),
    ("doorbell", &["Doorbell", "Ding-dong"]),
    ("water", &["Water", "Splash, splatter", "Stream", "Pour", "Drip"]),
    ("splash", &["Splash, splatter", "Water", "Plop"]),
    ("pour", &["Pour", "Water", "Fill (with liquid)"]),
    ("drip", &["Drip", "Water", "Raindrop"]),
    ("rain", &["Rain", "Rain on surface", "Raindrop"]),
    ("thunder", &["Thunder", "Thunderstorm"]),
    ("thunderstorm", &["Thunderstorm", "Thunder", "Rain"]),
    ("wind", &["Wind", "Wind noise (microphone)", "Howl"]),
    ("wave", &["Waves, surf", "Ocean"]),
    ("stream", &["Stream", "Water", "Trickle, dribble"]),
    ("bubble", &["Gurgling"]),
    ("boil", &["Boiling", "Gurgling"]),
    ("wood", &["Wood", "Knock", "Wood block", "Whack, thwack"]),
    ("chop", &["Chop", "Wood", "Chopping (food)"]),
    ("metal", &["Clang", "Ding", "Bang"]),
    ("anvil", &["Clang", "Hammer"]),
    ("hammer", &["Hammer", "Clang", "Knock"]),
    ("sword", &["Clang", "Chink, clink"]),
    ("clash", &["Clang", "Chink, clink"]),
    ("punch", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("kick", &["Whack, thwack", "Thump, thud"]),
    ("slap", &["Slap, smack", "Whack, thwack"]),
    ("fall", &["Thump, thud", "Thunk"]),
    ("thud", &["Thump, thud", "Thunk"]),
    ("step", &["Walk, footsteps"]),
    ("footstep", &["Walk, footsteps"]),
    ("walk", &["Walk, footsteps"]),
    ("run", &["Run", "Walk, footsteps"]),
    ("whoosh", &["Whoosh, swoosh, swish"]),
    ("swing", &["Whoosh, swoosh, swish"]),
    ("arrow", &["Arrow", "Whoosh, swoosh, swish"]),
    ("explosion", &["Explosion", "Boom", "Burst, pop"]),
    ("boom", &["Boom", "Explosion"]),
    ("gun", &["Gunshot, gunfire", "Machine gun", "Cap gun"]),
    ("gunshot", &["Gunshot, gunfire", "Cap gun"]),
    ("pistol", &["Gunshot, gunfire", "Cap gun"]),
    ("cannon", &["Artillery fire", "Explosion", "Boom"]),
    ("firework", &["Fireworks", "Firecracker", "Burst, pop"]),
    ("fire", &["Fire", "Crackle"]),
    ("crackle", &["Crackle", "Fire"]),
    ("zap", &["Buzz", "Crackle", "Static"]),
    ("electric", &["Buzz", "Crackle", "Static"]),
    ("break", &["Breaking", "Crack", "Smash, crash"]),
    ("crack", &["Crack", "Breaking"]),
    ("crumble", &["Breaking"]),
    ("dog", &["Dog", "Bark", "Bow-wow", "Yip", "Growling"]),
    ("bark", &["Bark", "Dog"]),
    ("cat", &["Cat", "Meow", "Purr", "Hiss"]),
    ("bird", &["Bird", "Chirp, tweet", "Bird vocalization, bird call, bird song"]),
    ("horse", &["Horse", "Clip-clop", "Neigh, whinny"]),
    ("cow", &["Cattle, bovinae", "Moo"]),
    ("sheep", &["Sheep", "Bleat"]),
    ("goat", &["Goat", "Bleat"]),
    ("pig", &["Pig", "Oink"]),
    ("duck", &["Duck", "Quack"]),
    ("frog", &["Frog", "Croak"]),
    ("insect", &["Insect", "Buzz", "Cricket"]),
    ("bee", &["Bee, wasp, etc.", "Buzz", "Insect"]),
    ("owl", &["Owl", "Hoot"]),
    ("lion", &["Roar", "Roaring cats (lions, tigers)"]),
    ("wolf", &["Howl", "Canidae, dogs, wolves"]),
    ("growl", &["Growling", "Roar"]),
    ("roar", &["Roar", "Growling"]),
    ("chicken", &["Chicken, rooster", "Cluck"]),
    ("car", &["Car", "Vehicle", "Engine"]),
    ("engine", &["Engine", "Vehicle", "Idling"]),
    ("truck", &["Truck", "Vehicle"]),
    ("train", &["Train", "Rail transport"]),
    ("plane", &["Aircraft", "Fixed-wing aircraft, airplane"]),
    ("helicopter", &["Helicopter", "Aircraft"]),
    ("siren", &["Siren", "Emergency vehicle"]),
    ("crowd", &["Crowd", "Cheering", "Hubbub, speech noise, speech babble"]),
    ("cheer", &["Cheering", "Crowd", "Applause"]),
    ("applause", &["Applause", "Clapping"]),
    ("laugh", &["Laughter", "Giggle"]),
    ("scream", &["Screaming", "Yell"]),
    ("shout", &["Shout", "Yell"]),
    ("cry", &["Shout", "Yell", "Crying, sobbing"]),
    ("grunt", &["Grunt", "Groan"]),
    ("voice", &["Speech"]),
    ("machine", &["Mechanisms", "Machine gun"]),
    ("gear", &["Gears", "Mechanisms", "Ratchet, pawl"]),
    ("click", &["Clicking", "Tick", "Tap"]),
    ("clock", &["Tick-tock", "Tick", "Clock"]),
    ("typing", &["Typing", "Computer keyboard"]),
    ("drill", &["Drill", "Power tool"]),
    ("saw", &["Sawing", "Power tool"]),
    ("alarm", &["Alarm", "Beep, bleep"]),
    ("rustle", &["Rustle", "Crumpling, crinkling"]),
    ("cloth", &["Rustle", "Tearing"]),
    ("tear", &["Tearing", "Rustle"]),
    ("paper", &["Crumpling, crinkling", "Rustle", "Tearing"]),
    ("flap", &["Flap", "Bird flight, flapping wings"]),
    ("zipper", &["Zipper (clothing)"]),
    ("scrape", &["Scrape", "Squeal"]),
    ("coin", &["Coin (dropping)", "Chink, clink", "Jingle, tinkle"]),
    ("key", &["Keys jangling", "Jingle, tinkle"]),
    ("chain", &["Jingle, tinkle", "Clatter"]),
    ("dish", &["Dishes, pots, and pans", "Clatter"]),
    ("pop", &["Burst, pop"]),
    ("balloon", &["Burst, pop"]),
    ("bounce", &["Bouncing"]),
    ("squeak", &["Squeak", "Squeal"]),
    ("hiss", &["Hiss", "Steam"]),
    ("whistle", &["Whistle", "Whistling"]),
    ("beep", &["Beep, bleep"]),
    ("magic", &["Sound effect", "Whoosh, swoosh, swish"]),
    ("jab", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("uppercut", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("knee", &["Whack, thwack", "Thump, thud", "Thunk"]),
    ("elbow", &["Whack, thwack", "Thump, thud", "Thunk"]),
    ("headbutt", &["Thump, thud", "Thunk", "Whack, thwack"]),
    ("smack", &["Slap, smack", "Whack, thwack"]),
    ("bash", &["Bang", "Thump, thud", "Clang"]),
    ("strike", &["Whack, thwack", "Thump, thud"]),
    ("blade", &["Clang", "Chink, clink"]),
    ("katana", &["Clang", "Chink, clink", "Ding"]),
    ("dagger", &["Clang", "Chink, clink"]),
    ("parry", &["Clang", "Chink, clink", "Ding"]),
    ("clang", &["Clang", "Ding"]),
    ("shield", &["Clang", "Bang", "Thump, thud"]),
    ("armor", &["Clang", "Clatter", "Jingle, tinkle"]),
    ("armour", &["Clang", "Clatter", "Jingle, tinkle"]),
    ("helmet", &["Clang", "Ding", "Bang"]),
    ("mace", &["Clang", "Bang"]),
    ("pipe", &["Clang", "Ding", "Bang"]),
    ("land", &["Thump, thud", "Thunk"]),
    ("landing", &["Thump, thud", "Thunk"]),
    ("bodyfall", &["Thump, thud", "Thunk"]),
    ("mud", &["Squish", "Splash, splatter"]),
    ("gravel", &["Crunch", "Walk, footsteps"]),
    ("snow", &["Crunch", "Walk, footsteps"]),
    ("crunch", &["Crunch"]),
    ("boot", &["Walk, footsteps"]),
    ("sprint", &["Run", "Walk, footsteps"]),
    ("swish", &["Whoosh, swoosh, swish"]),
    ("swoosh", &["Whoosh, swoosh, swish"]),
    ("swipe", &["Whoosh, swoosh, swish"]),
    ("thrust", &["Whoosh, swoosh, swish"]),
    ("spear", &["Whoosh, swoosh, swish"]),
    ("miss", &["Whoosh, swoosh, swish"]),
    ("bow", &["Arrow", "Whoosh, swoosh, swish"]),
    ("sheath", &["Scrape", "Clang", "Squeal"]),
    ("flame", &["Fire", "Crackle"]),
    ("torch", &["Fire", "Crackle"]),
    ("campfire", &["Fire", "Crackle"]),
    ("burn", &["Fire", "Crackle"]),
    ("fireball", &["Fire", "Whoosh, swoosh, swish", "Explosion"]),
    ("lightning", &["Thunder", "Thunderstorm", "Explosion"]),
    ("spark", &["Crackle", "Buzz"]),
    ("blast", &["Explosion", "Boom"]),
    ("grenade", &["Explosion", "Boom"]),
    ("bomb", &["Explosion", "Boom"]),
    ("shockwave", &["Boom", "Explosion", "Thump, thud"]),
    ("rifle", &["Gunshot, gunfire", "Cap gun"]),
    ("firecracker", &["Firecracker", "Burst, pop", "Fireworks"]),
    ("smash", &["Smash, crash", "Breaking", "Shatter"]),
    ("rock", &["Breaking", "Crushing", "Rumble"]),
    ("rubble", &["Breaking", "Crushing", "Rumble"]),
    ("bone", &["Crack", "Breaking"]),
    ("snap", &["Crack", "Breaking"]),
    ("mail", &["Jingle, tinkle", "Clatter"]),
    ("clank", &["Clatter", "Clang", "Jingle, tinkle"]),
    ("clatter", &["Clatter"]),
    ("jangle", &["Keys jangling", "Jingle, tinkle"]),
    ("war", &["Shout", "Yell", "Bellow"]),
    ("yell", &["Yell", "Shout"]),
    ("charge", &["Crowd", "Shout", "Cheering"]),
    ("gallop", &["Horse", "Clip-clop"]),
    ("spell", &["Sound effect", "Whoosh, swoosh, swish"]),
    ("blood", &["Splash, splatter", "Squish"]),
    ("splatter", &["Splash, splatter", "Squish"]),
    ("cape", &["Flap", "Rustle"]),
    ("flag", &["Flap", "Wind"]),
    ("yap", &["Yip", "Dog", "Bark"]),
    ("howl", &["Howl", "Canidae, dogs, wolves"]),
    ("rooster", &["Crowing, cock-a-doodle-doo", "Chicken, rooster"]),
    ("hen", &["Cluck", "Chicken, rooster", "Fowl"]),
    ("cluck", &["Cluck", "Chicken, rooster"]),
    ("oink", &["Oink", "Pig"]),
    ("moo", &["Moo", "Cattle, bovinae"]),
    ("bleat", &["Bleat", "Sheep", "Goat"]),
    ("neigh", &["Neigh, whinny", "Horse"]),
    ("quack", &["Quack", "Duck"]),
    ("goose", &["Honk", "Goose"]),
    ("honk", &["Honk", "Vehicle horn, car horn, honking"]),
    ("croak", &["Croak", "Frog"]),
    ("cricket", &["Cricket", "Insect"]),
    ("cicada", &["Insect", "Cricket"]),
    ("mosquito", &["Mosquito", "Insect", "Buzz"]),
    ("buzz", &["Buzz", "Insect", "Bee, wasp, etc."]),
    ("crow", &["Caw", "Crow", "Bird"]),
    ("caw", &["Caw", "Crow"]),
    ("pigeon", &["Coo", "Pigeon, dove"]),
    ("coo", &["Coo", "Pigeon, dove"]),
    ("hoot", &["Hoot", "Owl"]),
    ("chirp", &["Chirp, tweet", "Bird vocalization, bird call, bird song"]),
    ("wing", &["Bird flight, flapping wings", "Flap"]),
    ("snake", &["Hiss", "Snake"]),
    ("meow", &["Meow", "Cat"]),
    ("purr", &["Purr", "Cat"]),
    ("drizzle", &["Rain", "Raindrop", "Rain on surface"]),
    ("gust", &["Wind", "Wind noise (microphone)"]),
    ("breeze", &["Wind", "Rustling leaves"]),
    ("leaves", &["Rustling leaves", "Rustle"]),
    ("leaf", &["Rustling leaves", "Rustle"]),
    ("sea", &["Waves, surf", "Ocean"]),
    ("ocean", &["Ocean", "Waves, surf"]),
    ("surf", &["Waves, surf", "Ocean"]),
    ("river", &["Stream", "Water"]),
    ("brook", &["Stream", "Trickle, dribble"]),
    ("waterfall", &["Waterfall", "Stream", "Water"]),
    ("pond", &["Plop", "Splash, splatter", "Water"]),
    ("plop", &["Plop", "Splash, splatter"]),
    ("toilet", &["Toilet flush", "Water"]),
    ("flush", &["Toilet flush", "Water"]),
    ("tap", &["Water tap, faucet", "Sink (filling or washing)", "Water"]),
    ("faucet", &["Water tap, faucet", "Sink (filling or washing)"]),
    ("shower", &["Water", "Bathtub (filling or washing)", "Water tap, faucet"]),
    ("bath", &["Bathtub (filling or washing)", "Water"]),
    ("baby", &["Baby cry, infant cry", "Crying, sobbing", "Baby laughter"]),
    ("sneeze", &["Sneeze"]),
    ("cough", &["Cough", "Throat clearing"]),
    ("clap", &["Clapping", "Applause", "Hands"]),
    ("breath", &["Breathing", "Pant", "Gasp"]),
    ("breathing", &["Breathing", "Pant", "Gasp"]),
    ("pant", &["Pant", "Breathing"]),
    ("gasp", &["Gasp", "Breathing"]),
    ("giggle", &["Giggle", "Laughter"]),
    ("chuckle", &["Chuckle, chortle", "Laughter"]),
    ("snore", &["Snoring", "Breathing"]),
    ("snoring", &["Snoring", "Breathing"]),
    ("toothbrush", &["Toothbrush", "Electric toothbrush"]),
    ("teeth", &["Toothbrush", "Electric toothbrush"]),
    ("gulp", &["Gargling", "Liquid", "Slosh"]),
    ("drink", &["Gargling", "Liquid", "Slosh"]),
    ("slurp", &["Gargling", "Liquid", "Slosh"]),
    ("chew", &["Chewing, mastication", "Biting", "Crunch"]),
    ("eat", &["Chewing, mastication", "Biting", "Crunch"]),
    ("bite", &["Biting", "Chewing, mastication"]),
    ("finger", &["Finger snapping", "Clicking"]),
    ("whistling", &["Whistling", "Whistle"]),
    ("murmur", &["Hubbub, speech noise, speech babble", "Chatter", "Crowd"]),
    ("chatter", &["Chatter", "Hubbub, speech noise, speech babble"]),
    ("sliding", &["Sliding door", "Door"]),
    ("keyboard", &["Computer keyboard", "Typing", "Clicking"]),
    ("typewriter", &["Typewriter", "Typing", "Clickety-clack"]),
    ("tick", &["Tick-tock", "Tick", "Clock"]),
    ("phone", &["Telephone bell ringing", "Ringtone", "Telephone"]),
    ("telephone", &["Telephone bell ringing", "Ringtone", "Telephone"]),
    ("ringtone", &["Ringtone", "Telephone"]),
    ("pencil", &["Writing", "Scratch"]),
    ("writing", &["Writing", "Scratch"]),
    ("scissors", &["Scissors", "Tearing"]),
    ("crumple", &["Crumpling, crinkling", "Rustle"]),
    ("page", &["Rustle", "Crumpling, crinkling"]),
    ("book", &["Rustle", "Crumpling, crinkling"]),
    ("envelope", &["Tearing", "Rustle", "Crumpling, crinkling"]),
    ("plastic", &["Crumpling, crinkling", "Rustle"]),
    ("kettle", &["Whistle", "Steam whistle", "Steam"]),
    ("steam", &["Steam", "Hiss", "Steam whistle"]),
    ("sizzle", &["Sizzle", "Frying (food)"]),
    ("frying", &["Frying (food)", "Sizzle"]),
    ("bacon", &["Frying (food)", "Sizzle"]),
    ("popcorn", &["Burst, pop", "Crackle"]),
    ("soda", &["Hiss", "Liquid", "Gurgling"]),
    ("fizz", &["Hiss", "Liquid"]),
    ("chair", &["Scrape", "Squeak", "Rub"]),
    ("drag", &["Scrape", "Squeak", "Rub"]),
    ("broom", &["Rub", "Scrape"]),
    ("sweep", &["Rub", "Scrape"]),
    ("shovel", &["Scrape", "Crunch"]),
    ("dig", &["Scrape", "Crunch"]),
    ("stone", &["Thump, thud", "Knock", "Crack"]),
    ("vacuum", &["Vacuum cleaner"]),
    ("blender", &["Blender"]),
    ("dryer", &["Hair dryer"]),
    ("microwave", &["Microwave oven", "Beep, bleep"]),
    ("chainsaw", &["Chainsaw", "Power tool"]),
    ("jackhammer", &["Jackhammer", "Power tool"]),
    ("mower", &["Lawn mower", "Engine"]),
    ("motorcycle", &["Motorcycle", "Vehicle", "Engine"]),
    ("bus", &["Bus", "Vehicle"]),
    ("subway", &["Subway, metro, underground", "Train", "Rail transport"]),
    ("airplane", &["Aircraft", "Fixed-wing aircraft, airplane"]),
    ("jet", &["Jet engine", "Aircraft"]),
    ("boat", &["Boat, Water vehicle", "Motorboat, speedboat"]),
    ("traffic", &["Traffic noise, roadway noise", "Vehicle"]),
    ("street", &["Traffic noise, roadway noise", "Hubbub, speech noise, speech babble"]),
    ("horn", &["Vehicle horn, car horn, honking", "Toot"]),
    ("tire", &["Skidding", "Tire squeal"]),
    ("skid", &["Skidding", "Tire squeal"]),
    ("bicycle", &["Bicycle", "Bicycle bell"]),
    ("dial", &["Dial tone", "Telephone dialing, DTMF"]),
    ("vinyl", &["Scratching (performance technique)", "Scratch"]),
    ("scratch", &["Scratch", "Scratching (performance technique)"]),
    ("can", &["Burst, pop", "Hiss", "Chink, clink"]),
    ("cork", &["Burst, pop"]),
    ("bowling", &["Bang", "Clatter", "Thump, thud"]),
    ("heartbeat", &["Heart sounds, heartbeat", "Heart murmur"]),
    ("heart", &["Heart sounds, heartbeat", "Heart murmur"]),
    ("stomach", &["Stomach rumble"]),
    ("tv", &["Television", "Speech"]),
    ("television", &["Television", "Speech"]),
    ("radio", &["Radio", "Speech"]),
    ("washing", &["Mechanisms", "Hum"]),
    ("fan", &["Mechanical fan"]),
    ("printer", &["Printer"]),
    ("camera", &["Camera", "Single-lens reflex camera"]),
    ("cash", &["Cash register"]),
    ("sewing", &["Sewing machine"]),
    ("ratchet", &["Ratchet, pawl"]),
    ("rumble", &["Rumble"]),
    ("earthquake", &["Rumble"]),
    ("avalanche", &["Rumble"]),
    ("landslide", &["Rumble"]),
];

/// The AudioSet classes YAMNet names that are sounds in the world (the
/// music genres and moods, rooms and recording noise left out): words
/// that name one of them ("cough", "toilet flush", "typewriter") are
/// heard as it.
const AUDIOSET: &[&str] = &[
    "Scratching (performance technique)",
    "Speech",
    "Child speech, kid speaking",
    "Conversation",
    "Narration, monologue",
    "Babbling",
    "Shout",
    "Bellow",
    "Whoop",
    "Yell",
    "Children shouting",
    "Screaming",
    "Whispering",
    "Laughter",
    "Baby laughter",
    "Giggle",
    "Snicker",
    "Belly laugh",
    "Chuckle, chortle",
    "Crying, sobbing",
    "Baby cry, infant cry",
    "Whimper",
    "Wail, moan",
    "Sigh",
    "Singing",
    "Choir",
    "Yodeling",
    "Chant",
    "Mantra",
    "Child singing",
    "Synthetic singing",
    "Rapping",
    "Humming",
    "Groan",
    "Grunt",
    "Whistling",
    "Breathing",
    "Wheeze",
    "Snoring",
    "Gasp",
    "Pant",
    "Snort",
    "Cough",
    "Throat clearing",
    "Sneeze",
    "Sniff",
    "Run",
    "Shuffle",
    "Walk, footsteps",
    "Chewing, mastication",
    "Biting",
    "Gargling",
    "Stomach rumble",
    "Burping, eructation",
    "Hiccup",
    "Fart",
    "Hands",
    "Finger snapping",
    "Clapping",
    "Heart sounds, heartbeat",
    "Heart murmur",
    "Cheering",
    "Applause",
    "Chatter",
    "Crowd",
    "Hubbub, speech noise, speech babble",
    "Children playing",
    "Animal",
    "Domestic animals, pets",
    "Dog",
    "Bark",
    "Yip",
    "Howl",
    "Bow-wow",
    "Growling",
    "Whimper (dog)",
    "Cat",
    "Purr",
    "Meow",
    "Hiss",
    "Caterwaul",
    "Livestock, farm animals, working animals",
    "Horse",
    "Clip-clop",
    "Neigh, whinny",
    "Cattle, bovinae",
    "Moo",
    "Cowbell",
    "Pig",
    "Oink",
    "Goat",
    "Bleat",
    "Sheep",
    "Fowl",
    "Chicken, rooster",
    "Cluck",
    "Crowing, cock-a-doodle-doo",
    "Turkey",
    "Gobble",
    "Duck",
    "Quack",
    "Goose",
    "Honk",
    "Wild animals",
    "Roaring cats (lions, tigers)",
    "Roar",
    "Bird",
    "Bird vocalization, bird call, bird song",
    "Chirp, tweet",
    "Squawk",
    "Pigeon, dove",
    "Coo",
    "Crow",
    "Caw",
    "Owl",
    "Hoot",
    "Bird flight, flapping wings",
    "Canidae, dogs, wolves",
    "Rodents, rats, mice",
    "Mouse",
    "Patter",
    "Insect",
    "Cricket",
    "Mosquito",
    "Fly, housefly",
    "Buzz",
    "Bee, wasp, etc.",
    "Frog",
    "Croak",
    "Snake",
    "Rattle",
    "Whale vocalization",
    "Drum",
    "Snare drum",
    "Bass drum",
    "Cymbal",
    "Wood block",
    "Tambourine",
    "Maraca",
    "Gong",
    "Tubular bells",
    "Bell",
    "Church bell",
    "Jingle bell",
    "Bicycle bell",
    "Tuning fork",
    "Chime",
    "Wind chime",
    "Wind",
    "Rustling leaves",
    "Wind noise (microphone)",
    "Thunderstorm",
    "Thunder",
    "Water",
    "Rain",
    "Raindrop",
    "Rain on surface",
    "Stream",
    "Waterfall",
    "Ocean",
    "Waves, surf",
    "Steam",
    "Gurgling",
    "Fire",
    "Crackle",
    "Vehicle",
    "Boat, Water vehicle",
    "Sailboat, sailing ship",
    "Rowboat, canoe, kayak",
    "Motorboat, speedboat",
    "Ship",
    "Motor vehicle (road)",
    "Car",
    "Vehicle horn, car horn, honking",
    "Toot",
    "Car alarm",
    "Power windows, electric windows",
    "Skidding",
    "Tire squeal",
    "Car passing by",
    "Race car, auto racing",
    "Truck",
    "Air brake",
    "Air horn, truck horn",
    "Reversing beeps",
    "Ice cream truck, ice cream van",
    "Bus",
    "Emergency vehicle",
    "Police car (siren)",
    "Ambulance (siren)",
    "Fire engine, fire truck (siren)",
    "Motorcycle",
    "Traffic noise, roadway noise",
    "Rail transport",
    "Train",
    "Train whistle",
    "Train horn",
    "Railroad car, train wagon",
    "Train wheels squealing",
    "Subway, metro, underground",
    "Aircraft",
    "Aircraft engine",
    "Jet engine",
    "Propeller, airscrew",
    "Helicopter",
    "Fixed-wing aircraft, airplane",
    "Bicycle",
    "Skateboard",
    "Engine",
    "Light engine (high frequency)",
    "Dental drill, dentist's drill",
    "Lawn mower",
    "Chainsaw",
    "Medium engine (mid frequency)",
    "Heavy engine (low frequency)",
    "Engine knocking",
    "Engine starting",
    "Idling",
    "Accelerating, revving, vroom",
    "Door",
    "Doorbell",
    "Ding-dong",
    "Sliding door",
    "Slam",
    "Knock",
    "Tap",
    "Squeak",
    "Cupboard open or close",
    "Drawer open or close",
    "Dishes, pots, and pans",
    "Cutlery, silverware",
    "Chopping (food)",
    "Frying (food)",
    "Microwave oven",
    "Blender",
    "Water tap, faucet",
    "Sink (filling or washing)",
    "Bathtub (filling or washing)",
    "Hair dryer",
    "Toilet flush",
    "Toothbrush",
    "Electric toothbrush",
    "Vacuum cleaner",
    "Zipper (clothing)",
    "Keys jangling",
    "Coin (dropping)",
    "Scissors",
    "Electric shaver, electric razor",
    "Shuffling cards",
    "Typing",
    "Typewriter",
    "Computer keyboard",
    "Writing",
    "Alarm",
    "Telephone",
    "Telephone bell ringing",
    "Ringtone",
    "Telephone dialing, DTMF",
    "Dial tone",
    "Busy signal",
    "Alarm clock",
    "Siren",
    "Civil defense siren",
    "Buzzer",
    "Smoke detector, smoke alarm",
    "Fire alarm",
    "Foghorn",
    "Whistle",
    "Steam whistle",
    "Mechanisms",
    "Ratchet, pawl",
    "Clock",
    "Tick",
    "Tick-tock",
    "Gears",
    "Pulleys",
    "Sewing machine",
    "Mechanical fan",
    "Air conditioning",
    "Cash register",
    "Printer",
    "Camera",
    "Single-lens reflex camera",
    "Tools",
    "Hammer",
    "Jackhammer",
    "Sawing",
    "Filing (rasp)",
    "Sanding",
    "Power tool",
    "Drill",
    "Explosion",
    "Gunshot, gunfire",
    "Machine gun",
    "Fusillade",
    "Artillery fire",
    "Cap gun",
    "Fireworks",
    "Firecracker",
    "Burst, pop",
    "Eruption",
    "Boom",
    "Wood",
    "Chop",
    "Splinter",
    "Crack",
    "Glass",
    "Chink, clink",
    "Shatter",
    "Liquid",
    "Splash, splatter",
    "Slosh",
    "Squish",
    "Drip",
    "Pour",
    "Trickle, dribble",
    "Gush",
    "Fill (with liquid)",
    "Spray",
    "Pump (liquid)",
    "Stir",
    "Boiling",
    "Sonar",
    "Arrow",
    "Whoosh, swoosh, swish",
    "Thump, thud",
    "Thunk",
    "Electronic tuner",
    "Effects unit",
    "Chorus effect",
    "Basketball bounce",
    "Bang",
    "Slap, smack",
    "Whack, thwack",
    "Smash, crash",
    "Breaking",
    "Bouncing",
    "Whip",
    "Flap",
    "Scratch",
    "Scrape",
    "Rub",
    "Roll",
    "Crushing",
    "Crumpling, crinkling",
    "Tearing",
    "Beep, bleep",
    "Ping",
    "Ding",
    "Clang",
    "Squeal",
    "Creak",
    "Rustle",
    "Whir",
    "Clatter",
    "Sizzle",
    "Clicking",
    "Clickety-clack",
    "Rumble",
    "Plop",
    "Jingle, tinkle",
    "Hum",
    "Zing",
    "Boing",
    "Crunch",
    "Sine wave",
    "Harmonic",
    "Chirp tone",
    "Pulse",
    "Television",
    "Radio",
    "Static",
];

/// Lowercase words, stemmed ("falls" -> "fall", "knocked" -> "knock").
fn norm(w: &str) -> String {
    let w = w.to_lowercase();
    if let Some(b) = w.strip_suffix("ed")
        && b.len() >= 4
        && !b.ends_with('e')
    {
        return crate::library::stem(b);
    }
    crate::library::stem(&w)
}

/// A word as compared with table words and class names: stemmed, a final
/// "e" dropped ("sneezing" and "Sneeze" meet).
fn key(w: &str) -> String {
    let s = norm(w);
    match s.strip_suffix('e') {
        Some(b) if b.len() >= 3 => b.to_string(),
        _ => s,
    }
}

/// Words that never name a class by themselves.
const NOT_NAMES: &[&str] = &[
    "a", "an", "the", "of", "on", "in", "into", "onto", "and", "or", "to", "with", "by", "at", "from", "through", "while", "after", "over",
    "sound", "sounds", "far", "away", "close", "nearby", "hard", "fast", "very", "is", "it", "its", "his", "her", "their", "up", "down",
    "one", "two", "etc", "big", "small", "heavy", "light", "high", "low", "short", "long", "next", "some", "person", "man", "woman",
];

/// The AudioSet classes the words name (most specific first): those a
/// table of everyday words gives, then the classes whose own name the
/// words say ("cough", "toilet flush", "rooster" for "Chicken, rooster").
pub fn classes_for(words: &str) -> Vec<&'static str> {
    let ws: Vec<String> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !NOT_NAMES.contains(&w.to_lowercase().as_str()))
        .map(key)
        .collect();
    let mut out: Vec<&'static str> = Vec::new();
    for s in &ws {
        for (k, cs) in WORD_CLASSES {
            if key(k) == *s {
                for c in *cs {
                    if !out.contains(c) {
                        out.push(c);
                    }
                }
            }
        }
    }
    // Class names: each comma-separated name of a class ("Chicken,
    // rooster") is said when all its words are, or half of them and two.
    let mut named: Vec<(f32, &'static str)> = Vec::new();
    for c in AUDIOSET {
        let mut best = 0.0f32;
        for alt in c.split(", ") {
            let aw: Vec<String> = alt
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty() && !NOT_NAMES.contains(&w.to_lowercase().as_str()))
                .map(key)
                .collect();
            if aw.is_empty() {
                continue;
            }
            let hits = aw.iter().filter(|w| ws.contains(w)).count();
            let frac = hits as f32 / aw.len() as f32;
            if frac >= 1.0 || (frac >= 0.5 && hits >= 2) {
                best = best.max(frac + 0.25 * hits as f32);
            }
        }
        if best > 0.0 {
            named.push((best, c));
        }
    }
    named.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, c) in named {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The classes the words name, each with how surely the words mean it
/// (0..1) and which words name it (bit i: the i-th distinct word): a
/// class whose whole name is said in two or more words ("fire alarm") 1,
/// one said in one word 0.9; from the table of everyday words 0.9, 0.75,
/// 0.6 down its list, less (x0.8) for a word that is not one of `main`
/// (the words that chose the recipe), so "metal scrape" is a scrape
/// before it is metal.
pub fn class_weights(words: &str, main: &[String]) -> Vec<(&'static str, f32, u32)> {
    let mut ws: Vec<String> = Vec::new();
    for w in words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !NOT_NAMES.contains(&w.to_lowercase().as_str()))
    {
        let k = key(w);
        if !ws.contains(&k) && ws.len() < 32 {
            ws.push(k);
        }
    }
    let mains: Vec<String> = main.iter().map(|w| key(w)).collect();
    let mut out: Vec<(&'static str, f32, u32)> = Vec::new();
    let mut put = |c: &'static str, w: f32, bits: u32| match out.iter_mut().find(|(x, _, _)| *x == c) {
        Some(e) => {
            e.1 = e.1.max(w);
            e.2 |= bits;
        }
        None => out.push((c, w, bits)),
    };
    for (i, s) in ws.iter().enumerate() {
        let k = if mains.is_empty() || mains.contains(s) { 1.0 } else { 0.8 };
        for (t, cs) in WORD_CLASSES {
            if key(t) == *s {
                for (j, c) in cs.iter().enumerate() {
                    put(c, k * (0.9 - 0.15 * j.min(2) as f32), 1 << i);
                }
            }
        }
    }
    for c in AUDIOSET {
        let mut best = 0.0f32;
        let mut bits = 0u32;
        for alt in c.split(", ") {
            let aw: Vec<String> = alt
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty() && !NOT_NAMES.contains(&w.to_lowercase().as_str()))
                .map(key)
                .collect();
            if aw.is_empty() {
                continue;
            }
            let hit: Vec<usize> = ws.iter().enumerate().filter(|(_, w)| aw.contains(w)).map(|(i, _)| i).collect();
            let full = aw.iter().all(|w| ws.contains(w));
            let v = if full {
                if hit.len() >= 2 { 1.0 } else { 0.9 }
            } else if hit.len() >= 2 && 2 * hit.len() >= aw.len() {
                0.8
            } else {
                0.0
            };
            if v > best {
                best = v;
                bits = hit.iter().fold(0, |b, i| b | (1 << i));
            }
        }
        if best > 0.0 {
            put(c, best, bits);
        }
    }
    out
}

/// How strongly a recording was heard as what the words name: for each
/// word that names classes, the best of them it was heard as (score x
/// weight); the best word counts most, and the rest on average, so a
/// recording heard as both "glass" and "breaking" beats a clink.
fn heard_as(f: &Found, w: &[(&str, f32, u32)]) -> f32 {
    let all = w.iter().fold(0u32, |b, x| b | x.2);
    let mut best = 0.0f32;
    let mut sum = 0.0f32;
    let mut n = 0;
    for i in 0..32 {
        if all & (1 << i) == 0 {
            continue;
        }
        let b = f
            .classes
            .iter()
            .filter_map(|(c, v)| {
                w.iter()
                    .find(|(x, _, bits)| bits & (1 << i) != 0 && x.eq_ignore_ascii_case(c))
                    .map(|(_, k, _)| v * k)
            })
            .fold(0.0, f32::max);
        best = best.max(b);
        sum += b;
        n += 1;
    }
    if n == 0 { 0.0 } else { 0.6 * best + 0.4 * sum / n as f32 }
}

/// Do the words describe something abstract (an interface beep, a
/// power-up, magic) rather than a sound in the world? Such a sound may be
/// synthesized when no recording fits.
pub fn is_abstract(words: &str) -> bool {
    words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|w| ABSTRACT.contains(&w.to_lowercase().as_str()))
}

/// Below this, the words only brush a recipe (a lone "hit" or
/// "stomach"): the generic path is used instead.
const MIN_WEIGHT: f32 = 0.6;

/// The recipe the words pick: the one whose words weigh most (a word
/// that names the thing outweighs a broad one), with its score and the
/// words that counted. Ties go to the earlier recipe.
fn choose(raw: &[String]) -> Option<(&'static Recipe, f32, Vec<String>)> {
    let stems: Vec<String> = raw.iter().map(|w| norm(w)).collect();
    let mut best: Option<(&'static Recipe, f32, Vec<String>)> = None;
    for r in RECIPES {
        let mut score = 0.0;
        let mut hit = Vec::new();
        for (w, k) in r.words {
            let s = norm(w);
            if let Some(i) = stems.iter().position(|x| *x == s)
                && !hit.contains(&raw[i])
            {
                score += k;
                hit.push(raw[i].clone());
            }
        }
        if score >= MIN_WEIGHT && best.as_ref().is_none_or(|(_, b, _)| score > *b + 1e-4) {
            best = Some((r, score, hit));
        }
    }
    best
}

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
    /// metal_clang, punch, explosion, whoosh, bodyfall, footstep,
    /// electricity, fire), for the realism judge; None when the recipe
    /// has none.
    pub real_kind: Option<&'static str>,
    /// The versions tried (which recordings play, how many layers) and
    /// how each was judged; the chosen one is marked.
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DesignedLayer {
    pub take: String,
    /// What was looked for.
    pub find: String,
    /// The recordings found (ids), one per play in turn.
    pub ids: Vec<String>,
}

/// One version of the sound that was rendered and judged.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Candidate {
    /// The recording each layer plays first.
    pub plays: Vec<String>,
    /// Layers used.
    pub layers: usize,
    /// Higher is better: like real recordings of the kind, not heard as
    /// synthesized, and heard as what the words name (when the library
    /// says what its recordings were heard as).
    pub score: f32,
    /// The realism judge's verdict for the kind (None when there is no
    /// kind).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub real_like: Option<bool>,
    /// The realism measures it fails.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fails: Vec<String>,
    /// Probability it sounds synthesized, 0..1.
    pub p_synth: f32,
    /// How strongly its main recording was heard as one of the classes
    /// the words name (0..1), when the library knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_match: Option<f32>,
    pub chosen: bool,
}

/// Why nothing was made: the library has nothing that fits the words.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct NoFit {
    /// What was searched for (words, and the AudioSet classes they name).
    pub searched: Vec<String>,
    /// The recipe the words picked, if any.
    pub recipe: Option<String>,
    /// In plain words, with what to do next.
    pub message: String,
}

/// How loud a designed effect is made, LUFS.
const TARGET_LUFS: f32 = -12.0;

/// Recordings per layer: a few, so repeated plays (seeds) differ.
const POOL: usize = 4;

/// Recordings the layer that carries the words may lead with: each is a
/// version the judge hears.
const LEAD_POOL: usize = 12;

/// Recordings heard as what the words name that join the search.
const HEARD: usize = 30;

/// Seconds of a texture (rain, fire, footsteps) a sound takes.
const TEXTURE_S: f32 = 4.0;

/// AudioSet classes that go on rather than happen once.
const TEXTURES: &[&str] = &[
    "Fire",
    "Crackle",
    "Rain",
    "Rain on surface",
    "Wind",
    "Rustling leaves",
    "Stream",
    "Waterfall",
    "Ocean",
    "Waves, surf",
    "Water tap, faucet",
    "Boiling",
    "Frying (food)",
    "Sizzle",
    "Crowd",
    "Hubbub, speech noise, speech babble",
    "Chatter",
    "Applause",
    "Cheering",
    "Walk, footsteps",
    "Run",
    "Clip-clop",
    "Typing",
    "Computer keyboard",
    "Typewriter",
    "Snoring",
    "Breathing",
    "Insect",
    "Cricket",
    "Mosquito",
    "Bee, wasp, etc.",
    "Engine",
    "Idling",
    "Traffic noise, roadway noise",
    "Train",
    "Helicopter",
    "Aircraft",
    "Mechanical fan",
    "Air conditioning",
    "Vacuum cleaner",
    "Blender",
    "Hair dryer",
    "Electric toothbrush",
    "Toothbrush",
    "Tick-tock",
    "Chewing, mastication",
    "Purr",
    "Thunderstorm",
    "Rumble",
    "Static",
    "White noise",
    "Siren",
    "Television",
    "Radio",
];

/// Versions rendered and judged (different recordings, fewer layers).
const CANDIDATES: usize = 12;

/// Make a sound effect from words out of the shelf's recordings, or None
/// when the library has nothing for them (see [`design_or_explain`]).
pub fn design(words: &str, shelf: &Shelf, seed: u32) -> Option<Designed> {
    design_or_explain(words, shelf, seed).ok()
}

/// A layer ready to write: its take (without sources) and the recordings
/// it may play, best first.
struct Built {
    name: &'static str,
    query: String,
    take: Take,
    extra: String,
    delay: f32,
    found: Vec<Found>,
    /// How many of `found` may lead (play first): those ranked close to
    /// the best, so the judge only chooses among good matches.
    leads: usize,
    second: bool,
}

/// Make a sound effect from words out of the shelf's recordings, or say
/// plainly why not: what was searched and that nothing fits.
pub fn design_or_explain(words: &str, shelf: &Shelf, seed: u32) -> Result<Designed, NoFit> {
    let raw: Vec<String> = words
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    let has = |w: &[&str]| raw.iter().any(|r| w.contains(&r.as_str()));
    let chosen = choose(&raw);
    let recipe = chosen.as_ref().map(|(r, _, _)| *r);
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
        "in",
        "into",
        "onto",
        "to",
        "by",
        "at",
        "from",
        "through",
        "while",
        "after",
        "over",
        "far",
        "away",
        "close",
        "nearby",
        "hard",
        "fast",
        "two",
        "one",
        "very",
        "is",
        "it",
        "its",
        "his",
        "her",
        "their",
        "up",
        "down",
    ];
    // The person's words that join the search: for a fight recipe those
    // its own words do not already say; for a generic one, all of them.
    let own: Vec<&str> = raw
        .iter()
        .map(String::as_str)
        .filter(|w| !modifiers.contains(w))
        .filter(|w| recipe.is_none_or(|r| r.generic || !r.words.iter().any(|(x, _)| norm(x) == norm(w))))
        .collect();
    let mut targets: Vec<&str> = classes_for(words);
    // What a recording must have been heard as to stand for the words on
    // that alone: the classes the words themselves name, else the
    // recipe's.
    let gate: Vec<&str> = if targets.is_empty() {
        recipe.map(|r| r.classes.to_vec()).unwrap_or_default()
    } else {
        targets.clone()
    };
    let main: Vec<String> = chosen.as_ref().map(|(_, _, h)| h.clone()).unwrap_or_default();
    let gate_w: Vec<(&str, f32, u32)> = if targets.is_empty() {
        gate.iter().map(|c| (*c, 0.8, 1)).collect()
    } else {
        class_weights(words, &main)
    };
    // The classes the words themselves name lead; the recipe's broad ones
    // count a little.
    let broad: Vec<&str> = recipe.map(|r| r.classes.to_vec()).unwrap_or_default();
    if let Some(r) = recipe {
        for c in r.classes {
            if !targets.contains(c) {
                targets.push(c);
            }
        }
    }
    // The sound goes on rather than happening once when the class the
    // words most surely name is a texture (or the words say steps, plural).
    let texture = gate_w
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .is_some_and(|(c, _, _)| TEXTURES.contains(c))
        || has(&["footsteps", "steps", "walking", "running", "sprinting", "galloping"]);
    let heard_known = shelf.libraries.iter().any(|l| l.entries.iter().any(|e| !e.classes.is_empty()));
    let generic_layer = [l("take", "", 0.0, 1.0, 0.0).own().long(8.0)];
    let layers: &[Layer] = recipe.map(|r| r.layers).unwrap_or(&generic_layer);
    let is_generic = recipe.is_none_or(|r| r.generic);
    let mut used = vec![match &chosen {
        Some((r, sc, hit)) => format!("recipe {} (from '{}', weight {sc:.1})", r.name, hit.join("', '")),
        None => format!("no recipe for '{words}': recordings whose names, tags or classes match the words"),
    }];
    // Words the recordings must match, for generic recipes: the content
    // words (stemmed), and the classes.
    let key: Vec<String> = own.iter().map(|w| crate::library::stem(w)).collect();
    let mut built: Vec<Built> = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for (i, ly) in layers.iter().enumerate() {
        let mut q = ly.find.to_string();
        if ly.own_words || is_generic {
            for w in &own {
                q.push(' ');
                q.push_str(w);
            }
        }
        if q.trim().is_empty() {
            q = words.to_string();
        }
        // A sound that goes on (rain, fire, footsteps, a crowd) is heard
        // as itself only over a few seconds: the lead layer takes that
        // much of a longer recording.
        let bed = i == 0 && texture;
        let max_s = if bed { ly.max_s.max(30.0) } else { ly.max_s };
        let max = if long { max_s * 2.0 } else { max_s };
        let mut found = shelf.find(&q, 40, Some(max));
        if i == 0 && is_generic {
            // Only recordings that match the words themselves (by name,
            // tags or folder) or were heard as what they name.
            found.retain(|f| f.hits.iter().any(|h| key.contains(h)) || f.class_score(&gate) >= 0.15);
        }
        if i == 0 && !gate.is_empty() {
            {
                for f in shelf.find_heard(&gate, HEARD, Some(max)) {
                    if !found.iter().any(|g| g.id == f.id) {
                        found.push(f);
                    }
                }
            }
        }
        // Best first: the words, what it was heard as, and a recording
        // over a designed sound. For the layer that carries the words,
        // when the library says what its recordings were heard as, being
        // heard as what the words name counts most: a recording named
        // "water" that sounds like a drip is not a waterfall.
        let lead = i == 0 && heard_known;
        let by_name = |f: &Found| f.score + 3.0 * f.class_score(&targets) + 1.0 * f.recorded_score();
        let rank = |f: &Found| {
            if lead {
                0.5 * f.score + 7.0 * heard_as(f, &gate_w) + 1.5 * f.class_score(&broad) + f.recorded_score()
            } else {
                by_name(f)
            }
        };
        let second = ly.name.ends_with('2');
        found.retain(|f| !taken.contains(&f.id) || second);
        found.sort_by(|a, b| rank(b).total_cmp(&rank(a)).then_with(|| a.id.cmp(&b.id)));
        let top = found.first().map(rank).unwrap_or(0.0);
        let mut good: Vec<Found> = found.iter().filter(|f| rank(f) >= 0.5 * top).cloned().collect();
        if lead {
            // Versions led by the best matches by name too (the judge
            // chooses): the class a recording was heard as is measured on
            // the whole file, and names sometimes know better.
            let mut names = found.clone();
            names.sort_by(|a, b| by_name(b).total_cmp(&by_name(a)).then_with(|| a.id.cmp(&b.id)));
            let top_n = names.first().map(by_name).unwrap_or(0.0);
            let by_class = std::mem::take(&mut good);
            let named: Vec<Found> = names.into_iter().filter(|f| by_name(f) >= 0.5 * top_n).collect();
            for k in 0..by_class.len().max(named.len()) {
                for f in [by_class.get(k), named.get(k)].into_iter().flatten() {
                    if !good.iter().any(|g| g.id == f.id) {
                        good.push(f.clone());
                    }
                }
            }
        }
        let pool = if i == 0 { LEAD_POOL } else { POOL };
        let leads = good.len().clamp(1, pool);
        for f in found {
            if !good.iter().any(|g| g.id == f.id) {
                good.push(f);
            }
        }
        let found: Vec<Found> = good.into_iter().take(pool).collect();
        if found.is_empty() {
            if i == 0 {
                let mut searched = vec![format!("words: {}", q.trim())];
                if !targets.is_empty() {
                    searched.push(format!("heard as: {}", targets.join("; ")));
                }
                let recipe_name = recipe.map(|r| r.name.to_string());
                return Err(NoFit {
                    message: format!(
                        "nothing in the sound library fits '{words}' (searched {}{}). Look with sound_find, add a library that has it (sound_library), or ask for a synthesized sound with synth: true.",
                        searched.join("; "),
                        recipe_name.as_deref().map(|r| format!("; recipe {r}")).unwrap_or_default()
                    ),
                    searched,
                    recipe: recipe_name,
                });
            }
            used.push(format!("layer {}: nothing found for '{q}', left out", ly.name));
            continue;
        }
        taken.extend(found.iter().map(|f| f.id.clone()));
        let mut t = Take {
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
        let cut = if bed { ly.cut.max(TEXTURE_S) } else { ly.cut };
        if cut > 0.0 {
            let c = (cut * cut_k * 100.0).round() / 100.0;
            t.len = Some(c);
            t.fade_out = ((c * 0.4).min(0.15) * 1000.0).round() / 1000.0;
        }
        let mut extra = String::new();
        if ly.hp > 0.0 {
            extra.push_str(&format!("\n  filter hp cut={}", fmt_num(ly.hp)));
        }
        if ly.lp > 0.0 {
            extra.push_str(&format!("\n  filter lp cut={}", fmt_num(ly.lp)));
        }
        let gain = ly.gain + if heavy && ly.lp > 0.0 { 2.0 } else { 0.0 };
        if gain != 0.0 {
            extra.push_str(&format!("\n  level {}", fmt_num(gain)));
        }
        built.push(Built {
            name: ly.name,
            query: q.trim().to_string(),
            take: t,
            extra,
            delay: ly.delay,
            found,
            leads,
            second,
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
    let real_kind = recipe.and_then(|r| r.real);
    // The versions: the recording that plays first moved along each
    // layer's pool (so another one leads), all layers or the first two.
    let most = built.iter().map(|b| b.leads).max().unwrap_or(1);
    // Everyday sounds are often best as one well-chosen recording: the
    // lead layer alone is a version too.
    let mut versions: Vec<(usize, usize)> = (0..most.min(CANDIDATES)).map(|r| (r, built.len())).collect();
    if built.len() > 2 {
        versions.extend((0..most.min(CANDIDATES / 4)).map(|r| (r, 2)));
    }
    if built.len() > 1 {
        versions.extend((0..most.min(CANDIDATES / 2)).map(|r| (r, 1)));
    }
    let write = |rot: usize, n: usize| -> (String, Vec<DesignedLayer>, Vec<&Found>) {
        let mut lines = String::new();
        let mut ats = String::new();
        let mut out = Vec::new();
        let mut plays = Vec::new();
        for b in built.iter().take(n) {
            let mut ids: Vec<&Found> = b.found.iter().collect();
            let k = ids.len();
            // Which of the pool plays first with this seed.
            let first = seed as usize % k;
            let lead = (rot % b.leads + usize::from(b.second)) % k;
            // Rotate so that `lead` sits at `first`.
            ids.rotate_left((lead + k - first) % k);
            let mut t = b.take.clone();
            t.sources = ids
                .iter()
                .map(|f| TakeSource {
                    name: f.id.clone(),
                    from: None,
                    len: None,
                })
                .collect();
            lines.push_str(&format!("// {}: {}\n{}{}\n", b.name, b.query, t.text(b.name), b.extra));
            ats.push_str(&format!("at {} {} x\n", fmt_num(b.delay), b.name));
            plays.push(ids[first]);
            out.push(DesignedLayer {
                take: b.name.into(),
                find: b.query.clone(),
                ids: ids.iter().map(|f| f.id.clone()).collect(),
            });
        }
        (format!("{lines}{ats}"), out, plays)
    };
    // Render each version and judge it like a recording of the kind.
    let mut cands: Vec<(Candidate, String, Vec<DesignedLayer>)> = Vec::new();
    for (rot, n) in versions {
        let (body, out, plays) = write(rot, n);
        let src = format!("{head}{body}");
        let Ok(song) = crate::hum::parse(&src) else { continue };
        let Ok(r) = crate::hum::render_with(&song, shelf) else { continue };
        if r.samples.iter().all(|x| x.abs() < 1e-5) {
            continue;
        }
        let mut score = 0.0f32;
        let (real_like, fails, p_synth) = match real_kind.and_then(|k| crate::hum::real::judge(&r.samples, k)) {
            Some(j) => {
                score -= 1.0 * j.fails.len() as f32;
                if j.real_like {
                    score += 2.0;
                }
                (Some(j.real_like), j.fails, j.p_synth)
            }
            None => {
                let m = crate::hum::real::measure(&r.samples);
                let v = crate::hum::synth::verdict(|x| m.get(x));
                (None, Vec::new(), v.p_synth)
            }
        };
        score -= 3.0 * p_synth;
        // Matching a target description: YAMNet is not in the engine, so
        // the class is what the index says its lead recording was heard
        // as (measured on the source file, not on this mix).
        let known = plays.first().is_some_and(|f| !f.classes.is_empty());
        let class_match = known.then(|| heard_as(plays[0], &gate_w).max(0.5 * plays[0].class_score(&broad)));
        if let Some(c) = class_match {
            score += 4.0 * c;
        }
        score += 0.5 * plays.first().map(|f| f.recorded_score()).unwrap_or(0.5);
        cands.push((
            Candidate {
                plays: plays.iter().map(|f| f.id.clone()).collect(),
                layers: n,
                score: (score * 100.0).round() / 100.0,
                real_like,
                fails,
                p_synth: (p_synth * 1000.0).round() / 1000.0,
                class_match: class_match.map(|c| (c * 1000.0).round() / 1000.0),
                chosen: false,
            },
            body,
            out,
        ));
    }
    let best = (0..cands.len()).max_by(|a, b| cands[*a].0.score.total_cmp(&cands[*b].0.score).then(b.cmp(a)));
    let (body, out_layers) = match best {
        Some(i) => {
            cands[i].0.chosen = true;
            let c = &cands[i].0;
            used.push(format!(
                "chose version {} of {} (plays {}, {} layers): score {:.2}{}, p_synth {:.2}{}",
                i + 1,
                cands.len(),
                c.plays.join(" + "),
                c.layers,
                c.score,
                match c.real_like {
                    Some(true) => ", like real recordings of the kind".to_string(),
                    Some(false) => format!(", fails {}", c.fails.join(", ")),
                    None => String::new(),
                },
                c.p_synth,
                c.class_match.map(|m| format!(", heard as the words {m:.2}")).unwrap_or_default()
            ));
            (cands[i].1.clone(), cands[i].2.clone())
        }
        None => {
            let (b, o, _) = write(0, built.len());
            (b, o)
        }
    };
    for l in &out_layers {
        used.push(format!("{}: {} ({})", l.take, l.ids.join(", "), l.find));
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
    Ok(Designed {
        source: with_gain(g),
        used,
        layers: out_layers,
        real_kind,
        candidates: cands.into_iter().map(|(c, _, _)| c).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(words: &str) -> Option<&'static str> {
        let raw: Vec<String> = words
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        choose(&raw).map(|(r, _, _)| r.name.split(':').next().unwrap_or(""))
    }

    #[test]
    fn the_word_that_names_the_thing_picks_the_recipe() {
        assert_eq!(pick("sword clash"), Some("sword clash"));
        assert_eq!(pick("metal pipe hit"), Some("metal hit"));
        assert_eq!(pick("blade cuts through cloth"), Some("cloth and paper"));
        assert_eq!(pick("knocking on a wooden door"), Some("door"));
        assert_eq!(pick("church bell"), Some("bell"));
        assert_eq!(pick("body falls on dirt"), Some("landing"));
        assert_eq!(pick("knocked down onto gravel"), Some("landing"));
        assert_eq!(pick("heavy punch to the stomach"), Some("punch"));
        assert_eq!(pick("dog bark"), Some("animal"));
        assert_eq!(pick("splashing footsteps in puddles"), Some("footstep"));
        assert_eq!(pick("dagger scraping on a sword"), Some("scrape"));
        assert_eq!(pick("stomach rumbling"), Some("body"));
        assert_eq!(pick("slurping soup"), Some("food and drink"));
        assert_eq!(pick("bow string release"), Some("string"));
        assert_eq!(pick("bowling strike"), Some("ball games"));
        // A lone broad word picks nothing.
        assert_eq!(pick("a blow"), None);
    }

    #[test]
    fn words_name_classes_and_abstract_sounds() {
        assert!(classes_for("knocking on a door").contains(&"Knock"));
        assert!(classes_for("dog barks").contains(&"Dog"));
        assert!(is_abstract("short high retro coin"));
        assert!(is_abstract("ui beep"));
        assert!(!is_abstract("airplane flying over"));
        assert!(!is_abstract("dog bark"));
    }

    #[test]
    fn the_word_table_names_real_classes() {
        for (w, cs) in WORD_CLASSES {
            for c in *cs {
                assert!(
                    AUDIOSET.contains(c) || *c == "Sound effect",
                    "'{w}': '{c}' is not an AudioSet class YAMNet names"
                );
            }
        }
    }

    #[test]
    fn class_names_said_in_words_are_found_and_weighed() {
        let c = classes_for("person sneezing");
        assert!(c.contains(&"Sneeze"), "{c:?}");
        let c = classes_for("toilet flush");
        assert!(c.contains(&"Toilet flush"), "{c:?}");
        // Music genres are not sounds in the world.
        assert!(!classes_for("heavy axe swing").contains(&"Swing music"));
        let w = class_weights("fire alarm", &["fire".to_string()]);
        let get = |c: &str| w.iter().find(|x| x.0 == c).map(|x| x.1).unwrap_or(0.0);
        assert!(get("Fire alarm") > get("Fire"), "{w:?}");
        // A recording heard as both words beats a clink heard as one.
        let w = class_weights("glass breaking", &["glass".to_string()]);
        let mk = |cl: &[(&str, f32)]| Found {
            id: "x".into(),
            licence: String::new(),
            author: String::new(),
            source: String::new(),
            seconds: 1.0,
            tags: vec![],
            description: String::new(),
            measures: Default::default(),
            library: String::new(),
            file: String::new(),
            score: 0.0,
            classes: cl.iter().map(|(c, v)| (c.to_string(), *v)).collect(),
            synth_p: None,
            recorded: None,
            hits: vec![],
        };
        let clink = mk(&[("Glass", 0.953), ("Chink, clink", 0.845), ("Ding", 0.19)]);
        let breaking = mk(&[("Chink, clink", 0.95), ("Glass", 0.927), ("Breaking", 0.286)]);
        assert!(heard_as(&breaking, &w) > heard_as(&clink, &w));
    }

    #[test]
    fn nothing_that_fits_is_said_plainly() {
        let shelf = Shelf::default();
        let e = design_or_explain("dog bark", &shelf, 0).unwrap_err();
        assert!(e.message.contains("nothing in the sound library fits"), "{}", e.message);
        assert!(e.message.contains("sound_find") && e.message.contains("synth: true"));
        assert!(e.searched.iter().any(|s| s.contains("Dog")), "{:?}", e.searched);
    }
}
