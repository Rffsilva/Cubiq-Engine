//! `flare_compare`: how close an effect comes to one in a video clip. The
//! clip's effect is cut out of its pictures, yours is drawn alone, and
//! [`voxel_flare::alike`] holds one against the other.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::flare_run::colour;
use voxel_api::render::Image;
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};
use voxel_flare::{Alike, Behind, Clip, Cutout, alike, cutout, cuts};

use crate::flare_tools::{FlareLookArgs, stand};
use crate::image as im;
use crate::render_tools::{RENDER_TIMEOUT, image_result, rel, save};
use crate::tools::{ToolError, VoxelServer};

/// Pictures a second both are compared at.
const FPS: f64 = 30.0;
/// Longest piece of a clip that is compared, seconds.
const LONG: f64 = 8.0;
/// The longer side of the pictures read from a clip.
const SIDE: u32 = 448;
/// The side of the pictures drawn of one's own effect.
const DRAWN: u32 = 288;
/// Moments in the answer's picture.
const SHOWN: usize = 6;
const DECODE: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct FlareCompareArgs {
    /// The clip to match, a file in the project: a video (.mp4, .webm,
    /// .mov, .mkv; needs ffmpeg), a .gif, or a folder of pictures (.png,
    /// .jpg, .webp) in the order of their names.
    pub file: String,
    /// The piece of the clip that shows the effect once, seconds. Default:
    /// its longest shot, at most 8 s.
    #[serde(default)]
    pub start: Option<f64>,
    #[serde(default)]
    pub end: Option<f64>,
    /// The part of the picture the effect is in, as shares of it: [left,
    /// top, right, bottom], [0.5, 0, 1, 1] is the right half. Use it to
    /// leave out people who move, subtitles or another effect.
    #[serde(default)]
    pub area: Option<[f64; 4]>,
    /// The colour behind the effect ("#000000") if it is one colour...
    #[serde(default)]
    pub behind: Option<String>,
    /// ...or a moment of the clip, seconds, at which the place shows
    /// without the effect. Default: found from the clip.
    #[serde(default)]
    pub behind_at: Option<f64>,
    /// Pictures a second of a folder of pictures (default 24).
    #[serde(default)]
    pub fps: Option<f64>,

    /// Yours: a saved or built-in effect...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a Flare text, without saving it...
    #[serde(default)]
    pub source: Option<String>,
    /// ...or a second clip, such as one play_record made of your game.
    #[serde(default)]
    pub against: Option<String>,
    #[serde(default)]
    pub against_start: Option<f64>,
    #[serde(default)]
    pub against_end: Option<f64>,
    #[serde(default)]
    pub against_area: Option<[f64; 4]>,
    /// name or source is a set: give the event to compare, or a clip.
    #[serde(default)]
    pub set: bool,
    #[serde(default)]
    pub event: Option<String>,
    /// A movement of `rig` that carries the effect, as in flare_look.
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub rig: Option<String>,
    #[serde(default)]
    pub part: Option<String>,
    #[serde(default)]
    pub target: Option<[f64; 3]>,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// Look at yours from "side", "front", "back", "high" or "above", as in
    /// flare_look. Default: the one of them (but back) that fits best.
    #[serde(default)]
    pub from: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareCompared {
    #[serde(flatten)]
    pub alike: Alike,
    /// Where yours was looked at from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The seconds of the clip that were compared.
    pub used: [f64; 2],
    /// Three rows: the clip, what was taken for its effect, and yours, at
    /// the same stages of their lives. If the middle row shows more or less
    /// than the effect, the score means little: give area or behind.
    pub picture: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn io(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Io, e.to_string())
}

/// Which piece of which file.
struct Piece {
    path: PathBuf,
    field: &'static str,
    start: Option<f64>,
    end: Option<f64>,
    area: Option<[f64; 4]>,
    fps: f64,
}

/// Pictures with the second each shows, all of one size.
struct Pictures {
    width: u32,
    height: u32,
    shown: Vec<(f64, Vec<u8>)>,
}

fn small(img: image::DynamicImage) -> image::RgbImage {
    if img.width().max(img.height()) > SIDE {
        img.resize(SIDE, SIDE, image::imageops::FilterType::Triangle).into_rgb8()
    } else {
        img.into_rgb8()
    }
}

/// Collects pictures between two moments.
fn gather(field: &str, all: impl Iterator<Item = ApiResult<(f64, image::DynamicImage)>>, (from, to): (f64, f64)) -> ApiResult<Pictures> {
    let mut out = Pictures {
        width: 0,
        height: 0,
        shown: Vec::new(),
    };
    for one in all {
        let (t, img) = one?;
        if t > to {
            break;
        }
        if t < from {
            continue;
        }
        let rgb = small(img);
        if out.shown.is_empty() {
            (out.width, out.height) = rgb.dimensions();
        } else if rgb.dimensions() != (out.width, out.height) {
            return Err(ApiError::invalid(field, "the pictures are not all of one size"));
        }
        out.shown.push((t, rgb.into_raw()));
    }
    Ok(out)
}

fn unreadable(field: &str, e: impl std::fmt::Display) -> ApiError {
    ApiError::invalid(field, format!("cannot be read: {e}"))
}

/// A folder of pictures.
fn read_folder(p: &Piece, window: (f64, f64)) -> ApiResult<Pictures> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(&p.path)
        .map_err(|e| unreadable(p.field, e))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|f| matches!(ending(f).as_str(), "png" | "jpg" | "jpeg" | "webp"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(ApiError::invalid(p.field, "the folder holds no .png, .jpg or .webp"));
    }
    let all = files.iter().enumerate().map(|(i, f)| {
        let img = image::open(f).map_err(|e| unreadable(p.field, format!("{}: {e}", f.display())))?;
        Ok((i as f64 / p.fps, img))
    });
    gather(p.field, all, window)
}

