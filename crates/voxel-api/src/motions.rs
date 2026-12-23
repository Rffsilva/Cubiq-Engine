//! Movements written in Kata, the engine's animation language (crate
//! voxel-kata): `assets/motions/<rig>/<name>.kata`, played as clips of a rig.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;
use voxel_kata::{Body, Kata, Motion, bvh, change, flat, matcher, moves};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Most movements a project may hold.
pub const MAX_MOTIONS: usize = 2000;
/// The rig a movement goes on when none is named: a person with elbows,
/// knees, wrists and ankles.
pub const DEFAULT_RIG: &str = "human";

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MotionInfo {
    /// The rig it was written for (none: any, or the standard person's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// Comes with the engine (`base NAME` starts from it).
    pub builtin: bool,
}

/// A movement saved as a clip.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MotionClip {
    pub rig: String,
    pub clip: String,
    pub seconds: f64,
    pub looping: bool,
    /// Metres the clip itself carries the body, forward and right. The
    /// entity stays where it is: move it there when the clip ends.
    pub travel: [f64; 2],
    /// Parts of the rig the movement has nothing for: they go with the
    /// part they hang from. Name parts like Kata's bones to move them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub still_parts: Vec<String>,
    /// What the movement holds (`hold`), as script lines that put a model
    /// in the hand just so. A prefab named like the thing is measured, so
    /// the line fits it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<String>,
}

/// Which stretch of a recording to read, and how.
#[derive(Clone, Copy, Debug, Default)]
pub struct Recording {
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// The true frame rate, when the file's is wrong.
    pub fps: Option<f64>,
    /// Frames to skip at the start (a T-pose).
    pub skip: usize,
    /// Leave it where it was recorded, instead of starting it at the origin
    /// facing forward: for people who meet, or a scene.
    pub in_place: bool,
}

/// What to do with a recording before it is written as Kata.
#[derive(Clone, Copy, Debug, Default)]
pub struct Copying {
    /// Metres a joint's turn may put the end of its limb off.
    pub within: Option<f64>,
    /// Close the best cycle between these seconds into a loop.
    pub looped: Option<(f64, f64)>,
    /// Put it on the standard person of this height.
    pub onto: Option<f64>,
}

/// How a weapon's model stands: on its tip (its guard, the widest slice, is
/// nearer the top than the middle, and not the very top like a torch's
/// flame), and with its edge to the side (wider in z than in x).
fn stands(m: &voxel_gen::VoxelModel) -> (bool, bool) {
    let s = m.size();
    let mut slices = vec![0usize; s.y as usize];
    for (i, v) in m.voxels().iter().enumerate() {
        if *v != 0 && *v != voxel_gen::MODEL_KEEP {
            slices[i / s.x as usize % s.y as usize] += 1;
        }
    }
    let widest = (0..slices.len()).max_by_key(|&y| slices[y]).unwrap_or(0);
    let at = (widest as f64 + 0.5) / slices.len().max(1) as f64;
    ((0.55..0.9).contains(&at), s.z * 10 > s.x * 12)
}

/// The stretch asked for, starting where it should.
pub fn cut(m: Motion, r: &Recording) -> ApiResult<Motion> {
    let frame = |t: f64| (t * m.fps).round().max(0.0) as usize;
    let (a, b) = (r.from.map_or(0, frame), r.to.map_or(m.frames(), |t| frame(t) + 1).min(m.frames()));
    if a + 3 > b {
        return Err(ApiError::invalid(
            "from",
            format!("nothing between those times: the recording is {:.2} s long", m.length()),
        ));
    }
    if (b - a) as f64 / m.fps > voxel_kata::lang::MAX_LENGTH {
        return Err(ApiError::invalid(
            "to",
            format!("take at most {:.0} s at a time", voxel_kata::lang::MAX_LENGTH),
        ));
    }
    let m = m.cut(a, b);
    Ok(if r.in_place { m } else { m.from_origin().on_floor() })
}

impl Session {
    fn motions_dir(&self) -> ApiResult<PathBuf> {
        Ok(self.project_root()?.join("assets").join("motions"))
    }

