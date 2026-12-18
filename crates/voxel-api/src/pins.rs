//! Feedback pins: notes stuck to a place in the world, saved per world in
//! `worlds/<w>/pins.toml`.
//!
//! The owner points at something in the editor and types what should
//! change; an agent reads the note together with the exact spot and the
//! camera the owner was looking through. Agents can leave notes too
//! (questions for the owner) and answer a pin when they resolve it.
//!
//! Pins are a small list, so a change rewrites the file (atomically);
//! `Event::PinsChanged` tells the editor to reload it.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Event, Session};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::render::{CameraPose, look_angles};

pub const PINS_FILE: &str = "pins.toml";
/// Most pins in one world.
pub const MAX_PINS: usize = 1000;
/// Longest note or reply, characters.
pub const MAX_PIN_TEXT: usize = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinStatus {
    /// Still to do.
    #[default]
    Open,
    /// Dealt with (see `reply`).
    Done,
}

/// A note stuck to a place in the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pin {
    /// Number shown on the marker. Never reused within a world.
    pub id: u32,
    /// The point the note is about, metres.
    pub pos: [f64; 3],
    /// Which way the surface there faces (unit length).
    pub normal: [f64; 3],
    /// What the author wants.
    pub text: String,
    /// Who wrote it: the owner's editor name, or an agent's.
    pub author: String,
    pub status: PinStatus,
    /// The world's journal entry number when the pin was placed: edits
    /// with a higher number were made after the note was written.
    pub created: u64,
    /// The answer given when it was resolved (or a progress note).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply: String,
    /// Who wrote the reply.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply_author: String,
    /// The box the note is about, [min, max] in metres, when the author
    /// selected one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<[[f64; 3]; 2]>,
    /// The level entity the note is about (see `entity_list`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// The camera the author was looking through when placing it.
    pub camera: CameraPose,
}

#[derive(Default, Serialize, Deserialize)]
struct PinsFile {
    /// Highest id ever given out, so numbers are not reused after deletes.
    #[serde(default)]
    last_id: u32,
    #[serde(default)]
    pin: Vec<Pin>,
}

/// A new pin.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinAdd {
    /// The point the note is about, metres.
    pub pos: [f64; 3],
    /// Which way the surface there faces. Default: up.
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// The note, in plain words.
    pub text: String,
    /// The view to save with it. Default: a view of the point from a few
    /// metres away.
    #[serde(default)]
    pub camera: Option<CameraPose>,
    /// A box the note is about, [min, max] in metres.
    #[serde(default)]
    pub selection: Option<[[f64; 3]; 2]>,
    /// A level entity the note is about.
    #[serde(default)]
    pub entity: Option<u32>,
}

/// Change fields of a pin; fields left out stay as they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinUpdate {
    pub id: u32,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub status: Option<PinStatus>,
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    /// "" removes the reply.
    #[serde(default)]
    pub reply: Option<String>,
}

/// A finite point inside the world's coordinate limit.
fn point(field: &str, v: [f64; 3]) -> ApiResult<DVec3> {
    crate::ops::finite3_pub(field, v)
}

fn note(field: &str, s: &str, may_be_empty: bool) -> ApiResult<String> {
    let t = s.trim();
    if t.is_empty() && !may_be_empty {
        return Err(ApiError::invalid(field, "must not be empty").with_hint("say in a sentence what should change here"));
    }
    if t.chars().count() > MAX_PIN_TEXT {
        return Err(ApiError::invalid(field, format!("at most {MAX_PIN_TEXT} characters")));
    }
    Ok(t.to_string())
}

/// A view of `pos` from a few metres off its surface, for pins placed
/// without a camera.
pub fn default_camera(pos: DVec3, normal: DVec3) -> CameraPose {
    // Out along the surface direction, then back and up a little so a
    // pin on flat ground is not seen from straight above.
    let side = if normal.y.abs() > 0.9 {
        DVec3::new(1.0, 0.0, 0.6)
    } else {
        DVec3::ZERO
    };
    let off = (normal * 4.0 + side * 3.0 + DVec3::Y * 1.5).normalize() * 6.0;
    let eye = pos + off;
    let (yaw, pitch) = look_angles(pos - eye);
    CameraPose {
        position: eye.to_array(),
        yaw_deg: yaw,
        pitch_deg: pitch.clamp(-89.0, 89.0),
        fov_deg: 70.0,
    }
}

