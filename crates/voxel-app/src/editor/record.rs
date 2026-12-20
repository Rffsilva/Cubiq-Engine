//! Recording a game window for demos and tests (`cubiq play --record`):
//! PNG frames at a steady rate, written on their own thread, the sound
//! heard as a WAV, and with ffmpeg installed both put together as an MP4.
//! Also the file names of `--shots` pictures.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use voxel_api::render::Image;

pub struct Recorder {
    dir: PathBuf,
    fps: f64,
    /// Time (seconds, the editor's clock) the next frame is due.
    next: Option<f64>,
    frames: u64,
    to_writer: Option<Sender<(Image, u32)>>,
    writer: Option<JoinHandle<Result<u64, String>>>,
}

/// The name of the `n`th `--shots` picture: `shot-1.png` beside `base`.
pub fn shot_path(base: Option<&Path>, n: usize) -> PathBuf {
    let base = base.unwrap_or(Path::new("shot.png"));
    let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("shot");
    let ext = base.extension().and_then(|s| s.to_str()).unwrap_or("png");
    base.with_file_name(format!("{stem}-{n}.{ext}"))
}

impl Recorder {
    pub fn start(dir: &Path, fps: f64) -> Result<Self, String> {
        if !(1.0..=60.0).contains(&fps) {
            return Err("--record-fps is 1 to 60".into());
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let (tx, rx) = channel::<(Image, u32)>();
        let out = dir.to_path_buf();
        let writer = std::thread::spawn(move || -> Result<u64, String> {
            let mut n = 0u64;
            for (img, copies) in rx {
                for _ in 0..copies {
                    n += 1;
                    let p = out.join(format!("frame_{n:05}.png"));
                    crate::headless::save_png(&p, (img.width, img.height), &img.rgba).map_err(|e| format!("{}: {e}", p.display()))?;
                }
            }
            Ok(n)
        });
        Ok(Self {
            dir: dir.to_path_buf(),
            fps,
            next: None,
            frames: 0,
            to_writer: Some(tx),
            writer: Some(writer),
        })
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
        let wav = self.dir.join("sound.wav");
        let has_sound = match sound {
            Some((s, rate)) if !s.is_empty() => {
                voxel_audio::write_wav(&wav, &s, rate)?;
                lines.push(format!(
                    "recorded {:.1} s of sound in {}",
                    s.len() as f64 / 2.0 / rate as f64,
                    wav.display()
                ));
                true
            }
            _ => {
                lines.push("no sound was recorded".into());
                false
            }
        };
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
        let sound = vec![0.1f32; 4800];
        let lines = r.finish(Some((sound, 48000))).unwrap();
        assert!(lines[0].starts_with("recorded 2 frames"), "{lines:?}");
        assert!(dir.path().join("frame_00002.png").is_file());
        assert!(dir.path().join("sound.wav").is_file());
        assert_eq!(shot_path(Some(Path::new("out/a.png")), 2), Path::new("out/a-2.png"));
        assert_eq!(shot_path(None, 1), Path::new("shot-1.png"));
    }
}
