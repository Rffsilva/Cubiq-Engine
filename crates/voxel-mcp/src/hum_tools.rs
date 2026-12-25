//! Hum, the engine's sound language, over MCP: write sounds and music as
//! text, and hear any sound as words and numbers.
//!
//! - `sound_language`: the reference and the built-in voices.
//! - `sound_write`: render a Hum source, save it as a project sound, and
//!   say how it sounds (verdict, scores, problems with fixes, timeline).
//! - `sound_listen`: hear a project or built-in sound (or a source, not
//!   saved): the same report.
//! - `sound_source`: the Hum source of a project sound.
//! - `sound_match`: write a recording as Hum (tones, noise shape, gain
//!   curves), refined until it measures close, and say how close.
//! - `sound_compare`: how alike two sounds are, on twelve measures, and
//!   the match % on the realism measures.
//! - `sound_find`: real recordings for takes, found by words.
//! - `sound_library`: the sound libraries a game reaches, and their indexes.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::sound_takes::{LibraryChange, LibraryStatus, SoundFound};
use voxel_api::session::sounds::SoundInfo;
use voxel_api::{ApiError, ApiResult, Session};
use voxel_audio::hum::compare::Comparison;
use voxel_audio::hum::critique::Critique;
use voxel_audio::hum::listen::{self, Hints, Kind, Listening};

