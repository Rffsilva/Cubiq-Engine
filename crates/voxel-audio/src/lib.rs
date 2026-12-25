//! Voxel-aware sound.
//!
//! - [`builtin`]: the built-in sounds: real recordings ([`recorded`], CC0)
//!   per surface and in several takes, and for the rest sounds made from
//!   numbers ([`synth`]).
//! - [`mixer`]: plays sounds at places in the world for a listener, with
//!   distance, left/right, muffling behind walls and echo.
//! - [`acoustics`]: what the voxels do to sound, from rays through the
//!   world (walls muffle, caves echo).
//! - [`analysis`]: numbers and pictures of sound, for tests and agents.
//! - [`Output`]: the speakers (macOS; elsewhere sound stays silent).
//! - Project sounds are WAV files ([`decode_wav`], [`write_wav`]).

pub mod acoustics;
pub mod analysis;
pub mod check;
pub mod foley;
pub mod hum;
pub mod library;
pub mod mixer;
pub mod music;
pub mod recorded;
pub mod sfx;
pub mod synth;

use std::sync::{Arc, Mutex};

use glam::DVec3;

pub use acoustics::Env;
pub use mixer::{Listener, Mixer, Play, VoiceId};
pub use synth::{SOUNDS, Surface, synth};

/// A built-in sound on a surface: one of its recorded takes (`variant`
/// picks it), or the synthesized sound where there is no recording.
/// None: no built-in sound has this name.
pub fn builtin(name: &str, surface: Surface, variant: u32) -> Option<Arc<[f32]>> {
    recorded::recorded(name, surface, variant).or_else(|| synth(name, surface, variant).map(Into::into))
}

/// Samples per second of all sounds.
pub const RATE: u32 = 48000;
/// Longest project sound from a file, seconds: enough for a piece of
/// music that loops. Every second is 48,000 samples in memory and travels
/// to the players, so effects should stay short.
pub const MAX_SOUND_S: f32 = 300.0;

/// A WAV file as mono samples at [`RATE`] (channels mixed, resampled).
pub fn decode_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let (mono, rate) = wav_native(bytes)?;
    Ok(resample(&mono, rate, RATE))
}

fn wav_native(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    let mut r = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a WAV file: {e}"))?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    if spec.sample_rate < 4000 || spec.sample_rate > 192_000 {
        return Err(format!("sample rate {} is not supported", spec.sample_rate));
    }
    let frames = r.duration() as f32 / spec.sample_rate as f32;
    if frames > MAX_SOUND_S {
        return Err(format!("sounds are at most {MAX_SOUND_S} seconds (this one is {frames:.1})"));
    }
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>().map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let k = 1.0 / (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * k))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    let mono: Vec<f32> = raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
    Ok((mono, spec.sample_rate))
}

/// An Ogg Vorbis file (the format most free sound packs use) as mono
/// samples at [`RATE`].
pub fn decode_ogg(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let (mono, rate) = ogg_native(bytes)?;
    Ok(resample(&mono, rate, RATE))
}

fn ogg_native(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    let mut r =
        lewton::inside_ogg::OggStreamReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not an Ogg Vorbis file: {e}"))?;
    let rate = r.ident_hdr.audio_sample_rate;
    let ch = r.ident_hdr.audio_channels.max(1) as usize;
    if !(4000..=192_000).contains(&rate) {
        return Err(format!("sample rate {rate} is not supported"));
    }
    let limit = (MAX_SOUND_S * rate as f32) as usize;
    let mut mono: Vec<f32> = Vec::new();
    while let Some(packet) = r.read_dec_packet_itl().map_err(|e| format!("damaged Ogg Vorbis file: {e}"))? {
        for frame in packet.chunks(ch) {
            mono.push(frame.iter().map(|&v| v as f32 / 32768.0).sum::<f32>() / ch as f32);
        }
        if mono.len() > limit {
            return Err(format!("sounds are at most {MAX_SOUND_S} seconds (this one is longer)"));
        }
    }
    if mono.is_empty() {
        return Err("the Ogg file holds no sound".into());
    }
    Ok((mono, rate))
}

/// A FLAC file (lossless; many free sound libraries ship it) as mono
/// samples at [`RATE`].
pub fn decode_flac(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let (mono, rate) = flac_native(bytes)?;
    Ok(resample(&mono, rate, RATE))
}

