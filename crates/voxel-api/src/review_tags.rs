//! The words people pick on a review page, and what each usually means
//! for whoever made the thing. Specific on purpose: with vague tags people
//! use one as a catch-all and the answer says nothing. Agents can replace
//! the lists per review (`problem_tags`, `praise_tags`).

const SOUND: &[(&str, &str)] = &[
    (
        "doesn't fit",
        "it sounds like something else than it is meant to be; read the note, compare with a real recording (sound_compare) and rebuild it from what the real thing is made of",
    ),
    (
        "harsh / shrill",
        "too much energy around 2 to 6 kHz; low-pass it, or swap a bare saw or square for a softer voice",
    ),
    (
        "muddy / boomy",
        "too much at 120 to 300 Hz or too much reverb; high-pass the layers that are not the body, and keep short sounds dry",
    ),
    ("thin / weak", "no body; add a low thump under it and let it last a little longer"),
    (
        "cheap / toy-like",
        "one bare oscillator; layer noise for the contact and a filtered body, and vary the pitch",
    ),
    (
        "sounds synthetic",
        "clean sine or FM tones read as glass and synths; build it from resonant filtered noise, or start from a recording with sound_match",
    ),
    ("too quiet", "raise its volume, or its peak if it is only a short tick"),
    ("too loud", "lower its volume to match the game's other sounds (sound_report)"),
    ("too long", "shorten the decay or cut the tail"),
    ("too short", "give it a longer decay so the ear has time to hear what it is"),
    (
        "pops / crackles",
        "clipping or a hard start or end; lower the level and fade the ends by a few milliseconds",
    ),
    ("boring", "nothing changes in it; move the pitch, filter or level over its length"),
];
const MUSIC: &[(&str, &str)] = &[
    (
        "doesn't fit",
        "the mood is wrong for the place; check key, tempo and instruments against what it is meant for",
    ),
    (
        "out of tune",
        "clashing notes; read sound_listen's clashes and off-key notes and move them into the chord",
    ),
    ("harsh / shrill", "a bright lead or hats too loud; use a softer voice or lower them"),
    (
        "muddy / boomy",
        "low chords and bass cover each other; move the chords up an octave and high-pass the pad",
    ),
    ("thin / weak", "add a bass line or a pad under the melody"),
    ("cheap / toy-like", "bare chip voices; use richer voices and a little room"),
    (
        "boring",
        "the same bars repeat; vary the melody's rhythm, add a second section or bring parts in and out",
    ),
    ("too busy", "too many parts or notes at once; drop a part and leave rests"),
    ("too fast", "lower the tempo"),
    ("too slow", "raise the tempo or halve the note lengths"),
    ("too quiet", "raise its volume"),
    ("too loud", "lower it so effects are heard over it"),
    (
        "loop jumps",
        "the end does not lead into the start; end on a chord that wants the first one, and let tails wrap",
    ),
    ("pops / crackles", "clipping; lower the parts that peak together"),
];
const ANIMATION: &[(&str, &str)] = &[
    (
        "doesn't fit",
        "it reads as another move, or not as this character; read the note and look at a real one",
    ),
    (
        "stiff / robotic",
        "everything starts and stops together; let hips lead, then chest, then arms, with small delays, and never hold a pose dead still",
    ),
    (
        "floaty / no weight",
        "too long in the air or too even; bend the knees before and after, fall faster than you rise, and drop the hips on landing",
    ),
    (
        "weak / no impact",
        "no wind-up or no stop; wind up longer, strike in 2 to 4 frames, and hold the hit a moment",
    ),
    ("too fast", "lengthen the clip or the strike"),
    ("too slow", "shorten the clip, above all the wind-up and recovery"),
    ("too small", "bigger turns: it cannot be read from the game's camera"),
    ("overdone", "smaller turns and less follow-through"),
    (
        "jerky / snaps",
        "two keys too close together or a step ease; spread the keys and smooth them",
    ),
    ("loop jumps", "make the last key equal the first"),
    (
        "feet slide",
        "the planted foot must stay still over the ground; match stride length to speed",
    ),
    (
        "looks broken",
        "a limb goes through the body or bends the wrong way; check it from the front and the side with rig_preview",
    ),
    (
        "off balance",
        "the weight is not over the planted foot; shift the hips over it or lean the chest the other way",
    ),
    ("boring", "no character in it; add a head turn, a weight shift or a flourish"),
];
const PICTURE: &[(&str, &str)] = &[
    ("doesn't fit", "wrong for its job or for the game's look; read the note"),
    ("hard to read", "too much going on, or too little contrast with what is behind it"),
    ("ugly colours", "fewer colours, closer to the game's palette"),
    ("too much", "tone it down"),
    ("too little", "make it bigger, brighter or longer"),
    ("boring", "add contrast, movement or a surprise"),
];

pub fn problems(kind: &str) -> &'static [&'static str] {
    use std::sync::OnceLock;
    static NAMES: OnceLock<[Vec<&'static str>; 4]> = OnceLock::new();
    let all = NAMES.get_or_init(|| [SOUND, MUSIC, ANIMATION, PICTURE].map(|t| t.iter().map(|x| x.0).collect()));
    match kind {
        "sound" => &all[0],
        "music" => &all[1],
        "animation" => &all[2],
        _ => &all[3],
    }
}

pub fn praise(kind: &str) -> &'static [&'static str] {
    match kind {
        "sound" => &["love it", "fits perfectly", "punchy", "satisfying", "realistic"],
        "music" => &["love it", "fits perfectly", "catchy", "great mood"],
        "animation" => &["love it", "fits perfectly", "powerful", "smooth", "natural", "full of character"],
        _ => &["love it", "fits perfectly", "beautiful", "clear"],
    }
}

pub fn is_praise(kind: &str, tag: &str) -> bool {
    praise(kind).contains(&tag)
}

/// What to change when someone picks this tag; none for praise and for
/// an agent's own tags.
pub fn means(kind: &str, tag: &str) -> Option<&'static str> {
    let t = match kind {
        "sound" => SOUND,
        "music" => MUSIC,
        "animation" => ANIMATION,
        _ => PICTURE,
    };
    t.iter().find(|x| x.0 == tag).map(|x| x.1)
}

/// "door_sounds" -> "Door sounds".
pub fn title(name: &str) -> String {
    let t = name.replace(['-', '_'], " ");
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or(t)
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
