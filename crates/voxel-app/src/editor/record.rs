//! Recording a game window for demos and tests (`cubiq play --record`):
//! PNG frames at a steady rate, written on their own thread, the sound
//! heard as a WAV, and with ffmpeg installed both put together as an MP4.
//! Also the file names of `--shots` pictures.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use voxel_api::render::Image;

pub struct Recorder {
    dir: PathBuf,
    fps: f64,
    /// Time (seconds, the editor's clock) the next frame is due.
    next: Option<f64>,
    frames: u64,
    /// Of those, the ones that are new pictures and not repeats.
    drawn: u64,
    to_writer: Option<SyncSender<(Image, u32)>>,
    writer: Option<JoinHandle<Result<u64, String>>>,
    /// sound.wav, written as the recording goes (a recording stopped with
    /// Ctrl+C, a time limit or a crash keeps its sound), and its rate.
    wav: Option<(std::fs::File, u32)>,
    /// Stereo frames of sound in it.
    wav_frames: u64,
}

/// The name of the `n`th `--shots` picture: `shot-1.png` beside `base`.
pub fn shot_path(base: Option<&Path>, n: usize) -> PathBuf {
    let base = base.unwrap_or(Path::new("shot.png"));
    let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("shot");
    let ext = base.extension().and_then(|s| s.to_str()).unwrap_or("png");
    base.with_file_name(format!("{stem}-{n}.{ext}"))
}

/// Takes pictures from the queue and writes each, and its repeats, under
/// the numbers they have in the recording.
fn write_frames(queue: &Mutex<(std::sync::mpsc::Receiver<(Image, u32)>, u64)>, out: &Path) -> Result<(), String> {
    loop {
        let (img, copies, first) = {
            let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
            let Ok((img, copies)) = q.0.recv() else { return Ok(()) };
            let first = q.1 + 1;
            q.1 += copies as u64;
            (img, copies as u64, first)
        };
        let name = |n: u64| out.join(format!("frame_{n:05}.png"));
        let p = name(first);
        save_fast(&p, &img).map_err(|e| format!("{}: {e}", p.display()))?;
        for n in first + 1..first + copies {
            std::fs::copy(&p, name(n)).map_err(|e| format!("{}: {e}", name(n).display()))?;
        }
    }
}

/// A PNG written quickly: bigger files than usual, but in time.
fn save_fast(path: &Path, img: &Image) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&img.rgba).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

impl Recorder {
    pub fn start(dir: &Path, fps: f64) -> Result<Self, String> {
        if !(1.0..=60.0).contains(&fps) {
            return Err("--record-fps is 1 to 60".into());
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // Several writers, or a big window's pictures pile up in memory; when
        // even they are late the game waits for them.
        let hands = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6);
        let (tx, rx) = sync_channel::<(Image, u32)>(hands * 3);
        let queue = Arc::new(Mutex::new((rx, 0u64)));
        let out = dir.to_path_buf();
        let writer = std::thread::spawn(move || -> Result<u64, String> {
            let hands: Vec<_> = (0..hands)
                .map(|_| {
                    let (queue, out) = (queue.clone(), out.clone());
                    std::thread::spawn(move || write_frames(&queue, &out))
                })
                .collect();
            for h in hands {
                h.join().map_err(|_| "a frame writer stopped".to_string())??;
            }
            let n = queue.lock().unwrap_or_else(|e| e.into_inner()).1;
            Ok(n)
        });
        Ok(Self {
            dir: dir.to_path_buf(),
            fps,
            next: None,
            frames: 0,
            drawn: 0,
            to_writer: Some(tx),
            writer: Some(writer),
            wav: None,
            wav_frames: 0,
        })
    }

    /// Whether ffmpeg can make the video at the end; if not, a line to
    /// say so before the recording starts.
    pub fn ffmpeg_missing() -> Option<String> {
        let ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        (!ok).then(|| {
            "--record: ffmpeg is not installed, so there will be no video.mp4; the frames and sound.wav are kept \
             (install ffmpeg, then: ffmpeg -framerate FPS -i frame_%05d.png -i sound.wav -c:v libx264 -pix_fmt yuv420p -shortest video.mp4)"
                .to_string()
        })
    }

    /// Add sound (stereo, interleaved) to sound.wav. The file is a whole
    /// WAV after every call.
    pub fn sound(&mut self, samples: &[f32], rate: u32) -> Result<(), String> {
        use std::io::{Seek, SeekFrom, Write};
        if samples.len() < 2 {
            return Ok(());
        }
        let p = self.dir.join("sound.wav");
        if self.wav.is_none() {
            let f = std::fs::File::create(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            self.wav = Some((f, rate));
            self.wav_frames = 0;
            self.write_wav_header()?;
        }
        let Some((f, _)) = &mut self.wav else { return Ok(()) };
        let n = samples.len() / 2 * 2;
        let mut bytes = Vec::with_capacity(n * 2);
        for s in &samples[..n] {
            bytes.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        f.write_all(&bytes).map_err(|e| format!("{}: {e}", p.display()))?;
        self.wav_frames += (n / 2) as u64;
        self.write_wav_header()
    }

    /// The 44 bytes at the start of sound.wav, for the sound written so far.
    fn write_wav_header(&mut self) -> Result<(), String> {
        use std::io::{Seek, SeekFrom, Write};
        let Some((f, rate)) = &mut self.wav else { return Ok(()) };
        let data = (self.wav_frames * 4).min(u32::MAX as u64 - 36) as u32;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + data).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes()); // PCM
        h.extend_from_slice(&2u16.to_le_bytes()); // stereo
        h.extend_from_slice(&rate.to_le_bytes());
        h.extend_from_slice(&(*rate * 4).to_le_bytes());
        h.extend_from_slice(&4u16.to_le_bytes());
        h.extend_from_slice(&16u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&data.to_le_bytes());
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        f.write_all(&h).map_err(|e| e.to_string())
    }