fn flac_native(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    let mut r = claxon::FlacReader::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a FLAC file: {e}"))?;
    let info = r.streaminfo();
    let rate = info.sample_rate;
    let ch = info.channels.max(1) as usize;
    if !(4000..=192_000).contains(&rate) {
        return Err(format!("sample rate {rate} is not supported"));
    }
    let k = 1.0 / (1i64 << (info.bits_per_sample.clamp(1, 32) - 1)) as f32;
    let limit = (MAX_SOUND_S * rate as f32) as usize * ch;
    let mut raw: Vec<f32> = Vec::new();
    for s in r.samples() {
        raw.push(s.map_err(|e| format!("damaged FLAC file: {e}"))? as f32 * k);
        if raw.len() > limit {
            return Err(format!("sounds are at most {MAX_SOUND_S} seconds (this one is longer)"));
        }
    }
    if raw.is_empty() {
        return Err("the FLAC file holds no sound".into());
    }
    let mono: Vec<f32> = raw.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
    Ok((mono, rate))
}

/// A WAV, Ogg Vorbis or FLAC file (told apart by its first bytes) as
/// mono samples at [`RATE`].
pub fn decode_audio(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let (mono, rate) = decode_native(bytes)?;
    Ok(resample(&mono, rate, RATE))
}

/// A WAV, Ogg Vorbis or FLAC file as mono samples at its own rate
/// (samples, rate): for measuring, where resampling would only cost time.
pub fn decode_native(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.starts_with(b"OggS") {
        ogg_native(bytes)
    } else if bytes.starts_with(b"RIFF") || bytes.starts_with(b"RIFX") {
        wav_native(bytes)
    } else if bytes.starts_with(b"fLaC") {
        flac_native(bytes)
    } else {
        Err("not a WAV, Ogg Vorbis or FLAC file (MP3 and other formats are not supported: convert to WAV or OGG)".into())
    }
}

/// Linear resampling (good enough for effects).
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    // Band-limited (windowed sinc): straight-line interpolation would
    // fold images of the source above its Nyquist into the output, a
    // faint hiss on every 22 kHz sound.
    let n = (x.len() as u64 * to as u64 / from as u64) as usize;
    let k = from as f64 / to as f64;
    let cut = (to as f64 / from as f64).min(1.0) * 0.95;
    const HALF: f64 = 16.0;
    let reach = (HALF / cut).ceil() as isize;
    // The windowed sinc read from a table: a sine and a cosine for every
    // tap made a minute of music take seconds to bring in.
    const STEPS: f64 = 512.0;
    let table: Vec<f64> = (0..=(HALF * STEPS) as usize + 1)
        .map(|i| {
            let u = i as f64 / STEPS;
            if u >= HALF {
                return 0.0;
            }
            let sinc = if u < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * u).sin() / (std::f64::consts::PI * u)
            };
            sinc * (0.5 + 0.5 * (std::f64::consts::PI * u / HALF).cos())
        })
        .collect();
    let tap = |u: f64| -> f64 {
        let f = u.abs() * STEPS;
        let i = f as usize;
        if i + 1 >= table.len() {
            return 0.0;
        }
        let t = f - i as f64;
        table[i] * (1.0 - t) + table[i + 1] * t
    };
    (0..n)
        .map(|i| {
            let p = i as f64 * k;
            let c = p.floor() as isize;
            let mut acc = 0.0f64;
            let mut wsum = 0.0f64;
            for j in c - reach + 1..=c + reach {
                let u = (p - j as f64) * cut;
                if u.abs() >= HALF {
                    continue;
                }
                let g = tap(u);
                wsum += g;
                if j >= 0 && (j as usize) < x.len() {
                    acc += g * x[j as usize] as f64;
                }
            }
            (acc / wsum.max(1e-9)) as f32
        })
        .collect()
}

