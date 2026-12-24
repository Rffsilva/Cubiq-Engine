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

    /// The project's sounds folder, for reading sounds off the session's
    /// thread ([`takes_in`]).
    pub fn sounds_folder(&self) -> ApiResult<std::path::PathBuf> {
        self.sounds_dir()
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
                let file = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                let ogg = file.ends_with(".ogg");
                let Some(name) = file.strip_suffix(".wav").or_else(|| file.strip_suffix(".ogg")) else {
                    continue;
                };
                // A WAV of the same name is the one that plays.
                if ogg && p.with_extension("wav").is_file() {
                    continue;
                }
                if voxel_project::validate_name("sound", name).is_err() {
                    continue;
                }
                if let Some(b) = out.iter_mut().find(|b| b.name == name) {
                    b.description.push_str(" (this project's own recording)");
                    continue;
                }
                let seconds = if ogg {
                    ogg_seconds(&p)
                } else {
                    hound::WavReader::open(&p)
                        .ok()
                        .map(|r| r.duration() as f32 / r.spec().sample_rate as f32)
                };
                own.push(SoundInfo {
                    name: name.to_string(),
                    description: if ogg { "project sound (Ogg Vorbis)" } else { "project sound" }.into(),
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
            || (voxel_project::validate_name("sound", name).is_ok() && self.sounds_dir().is_ok_and(|d| sound_file(&d, name).is_some()))
    }

    /// The project's takes of a sound: `<name>_<surface>` if it has that,
    /// else `<name>`, each with its `_1` to `_9`. Empty: the project has
    /// none (the built-in sound then plays).
    pub fn sound_takes(&self, name: &str, surface: &str) -> Vec<Arc<[f32]>> {
        match self.sounds_dir() {
            Ok(d) => takes_in(&d, name, surface),
            Err(_) => Vec::new(),
        }
    }

    /// A project sound's samples (mono, 48 kHz).
    pub fn sound_samples(&self, name: &str) -> ApiResult<Arc<[f32]>> {
        samples_in(&self.sounds_dir()?, name)
    }

    /// Bring a WAV or Ogg Vorbis file into the project as a sound (channels are mixed
    /// to mono and it is resampled to 48 kHz).
    pub fn sound_import(&self, name: &str, path: &str, overwrite: bool) -> ApiResult<SoundInfo> {
        self.writable_root()?;
        voxel_project::validate_name("sound", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let file = self.import_path(path)?;
        let bytes = std::fs::read(&file).map_err(|e| ApiError::new(ErrorCode::Io, format!("{path}: {e}")))?;
        let mono = voxel_audio::decode_audio(&bytes).map_err(|e| ApiError::invalid("path", e))?;
        if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("ogg")) {
            // Kept as it is: Ogg Vorbis is several times smaller than the
            // same sound as WAV, and games read it just as well.
            return self.sound_save_ogg(name, &bytes, mono.len(), overwrite);
        }
        self.sound_save_samples(name, &mono, overwrite)
    }

    fn sound_save_ogg(&self, name: &str, bytes: &[u8], samples: usize, overwrite: bool) -> ApiResult<SoundInfo> {
        let dir = self.sounds_dir()?;
        let dest = dir.join(format!("{name}.ogg"));
        let had = sound_file(&dir, name).is_some();
        if had && !overwrite {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("a sound '{name}' exists")).with_hint("pass overwrite: true"));
        }
        if !had && self.sound_list()?.iter().filter(|s| !s.builtin).count() >= MAX_SOUNDS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SOUNDS} sounds"),
            ));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&dest, bytes).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        let _ = std::fs::remove_file(dir.join(format!("{name}.wav")));
        let _ = std::fs::remove_file(dir.join(format!("{name}.hum")));
        Ok(SoundInfo {
            name: name.to_string(),
            description: "project sound (Ogg Vorbis)".into(),
            builtin: false,
            uses_material: false,
            seconds: Some(samples as f32 / voxel_audio::RATE as f32),
        })
    }

    /// Save samples (mono, 48 kHz, -1..1) as a project sound.
    pub fn sound_save_samples(&self, name: &str, mono: &[f32], overwrite: bool) -> ApiResult<SoundInfo> {
        self.writable_root()?;
        voxel_project::validate_name("sound", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let dir = self.sounds_dir()?;
        let dest = dir.join(format!("{name}.wav"));
        if sound_file(&dir, name).is_some() && !overwrite {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("a sound '{name}' exists")).with_hint("pass overwrite: true"));
        }
        if sound_file(&dir, name).is_none() && self.sound_list()?.iter().filter(|s| !s.builtin).count() >= MAX_SOUNDS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SOUNDS} sounds"),
            ));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        let bytes = wav_bytes(mono).map_err(|e| ApiError::new(ErrorCode::Internal, e))?;
        voxel_project::fsutil::atomic_write(&dest, &bytes).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        // A Hum source (or an older Ogg) no longer describes these samples.
        let _ = std::fs::remove_file(dir.join(format!("{name}.hum")));
        let _ = std::fs::remove_file(dir.join(format!("{name}.ogg")));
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
        voxel_audio::hum::hear_with(source, &self.sound_shelf()).map_err(|errs| {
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
        self.takes_licences_ok(&r.takes)?;
        let info = self.sound_save_samples(name, &r.samples, overwrite)?;
        let p = self.sounds_dir()?.join(format!("{name}.hum"));
        voxel_project::fsutil::atomic_write(&p, source.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        self.takes_credit(name, &r.takes)?;
        Ok((info, song, r, heard))
    }

    /// [`Session::sound_write_hum`] plus more takes of the same sound for
    /// variety: `<name>_1` to `<name>_{n-1}`, each the source with
    /// another `seed` (other recordings of each take's pool, other small
    /// variations), played in turn by the game. Returns the first's
    /// results and the names written.
    #[allow(clippy::type_complexity)]
    pub fn sound_write_hum_variants(
        &self,
        name: &str,
        source: &str,
        overwrite: bool,
        variants: u32,
    ) -> ApiResult<(
        SoundInfo,
        voxel_audio::hum::Song,
        voxel_audio::hum::Rendered,
        voxel_audio::hum::Heard,
        Vec<String>,
    )> {
        if !(1..=MAX_TAKES as u32 + 1).contains(&variants) {
            return Err(ApiError::invalid("variants", format!("1 to {}", MAX_TAKES + 1)));
        }
        let (info, song, r, heard) = self.sound_write_hum(name, source, overwrite)?;
        let mut names = vec![name.to_string()];
        for k in 1..variants {
            let n = format!("{name}_{k}");
            let src = with_seed(source, song.seed + k);
            self.sound_write_hum(&n, &src, overwrite)?;
            names.push(n);
        }
        Ok((info, song, r, heard, names))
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
        let dir = self.sounds_dir()?;
        let _ = std::fs::remove_file(dir.join(format!("{name}.hum")));
        let p = sound_file(&dir, name).unwrap_or_else(|| dir.join(format!("{name}.wav")));
        if p.extension().is_some_and(|e| e == "wav") {
            let _ = std::fs::remove_file(dir.join(format!("{name}.ogg")));
        }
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

/// The source with its `seed` line set to `seed` (added at the top when
/// it has none).
pub fn with_seed(source: &str, seed: u32) -> String {
    let mut done = false;
    let mut out: Vec<String> = source
        .lines()
        .map(|l| {
            if !done && l.trim_start().starts_with("seed ") && !l.starts_with(char::is_whitespace) {
                done = true;
                format!("seed {seed}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !done {
        out.insert(0, format!("seed {seed}"));
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Render a Hum source to samples (mono, 48 kHz), without judging it.
/// Takes are not found here (no library): such a source fails.
pub fn render_hum(source: &str) -> Result<Vec<f32>, String> {
    render_hum_with(source, &voxel_audio::hum::takes::NoTakes)
}

/// [`render_hum`] with takes found by `loader`.
pub fn render_hum_with(source: &str, loader: &dyn voxel_audio::hum::takes::TakeLoader) -> Result<Vec<f32>, String> {
    let song = voxel_audio::hum::parse(source).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))?;
    let r = voxel_audio::hum::render_with(&song, loader).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))?;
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
    // Takes from the game's own sounds and libraries are found.
    let shelf = super::sound_takes::shelf_for(Some(root));
    for p in todo {
        let r = std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|src| render_hum_with(&src, &shelf))
            .and_then(|mono| wav_bytes(&mono))
            .and_then(|bytes| voxel_project::fsutil::atomic_write(&p.with_extension("wav"), &bytes).map_err(|e| e.to_string()));
        match r {
            Ok(()) => made += 1,
            Err(e) => problems.push(format!("{}: {e}", p.display())),
        }
    }
    (made, problems)
}

/// A sound's file in `dir`: `<name>.wav`, else `<name>.ogg` (a game's own
/// long music can stay Ogg Vorbis, several times smaller).
pub fn sound_file(dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    ["wav", "ogg"].iter().map(|e| dir.join(format!("{name}.{e}"))).find(|p| p.is_file())
}

/// [`Session::sound_takes`] for a sounds folder: callable on any thread
/// (the window reads long music off its drawing thread).
pub fn takes_in(dir: &std::path::Path, name: &str, surface: &str) -> Vec<Arc<[f32]>> {
    for base in [format!("{name}_{surface}"), name.to_string()] {
        let Ok(first) = samples_in(dir, &base) else {
            continue;
        };
        let more = (1..=MAX_TAKES).map_while(|i| samples_in(dir, &format!("{base}_{i}")).ok());
        return std::iter::once(first).chain(more).collect();
    }
    Vec::new()
}

/// [`Session::sound_samples`] for a sounds folder.
pub fn samples_in(dir: &std::path::Path, name: &str) -> ApiResult<Arc<[f32]>> {
    voxel_project::validate_name("sound", name)?;
    let Some(p) = sound_file(dir, name) else {
        return Err(ApiError::new(ErrorCode::NotFound, format!("there is no sound '{name}'")).with_hint("sound_list shows the sounds"));
    };
    let bytes = std::fs::read(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
    let decoded = if p.extension().is_some_and(|e| e == "ogg") {
        voxel_audio::decode_ogg(&bytes)
    } else {
        voxel_audio::decode_wav(&bytes)
    };
    decoded
        .map(Into::into)
        .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))
}

/// Bytes of a sound's files (the plain take and `<name>_<surface>`), to
/// tell a short sound (read at once) from long music (read off the
/// drawing thread).
pub fn sound_size(dir: &std::path::Path, name: &str, surface: &str) -> u64 {
    [format!("{name}_{surface}"), name.to_string()]
        .iter()
        .filter_map(|b| sound_file(dir, b))
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .max()
        .unwrap_or(0)
}

/// An Ogg Vorbis file's length, from its last page's sample count.
fn ogg_seconds(p: &std::path::Path) -> Option<f32> {
    let bytes = std::fs::read(p).ok()?;
    let r = lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(&bytes)).ok()?;
    let rate = r.ident_hdr.audio_sample_rate.max(1);
    // The granule position of the last page ("OggS" at its start) counts
    // the samples up to its end.
    let at = bytes.windows(4).rposition(|w| w == b"OggS")?;
    let g = u64::from_le_bytes(bytes.get(at + 6..at + 14)?.try_into().ok()?);
    Some(g as f32 / rate as f32)
}