    /// Is a frame due at `now`? How many copies of it to write, so the
    /// video keeps real time when frames come slower than the rate.
    pub fn due(&mut self, now: f64) -> Option<u32> {
        let step = 1.0 / self.fps;
        let next = *self.next.get_or_insert(now);
        if now < next {
            return None;
        }
        let copies = (((now - next) / step).floor() as u32 + 1).min(self.fps as u32 * 2);
        self.next = Some(next + copies as f64 * step);
        Some(copies)
    }

    pub fn frame(&mut self, img: Image, copies: u32) {
        self.frames += copies as u64;
        self.drawn += 1;
        if let Some(tx) = &self.to_writer {
            let _ = tx.send((img, copies));
        }
    }

    /// Write the last frames and the sound (stereo, interleaved, and its
    /// rate), and make video.mp4 when ffmpeg is installed. Lines saying
    /// what was saved.
    pub fn finish(mut self, sound: Option<(Vec<f32>, u32)>) -> Result<Vec<String>, String> {
        drop(self.to_writer.take());
        let frames = match self.writer.take().map(|w| w.join()) {
            Some(Ok(r)) => r?,
            _ => return Err("the frame writer stopped".into()),
        };
        let mut lines = vec![format!("recorded {frames} frames at {} fps in {}", self.fps, self.dir.display())];
        // Less than nine in ten new: the video stutters, and nothing else says so.
        if self.drawn * 10 < self.frames * 9 {
            lines.push(format!(
                "warning: only {} of the {} frames are new pictures ({:.1} a second), the rest repeat the one before, \
                 so the video stutters: this machine drew the game slower than {} fps. Record on a faster GPU, \
                 in a smaller window or at a lower --record-fps",
                self.drawn,
                self.frames,
                self.drawn as f64 * self.fps / self.frames as f64,
                self.fps
            ));
        }
        let wav = self.dir.join("sound.wav");
        if let Some((s, rate)) = sound {
            self.sound(&s, rate)?;
        }
        let has_sound = match &self.wav {
            Some((_, rate)) if self.wav_frames > 0 => {
                lines.push(format!(
                    "recorded {:.1} s of sound in {}",
                    self.wav_frames as f64 / *rate as f64,
                    wav.display()
                ));
                true
            }
            _ => {
                lines.push("no sound was recorded".into());
                false
            }
        };
        drop(self.wav.take());
        if frames == 0 {
            return Ok(lines);
        }
        let video = self.dir.join("video.mp4");
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.args(["-y", "-loglevel", "error", "-framerate", &format!("{}", self.fps), "-i"])
            .arg(self.dir.join("frame_%05d.png"));
        if has_sound {
            cmd.arg("-i").arg(&wav).args(["-c:a", "aac", "-shortest"]);
        }
        cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2"])
            .arg(&video);
        match cmd.status() {
            Ok(s) if s.success() => lines.push(format!("video: {}", video.display())),
            Ok(s) => lines.push(format!("ffmpeg failed ({s}); the frames and sound are kept")),
            Err(_) => lines.push("ffmpeg is not installed, so no video.mp4: the frames and sound.wav are kept".into()),
        }
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_keep_real_time_and_shots_are_numbered() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Recorder::start(dir.path(), 10.0).unwrap();
        assert_eq!(r.due(1.0), Some(1));
        assert_eq!(r.due(1.05), None);
        // A slow frame: 0.3 s later the frame stands for three.
        assert_eq!(r.due(1.35), Some(3));
        let img = Image {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        };
        r.frame(img, 2);
        // Dev team issue #155: sound.wav is whole while the recording goes.
        r.sound(&vec![0.2f32; 9600], 48000).unwrap();
        let so_far = voxel_audio::decode_wav(&std::fs::read(dir.path().join("sound.wav")).unwrap()).unwrap();
        assert!((so_far.len() as i64 - 4800).abs() <= 1, "{}", so_far.len());
        let sound = vec![0.1f32; 4800];
        let lines = r.finish(Some((sound, 48000))).unwrap();
        assert!(lines[0].starts_with("recorded 2 frames"), "{lines:?}");
        assert!(lines[1].starts_with("warning: only 1 of the 2 frames are new"), "{lines:?}");
        assert!(dir.path().join("frame_00002.png").is_file());
        assert!(dir.path().join("sound.wav").is_file());
        assert_eq!(shot_path(Some(Path::new("out/a.png")), 2), Path::new("out/a-2.png"));
        assert_eq!(shot_path(None, 1), Path::new("shot-1.png"));
    }
}
