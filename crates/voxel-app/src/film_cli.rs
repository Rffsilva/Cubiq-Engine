//! `cubiq film`: draws a film file (see `voxel_api::film`) to pictures, and
//! to a video when `ffmpeg` is installed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use voxel_api::film::Set;
use voxel_api::render::{Image, ViewRequest, WorldRenderer};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};

use crate::Common;

#[derive(clap::Args, Debug, Clone)]
pub struct FilmArgs {
    /// The film, a JSON file.
    pub file: PathBuf,
    /// Folder for the pictures (0000.png, 0001.png, ...).
    #[arg(long, default_value = "film-frames")]
    pub out: PathBuf,
    /// First picture.
    #[arg(long, default_value_t = 0)]
    pub from: usize,
    /// Picture to stop before (default: the end).
    #[arg(long)]
    pub to: Option<usize>,
    /// Only every so many pictures.
    #[arg(long, default_value_t = 1)]
    pub step: usize,
    /// Another size than the film's, for quick looks: 416,416.
    #[arg(long, value_delimiter = ',')]
    pub size: Option<Vec<u32>>,
    /// Draw nothing; make the video from the pictures already there.
    #[arg(long)]
    pub join: bool,
    /// Also write a video (needs ffmpeg).
    #[arg(long)]
    pub video: Option<PathBuf>,
}

pub fn run(common: &Common, a: &FilmArgs) -> i32 {
    match film(common, a) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("film: {}{}", e.message, e.hint.map(|h| format!(" ({h})")).unwrap_or_default());
            1
        }
    }
}

fn io(p: &Path, e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))
}

/// Several pictures laid over each other in linear light: motion blur.
fn mean(list: &[Image]) -> Image {
    let n = list.len() as f32;
    let mut out = list[0].clone();
    if list.len() > 1 {
        let up: Vec<f32> = (0..256).map(|v| (v as f32 / 255.0).powf(2.2)).collect();
        for i in 0..out.rgba.len() {
            let s: f32 = list.iter().map(|m| up[m.rgba[i] as usize]).sum::<f32>() / n;
            out.rgba[i] = (s.powf(1.0 / 2.2) * 255.0).round() as u8;
        }
    }
    out
}

fn film(common: &Common, a: &FilmArgs) -> ApiResult<()> {
    std::fs::create_dir_all(&a.out).map_err(|e| io(&a.out, e))?;
    let began = Instant::now();
    if a.join {
        let text = std::fs::read_to_string(&a.file).map_err(|e| io(&a.file, e))?;
        let f: voxel_api::film::Film = serde_json::from_str(&text).map_err(|e| ApiError::invalid("film", e.to_string()))?;
        let folder = a.file.parent().unwrap_or(Path::new("."));
        return join(a, f.fps, f.sound.map(|s| folder.join(s)));
    }
    let mut set = Set::load(&a.file)?;
    println!("built in {:.1} s", began.elapsed().as_secs_f64());
    let settings = common.settings();
    let gpu = crate::mcp_render::GpuRenderer::start(settings.clone(), common.pool_scale, common.workers(&settings));
    let (w, h) = match &a.size {
        Some(s) if s.len() == 2 => (s[0], s[1]),
        Some(_) => return Err(ApiError::invalid("size", "width,height")),
        None => (set.film.width, set.film.height),
    };
    let end = a.to.unwrap_or(usize::MAX).min(set.frames());
    for i in (a.from..end).step_by(a.step.max(1)) {
        let t0 = Instant::now();
        let mut shots = Vec::new();
        for t in set.moments(i) {
            let world = set.scene(t)?;
            let view = ViewRequest {
                camera: set.camera(t),
                width: w,
                height: h,
                view: Default::default(),
            };
            shots.extend(gpu.render(&world, &[view], &Cancel::default())?);
        }
        let img = mean(&shots);
        let p = a.out.join(format!("{i:04}.png"));
        crate::headless::save_png(&p, (w, h), &img.rgba).map_err(|e| io(&p, e))?;
        println!("{i} of {}: {:.1} s", set.frames(), t0.elapsed().as_secs_f64());
    }
    join(a, set.film.fps, set.sound())
}

fn join(a: &FilmArgs, fps: f64, sound: Option<PathBuf>) -> ApiResult<()> {
    let Some(video) = &a.video else { return Ok(()) };
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-y", "-framerate", &fps.to_string(), "-i"])
        .arg(a.out.join("%04d.png"));
    if let Some(s) = &sound {
        c.arg("-i").arg(s).args(["-c:a", "aac", "-b:a", "192k"]);
    }
    c.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", "-movflags", "+faststart"])
        .arg(video);
    match c.status() {
        Ok(s) if s.success() => {
            println!("{}", video.display());
            Ok(())
        }
        Ok(s) => Err(ApiError::new(ErrorCode::Io, format!("ffmpeg stopped with {s}"))),
        Err(e) => Err(ApiError::new(ErrorCode::Io, format!("ffmpeg did not start: {e}"))
            .with_hint("install ffmpeg, or join the pictures in --out yourself")),
    }
}
