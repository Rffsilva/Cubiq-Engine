//! Flare, the engine's language for drawn visual effects, over MCP: write
//! an effect or a set of them as text, see it at several moments beside a
//! person, and read what it does in words.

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
use voxel_api::flare_run::{Body, Cue, Flares, SetOn, Shelf, Target, colour, moments, put};
use voxel_api::lighting::Lighting;
use voxel_api::render::{CameraPose, Image, ViewRequest, WorldRef, look_angles};
use voxel_api::session::figures::{Figure, STILL};
use voxel_api::session::flares::{FlareInfo, FlareSetInfo};
use voxel_api::{ApiError, ApiResult, Session};
use voxel_flare::{Flare, Frame, Report, Set, View};
use voxel_gen::{Edit, EditList, EditMode, Generator, Shape, flat::Flat};

use crate::image as im;
use crate::render_tools::{image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Most moments one look shows.
const MOST: usize = 12;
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
pub struct FlareLookArgs {
    /// A saved or built-in effect...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a Flare text, without saving it.
    #[serde(default)]
    pub source: Option<String>,
    /// It is a set: give a clip whose moments start its effects.
    #[serde(default)]
    pub set: bool,
    /// Seconds after the start to show, at most 12. Default: six over its
    /// life.
    #[serde(default)]
    pub times: Vec<f64>,
    /// A clip the person beside it plays from the start, so that effects on
    /// a hand or a sword draw their trail: "punch".
    #[serde(default)]
    pub clip: Option<String>,
    /// The person's rig (default "human").
    #[serde(default)]
    pub rig: Option<String>,
    /// The part of the rig it hangs on, as in game.flare.
    #[serde(default)]
    pub part: Option<String>,
    /// Where beams and dashes go; default 6 m ahead, chest high.
    #[serde(default)]
    pub target: Option<[f64; 3]>,
    #[serde(default)]
    pub scale: Option<f64>,
    /// Colours in place of its own: {"main": "#40a0ff"}.
    #[serde(default)]
    pub colors: std::collections::BTreeMap<String, String>,
    /// A dark night in place of a grey day.
    #[serde(default)]
    pub night: bool,
    /// Where to look from: "side" (default), "front", "back", "above".
    #[serde(default)]
    pub from: Option<String>,
    /// Width of each picture (default 320); 16:10.
    #[serde(default)]
    pub tile_width: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FlareLooked {
    pub name: String,
    /// What it does, in words and numbers (effects).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
    /// What a set starts (sets): event name, effects.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub on: std::collections::BTreeMap<String, Vec<String>>,
    /// The moments shown, seconds, and how many shapes each draws.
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

/// What is drawn: one world for every moment.
struct Stand {
    name: String,
    report: Option<Report>,
    on: std::collections::BTreeMap<String, Vec<String>>,
    worlds: Vec<(f64, WorldRef)>,
    camera: CameraPose,
    notes: Vec<String>,
}

fn all_times(times: &[f64], length: f64) -> ApiResult<Vec<f64>> {
    if times.len() > MOST || times.iter().any(|t| !(0.0..=60.0).contains(t)) {
        return Err(ApiError::invalid("times", format!("at most {MOST} moments, 0 to 60 s")));
    }
    if !times.is_empty() {
        return Ok(times.to_vec());
    }
    // More of the start: that is where hits are at their biggest.
    Ok((0..6).map(|i| length * ((i as f64 + 0.35) / 6.0).powf(1.4)).collect())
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

fn stand(s: &Session, a: &FlareLookArgs, aspect: f32) -> ApiResult<Stand> {
    let name = a.name.clone().unwrap_or_else(|| TRY.into());
    let source = match (&a.source, &a.name) {
        (Some(t), _) => t.clone(),
        (None, Some(n)) => s.flare_source(n, a.set)?,
        _ => return Err(ApiError::invalid("name", "give the name of an effect, or a Flare text as source")),
    };
    for (n, c) in &a.colors {
        if colour(c).is_none() {
            return Err(ApiError::invalid(format!("colors.{n}"), format!("'{c}' is not \"#rrggbb\"")));
        }
    }
    if a.scale.is_some_and(|k| !(0.05..=50.0).contains(&k)) {
        return Err(ApiError::invalid("scale", "0.05 to 50"));
    }
    let mut shelf = Trying {
        session: s,
        flare: None,
        set: None,
    };
    let mut notes = Vec::new();
    let rig_name = a.rig.as_deref().unwrap_or("human");
    let rig = s.rig_get(rig_name).map_err(|e| e.with_field("rig"))?;
    let clip = match &a.clip {
        Some(c) => Some(rig.clips.get(c).ok_or_else(|| {
            let all: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
            ApiError::invalid("clip", format!("rig '{rig_name}' has no clip '{c}'")).with_hint(format!("clips: {}", all.join(", ")))
        })?),
        None => None,
    };
    let (mut length, mut report, mut on) = (1.0, None, Default::default());
    if a.set {
        let set = s.flare_set_read(&source)?;
        on = set.on.clone();
        match clip {
            Some(c) => {
                length = c.length + 0.4;
                if !c.events.iter().any(|e| set.on.contains_key(&e.name)) {
                    let have: Vec<&str> = c.events.iter().map(|e| e.name.as_str()).collect();
                    notes.push(format!(
                        "no moment of this clip starts an effect; its events: {}",
                        if have.is_empty() { "none".into() } else { have.join(", ") }
                    ));
                }
            }
            None => notes.push("give a clip to see the set at work, for example clip: \"punch\"".into()),
        }
        shelf.set = Some(Arc::new(set));
    } else {
        let f = voxel_api::session::flares::parse(&source)?;
        length = if f.seconds > 0.0 { f.seconds } else { length };
        report = Some(voxel_flare::report(&f));
        shelf.flare = Some(Arc::new(f));
    }
    let times = all_times(&a.times, length)?;

    let auto = voxel_anim::pick_clip(&rig, STILL);
    let playing = a.clip.as_deref().map(|c| Playing::new(c, 0.0));
    let pose = |t: f64| rig.pose_with(auto, playing.filter(|_| t >= 0.0), t.max(0.0));
    let body = |t: f64| Body::posed(&rig, &pose(t), DVec3::ZERO, 0.0, 1.0, &[], |_| None);
    let person = body(0.0);
    if let Some(p) = &a.part
        && !person.has(p)
    {
        return Err(ApiError::invalid("part", format!("rig '{rig_name}' has no part '{p}'"))
            .with_hint(format!("parts: {}", person.names().join(", "))));
    }
    // First without drawing, to see how far it reaches: then the camera.
    let side = match a.from.as_deref().unwrap_or("side") {
        "side" => DVec3::new(0.25, 0.22, 1.0),
        "front" => DVec3::new(1.0, 0.22, 0.25),
        "back" => DVec3::new(-1.0, 0.35, 0.25),
        "above" => DVec3::new(-0.05, 1.0, 0.6),
        f => return Err(ApiError::invalid("from", format!("'{f}' is not side, front, back or above"))),
    }
    .normalize();
    let fov: f32 = 50.0;
    let look = |centre: DVec3, far: f64| {
        let eye = centre + side * far;
        let (yaw_deg, pitch_deg) = look_angles(centre - eye);
        CameraPose {
            position: eye.to_array(),
            yaw_deg,
            pitch_deg,
            fov_deg: fov,
        }
    };
    // The whole run up to the last moment, seen from one camera: a person at
    // the origin facing +x.
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by(|a, b| times[*a].total_cmp(&times[*b]));
    let play = |view: &View, step: f64| -> (Vec<Frame>, Vec<String>) {
        let mut run = Flares::default();
        if a.set {
            let on = SetOn {
                entity: ME,
                set: TRY.into(),
                colors: a.colors.clone(),
            };
            run.sets(&shelf, &[on], 0.0);
        } else {
            run.start(
                &shelf,
                Cue {
                    id: ME,
                    name: TRY.into(),
                    start: 0,
                    pos: [0.0; 3],
                    entity: Some(ME),
                    part: a.part.clone(),
                    target: Some(Target::Pos(a.target.unwrap_or([6.0, 1.1, 0.0]))),
                    dir: None,
                    scale: a.scale,
                    colors: a.colors.clone(),
                    stop: None,
                    player: None,
                },
            );
        }
        run.track(ME, 0.0, body(0.0));
        let mut at = 0.0;
        let mut out = vec![Frame::default(); times.len()];
        for &i in &order {
            while at < times[i] {
                let next = (at + step).min(times[i]);
                run.track(ME, next, body(next));
                for m in clip.iter().flat_map(|c| moments(c, at, next, |t| t)) {
                    run.moment(&shelf, ME, &m);
                }
                at = next;
            }
            out[i] = run.look(times[i], view);
        }
        (out, run.take_problems())
    };
    let first = look(DVec3::Y, 8.0);
    let view = Flares::view(&first, aspect);
    let (drawn, _) = play(&view, 1.0 / 30.0);
    let (mut lo, mut hi) = (DVec3::new(-0.4, 0.0, -0.4), DVec3::new(0.4, 1.8, 0.4));
    for f in &drawn {
        bounds(f, view.eye, &mut lo, &mut hi);
    }
    let (lo, hi) = (lo.max(DVec3::splat(-30.0)), hi.min(DVec3::splat(30.0)));
    let far = ((hi - lo).length() * 0.5 / (fov as f64 * 0.5).to_radians().tan() * 1.05).max(3.4);
    let camera = look((lo + hi) * 0.5, far);
    let view = Flares::view(&camera, aspect);
    let (drawn, problems) = play(&view, 1.0 / 120.0);
    notes.extend(problems);
    if drawn.iter().all(|f| f.is_plain() && f.lamps.is_empty()) {
        notes.push("nothing shows at these moments".into());
    }

    // The place: a plain floor in metre squares.
    let light = if a.night {
        Lighting {
            time: Some(0.0),
            ..Default::default()
        }
    } else {
        Lighting::default()
    }
    .params()?;
    let edits = Arc::new(EditList::default());
    for i in -8..8 {
        for k in -8..8 {
            if (i + k) % 2 == 0 {
                edits.push(Edit {
                    shape: Shape::Box {
                        min: DVec3::new(i as f64, -0.0625, k as f64),
                        max: DVec3::new(i as f64 + 1.0, 0.0, k as f64 + 1.0),
                    },
                    mode: EditMode::Paint,
                    material: voxel_core::materials::id::ASPHALT,
                });
            }
        }
    }
    let ground = Generator::Flat(Flat {
        height: 0.0,
        top: voxel_core::materials::id::CONCRETE,
        under: voxel_core::materials::id::CONCRETE,
        top_depth: 0.25,
    });
    let source = ground.source(1, edits.clone());
    let worlds = times
        .iter()
        .zip(drawn)
        .map(|(t, f)| {
            let fig = Figure {
                pos: DVec3::ZERO,
                yaw: 0.0,
                rot: None,
                scale: 1.0,
                model: None,
                rig: Some(rig_name),
                clip: playing,
                motion: STILL,
                attached: &[],
            };
            let (objects, people) = s.scene(&[fig], *t);
            let mut w = WorldRef {
                name: "flare look".into(),
                source: source.clone(),
                edits: edits.clone(),
                palette: s.palette(),
                light,
                objects: Arc::new(objects),
                lamps: Default::default(),
                flares: Default::default(),
                people: Arc::new(people),
            };
            put(&mut w, f);
            (*t, w)
        })
        .collect();
    Ok(Stand {
        name,
        report,
        on,
        worlds,
        camera,
        notes,
    })
}

impl VoxelServer {
    /// The report of an effect or a set, and its picture when wanted.
    async fn flare_answer(&self, ct: CancellationToken, a: FlareLookArgs) -> ApiResult<(FlareLooked, Image)> {
        let tw = size("tile_width", a.tile_width.unwrap_or(320))?;
        let th = (tw * 5 / 8).max(16);
        let st = self.session_call(move |s| stand(s, &a, tw as f32 / th as f32)).await?;
        let mut tiles = Vec::new();
        let mut shown = Vec::new();
        let mut last = None;
        for (t, world) in st.worlds {
            let shapes = world.flares.quads.len();
            shown.push(FlareShown {
                t: (t * 1000.0).round() / 1000.0,
                shapes,
            });
            let view = ViewRequest {
                camera: st.camera,
                width: tw,
                height: th,
                view: Default::default(),
            };
            let (mut imgs, root, dir, info) = self.render_world_views(ct.clone(), Some(world), vec![view]).await?;
            tiles.push((imgs.remove(0), format!("{t:.2} s")));
            last = Some((root, dir, info));
        }
        let (root, dir, info) = last.ok_or_else(|| ApiError::invalid("times", "give at least one time"))?;
        let sheet = im::contact_sheet(&tiles, (tiles.len() as u32).min(3));
        let path = save(&dir, &format!("flare-{}", st.name), &sheet)?;
        let mut notes = st.notes;
        notes.push("the person is 1.8 m tall and faces along the effect; floor squares are 1 m".into());
        if info.software {
            notes.push("rendered on a software GPU: correct but slow".into());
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
        description = "Flare, the engine's language for drawn visual effects (anime hits, auras, sword trails, beams, shockwaves, smoke, flashes of the whole picture): the whole reference, and every ready effect and set of the project and the engine. Read it before flare_write. For small cubes of dust, sparks or rain see effect_save instead.",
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
        description = "Write a drawn effect in Flare and save it (assets/flares/<name>.flare), or with set: true a set, which says what effects the moments of a character's movements start (assets/flares/<name>.set). A mistake comes back with its line and how to fix it, and nothing is saved. Answers with a report in words: what happens when, how long and how far, what to fix; picture: true also draws it at six moments. Scripts start an effect with game.flare(name, where, options) and give a character a set with game.flare_set(id, set). Example: {\"name\": \"my_hit\", \"source\": \"...\", \"picture\": true} (flare_source of a ready effect shows how one is written).",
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
        description = "See a drawn effect at several moments beside a person 1.8 m tall on a plain floor, with its report, without a game and without changing anything: a saved or ready one by name, or a Flare text as source to try it before saving. The person can play a clip meanwhile, so that trails on a hand or a sword show ({\"name\": \"slash\", \"clip\": \"punch\", \"part\": \"hand_r\"}); with set: true the clip's moments start the set's effects. times (seconds), target for beams, scale, colors, from (side, front, back, above) and night change the look. How it looks in the game itself: play_view and play_record.",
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
