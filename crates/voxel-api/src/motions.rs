//! Movements written in Kata, the engine's animation language (crate
//! voxel-kata): `assets/motions/<name>.kata`, played as clips of a rig.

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
    fn motions_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("motions"))
    }

    /// The project's movements, then the ones that come with the engine.
    pub fn motion_list(&self) -> ApiResult<Vec<MotionInfo>> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.motions_dir()?) {
            for e in rd.flatten() {
                let file = e.file_name();
                let Some(name) = file.to_str().and_then(|n| n.strip_suffix(".kata")) else {
                    continue;
                };
                if voxel_project::validate_name("motion", name).is_err() {
                    continue;
                }
                let about = std::fs::read_to_string(e.path())
                    .ok()
                    .and_then(|t| t.lines().next()?.strip_prefix("//").map(|l| l.trim().chars().take(160).collect()))
                    .unwrap_or_default();
                out.push(MotionInfo {
                    name: name.into(),
                    about,
                    builtin: false,
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        for (name, about, _) in moves::MOVES {
            if !out.iter().any(|m| m.name == *name) {
                out.push(MotionInfo {
                    name: (*name).into(),
                    about: (*about).into(),
                    builtin: true,
                });
            }
        }
        Ok(out)
    }

    /// The Kata of a movement: the project's, else a built-in one.
    pub fn motion_source(&self, name: &str) -> ApiResult<String> {
        voxel_project::validate_name("motion", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.motions_dir()?.join(format!("{name}.kata"));
        match std::fs::read_to_string(&p) {
            Ok(s) => Ok(s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => moves::source(name).map(str::to_string).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("there is no movement '{name}'"))
                    .with_field("name")
                    .with_hint("motion_language lists the built-in ones and the project's")
            }),
            Err(e) => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
        }
    }

    /// Read a Kata source; `base NAME` finds the project's movements too.
    /// Mistakes come back together, each with its line.
    pub fn motion_read(&self, source: &str) -> ApiResult<Kata> {
        // A project's own `walk` made with `base walk` means the built-in one.
        let itself = |n: &str, s: &str| {
            s.lines()
                .any(|l| l.split("//").next().is_some_and(|l| l.split_whitespace().take(2).eq(["base", n])))
        };
        let find = |n: &str| {
            let s = self.motion_source(n).ok()?;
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

    /// Save a Kata source (`assets/motions/<name>.kata`) and put it on a
    /// rig as the clip of the same name. `travel` keeps the way it goes in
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
        let kata = self.motion_read(source)?;
        let dir = self.motions_dir()?;
        let file = dir.join(format!("{name}.kata"));
        let rig_name = rig.unwrap_or(DEFAULT_RIG);
        let rig = self.rig_get(rig_name).map_err(|e| e.with_field("rig"))?;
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
    pub fn motion_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("motion", name)?;
        let p = self.motions_dir()?.join(format!("{name}.kata"));
        std::fs::remove_file(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ApiError::new(ErrorCode::NotFound, format!("the project has no movement '{name}'")),
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })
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