impl Session {
    fn pins_path(&self) -> ApiResult<std::path::PathBuf> {
        let w = self.world()?.name.clone();
        Ok(self.project()?.world_dir(&w).join(PINS_FILE))
    }

    fn pins_read(&self) -> ApiResult<PinsFile> {
        let path = self.pins_path()?;
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(PinsFile::default()),
            Err(e) => return Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
        };
        let mut f: PinsFile = toml::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))?;
        f.pin.sort_by_key(|p| p.id);
        f.last_id = f.last_id.max(f.pin.last().map_or(0, |p| p.id));
        Ok(f)
    }

    fn pins_write(&mut self, f: &PinsFile) -> ApiResult<()> {
        self.writable_project()?;
        let path = self.pins_path()?;
        let text = toml::to_string(f).map_err(|e| ApiError::internal(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&path, text.as_bytes())
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        let world = self.world()?.name.clone();
        self.emit(Event::PinsChanged { world });
        Ok(())
    }

    /// The open world's pins, by id (open and done).
    pub fn pin_list(&self) -> ApiResult<Vec<Pin>> {
        Ok(self.pins_read()?.pin)
    }

    /// One pin of the open world.
    pub fn pin_get(&self, id: u32) -> ApiResult<Pin> {
        self.pins_read()?.pin.into_iter().find(|p| p.id == id).ok_or_else(|| no_pin(id))
    }

    /// Stick a note to a place in the open world.
    pub fn pin_add(&mut self, author: &str, req: &PinAdd) -> ApiResult<Pin> {
        self.writable_project()?;
        let pos = point("pos", req.pos)?;
        let normal = match req.normal {
            Some(n) => {
                let n = crate::ops::finite3_pub("normal", n)?;
                if n.length() < 1e-6 {
                    return Err(ApiError::invalid("normal", "must not be zero"));
                }
                n.normalize()
            }
            None => DVec3::Y,
        };
        let text = note("text", &req.text, false)?;
        let camera = match req.camera {
            Some(c) => {
                point("camera.position", c.position)?;
                if !(c.yaw_deg.is_finite() && c.pitch_deg.is_finite() && (10.0..=150.0).contains(&c.fov_deg)) {
                    return Err(ApiError::invalid("camera", "angles must be finite and fov 10 to 150 degrees"));
                }
                c
            }
            None => {
                // Pull the default view in front of anything in the way.
                let mut c = default_camera(pos, normal);
                let start = pos + normal * 0.15;
                let to = DVec3::from_array(c.position) - start;
                let cancel = crate::Cancel::new(Some(std::time::Duration::from_secs(2)));
                if let Ok(Some(hit)) = self.raycast(start.to_array(), to.to_array(), to.length(), &cancel)
                    && hit.distance > 1.0
                {
                    c.position = (start + to.normalize() * (hit.distance - 0.4)).to_array();
                }
                c
            }
        };
        let selection = match req.selection {
            Some([a, b]) => {
                let (a, b) = (point("selection[0]", a)?, point("selection[1]", b)?);
                Some([a.min(b).to_array(), a.max(b).to_array()])
            }
            None => None,
        };
        if let Some(id) = req.entity
            && !self.entity_list()?.iter().any(|e| e.id == id)
        {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no entity {id}"))
                .with_field("entity")
                .with_hint("entity_list shows them"));
        }
        let mut f = self.pins_read()?;
        if f.pin.len() >= MAX_PINS {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, format!("a world holds at most {MAX_PINS} pins"))
                    .with_hint("delete pins that are done"),
            );
        }
        f.last_id += 1;
        let pin = Pin {
            id: f.last_id,
            pos: pos.to_array(),
            normal: normal.to_array(),
            text,
            author: author.to_string(),
            status: PinStatus::Open,
            created: self.world()?.history.last_seq(),
            reply: String::new(),
            reply_author: String::new(),
            selection,
            entity: req.entity,
            camera,
        };
        f.pin.push(pin.clone());
        self.pins_write(&f)?;
        Ok(pin)
    }

    /// Change a pin's note, place, status or reply.
    pub fn pin_update(&mut self, author: &str, req: &PinUpdate) -> ApiResult<Pin> {
        self.writable_project()?;
        let mut f = self.pins_read()?;
        let p = f.pin.iter_mut().find(|p| p.id == req.id).ok_or_else(|| no_pin(req.id))?;
        if let Some(t) = &req.text {
            p.text = note("text", t, false)?;
        }
        if let Some(v) = req.pos {
            p.pos = point("pos", v)?.to_array();
        }
        if let Some(s) = req.status {
            p.status = s;
        }
        if let Some(r) = &req.reply {
            p.reply = note("reply", r, true)?;
            p.reply_author = if p.reply.is_empty() { String::new() } else { author.to_string() };
        }
        let out = p.clone();
        self.pins_write(&f)?;
        Ok(out)
    }

    /// Mark a pin done, with a short answer its author can read.
    pub fn pin_resolve(&mut self, author: &str, id: u32, reply: &str) -> ApiResult<Pin> {
        // An empty reply keeps what was written before.
        let reply = Some(reply.trim()).filter(|r| !r.is_empty()).map(str::to_string);
        self.pin_update(
            author,
            &PinUpdate {
                id,
                status: Some(PinStatus::Done),
                reply,
                ..Default::default()
            },
        )
    }

    pub fn pin_delete(&mut self, id: u32) -> ApiResult<()> {
        self.writable_project()?;
        let mut f = self.pins_read()?;
        let n = f.pin.len();
        f.pin.retain(|p| p.id != id);
        if f.pin.len() == n {
            return Err(no_pin(id));
        }
        self.pins_write(&f)
    }
}