fn read_gif(p: &Piece, window: (f64, f64)) -> ApiResult<Pictures> {
    use image::AnimationDecoder;
    let file = std::io::BufReader::new(std::fs::File::open(&p.path).map_err(io)?);
    let gif = image::codecs::gif::GifDecoder::new(file).map_err(|e| unreadable(p.field, e))?;
    let mut now = 0.0;
    let all = gif.into_frames().map(|f| {
        let f = f.map_err(|e| unreadable(p.field, e))?;
        let (ms, per) = f.delay().numer_denom_ms();
        let t = now;
        // Browsers show very short delays as a tenth of a second.
        let long = ms as f64 / per.max(1) as f64 / 1000.0;
        now += if long < 0.015 { 0.1 } else { long };
        let mut img = f.into_buffer();
        // See-through is black, as most players show it.
        img.pixels_mut()
            .filter(|p| p[3] < 128)
            .for_each(|p| *p = image::Rgba([0, 0, 0, 255]));
        Ok((t, img.into()))
    });
    gather(p.field, all, window)
}

/// A video, through ffmpeg, which sends pictures with their size in front.
async fn read_video(p: &Piece, (from, to): (f64, f64)) -> ApiResult<Pictures> {
    let fit = format!("fps={FPS},scale=w='min({SIDE},iw)':h='min({SIDE},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2");
    let mut c = tokio::process::Command::new("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-protocol_whitelist", "file"])
        .args(["-ss", &from.to_string(), "-t", &(to - from).to_string(), "-i"])
        .arg(&p.path)
        .args(["-an", "-sn", "-vf", &fit, "-f", "image2pipe", "-c:v", "ppm", "-"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(DECODE, c.output())
        .await
        .map_err(|_| ApiError::invalid(p.field, "reading the video took too long: give start and end"))?
        .map_err(|_| {
            ApiError::new(
                ErrorCode::FailedPrecondition,
                "ffmpeg is needed to read videos and is not installed",
            )
            .with_field(p.field)
            .with_hint("install ffmpeg (Mac: brew install ffmpeg), or give a .gif or a folder of pictures")
        })?;
    let mut rest = out.stdout.as_slice();
    let mut all = Pictures {
        width: 0,
        height: 0,
        shown: Vec::new(),
    };
    while let Some((w, h, body)) = ppm(rest) {
        let n = (w * h * 3) as usize;
        (all.width, all.height) = (w, h);
        all.shown.push((from + all.shown.len() as f64 / FPS, body[..n].to_vec()));
        rest = &body[n..];
    }
    if all.shown.is_empty() {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.lines().next().unwrap_or("no picture in this piece of it").to_string();
        return Err(unreadable(p.field, said.replace(&p.path.display().to_string(), "the video")));
    }
    Ok(all)
}

/// Width, height and what follows of "P6 w h 255 pixels...".
fn ppm(b: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut at = 0;
    let mut word = || {
        let from = at + b[at..].iter().position(|c| !c.is_ascii_whitespace())?;
        let to = from + b[from..].iter().position(u8::is_ascii_whitespace)?;
        at = to + 1;
        std::str::from_utf8(&b[from..to]).ok()
    };
    if word()? != "P6" {
        return None;
    }
    let (w, h) = (word()?.parse().ok()?, word()?.parse().ok()?);
    word()?;
    let body = b.get(at..)?;
    (body.len() as u64 >= w as u64 * h as u64 * 3).then_some((w, h, body))
}

fn ending(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase()
}

/// The clip at an even pace, its area cut out, one shot only. Also the
/// second it starts at.
async fn read(p: Piece, notes: &mut Vec<String>) -> ApiResult<(Clip, f64)> {
    let from = p.start.unwrap_or(0.0);
    if !(0.0..=36_000.0).contains(&from) {
        return Err(ApiError::invalid("start", "seconds from the clip's start"));
    }
    if let Some(e) = p.end
        && !(from + 0.09..=from + 60.0).contains(&e)
    {
        return Err(ApiError::invalid("end", "seconds, later than start by 0.1 to 60"));
    }
    let to = p.end.unwrap_or(f64::MAX).min(from + LONG);
    if p.end.is_some_and(|e| e > to + 1e-6) {
        notes.push(format!("only {LONG} s of a clip are compared: from {from} to {to} s"));
    }
    if let Some([x0, y0, x1, y1]) = p.area
        && !(0.0 <= x0 && x0 + 0.02 <= x1 && x1 <= 1.0 && 0.0 <= y0 && y0 + 0.02 <= y1 && y1 <= 1.0)
    {
        return Err(ApiError::invalid("area", "[left, top, right, bottom], each 0 to 1"));
    }
    let kind = ending(&p.path);
    let field = p.field;
    let (area, window) = (p.area, (from, to));
    let all = if p.path.is_dir() {
        tokio::task::spawn_blocking(move || read_folder(&p, window)).await.map_err(io)??
    } else if kind == "gif" {
        tokio::task::spawn_blocking(move || read_gif(&p, window)).await.map_err(io)??
    } else if matches!(kind.as_str(), "mp4" | "m4v" | "webm" | "mov" | "mkv" | "avi") {
        read_video(&p, window).await?
    } else {
        return Err(
            ApiError::invalid(field, format!("'.{kind}' is no clip")).with_hint("a .mp4, .webm, .mov, .mkv, .gif or a folder of pictures")
        );
    };
    if all.shown.len() < 3 {
        return Err(ApiError::invalid(field, "fewer than three pictures in this piece of the clip"));
    }
    let (w, h) = (all.width as usize, all.height as usize);
    let [x0, y0, x1, y1] = area.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let (x0, y0) = ((x0 * w as f64) as usize, (y0 * h as f64) as usize);
    let (cw, ch) = (
        ((x1 * w as f64).ceil() as usize).min(w) - x0,
        ((y1 * h as f64).ceil() as usize).min(h) - y0,
    );
    // An even pace, whatever pace the file has.
    let first = all.shown[0].0;
    let step = (all.shown[all.shown.len() - 1].0 - first) / (all.shown.len() - 1) as f64;
    let count = ((all.shown[all.shown.len() - 1].0 - first + step) * FPS).round() as usize;
    let mut k = 0;
    let frames = (0..count.max(3))
        .map(|i| {
            while k + 1 < all.shown.len() && all.shown[k + 1].0 <= first + i as f64 / FPS + 1e-4 {
                k += 1;
            }
            let f = &all.shown[k].1;
            (y0..y0 + ch)
                .flat_map(|y| &f[(y * w + x0) * 3..(y * w + x0 + cw) * 3])
                .copied()
                .collect()
        })
        .collect();
    let mut clip = Clip {
        width: cw,
        height: ch,
        fps: FPS,
        frames,
    };
    let mut starts = first;
    let mut at = cuts(&clip);
    if !at.is_empty() {
        at.insert(0, 0);
        at.push(clip.frames.len());
        let (a, b) = at
            .windows(2)
            .map(|w| (w[0], w[1]))
            .max_by_key(|(a, b)| b - a)
            .unwrap_or((0, clip.frames.len()));
        let said: Vec<String> = at[1..at.len() - 1]
            .iter()
            .map(|i| format!("{:.2} s", first + *i as f64 / FPS))
            .collect();
        clip.frames = clip.frames.drain(a..b).collect();
        starts += a as f64 / FPS;
        notes.push(format!(
            "the clip cuts to another picture at {}: only the longest shot, {:.2} to {:.2} s, was compared; choose with start and end",
            said.join(", "),
            starts,
            starts + (b - a) as f64 / FPS
        ));
    }
    Ok((clip, starts))
}

fn picture_of((w, h): (usize, usize), rgb: impl Iterator<Item = [u8; 3]>, tile: (u32, u32)) -> Image {
    let img = Image {
        width: w as u32,
        height: h as u32,
        rgba: rgb.flat_map(|[r, g, b]| [r, g, b, 255]).collect(),
    };
    // As large as fits, in the middle of its tile.
    let k = (tile.0 as f32 / w as f32).min(tile.1 as f32 / h as f32);
    let (tw, th) = (((w as f32 * k) as u32).clamp(1, tile.0), ((h as f32 * k) as u32).clamp(1, tile.1));
    let part = if k < 1.0 { im::fit(&img, tw, th) } else { img };
    let mut out = im::blank(tile.0, tile.1, [24, 24, 28]);
    let (ox, oy) = ((tile.0 - tw) / 2, (tile.1 - th) / 2);
    for y in 0..th {
        for x in 0..tw {
            let (sx, sy) = (x * part.width / tw, y * part.height / th);
            let (s, d) = (((sy * part.width + sx) * 4) as usize, (((y + oy) * tile.0 + x + ox) * 4) as usize);
            out.rgba[d..d + 4].copy_from_slice(&part.rgba[s..s + 4]);
        }
    }
    out
}

/// The clip, its effect and yours at the same stages of their lives.
fn sheet(clip: &Clip, a: &Cutout, b: &Cutout, mirrored: bool) -> Image {
    let tile = (240, 180);
    let mut tiles: Vec<(Image, String)> = Vec::new();
    let sec = |c: &Cutout, i: usize| (i - c.first.min(i)) as f64 / c.fps;
    for k in 0..SHOWN {
        let i = a.moment(k, SHOWN);
        let rgb = clip.frames[i].as_chunks::<3>().0.iter().copied();
        tiles.push((picture_of((clip.width, clip.height), rgb, tile), format!("clip {:.2} s", sec(a, i))));
    }
    for k in 0..SHOWN {
        let i = a.moment(k, SHOWN);
        tiles.push((picture_of((a.width, a.height), a.picture(i).into_iter(), tile), "its effect".into()));
    }
    for k in 0..SHOWN {
        let i = b.moment(k, SHOWN);
        let mut p = b.picture(i);
        if mirrored {
            p.chunks_mut(b.width).for_each(<[_]>::reverse);
        }
        tiles.push((
            picture_of((b.width, b.height), p.into_iter(), tile),
            format!("yours {:.2} s", sec(b, i)),
        ));
    }
    im::contact_sheet(&tiles, SHOWN as u32)
}

/// Numbers with three decimals: more says nothing.
fn short(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Number(n) if n.is_f64() => {
            if let Some(f) = n.as_f64() {
                *v = serde_json::json!((f * 1000.0).round() / 1000.0);
            }
        }
        serde_json::Value::Array(l) => l.iter_mut().for_each(short),
        serde_json::Value::Object(o) => o.values_mut().for_each(short),
        _ => {}
    }
}

