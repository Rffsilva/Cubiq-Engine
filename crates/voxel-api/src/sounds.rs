//! Sounds: the engine's built-in sounds (recordings per surface, or made
//! from numbers, crate voxel-audio) and the project's own, `assets/sounds/<name>.wav`
//! (stored mono, 48 kHz, 16-bit). Games play them by name. A project sound
//! with a built-in's name (`step`, or `step_grass` for one surface) plays
//! instead of it, and `step_1`, `step_2`... are more takes, played in turn.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::Serialize;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Names of the built-in sounds.
pub const BUILTIN_NAMES: [&str; 12] = [
    "step", "land", "jump", "dig", "build", "break", "impact", "coin", "beep", "goal", "hurt", "whoosh",
];

/// Most takes of one sound: `name`, `name_1` to `name_9`.
const MAX_TAKES: usize = 9;

/// Most sounds a project may hold.
pub const MAX_SOUNDS: usize = 500;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SoundInfo {
    pub name: String,
    /// What it is (built-in sounds) or "project sound".
    pub description: String,
    pub builtin: bool,
    /// Built-in sounds change with the material they come from.
    pub uses_material: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
}

impl Session {
    fn sounds_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("sounds"))
    }

    /// Built-in sounds, then the project's.
    pub fn sound_list(&self) -> ApiResult<Vec<SoundInfo>> {
        let material = |n: &str| !["coin", "beep", "goal", "hurt", "whoosh"].contains(&n);
        let mut out: Vec<SoundInfo> = voxel_audio::SOUNDS
            .iter()
            .map(|(n, d)| SoundInfo {
                name: n.to_string(),
                description: d.to_string(),
                builtin: true,
                uses_material: material(n),
                seconds: None,
            })
            .collect();
        let mut own = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.sounds_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".wav")) else {
                    continue;
                };
                if voxel_project::validate_name("sound", name).is_err() {
                    continue;
                }
                if let Some(b) = out.iter_mut().find(|b| b.name == name) {
                    b.description.push_str(" (this project's own recording)");
                    continue;
                }
                let seconds = hound::WavReader::open(&p)
                    .ok()
                    .map(|r| r.duration() as f32 / r.spec().sample_rate as f32);
                own.push(SoundInfo {
                    name: name.to_string(),
                    description: "project sound".into(),
                    builtin: false,
                    uses_material: false,
                    seconds,
                });
            }
        }
        own.sort_by(|a, b| a.name.cmp(&b.name));
        out.extend(own);
        Ok(out)
    }

    /// Is there a sound of this name (built-in or the project's)?
    pub fn sound_exists(&self, name: &str) -> bool {
        voxel_audio::synth::is_builtin(name)
            || (voxel_project::validate_name("sound", name).is_ok()
                && self.sounds_dir().is_ok_and(|d| d.join(format!("{name}.wav")).is_file()))
    }

    /// The project's takes of a sound: `<name>_<surface>` if it has that,
    /// else `<name>`, each with its `_1` to `_9`. Empty: the project has
    /// none (the built-in sound then plays).
    pub fn sound_takes(&self, name: &str, surface: &str) -> Vec<Arc<[f32]>> {
        for base in [format!("{name}_{surface}"), name.to_string()] {
            let Ok(first) = self.sound_samples(&base) else {
                continue;
            };
            let more = (1..=MAX_TAKES).map_while(|i| self.sound_samples(&format!("{base}_{i}")).ok());
            return std::iter::once(first).chain(more).collect();
        }
        Vec::new()
    }

    /// A project sound's samples (mono, 48 kHz).
    pub fn sound_samples(&self, name: &str) -> ApiResult<Arc<[f32]>> {
        voxel_project::validate_name("sound", name)?;
        let p = self.sounds_dir()?.join(format!("{name}.wav"));
        let bytes = std::fs::read(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                ApiError::new(ErrorCode::NotFound, format!("there is no sound '{name}'")).with_hint("sound_list shows the sounds")
            }
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })?;
        voxel_audio::decode_wav(&bytes)
            .map(Into::into)
            .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))
    }

    /// Bring a WAV or Ogg Vorbis file into the project as a sound (channels are mixed
    /// to mono and it is resampled to 48 kHz).
    pub fn sound_import(&self, name: &str, path: &str, overwrite: bool) -> ApiResult<SoundInfo> {
        self.writable_root()?;
        voxel_project::validate_name("sound", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let file = self.import_path(path)?;
        let bytes = std::fs::read(&file).map_err(|e| ApiError::new(ErrorCode::Io, format!("{path}: {e}")))?;
        let mono = voxel_audio::decode_audio(&bytes).map_err(|e| ApiError::invalid("path", e))?;
        self.sound_save_samples(name, &mono, overwrite)
    }

    /// Save samples (mono, 48 kHz, -1..1) as a project sound.
    pub fn sound_save_samples(&self, name: &str, mono: &[f32], overwrite: bool) -> ApiResult<SoundInfo> {
        self.writable_root()?;
        voxel_project::validate_name("sound", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let dir = self.sounds_dir()?;
        let dest = dir.join(format!("{name}.wav"));
        if dest.exists() && !overwrite {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("a sound '{name}' exists")).with_hint("pass overwrite: true"));
        }
        if !dest.exists() && self.sound_list()?.iter().filter(|s| !s.builtin).count() >= MAX_SOUNDS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SOUNDS} sounds"),
            ));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        let bytes = wav_bytes(mono).map_err(|e| ApiError::new(ErrorCode::Internal, e))?;
        voxel_project::fsutil::atomic_write(&dest, &bytes).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        // A Hum source no longer describes these samples.
        let _ = std::fs::remove_file(dir.join(format!("{name}.hum")));
        Ok(SoundInfo {
            name: name.to_string(),
            description: "project sound".into(),
            builtin: false,
            uses_material: false,
            seconds: Some(mono.len() as f32 / voxel_audio::RATE as f32),
        })
    }

    /// Read, render and judge a Hum source (the engine's sound language)
    /// without saving it. Mistakes come back together, each with its line.
    pub fn sound_hum_render(
        &self,
        source: &str,
    ) -> ApiResult<(voxel_audio::hum::Song, voxel_audio::hum::Rendered, voxel_audio::hum::Heard)> {
        // Written by hand a source is small; a recording written as Hum
        // (sound_match) carries its noise shape and runs to a few hundred KB.
        if source.len() > 4 * 1024 * 1024 {
            return Err(ApiError::new(ErrorCode::LimitExceeded, "a Hum source is at most 4 MB").with_field("source"));
        }
        voxel_audio::hum::hear(source).map_err(|errs| {
            let list: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
            ApiError::invalid("source", list.join("\n"))
                .with_hint("sound_language shows the language; fix every line listed and send it again")
        })
    }

    /// Render a Hum source and save it as a project sound: the WAV that
    /// games play, and the source next to it (`assets/sounds/<name>.hum`).
    pub fn sound_write_hum(
        &self,
        name: &str,
        source: &str,
        overwrite: bool,
    ) -> ApiResult<(
        SoundInfo,
        voxel_audio::hum::Song,
        voxel_audio::hum::Rendered,
        voxel_audio::hum::Heard,
    )> {
        let (song, r, heard) = self.sound_hum_render(source)?;
        let info = self.sound_save_samples(name, &r.samples, overwrite)?;
        let p = self.sounds_dir()?.join(format!("{name}.hum"));
        voxel_project::fsutil::atomic_write(&p, source.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok((info, song, r, heard))
    }

    /// The Hum source a project sound was made from, if it has one.
    pub fn sound_source(&self, name: &str) -> ApiResult<Option<String>> {
        voxel_project::validate_name("sound", name)?;
        let p = self.sounds_dir()?.join(format!("{name}.hum"));
        match std::fs::read_to_string(&p) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
        }
    }

    pub fn sound_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("sound", name)?;
        let _ = std::fs::remove_file(self.sounds_dir()?.join(format!("{name}.hum")));
        let p = self.sounds_dir()?.join(format!("{name}.wav"));
        std::fs::remove_file(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ApiError::new(ErrorCode::NotFound, format!("there is no project sound '{name}'")),
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })
    }
}

