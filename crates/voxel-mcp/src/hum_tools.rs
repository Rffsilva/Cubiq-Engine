//! Hum, the engine's sound language, over MCP: write sounds and music as
//! text, and hear any sound as words and numbers.
//!
//! - `sound_language`: the reference and the built-in voices.
//! - `sound_write`: render a Hum source, save it as a project sound, and
//!   say how it sounds (verdict, scores, problems with fixes, timeline).
//! - `sound_listen`: hear a project or built-in sound (or a source, not
//!   saved): the same report.
//! - `sound_source`: the Hum source of a project sound.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::sounds::SoundInfo;
use voxel_api::{ApiError, ApiResult, Session};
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
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundWritten {
    pub sound: SoundInfo,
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

fn written(s: &Session, a: &SoundWriteArgs) -> ApiResult<SoundWritten> {
    let (sound, song, r, heard) = s.sound_write_hum(&a.name, &a.source, a.overwrite)?;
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
    if let Some(src) = src {
        let (_, r, heard) = s.sound_hum_render(&src)?;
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
    let l = listen::listen(&mono, &hints);
    let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x, *x]).collect();
    let (_, files) = keep(s, &format!("listen-{label}"), &stereo, Vec::new())?;
    Ok(SoundHeard {
        verdict: l.verdict.clone(),
        listening: l,
        score: None,
        files,
    })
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
        description = "Write a sound effect or a piece of music in Hum (see sound_language), render it and save it as a project sound (assets/sounds/<name>.wav, with the source in <name>.hum). Because you cannot hear, the answer says how it sounds: a verdict (good or bad, what it is like, the biggest problem and the fix), scores out of 10, problems (clipping, clicks, loop seams, muddy, harsh, clashing notes by bar and part, off-key notes, parts covering each other, buried melody, repetitive...), the notes and chords heard per beat, key, tempo, loudness and mood. Change the lines it points at and write again until the verdict is good. Mistakes in the source come back all together with their line numbers.",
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