/// Write interleaved stereo as a 16-bit WAV file.
pub fn write_wav(path: &std::path::Path, stereo: &[f32], rate: u32) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for s in stereo {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// A sound placed in time, for offline scenes.
#[derive(Clone, Debug)]
pub struct Cue {
    pub play: Play,
    /// Seconds from the start.
    pub at: f64,
    /// 0 clear .. 1 behind thick walls.
    pub occlusion: f32,
}

/// Mix a scene offline: what the listener hears over `seconds`.
pub fn render_scene(listener: Listener, env: Env, cues: &[Cue], seconds: f64) -> Vec<f32> {
    let mut m = Mixer::new(RATE);
    m.volume = 1.0;
    m.listener = listener;
    m.set_env(env);
    let block = 480usize;
    let total = (seconds * RATE as f64) as usize;
    let mut out = vec![0.0f32; total * 2];
    let mut order: Vec<&Cue> = cues.iter().collect();
    order.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut next = 0;
    let mut f = 0;
    while f < total {
        let t = f as f64 / RATE as f64;
        while next < order.len() && order[next].at <= t {
            if let Some(id) = m.play(order[next].play.clone()) {
                m.set_occlusion(id, order[next].occlusion);
            }
            next += 1;
        }
        let n = block.min(total - f);
        m.render(&mut out[f * 2..(f + n) * 2]);
        f += n;
    }
    out
}

/// Sounds on the speakers. Holds the output stream; dropping it stops.
/// An offline output has no speakers: the game moves its mix on with
/// [`Output::pump`] (muted test runs, recordings on silent machines).
pub struct Output {
    pub mixer: Arc<Mutex<Mixer>>,
    /// Samples per second of the mix.
    pub rate: u32,
    /// While recording: the mix as it was heard (stereo, interleaved).
    tap: Arc<Mutex<Option<Vec<f32>>>>,
    /// Frames of the mix an offline output still owes (fractions).
    owed: f64,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    _stream: Option<cpal::Stream>,
}

impl Output {
    /// No speakers: the mix advances only with [`Output::pump`].
    pub fn offline() -> Self {
        Self {
            mixer: Arc::new(Mutex::new(Mixer::new(RATE))),
            rate: RATE,
            tap: Arc::new(Mutex::new(None)),
            owed: 0.0,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            _stream: None,
        }
    }

    /// Speakers or not.
    pub fn is_offline(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            self._stream.is_none()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            true
        }
    }

    /// Offline: mix `seconds` more (into the recording, if one runs).
    pub fn pump(&mut self, seconds: f64) {
        if !self.is_offline() {
            return;
        }
        self.owed += seconds.clamp(0.0, 1.0) * self.rate as f64;
        let n = self.owed.floor() as usize;
        self.owed -= n as f64;
        if n == 0 {
            return;
        }
        let mut buf = vec![0.0f32; n * 2];
        if let Ok(mut m) = self.mixer.lock() {
            m.render(&mut buf);
        }
        if let Ok(mut t) = self.tap.lock()
            && let Some(rec) = t.as_mut()
        {
            rec.extend_from_slice(&buf);
        }
    }

    /// Start keeping what is heard (see [`Output::stop_recording`]).
    pub fn record(&self) {
        if let Ok(mut t) = self.tap.lock() {
            *t = Some(Vec::new());
        }
    }

    /// What was heard since [`Output::record`] or the last call, while the
    /// recording goes on: stereo, interleaved, at [`Output::rate`].
    pub fn drain_recording(&self) -> Vec<f32> {
        self.tap
            .lock()
            .ok()
            .and_then(|mut t| t.as_mut().map(std::mem::take))
            .unwrap_or_default()
    }

    /// What was heard since [`Output::record`]: stereo, interleaved, at
    /// [`Output::rate`].
    pub fn stop_recording(&self) -> Vec<f32> {
        self.tap.lock().ok().and_then(|mut t| t.take()).unwrap_or_default()
    }

    /// Open the default output device. Err on machines without sound
    /// output (Linux builds of the engine are silent).
    pub fn start() -> Result<Self, String> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
            let host = cpal::default_host();
            let device = host.default_output_device().ok_or("no sound output device")?;
            let supported = device.default_output_config().map_err(|e| e.to_string())?;
            if supported.sample_format() != cpal::SampleFormat::F32 {
                return Err(format!("unsupported sample format {}", supported.sample_format()));
            }
            let config: cpal::StreamConfig = supported.config();
            let channels = config.channels.max(1) as usize;
            let rate = config.sample_rate;
            let mixer = Arc::new(Mutex::new(Mixer::new(rate)));
            let m = mixer.clone();
            let tap: Arc<Mutex<Option<Vec<f32>>>> = Arc::new(Mutex::new(None));
            let t = tap.clone();
            let mut buf: Vec<f32> = Vec::new();
            let stream = device
                .build_output_stream(
                    config,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        let frames = data.len() / channels;
                        buf.resize(frames * 2, 0.0);
                        match m.try_lock() {
                            Ok(mut mx) => mx.render(&mut buf),
                            Err(_) => buf.fill(0.0),
                        }
                        if let Ok(mut t) = t.try_lock()
                            && let Some(rec) = t.as_mut()
                        {
                            rec.extend_from_slice(&buf);
                        }
                        for (f, out) in data.chunks_mut(channels).enumerate() {
                            for (c, s) in out.iter_mut().enumerate() {
                                *s = buf[f * 2 + c.min(1)];
                            }
                        }
                    },
                    |e| log::warn!("sound output: {e}"),
                    None,
                )
                .map_err(|e| e.to_string())?;
            stream.play().map_err(|e| e.to_string())?;
            Ok(Self {
                mixer,
                rate,
                tap,
                owed: 0.0,
                _stream: Some(stream),
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Err("sound output is only built for macOS and Windows".into())
        }
    }
}