impl VoxelServer {
    /// One's own effect drawn alone over the colour of the clip's place, and
    /// cut out like the clip's.
    async fn drawn(&self, ct: &CancellationToken, look: FlareLookArgs, fps: f64, place: [u8; 3], loops: bool) -> ApiResult<Cutout> {
        let st = self.session_call(move |s| stand(s, &look, (DRAWN, DRAWN))).await?;
        let gpu = self.renderer()?;
        let cancel = Cancel::new(Some(RENDER_TIMEOUT));
        let shots = st
            .tiles
            .into_iter()
            .map(|mut t| {
                t.shot.plain = Some(place);
                t.shot
            })
            .collect();
        let work = {
            let cancel = cancel.clone();
            tokio::task::spawn_blocking(move || gpu.flares(shots, &cancel))
        };
        let images = tokio::select! {
            r = work => r.map_err(io)??,
            _ = ct.cancelled() => {
                cancel.cancel();
                return Err(ApiError::new(ErrorCode::Cancelled, "cancelled"));
            }
        };
        let clip = Clip {
            width: DRAWN as usize,
            height: DRAWN as usize,
            fps,
            frames: images
                .into_iter()
                .map(|i| i.rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect())
                .collect(),
        };
        let cut = tokio::task::spawn_blocking(move || cutout(&clip, &Behind::Plain(place)))
            .await
            .map_err(io)?;
        let mut cut = cut.map_err(|_| {
            ApiError::new(ErrorCode::FailedPrecondition, "yours shows nothing that could be compared")
                .with_hint("look at it with flare_look")
        })?;
        cut.open = [loops; 2];
        Ok(cut)
    }

