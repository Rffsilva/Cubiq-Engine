//! Kata, the engine's animation language, over MCP: write movement as
//! text, and see any movement as words and numbers.
//!
//! - `motion_language`: the reference and every ready movement.
//! - `motion_write`: play a Kata source, save it as a clip of a rig, and
//!   say what it looks like (verdict, problems with fixes, timeline).
//! - `motion_look`: see a project or built-in movement, a clip of a rig, a
//!   recording or a source (not saved): the same report.
//! - `motion_source`: the Kata of a movement.
//! - `motion_design`: a movement from plain words, taken from real
//!   recordings that games may use.
//! - `motion_match`: write a recording as Kata, and say how close it is.
//! - `motion_from_video`: the movement of someone seen in a flat video, from
//!   where their joints are in the picture.
//! - `motion_compare`: how alike two movements are, on twelve measures.
//! - `motion_together`: two or more fighters on one clock: do the blows land?
//! - `motion_delete`: remove a movement's source.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::motions::{Copying, MotionClip, MotionInfo, Recording};
use voxel_api::{ApiError, ApiResult, ErrorCode, Session};
use voxel_kata::Motion;
use voxel_kata::compare::{Comparison, compare};
use voxel_kata::eyes::{self, Seen};
use voxel_kata::motion::heading;
use voxel_kata::takes;
use voxel_kata::together::{Fighter, Together, together};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Frames a second a source is played at to look at it.
const FPS: f64 = 60.0;

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionLanguage {
    /// The whole language reference (Markdown).
    pub reference: String,
    /// The project's movements, then the ones that come with the engine.
    pub movements: Vec<MotionInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionWriteArgs {
    /// Movement and clip name (a-z, 0-9, '-', '_'); scripts play it with
    /// game.play(id, name). idle, walk, run, jump and fall are played for
    /// characters by themselves.
    pub name: String,
    /// The Kata source (see motion_language). Example: "meant kick\nbase front_kick\nspeed 1.2".
    pub source: String,
    /// The rig to put it on; default "human", a built-in person with
    /// elbows, knees, wrists and ankles. Parts are matched by name.
    #[serde(default)]
    pub rig: Option<String>,
    /// Keep the way the movement goes inside the clip (true), or play it
    /// on the spot (false). Default: loops on the spot, other moves keep it.
    #[serde(default)]
    pub travel: Option<bool>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionWritten {
    pub clip: MotionClip,
    /// What the engine saw: verdict, scores, problems with fixes, facts,
    /// timeline in words and stick figures.
    pub seen: Seen,
    /// How to play it from a script.
    pub play_it: String,
}

/// One movement: give one of name, source, file, or rig with clip.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
pub struct MotionPick {
    /// A project or built-in movement.
    #[serde(default)]
    pub name: Option<String>,
    /// A Kata source.
    #[serde(default)]
    pub source: Option<String>,
    /// A BVH motion capture file in the project ("refs/kick.bvh"), or the
    /// joints of a flat video (".json", see motion_from_video).
    #[serde(default)]
    pub file: Option<String>,
    /// A real recording that comes with the engine, by the id
    /// motion_design gives ("cmu/02_01").
    #[serde(default)]
    pub take: Option<String>,
    /// A clip of this rig, however it was made (with `clip`).
    #[serde(default)]
    pub rig: Option<String>,
    #[serde(default)]
    pub clip: Option<String>,
    /// The stretch to take, seconds.
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    /// The recording's true frame rate, when the file's is wrong (jumps
    /// that fall at four times gravity: half the rate).
    #[serde(default)]
    pub fps: Option<f64>,
    /// Frames to skip at the start of a recording (many begin with a T-pose).
    #[serde(default)]
    pub skip: usize,
    /// Leave a recording where it stood in its scene, instead of starting
    /// it at the origin facing forward: for two people recorded together,
    /// or a take that belongs somewhere.
    #[serde(default)]
    pub keep_place: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionLookArgs {
    #[serde(flatten)]
    pub pick: MotionPick,
    /// What it is for ("kick", "walk"): checks it does that job. A source's
    /// own `meant` is used when this is left out.
    #[serde(default)]
    pub meant: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionName {
    pub name: String,
    /// Whose it is, when several rigs have one of this name (`name` can
    /// say it too: "wolf/walk").
    #[serde(default)]
    pub rig: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionSource {
    pub name: String,
    pub source: String,
    pub note: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionMatchArgs {
    /// The recording: a BVH `file`, a `rig` with a `clip`, or a movement.
    #[serde(flatten)]
    pub pick: MotionPick,
    /// How close, in millimetres at the end of each limb: 4 (default) is
    /// close to exact, 15 much shorter text, 30 a sketch to edit.
    #[serde(default)]
    pub within_mm: Option<f64>,
    /// Close the best cycle into a loop between these seconds long: [0.8, 1.5] for a walk.
    #[serde(default)]
    pub loop_seconds: Option<[f64; 2]>,
    /// Put it on the standard person of this height in metres (1.75 fits
    /// the "human" rig exactly), feet and hands kept on the floor.
    #[serde(default)]
    pub onto_height: Option<f64>,
    /// Save the copy as this movement and clip.
    #[serde(default)]
    pub save_as: Option<String>,
    /// The rig for save_as; default "human".
    #[serde(default)]
    pub save_rig: Option<String>,
    /// For save_as: see motion_write.
    #[serde(default)]
    pub travel: Option<bool>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionMatched {
    /// How close the copy is to the recording.
    pub comparison: Comparison,
    pub seconds: f64,
    /// Where the copy begins: metres forward and right of the origin, and
    /// the way it faces, degrees to the right.
    pub begins: [f64; 3],
    pub keys: usize,
    pub source_bytes: usize,
    /// The first lines of the source (motion_source gives all of it).
    pub source_start: String,
    /// What the movement looks like.
    pub verdict: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<MotionClip>,
    pub note: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionDesignArgs {
    /// What to do, in plain words: "a side kick", "sneaks along quietly",
    /// "throws a baseball", "tired old man walking".
    pub words: String,
    /// Take this one instead of the best: an id from an earlier answer.
    #[serde(default)]
    pub take: Option<String>,
    /// The stretch of it to use, seconds.
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    /// Close the best cycle into a loop between these seconds long: [0.8, 1.5] for a walk.
    #[serde(default)]
    pub loop_seconds: Option<[f64; 2]>,
    /// Write every movement of every joint out as text, this close in
    /// millimetres at the end of each limb (30 is a sketch to edit), instead
    /// of naming the recording (`base cmu/...`).
    #[serde(default)]
    pub within_mm: Option<f64>,
    /// Save it as this movement and clip.
    #[serde(default)]
    pub save_as: Option<String>,
    /// The rig for save_as; default "human".
    #[serde(default)]
    pub save_rig: Option<String>,
    /// For save_as: see motion_write.
    #[serde(default)]
    pub travel: Option<bool>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionDesigned {
    /// The one that was used.
    pub used: String,
    /// What the words point to, the best first.
    pub found: Vec<takes::Found>,
    /// What it looks like, with how real it moves.
    pub seen: Seen,
    /// The movement as Kata, to change and send to motion_write (a long
    /// one only begins here; motion_source gives all of a saved one).
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<MotionClip>,
    pub note: String,
    /// Whose recordings these are, and what they may be used for.
    pub from: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionFromVideoArgs {
    /// A JSON file in the project with where the joints are in each picture:
    /// {"size": [1280, 720], "fps": 30, "joints": "coco", "frames": [[[x, y, sure], ...], ...]}.
    /// motion_language, "From a flat video", has all of it.
    pub file: String,
    /// What you see in the pictures and flat joints do not say: a joint is
    /// nearer to the camera than another, or farther.
    /// {"t": 2.0, "to": 2.4, "joint": "hand_r", "nearer_than": "chest", "by": 0.25}
    #[serde(default)]
    pub hints: Vec<VideoHint>,
    /// What it is for ("kick", "walk"): checks it does that job.
    #[serde(default)]
    pub meant: Option<String>,
    /// How close the text is to the movement found, in millimetres at the
    /// end of each limb. Default 10; 30 is a sketch to edit.
    #[serde(default)]
    pub within_mm: Option<f64>,
    /// The stretch to take, seconds.
    #[serde(default)]
    pub from: Option<f64>,
    #[serde(default)]
    pub to: Option<f64>,
    /// Leave it where it is in front of the camera, instead of starting it
    /// at the origin facing forward.
    #[serde(default)]
    pub keep_place: bool,
    /// Close the best cycle into a loop between these seconds long: [0.8, 1.5] for a walk.
    #[serde(default)]
    pub loop_seconds: Option<[f64; 2]>,
    /// Put it on the standard person of this height in metres (1.75 fits
    /// the "human" rig exactly). Left out, the body has the build found.
    #[serde(default)]
    pub onto_height: Option<f64>,
    /// Save it as this movement and clip.
    #[serde(default)]
    pub save_as: Option<String>,
    /// The rig for save_as; default "human".
    #[serde(default)]
    pub save_rig: Option<String>,
    /// For save_as: see motion_write.
    #[serde(default)]
    pub travel: Option<bool>,
    #[serde(default)]
    pub overwrite: bool,
}

/// Give one of nearer_than and farther_than.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VideoHint {
    /// Seconds.
    pub t: f64,
    /// Until when; left out, only that moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    pub joint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearer_than: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub farther_than: Option<String>,
    /// At least how much, metres; default 0.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<f64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct VideoCamera {
    /// Metres; the floor is 0, y is up.
    pub pos: [f64; 3],
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    /// Whether the file said so, or it was found.
    pub given: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UnsureStretch {
    pub joint: String,
    pub from: f64,
    pub to: f64,
    /// How far off its distance from the camera may be.
    pub cm: f64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionFromVideo {
    /// How far the body's joints are from where they were seen, in
    /// centimetres at its distance: the middle joint, and the worst frame.
    pub off_the_picture_cm: f64,
    pub worst_cm: f64,
    pub worst_at: f64,
    /// Where the picture hardly says how far away a joint is, the worst
    /// first: look at the video there and add hints.
    pub unsure: Vec<UnsureStretch>,
    /// The camera at the first frame.
    pub camera: VideoCamera,
    /// Joints of the file that mean nothing here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown_joints: Vec<String>,
    /// What the movement looks like, with problems and fixes.
    pub seen: Seen,
    /// The movement as Kata, and the clip when it was saved. Its comparison
    /// is with the movement found, not with the video.
    pub movement: MotionMatched,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionCompareArgs {
    /// The original.
    pub a: MotionPick,
    /// The copy.
    pub b: MotionPick,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionDeleted {
    pub deleted: String,
    pub note: String,
}

/// The movement and what it says it is for.
fn load(s: &Session, p: &MotionPick) -> ApiResult<(Motion, Option<String>)> {
    let given = [
        p.name.is_some(),
        p.source.is_some(),
        p.file.is_some(),
        p.take.is_some(),
        p.rig.is_some() || p.clip.is_some(),
    ];
    if given.iter().filter(|x| **x).count() != 1 {
        return Err(
            ApiError::invalid("name", "give exactly one of name, source, file, take, or rig with clip")
                .with_hint("for example {\"name\": \"walk\"} or {\"file\": \"refs/kick.bvh\"}"),
        );
    }
    if let Some(f) = &p.file {
        let r = Recording {
            from: p.from,
            to: p.to,
            fps: p.fps,
            skip: p.skip,
            in_place: p.keep_place,
        };
        return Ok((s.motion_recording(f, &r)?, None));
    }
    let (m, meant) = if let Some(id) = &p.take {
        let pack = takes::builtin();
        let t = pack
            .get(id)
            .ok_or_else(|| ApiError::invalid("take", format!("no recording '{id}'")).with_hint("motion_design finds them by words"))?;
        (pack.motion(t), None)
    } else if let (Some(r), Some(c)) = (&p.rig, &p.clip) {
        let rig = s.rig_get(r).map_err(|e| e.with_field("rig"))?;
        let clip = rig.clips.get(c).ok_or_else(|| {
            let have: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
            ApiError::invalid("clip", format!("rig '{r}' has no clip '{c}' (it has: {})", have.join(", ")))
        })?;
        (voxel_anim::kata::going(&rig, clip), None)
    } else if p.rig.is_some() || p.clip.is_some() {
        return Err(ApiError::invalid("clip", "a clip needs both rig and clip"));
    } else {
        let source = match (&p.source, &p.name) {
            (Some(x), _) => x.clone(),
            (None, n) => s.motion_source(n.as_deref().unwrap_or_default(), None)?,
        };
        let mut k = s.motion_read(&source, None)?;
        // Look at the way it goes, whatever the clip keeps of it.
        k.in_place = false;
        (k.motion(FPS), k.meant.map(|m| m.what))
    };
    if p.from.is_none() && p.to.is_none() {
        return Ok((m, meant));
    }
    let frame = |t: f64| (t * m.fps).round().max(0.0) as usize;
    let (a, b) = (p.from.map_or(0, frame), p.to.map_or(m.frames(), |t| frame(t) + 1).min(m.frames()));
    if a + 3 > b {
        return Err(ApiError::invalid(
            "from",
            format!("nothing between those times: it is {:.2} s long", m.length()),
        ));
    }
    Ok((m.cut(a, b), meant))
}

fn looked(m: &Motion, meant: Option<&str>) -> Seen {
    eyes::look(m, meant.map(str::to_lowercase).as_deref())
}

/// One of those who move together.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FighterArgs {
    /// Short name others aim at: "a", "b", "boss".
    pub name: String,
    /// A movement of the project or a built-in one. Give this or source.
    #[serde(default)]
    pub motion: Option<String>,
    /// Kata; places may be on another fighter: "hand_r on=b.head".
    #[serde(default)]
    pub source: Option<String>,
    /// Where it starts: metres forward and right of the scene's middle.
    #[serde(default)]
    pub at: [f64; 2],
    /// Which way it looks, degrees to the right; 180 looks back at one
    /// who stands at [0, 0] with 0.
    #[serde(default)]
    pub face: f64,
    /// Size, 1 = as the text says.
    #[serde(default)]
    pub scale: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MotionTogetherArgs {
    /// Two to six.
    pub fighters: Vec<FighterArgs>,
    /// Lines added to every fighter's text, so that they stop and slow
    /// down together: "freeze 0.42 0.1".
    #[serde(default)]
    pub shared: Option<String>,
    /// Save each as the movement and clip "<save_as>-<name>".
    #[serde(default)]
    pub save_as: Option<String>,
    /// The rig to save on; default "human".
    #[serde(default)]
    pub rig: Option<String>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MotionTogether {
    #[serde(flatten)]
    pub seen: Together,
    /// Clips that were saved. Play them on the same tick, each body where
    /// its fighter starts.
    pub saved: Vec<MotionClip>,
}

fn fight(s: &Session, a: &MotionTogetherArgs) -> ApiResult<MotionTogether> {
    if !(2..=6).contains(&a.fighters.len()) {
        return Err(ApiError::invalid("fighters", "give two to six fighters"));
    }
    let mut all: Vec<Fighter> = Vec::new();
    for f in &a.fighters {
        let bad = |m: String| ApiError::invalid("fighters", format!("{}: {m}", f.name));
        if !f.name.starts_with(|c: char| c.is_ascii_lowercase())
            || !f.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(bad("a name is a letter, then a-z, 0-9 or _".into()));
        }
        if all.iter().any(|o| o.name == f.name) {
            return Err(bad("two have this name".into()));
        }
        let scale = f.scale.unwrap_or(1.0);
        if !(0.05..=50.0).contains(&scale) || !f.face.is_finite() || f.at.iter().any(|x| x.is_nan() || x.abs() > 1000.0) {
            return Err(bad("scale is 0.05 to 50, face a number of degrees, at within 1000 m".into()));
        }
        let mut source = match (&f.source, &f.motion) {
            (Some(x), None) => x.clone(),
            (None, Some(n)) => s.motion_source(n, a.rig.as_deref())?,
            _ => return Err(bad("give either motion or source".into())),
        };
        if let Some(x) = &a.shared {
            source = format!("{}\n{x}\n", source.trim_end());
        }
        all.push(Fighter {
            name: f.name.clone(),
            source,
            at: f.at,
            face: f.face,
            scale,
        });
    }
    let read = |t: &str| {
        s.motion_read(t, a.rig.as_deref()).map_err(|e| e.message).map(|mut k| {
            // Each goes where it goes.
            k.in_place = false;
            k
        })
    };
    let seen = together(&all, &read)
        .map_err(|e| ApiError::invalid("fighters", e).with_hint("motion_language, \"Two fighters\", shows how they aim at each other"))?;
    let mut saved = Vec::new();
    if let Some(n) = &a.save_as {
        for f in &seen.fighters {
            let name = format!("{n}-{}", f.name);
            saved.push(s.motion_write(&name, &f.source, a.rig.as_deref(), Some(true), a.overwrite)?.0);
        }
    }
    Ok(MotionTogether { seen, saved })
}

fn play_it(c: &MotionClip) -> String {
    let rig = if c.rig == "human" { "game.rig(id, \"human\")\n" } else { "" };
    let mut out = format!("{rig}game.play(id, \"{}\")", c.clip);
    if matches!(c.clip.as_str(), "idle" | "walk" | "run" | "sprint" | "jump" | "fall")
        || voxel_anim::human::SWIM_CLIPS.contains(&c.clip.as_str())
    {
        out += "  -- characters with this rig play it by themselves";
    } else if !c.looping {
        out = format!(
            "{rig}game.play(id, \"{0}\", {{once = true}})\n-- on the run, legs still running: game.play(id, \"{0}\", {{over = \"torso\", once = true}})",
            c.clip
        );
    }
    for h in &c.held {
        out += &format!("\n{h}");
    }
    if c.travel[0].hypot(c.travel[1]) > 0.15 {
        out += &format!(
            "\n-- the clip carries the body {:.2} m forward and {:.2} m right; the entity stays: move it there when the clip ends, or save with travel: false",
            c.travel[0], c.travel[1]
        );
    }
    out
}

fn written(s: &Session, a: &MotionWriteArgs) -> ApiResult<MotionWritten> {
    let (clip, mut kata) = s.motion_write(&a.name, &a.source, a.rig.as_deref(), a.travel, a.overwrite)?;
    kata.in_place = false;
    Ok(MotionWritten {
        seen: eyes::look_kata(&kata),
        play_it: play_it(&clip),
        clip,
    })
}

fn matched(s: &Session, a: &MotionMatchArgs) -> ApiResult<MotionMatched> {
    let (m, meant) = load(s, &a.pick)?;
    copied(s, a, m, meant)
}

fn start_of(source: &str) -> String {
    let short = |l: &str| match l.char_indices().nth(200) {
        Some((i, _)) => format!("{}...", &l[..i]),
        None => l.to_string(),
    };
    source.lines().take(12).map(|l| short(l) + "\n").collect()
}

fn copied(s: &Session, a: &MotionMatchArgs, m: Motion, meant: Option<String>) -> ApiResult<MotionMatched> {
    let (m, r) = s.motion_match(
        &m,
        &Copying {
            within: a.within_mm.map(|w| w / 1000.0),
            looped: a.loop_seconds.map(|[lo, hi]| (lo, hi)),
            onto: a.onto_height,
        },
    )?;
    let mut source = r.source;
    if let Some(f) = &a.pick.file {
        source = format!("// Copied from {f} by motion_match.\n{source}");
    }
    let clip = match &a.save_as {
        Some(n) => Some(s.motion_write(n, &source, a.save_rig.as_deref(), a.travel, a.overwrite)?.0),
        None => None,
    };
    let note = match &clip {
        Some(c) => format!(
            "saved as '{0}', clip '{0}' of rig '{1}'; read or edit it with motion_source\n{2}",
            c.clip,
            c.rig,
            play_it(c)
        ),
        None => "nothing saved: pass save_as to keep the copy".into(),
    };
    let start = start_of(&source);
    Ok(MotionMatched {
        comparison: r.comparison,
        seconds: (m.length() * 100.0).round() / 100.0,
        begins: {
            let turn = m.turns.first().map_or(0.0, |q| heading(*q).to_degrees());
            [m.root[0].x * 100.0, m.root[0].z * 100.0, turn * 100.0].map(|v| v.round() / 100.0 + 0.0)
        },
        keys: r.keys,
        source_bytes: source.len(),
        source_start: start,
        verdict: looked(&m, meant.as_deref()).verdict,
        clip,
        note,
    })
}

fn designed(s: &Session, a: MotionDesignArgs) -> ApiResult<MotionDesigned> {
    let pack = takes::builtin();
    let named: Vec<(String, String)> = s.motion_list()?.into_iter().map(|m| (m.name, m.about)).collect();
    let found = pack.find_with(&a.words, &named, 8);
    // Less than this and the main word is not in it: a wrong movement is
    // worse than none.
    const FITS: f64 = 0.3;
    let used = match (a.take, found.first()) {
        (Some(t), _) => t,
        (None, Some(f)) if f.fits >= FITS => f.id.clone(),
        (None, near) => {
            let near = near.map_or(String::new(), |_| {
                let v: Vec<String> = found.iter().take(4).map(|f| format!("{} ({})", f.id, f.words)).collect();
                format!("; the nearest are {}", v.join(", "))
            });
            return Err(
                ApiError::invalid("words", format!("nothing recorded or written answers these words{near}")).with_hint(
                    "say what the body does (kick, climb, wave, limp), pass one of the nearest as take, \
                 or write it with motion_write starting from it: seen.real says how much like a person it moves",
                ),
            );
        }
    };
    let mut pick = MotionPick {
        from: a.from,
        to: a.to,
        ..Default::default()
    };
    let name = match used.strip_prefix("move/") {
        Some(n) => {
            pick.name = Some(n.into());
            n
        }
        None => {
            pick.take = Some(used.clone());
            &used
        }
    };
    let (m, meant) = load(s, &pick).map_err(|e| e.with_field("take"))?;
    let about = found.iter().find(|f| f.id == used).map_or("", |f| f.words.as_str());
    let (m, source) = if a.loop_seconds.is_some() || a.within_mm.is_some() {
        let (m, r) = s.motion_match(
            &m,
            &Copying {
                within: Some(a.within_mm.unwrap_or(8.0) / 1000.0),
                looped: a.loop_seconds.map(|[lo, hi]| (lo, hi)),
                onto: None,
            },
        )?;
        (m, r.source)
    } else {
        // The recording itself; what the text adds goes on top.
        let span: String = [("from", a.from), ("to", a.to)]
            .iter()
            .filter_map(|(k, v)| v.map(|v| format!(" {k}={v}")))
            .collect();
        (m, format!("base {name}{span}\n"))
    };
    let source = format!("// {}: {used}, {about}\n{source}", a.words.replace('\n', " "));
    let clip = match &a.save_as {
        Some(n) => Some(s.motion_write(n, &source, a.save_rig.as_deref(), a.travel, a.overwrite)?.0),
        None => None,
    };
    Ok(MotionDesigned {
        seen: looked(&m, meant.as_deref()),
        from: if used.starts_with("move/") {
            "a movement of the engine or the project".into()
        } else {
            pack.source(&used).into()
        },
        note: match &clip {
            Some(c) => format!("saved as '{}' of rig '{}'\n{}", c.clip, c.rig, play_it(c)),
            None => "nothing saved: pass save_as, or send the source with your changes to motion_write".into(),
        },
        source: start_of(&source),
        clip,
        used,
        found,
    })
}

fn from_video(s: &Session, a: MotionFromVideoArgs) -> ApiResult<MotionFromVideo> {
    let hints: Vec<serde_json::Value> = a.hints.iter().filter_map(|h| serde_json::to_value(h).ok()).collect();
    let (flat, l) = s.motion_from_flat(&a.file, &hints)?;
    let r = Recording {
        from: a.from.map(|t| t - flat.first),
        to: a.to.map(|t| t - flat.first),
        in_place: a.keep_place,
        ..Default::default()
    };
    let m = voxel_api::session::motions::cut(l.motion, &r)?;
    let args = MotionMatchArgs {
        pick: MotionPick {
            file: Some(a.file),
            ..Default::default()
        },
        within_mm: Some(a.within_mm.unwrap_or(10.0)),
        loop_seconds: a.loop_seconds,
        onto_height: a.onto_height,
        save_as: a.save_as,
        save_rig: a.save_rig,
        travel: a.travel,
        overwrite: a.overwrite,
    };
    let to = |v: f64, k: f64| (v * k).round() / k + 0.0;
    Ok(MotionFromVideo {
        off_the_picture_cm: to(l.off * 100.0, 10.0),
        worst_cm: to(l.worst.0 * 100.0, 10.0),
        worst_at: to(l.worst.1 + flat.first, 100.0),
        unsure: l
            .unsure
            .iter()
            .take(12)
            .map(|u| UnsureStretch {
                joint: u.joint.clone(),
                from: to(u.from + flat.first, 100.0),
                to: to(u.to + flat.first, 100.0),
                cm: to(u.by * 100.0, 1.0),
            })
            .collect(),
        camera: VideoCamera {
            pos: l.eye.at.to_array().map(|v| to(v, 100.0)),
            yaw_deg: to(l.eye.yaw, 10.0),
            pitch_deg: to(l.eye.pitch, 10.0),
            roll_deg: to(l.eye.roll, 10.0),
            given: flat.camera.is_some(),
        },
        unknown_joints: flat.unknown.clone(),
        seen: looked(&m, a.meant.as_deref()),
        movement: copied(s, &args, m, a.meant)?,
    })
}

#[tool_router(router = motion_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Kata, the engine's animation language: the whole reference (poses in body words, beats, easing, jumps, planted feet, exact tracks) and every ready movement of the project and the engine (walk, run, kicks, punches, flips, dances...). Read it before writing a movement.",
        annotations(read_only_hint = true)
    )]
    async fn motion_language(&self, ct: CancellationToken) -> Result<Json<MotionLanguage>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(MotionLanguage {
                reference: voxel_kata::language(),
                movements: s.motion_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Write a movement in Kata and save it as a clip of a rig (default the built-in \"human\"). Returns what the engine sees: a verdict (good, okay or bad, what it looks like among thousands of real recordings, the biggest problem and its fix), scores, every problem with its fix, facts (speeds, jump height, turns, steps), a timeline in words and stick figures in text. Change the lines it names and write again until it is good. The source is kept in assets/motions/<rig>/<name>.kata. Mistakes come back all together with their lines. Example: {\"name\": \"wave-hello\", \"source\": \"pose rest: arms swing=5 spread=8; elbows bend=15\\npose up = rest: arm_r spread=125 swing=25; elbow_r bend=50; chest lean=-4; head twist=-8\\nat 0 rest\\nat 0.45 up: hips right=0.02\\nat 1.65 up: hips right=0.02\\nat 2.2 rest stop: hips right=0\\nwave elbow_r bend=22 every=0.4 on=0.4-1.6\\nwave hips twist=3 every=2.2\\nwave arm_l bend=4 every=2.2\\nplant feet 0-2.2\\nlag 0.03\"}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn motion_write(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MotionWriteArgs>,
    ) -> Result<Json<MotionWritten>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| written(s, &a)).await
    }

    #[tool(
        description = "See any movement as words and numbers, without saving anything: a project or built-in movement (name), a Kata source, a clip of any rig (rig and clip, however it was made), or a BVH motion capture file in the project (file, with from/to seconds). The same report as motion_write: verdict, what it looks like, problems with fixes, facts, timeline and stick figures. Example: {\"rig\": \"player\", \"clip\": \"walk\", \"meant\": \"walk\"}.",
        annotations(read_only_hint = true)
    )]
    async fn motion_look(&self, ct: CancellationToken, Parameters(a): Parameters<MotionLookArgs>) -> Result<Json<Seen>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let p = &a.pick;
            if (p.name.is_some() ^ p.source.is_some())
                && p.file.is_none()
                && p.rig.is_none()
                && p.clip.is_none()
                && p.from.is_none()
                && p.to.is_none()
            {
                let source = match (&p.source, &p.name) {
                    (Some(x), _) => x.clone(),
                    (None, n) => s.motion_source(n.as_deref().unwrap_or_default(), None)?,
                };
                let mut k = s.motion_read(&source, None)?;
                k.in_place = false;
                // A drawn fight is judged as one.
                if k.anime && a.meant.is_none() {
                    return Ok(eyes::look_kata(&k));
                }
            }
            let (m, meant) = load(s, &a.pick)?;
            Ok(looked(&m, a.meant.as_deref().or(meant.as_deref())))
        })
        .await
    }

    #[tool(
        description = "The Kata source of a project or built-in movement, to learn from, change and send back with motion_write. `base NAME` in a new source starts from it without copying it.",
        annotations(read_only_hint = true)
    )]
    async fn motion_source(&self, ct: CancellationToken, Parameters(a): Parameters<MotionName>) -> Result<Json<MotionSource>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(MotionSource {
                source: s.motion_source(&a.name, a.rig.as_deref())?,
                note: format!("change it and save with motion_write, or start from it with `base {}`", a.name),
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Make a movement from plain words. Finds it among real recordings of people that games may use and the ready movements, and gives it as Kata on the standard person: a short text (`base cmu/... from= to=`) that you can add your own beats to, keeping the real legs and breathing and changing what the hands do. Says how much like a real person it moves and lists the other candidates: ask again with take to use one, from/to to keep a part, loop_seconds to close a walk. Example: {\"words\": \"sneaks along quietly\", \"loop_seconds\": [0.8, 2], \"save_as\": \"sneak\"}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn motion_design(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MotionDesignArgs>,
    ) -> Result<Json<MotionDesigned>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| designed(s, a)).await
    }

    #[tool(
        description = "Write a real recording as Kata: a BVH motion capture file in the project (file, from/to seconds), or a clip of a rig. Says how close the copy is (0-100 over twelve measures; 97 and up is under 2 mm) and what the movement looks like; save_as keeps it as a movement and a clip. loop_seconds closes the best cycle of a walk or idle into a loop, onto_height puts it on the standard person, within_mm trades closeness for shorter text. Example: {\"file\": \"refs/walk.bvh\", \"loop_seconds\": [0.8, 1.5], \"onto_height\": 1.75, \"save_as\": \"walk\"}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn motion_match(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MotionMatchArgs>,
    ) -> Result<Json<MotionMatched>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| matched(s, &a)).await
    }

    #[tool(
        description = "Start a movement from a flat video: give where a person's joints are in each picture (a JSON file in the project, from any pose program: coco, openpose and mediapipe lists are known, or your own marks) and get the whole movement in space, on a body, with planted feet, as Kata. Says how well it lies on the picture, what the movement looks like, and where nobody could tell how far away a joint is, so you can add hints. The engine does not find the joints in the video itself. Example: {\"file\": \"refs/dance.json\", \"hints\": [{\"t\": 2.0, \"joint\": \"hand_r\", \"nearer_than\": \"chest\", \"by\": 0.25}], \"onto_height\": 1.75, \"save_as\": \"dance\"}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn motion_from_video(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MotionFromVideoArgs>,
    ) -> Result<Json<MotionFromVideo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| from_video(s, a)).await
    }

    #[tool(
        description = "Two to six fighters on one clock: says for every hit, heavy_hit and launch event whether it lands (metres to the nearest part of another), who goes through whom, and if they freeze at different moments, with each one's own verdict. In a source, a hand or foot may be put on another's body: `hand_r on=b.head`, `foot_r on=b.chest+0,0.1,0`, `on=b.sword@1.2`, `on=b.sword*0.5` (halfway along the blade); the answer has the text with the numbers worked out. `shared` lines (freeze, tempo) go to all; `save_as` saves each as a clip. Example: {\"fighters\": [{\"name\": \"a\", \"motion\": \"heavy_punch\"}, {\"name\": \"b\", \"motion\": \"hit_head\", \"at\": [1.5, 0], \"face\": 180}]}."
    )]
    async fn motion_together(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MotionTogetherArgs>,
    ) -> Result<Json<MotionTogether>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| fight(s, &a)).await
    }

    #[tool(
        description = "How alike two movements are: each side is a movement (name), a Kata source, a BVH file (file, from/to) or a rig's clip. Returns a similarity 0-100, the weakest measures in words, and twelve measures with error and score: joint positions (MPJPE), pose, turns, hands and feet, path, facing, speed, acceleration, smoothness, foot contacts, timing and length. Put the original as a. Example: {\"a\": {\"file\": \"refs/kick.bvh\"}, \"b\": {\"name\": \"kick\"}}.",
        annotations(read_only_hint = true)
    )]
    async fn motion_compare(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MotionCompareArgs>,
    ) -> Result<Json<Comparison>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let (x, _) = load(s, &a.a).map_err(|e| e.with_field("a"))?;
            let (y, _) = load(s, &a.b).map_err(|e| e.with_field("b"))?;
            let shared = x.body.bones.iter().filter(|b| y.body.index(&b.name).is_some()).count();
            if shared < 3 {
                return Err(ApiError::new(
                    ErrorCode::InvalidArgument,
                    format!("these bodies share {shared} joint names: nothing to compare"),
                )
                .with_field("b"));
            }
            Ok(compare(&x, &y))
        })
        .await
    }

    #[tool(
        description = "Delete a project movement's Kata source (assets/motions/<rig>/<name>.kata). Clips made from it stay on their rigs.",
        annotations(destructive_hint = true)
    )]
    async fn motion_delete(&self, ct: CancellationToken, Parameters(a): Parameters<MotionName>) -> Result<Json<MotionDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.motion_delete(&a.name, a.rig.as_deref())?;
            Ok(MotionDeleted {
                note: "clips made from it stay on their rigs".into(),
                deleted: a.name,
            })
        })
        .await
    }
}