/// A sound playing at a place (helper for games).
pub fn at(samples: Arc<[f32]>, pos: DVec3, volume: f32) -> Play {
    Play {
        samples,
        pos: Some(pos),
        volume,
        pitch: 1.0,
    }
}

#[cfg(test)]
mod tests {
    /// Dev team issue #144: a tone keeps its loudness through the table
    /// filter, and 40 s of 22 kHz music comes in quickly.
    #[test]
    fn resample_keeps_a_tone_and_is_quick() {
        let from = 22_050u32;
        let tone: Vec<f32> = (0..from as usize * 40)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / from as f32).sin() * 0.5)
            .collect();
        // The quickest of three: the other tests run beside this one, and
        // a busy runner can hold one pass back.
        let mut took = std::time::Duration::MAX;
        let mut out = Vec::new();
        for _ in 0..3 {
            let t = std::time::Instant::now();
            out = resample(&tone, from, RATE);
            took = took.min(t.elapsed());
        }
        assert_eq!(out.len(), RATE as usize * 40);
        let mid = &out[RATE as usize..RATE as usize * 2];
        let rms = (mid.iter().map(|x| x * x).sum::<f32>() / mid.len() as f32).sqrt();
        assert!((rms - 0.5 / 2f32.sqrt()).abs() < 0.01, "{rms}");
        // Each output sample against the tone at its own time.
        let worst = (RATE as usize..RATE as usize + 4800)
            .map(|i| (out[i] - (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 0.01, "{worst}");
        if !cfg!(debug_assertions) {
            assert!(took.as_millis() < 2000, "{took:?}");
        }
    }

    use super::*;

    #[test]
    fn wav_round_trip_and_scene() {
        let d = std::env::temp_dir().join(format!("voxel-audio-{}.wav", std::process::id()));
        let s: Vec<f32> = (0..4800).flat_map(|i| [(i as f32 * 0.1).sin() * 0.5, 0.0]).collect();
        write_wav(&d, &s, RATE).unwrap();
        let back = decode_wav(&std::fs::read(&d).unwrap()).unwrap();
        assert_eq!(back.len(), 4800);
        assert!((back[100] - s[200] * 0.5).abs() < 1e-3, "channels are averaged");
        let _ = std::fs::remove_file(&d);

        let step: Arc<[f32]> = synth("step", Surface::Wood, 0).unwrap().into();
        let cues = vec![
            Cue {
                play: at(step.clone(), DVec3::new(0.0, 0.0, 3.0), 1.0),
                at: 0.1,
                occlusion: 0.0,
            },
            Cue {
                play: at(step, DVec3::new(0.0, 0.0, -3.0), 1.0),
                at: 0.6,
                occlusion: 0.0,
            },
        ];
        let out = render_scene(Listener::looking(DVec3::ZERO, DVec3::X), Env::default(), &cues, 1.0);
        let first = analysis::analyse(&out[..RATE as usize], RATE);
        let second = analysis::analyse(&out[RATE as usize..], RATE);
        assert!(first.balance > 0.3 && second.balance < -0.3, "{first:?} {second:?}");
        assert!((first.onset_s.unwrap() - 0.1).abs() < 0.02);
    }
}