    async fn compare_answer(&self, ct: CancellationToken, a: FlareCompareArgs) -> ApiResult<(FlareCompared, Image)> {
        if [a.name.is_some(), a.source.is_some(), a.against.is_some()]
            .iter()
            .filter(|g| **g)
            .count()
            != 1
        {
            return Err(ApiError::invalid("name", "give yours as one of name, source or against"));
        }
        if a.set && a.event.is_none() && a.clip.is_none() {
            return Err(ApiError::invalid(
                "event",
                "a set has many effects: say which event to compare, or the clip that starts them",
            ));
        }
        let fps = a.fps.unwrap_or(24.0);
        if !(1.0..=120.0).contains(&fps) {
            return Err(ApiError::invalid("fps", "1 to 120"));
        }
        let plain = match &a.behind {
            Some(c) => {
                let c = c.trim_start_matches('#');
                let n = u32::from_str_radix(c, 16).ok().filter(|_| c.len() == 6);
                let n = n.ok_or_else(|| ApiError::invalid("behind", "a colour: \"#rrggbb\""))?;
                Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
            }
            None => None,
        };
        for (n, c) in &a.colors {
            colour(c).ok_or_else(|| ApiError::invalid(format!("colors.{n}"), format!("'{c}' is not \"#rrggbb\"")))?;
        }
        // One's own effect first: a mistake in it is found at once.
        let mut look = FlareLookArgs {
            name: a.name.clone(),
            source: a.source.clone(),
            set: a.set,
            event: a.event.clone(),
            clip: a.clip.clone(),
            rig: a.rig.clone(),
            part: a.part.clone(),
            target: a.target,
            colors: a.colors.clone(),
            from: a.from.clone(),
            film: true,
            ..Default::default()
        };
        let (file, against, first) = (a.file.clone(), a.against.clone(), look.clone());
        let (path, other, own, root, dir) = self
            .session_call(move |s| {
                let own = match &against {
                    None => {
                        let st = stand(s, &first, (DRAWN, DRAWN))?;
                        Some((st.long, st.loops, st.name))
                    }
                    Some(_) => None,
                };
                let find = |f: &str, field: &str| s.import_path(f).map_err(|e| e.with_field(field));
                let other = against.as_deref().map(|f| find(f, "against")).transpose()?;
                Ok((find(&file, "file")?, other, own, s.project_root()?, s.output_dir("renders")?))
            })
            .await?;

        let mut notes = Vec::new();
        let piece = Piece {
            path,
            field: "file",
            start: a.start,
            end: a.end,
            area: a.area,
            fps,
        };
        let (clip, starts) = read(piece, &mut notes).await?;
        let used = [starts, starts + clip.frames.len() as f64 / FPS].map(|v| (v * 100.0).round() / 100.0);
        let behind = match (plain, a.behind_at) {
            (Some(c), _) => Behind::Plain(c),
            (None, Some(t)) => {
                let i = ((t - starts) * FPS).round();
                if !(0.0..clip.frames.len() as f64).contains(&i) {
                    return Err(ApiError::invalid(
                        "behind_at",
                        format!("a second of the piece that is compared: {} to {}", used[0], used[1]),
                    ));
                }
                Behind::Picture(i as usize)
            }
            _ => Behind::Find,
        };
        let cut = |clip: Clip, behind: Behind, field: &'static str| async move {
            tokio::task::spawn_blocking(move || {
                let c = cutout(&clip, &behind);
                (clip, c)
            })
            .await
            .map_err(io)
            .and_then(|(clip, c)| {
                let c = c.map_err(|e| {
                    ApiError::invalid(field, e).with_hint("choose another piece with start and end, or say what is behind it")
                })?;
                Ok((clip, c))
            })
        };
        let (clip, theirs) = cut(clip, behind, "file").await?;
        notes.extend(theirs.notes.iter().cloned());