use crate::sound_tools::{Heard, keep, samples, surface};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundWriteArgs {
    /// Sound name (a-z, 0-9, '-', '_'); scripts play it with game.sound(name, pos).
    pub name: String,
    /// The Hum source (see sound_language). Example: "tempo 300\nvoice c = chip\nc: | (B5 E6) - - . |".
    pub source: String,
    #[serde(default)]
    pub overwrite: bool,
    /// Also write <name>_1 ... as more takes of the sound (2-10 in all),
    /// each with another `seed`: takes with several recordings play
    /// another one, and `vary` moves each a little, so a sound heard
    /// often never repeats exactly. The game plays them in turn.
    #[serde(default)]
    pub variants: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundWritten {
    pub sound: SoundInfo,
    /// Every name written (the sound and its variants).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    /// The real recordings its takes played, with licence and author
    /// (CC-BY ones are credited in CREDITS.md).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<voxel_audio::hum::takes::UsedTake>,
    /// How it sounds, the biggest problem and its fix.
    pub verdict: String,
    /// What the engine heard: scores, problems with fixes, facts, timeline.
    pub listening: Listening,
    /// Exact checks from the source: chords per bar, parts, issues by bar and part.
    pub score: Critique,
    /// The WAV and picture saved for a person.
    pub files: Heard,
    /// How to play it from a script.
    pub play_it: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SoundListenArgs {
    /// A sound to hear: a project sound (made with Hum, imported or
    /// designed) or a built-in one.
    #[serde(default)]
    pub name: Option<String>,
    /// Or a Hum source to hear without saving it.
    #[serde(default)]
    pub source: Option<String>,
    /// For built-in sounds: the material they come from ("rock", "wood"...).
    #[serde(default)]
    pub material: Option<String>,
    /// "music" or "effect" when you know (changes which rules apply);
    /// default: guessed from the sound.
    #[serde(default)]
    pub kind: Option<String>,
    /// For music without a source: it loops (checks the seam).
    #[serde(default)]
    pub looped: bool,
    /// What the effect is meant to be ("sword clash", "punch", "hammer on
    /// anvil", or a kind: blade_clash, metal_clang, punch, bodyfall,
    /// footstep, explosion, whoosh, fire, electricity, wind). The answer's
    /// listening.real then says whether it is like real recordings of that
    /// kind. Hum sources use their `meant` line when this is not given.
    #[serde(default)]
    pub meant: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundHeard {
    pub verdict: String,
    pub listening: Listening,
    /// Exact checks, when the sound has a Hum source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<Critique>,
    pub files: Heard,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundSourceArgs {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundSource {
    pub name: String,
    /// The Hum source, or null if the sound was imported or recorded.
    pub source: Option<String>,
    pub note: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct VoiceInfo {
    pub name: String,
    pub about: String,
    /// Its modules in Hum, exactly.
    pub modules: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundLanguage {
    /// The whole language reference (Markdown).
    pub reference: String,
    /// Built-in voices: `voice NAME = <name>` starts from one.
    pub voices: Vec<VoiceInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundMatchArgs {
    /// The recording: a project sound (imported WAV/OGG or any other) or
    /// a built-in sound, by name.
    #[serde(default)]
    pub name: Option<String>,
    /// Or a WAV/OGG file inside the project, relative to its folder
    /// ("refs/horse.ogg").
    #[serde(default)]
    pub file: Option<String>,
    /// Save the Hum copy as this project sound (WAV + .hum source).
    /// Without it nothing is saved.
    #[serde(default)]
    pub save_as: Option<String>,
    #[serde(default)]
    pub overwrite: bool,
    /// At most this many tones (pitched lines); default 24.
    #[serde(default)]
    pub max_tones: Option<usize>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundMatched {
    /// How close the Hum copy measures to the recording (see measures).
    pub comparison: Comparison,
    /// Pitched lines found.
    pub tones: usize,
    /// Size of the Hum source.
    pub source_bytes: usize,
    /// Its first lines (the whole source: sound_source on save_as).
    pub source_start: String,
    /// The saved copy, when save_as was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundInfo>,
    pub note: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SoundSide {
    /// A project or built-in sound.
    #[serde(default)]
    pub name: Option<String>,
    /// Or a WAV/OGG file inside the project.
    #[serde(default)]
    pub file: Option<String>,
    /// Or a Hum source.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundCompareArgs {
    /// The reference (usually the real recording).
    pub a: SoundSide,
    /// The sound to judge against it.
    pub b: SoundSide,
    /// What the sounds are meant to be ("sword clash", or a kind such as
    /// blade_clash): b is then also judged against real recordings of
    /// that kind (real.b_realism).
    #[serde(default)]
    pub meant: Option<String>,
}

fn load(s: &Session, field: &str, name: Option<&str>, file: Option<&str>, source: Option<&str>) -> ApiResult<Vec<f32>> {
    match (name, file, source) {
        (_, _, Some(src)) => Ok(s.sound_hum_render(src)?.1.samples),
        (_, Some(f), _) => {
            let root = s.project_root()?;
            let p = root.join(f);
            let inside = p
                .canonicalize()
                .ok()
                .zip(root.canonicalize().ok())
                .is_some_and(|(p, r)| p.starts_with(r));
            if !inside {
                return Err(ApiError::invalid(field, format!("'{f}' is not a file inside the project")));
            }
            let bytes = std::fs::read(&p).map_err(|e| ApiError::new(voxel_api::ErrorCode::Io, e.to_string()).with_field(field))?;
            voxel_audio::decode_audio(&bytes).map_err(|e| ApiError::invalid(field, e.to_string()))
        }
        (Some(n), _, _) => Ok(samples(s, n, surface(None), 0).map_err(|e| e.with_field(field))?.to_vec()),
        _ => Err(ApiError::invalid(field, "give a sound name, a file or a Hum source")),
    }
}

fn matched(s: &Session, a: &SoundMatchArgs) -> ApiResult<SoundMatched> {
    let x = load(s, "name", a.name.as_deref(), a.file.as_deref(), None)?;
    let mut o = voxel_audio::hum::matcher::MatchOptions::default();
    if let Some(t) = a.max_tones {
        o.max_tones = t.min(200);
    }
    let m = voxel_audio::hum::matcher::match_audio(&x, &o);
    let sound = match &a.save_as {
        Some(n) => Some(s.sound_write_hum(n, &m.source, a.overwrite)?.0),
        None => None,
    };
    let start: String = m
        .source
        .lines()
        .take(8)
        .map(|l| {
            if l.len() > 200 {
                format!("{}...", &l[..200])
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let note = match &a.save_as {
        Some(n) => format!("saved as '{n}': play it with game.sound(\"{n}\", pos); read or edit the source with sound_source"),
        None => "nothing saved: pass save_as to keep the copy".to_string(),
    };
    Ok(SoundMatched {
        comparison: m.comparison,
        tones: m.tones,
        source_bytes: m.source.len(),
        source_start: start,
        sound,
        note,
    })
}

fn compared(s: &Session, a: &SoundCompareArgs) -> ApiResult<Comparison> {
    let x = load(s, "a", a.a.name.as_deref(), a.a.file.as_deref(), a.a.source.as_deref())?;
    let y = load(s, "b", a.b.name.as_deref(), a.b.file.as_deref(), a.b.source.as_deref())?;
    let kind = match a.meant.as_deref() {
        Some(m) => Some(real_kind(m, "meant")?),
        None => None,
    };
    let mut c = voxel_audio::hum::compare::compare(&x, &y);
    c.real = Some(voxel_audio::hum::real::compare(&x, &y, kind));
    Ok(c)
}

fn real_kind(m: &str, field: &str) -> ApiResult<&'static str> {
    voxel_audio::hum::real::kind_for(m).ok_or_else(|| {
        ApiError::invalid(field, format!("'{m}' names no kind of real sound the judge knows")).with_hint(format!(
            "use one of {} or words like \"sword clash\", \"punch\", \"footstep\"",
            voxel_audio::hum::real::KINDS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", ")
        ))
    })
}

fn written(s: &Session, a: &SoundWriteArgs) -> ApiResult<SoundWritten> {
    let (sound, song, r, heard, names) = s.sound_write_hum_variants(&a.name, &a.source, a.overwrite, a.variants.unwrap_or(1))?;
    let stereo: Vec<f32> = r.samples.iter().flat_map(|x| [*x, *x]).collect();
    let (_, files) = keep(s, &format!("hum-{}", a.name), &stereo, vec![heard.score.summary.clone()])?;
    let play_it = if song.looped {
        format!(
            "-- loop it for every player\nlocal function music()\n  for _, p in game.players() do game.sound_to(p, \"{n}\", 0.5) end\nend\nmusic()\ngame.every({len:.3}, music)",
            n = a.name,
            len = r.samples.len() as f32 / voxel_audio::RATE as f32
        )
    } else {
        format!("game.sound(\"{}\", pos)", a.name)
    };
    Ok(SoundWritten {
        sound,
        variants: if names.len() > 1 { names } else { Vec::new() },
        takes: r.takes.clone(),
        verdict: heard.listening.verdict.clone(),
        listening: heard.listening,
        score: heard.score,
        files,
        play_it,
    })
}

fn kind_of(k: Option<&str>) -> ApiResult<Kind> {
    match k {
        None => Ok(Kind::Auto),
        Some("music") => Ok(Kind::Music),
        Some("effect") | Some("sfx") => Ok(Kind::Effect),
        Some(other) => Err(ApiError::invalid("kind", format!("'{other}': use \"music\" or \"effect\""))),
    }
}

fn heard_of(s: &Session, a: &SoundListenArgs) -> ApiResult<SoundHeard> {
    let src = match (&a.source, &a.name) {
        (Some(src), _) => Some(src.clone()),
        (None, Some(n)) => s.sound_source(n).ok().flatten(),
        (None, None) => {
            return Err(ApiError::invalid("name", "give a sound name or a Hum source")
                .with_hint("for example {\"name\": \"coin\"} or {\"source\": \"voice z = zap\\nat 0 z C5 0.25\"}"));
        }
    };
    let label = a.name.clone().unwrap_or_else(|| "source".into());
    let kind = match a.meant.as_deref() {
        Some(m) => Some(real_kind(m, "meant")?),
        None => None,
    };
    if let Some(src) = src {
        let (_, r, mut heard) = s.sound_hum_render(&src)?;
        if let Some(k) = kind {
            judge_real(&mut heard.listening, &r.samples, k);
        }
        let stereo: Vec<f32> = r.samples.iter().flat_map(|x| [*x, *x]).collect();
        let (_, files) = keep(s, &format!("listen-{label}"), &stereo, vec![heard.score.summary.clone()])?;
        return Ok(SoundHeard {
            verdict: heard.listening.verdict.clone(),
            listening: heard.listening,
            score: Some(heard.score),
            files,
        });
    }
    let name = a.name.as_deref().unwrap_or_default();
    let mono = samples(s, name, surface(a.material.as_deref()), 0).map_err(|e| e.with_field("name"))?;
    let hints = Hints {
        kind: kind_of(a.kind.as_deref())?,
        tempo: None,
        bar_beats: None,
        looped: a.looped,
    };
    let mut l = listen::listen(&mono, &hints);
    if let Some(k) = kind {
        judge_real(&mut l, &mono, k);
    }
    let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x, *x]).collect();
    let (_, files) = keep(s, &format!("listen-{label}"), &stereo, Vec::new())?;
    Ok(SoundHeard {
        verdict: l.verdict.clone(),
        listening: l,
        score: None,
        files,
    })
}

/// Judge a sound against real recordings of a kind, and say so among
/// its problems when it is not like them.
fn judge_real(l: &mut Listening, x: &[f32], kind: &str) {
    l.problems.retain(|p| !matches!(p.kind.as_str(), "glassy" | "unreal" | "synthetic"));
    l.real = voxel_audio::hum::real::judge(x, kind);
    for p in l.real.as_ref().map(voxel_audio::hum::real::problems).unwrap_or_default() {
        listen::add_problem(l, p);
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundFindArgs {
    /// What to find, in a few words: "sword clash", "footstep snow",
    /// "low boom", "short bright metal hit", "whoosh".
    pub words: String,
    /// How many (default 10, at most 100).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Leave out recordings longer than this, seconds.
    #[serde(default)]
    pub max_seconds: Option<f32>,
}

#[tool_router(router = hum_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The reference of Hum, the engine's sound language (how to write sound effects and music as text: voices made of oscillators, filters, envelopes and effects; parts written bar by bar; sections; timed events) and every built-in voice with its exact modules. Read it before sound_write.",
        annotations(read_only_hint = true)
    )]
    async fn sound_language(&self) -> Result<Json<SoundLanguage>, ToolError> {
        Ok(Json(SoundLanguage {
            reference: voxel_audio::hum::LANGUAGE.to_string(),
            voices: voxel_audio::hum::presets::PRESETS
                .iter()
                .map(|(n, a, m)| VoiceInfo {
                    name: n.to_string(),
                    about: a.to_string(),
                    modules: m.to_string(),
                })
                .collect(),
        }))
    }

    #[tool(
        description = "Write a sound effect or a piece of music in Hum (see sound_language), render it and save it as a project sound (assets/sounds/<name>.wav, with the source in <name>.hum). Because you cannot hear, the answer says how it sounds: a verdict (good or bad, what it is like, the biggest problem and the fix), scores out of 10, problems (clipping, clicks, loop seams, muddy, harsh, clashing notes by bar and part, off-key notes, parts covering each other, buried melody, repetitive...), the notes and chords heard per beat, key, tempo, loudness and mood. Change the lines it points at and write again until the verdict is good. Mistakes in the source come back all together with their line numbers. Takes ('take hit = ID', ids from sound_find, or files in assets/sounds) play real recordings, shaped like voices; the answer lists them with their licences, and CC-BY ones are credited in CREDITS.md. variants: 4 writes more takes of the sound (name_1...) for variety.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn sound_write(&self, ct: CancellationToken, Parameters(a): Parameters<SoundWriteArgs>) -> Result<Json<SoundWritten>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| written(s, &a)).await
    }

    #[tool(
        description = "Hear a sound as words and numbers: any project sound (written in Hum, designed, imported WAV/OGG) or built-in sound by name, or a Hum source without saving it. Returns a verdict, scores, problems with fixes, facts (loudness LUFS, tonal balance per band, brightness, noisiness, roughness, how much notes clash, attack/decay, pitch movement, tempo, key, chords, structure) and a timeline of notes and chords per beat. Sounds made with Hum also get exact checks from their source. Example: {\"name\": \"theme\"}.",
        annotations(read_only_hint = true)
    )]
    async fn sound_listen(&self, ct: CancellationToken, Parameters(a): Parameters<SoundListenArgs>) -> Result<Json<SoundHeard>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| heard_of(s, &a)).await
    }

    #[tool(
        description = "Write a real recording as Hum, exactly: the matcher finds its pitched lines (tone paths), writes what is left as a noise shape (levels per band over time) with gain curves for the hits, renders it, measures the difference and refines it. Returns how close the copy is (0-100 over twelve measures: loudness, loudness over time, mel spectrum, MFCC timbre, brightness, roll-off, noisiness, zero crossings, pitch accuracy, harmony, onsets, length; about 90 = as close as a 64 kbps Ogg copy) and saves the copy as a project sound with save_as. Use it to learn how a real sound is built, or to start from a recording and edit the Hum. Example: {\"file\": \"refs/anvil.ogg\", \"save_as\": \"anvil\"}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn sound_match(&self, ct: CancellationToken, Parameters(a): Parameters<SoundMatchArgs>) -> Result<Json<SoundMatched>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| matched(s, &a)).await
    }

    #[tool(
        description = "How alike two sounds are: each side is a project or built-in sound (name), a WAV/OGG file in the project (file) or a Hum source (source). Returns a similarity 0-100, the weakest measures in words, and twelve measures with both values, the error and a score: loudness, loudness over time, mel spectrum, MFCC timbre, brightness, roll-off, noisiness, zero crossings, pitch accuracy (YIN), harmony (chroma), onsets and length, plus fixes: what to change in b to come closer to a, in words (where and in which band it is too loud or quiet, missing or extra hits, too noisy or tonal). Put the real recording as a. Example: {\"a\": {\"file\": \"refs/door.ogg\"}, \"b\": {\"name\": \"door\"}}.",
        annotations(read_only_hint = true)
    )]
    async fn sound_compare(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SoundCompareArgs>,
    ) -> Result<Json<Comparison>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| compared(s, &a)).await
    }

    #[tool(
        description = "Find real recordings for Hum takes by words (\"sword clash\", \"footstep snow\", \"low boom\", \"short bright metal hit\"), in the game's sound libraries and the engine's built-in recordings. Each comes with its id (write it in a take: 'take hit = ID'), licence and author, length, tags, a short description from its measures (attack, how long it rings, brightness, noise or tone, low end, loudness) and the measures themselves, best match first. Several ids in one take make a pool: each play picks the next. sound_library shows and sets the libraries.",
        annotations(read_only_hint = true)
    )]
    async fn sound_find(&self, ct: CancellationToken, Parameters(a): Parameters<SoundFindArgs>) -> Result<Json<SoundFound>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.sound_find(&a.words, a.limit.unwrap_or(10), a.max_seconds)
        })
        .await
    }

    #[tool(
        description = "The sound libraries this game's Hum takes can use (folders of real recordings, each with an index: ids, licences, authors, lengths, tags and measures), and changes to them: index (make or refresh a folder's index; only new or changed files are measured; an index.tsv in the folder gives licences, authors and tags; index_file keeps the index outside a shared folder), add / remove (the game's sound_library.toml; a folder with no index is indexed first), shared (use this machine's CUBIQ_SOUND_LIBRARY folders), builtin (the engine's built-in recordings), install (download the Cubiq sound library, about 11,000 real CC0 / CC-BY recordings, ~640 MB, into this machine's ~/.voxel/sounds; every game then reaches it as the installed library, and sound_design makes sounds from words with it; again to update), installed (use it in this game or not). With no arguments: the libraries, recordings per licence and problems; start with install when a game has no library.",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn sound_library(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<LibraryChange>,
    ) -> Result<Json<LibraryStatus>, ToolError> {
        self.run(ct, std::time::Duration::from_secs(3600), move |s, _, _| s.sound_library(&a))
            .await
    }

    #[tool(
        description = "The Hum source of a project sound (made with sound_write, sound_design or music_compose), to read or change and send back with sound_write. Null for imported or recorded sounds.",
        annotations(read_only_hint = true)
    )]
    async fn sound_source(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SoundSourceArgs>,
    ) -> Result<Json<SoundSource>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let source = s.sound_source(&a.name)?;
            if source.is_none() && !s.sound_exists(&a.name) {
                return Err(ApiError::new(voxel_api::ErrorCode::NotFound, format!("there is no sound '{}'", a.name)).with_field("name"));
            }
            let note = if source.is_some() {
                "change it and save with sound_write (overwrite: true)".to_string()
            } else {
                "no source: imported, recorded or built-in; hear it with sound_listen".to_string()
            };
            Ok(SoundSource {
                name: a.name.clone(),
                source,
                note,
            })
        })
        .await
    }
}
