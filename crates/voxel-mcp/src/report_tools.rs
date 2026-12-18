//! Showing the owner what was done: report_make builds one self-contained
//! HTML page (pictures inlined, no outside files, readable on a phone)
//! from the agent's own words, captured pictures and films, and optional
//! sections the engine fills in (project overview, world digest, game
//! check, recent changes, pins, a map). report_list lists saved reports.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use voxel_api::digest::{ChangesArgs, DescribeArgs};
use voxel_api::render::{DebugView, Image};
use voxel_api::session::pins::PinStatus;
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};

use crate::image as im;
use crate::render_tools::rel;
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Widest picture kept in a report, pixels.
pub(crate) const MAX_IMAGE_W: u32 = 1000;
/// GIFs up to this size are kept as they are (they play on phones);
/// bigger ones are replaced by their first frame.
pub(crate) const MAX_GIF_BYTES: usize = 4 * 1024 * 1024;
/// Whole report file cap.
pub(crate) const MAX_REPORT_BYTES: usize = 15 * 1024 * 1024;
/// Width pictures are shrunk to when the report would pass the cap.
const SMALL_IMAGE_W: u32 = 480;
/// Biggest picture file read from disk.
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SECTIONS: usize = 40;
const MAX_IMAGES: usize = 80;
const MAX_TEXT: usize = 40_000;
const MAX_ROWS: usize = 500;
const MAX_COLS: usize = 12;

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportSection {
    pub heading: String,
    /// Plain words. A blank line starts a new paragraph; lines starting
    /// with "- " become a bullet list.
    #[serde(default)]
    pub text: String,
    /// Pictures and films to show: project-relative paths of PNG, GIF or
    /// JPEG files (render, record and play_record results).
    #[serde(default)]
    pub images: Vec<String>,
    /// A table: the first row is the header. Cells may be text, numbers
    /// or true/false (shown as a tick or a cross).
    #[serde(default)]
    pub table: Vec<Vec<Value>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportInclude {
    /// The project at a glance: worlds, assets, tests, notes, warnings.
    #[serde(default)]
    pub overview: bool,
    /// What is in the open world: size, materials, entities, a small map
    /// of letters, the world's own warnings.
    #[serde(default)]
    pub world_describe: bool,
    /// Run game_check on the open world (bot players play it) and show
    /// every check as pass or fail, with suggestions. Takes a while.
    #[serde(default)]
    pub game_check: bool,
    /// List the open world's changes after this journal entry (an edit
    /// result's seq or world_changes' next_since from the session start).
    #[serde(default)]
    pub changes_since: Option<u64>,
    /// The owner's pins in the open world, open and done, with replies.
    #[serde(default)]
    pub pins: bool,
    /// A top-down picture of the open world (needs a GPU renderer;
    /// skipped with a note when headless).
    #[serde(default)]
    pub map: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportArgs {
    /// Page title, e.g. "Castle level: the drawbridge works".
    pub title: String,
    /// What you did and what to look at, in plain words for a person who
    /// is not a programmer. Shown first.
    pub summary: String,
    /// File name, .voxel/reports/<name>.html (a-z, 0-9, - and _).
    /// Default: made from the title. An existing report of that name is
    /// replaced.
    #[serde(default)]
    pub name: Option<String>,
    /// Your sections, in order, after the summary.
    #[serde(default)]
    pub sections: Vec<ReportSection>,
    /// Sections the engine fills in, after yours.
    #[serde(default)]
    pub include: ReportInclude,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReportMade {
    /// The HTML file, relative to the project folder. Give this file to
    /// the person: it opens in any browser, on a phone too.
    pub path: String,
    /// Full path on this machine.
    pub full_path: String,
    pub bytes: usize,
    /// Section headings, in order.
    pub sections: Vec<String>,
    /// Pictures and films inlined.
    pub images: usize,
    /// What was shrunk, replaced or left out, and why.
    pub notes: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReportLine {
    pub name: String,
    pub path: String,
    pub title: String,
    pub bytes: u64,
    /// Seconds since 1970 (UTC) of the last write.
    pub modified_unix: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReportListing {
    /// Newest first.
    pub reports: Vec<ReportLine>,
    pub notes: Vec<String>,
}

// ------------------------------------------------------------ pictures

/// A picture ready to inline.
#[derive(Debug, Clone)]
pub(crate) struct Inlined {
    pub mime: &'static str,
    pub data: Vec<u8>,
    /// 0 when not known (JPEG).
    pub width: u32,
    pub height: u32,
    pub note: Option<String>,
}

impl Inlined {
    /// Bytes this takes in the page (base64).
    fn page_bytes(&self) -> usize {
        self.data.len().div_ceil(3) * 4 + 200
    }
}

fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else {
        None
    }
}

fn png_of(img: &Image, max_w: u32) -> ApiResult<(Vec<u8>, u32, u32)> {
    let small = im::fit(img, max_w, u32::MAX);
    Ok((im::encode_png(&small)?, small.width, small.height))
}

/// Make a picture fit a report: PNGs wider than `max_w` are scaled down,
/// GIFs are kept as they are up to `gif_max` bytes (else their first frame,
/// scaled), JPEGs are kept as they are.
pub(crate) fn inline_image(bytes: &[u8], max_w: u32, gif_max: usize) -> ApiResult<Inlined> {
    match kind_of(bytes) {
        Some("image/png") => {
            let img = im::decode_png(bytes)?;
            if img.width <= max_w {
                return Ok(Inlined {
                    mime: "image/png",
                    data: bytes.to_vec(),
                    width: img.width,
                    height: img.height,
                    note: None,
                });
            }
            let (data, w, h) = png_of(&img, max_w)?;
            Ok(Inlined {
                mime: "image/png",
                data,
                width: w,
                height: h,
                note: Some(format!("scaled from {}x{} to {w}x{h}", img.width, img.height)),
            })
        }
        Some("image/gif") => {
            let (gw, gh) = gif_size(bytes)?;
            if bytes.len() <= gif_max && gw <= max_w.max(MAX_IMAGE_W) * 2 {
                return Ok(Inlined {
                    mime: "image/gif",
                    data: bytes.to_vec(),
                    width: gw,
                    height: gh,
                    note: None,
                });
            }
            let first = gif_first_frame(bytes)?;
            let (data, w, h) = png_of(&first, max_w)?;
            Ok(Inlined {
                mime: "image/png",
                data,
                width: w,
                height: h,
                note: Some(format!(
                    "film of {:.1} MB ({gw}x{gh}) too big to inline: showing its first frame",
                    bytes.len() as f64 / 1048576.0
                )),
            })
        }
        Some(mime) => Ok(Inlined {
            mime,
            data: bytes.to_vec(),
            width: 0,
            height: 0,
            note: None,
        }),
        None => Err(ApiError::invalid("images", "not a PNG, GIF or JPEG file")),
    }
}

fn gif_err(why: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, format!("not a readable GIF: {why}"))
}

fn gif_size(b: &[u8]) -> ApiResult<(u32, u32)> {
    if b.len() < 13 {
        return Err(gif_err("too short"));
    }
    Ok((u16::from_le_bytes([b[6], b[7]]) as u32, u16::from_le_bytes([b[8], b[9]]) as u32))
}

/// The first frame of a GIF on its logical screen (transparent where the
/// frame does not cover it).
pub(crate) fn gif_first_frame(b: &[u8]) -> ApiResult<Image> {
    let (w, h) = gif_size(b)?;
    if w == 0 || h == 0 {
        return Err(gif_err("empty screen"));
    }
    let byte = |i: usize| b.get(i).copied().ok_or_else(|| gif_err("cut short"));
    let u16_at = |i: usize| -> ApiResult<u32> { Ok(u16::from_le_bytes([byte(i)?, byte(i + 1)?]) as u32) };
    let packed = b[10];
    let mut i = 13;
    let mut global: &[u8] = &[];
    if packed & 0x80 != 0 {
        let n = 3 * (1usize << ((packed & 7) + 1));
        global = b.get(i..i + n).ok_or_else(|| gif_err("cut short"))?;
        i += n;
    }
    let mut transparent: Option<u8> = None;
    let skip_blocks = |mut i: usize| -> ApiResult<usize> {
        loop {
            let n = byte(i)? as usize;
            i += 1;
            if n == 0 {
                return Ok(i);
            }
            i += n;
        }
    };
    loop {
        match byte(i)? {
            0x21 => {
                let label = byte(i + 1)?;
                if label == 0xF9 && byte(i + 2)? == 4 && byte(i + 3)? & 1 != 0 {
                    transparent = Some(byte(i + 6)?);
                }
                i = skip_blocks(i + 2)?;
            }
            0x2C => {
                let (x0, y0, fw, fh) = (u16_at(i + 1)?, u16_at(i + 3)?, u16_at(i + 5)?, u16_at(i + 7)?);
                let p = byte(i + 9)?;
                i += 10;
                let mut palette = global;
                if p & 0x80 != 0 {
                    let n = 3 * (1usize << ((p & 7) + 1));
                    palette = b.get(i..i + n).ok_or_else(|| gif_err("cut short"))?;
                    i += n;
                }
                let interlaced = p & 0x40 != 0;
                let min_code = byte(i)?;
                if !(2..=11).contains(&min_code) {
                    return Err(gif_err("bad LZW code size"));
                }
                i += 1;
                let mut lzw = Vec::new();
                loop {
                    let n = byte(i)? as usize;
                    i += 1;
                    if n == 0 {
                        break;
                    }
                    lzw.extend_from_slice(b.get(i..i + n).ok_or_else(|| gif_err("cut short"))?);
                    i += n;
                }
                let mut dec = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, min_code);
                let mut idx = Vec::with_capacity((fw * fh) as usize);
                let r = dec.into_stream(&mut idx).decode_all(&lzw[..]);
                if idx.is_empty()
                    && let Err(e) = r.status
                {
                    return Err(gif_err(&e.to_string()));
                }
                idx.resize((fw * fh) as usize, 0);
                // Row order of an interlaced frame.
                let rows: Vec<u32> = if interlaced {
                    [(0, 8), (4, 8), (2, 4), (1, 2)]
                        .iter()
                        .flat_map(|&(s, st)| (s..fh).step_by(st))
                        .collect()
                } else {
                    (0..fh).collect()
                };
                let mut out = Image {
                    width: w,
                    height: h,
                    rgba: vec![0; (w * h * 4) as usize],
                };
                for (src_row, &y) in rows.iter().enumerate() {
                    for x in 0..fw {
                        let (cx, cy) = (x0 + x, y0 + y);
                        if cx >= w || cy >= h {
                            continue;
                        }
                        let k = idx[src_row * fw as usize + x as usize];
                        if Some(k) == transparent {
                            continue;
                        }
                        let c = palette.get(k as usize * 3..k as usize * 3 + 3).unwrap_or(&[0, 0, 0]);
                        let o = ((cy * w + cx) * 4) as usize;
                        out.rgba[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                }
                return Ok(out);
            }
            0x3B => return Err(gif_err("no frames")),
            _ => return Err(gif_err("unknown block")),
        }
    }
}

// ------------------------------------------------------------------ html

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

/// Plain text as paragraphs and bullet lists.
fn prose(text: &str) -> String {
    let mut o = String::new();
    for block in text.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let mut para: Vec<&str> = Vec::new();
        let mut list: Vec<&str> = Vec::new();
        let flush_para = |o: &mut String, para: &mut Vec<&str>| {
            if !para.is_empty() {
                let _ = write!(o, "<p>{}</p>", para.iter().map(|l| esc(l.trim())).collect::<Vec<_>>().join("<br>"));
                para.clear();
            }
        };
        let flush_list = |o: &mut String, list: &mut Vec<&str>| {
            if !list.is_empty() {
                o.push_str("<ul>");
                for l in list.iter() {
                    let _ = write!(o, "<li>{}</li>", esc(l));
                }
                o.push_str("</ul>");
                list.clear();
            }
        };
        for l in lines {
            let t = l.trim_start();
            if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                flush_para(&mut o, &mut para);
                list.push(item.trim());
            } else {
                flush_list(&mut o, &mut list);
                para.push(l);
            }
        }
        flush_para(&mut o, &mut para);
        flush_list(&mut o, &mut list);
    }
    o
}

fn cell(v: &Value) -> String {
    match v {
        Value::Bool(true) => "<span class=\"ok\">&#10003; yes</span>".into(),
        Value::Bool(false) => "<span class=\"bad\">&#10007; no</span>".into(),
        Value::Null => String::new(),
        Value::String(s) => match s.as_str() {
            "PASS" | "pass" | "passed" => "<span class=\"ok\">&#10003; pass</span>".into(),
            "FAIL" | "fail" | "failed" => "<span class=\"bad\">&#10007; fail</span>".into(),
            _ => esc(s),
        },
        Value::Number(n) => esc(&n.to_string()),
        other => esc(&other.to_string()),
    }
}

fn table_html(rows: &[Vec<Value>]) -> String {
    let Some((head, body)) = rows.split_first() else {
        return String::new();
    };
    let mut o = String::from("<div class=\"tw\"><table><thead><tr>");
    for h in head {
        let _ = write!(o, "<th>{}</th>", cell(h));
    }
    o.push_str("</tr></thead><tbody>");
    for r in body {
        o.push_str("<tr>");
        for c in r {
            let _ = write!(o, "<td>{}</td>", cell(c));
        }
        o.push_str("</tr>");
    }
    o.push_str("</tbody></table></div>");
    o
}

fn s(v: impl Into<String>) -> Value {
    Value::String(v.into())
}

const CSS: &str = r#":root{color-scheme:light dark;--bg:#f7f7f5;--fg:#1d1d1f;--muted:#6b6b70;--card:#fff;--line:#e2e2e0;--ok:#1a7f37;--bad:#c62828;--accent:#3157d5}
@media (prefers-color-scheme:dark){:root{--bg:#141416;--fg:#ececef;--muted:#9a9aa2;--card:#1e1e22;--line:#33333a;--ok:#4cc26a;--bad:#ff6b6b;--accent:#8aa6ff}}
*{box-sizing:border-box}html{-webkit-text-size-adjust:100%}
body{margin:0;background:var(--bg);color:var(--fg);font:17px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,Helvetica,Arial,sans-serif}
main{max-width:760px;margin:0 auto;padding:16px 14px 48px}
h1{font-size:1.6em;line-height:1.2;margin:.4em 0 .2em}h2{font-size:1.25em;margin:0 0 .5em}
.meta{color:var(--muted);font-size:.85em;margin-bottom:1em}
section{background:var(--card);border:1px solid var(--line);border-radius:14px;padding:14px 14px 6px;margin:14px 0;overflow:hidden}
.summary{border-left:4px solid var(--accent)}
p,ul{margin:0 0 .8em}ul{padding-left:1.2em}
figure{margin:0 0 12px}img{display:block;max-width:100%;height:auto;border-radius:8px;background:var(--line)}
figcaption{color:var(--muted);font-size:.8em;margin-top:4px;word-break:break-all}
.tw{overflow-x:auto;-webkit-overflow-scrolling:touch;margin:0 0 12px}
table{border-collapse:collapse;font-size:.88em;min-width:100%}th,td{text-align:left;padding:6px 8px;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--muted);font-weight:600;white-space:nowrap}
.ok{color:var(--ok);font-weight:600}.bad{color:var(--bad);font-weight:600}
.badge{display:inline-block;padding:2px 10px;border-radius:99px;font-weight:700;color:#fff}.badge.ok{background:var(--ok)}.badge.bad{background:var(--bad)}
pre{font:12px/1.25 ui-monospace,Menlo,Consolas,monospace;overflow-x:auto;background:var(--bg);padding:8px;border-radius:8px}
nav ol{margin:0;padding-left:1.3em}nav a{color:var(--accent);text-decoration:none}
.note{color:var(--muted);font-size:.85em}
"#;

/// One section of the page before pictures are inlined.
struct Part {
    heading: String,
    /// HTML before the pictures.
    body: String,
    /// (project-relative path, caption) of pictures to inline.
    images: Vec<(String, String)>,
    /// HTML after the pictures.
    after: String,
}

impl Part {
    fn new(heading: impl Into<String>) -> Self {
        Part {
            heading: heading.into(),
            body: String::new(),
            images: Vec::new(),
            after: String::new(),
        }
    }
}

/// Load, shrink and inline every picture, keeping the page under `cap`.
/// Returns the figure HTML per part and the number inlined.
fn inline_all(root: &Path, parts: &[Part], text_bytes: usize, cap: usize, notes: &mut Vec<String>) -> (Vec<String>, usize) {
    let mut loaded: Vec<Vec<(String, Option<Inlined>)>> = Vec::new();
    for p in parts {
        let mut v = Vec::new();
        for (path, caption) in &p.images {
            let got = load_picture(root, path).and_then(|b| inline_image(&b, MAX_IMAGE_W, MAX_GIF_BYTES));
            match got {
                Ok(i) => {
                    if let Some(n) = &i.note {
                        notes.push(format!("{path}: {n}"));
                    }
                    v.push((caption.clone(), Some(i)));
                }
                Err(e) => {
                    notes.push(format!("{path}: left out ({})", e.message));
                    v.push((format!("{caption} (could not be included: {})", e.message), None));
                }
            }
        }
        loaded.push(v);
    }
    // Over the cap: shrink the biggest pictures first, then leave out.
    let total = |l: &Vec<Vec<(String, Option<Inlined>)>>| -> usize {
        text_bytes
            + l.iter()
                .flatten()
                .filter_map(|(_, i)| i.as_ref())
                .map(Inlined::page_bytes)
                .sum::<usize>()
    };
    while total(&loaded) > cap {
        let mut biggest: Option<(usize, usize, usize)> = None;
        for (pi, v) in loaded.iter().enumerate() {
            for (ii, (_, i)) in v.iter().enumerate() {
                if let Some(i) = i {
                    let small = i.mime == "image/png" && i.width > 0 && i.width <= SMALL_IMAGE_W;
                    let size = i.page_bytes();
                    // Prefer pictures that can still shrink.
                    let key = if small { size / 4 } else { size };
                    if biggest.is_none_or(|b| key > b.2) {
                        biggest = Some((pi, ii, key));
                    }
                }
            }
        }
        let Some((pi, ii, _)) = biggest else { break };
        let (caption, slot) = &mut loaded[pi][ii];
        let cur = slot.take().expect("picked a present picture");
        let shrunk = if cur.mime == "image/png" && cur.width > SMALL_IMAGE_W {
            im::decode_png(&cur.data).ok().and_then(|img| png_of(&img, SMALL_IMAGE_W).ok())
        } else if cur.mime == "image/gif" {
            gif_first_frame(&cur.data).ok().and_then(|img| png_of(&img, SMALL_IMAGE_W).ok())
        } else {
            None
        };
        match shrunk {
            Some((data, w, h)) if data.len() < cur.data.len() => {
                notes.push(format!(
                    "{caption}: made smaller ({w}x{h}) to keep the report under {} MB",
                    cap / 1048576
                ));
                *slot = Some(Inlined {
                    mime: "image/png",
                    data,
                    width: w,
                    height: h,
                    note: None,
                });
            }
            _ => {
                notes.push(format!("{caption}: left out to keep the report under {} MB", cap / 1048576));
                *caption = format!("{caption} (left out: the report would be too big)");
            }
        }
    }
    let mut count = 0;
    let html = loaded
        .into_iter()
        .map(|v| {
            let mut o = String::new();
            for (caption, i) in v {
                o.push_str("<figure>");
                if let Some(i) = i {
                    count += 1;
                    let dims = if i.width > 0 {
                        format!(" width=\"{}\" height=\"{}\"", i.width, i.height)
                    } else {
                        String::new()
                    };
                    let _ = write!(
                        o,
                        "<img loading=\"lazy\" alt=\"{}\"{dims} src=\"data:{};base64,{}\">",
                        esc(&caption),
                        i.mime,
                        base64::engine::general_purpose::STANDARD.encode(&i.data)
                    );
                }
                let _ = write!(o, "<figcaption>{}</figcaption></figure>", esc(&caption));
            }
            o
        })
        .collect();
    (html, count)
}

fn load_picture(root: &Path, p: &str) -> ApiResult<Vec<u8>> {
    let full = voxel_project::fsutil::resolve_inside(root, p).map_err(|e| ApiError::from(e).with_field("images"))?;
    let meta = std::fs::metadata(&full).map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{p}: {e}")))?;
    if meta.len() > MAX_SOURCE_BYTES {
        return Err(ApiError::invalid(
            "images",
            format!("{p} is over {} MB", MAX_SOURCE_BYTES / 1048576),
        ));
    }
    std::fs::read(&full).map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{p}: {e}")))
}

fn page(title: &str, meta: &str, parts: &[Part], figures: &[String]) -> String {
    let mut o = String::with_capacity(64 * 1024);
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{}</title><style>{CSS}</style></head><body><main>\n<h1>{}</h1><div class=\"meta\">{}</div>\n",
        esc(title),
        esc(title),
        esc(meta)
    );
    if parts.len() > 3 {
        o.push_str("<nav><section><h2>On this page</h2><ol>");
        for (i, p) in parts.iter().enumerate() {
            let _ = write!(o, "<li><a href=\"#s{i}\">{}</a></li>", esc(&p.heading));
        }
        o.push_str("</ol></section></nav>\n");
    }
    for (i, p) in parts.iter().enumerate() {
        let class = if i == 0 { " class=\"summary\"" } else { "" };
        let _ = write!(o, "<section id=\"s{i}\"{class}><h2>{}</h2>", esc(&p.heading));
        o.push_str(&p.body);
        o.push_str(figures.get(i).map(String::as_str).unwrap_or(""));
        o.push_str(&p.after);
        o.push_str("</section>\n");
    }
    o.push_str(
        "<p class=\"note\">Made by Cubiq's report_make. Everything is inside this one file: it works offline.</p></main></body></html>\n",
    );
    o
}

fn slug(title: &str) -> String {
    let mut o = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            o.push(c);
        } else if !o.ends_with('-') && !o.is_empty() {
            o.push('-');
        }
    }
    let mut o: String = o.trim_end_matches('-').chars().take(48).collect();
    o = o.trim_end_matches('-').to_string();
    if o.is_empty() { "report".into() } else { o }
}

fn validate(a: &ReportArgs) -> ApiResult<()> {
    if a.title.trim().is_empty() || a.title.len() > 200 {
        return Err(ApiError::invalid("title", "1 to 200 characters"));
    }
    if a.summary.trim().is_empty() || a.summary.len() > MAX_TEXT {
        return Err(ApiError::invalid("summary", format!("1 to {MAX_TEXT} characters of plain words")));
    }
    if let Some(n) = &a.name {
        voxel_project::validate_name("report", n).map_err(|e| ApiError::from(e).with_field("name"))?;
    }
    if a.sections.len() > MAX_SECTIONS {
        return Err(ApiError::invalid("sections", format!("at most {MAX_SECTIONS}")));
    }
    let mut images = 0;
    for (i, s) in a.sections.iter().enumerate() {
        let f = |w: &str| format!("sections[{i}].{w}");
        if s.heading.trim().is_empty() || s.heading.len() > 200 {
            return Err(ApiError::invalid(f("heading"), "1 to 200 characters"));
        }
        if s.text.len() > MAX_TEXT {
            return Err(ApiError::invalid(f("text"), format!("at most {MAX_TEXT} characters")));
        }
        if s.table.len() > MAX_ROWS || s.table.iter().any(|r| r.len() > MAX_COLS) {
            return Err(ApiError::invalid(
                f("table"),
                format!("at most {MAX_ROWS} rows of {MAX_COLS} cells"),
            ));
        }
        images += s.images.len();
    }
    if images > MAX_IMAGES {
        return Err(ApiError::invalid(
            "sections",
            format!("at most {MAX_IMAGES} pictures in one report"),
        ));
    }
    Ok(())
}

fn fmt_v(p: [f64; 3]) -> String {
    format!("{:.0}, {:.0}, {:.0}", p[0], p[1], p[2])
}

// --------------------------------------------------------- engine parts

impl VoxelServer {
    /// The sections the engine fills in.
    async fn report_includes(&self, ct: &CancellationToken, inc: &ReportInclude, notes: &mut Vec<String>) -> ApiResult<Vec<Part>> {
        let mut parts = Vec::new();
        let world = self.session_call(|s| Ok(s.world_name().ok())).await?;
        let need_world = |what: &str, notes: &mut Vec<String>| {
            if world.is_none() {
                notes.push(format!("{what}: skipped, no world is open (world_open first)"));
                false
            } else {
                true
            }
        };
        if inc.overview {
            let f = self.session_call(|s| s.project_facts()).await?;
            let mut p = Part::new("The project at a glance");
            let mut t = format!(
                "Project \"{}\": {} world{}.",
                f.name,
                f.worlds.len(),
                if f.worlds.len() == 1 { "" } else { "s" }
            );
            if !f.description.is_empty() {
                let _ = write!(t, " {}", f.description);
            }
            p.body.push_str(&prose(&t));
            let mut rows = vec![vec![
                s("World"),
                s("Kind"),
                s("Size (m)"),
                s("Things"),
                s("Changes"),
                s("Last change"),
            ]];
            for w in &f.worlds {
                rows.push(vec![
                    s(format!("{}{}", w.name, if w.open { " (open)" } else { "" })),
                    s(if w.workshop { "workshop".to_string() } else { w.generator.clone() }),
                    s(w.size_m
                        .map(|z| format!("{:.0} x {:.0} x {:.0}", z[0], z[1], z[2]))
                        .unwrap_or_else(|| "-".into())),
                    Value::from(w.entities),
                    Value::from(w.journal_entries),
                    s(w.last_change.clone().unwrap_or_default()),
                ]);
            }
            p.body.push_str(&table_html(&rows));
            let a = &f.assets;
            let asset_rows = vec![
                vec![s("Asset"), s("Count")],
                vec![s("Prefabs (reusable models)"), Value::from(a.prefabs)],
                vec![s("Materials"), Value::from(a.materials)],
                vec![s("Scripts"), Value::from(a.scripts)],
                vec![s("Cutscenes"), Value::from(a.cutscenes)],
                vec![s("Effects"), Value::from(a.effects)],
                vec![s("Rigs"), Value::from(a.rigs)],
                vec![s("Sounds"), Value::from(a.sounds)],
                vec![s("Saved level tests"), Value::from(f.tests.len())],
                vec![s("Pins open / done"), s(format!("{} / {}", f.pins.open, f.pins.done))],
            ];
            p.body.push_str(&table_html(&asset_rows));
            if !f.warnings.is_empty() {
                p.body.push_str("<p class=\"bad\">Problems found:</p><ul>");
                for w in &f.warnings {
                    let _ = write!(p.body, "<li>{}</li>", esc(w));
                }
                p.body.push_str("</ul>");
            }
            parts.push(p);
        }
        if inc.world_describe && need_world("world_describe", notes) {
            let d = self
                .session_call(|s| s.world_describe(&DescribeArgs::default(), &Cancel::new(Some(DEFAULT_TIMEOUT))))
                .await?;
            let mut p = Part::new(format!("What is in \"{}\"", d.world));
            let mut t = format!(
                "Area x {:.0} to {:.0}, z {:.0} to {:.0} ({:.0} x {:.0} m).",
                d.area.min[0],
                d.area.max[0],
                d.area.min[1],
                d.area.max[1],
                d.area.max[0] - d.area.min[0],
                d.area.max[1] - d.area.min[1]
            );
            if let Some(c) = &d.content {
                let _ = write!(
                    t,
                    " Built things fill {:.0} x {:.0} x {:.0} m.",
                    c.max[0] - c.min[0],
                    c.max[1] - c.min[1],
                    c.max[2] - c.min[2]
                );
            }
            if let Some(g) = &d.ground {
                let _ = write!(t, " Ground from {:.0} m to {:.0} m high.", g.min, g.max);
            }
            let _ = write!(t, " {} things placed (entities).", d.entities.total);
            p.body.push_str(&prose(&t));
            if !d.materials.is_empty() {
                let mut rows = vec![vec![s("Material"), s("Share")]];
                for m in d.materials.iter().take(8) {
                    rows.push(vec![s(m.name.clone()), s(format!("{:.0}%", m.share * 100.0))]);
                }
                p.body.push_str(&table_html(&rows));
            }
            if !d.entities.by_kind.is_empty() {
                let mut rows = vec![vec![s("Kind of thing"), s("How many")]];
                for (k, g) in &d.entities.by_kind {
                    rows.push(vec![s(k.clone()), Value::from(g.count)]);
                }
                p.body.push_str(&table_html(&rows));
            }
            if !d.grid.top.is_empty() {
                let _ = write!(
                    p.body,
                    "<p class=\"note\">Seen from above (one letter per {:.0} m square, top row is the far side):</p><pre>{}</pre><p class=\"note\">{}</p>",
                    d.grid.cell,
                    esc(&d.grid.top.join("\n")),
                    esc(&d.grid.legend.join(", "))
                );
            }
            if !d.notes.is_empty() {
                p.body.push_str("<p>Things worth a look:</p><ul>");
                for n in &d.notes {
                    let _ = write!(p.body, "<li>{}</li>", esc(n));
                }
                p.body.push_str("</ul>");
            }
            parts.push(p);
        }
        if let Some(since) = inc.changes_since
            && need_world("changes_since", notes)
        {
            let args = ChangesArgs {
                since: Some(since),
                max_entries: Some(100),
                ..Default::default()
            };
            let c = self.session_call(move |s| s.world_changes(&args)).await?;
            let mut p = Part::new("What changed");
            let mut t = format!("{} change{} since entry {}", c.total, if c.total == 1 { "" } else { "s" }, c.since);
            let who: Vec<String> = c.by_author.iter().map(|a| format!("{} ({} edits)", a.author, a.edits)).collect();
            if !who.is_empty() {
                let _ = write!(t, ", by {}", who.join(", "));
            }
            t.push('.');
            p.body.push_str(&prose(&t));
            if !c.entries.is_empty() {
                let mut rows = vec![vec![s("#"), s("Who"), s("When"), s("What")]];
                for e in &c.entries {
                    let mut what = e.label.clone().unwrap_or_else(|| e.kind.clone());
                    if e.kind != "edit" && e.label.is_some() {
                        what = format!("{}: {what}", e.kind);
                    }
                    if !e.materials.is_empty() {
                        let _ = write!(what, " [{}]", e.materials.join(", "));
                    }
                    if e.active == Some(false) {
                        what.push_str(" (undone)");
                    }
                    rows.push(vec![Value::from(e.seq), s(e.author.clone()), s(e.time.clone()), s(what)]);
                }
                p.body.push_str(&table_html(&rows));
            }
            for n in &c.notes {
                let _ = write!(p.body, "<p class=\"note\">{}</p>", esc(n));
            }
            parts.push(p);
        }
        if inc.pins && need_world("pins", notes) {
            let pins = self.session_call(|s| s.pin_list()).await?;
            let mut p = Part::new("Your pins");
            if pins.is_empty() {
                p.body.push_str("<p>No pins in this world.</p>");
            } else {
                let open = pins.iter().filter(|x| x.status == PinStatus::Open).count();
                p.body.push_str(&prose(&format!("{open} still open, {} done.", pins.len() - open)));
                let mut rows = vec![vec![s("Pin"), s("Status"), s("Your note"), s("Reply")]];
                let mut sorted: Vec<_> = pins.iter().collect();
                sorted.sort_by_key(|x| (x.status != PinStatus::Open, x.id));
                for x in sorted {
                    let reply = if x.reply.is_empty() {
                        String::new()
                    } else {
                        format!("{} ({})", x.reply, x.reply_author)
                    };
                    rows.push(vec![
                        s(format!("#{}", x.id)),
                        s(if x.status == PinStatus::Open { "open" } else { "done" }),
                        s(x.text.clone()),
                        s(reply),
                    ]);
                }
                p.body.push_str(&table_html(&rows));
            }
            parts.push(p);
        }
        if inc.map && need_world("map", notes) {
            if self.renderer_opt().is_none() {
                notes.push("map: skipped, no GPU renderer is attached to this server (headless); add a render_map picture as a section image instead when one is available".into());
            } else {
                let d = self
                    .session_call(|s| s.world_describe(&DescribeArgs::default(), &Cancel::new(Some(DEFAULT_TIMEOUT))))
                    .await?;
                let center = [(d.area.min[0] + d.area.max[0]) / 2.0, (d.area.min[1] + d.area.max[1]) / 2.0];
                let size = (d.area.max[0] - d.area.min[0])
                    .max(d.area.max[1] - d.area.min[1])
                    .clamp(8.0, 2000.0);
                let args = crate::render_tools::RenderMapArgs {
                    center,
                    size,
                    resolution: 1000,
                    view: DebugView::default(),
                    grid: true,
                };
                match self.render_map(ct.clone(), Parameters(args)).await {
                    Ok(r) => {
                        let path = r.structured_content.as_ref().and_then(|v| v["path"].as_str()).map(str::to_string);
                        match path {
                            Some(path) => {
                                let mut p = Part::new("Map from above");
                                p.body.push_str(&prose(&format!(
                                    "Up is north (-z), right is east (+x). The grid shows metres; the map covers {size:.0} m around ({}).",
                                    fmt_v([center[0], 0.0, center[1]])
                                )));
                                p.images.push((path, "Top-down map".into()));
                                parts.push(p);
                            }
                            None => notes.push("map: the renderer gave no picture".into()),
                        }
                    }
                    Err(e) => notes.push(format!("map: skipped ({})", e.0.message)),
                }
            }
        }
        if inc.game_check && need_world("game_check", notes) {
            let before = world.clone();
            let r = self
                .game_check_inner(ct.clone(), crate::gamecheck_tools::GameCheckArgs::default())
                .await;
            self.reopen(before).await;
            match r {
                Ok(g) => {
                    let mut p = Part::new("Does the game work?");
                    let _ = write!(
                        p.body,
                        "<p><span class=\"badge {}\">{}</span></p>",
                        if g.passed { "ok" } else { "bad" },
                        if g.passed { "PASSED" } else { "NEEDS WORK" }
                    );
                    p.body.push_str(&prose(&g.summary));
                    let mut rows = vec![vec![s("Check"), s("Result"), s("Details")]];
                    for c in &g.checks {
                        let res = if c.passed {
                            s("pass")
                        } else if c.level == "error" {
                            s("fail")
                        } else {
                            s(format!("{} (not blocking)", c.level))
                        };
                        rows.push(vec![s(c.name.clone()), res, s(c.detail.clone())]);
                    }
                    p.body.push_str(&table_html(&rows));
                    if !g.suggestions.is_empty() {
                        p.body.push_str("<p>What to change next:</p><ul>");
                        for x in &g.suggestions {
                            let _ = write!(p.body, "<li>{}</li>", esc(x));
                        }
                        p.body.push_str("</ul>");
                    }
                    parts.push(p);
                }
                Err(e) => notes.push(format!("game_check: could not run ({})", e.message)),
            }
        }
        Ok(parts)
    }
}

#[tool_router(router = report_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Show the person your work: builds ONE self-contained HTML page (pictures and GIF films inlined, no outside files, readable on a phone, light and dark) at .voxel/reports/<name>.html. Give it a `title`, a plain-words `summary` (what you did, what to look at; the person is not a programmer), your `sections` [{heading, text, images: [project paths of render/record PNG or GIF files], table: [[header...], [row...]]}], and `include` sections the engine fills in: {overview, world_describe, game_check (runs it: pass/fail per check), changes_since: <journal seq>, pins (open and done with replies), map (needs a GPU)}. Pictures are scaled to 1000 px; GIFs over 4 MB become their first frame; the file stays under 15 MB. Make one at the end of every session and give the person the file. Example: {\"title\": \"Level 1: bridge fixed\", \"summary\": \"The bridge no longer drops players.\", \"sections\": [{\"heading\": \"Before and after\", \"images\": [\".voxel/renders/123-view.png\"]}], \"include\": {\"changes_since\": 40, \"game_check\": true}}.",
        annotations(read_only_hint = false)
    )]
    async fn report_make(&self, ct: CancellationToken, Parameters(a): Parameters<ReportArgs>) -> Result<Json<ReportMade>, ToolError> {
        let go = async {
            validate(&a)?;
            let (root, dir, project, world) = self
                .session_call(|s| {
                    let root = s.project_root()?;
                    let dir = s.output_dir("reports")?;
                    let project = s.project_facts().map(|f| f.name).unwrap_or_default();
                    Ok((root, dir, project, s.world_name().ok()))
                })
                .await?;
            let name = a.name.clone().unwrap_or_else(|| slug(&a.title));
            let mut notes = Vec::new();
            let mut parts = Vec::new();
            let mut summary = Part::new("Summary");
            summary.body = prose(&a.summary);
            parts.push(summary);
            for sec in &a.sections {
                let mut p = Part::new(sec.heading.trim());
                p.body = prose(&sec.text);
                p.images = sec.images.iter().map(|i| (i.clone(), i.clone())).collect();
                p.after = table_html(&sec.table);
                parts.push(p);
            }
            parts.extend(self.report_includes(&ct, &a.include, &mut notes).await?);
            let mut meta = voxel_project::project::now_rfc3339().replace('T', " ").replace('Z', " UTC");
            if !project.is_empty() {
                let _ = write!(meta, " · project {project}");
            }
            if let Some(w) = &world {
                let _ = write!(meta, " · world {w}");
            }
            let text_bytes = page(&a.title, &meta, &parts, &[]).len();
            if text_bytes > MAX_REPORT_BYTES {
                return Err(ApiError::invalid("sections", "the text alone is over the report size cap"));
            }
            let root2 = root.clone();
            let parts_ref = std::sync::Arc::new(parts);
            let p2 = parts_ref.clone();
            let (figures, images, notes) = tokio::task::spawn_blocking(move || {
                let mut notes = notes;
                let (f, n) = inline_all(&root2, &p2, text_bytes, MAX_REPORT_BYTES, &mut notes);
                (f, n, notes)
            })
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?;
            let html = page(&a.title, &meta, &parts_ref, &figures);
            let path: PathBuf = dir.join(format!("{name}.html"));
            voxel_project::fsutil::atomic_write(&path, html.as_bytes())?;
            Ok(ReportMade {
                path: rel(&root, &path),
                full_path: path.display().to_string(),
                bytes: html.len(),
                sections: parts_ref.iter().map(|p| p.heading.clone()).collect(),
                images,
                notes,
            })
        };
        go.await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "The reports made with report_make in this project (.voxel/reports/*.html), newest first: name, project-relative path, title, size and time. Give the person the newest one when they ask what was done.",
        annotations(read_only_hint = true)
    )]
    async fn report_list(&self) -> Result<Json<ReportListing>, ToolError> {
        let go = async {
            let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("reports")?))).await?;
            tokio::task::spawn_blocking(move || {
                let mut reports = Vec::new();
                for e in std::fs::read_dir(&dir)
                    .map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?
                    .flatten()
                {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) != Some("html") {
                        continue;
                    }
                    let Ok(meta) = e.metadata() else { continue };
                    let head = {
                        use std::io::Read;
                        let mut buf = vec![0; 8192];
                        let n = std::fs::File::open(&p).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
                        String::from_utf8_lossy(&buf[..n]).into_owned()
                    };
                    let title = head
                        .split_once("<title>")
                        .and_then(|(_, r)| r.split_once("</title>"))
                        .map(|(t, _)| {
                            t.replace("&amp;", "&")
                                .replace("&lt;", "<")
                                .replace("&gt;", ">")
                                .replace("&quot;", "\"")
                                .replace("&#39;", "'")
                        })
                        .unwrap_or_default();
                    reports.push(ReportLine {
                        name: p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                        path: rel(&root, &p),
                        title,
                        bytes: meta.len(),
                        modified_unix: meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                    });
                }
                reports.sort_by(|a, b| b.modified_unix.cmp(&a.modified_unix).then(a.name.cmp(&b.name)));
                let notes = if reports.is_empty() {
                    vec!["no reports yet: report_make {title, summary, ...} makes one".into()]
                } else {
                    Vec::new()
                };
                Ok(ReportListing { reports, notes })
            })
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
        };
        go.await.map(Json).map_err(ToolError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: u32, h: u32) -> Image {
        let mut img = im::blank(w, h, [20, 40, 200]);
        im::fill_rect(&mut img, 0, 0, (w / 2) as i32, (h / 2) as i32, [250, 200, 10], 1.0);
        img
    }

    #[test]
    fn png_is_scaled_to_fit() {
        let big = im::encode_png(&checker(2400, 1200)).unwrap();
        let i = inline_image(&big, MAX_IMAGE_W, MAX_GIF_BYTES).unwrap();
        assert_eq!(i.mime, "image/png");
        assert_eq!((i.width, i.height), (1000, 500));
        assert!(i.note.as_deref().unwrap().contains("scaled"));
        let back = im::decode_png(&i.data).unwrap();
        assert_eq!((back.width, back.height), (1000, 500));
        // Small pictures are kept byte for byte.
        let small = im::encode_png(&checker(300, 200)).unwrap();
        let j = inline_image(&small, MAX_IMAGE_W, MAX_GIF_BYTES).unwrap();
        assert_eq!(j.data, small);
        assert!(j.note.is_none());
        assert!(inline_image(b"hello", MAX_IMAGE_W, MAX_GIF_BYTES).is_err());
    }

    #[test]
    fn gif_kept_or_first_frame() {
        let a = checker(64, 48);
        let b = im::blank(64, 48, [0, 255, 0]);
        let gif = im::encode_gif(&[im::GifFrame { image: &a, delay_cs: 10 }, im::GifFrame { image: &b, delay_cs: 10 }]).unwrap();
        let kept = inline_image(&gif, MAX_IMAGE_W, MAX_GIF_BYTES).unwrap();
        assert_eq!(kept.mime, "image/gif");
        assert_eq!(kept.data, gif);
        assert_eq!((kept.width, kept.height), (64, 48));
        // Over the GIF cap: the first frame as a PNG.
        let first = inline_image(&gif, MAX_IMAGE_W, 10).unwrap();
        assert_eq!(first.mime, "image/png");
        let img = im::decode_png(&first.data).unwrap();
        assert_eq!((img.width, img.height), (64, 48));
        let px = |x: u32, y: u32| {
            let o = ((y * 64 + x) * 4) as usize;
            [img.rgba[o], img.rgba[o + 1], img.rgba[o + 2]]
        };
        let near = |p: [u8; 3], q: [u8; 3]| p.iter().zip(q).all(|(a, b)| (*a as i32 - b as i32).abs() < 24);
        assert!(near(px(5, 5), [250, 200, 10]), "{:?}", px(5, 5));
        assert!(near(px(60, 40), [20, 40, 200]), "{:?}", px(60, 40));
    }

    #[test]
    fn report_stays_under_the_cap() {
        let d = tempfile::tempdir().unwrap();
        // A noisy picture that compresses badly.
        let mut img = im::blank(900, 900, [0, 0, 0]);
        let mut x: u32 = 1;
        for v in img.rgba.iter_mut() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *v = x as u8;
        }
        std::fs::write(d.path().join("noise.png"), im::encode_png(&img).unwrap()).unwrap();
        let mut p = Part::new("Pictures");
        for _ in 0..3 {
            p.images.push(("noise.png".into(), "noise".into()));
        }
        p.images.push(("missing.png".into(), "missing".into()));
        let mut notes = Vec::new();
        let cap = 4 * 1024 * 1024;
        let (figs, n) = inline_all(d.path(), &[p], 1000, cap, &mut notes);
        assert!(figs[0].len() + 1000 <= cap, "{} bytes", figs[0].len());
        assert!(n >= 1);
        assert!(notes.iter().any(|n| n.contains("missing.png")), "{notes:?}");
        assert!(
            notes.iter().any(|n| n.contains("smaller") || n.contains("left out to keep")),
            "{notes:?}"
        );
    }

    #[test]
    fn prose_and_tables_are_escaped() {
        let h = prose("Hello <b>\n- one\n- two & three\n\nNext para");
        assert!(
            h.contains("<p>Hello &lt;b&gt;</p><ul><li>one</li><li>two &amp; three</li></ul><p>Next para</p>"),
            "{h}"
        );
        let t = table_html(&[vec![s("a"), s("b")], vec![Value::from(3), Value::Bool(true)]]);
        assert!(t.contains("<th>a</th>") && t.contains("<td>3</td>") && t.contains("&#10003;"));
        assert_eq!(slug("Level 1: The Bridge!"), "level-1-the-bridge");
        assert_eq!(slug("???"), "report");
    }
}