/// Samples (mono, 48 kHz, -1..1) as the 16-bit WAV file project sounds are.
pub fn wav_bytes(mono: &[f32]) -> Result<Vec<u8>, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: voxel_audio::RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::new(&mut buf, spec).map_err(|e| e.to_string())?;
        for s in mono {
            w.write_sample(to_i16(*s)).map_err(|e| e.to_string())?;
        }
        w.finalize().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0) as i16
}

/// Render a Hum source to samples (mono, 48 kHz), without judging it.
pub fn render_hum(source: &str) -> Result<Vec<f32>, String> {
    let song = voxel_audio::hum::parse(source).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))?;
    let r = voxel_audio::hum::render(&song).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))?;
    Ok(r.samples)
}

/// Whether a sound's WAV file is just what its Hum source renders (to one
/// step of 16 bits), so a package can ship the small source alone and the
/// game render it on its first start.
pub fn wav_is_rendered_hum(source: &str, wav: &[u8]) -> bool {
    let Ok(mono) = render_hum(source) else {
        return false;
    };
    let Ok(r) = hound::WavReader::new(std::io::Cursor::new(wav)) else {
        return false;
    };
    let spec = r.spec();
    if spec.channels != 1
        || spec.sample_rate != voxel_audio::RATE
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
    {
        return false;
    }
    let saved: Result<Vec<i16>, _> = r.into_samples::<i16>().collect();
    let Ok(saved) = saved else { return false };
    saved.len() == mono.len() && saved.iter().zip(&mono).all(|(a, b)| (*a as i32 - to_i16(*b) as i32).abs() <= 1)
}

/// Render every sound of the project at `root` that has a Hum source but
/// no WAV (a packaged game ships only the sources). Returns how many were
/// made and a line for each that failed.
pub fn render_missing_hum_sounds(root: &std::path::Path) -> (usize, Vec<String>) {
    let dir = root.join("assets").join("sounds");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return (0, Vec::new());
    };
    let mut todo: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "hum") && !p.with_extension("wav").exists())
        .collect();
    todo.sort();
    let (mut made, mut problems) = (0, Vec::new());
    for p in todo {
        let r = std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|src| render_hum(&src))
            .and_then(|mono| wav_bytes(&mono))
            .and_then(|bytes| voxel_project::fsutil::atomic_write(&p.with_extension("wav"), &bytes).map_err(|e| e.to_string()));
        match r {
            Ok(()) => made += 1,
            Err(e) => problems.push(format!("{}: {e}", p.display())),
        }
    }
    (made, problems)
}
