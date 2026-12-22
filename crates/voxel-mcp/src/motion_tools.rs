//! Kata, the engine's animation language, over MCP: write movement as
//! text, and see any movement as words and numbers.
//!
//! - `motion_language`: the reference and every ready movement.
//! - `motion_write`: play a Kata source, save it as a clip of a rig, and
//!   say what it looks like (verdict, problems with fixes, timeline).
//! - `motion_look`: see a project or built-in movement, a clip of a rig, a
//!   recording or a source (not saved): the same report.
//! - `motion_source`: the Kata of a movement.
//! - `motion_match`: write a recording as Kata, and say how close it is.
//! - `motion_compare`: how alike two movements are, on twelve measures.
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
    /// A BVH motion capture file in the project ("refs/kick.bvh").
    #[serde(default)]
    pub file: Option<String>,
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
        p.rig.is_some() || p.clip.is_some(),
    ];
    if given.iter().filter(|x| **x).count() != 1 {
        return Err(
            ApiError::invalid("name", "give exactly one of name, source, file, or rig with clip")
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
    let (m, meant) = if let (Some(r), Some(c)) = (&p.rig, &p.clip) {
        let rig = s.rig_get(r).map_err(|e| e.with_field("rig"))?;
        let clip = rig.clips.get(c).ok_or_else(|| {
            let have: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
            ApiError::invalid("clip", format!("rig '{r}' has no clip '{c}' (it has: {})", have.join(", ")))
        })?;
        (voxel_anim::kata::motion_of(&rig, clip), None)
    } else if p.rig.is_some() || p.clip.is_some() {
        return Err(ApiError::invalid("clip", "a clip needs both rig and clip"));
    } else {
        let source = match (&p.source, &p.name) {
            (Some(x), _) => x.clone(),
            (None, n) => s.motion_source(n.as_deref().unwrap_or_default())?,
        };
        let mut k = s.motion_read(&source)?;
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

fn play_it(c: &MotionClip) -> String {
    let rig = if c.rig == "human" { "game.rig(id, \"human\")\n" } else { "" };
    let mut out = format!("{rig}game.play(id, \"{}\")", c.clip);
    if matches!(c.clip.as_str(), "idle" | "walk" | "run" | "sprint" | "jump" | "fall") {
        out += "  -- characters with this rig play it by themselves";
    } else if !c.looping {
        out += &format!("\ngame.after({:.2}, function() game.play(id, nil) end)", c.seconds);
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
    let meant = kata.meant.as_ref().map(|m| m.what.clone());
    Ok(MotionWritten {
        seen: looked(&kata.motion(FPS), meant.as_deref()),
        play_it: play_it(&clip),
        clip,
    })
}

fn matched(s: &Session, a: &MotionMatchArgs) -> ApiResult<MotionMatched> {
    let (m, meant) = load(s, &a.pick)?;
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
    let start = source
        .lines()
        .take(12)
        .map(|l| match l.char_indices().nth(200) {
            Some((i, _)) => format!("{}...", &l[..i]),
            None => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n");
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
        description = "Write a movement in Kata and save it as a clip of a rig (default the built-in \"human\"). Returns what the engine sees: a verdict (good, okay or bad, what it looks like among thousands of real recordings, the biggest problem and its fix), scores, every problem with its fix, facts (speeds, jump height, turns, steps), a timeline in words and stick figures in text. Change the lines it names and write again until it is good. The source is kept in assets/motions/<name>.kata. Mistakes come back all together with their lines. Example: {\"name\": \"wave-hello\", \"source\": \"pose rest: arms swing=5 spread=8; elbows bend=15\\npose up = rest: arm_r spread=125 swing=25; elbow_r bend=50; chest lean=-4; head twist=-8\\nat 0 rest\\nat 0.45 up: hips right=0.02\\nat 1.65 up: hips right=0.02\\nat 2.2 rest stop: hips right=0\\nwave elbow_r bend=22 every=0.4 on=0.4-1.6\\nwave hips twist=3 every=2.2\\nwave arm_l bend=4 every=2.2\\nplant feet 0-2.2\\nlag 0.03\"}.",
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
                source: s.motion_source(&a.name)?,
                note: format!("change it and save with motion_write, or start from it with `base {}`", a.name),
                name: a.name,
            })
        })
        .await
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
        description = "Delete a project movement's Kata source (assets/motions/<name>.kata). Clips made from it stay on their rigs.",
        annotations(destructive_hint = true)
    )]
    async fn motion_delete(&self, ct: CancellationToken, Parameters(a): Parameters<MotionName>) -> Result<Json<MotionDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.motion_delete(&a.name)?;
            Ok(MotionDeleted {
                note: "clips made from it stay on their rigs".into(),
                deleted: a.name,
            })
        })
        .await
    }
}
