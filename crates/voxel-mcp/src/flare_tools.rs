//! Flare, the engine's language for drawn visual effects, over MCP: write
//! an effect or a set of them as text, see it at several moments beside a
//! person, and read what it does in words.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_anim::Playing;
use voxel_api::flare_run::{Body, Cue, Flares, SetOn, Shelf, Target, colour, moments};
use voxel_api::render::{CameraPose, FlareShot, Image, look_angles};
use voxel_api::session::figures::STILL;
use voxel_api::session::flares::{FlareInfo, FlareSetInfo};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode, Session};
use voxel_flare::{Design, Dummy, Flare, Frame, Kind, Limb, Play, Report, Set, Spot, Stage, View};

use crate::image as im;
use crate::render_tools::{RENDER_TIMEOUT, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Most moments one look shows.
const MOST: usize = 12;
/// Most events of a set one look shows.
const EVENTS: usize = 8;
/// The number the looked-at effect runs under.
const ME: u32 = 1;

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareLanguage {
    /// The whole language (Markdown).
    pub reference: String,
    /// Every effect, the project's own first.
    pub effects: Vec<FlareInfo>,
    pub sets: Vec<FlareSetInfo>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareList {
    pub effects: Vec<FlareInfo>,
    pub sets: Vec<FlareSetInfo>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct FlareWriteArgs {
    /// a-z, 0-9, '-', '_'. A built-in name replaces that one in this
    /// project.
    pub name: String,
    /// The Flare text (see flare_language).
    pub source: String,
    /// The text is a set (which effects the moments of movements start),
    /// not an effect.
    #[serde(default)]
    pub set: bool,
    #[serde(default)]
    pub overwrite: bool,
    /// Also draw it at several moments, as flare_look does.
    #[serde(default)]
    pub picture: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct FlareDesignArgs {
    /// What is seen, in plain words: "a small blue campfire with thick black
    /// smoke", "an anime punch", "a 3 metre tall waterfall".
    pub words: String,
    /// "real" (as a camera sees it) or "drawn" (as in an anime). Left out:
    /// nature is real, fights and magic are drawn, unless the words say.
    #[serde(default)]
    pub look: Option<String>,
    /// Save it under this name (assets/flares/<name>.flare).
    #[serde(default)]
    pub save: Option<String>,
    #[serde(default)]
    pub overwrite: bool,
    /// Also draw it at several moments, as flare_look does.
    #[serde(default)]
    pub picture: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareDesigned {
    /// The Flare text and what was understood.
    #[serde(flatten)]
    pub design: Design,
    /// The name it was saved under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<String>,
    /// The picture, in the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct FlareLookArgs {
    /// A saved or built-in effect...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a Flare text, without saving it.
    #[serde(default)]
    pub source: Option<String>,
    /// It is a set: each of its events is shown at four moments; or give a
    /// clip whose moments start its effects.
    #[serde(default)]
    pub set: bool,
    /// Of a set: only the effects this event starts ("heavy_hit").
    #[serde(default)]
    pub event: Option<String>,
    /// Seconds after the start to show, at most 12. Default: six over its
    /// life (four for each event of a set).
    #[serde(default)]
    pub times: Vec<f64>,
    /// A clip a person plays from the start, for effects made for one
    /// movement: "punch". Without a clip, rig or part somebody stands there
    /// whose right hand swings a blade.
    #[serde(default)]
    pub clip: Option<String>,
    /// The person's rig (default "human").
    #[serde(default)]
    pub rig: Option<String>,
    /// The part of the rig it hangs on, as in game.flare.
    #[serde(default)]
    pub part: Option<String>,
    /// Where beams and dashes go; default somebody 6 m ahead.
    #[serde(default)]
    pub target: Option<[f64; 3]>,
    #[serde(default)]
    pub scale: Option<f64>,
    /// Colours in place of its own: {"main": "#40a0ff"}.
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// A dark night in place of a grey day.
    #[serde(default)]
    pub night: bool,
    /// Where to look from: "side" (default), "front", "back", "high" (the
    /// side, half from above), "above".
    #[serde(default)]
    pub from: Option<String>,
    /// Width of each picture (default 320); 16:10.
    #[serde(default)]
    pub tile_width: Option<u32>,
    /// Many pictures of the effect alone, filling them (flare_compare).
    #[serde(skip)]
    pub film: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareLooked {
    pub name: String,
    /// What it does, in words and numbers (effects).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
    /// What a set starts (sets): event name, effects.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub on: BTreeMap<String, Vec<String>>,
    /// The moments shown (left to right, top to bottom), seconds, and how
    /// many shapes each draws.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<FlareShown>,
    /// The picture, in the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FlareShown {
    /// The event of a set it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    pub t: f64,
    pub shapes: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FlareNameArgs {
    pub name: String,
    /// A set, not an effect.
    #[serde(default)]
    pub set: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareSource {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareDeleted {
    pub deleted: String,
}

/// The project's effects, with the one being tried under its name.
struct Trying<'a> {
    session: &'a Session,
    flare: Option<Arc<Flare>>,
    set: Option<Arc<Set>>,
}

/// The name a text goes by while it is tried.
const TRY: &str = "this";

impl Shelf for Trying<'_> {
    fn flare(&self, name: &str) -> Result<Arc<Flare>, String> {
        match &self.flare {
            Some(f) if name == TRY => Ok(f.clone()),
            _ => Shelf::flare(self.session, name),
        }
    }
    fn set(&self, _: &str) -> Result<Arc<Set>, String> {
        self.set.clone().ok_or_else(|| "no set".into())
    }
}

/// One picture to draw.
pub(crate) struct Tile {
    event: Option<String>,
    t: f64,
    pub shot: FlareShot,
}

/// What is drawn.
pub(crate) struct Stand {
    pub name: String,
    report: Option<Report>,
    on: BTreeMap<String, Vec<String>>,
    pub tiles: Vec<Tile>,
    columns: u32,
    pub notes: Vec<String>,
    /// Seconds worth watching, and whether it goes round.
    pub long: f64,
    pub loops: bool,
}

fn all_times(a: &FlareLookArgs, length: f64, n: usize) -> ApiResult<Vec<f64>> {
    let times = &a.times;
    if a.film && !times.is_empty() {
        return Ok(times.clone());
    }
    if times.len() > MOST || times.iter().any(|t| !(0.0..=60.0).contains(t)) {
        return Err(ApiError::invalid("times", format!("at most {MOST} moments, 0 to 60 s")));
    }
    if !times.is_empty() {
        return Ok(times.to_vec());
    }
    // More of the start: that is where hits are at their biggest.
    Ok((0..n).map(|i| length * ((i as f64 + 0.35) / n as f64).powf(1.4)).collect())
}

/// How long an effect is worth watching: a loop until it is in full swing.
fn length(f: &Flare) -> f64 {
    f.length().unwrap_or((f.seconds + f.tail()).min(f.seconds * 3.0)).max(0.05)
}

/// The box round everything a frame draws, in the world.
fn bounds(f: &Frame, eye: DVec3, lo: &mut DVec3, hi: &mut DVec3) {
    for q in &f.quads {
        for c in q.corner {
            let p = eye + DVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
            if p.is_finite() {
                *lo = lo.min(p);
                *hi = hi.max(p);
            }
        }
    }
}

const BODY: [f32; 3] = [0.13, 0.2, 0.34];
const FOE: [f32; 3] = [0.36, 0.13, 0.1];
const STEEL: [f32; 3] = [0.6, 0.62, 0.66];

type Sticks = Vec<(Limb, [f32; 3])>;

fn blade(ends: [DVec3; 2]) -> (Limb, [f32; 3]) {
    (Limb { ends, radius: 0.018 }, STEEL)
}

/// Somebody standing still whose right hand swings a blade
/// ([`voxel_flare::Dummy`]), and a foe or a place 6 m ahead.
struct Post {
    target: Option<DVec3>,
    /// It starts on the hand, not in front of the chest; and stays there.
    hand: Option<bool>,
}

impl Post {
    fn hand(t: f64) -> Option<Spot> {
        let s = Dummy.spot("hand_r", t)?;
        Some(Spot {
            pos: s.line.map_or(s.pos, |l| l[0]),
            ..s
        })
    }

    fn sticks(&self, t: f64, armed: bool, foe: bool) -> Sticks {
        let mut out: Sticks = Dummy.limbs("body", t).into_iter().map(|l| (l, BODY)).collect();
        if let Some([hand, tip]) = Self::hand(t).and_then(|s| s.line).filter(|_| armed) {
            // The arm that swings.
            if let Some((arm, _)) = out.get_mut(3) {
                arm.ends[1] = hand;
            }
            out.push(blade([hand, tip]));
        }
        if foe && self.target.is_none() {
            out.extend(Dummy.limbs("target", t).into_iter().map(|l| (l, FOE)));
        }
        out
    }
}

impl Stage for Post {
    fn spot(&self, name: &str, t: f64) -> Option<Spot> {
        match (name, self.target, self.hand) {
            ("here", _, Some(goes)) => Self::hand(if goes { t } else { 0.0 }),
            ("target", Some(p), _) => Some(Spot::at(p)),
            ("body" | "ground" | "ahead" | "here" | "target", ..) => Dummy.spot(name, t),
            _ => Self::hand(t),
        }
    }
    fn limbs(&self, name: &str, t: f64) -> Vec<Limb> {
        match (name, self.target) {
            ("target", Some(_)) => Vec::new(),
            _ => Dummy.limbs(name, t),
        }
    }
}

/// A way to see something at any moment from any camera.
type Look<'a> = Box<dyn Fn(f64, &View) -> (Frame, Sticks) + 'a>;

/// What one row of pictures shows.
struct Row<'a> {
    event: Option<String>,
    times: Vec<f64>,
    look: Look<'a>,
}

/// Whether an effect hangs on a hand or a blade.
fn held(f: &Flare) -> bool {
    f.lines.iter().any(|l| !matches!(l.on.as_str(), "" | "here" | "body" | "target"))
}

/// Whether it follows what it was started on.
fn follows(f: &Flare) -> bool {
    f.loops
        || f.lines
            .iter()
            .any(|l| matches!(l.kind, Kind::Trail | Kind::Slash) && l.arc.hi == 0.0 && l.arc.lo == 0.0)
}

pub(crate) fn stand(s: &Session, a: &FlareLookArgs, (width, height): (u32, u32)) -> ApiResult<Stand> {
    let aspect = width as f32 / height as f32;
    let name = a.name.clone().unwrap_or_else(|| TRY.into());
    let source = match (&a.source, &a.name) {
        (Some(t), _) => t.clone(),
        (None, Some(n)) => s.flare_source(n, a.set)?,
        _ => return Err(ApiError::invalid("name", "give the name of an effect, or a Flare text as source")),
    };
    let mut colors: BTreeMap<String, [f32; 3]> = BTreeMap::new();
    for (n, c) in &a.colors {
        let c = colour(c).ok_or_else(|| ApiError::invalid(format!("colors.{n}"), format!("'{c}' is not \"#rrggbb\"")))?;
        colors.insert(n.clone(), c);
    }
    if a.scale.is_some_and(|k| !(0.05..=50.0).contains(&k)) {
        return Err(ApiError::invalid("scale", "0.05 to 50"));
    }
    if a.event.is_some() && !a.set {
        return Err(ApiError::invalid("event", "only a set has events: give set: true with it"));
    }
    let mut shelf = Trying {
        session: s,
        flare: None,
        set: None,
    };
    let mut notes = Vec::new();
    let (mut report, mut on) = (None, BTreeMap::new());
    let (mut long, mut foe) = (1.0, source.contains("target"));
    let mut loops = false;
    if a.set {
        let mut set = s.flare_set_read(&source)?;
        if let Some(e) = &a.event {
            if !set.on.contains_key(e) {
                let all: Vec<&str> = set.on.keys().map(String::as_str).collect();
                return Err(ApiError::invalid("event", format!("the set answers no event '{e}'"))
                    .with_hint(format!("its events: {}", all.join(", "))));
            }
            set.on.retain(|n, _| n == e);
        }
        on = set.on.clone();
        let mut names: Vec<&String> = set.on.values().flatten().collect();
        names.sort();
        names.dedup();
        for n in names {
            foe |= s.flare_source(n, false)?.contains("target");
            let said = voxel_api::session::flares::report(&*s.flare(n)?);
            notes.extend(said.problems.iter().map(|p| format!("{n}: {p}")));
        }
        for (n, c) in &set.colors {
            colors.entry(n.clone()).or_insert(*c);
        }
        shelf.set = Some(Arc::new(set));
    } else {
        let f = s.flare_read(&source)?;
        long = length(&f);
        loops = f.loops;
        report = Some(voxel_api::session::flares::report(&f));
        shelf.flare = Some(Arc::new(f));
    }

    let rig_name = a.rig.as_deref().unwrap_or("human");
    let rig = if a.clip.is_some() || a.rig.is_some() || a.part.is_some() {
        Some(s.rig_get(rig_name).map_err(|e| e.with_field("rig"))?)
    } else {
        None
    };
    let target = a.target.map(DVec3::from_array);
    let mut rows: Vec<Row<'_>> = Vec::new();
    if let Some(rig) = &rig {
        let clip = match &a.clip {
            Some(c) => Some(rig.clips.get(c).ok_or_else(|| {
                let all: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
                ApiError::invalid("clip", format!("rig '{rig_name}' has no clip '{c}'")).with_hint(format!("clips: {}", all.join(", ")))
            })?),
            None => None,
        };
        if a.set {
            let Some(c) = clip else {
                return Err(
                    ApiError::invalid("clip", "a set on a rig needs the clip whose moments start its effects")
                        .with_hint("or leave rig and part out: then every event of the set is shown"),
                );
            };
            long = c.length + 0.4;
            if !c.events.iter().any(|e| on.contains_key(&e.name)) {
                let have: Vec<&str> = c.events.iter().map(|e| e.name.as_str()).collect();
                notes.push(format!(
                    "no moment of this clip starts an effect; its events: {}",
                    if have.is_empty() { "none".into() } else { have.join(", ") }
                ));
            }
        }
        let auto = voxel_anim::pick_clip(rig, STILL);
        let playing = a.clip.as_deref().map(|c| Playing::new(c, 0.0));
        let mut sizes = std::collections::HashMap::new();
        for p in rig.parts.iter().filter(|p| !p.model.is_empty()) {
            let size = s.prefab_object(&p.model).ok().map(|(_, v, vs)| v.size().as_dvec3() * vs);
            sizes.insert(p.model.clone(), size);
        }
        let body = move |t: f64| {
            let pose = rig.pose_with(auto, playing.filter(|_| t >= 0.0), t.max(0.0));
            Body::posed(rig, &pose, DVec3::ZERO, 0.0, 1.0, &[], |m| sizes.get(m).copied().flatten())
        };
        let person = body(0.0);
        if let Some(p) = &a.part
            && !person.has(p)
        {
            return Err(ApiError::invalid("part", format!("rig '{rig_name}' has no part '{p}'"))
                .with_hint(format!("parts: {}", person.names().join(", "))));
        }
        // A blade the movement was made for.
        let steel = clip.and_then(|c| {
            c.events.iter().find_map(|e| {
                let l = e.line?.map(DVec3::from_array);
                (l[0].distance(l[1]) > 0.45).then(|| Some((e.part.clone()?, l)))?
            })
        });
        let shelf = &shelf;
        let look = move |t: f64, view: &View| {
            let mut run = Flares::default();
            if a.set {
                let on = SetOn {
                    entity: ME,
                    set: TRY.into(),
                    colors: a.colors.clone(),
                };
                run.sets(shelf, &[on], 0.0);
            } else {
                let cue = Cue {
                    id: ME,
                    name: TRY.into(),
                    start: 0,
                    pos: [0.0; 3],
                    entity: Some(ME),
                    part: a.part.clone(),
                    target: Some(Target::Pos(target.unwrap_or(DVec3::new(6.0, 1.1, 0.0)).to_array())),
                    scale: a.scale,
                    colors: a.colors.clone(),
                    ..Default::default()
                };
                run.start(shelf, cue);
            }
            run.track(ME, 0.0, body(0.0));
            let mut at = 0.0;
            while at < t {
                let next = (at + 1.0 / 120.0).min(t);
                run.track(ME, next, body(next));
                for m in clip.iter().flat_map(|c| moments(c, at, next, |t| t)) {
                    run.moment(shelf, ME, &m);
                }
                run.settle(next);
                at = next;
            }
            let now = body(t);
            let mut sticks: Sticks = now.parts.iter().filter_map(|p| Some((p.limb?, BODY))).collect();
            if let Some((part, l)) = &steel
                && let Some(p) = now.parts.iter().find(|p| p.name == *part)
            {
                sticks.push(blade(l.map(|e| p.line[0] + p.rot * e)));
            }
            if foe && target.is_none() {
                sticks.extend(Dummy.limbs("target", t).into_iter().map(|l| (l, FOE)));
            }
            (run.look(t, view), sticks)
        };
        rows.push(Row {
            event: None,
            times: all_times(a, long, if a.set { 9 } else { 6 })?,
            look: Box::new(look),
        });
    } else {
        let scale = a.scale.unwrap_or(1.0) as f32;
        let colors: Vec<(String, [f32; 3])> = colors.into_iter().collect();
        let mut row = |event: Option<String>, list: Vec<Arc<Flare>>| -> ApiResult<()> {
            long = list.iter().map(|f| length(f)).fold(0.05, f64::max);
            loops = list.iter().any(|f| f.loops);
            let armed = event.is_some() || list.iter().any(|f| held(f));
            let (hand, colors) = (event.is_some(), colors.clone());
            let look = move |t: f64, view: &View| {
                let mut out = Frame::default();
                for (i, f) in list.iter().enumerate() {
                    let post = Post {
                        target,
                        hand: hand.then(|| follows(f)),
                    };
                    let play = Play {
                        seed: i as u32 + 1,
                        scale,
                        colors: colors.clone(),
                        ..Default::default()
                    };
                    voxel_flare::play(f, &play, t, view, &post, &mut out);
                }
                out.finish();
                let post = Post { target, hand: None };
                (out, post.sticks(t, armed, foe))
            };
            rows.push(Row {
                times: all_times(a, long, if event.is_some() { 4 } else { 6 })?,
                event,
                look: Box::new(look),
            });
            Ok(())
        };
        if a.set {
            if on.len() > EVENTS {
                notes.push(format!("the first {EVENTS} events are shown: event shows another one"));
            }
            for (e, names) in on.iter().take(EVENTS) {
                let list = names.iter().map(|n| s.flare(n)).collect::<ApiResult<_>>()?;
                row(Some(e.clone()), list)?;
            }
        } else if let Some(f) = &shelf.flare {
            row(None, vec![f.clone()])?;
        }
    }

    // First without drawing, to see how far it reaches: then the camera.
    let side = match a.from.as_deref().unwrap_or("side") {
        "side" => DVec3::new(0.25, 0.22, 1.0),
        "front" => DVec3::new(1.0, 0.22, 0.25),
        "back" => DVec3::new(-1.0, 0.35, 0.25),
        "high" => DVec3::new(0.05, 0.62, 1.0),
        "above" => DVec3::new(-0.05, 1.0, 0.6),
        f => return Err(ApiError::invalid("from", format!("'{f}' is not side, front, back, high or above"))),
    }
    .normalize();
    let fov: f32 = 50.0;
    let camera = |centre: DVec3, far: f64| {
        let mut eye = centre + side * far;
        eye.y = eye.y.max(0.15);
        let (yaw_deg, pitch_deg) = look_angles(centre - eye);
        CameraPose {
            position: eye.to_array(),
            yaw_deg,
            pitch_deg,
            fov_deg: fov,
        }
    };
    let mut tiles = Vec::new();
    let mut anything = false;
    for r in &rows {
        // Every row its own distance: a tap and an explosion in one set.
        let view = Flares::view(&camera(DVec3::Y, 8.0), aspect);
        let (mut lo, mut hi) = (DVec3::new(-0.4, 0.0, -0.4), DVec3::new(0.4, 1.8, 0.4));
        if a.film {
            (lo, hi) = (DVec3::MAX, DVec3::MIN);
        }
        for t in &r.times {
            bounds(&(r.look)(*t, &view).0, view.eye, &mut lo, &mut hi);
        }
        if lo.x > hi.x {
            (lo, hi) = (DVec3::splat(-0.5), DVec3::splat(0.5));
        }
        let (lo, hi) = (lo.max(DVec3::new(-30.0, -0.5, -30.0)), hi.min(DVec3::splat(30.0)));
        let far = ((hi - lo).length() * 0.5 / (fov as f64 * 0.5).to_radians().tan() * 1.05).max(if a.film { 0.8 } else { 3.4 });
        let view = Flares::view(&camera((lo + hi) * 0.5, far), aspect);
        for t in &r.times {
            let (frame, sticks) = (r.look)(*t, &view);
            anything |= !(frame.is_plain() && frame.lamps.is_empty());
            tiles.push(Tile {
                event: r.event.clone(),
                t: *t,
                shot: FlareShot {
                    frame: Arc::new(frame),
                    view,
                    width,
                    height,
                    sticks: if a.film { Vec::new() } else { sticks },
                    light: if a.night { 0.2 } else { 1.0 },
                    plain: None,
                },
            });
        }
    }
    if !anything {
        notes.push("nothing shows at these moments".into());
    }
    let columns = if a.set && rig.is_none() { rows[0].times.len() } else { tiles.len() };
    drop(rows);
    Ok(Stand {
        name,
        report,
        on,
        columns: columns.min(if a.set && rig.is_none() { 4 } else { 3 }) as u32,
        tiles,
        notes,
        long,
        loops,
    })
}

impl VoxelServer {
    /// The report of an effect or a set, and its picture.
    async fn flare_answer(&self, ct: CancellationToken, a: FlareLookArgs) -> ApiResult<(FlareLooked, Image)> {
        let tw = size("tile_width", a.tile_width.unwrap_or(320))?;
        let th = (tw * 5 / 8).max(16);
        // Mistakes first, also without a GPU.
        let (st, root, dir) = self
            .session_call(move |s| Ok((stand(s, &a, (tw, th))?, s.project_root()?, s.output_dir("renders")?)))
            .await?;
        let gpu = self.renderer()?;
        let info = gpu.info();
        let cancel = Cancel::new(Some(RENDER_TIMEOUT));
        let mut shown = Vec::new();
        let mut labels = Vec::new();
        let mut shots = Vec::new();
        for t in st.tiles {
            labels.push(match &t.event {
                Some(e) => format!("{e} {:.2} s", t.t),
                None => format!("{:.2} s", t.t),
            });
            shown.push(FlareShown {
                event: t.event,
                t: (t.t * 1000.0).round() / 1000.0,
                shapes: t.shot.frame.quads.len(),
            });
            shots.push(t.shot);
        }
        let work = {
            let cancel = cancel.clone();
            tokio::task::spawn_blocking(move || gpu.flares(shots, &cancel))
        };
        let images = tokio::select! {
            r = work => r.map_err(|e| ApiError::internal(e.to_string()))??,
            _ = ct.cancelled() => {
                cancel.cancel();
                return Err(ApiError::new(ErrorCode::Cancelled, "cancelled"));
            }
        };
        let tiles: Vec<(Image, String)> = images.into_iter().zip(labels).collect();
        let sheet = im::contact_sheet(&tiles, st.columns.max(1));
        let path = save(&dir, &format!("flare-{}", st.name), &sheet)?;
        let mut notes = st.notes;
        notes.push("a quick look: sticks for a person 1.75 m tall who faces along the effect, floor squares of 1 m".into());
        if info.software {
            notes.push("drawn by a software GPU".into());
        }
        Ok((
            FlareLooked {
                name: st.name,
                report: st.report,
                on: st.on,
                shown,
                picture: Some(rel(&root, &path)),
                notes,
            },
            sheet,
        ))
    }
}

/// An answer in words only.
fn words<T: Serialize>(data: &T) -> Result<CallToolResult, ToolError> {
    let json = serde_json::to_value(data).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    Ok(CallToolResult::structured(json))
}

#[tool_router(router = flare_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Flare, the engine's language for visual effects, drawn (anime hits, auras, sword trails, beams, shockwaves, flashes of the whole picture) or lifelike (fire, smoke, water, lightning, snow): the whole reference, and every ready effect and set of the project and the engine. Read it before flare_write; flare_design makes an effect from plain words. For small cubes of dust, sparks or rain see effect_save instead.",
        annotations(read_only_hint = true)
    )]
    async fn flare_language(&self, ct: CancellationToken) -> Result<Json<FlareLanguage>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(FlareLanguage {
                reference: voxel_flare::LANGUAGE.into(),
                effects: s.flare_list()?,
                sets: s.flare_set_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Write a drawn effect in Flare and save it (assets/flares/<name>.flare), or with set: true a set, which says what effects the moments of a character's movements start (assets/flares/<name>.set). A mistake comes back with its line and how to fix it, and nothing is saved. Answers with a report in words: what happens when, how long and how far, what to fix; picture: true also draws it at several moments. Scripts start an effect with game.flare(name, where, options) and give a character a set with game.flare_set(id, set). Example: {\"name\": \"my_hit\", \"source\": \"...\", \"picture\": true} (flare_source of a ready effect shows how one is written).",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<FlareLooked>()
    )]
    async fn flare_write(&self, ct: CancellationToken, Parameters(a): Parameters<FlareWriteArgs>) -> Result<CallToolResult, ToolError> {
        let (name, set, picture) = (a.name.clone(), a.set, a.picture);
        let mut said = self
            .session_call(move |s| {
                let (report, on, next) = if a.set {
                    let set = s.flare_set_write(&a.name, &a.source, a.overwrite)?;
                    (
                        None,
                        set.on.clone(),
                        format!("give it to a character: game.flare_set(id, \"{}\")", a.name),
                    )
                } else {
                    let (_, report) = s.flare_write(&a.name, &a.source, a.overwrite)?;
                    (
                        Some(report),
                        Default::default(),
                        format!("start it in a script: game.flare(\"{}\", where)", a.name),
                    )
                };
                Ok(FlareLooked {
                    name: a.name,
                    report,
                    on,
                    shown: Vec::new(),
                    picture: None,
                    notes: vec![format!("saved; {next}")],
                })
            })
            .await
            .map_err(ToolError)?;
        if !picture {
            return words(&said);
        }
        let look = FlareLookArgs {
            name: Some(name),
            set,
            ..Default::default()
        };
        match self.flare_answer(ct, look).await {
            Ok((seen, img)) => {
                said.shown = seen.shown;
                said.picture = seen.picture;
                said.notes.extend(seen.notes);
                image_result(&img, &said)
            }
            // It is saved: not having a picture is no failure.
            Err(e) => {
                said.notes.push(format!("no picture: {e}"));
                words(&said)
            }
        }
    }

    #[tool(
        description = "Make a visual effect from plain words: fire, smoke, lightning, explosions, water, snow, aurora, lava, auras, hits, sword trails... Words for colour, size (\"huge\", \"3 metres tall\"), amount (\"thick\"), pace (\"slow\"), length (\"for 2 seconds\"), what comes with it (\"with black smoke\") and what does not (\"without sparks\") are understood. Answers with a short Flare text to use or to change, what was understood, which words were not, and other effects they may mean. look: \"real\" as a camera sees it, \"drawn\" as in an anime. save: a name saves it at once; picture: true draws it. Example: {\"words\": \"a small blue campfire with thick black smoke\", \"save\": \"ghost_fire\", \"picture\": true}.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<FlareDesigned>()
    )]
    async fn flare_design(&self, ct: CancellationToken, Parameters(a): Parameters<FlareDesignArgs>) -> Result<CallToolResult, ToolError> {
        let look = match a.look.as_deref() {
            None => None,
            Some("real") => Some(voxel_flare::Look::Real),
            Some("drawn") => Some(voxel_flare::Look::Drawn),
            Some(l) => return Err(ToolError(ApiError::invalid("look", format!("'{l}' is not real or drawn")))),
        };
        let picture = a.picture;
        let mut said = self
            .session_call(move |s| {
                let design = s.flare_design(&a.words, look)?;
                let mut notes = Vec::new();
                if let Some(n) = &a.save {
                    let (_, report) = s.flare_write(n, &design.source, a.overwrite)?;
                    notes.push(format!("saved; start it in a script: game.flare(\"{n}\", where)"));
                    notes.extend(report.problems);
                } else {
                    notes.push("not saved: give save, or send the text to flare_write".into());
                }
                Ok(FlareDesigned {
                    design,
                    saved: a.save,
                    picture: None,
                    notes,
                })
            })
            .await
            .map_err(ToolError)?;
        if !picture {
            return words(&said);
        }
        let look = FlareLookArgs {
            source: Some(said.design.source.clone()),
            night: said.design.glows,
            ..Default::default()
        };
        match self.flare_answer(ct, look).await {
            Ok((seen, img)) => {
                said.picture = seen.picture;
                image_result(&img, &said)
            }
            Err(e) => {
                said.notes.push(format!("no picture: {e}"));
                words(&said)
            }
        }
    }

    #[tool(
        description = "See a drawn effect at several moments on somebody 1.75 m tall on a plain floor, with its report, in about a second, without a game and without changing anything: a saved or ready one by name, or a Flare text as source to try it before saving. The right hand swings a blade, so that trails on a hand or a sword show; or a person plays a clip meanwhile ({\"name\": \"slash\", \"clip\": \"punch\", \"part\": \"hand_r\"}). With set: true every event of the set is shown (or one: event), and with a clip its moments start them. times (seconds), target for beams, scale, colors, from (side, front, back, above) and night change the look. How it looks in the game itself: play_view and play_record.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<FlareLooked>()
    )]
    async fn flare_look(&self, ct: CancellationToken, Parameters(a): Parameters<FlareLookArgs>) -> Result<CallToolResult, ToolError> {
        let (data, img) = self.flare_answer(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "The Flare text of a saved or ready effect (or set, with set: true), to learn from it or to change it and send it back with flare_write.",
        annotations(read_only_hint = true)
    )]
    async fn flare_source(&self, ct: CancellationToken, Parameters(a): Parameters<FlareNameArgs>) -> Result<Json<FlareSource>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(FlareSource {
                source: s.flare_source(&a.name, a.set)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Every drawn effect and every set a game can start: the project's own first, then the engine's, with what each shows and how long it lasts.",
        annotations(read_only_hint = true)
    )]
    async fn flare_list(&self, ct: CancellationToken) -> Result<Json<FlareList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(FlareList {
                effects: s.flare_list()?,
                sets: s.flare_set_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Delete one of the project's drawn effects, or with set: true a set (a ready one of the same name comes back). Refused while a set of the project starts the effect.",
        annotations(destructive_hint = true)
    )]
    async fn flare_delete(&self, ct: CancellationToken, Parameters(a): Parameters<FlareNameArgs>) -> Result<Json<FlareDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.flare_delete(&a.name, a.set)?;
            Ok(FlareDeleted { deleted: a.name })
        })
        .await
    }
}
