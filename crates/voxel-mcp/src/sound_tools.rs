//! Sound over MCP: list and import sounds, and check sound without ears:
//! every tool returns numbers (loudness per side, brightness, echo) and a
//! picture (waveform and spectrogram), and saves a WAV a person can play.

use std::sync::Arc;

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::Image;
use voxel_api::session::sounds::SoundInfo;
use voxel_api::{ApiError, ApiResult, Session};
use voxel_audio::analysis::{Stats, analyse, picture};
use voxel_audio::{Cue, Env, Listener, Play, RATE, Surface, acoustics};
use voxel_sim::VoxelWorld;

use crate::render_tools::{image_result, rel, save};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundList {
    pub sounds: Vec<SoundInfo>,
    /// Surfaces built-in sounds can take (materials map to these by name).
    pub surfaces: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundImport {
    /// Sound name (a-z, 0-9, '-', '_'); scripts play it by this name.
    pub name: String,
    /// A .wav or .ogg file: relative to the project (e.g. "assets/import/door.ogg")
    /// or absolute inside the projects folder. At most 300 seconds.
    pub path: String,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundPreview {
    pub name: String,
    /// A material name ("rock", "bark") or surface ("wood", "metal") for
    /// built-in sounds. Default stone.
    #[serde(default)]
    pub material: Option<String>,
    /// Built-in sounds vary a little each time; pick one (0-3).
    #[serde(default)]
    pub variant: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Heard {
    /// The WAV, relative to the project (stereo, 48 kHz).
    pub wav: String,
    /// The picture: waveforms (left blue, right orange) above a
    /// spectrogram (time across, pitch up, brighter = louder).
    pub picture: String,
    pub stats: Stats,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProbeArgs {
    /// Where the ears are, metres.
    pub position: [f64; 3],
    /// Sound sources to check: how muffled each is from the position.
    #[serde(default)]
    pub sources: Vec<[f64; 3]>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Probe {
    pub env: Env,
    /// The space in words: "mostly enclosed, surfaces about 4 m away".
    pub description: String,
    /// Echo level 0..1 and how long it rings (feedback 0.55..0.95).
    pub echo_level: f32,
    pub echo_feedback: f32,
    pub sources: Vec<SourceCheck>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SourceCheck {
    pub position: [f64; 3],
    pub distance_m: f64,
    /// 0 = clear line, near 1 = behind thick walls (quieter and muffled).
    pub occlusion: f32,
    /// Level at the ears for a volume-1 sound, decibels (0 = as loud as
    /// at 2 m in the open).
    pub level_db: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneCue {
    pub name: String,
    /// Where it plays; left out = inside the listener's head.
    #[serde(default)]
    pub position: Option<[f64; 3]>,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub material: Option<String>,
    /// Seconds from the start.
    #[serde(default)]
    pub at_s: f64,
}

fn one() -> f32 {
    1.0
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneArgs {
    /// Where the ears are, metres.
    pub listener: [f64; 3],
    /// A point the listener faces (sets left and right).
    pub look_at: [f64; 3],
    pub cues: Vec<SceneCue>,
    /// Length, seconds (at most 20).
    #[serde(default = "two")]
    pub seconds: f64,
}

fn two() -> f64 {
    2.0
}

pub(crate) fn surface(s: Option<&str>) -> Surface {
    s.map(|m| Surface::parse(m).unwrap_or_else(|| Surface::of_material(m)))
        .unwrap_or_default()
}

pub(crate) fn samples(s: &Session, name: &str, surf: Surface, variant: u32) -> ApiResult<Arc<[f32]>> {
    let takes = s.sound_takes(name, surf.name());
    if !takes.is_empty() {
        return Ok(takes[variant as usize % takes.len()].clone());
    }
    if let Some(v) = voxel_audio::builtin(name, surf, variant) {
        return Ok(v);
    }
    s.sound_samples(name)
}

/// Save audio as a WAV and a picture; the picture is returned too.
pub(crate) fn keep(s: &Session, label: &str, stereo: &[f32], notes: Vec<String>) -> ApiResult<(Image, Heard)> {
    let root = s.project_root()?;
    let dir = s.output_dir("renders")?;
    let img = Image {
        width: 640,
        height: 320,
        rgba: picture(stereo, RATE, 640, 320),
    };
    let png = save(&dir, label, &img)?;
    let wav = png.with_extension("wav");
    voxel_audio::write_wav(&wav, stereo, RATE).map_err(|e| ApiError::new(voxel_api::ErrorCode::Io, e))?;
    Ok((
        img,
        Heard {
            wav: rel(&root, &wav),
            picture: rel(&root, &png),
            stats: analyse(stereo, RATE),
            notes,
        },
    ))
}

/// Solid test for acoustics against the open world.
fn world_solid(s: &Session) -> ApiResult<impl FnMut(DVec3) -> bool> {
    let mut w = s.sim_world()?;
    let vs = w.voxel_size();
    Ok(move |p: DVec3| w.solid((p / vs).floor().as_ivec3()))
}

fn finite(field: &str, p: [f64; 3]) -> ApiResult<DVec3> {
    let v = DVec3::from_array(p);
    if v.is_finite() {
        Ok(v)
    } else {
        Err(ApiError::invalid(field, "must be finite"))
    }
}

#[tool_router(router = sound_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Sounds games can play: built-in ones (step, land, jump, dig, build, break, impact, coin, beep, goal, hurt, whoosh; most change with the material they come from) and the project's own (assets/sounds/<name>.wav). Scripts play them with game.sound(name, pos, volume, material).",
        annotations(read_only_hint = true)
    )]
    async fn sound_list(&self, ct: CancellationToken) -> Result<Json<SoundList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(SoundList {
                sounds: s.sound_list()?,
                surfaces: Surface::ALL.iter().map(|k| k.name().to_string()).collect(),
            })
        })
        .await
    }

    #[tool(
        description = "Bring a WAV or Ogg Vorbis (.ogg, as most free sound packs use) file into the project as a sound (mixed to mono, 48 kHz, at most 300 s; an Ogg file is kept as Ogg, several times smaller). Then scripts play it by name and it travels to every player.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn sound_import(&self, ct: CancellationToken, Parameters(a): Parameters<SoundImport>) -> Result<Json<SoundInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.sound_import(&a.name, &a.path, a.overwrite))
            .await
    }

    #[tool(
        description = "Delete a project sound (built-in sounds cannot be deleted). Example: {\"name\": \"bell\"}.",
        annotations(destructive_hint = true)
    )]
    async fn sound_delete(&self, ct: CancellationToken, Parameters(a): Parameters<SoundName>) -> Result<Json<SoundDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.sound_delete(&a.name)?;
            Ok(SoundDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Make one sound and look at it: length, loudness, brightness (centroid Hz) and a waveform + spectrogram picture; also saved as a WAV for a person to play. Use it to compare materials (a step on wood vs metal) or check an imported sound.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Heard>()
    )]
    async fn sound_preview(&self, ct: CancellationToken, Parameters(a): Parameters<SoundPreview>) -> Result<CallToolResult, ToolError> {
        let Json((img, data)) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                let surf = surface(a.material.as_deref());
                let mono = samples(s, &a.name, surf, a.variant)?;
                let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x * 0.8, *x * 0.8]).collect();
                let label = format!("sound-{}-{}", a.name, surf.name());
                let note = if voxel_audio::synth::is_builtin(&a.name) {
                    format!("built-in '{}' on {}", a.name, surf.name())
                } else {
                    format!("project sound '{}'", a.name)
                };
                keep(s, &label, &stereo, vec![note])
            })
            .await?;
        image_result(&img, &data)
    }

    #[tool(
        description = "What the voxels do to sound at a place in the open world: how enclosed it is (open field vs cave), how much it echoes, and for each source point how muffled it is by the voxels in between and how loud it arrives. Check a cave sounds like a cave, or that a wall really hides a sound.",
        annotations(read_only_hint = true)
    )]
    async fn audio_probe(&self, ct: CancellationToken, Parameters(a): Parameters<ProbeArgs>) -> Result<Json<Probe>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            if a.sources.len() > 64 {
                return Err(ApiError::invalid("sources", "at most 64 sources"));
            }
            let at = finite("position", a.position)?;
            let mut solid = world_solid(s)?;
            let env = acoustics::probe(&mut solid, at);
            let mut sources = Vec::new();
            for (i, p) in a.sources.iter().enumerate() {
                let p = finite(&format!("sources[{i}]"), *p)?;
                let occ = acoustics::occlusion(&mut solid, at, p);
                let d = p.distance(at);
                let att = (voxel_audio::mixer::REF_DISTANCE / d.max(voxel_audio::mixer::REF_DISTANCE)) as f32;
                let g = att * (1.0 - 0.75 * occ);
                sources.push(SourceCheck {
                    position: p.to_array(),
                    distance_m: d,
                    occlusion: occ,
                    level_db: if g > 0.0 { 20.0 * g.log10() } else { -120.0 },
                });
            }
            Ok(Probe {
                description: env.describe(),
                echo_level: env.wet(),
                echo_feedback: env.feedback(),
                env,
                sources,
            })
        })
        .await
    }

    #[tool(
        description = "Hear a moment of a game without playing it: sounds at places and times, mixed for a listener in the open world with distance, left/right, walls muffling and the echo of the place. Returns loudness per side (balance -1 left .. 1 right), brightness, echo tail and a picture, and saves a WAV. Use it to test that a sound is heard where it should be.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Heard>()
    )]
    async fn audio_scene(&self, ct: CancellationToken, Parameters(a): Parameters<SceneArgs>) -> Result<CallToolResult, ToolError> {
        let Json((img, data)) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                if !(0.1..=20.0).contains(&a.seconds) {
                    return Err(ApiError::invalid("seconds", "0.1 to 20 seconds"));
                }
                if a.cues.is_empty() || a.cues.len() > 64 {
                    return Err(ApiError::invalid("cues", "1 to 64 cues"));
                }
                let ear = finite("listener", a.listener)?;
                let look = finite("look_at", a.look_at)?;
                let mut solid = world_solid(s)?;
                let env = acoustics::probe(&mut solid, ear);
                let mut cues = Vec::new();
                let mut notes = vec![format!("listener in {}", env.describe())];
                for (i, c) in a.cues.iter().enumerate() {
                    let pos = c.position.map(|p| finite(&format!("cues[{i}].position"), p)).transpose()?;
                    let surf = surface(c.material.as_deref());
                    let smp = samples(s, &c.name, surf, i as u32).map_err(|e| e.with_field(format!("cues[{i}].name")))?;
                    let occ = pos.map_or(0.0, |p| acoustics::occlusion(&mut solid, ear, p));
                    if let Some(p) = pos {
                        notes.push(format!(
                            "{} at {:.1} s: {:.1} m away, occlusion {:.2}",
                            c.name,
                            c.at_s,
                            p.distance(ear),
                            occ
                        ));
                    }
                    cues.push(Cue {
                        play: Play {
                            samples: smp,
                            pos,
                            volume: c.volume.clamp(0.0, 4.0),
                            pitch: 1.0,
                        },
                        at: c.at_s.max(0.0),
                        occlusion: occ,
                    });
                }
                let out = voxel_audio::render_scene(Listener::looking(ear, look - ear), env, &cues, a.seconds);
                keep(s, "scene", &out, notes)
            })
            .await?;
        image_result(&img, &data)
    }
}