    /// The project's movements: (rig, name, file). Each rig's are in a
    /// folder of its own; files beside those belong to no rig.
    fn motion_files(&self) -> ApiResult<Vec<(Option<String>, String, PathBuf)>> {
        let named = |dir: &Path, rig: Option<&str>, out: &mut Vec<_>| {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let file = e.file_name();
                if let Some(name) = file.to_str().and_then(|n| n.strip_suffix(".kata"))
                    && voxel_project::validate_name("motion", name).is_ok()
                {
                    out.push((rig.map(str::to_string), name.to_string(), e.path()));
                }
            }
        };
        let dir = self.motions_dir()?;
        let mut out = Vec::new();
        named(&dir, None, &mut out);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let folder = e.file_name();
            if let Some(rig) = folder.to_str()
                && voxel_project::validate_name("rig", rig).is_ok()
                && e.path().is_dir()
            {
                named(&e.path(), Some(rig), &mut out);
            }
        }
        out.sort();
        Ok(out)
    }

    /// The project's movements, then the ones that come with the engine.
    pub fn motion_list(&self) -> ApiResult<Vec<MotionInfo>> {
        let mut out: Vec<MotionInfo> = self
            .motion_files()?
            .into_iter()
            .map(|(rig, name, path)| MotionInfo {
                about: std::fs::read_to_string(path)
                    .ok()
                    .and_then(|t| t.lines().next()?.strip_prefix("//").map(|l| l.trim().chars().take(160).collect()))
                    .unwrap_or_default(),
                rig,
                name,
                builtin: false,
            })
            .collect();
        out.sort_by(|a, b| (&a.name, &a.rig).cmp(&(&b.name, &b.rig)));
        for (name, about, _) in moves::MOVES {
            if !out
                .iter()
                .any(|m| m.name == *name && m.rig.as_deref().is_none_or(|r| r == DEFAULT_RIG))
            {
                out.push(MotionInfo {
                    name: (*name).into(),
                    rig: None,
                    about: (*about).into(),
                    builtin: true,
                });
            }
        }
        Ok(out)
    }

    /// A movement's file: `name`, or `rig/name`, as seen from `rig`: its own
    /// first, then the standard person's, then one of no rig, then (when no
    /// built-in one has the name) that of the only other rig with it.
    fn motion_file(&self, name: &str, rig: Option<&str>) -> ApiResult<Option<PathBuf>> {
        let (rig, name, exact) = match name.split_once('/') {
            Some((r, n)) => (Some(r), n, true),
            None => (rig, name, false),
        };
        voxel_project::validate_name("motion", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if let Some(r) = rig {
            voxel_project::validate_name("rig", r).map_err(|e| ApiError::from(e).with_field("rig"))?;
        }
        let files = self.motion_files()?;
        let of = |r: Option<&str>| files.iter().find(|f| f.0.as_deref() == r && f.1 == name).map(|f| f.2.clone());
        if let Some(p) = rig.and_then(|r| of(Some(r))) {
            return Ok(Some(p));
        }
        if exact {
            return Ok(None);
        }
        if let Some(p) = of(Some(DEFAULT_RIG)).or_else(|| of(None)) {
            return Ok(Some(p));
        }
        if moves::source(name).is_some() {
            return Ok(None);
        }
        let mut others = files.iter().filter(|f| f.1 == name);
        match (others.next(), others.next()) {
            (Some(f), None) => Ok(Some(f.2.clone())),
            (Some(a), Some(b)) => Err(ApiError::invalid(
                "name",
                format!(
                    "more than one rig has a movement '{name}': say which, such as {0}/{name} or {1}/{name}",
                    a.0.as_deref().unwrap_or_default(),
                    b.0.as_deref().unwrap_or_default()
                ),
            )),
            _ => Ok(None),
        }
    }

    /// The Kata of a movement: the project's (`rig` names whose; so does
    /// `rig/name`), else a built-in one.
    pub fn motion_source(&self, name: &str, rig: Option<&str>) -> ApiResult<String> {
        match self.motion_file(name, rig)? {
            Some(p) => std::fs::read_to_string(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
            None => moves::source(name).map(str::to_string).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("there is no movement '{name}'"))
                    .with_field("name")
                    .with_hint("motion_language lists the built-in ones and the project's; `wolf/walk` is the walk of rig wolf")
            }),
        }
    }

    /// Read a Kata source for `rig`; `base NAME` finds the project's
    /// movements too, that rig's first. Mistakes come back together, each
    /// with its line.
    pub fn motion_read(&self, source: &str, rig: Option<&str>) -> ApiResult<Kata> {
        // A project's own `walk` made with `base walk` means the built-in one.
        let itself = |n: &str, s: &str| {
            s.lines()
                .any(|l| l.split("//").next().is_some_and(|l| l.split_whitespace().take(2).eq(["base", n])))
        };
        let find = |n: &str| {
            let s = self.motion_source(n, rig).ok()?;
            if itself(n, &s) {
                moves::source(n).map(str::to_string)
            } else {
                Some(s)
            }
        };
        voxel_kata::parse_with(source, &find).map_err(|errs| {
            let list: Vec<String> = errs.iter().map(|e| format!("line {}: {}", e.line, e.message)).collect();
            ApiError::invalid("source", list.join("\n"))
                .with_hint("motion_language shows the language; fix every line listed and send it again")
        })
    }

    /// Save a Kata source (`assets/motions/<rig>/<name>.kata`) and put it
    /// on the rig as the clip of the same name. `travel` keeps the way it goes in
    /// the clip; left out, loops stay in place and other moves keep it.
    pub fn motion_write(
        &self,
        name: &str,
        source: &str,
        rig: Option<&str>,
        travel: Option<bool>,
        overwrite: bool,
    ) -> ApiResult<(MotionClip, Kata)> {
        self.writable_root()?;
        voxel_project::validate_name("motion", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let rig_name = rig.unwrap_or(DEFAULT_RIG);
        let rig = self.rig_get(rig_name).map_err(|e| e.with_field("rig"))?;
        let kata = self.motion_read(source, Some(rig_name))?;
        let dir = self.motions_dir()?.join(rig_name);
        let file = dir.join(format!("{name}.kata"));
        // A clip the project wrote itself is not replaced unasked; the ones
        // that come with a built-in rig are there to be.
        let made = voxel_anim::builtin_rig(rig_name).is_some_and(|b| b.clips.get(name) == rig.clips.get(name));
        if !overwrite && (file.exists() || (!made && rig.clips.contains_key(name))) {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("a movement '{name}' exists")).with_hint("pass overwrite: true"));
        }
        if !file.exists() && self.motion_list()?.iter().filter(|m| !m.builtin).count() >= MAX_MOTIONS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_MOTIONS} movements"),
            ));
        }
        let keep = travel.unwrap_or(!kata.looped) && !kata.in_place;
        let size = |i: usize| {
            let (_, m, voxel) = self.prefab_object(&rig.parts[i].model).ok()?;
            Some(m.size().as_dvec3() * voxel)
        };
        let (clip, still_parts) = voxel_anim::kata::clip_sized(&rig, &kata, !keep, &size);
        if clip.tracks.is_empty() {
            return Err(ApiError::invalid("rig", format!("no part of rig '{rig_name}' is named like the movement's bones"))
                .with_hint("name parts hips, spine, chest, neck, head, arm_l, elbow_l, hand_l, leg_l, knee_l, foot_l (and _r), or use rig \"human\""));
        }
        let held = voxel_anim::kata::carried(&rig, &kata.body)
            .iter()
            .map(|c| self.attach_line(c))
            .collect();
        let moved = if keep {
            let m = kata.motion(30.0);
            let d = m.root[m.frames() - 1] - m.root[0];
            [d.x, d.z].map(|v| (v * 100.0).round() / 100.0 + 0.0)
        } else {
            [0.0; 2]
        };
        self.clip_save(rig_name, name, &clip)?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&file, source.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok((
            MotionClip {
                rig: rig_name.into(),
                clip: name.into(),
                seconds: (clip.length * 100.0).round() / 100.0,
                looping: clip.looping,
                travel: moved,
                still_parts,
                held,
            },
            kata,
        ))
    }

    /// The script line that puts a model in the hand. A prefab of the
    /// thing's name is looked at: which end is the tip, where its edge is,
    /// how long it is.
    fn attach_line(&self, c: &voxel_anim::kata::Carried) -> String {
        let three = |v: [f64; 3]| format!("{{{}, {}, {}}}", v[0], v[1], v[2]);
        let line = |turn: [f64; 3], scale: &str| {
            format!(
                "game.attach(id, \"{}\", \"{}\", {{offset = {}, turn = {}{scale}}})",
                c.part,
                c.what,
                three(c.offset),
                three(turn)
            )
        };
        match self.prefab_object(&c.what) {
            Ok((_, m, vs)) => {
                let (tip_down, edge_side) = stands(&m);
                let scale = (c.long / (m.size().y as f64 * vs)).clamp(0.05, 10.0);
                let scale = if (scale - 1.0).abs() < 0.03 {
                    String::new()
                } else {
                    format!(", scale = {}", (scale * 100.0).round() / 100.0)
                };
                line(c.turn(tip_down, edge_side), &scale)
            }
            Err(_) => format!(
                "{}  -- for a model {} m long that stands tip up, edge to the front (x); one that stands on its tip: turn = {}",
                line(c.turn(false, false), ""),
                c.long,
                three(c.turn(true, false))
            ),
        }
    }

    /// Delete a movement's source; clips made from it stay on their rigs.
    pub fn motion_delete(&self, name: &str, rig: Option<&str>) -> ApiResult<()> {
        self.writable_root()?;
        let mine = match rig {
            Some(r) => self.motion_file(&format!("{r}/{name}"), None)?,
            None => self.motion_file(name, None)?,
        };
        let Some(p) = mine else {
            return Err(ApiError::new(ErrorCode::NotFound, format!("the project has no movement '{name}'")));
        };
        std::fs::remove_file(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))
    }

    /// The movement of someone seen in a flat video, from where their joints
    /// are in the picture (a JSON file in the project).
    pub fn motion_from_flat(&self, path: &str, more: &[serde_json::Value]) -> ApiResult<(flat::Flat, flat::Lifted)> {
        let file = self.import_path(path).map_err(|e| e.with_field("file"))?;
        let text = std::fs::read_to_string(&file).map_err(|e| ApiError::new(ErrorCode::Io, format!("{path}: {e}")).with_field("file"))?;
        let wrong =
            |e: String| ApiError::invalid("file", format!("{path}: {e}")).with_hint("motion_language, 'From a flat video', shows the file");
        let mut seen = flat::Flat::read(&text).map_err(wrong)?;
        seen.hint(more).map_err(|e| {
            ApiError::invalid("hints", e).with_hint("{\"t\": 2.0, \"joint\": \"hand_r\", \"nearer_than\": \"chest\", \"by\": 0.25}")
        })?;
        let l = flat::lift(&seen).map_err(wrong)?;
        Ok((seen, l))
    }

    /// A recorded movement in the project: BVH, or the joints of a flat
    /// video (JSON).
    pub fn motion_recording(&self, path: &str, r: &Recording) -> ApiResult<Motion> {
        if path.to_lowercase().ends_with(".json") {
            return cut(self.motion_from_flat(path, &[])?.1.motion, r);
        }
        let file = self.import_path(path).map_err(|e| e.with_field("file"))?;
        let text = std::fs::read_to_string(&file).map_err(|e| ApiError::new(ErrorCode::Io, format!("{path}: {e}")).with_field("file"))?;
        if r.fps.is_some_and(|f| !(1.0..=1000.0).contains(&f)) {
            return Err(ApiError::invalid("fps", "1 to 1000 frames a second"));
        }
        let m = bvh::read(
            &text,
            &bvh::Options {
                scale: None,
                skip: r.skip,
                max_fps: Some(60.0),
                fps: r.fps,
            },
        )
        .map_err(|e| {
            ApiError::invalid("file", format!("{path}: {e}")).with_hint("BVH motion capture files work; export others (FBX, glTF) as BVH")
        })?;
        cut(m, r)
    }

    /// Write a movement as Kata, as close as asked. Returns what was copied
    /// (cut to a loop, put on another body) with the copy.
    pub fn motion_match(&self, m: &Motion, o: &Copying) -> ApiResult<(Motion, matcher::Matched)> {
        let mut m = m.clone();
        if let Some(h) = o.onto {
            if m.body.kind != "human" {
                return Err(ApiError::invalid("onto", "only a person's movement can go on the standard person"));
            }
            if !(0.02..=50.0).contains(&h) {
                return Err(ApiError::invalid("onto", "a height in metres, 0.02 to 50"));
            }
            m = change::onto(&m, &Body::human(h));
        }
        if let Some((lo, hi)) = o.looped {
            if !(lo > 0.1 && hi >= lo) {
                return Err(ApiError::invalid(
                    "loop_seconds",
                    "the shortest and the longest loop to take, for example [0.8, 1.5]",
                ));
            }
            m = change::looped(&m, lo, hi).ok_or_else(|| {
                ApiError::invalid(
                    "loop_seconds",
                    format!("the recording ({:.2} s) is too short for a loop of {lo} s", m.length()),
                )
            })?;
        }
        let mut opt = matcher::MatchOptions::default();
        if let Some(w) = o.within {
            if !(0.0005..=0.2).contains(&w) {
                return Err(ApiError::invalid("within_mm", "0.5 to 200 millimetres"));
            }
            opt.within = w;
            opt.aim = 0.0;
        }
        let r = matcher::match_motion(&m, &opt).map_err(|e| ApiError::new(ErrorCode::Internal, e))?;
        Ok((m, r))
    }
}
