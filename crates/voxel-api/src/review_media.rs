//! What a review page plays: sounds as WAV, animations as the rig's voxel
//! surfaces plus a pose per frame, files as they are.

use glam::{DVec3, IVec3};
use serde_json::{Value, json};
use voxel_gen::VoxelModel;

use super::ReviewMedia;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Largest video or picture.
const MAX_FILE: usize = 24 << 20;
/// Longest clip, seconds.
const MAX_CLIP_S: f64 = 60.0;
/// Most surface rectangles of one figure.
const MAX_QUADS: usize = 150_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Sound,
    Motion,
    Picture,
}

pub struct Loaded {
    pub shown: Shown,
    /// What the page gets.
    pub page: Value,
    /// Of what is played, to notice changes.
    pub hash: String,
    /// Sounds only.
    pub samples: Vec<f32>,
}

impl Loaded {
    pub fn kind(&self) -> &'static str {
        match self.shown {
            Shown::Motion => "animation",
            Shown::Picture => "picture",
            // The same line the ears draw between an effect and a piece.
            Shown::Sound => {
                let hints = voxel_audio::hum::listen::Hints {
                    kind: voxel_audio::hum::listen::Kind::Auto,
                    tempo: None,
                    bar_beats: None,
                    looped: false,
                };
                match voxel_audio::hum::listen::listen(&self.samples, &hints).facts.kind {
                    voxel_audio::hum::listen::Kind::Music => "music",
                    _ => "sound",
                }
            }
        }
    }
}

/// An item's id when the agent gave none: the clip's or sound's name.
pub fn default_id(m: &ReviewMedia) -> Option<String> {
    let name = m.clip.clone().or_else(|| m.sound.clone()).or_else(|| {
        let stem = std::path::Path::new(m.file.as_deref()?).file_stem()?.to_str()?;
        Some(stem.to_lowercase().replace([' ', '.'], "_"))
    })?;
    voxel_project::validate_name("item", &name).is_ok().then_some(name)
}

pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() {
                A[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

fn wav(mono: &[f32]) -> ApiResult<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: voxel_audio::RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let bad = |e: hound::Error| ApiError::internal(e.to_string());
    let mut w = hound::WavWriter::new(&mut buf, spec).map_err(bad)?;
    for s in mono {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(bad)?;
    }
    w.finalize().map_err(bad)?;
    Ok(buf.into_inner())
}

fn hash_samples(x: &[f32]) -> String {
    let mut h = blake3::Hasher::new();
    for s in x {
        h.update(&s.to_le_bytes());
    }
    h.finalize().to_hex()[..16].to_string()
}

fn hex(albedo: [f32; 3]) -> String {
    let c = albedo.map(|l| {
        let l = l.clamp(0.0, 1.0);
        let s = if l <= 0.0031308 {
            l * 12.92
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    });
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// A model's visible faces merged into rectangles: seven numbers each,
/// face (0..6: -x +x -y +y -z +z), corner x y z in voxels, size along the
/// next two axes, material.
pub fn surface(m: &VoxelModel) -> Vec<i32> {
    let s = m.size();
    let at = |p: IVec3| -> u16 {
        if p.min_element() < 0 || p.x >= s.x || p.y >= s.y || p.z >= s.z {
            return 0;
        }
        match m.voxels()[(p.x + s.x * (p.y + s.y * p.z)) as usize] {
            voxel_gen::MODEL_KEEP => 0,
            v => v,
        }
    };
    let mut out = Vec::new();
    for face in 0..6 {
        let d = face / 2;
        let (u, v) = ((d + 1) % 3, (d + 2) % 3);
        let step = if face % 2 == 0 { -1 } else { 1 };
        let (nu, nv) = (s[u] as usize, s[v] as usize);
        for k in 0..s[d] {
            let mut mask = vec![0u16; nu * nv];
            for j in 0..nv {
                for i in 0..nu {
                    let mut p = IVec3::ZERO;
                    (p[d], p[u], p[v]) = (k, i as i32, j as i32);
                    let mut q = p;
                    q[d] += step;
                    if at(q) == 0 {
                        mask[i + nu * j] = at(p);
                    }
                }
            }
            for j in 0..nv {
                let mut i = 0;
                while i < nu {
                    let c = mask[i + nu * j];
                    if c == 0 {
                        i += 1;
                        continue;
                    }
                    let mut w = 1;
                    while i + w < nu && mask[i + w + nu * j] == c {
                        w += 1;
                    }
                    let mut h = 1;
                    while j + h < nv && (0..w).all(|x| mask[i + x + nu * (j + h)] == c) {
                        h += 1;
                    }
                    for y in 0..h {
                        mask[i + nu * (j + y)..i + w + nu * (j + y)].fill(0);
                    }
                    let mut p = IVec3::ZERO;
                    (p[d], p[u], p[v]) = (k + i32::from(step > 0), i as i32, j as i32);
                    out.extend([face as i32, p.x, p.y, p.z, w as i32, h as i32, c as i32]);
                    i += w;
                }
            }
        }
    }
    out
}

impl Session {
    /// Load one thing a review plays. `field` names it in errors.
    pub(super) fn review_load(&self, m: &ReviewMedia, field: &str) -> ApiResult<Loaded> {
        let at = |f: &str| if field.is_empty() { f.to_string() } else { format!("{field}.{f}") };
        let motion = m.rig.is_some() || m.clip.is_some();
        let sounds = [m.sound.is_some(), m.source.is_some(), m.file.is_some()]
            .iter()
            .filter(|x| **x)
            .count();
        if sounds > 1 || (!motion && sounds == 0) {
            return Err(ApiError::invalid(field, "give one of: sound, file, source, or rig with clip")
                .with_hint("for example {\"sound\": \"coin\"} or {\"rig\": \"player\", \"clip\": \"walk\"}"));
        }
        if !motion {
            if let Some(f) = &m.file
                && let Some(kind) = picture_type(f)
            {
                return self.review_picture(f, kind, &at("file"));
            }
            let samples = self.review_samples(m, &at)?;
            return Ok(Loaded {
                shown: Shown::Sound,
                page: json!({"type": "sound", "wav": base64(&wav(&samples)?), "len": samples.len() as f64 / voxel_audio::RATE as f64}),
                hash: hash_samples(&samples),
                samples,
            });
        }
        let (Some(rig_name), Some(clip_name)) = (&m.rig, &m.clip) else {
            return Err(ApiError::invalid(
                at(if m.rig.is_none() { "rig" } else { "clip" }),
                "an animation needs both a rig and a clip",
            )
            .with_hint("rig_list shows each rig's clips"));
        };
        let rig = self.rig_get(rig_name).map_err(|e| e.with_field(at("rig")))?;
        let clip = rig.clips.get(clip_name).ok_or_else(|| {
            let have: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
            ApiError::invalid(at("clip"), format!("rig '{rig_name}' has no clip '{clip_name}'"))
                .with_hint(format!("it has: {}", have.join(", ")))
        })?;
        if clip.length > MAX_CLIP_S {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, format!("a clip to judge is at most {MAX_CLIP_S} s")).with_field(at("clip")),
            );
        }
        let palette = self.palette();
        let mut colours: Vec<u16> = Vec::new();
        let mut parts = Vec::new();
        let mut quads = 0;
        for p in &rig.parts {
            let (_, model, voxel) = self.prefab_object(&p.model).map_err(|e| e.with_field(at("rig")))?;
            let mut q = surface(&model);
            quads += q.len() / 7;
            if quads > MAX_QUADS {
                return Err(ApiError::new(
                    ErrorCode::LimitExceeded,
                    format!("rig '{rig_name}' is too detailed to show on a page"),
                )
                .with_field(at("rig")));
            }
            for f in q.chunks_mut(7) {
                let mat = f[6] as u16;
                let i = colours.iter().position(|c| *c == mat).unwrap_or_else(|| {
                    colours.push(mat);
                    colours.len() - 1
                });
                f[6] = i as i32;
            }
            parts.push(json!({"size": model.size().to_array(), "voxel": voxel, "quads": q}));
        }
        let colours: Vec<String> = colours
            .iter()
            .map(|c| hex(palette.get(*c as usize).map_or([0.5; 3], |m| m.albedo)))
            .collect();
        let fps = if clip.length <= 12.0 { 60.0 } else { 30.0 };
        let n = (clip.length * fps).ceil() as usize;
        let round = |x: f64| (x * 1e4).round() / 1e4;
        let mut poses: Vec<f64> = Vec::with_capacity((n + 1) * parts.len() * 7);
        let (mut lo, mut hi) = (DVec3::ZERO, DVec3::ZERO);
        for i in 0..=n {
            // Just before the end: a looping clip's last moment is its first.
            let t = (i as f64 / fps).min(clip.length - 1e-6).max(0.0);
            for p in rig.pose(&rig.sample(clip, t)) {
                lo = lo.min(p.centre);
                hi = hi.max(p.centre);
                poses.extend(p.centre.to_array().map(round));
                poses.extend(p.rot.to_array().map(round));
            }
        }
        let mut page = json!({
            "type": "motion", "len": clip.length, "loop": clip.looping, "fps": fps, "frames": n + 1,
            "parts": parts, "colours": colours, "poses": poses,
            "lo": lo.to_array().map(round), "hi": hi.to_array().map(round),
        });
        let mut h = blake3::Hasher::new();
        h.update(page.to_string().as_bytes());
        if sounds == 1 {
            let x = self.review_samples(m, &at)?;
            let start = m.sound_at_s.unwrap_or(0.0);
            if !(0.0..=clip.length).contains(&start) {
                return Err(ApiError::invalid(at("sound_at_s"), format!("0 to the clip's {:.2} s", clip.length)));
            }
            h.update(hash_samples(&x).as_bytes());
            page["wav"] = json!(base64(&wav(&x)?));
            page["wav_at"] = json!(start);
        }
        Ok(Loaded {
            shown: Shown::Motion,
            page,
            hash: h.finalize().to_hex()[..16].to_string(),
            samples: Vec::new(),
        })
    }

    fn review_samples(&self, m: &ReviewMedia, at: &dyn Fn(&str) -> String) -> ApiResult<Vec<f32>> {
        if let Some(src) = &m.source {
            return Ok(self.sound_hum_render(src).map_err(|e| e.with_field(at("source")))?.1.samples);
        }
        if let Some(f) = &m.file {
            let p = self.import_path(f).map_err(|e| e.with_field(at("file")))?;
            let bytes = std::fs::read(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{f}: {e}")).with_field(at("file")))?;
            return voxel_audio::decode_audio(&bytes).map_err(|e| {
                ApiError::invalid(at("file"), e).with_hint("sounds: .wav, .ogg; videos: .mp4, .webm; pictures: .gif, .png, .jpg")
            });
        }
        let name = m.sound.as_deref().unwrap_or_default();
        let surf = m
            .material
            .as_deref()
            .map(|m| voxel_audio::Surface::parse(m).unwrap_or_else(|| voxel_audio::Surface::of_material(m)))
            .unwrap_or_default();
        if let Some(t) = self.sound_takes(name, surf.name()).first() {
            return Ok(t.to_vec());
        }
        if let Some(t) = voxel_audio::builtin(name, surf, 0) {
            return Ok(t.to_vec());
        }
        self.sound_samples(name).map(|s| s.to_vec()).map_err(|e| e.with_field(at("sound")))
    }

    fn review_picture(&self, f: &str, (kind, mime): (&str, &str), field: &str) -> ApiResult<Loaded> {
        let p = self.import_path(f).map_err(|e| e.with_field(field))?;
        let bytes = std::fs::read(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{f}: {e}")).with_field(field))?;
        if bytes.len() > MAX_FILE {
            return Err(ApiError::new(ErrorCode::LimitExceeded, format!("at most {} MB", MAX_FILE >> 20)).with_field(field));
        }
        Ok(Loaded {
            shown: Shown::Picture,
            page: json!({"type": kind, "mime": mime, "data": base64(&bytes)}),
            hash: blake3::hash(&bytes).to_hex()[..16].to_string(),
            samples: Vec::new(),
        })
    }
}

fn picture_type(f: &str) -> Option<(&'static str, &'static str)> {
    match std::path::Path::new(f).extension()?.to_str()?.to_lowercase().as_str() {
        "mp4" | "m4v" => Some(("video", "video/mp4")),
        "webm" => Some(("video", "video/webm")),
        "gif" => Some(("image", "image/gif")),
        "png" => Some(("image", "image/png")),
        "jpg" | "jpeg" => Some(("image", "image/jpeg")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads() {
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
    }

    #[test]
    fn a_box_is_six_rectangles_and_colours_split_them() {
        let m = VoxelModel::new(IVec3::new(2, 3, 4), vec![5; 24]).unwrap();
        let q = surface(&m);
        assert_eq!(q.len(), 6 * 7);
        // The surface area is right whatever the merging did.
        let area: i32 = q.chunks(7).map(|f| f[4] * f[5]).sum();
        assert_eq!(area, 2 * (2 * 3 + 3 * 4 + 2 * 4));
        let mut v = vec![5; 24];
        v[0] = 6;
        let q = surface(&VoxelModel::new(IVec3::new(2, 3, 4), v).unwrap());
        assert_eq!(q.chunks(7).map(|f| f[4] * f[5]).sum::<i32>(), area);
        assert_eq!(q.chunks(7).filter(|f| f[6] == 6).count(), 3);
    }
}