        let mut from = None;
        let (yours, name) = if let Some(p) = other {
            let piece = Piece {
                path: p,
                field: "against",
                start: a.against_start,
                end: a.against_end,
                area: a.against_area,
                fps,
            };
            let (clip, _) = read(piece, &mut notes).await?;
            let (_, c) = cut(clip, Behind::Find, "against").await?;
            notes.extend(c.notes.iter().map(|n| format!("against: {n}")));
            (c, "against".to_string())
        } else {
            let (long, loops, name) = own.unwrap_or_default();
            let place = theirs.place();
            // A loop is looked at once it is in full swing.
            let shown = (theirs.last - theirs.first + 1) as f64 / FPS;
            let (t0, long) = if loops {
                (long.min(4.0), shown.clamp(1.0, 4.0))
            } else {
                (0.0, long.min(LONG))
            };
            if a.from.is_none() {
                const QUICK: usize = 14;
                let mut best = (-1.0, "side");
                for way in ["side", "high", "front", "above"] {
                    look.from = Some(way.into());
                    look.times = (0..QUICK).map(|i| t0 + long * i as f64 / QUICK as f64).collect();
                    let Ok(c) = self.drawn(&ct, look.clone(), QUICK as f64 / long, place, loops).await else {
                        continue;
                    };
                    let theirs = theirs.clone();
                    let s = tokio::task::spawn_blocking(move || alike(&theirs, &c).parts.shape)
                        .await
                        .map_err(io)?;
                    // The usual side unless another is clearly better.
                    if s > best.0 + 3.0 {
                        best = (s, way);
                    }
                }
                look.from = Some(best.1.into());
            }
            from = look.from.clone();
            look.times = (0..=(long * FPS) as usize).map(|i| t0 + i as f64 / FPS).collect();
            if look.times.len() < 6 {
                look.times = (0..6).map(|i| t0 + i as f64 / FPS).collect();
            }
            (self.drawn(&ct, look, FPS, place, loops).await?, name)
        };
        let (alike, img) = tokio::task::spawn_blocking(move || {
            let r = alike(&theirs, &yours);
            let img = sheet(&clip, &theirs, &yours, r.mirrored);
            (r, img)
        })
        .await
        .map_err(io)?;
        let path = save(&dir, &format!("compare-{name}"), &img)?;
        Ok((
            FlareCompared {
                alike,
                from,
                used,
                picture: rel(&root, &path),
                notes,
            },
            img,
        ))
    }
}

#[tool_router(router = flare_compare_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "How close a visual effect comes to one in a video clip, real or drawn: a score 0-100, five parts (colour, shape, timing, motion, look), and what differs in words that say what to change in the Flare text. Give the clip (`file` in the project; start/end round one go of the effect; area to leave out the rest) and yours as name, source, or against (a second clip, such as one of play_record). Place, size, mirror and a moving camera do not count. The picture has three rows: the clip, what was taken for its effect, yours; check the middle row first, for the score is only as good as it. Then change the text by what `differences` says and compare again. Example: {\"file\": \"refs/blast.mp4\", \"start\": 1.2, \"end\": 2.4, \"source\": \"flare blast\\n...\"}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<FlareCompared>()
    )]
    async fn flare_compare(&self, ct: CancellationToken, Parameters(a): Parameters<FlareCompareArgs>) -> Result<CallToolResult, ToolError> {
        let (said, img) = self.compare_answer(ct, a).await.map_err(ToolError)?;
        let mut said = serde_json::to_value(&said).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
        short(&mut said);
        image_result(&img, &said)
    }
}