fn no_pin(id: u32) -> ApiError {
    ApiError::new(ErrorCode::NotFound, format!("no pin {id}")).with_hint("pin_list shows them")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_camera_looks_at_the_point() {
        for n in [DVec3::Y, DVec3::X, DVec3::new(0.0, 0.0, -1.0)] {
            let pos = DVec3::new(10.0, 5.0, -3.0);
            let c = default_camera(pos, n);
            let to = (pos - DVec3::from_array(c.position)).normalize();
            assert!(to.dot(crate::render::forward(&c)) > 0.999, "{n}");
            // On the outside of the surface, not straight above.
            assert!((DVec3::from_array(c.position) - pos).dot(n) > 1.0);
            assert!(c.pitch_deg > -80.0);
        }
    }

    #[test]
    fn file_text_round_trips() {
        let pin = Pin {
            id: 7,
            pos: [1.5, 2.0, -3.25],
            normal: [0.0, 1.0, 0.0],
            text: "make this wall taller\nand \"red\"".into(),
            author: "editor".into(),
            status: PinStatus::Done,
            created: 12,
            reply: "raised it by 2 m".into(),
            reply_author: "agent".into(),
            selection: Some([[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]]),
            entity: Some(4),
            camera: CameraPose {
                position: [4.0, 6.0, 1.0],
                yaw_deg: 135.0,
                pitch_deg: -20.0,
                fov_deg: 70.0,
            },
        };
        let bare = Pin {
            id: 8,
            status: PinStatus::Open,
            reply: String::new(),
            reply_author: String::new(),
            selection: None,
            entity: None,
            ..pin.clone()
        };
        let text = toml::to_string(&PinsFile {
            last_id: 9,
            pin: vec![pin.clone(), bare.clone()],
        })
        .unwrap();
        assert!(text.contains("status = \"done\""), "{text}");
        let back: PinsFile = toml::from_str(&text).unwrap();
        assert_eq!(back.last_id, 9);
        assert_eq!(back.pin, vec![pin, bare]);
    }
}
