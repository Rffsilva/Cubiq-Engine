//! Models written in Clay, the engine's 3D model language (crate
//! voxel-clay): the text is kept in `assets/clay/<name>.clay`, and becomes
//! a prefab with its own materials and, if it has joints, a rig.
//!
//! Building a model takes seconds, so [`build`] works without a session;
//! only [`Session::clay_save`] needs the project.

use std::collections::{BTreeSet, HashMap, HashSet};

use glam::IVec3;
use schemars::JsonSchema;
use serde::Serialize;
use voxel_clay::model::Surface;
use voxel_clay::report::{Report, report};
use voxel_clay::{Field, Fine, Mesh, Model, Paint};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};
pub use voxel_project::Look;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::{DETAILS, DETAILS_HELP, VOXEL};
use crate::materials::{MAX_PROJECT_MATERIALS, MaterialSpec, ProjectMaterial};
use crate::people::{Person, text};
use crate::prefabs::{PrefabInfo, check_description};
use crate::session::Session;
use crate::session::rigs::RigInfo;

/// Largest text: a copy of a detailed model runs to a few MB.
const MAX_SOURCE: usize = 16 << 20;
/// A rig whose `smooth` starts so is drawn as that smooth Clay model.
pub const CLAY: &str = "clay/";
/// Whether people in voxels are plain boxes when neither their text nor the
/// game says.
const BLOCKY: bool = true;
/// Said by the prefab of a model whose person is blocky.
const AS_BLOCKY: &str = ", blocky people";
/// Most parts a rig made from a model gets; small ones join their parent.
const RIG_PARTS: usize = 48;

/// Voxels of a model or of one of its parts, with the box they fill.
struct Cells {
    lo: IVec3,
    size: IVec3,
    cells: Vec<(IVec3, Paint)>,
}

/// A model's voxels to cut into parts.
struct Filled {
    cells: Vec<(IVec3, Paint, u32)>,
    /// Those of parts hidden behind others.
    under: Vec<(IVec3, Paint, u32)>,
    /// Cells that a part must not get from the one beside it.
    alone: Vec<(IVec3, u32)>,
}

struct RigPart {
    name: String,
    parent: Option<usize>,
    /// Joint, metres from the model's origin.
    joint: glam::Vec3,
    /// Model voxels to a world voxel.
    detail: u8,
    cells: Cells,
}

/// A model worked out and looked at, ready to save.
pub struct Built {
    pub source: String,
    pub model: Model,
    pub mesh: Mesh,
    pub report: Report,
    detail: u8,
    whole: Cells,
    /// Where its feet stand, metres.
    floor: f32,
    rig: Vec<RigPart>,
    /// The smooth model as a GLB file, with `output smooth`.
    smooth: Option<Vec<u8>>,
    /// Who it is, when the text says hair, clothes or skin: `smooth` is then
    /// only what else they wear.
    person: Option<Person>,
    /// Why it is in voxels although the game's look is smooth.
    pub why: Option<String>,
}

/// The prefab of one part of a model.
fn part_prefab(model: &str, part: &str) -> String {
    let (short, part): (String, String) = (model.chars().take(28).collect(), part.chars().take(34).collect());
    format!("{short}--{part}")
}

impl Built {
    /// The whole model's box, voxels, and which of them are filled (x
    /// fastest, then y, then z).
    pub fn filled(&self) -> (IVec3, Vec<bool>) {
        let s = self.whole.size;
        let mut out = vec![false; s.x as usize * s.y as usize * s.z as usize];
        for (p, _) in &self.whole.cells {
            let q = *p - self.whole.lo;
            out[(q.x + s.x * (q.y + s.y * q.z)) as usize] = true;
        }
        (s, out)
    }

    /// Edge of the whole model's voxels, metres.
    pub fn voxel_m(&self) -> f64 {
        VOXEL / self.detail as f64
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ClaySaved {
    /// `assets/clay/<name>.clay`.
    pub file: String,
    pub prefab: PrefabInfo,
    /// The rig, when the model has joints.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigInfo>,
    /// Materials added for its colours; shades that nearly match one of
    /// another model share it. Writing a model again gives the ones
    /// only its last version used their new colour instead.
    pub new_materials: usize,
    pub notes: Vec<String>,
    /// With `output smooth`: `assets/clay/<name>.glb`, one skin with joint
    /// weights, pictures and coarser copies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smooth: Option<String>,
    /// With `output smooth` and lines for hair, clothes or skin:
    /// `assets/people/<name>.json`, who the rig shows. `smooth` is then
    /// only the other shapes, worn on the same joints.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
}

/// The files of a smooth model, and what its rig is drawn as.
#[derive(Default)]
struct Shown {
    smooth: Option<String>,
    person: Option<String>,
    skin: Option<String>,
}

/// How a game shows its Clay models.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Looks {
    pub look: Look,
    /// Models shown smooth now.
    pub smooth: Vec<String>,
    /// Models shown in voxels now.
    pub voxels: Vec<String>,
    /// Those whose own text says how (`output smooth` or `output voxels`);
    /// the game's look leaves them alone.
    pub own: Vec<String>,
    /// Those that do not follow the look yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// What the last version of a model had, and what the rest of the project
/// uses.
#[derive(Default)]
struct Old {
    without: crate::clean::Without,
    models: HashSet<String>,
    used: crate::clean::Usage,
}

struct Colours {
    map: HashMap<(usize, [u8; 3]), u16>,
    /// How many materials were added.
    new: usize,
    /// Materials only the last version used.
    left: HashSet<u16>,
}

/// Shades of one model this close (CIE Lab, where 2 to 3 is the least most
/// people can tell side by side) become one.
const SAME_SHADE: f32 = 3.0;

/// How close a shade and its roughness must be to share a material with
/// another model: a little less close once the table is half full.
pub(crate) fn near(materials: usize) -> (f32, f32) {
    if materials * 2 > MAX_PROJECT_MATERIALS {
        (5.0, 0.25)
    } else {
        (SAME_SHADE, 0.1)
    }
}

pub(crate) fn looks(c: [u8; 3]) -> glam::Vec3 {
    voxel_clay::compare::lab(glam::Vec3::from_array(c.map(|v| v as f32)) / 255.0)
}

/// The Clay model a material was made for, if it still has the name and the
/// description it got then.
pub(crate) fn made_for(m: &ProjectMaterial) -> Option<&str> {
    let (kind, model) = m.description.strip_prefix("a ")?.split_once("colour of the model ")?;
    let number = m.name.rsplit_once('_')?.1;
    (KINDS.contains(&kind) && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(model)
}

const KINDS: [&str; 4] = ["", "metal ", "glowing ", "see-through "];

fn about(kind: &str, model: &str) -> String {
    format!("a {kind}colour of the model {model}")
}

/// Picks at most `k` colours to stand for all of them, and no more than
/// one can tell apart. How far apart they
/// look counts for more than how often they are used, so that a pair of
/// small bright eyes keeps its colour in a big dark model.
fn few_colours(hist: &HashMap<[u8; 3], u64>, k: usize) -> HashMap<[u8; 3], [u8; 3]> {
    let mut all: Vec<([u8; 3], u64)> = hist.iter().map(|(c, n)| (*c, *n)).collect();
    all.sort_unstable_by_key(|c| (std::cmp::Reverse(c.1), c.0));
    let rgb = |c: [u8; 3]| glam::Vec3::from_array(c.map(|v| v as f32));
    let looks: Vec<glam::Vec3> = all.iter().map(|c| looks(c.0)).collect();
    // Each new one is the worst served so far.
    let Some(first) = looks.first() else { return HashMap::new() };
    let mut picks = vec![*first];
    let mut far: Vec<f32> = looks.iter().map(|l| l.distance_squared(picks[0])).collect();
    while picks.len() < k && far.iter().any(|f| *f > SAME_SHADE * SAME_SHADE) {
        let need = |i: usize| far[i] * (all[i].1 as f32).powf(0.25);
        let Some(i) = (0..all.len()).max_by(|a, b| need(*a).total_cmp(&need(*b)).then(b.cmp(a))) else {
            break;
        };
        picks.push(looks[i]);
        for (f, l) in far.iter_mut().zip(&looks) {
            *f = f.min(l.distance_squared(looks[i]));
        }
    }
    // Then each moves to the middle of those it stands for.
    let mut own = vec![0; all.len()];
    let mut mean = vec![(glam::Vec3::ZERO, 0.0f32); picks.len()];
    for _ in 0..5 {
        let mut mid = vec![(glam::Vec3::ZERO, 0.0f32); picks.len()];
        mean.fill((glam::Vec3::ZERO, 0.0));
        for (i, l) in looks.iter().enumerate() {
            own[i] = (0..picks.len())
                .min_by(|a, b| l.distance_squared(picks[*a]).total_cmp(&l.distance_squared(picks[*b])))
                .unwrap_or(0);
            let n = all[i].1 as f32;
            mid[own[i]].0 += *l * n;
            mid[own[i]].1 += n;
            mean[own[i]].0 += rgb(all[i].0) * n;
            mean[own[i]].1 += n;
        }
        for (p, m) in picks.iter_mut().zip(mid) {
            if m.1 > 0.0 {
                *p = m.0 / m.1;
            }
        }
    }
    let out = |i: usize| (mean[i].0 / mean[i].1.max(1.0)).round().to_array().map(|v| v as u8);
    all.iter().zip(&own).map(|(c, i)| (c.0, out(*i))).collect()
}

/// A model as one smooth jointed skin in a GLB file, and its faces.
/// `middle`: of the voxel model that stands for it.
pub fn smooth_glb(m: &Model, middle: Option<glam::Vec3>) -> ApiResult<(Vec<u8>, usize)> {
    let s = voxel_clay::smooth::smooth(m, voxel_clay::smooth::Care::fit(m)).map_err(|e| ApiError::invalid("source", e))?;
    let own: usize = s.pieces.iter().map(|p| p.levels[0].len()).sum();
    let body = m.body.as_ref().map_or(0, |b| {
        let shown = b.shown(m);
        b.drawn().map(|n| b.faces(&shown, n, 0).len()).sum()
    });
    Ok((voxel_clay::smooth::glb(m, &s, true, middle), own + body))
}

/// The person that a smooth text with hair, clothes or skin describes, and
/// a GLB of the other shapes in it (armour, hats, a sword) on the same
/// joints.
pub fn dressed(m: &Model) -> ApiResult<Option<(Person, Option<Vec<u8>>)>> {
    if !m.smooth || m.dress.is_none() {
        return Ok(None);
    }
    let Some(p) = text::person(m).map_err(|e| ApiError::invalid("source", e))? else {
        return Ok(None);
    };
    let more = !m.figures.is_empty()
        || m.items
            .iter()
            .any(|i| i.word != voxel_clay::body::WORD && i.op == voxel_clay::model::Op::Add);
    let worn = if more {
        let s = voxel_clay::smooth::smooth(m, voxel_clay::smooth::Care::fit(m)).map_err(|e| ApiError::invalid("source", e))?;
        Some(voxel_clay::smooth::glb(m, &s, false, None))
    } else {
        None
    };
    Ok(Some((p, worn)))
}

/// Reads a text; mistakes name their line.
pub fn parse(source: &str, style: Option<&str>) -> ApiResult<Model> {
    if source.len() > MAX_SOURCE {
        return Err(ApiError::new(ErrorCode::LimitExceeded, "a Clay text is at most 16 MB").with_field("source"));
    }
    let style = match style {
        None => None,
        Some(s) => Some(voxel_clay::style(s).ok_or_else(|| {
            let all: Vec<&str> = voxel_clay::styles().iter().map(|s| s.name.as_str()).collect();
            ApiError::invalid("style", format!("there is no style '{s}'")).with_hint(format!("styles: {}", all.join(" ")))
        })?),
    };
    let bad = |e: String| ApiError::invalid("source", e).with_hint("model_language has the whole language; nothing was saved");
    let mut m = voxel_clay::parse_with(source, style).map_err(|e| bad(e.to_string()))?;
    text::dress(&mut m).map_err(bad)?;
    Ok(m)
}

/// The `clay` command line with the engine's hair and clothes.
pub fn command(args: &[String]) -> Result<(), String> {
    voxel_clay::cli::run(args, |text, style| parse(text, style).map_err(|e| e.message))
}

/// The report on a model as it stands when posed.
pub fn look(model: &Model) -> (Model, Mesh, Report) {
    let m = model.posed();
    let mesh = voxel_clay::mesh(&m, Fine::default());
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&mesh, &names, Some(&m));
    (m, mesh, r)
}

fn boxed(cells: Vec<(IVec3, Paint)>) -> Cells {
    if cells.is_empty() {
        return Cells {
            lo: IVec3::ZERO,
            size: IVec3::ZERO,
            cells,
        };
    }
    let (lo, hi) = cells.iter().fold((IVec3::MAX, IVec3::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
    Cells {
        lo,
        size: hi - lo + IVec3::ONE,
        cells,
    }
}

/// Heads and hands, with all that sits on them (jaws, fingers, horns): the
/// parts people look at closely.
fn looked_at(m: &Model) -> Vec<bool> {
    let on = |i: usize| {
        let mut p = Some(i);
        while let Some(q) = p {
            if matches!(m.parts[q].stem.as_str(), "head" | "hand") {
                return true;
            }
            p = m.parts[q].parent;
        }
        false
    };
    (0..m.parts.len()).map(on).collect()
}

/// How fine to make a model: `detail` and `close_detail` are model voxels to
/// a world voxel (1, 2, 4, 8 or 16).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fineness {
    /// None: 4 (1.6 cm) for a thing, 8 (8 mm) for a rig up to 4 m, less
    /// for bigger ones.
    pub detail: Option<u8>,
    /// Heads and hands of a rig. None: twice as fine as the rest of it when
    /// that was left out too, otherwise the same.
    pub close: Option<u8>,
    /// The game's, for a text that does not say how to show the model.
    pub look: Look,
}

/// Shows a model as the game does, unless its text says how.
pub fn follow(m: &mut Model, look: Look) {
    if !m.told {
        m.smooth = match look {
            Look::Voxels | Look::Blocky | Look::Lifelike => false,
            Look::SmoothCharacters => m.alive(),
            Look::Smooth => true,
        };
    }
    m.blocky = m.blocky.or(match look {
        Look::Blocky => Some(true),
        Look::Lifelike => Some(false),
        _ => None,
    });
}

/// Whether people in this model are drawn in plain boxes.
fn blocky(m: &Model) -> bool {
    !m.smooth && m.body.is_some() && m.figures.is_empty() && m.blocky.unwrap_or(BLOCKY)
}

/// The model as the game shows it, `look` being the game's: a person in
/// voxels may be blocky. Otherwise as [`look`] does.
pub fn shown(model: &Model, game: Look) -> ApiResult<(Model, Mesh, Report)> {
    let mut m = model.clone();
    follow(&mut m, game);
    if blocky(&m)
        && let Some(t) = blocky_person(&m)?
    {
        return Ok((t.model, t.mesh, t.report));
    }
    Ok(look(model))
}

/// Works a text out. `rig`: also cut it at its joints.
pub fn build(source: &str, fine: Fineness, rig: bool) -> ApiResult<Built> {
    for (field, d) in [("detail", fine.detail), ("close_detail", fine.close)] {
        if d.is_some_and(|d| !DETAILS.contains(&d)) {
            return Err(ApiError::invalid(field, DETAILS_HELP));
        }
    }
    let mut model = parse(source, None)?;
    follow(&mut model, fine.look);
    if blocky(&model)
        && let Some(mut t) = blocky_person(&model)?
    {
        t.source = source.into();
        if !rig {
            t.rig.clear();
        }
        return Ok(t);
    }
    if voxel_clay::mesh::is_empty(&model) && model.figures.is_empty() {
        return Err(ApiError::invalid("source", "the model has no shapes").with_hint("add one, for example: ball size=0.5"));
    }
    let posed = model.posed();
    let flat = posed.flat();
    let f = Field::new(&flat);
    let size = (f.hi - f.lo).as_dvec3();
    let fits = |d: u8| {
        let n = (size / (VOXEL / d as f64)).ceil() + 2.0;
        n.max_element() <= MAX_MODEL_EDGE as f64 && n.x * n.y * n.z <= MAX_MODEL_VOXELS as f64
    };
    let rig = rig && model.parts.len() > 1;
    // A rig is stored part by part, so its parts may be finer than one
    // prefab of the whole can be.
    let tall = |d: u8| size.max_element() / (VOXEL / d as f64);
    let rig_detail = match fine.detail {
        Some(d) if tall(d) <= MAX_MODEL_EDGE as f64 => d,
        Some(_) => {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a model {:.1} m long is too big for that detail", size.max_element()),
            )
            .with_field("detail")
            .with_hint("leave detail out to get one that fits"));
        }
        // Its biggest part must fit one prefab's box too: a big lid that
        // moves is cut out of the whole, so the whole has to fit.
        None => [8, 4, 2].into_iter().find(|d| tall(*d) <= RIG_VOXELS && fits(*d)).unwrap_or(1),
    };
    let detail = match fine.detail {
        Some(d) if fits(d) => d,
        Some(_) if fits(1) && !rig => {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "a model of {:.1} x {:.1} x {:.1} m is too big for that detail",
                    size.x, size.y, size.z
                ),
            )
            .with_field("detail")
            .with_hint("leave detail out to get the finest that fits"));
        }
        most => [16, 8, 4, 2, 1]
            .into_iter()
            .filter(|d| *d <= most.unwrap_or(if rig { rig_detail } else { 4 }))
            .find(|d| fits(*d))
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::LimitExceeded,
                    format!(
                        "the model is {:.1} x {:.1} x {:.1} m: too big for one prefab",
                        size.x, size.y, size.z
                    ),
                )
                .with_field("source")
                .with_hint(format!(
                    "at most {:.0} m on a side and {MAX_MODEL_VOXELS} voxels in its box; make it smaller, or write it as several models",
                    MAX_MODEL_EDGE as f64 * VOXEL
                ))
            })?,
    };
    let cell = (VOXEL / detail as f64) as f32;
    // The cells that show, and those of parts hidden behind others.
    let voxels = |m: &Model, cell: f32, within: &[(glam::Vec3, glam::Vec3)], under: bool| {
        let v = voxel_clay::voxels::voxels_in(m, cell, true, within, under);
        let from = (v.origin / cell).round().as_ivec3();
        let place = |c: Vec<(IVec3, Paint, u32)>| c.into_iter().map(|(p, c, part)| (p + from, c, part)).collect::<Vec<_>>();
        let alone = v.alone.into_iter().map(|c| (c.0 + from, c.1)).collect();
        Filled {
            cells: place(v.cells),
            under: place(v.under),
            alone,
        }
    };
    // A model that is not posed looks the same as its rig.
    let same = rig && model.poses.is_empty() && detail == rig_detail;
    let shown = voxels(&posed, cell, &[], same);
    let whole = boxed(shown.cells.iter().map(|c| (c.0, c.1)).collect());
    if whole.cells.is_empty() {
        return Err(ApiError::invalid(
            "source",
            format!("at {:.1} mm a voxel nothing of the model is left: it is too small", cell * 1000.0),
        )
        .with_hint("sizes are in metres"));
    }
    let mut floor = 0.0;
    let mut parts = Vec::new();
    if rig {
        let cell = (VOXEL / rig_detail as f64) as f32;
        let filled = if same { shown } else { voxels(&model, cell, &[], true) };
        floor = filled.cells.iter().map(|c| c.0.y).min().unwrap_or(0) as f32 * cell;
        let cut = Cut::new(&model, &filled.cells, cell);
        parts = cut.parts(&model, filled, rig_detail);
        let close = fine
            .close
            .unwrap_or(if fine.detail.is_none() { rig_detail * 2 } else { rig_detail });
        if close > rig_detail {
            finer(&model, &cut, &mut parts, close, voxels);
        }
    }
    let (_, mesh, report) = look(&model);
    let middle = (whole.lo.as_vec3() + whole.size.as_vec3() * 0.5) * cell;
    let mut why = None;
    let made = || -> ApiResult<(Option<Person>, Option<Vec<u8>>)> {
        Ok(match if rig { dressed(&model)? } else { None } {
            Some((p, worn)) => (Some(p), worn),
            None if model.smooth => (None, Some(smooth_glb(&model, Some(middle))?.0)),
            None => (None, None),
        })
    };
    let (person, smooth) = match made() {
        // The text did not ask for smooth: voxels it is, and the answer
        // says so.
        Err(e) if !model.told => {
            why = Some(e.message);
            (None, None)
        }
        r => r?,
    };
    Ok(Built {
        smooth,
        person,
        why,
        source: source.into(),
        model,
        mesh,
        report,
        detail,
        whole,
        floor,
        rig: parts,
    })
}

/// The turn by quarters nearest to one.
fn square(m: glam::Mat3) -> glam::Mat3 {
    let mut free = [true; 3];
    let mut cols = [glam::Vec3::ZERO; 3];
    let mut order = [0, 1, 2];
    let most = |c: glam::Vec3| c.abs().max_element();
    order.sort_by(|a, b| most(m.col(*b)).total_cmp(&most(m.col(*a))));
    for k in &order[..2] {
        let c = m.col(*k);
        let ax = (0..3)
            .filter(|a| free[*a])
            .max_by(|a, b| c[*a].abs().total_cmp(&c[*b].abs()))
            .unwrap_or(0);
        free[ax] = false;
        cols[*k][ax] = c[ax].signum();
    }
    let k = order[2];
    cols[k] = cols[(k + 1) % 3].cross(cols[(k + 2) % 3]);
    glam::Mat3::from_cols(cols[0], cols[1], cols[2])
}

/// A person in voxels: drawn cube by cube, with the text's other
/// shapes on its limbs, sized to it. None for a text without a person, or
/// with more of them that stand still.
fn blocky_person(m: &Model) -> ApiResult<Option<Built>> {
    use crate::people::blocky::{CELL, DETAIL, LIMBS, draw};
    let Some(body) = m.body.as_ref().filter(|_| m.figures.is_empty()) else {
        return Ok(None);
    };
    let bad = |e: String| ApiError::invalid("source", e);
    let who = voxel_human::parse(&body.words).map_err(bad)?;
    if who.bust.is_some() {
        return Ok(None);
    }
    let person = match text::person(m).map_err(bad)? {
        Some(p) => p,
        None => serde_json::from_value(serde_json::json!({
            "body": body.words, "skin": voxel_clay::model::to_hex(m.colours[body.colours[0]].rgb),
        }))
        .map_err(|e| bad(e.to_string()))?,
    };
    let mut t = draw(&person, &who);
    // The limb each of the model's parts goes with.
    let limb_named = |n: &str| LIMBS.iter().position(|l| l.0 == n);
    let own: Vec<usize> = (0..m.parts.len())
        .map(|mut i| {
            loop {
                if let Some(l) = limb_named(&m.parts[i].name) {
                    return l;
                }
                match m.parts[i].parent {
                    Some(p) => i = p,
                    None => return 0,
                }
            }
        })
        .collect();
    let joint_of = |l: usize| m.parts.iter().find(|p| p.name == LIMBS[l].0).map(|p| p.joint());
    let there: Vec<bool> = (0..LIMBS.len()).map(|l| joint_of(l).is_some()).collect();
    let moved: Vec<glam::Affine3A> = own
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let s = t.grown[*l];
            let from = joint_of(*l).unwrap_or_default();
            let lift = if LIMBS[*l].0 == "head" { t.lift } else { 0.0 };
            if LIMBS[*l].0.starts_with("hand") && !body.part.contains(&Some(i)) {
                // A thing in a hand lies along the cubes, in the middle of it.
                let f = m.parts[i].frame;
                let straight = glam::Affine3A::from_mat3(square(glam::Mat3::from(f.matrix3)));
                let grip = t.joints[*l] * CELL + glam::Vec3::new(0.5, -t.grip, 0.0) * CELL;
                return glam::Affine3A::from_translation(grip) * straight * glam::Affine3A::from_scale(s) * f.inverse();
            }
            glam::Affine3A::from_translation((t.joints[*l] + glam::Vec3::Y * lift) * CELL)
                * glam::Affine3A::from_scale(s)
                * glam::Affine3A::from_translation(-from)
        })
        .collect();
    // Shapes of the text that are not the body, each on its limb.
    let mut more = voxel_clay::body::without(m);
    for i in &mut more.items {
        i.place(moved[i.part] * i.frame);
    }
    for (p, a) in more.parts.iter_mut().zip(&moved) {
        p.frame = *a * p.frame;
    }
    more.poses.clear();
    let mut extra: Vec<Vec<(IVec3, Paint)>> = vec![Vec::new(); m.parts.len()];
    if !voxel_clay::mesh::is_empty(&more) {
        let v = voxel_clay::voxels::voxels(&more, CELL, true);
        let from = (v.origin / CELL).round().as_ivec3();
        for (p, c, part) in v.cells {
            extra[part as usize].push((p + from, c));
        }
    }
    let of_body = |i: usize| body.part.contains(&Some(i));
    let mut on = vec![HashMap::new(); LIMBS.len()];
    for (i, cells) in extra.iter().enumerate() {
        on[own[i]].extend(cells.iter().copied());
    }
    t.under(&on);
    let mut limbs = std::mem::take(&mut t.cells);
    for (i, cells) in extra.iter().enumerate().filter(|e| !of_body(e.0)) {
        for (c, _) in cells {
            limbs[own[i]].remove(c);
        }
    }
    // Under a hat the head is no wider than the hat.
    if let Some(head) = limb_named("head") {
        let mut on: HashMap<(i32, i32), i32> = HashMap::new();
        for (c, _) in extra.iter().enumerate().filter(|e| own[e.0] == head).flat_map(|e| e.1) {
            let top = on.entry((c.x, c.z)).or_insert(c.y);
            *top = (*top).max(c.y);
        }
        let crown = limbs[head].keys().map(|c| c.y).max().unwrap_or(0);
        if on.get(&(0, 0)).is_some_and(|y| *y > crown - 2) {
            let brim = extra.iter().enumerate().filter(|e| own[e.0] == head).flat_map(|e| e.1);
            let brim = brim.filter(|c| c.0.y > crown - 12).map(|c| c.0.y).min().unwrap_or(crown);
            limbs[head].retain(|c, _| c.y <= brim || on.get(&(c.x, c.z)).is_some_and(|y| *y > c.y));
        }
    }
    let mut rig: Vec<RigPart> = Vec::new();
    let mut place = vec![None; LIMBS.len()];
    for (i, cells) in extra.iter().enumerate() {
        if of_body(i) {
            limbs[own[i]].extend(cells.iter().copied());
        }
    }
    let boxed_sorted = |c: HashMap<IVec3, Paint>| {
        let mut c: Vec<_> = c.into_iter().collect();
        c.sort_by_key(|c| c.0.to_array());
        boxed(c)
    };
    for (l, cells) in limbs.into_iter().enumerate() {
        if !there[l] || cells.is_empty() {
            continue;
        }
        place[l] = Some(rig.len());
        let mut up = LIMBS[l].1;
        while let Some(u) = up.filter(|u| place[*u].is_none()) {
            up = LIMBS[u].1;
        }
        rig.push(RigPart {
            name: LIMBS[l].0.into(),
            parent: up.and_then(|u| place[u]),
            joint: t.joints[l] * CELL,
            detail: DETAIL,
            cells: boxed_sorted(cells),
        });
    }
    let mut at = vec![None; m.parts.len()];
    for (i, cells) in extra.into_iter().enumerate() {
        if of_body(i) || cells.is_empty() {
            continue;
        }
        let mut up = m.parts[i].parent;
        while let Some(u) = up.filter(|u| at[*u].is_none() && !of_body(*u)) {
            up = m.parts[u].parent;
        }
        let parent = up.and_then(|u| at[u].or(place[own[u]]));
        at[i] = Some(rig.len());
        rig.push(RigPart {
            name: m.parts[i].name.clone(),
            parent,
            joint: more.parts[i].joint(),
            detail: DETAIL,
            cells: boxed(cells),
        });
    }
    // The whole of it as it stands.
    let posed = m.posed();
    let turn = |name: &str| {
        let i = m.parts.iter().position(|p| p.name == name)?;
        let r = glam::Quat::from_mat3a(&(posed.parts[i].frame * m.parts[i].frame.inverse()).matrix3);
        Some(r.normalize())
    };
    let mut stands: Vec<glam::Affine3A> = Vec::new();
    let mut whole: HashMap<IVec3, (Paint, u32)> = HashMap::new();
    for p in &rig {
        let of = m.parts.iter().position(|q| q.name == p.name).unwrap_or(0) as u32;
        let r = turn(&p.name).unwrap_or(glam::Quat::IDENTITY);
        let to = p.parent.map_or(p.joint, |u| stands[u].transform_point3(p.joint));
        let a = glam::Affine3A::from_rotation_translation(r, to) * glam::Affine3A::from_translation(-p.joint);
        stands.push(a);
        if r.angle_between(glam::Quat::IDENTITY) < 1e-3 && (to - p.joint).length() < 1e-4 {
            whole.extend(p.cells.cells.iter().map(|c| (c.0, (c.1, of))));
            continue;
        }
        let full: HashMap<IVec3, Paint> = p.cells.cells.iter().copied().collect();
        let back = a.inverse();
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for (c, _) in &p.cells.cells {
            let q = (a.transform_point3((c.as_vec3() + 0.5) * CELL) / CELL).floor().as_ivec3();
            (lo, hi) = (lo.min(q - 1), hi.max(q + 1));
        }
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    let c = IVec3::new(x, y, z);
                    let from = (back.transform_point3((c.as_vec3() + 0.5) * CELL) / CELL).floor().as_ivec3();
                    if let Some(p) = full.get(&from) {
                        whole.insert(c, (*p, of));
                    }
                }
            }
        }
    }
    let mut cells: Vec<_> = whole.into_iter().map(|(c, (p, of))| (c, p, of)).collect();
    cells.sort_by_key(|c| c.0.to_array());
    let mesh = voxel_clay::voxels::faces(&cells, glam::Vec3::ZERO, CELL);
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let mut report = voxel_clay::report::report_drawn(&mesh, &names, m);
    report.facts.push(
        "a blocky figure in voxels of 1.6 cm: `person`, `skin`, `eyes`, `hair` and `wear` say who it is, other shapes are fitted to its limbs. \
         `output voxels lifelike` makes a real body of cubes"
            .into(),
    );
    let whole = boxed(cells.into_iter().map(|c| (c.0, c.1)).collect());
    Ok(Some(Built {
        smooth: None,
        person: None,
        why: None,
        source: String::new(),
        model: posed,
        mesh,
        report,
        detail: DETAIL,
        whole,
        floor: 0.0,
        rig,
    }))
}

/// Fills the heads and hands among `parts` again with finer voxels.
fn finer(
    m: &Model,
    cut: &Cut,
    parts: &mut [RigPart],
    detail: u8,
    voxels: impl Fn(&Model, f32, &[(glam::Vec3, glam::Vec3)], bool) -> Filled,
) {
    let cell = (VOXEL / detail as f64) as f32;
    let looked = looked_at(m);
    let pick: Vec<usize> = (0..parts.len()).filter(|k| looked[cut.ids[*k]]).collect();
    let boxes: Vec<_> = pick
        .iter()
        .map(|k| {
            let p = &parts[*k];
            let was = (VOXEL / p.detail as f64) as f32;
            let lo = p.cells.lo.as_vec3() * was;
            (lo - was, lo + (p.cells.size.as_vec3() + 1.0) * was)
        })
        .collect();
    if boxes.is_empty() {
        return;
    }
    let filled = voxels(m, cell, &boxes, true);
    let again = cut.parts(m, filled, detail);
    for (k, p) in again.into_iter().enumerate() {
        let s = p.cells.size.as_i64vec3();
        let fits = s.max_element() <= MAX_MODEL_EDGE as i64 && s.element_product() <= MAX_MODEL_VOXELS as i64;
        if pick.contains(&k) && !p.cells.cells.is_empty() && fits {
            parts[k] = p;
        }
    }
}

/// Most voxels along a rig's longest side unless a call asks for more:
/// 8 mm voxels up to 4 m, 1.6 cm up to 8 m.
const RIG_VOXELS: f64 = 512.0;

/// Where a model is cut into parts that turn on joints.
struct Cut {
    /// The model's parts that become parts of the rig.
    ids: Vec<usize>,
    /// For each of the model's parts, the rig part it goes to.
    own: Vec<usize>,
    /// For each rig part, the one it hangs on.
    up: Vec<Option<usize>>,
    /// Balls of voxels around joints that go to both sides, so that bending
    /// opens no gap: rig part, its parent, middle and radius in metres.
    balls: Vec<(usize, usize, glam::Vec3, f32)>,
}

impl Cut {
    fn new(m: &Model, cells: &[(IVec3, Paint, u32)], cell: f32) -> Self {
        let n = m.parts.len();
        let mut count = vec![0usize; n];
        for c in cells {
            count[c.2 as usize] += 1;
        }
        let mut kept: Vec<bool> = count.iter().map(|c| *c > 0).collect();
        let above = |kept: &[bool], i: usize| {
            let mut p = m.parts[i].parent;
            while let Some(q) = p {
                if kept[q] {
                    return Some(q);
                }
                p = m.parts[q].parent;
            }
            None
        };
        while kept.iter().filter(|k| **k).count() > RIG_PARTS {
            let Some(i) = (0..n).filter(|i| kept[*i] && above(&kept, *i).is_some()).min_by_key(|i| count[*i]) else {
                break;
            };
            kept[i] = false;
            if let Some(p) = above(&kept, i) {
                count[p] += count[i];
            }
        }
        let ids: Vec<usize> = (0..n).filter(|i| kept[*i]).collect();
        let at = |i: usize| ids.iter().position(|k| *k == i);
        let own = (0..n)
            .map(|i| if kept[i] { Some(i) } else { above(&kept, i) }.and_then(at).unwrap_or(0))
            .collect();
        let up: Vec<Option<usize>> = ids.iter().map(|i| above(&kept, *i).and_then(at)).collect();
        let field = Field::new(m);
        let deep = m.body.as_ref().map(|b| b.depths(m));
        // Clothes bend with the body, so the ball reaches to their outside.
        let dressed = m.body.as_ref().is_some_and(|b| b.outfit.as_ref().is_some_and(|o| o.cloth > 0));
        let outside: Vec<glam::Vec3> = if dressed {
            let full: HashSet<IVec3> = cells.iter().map(|c| c.0).collect();
            let open = |c: IVec3| IVec3::AXES.iter().any(|s| !full.contains(&(c + *s)) || !full.contains(&(c - *s)));
            full.iter().filter(|c| open(**c)).map(|c| (c.as_vec3() + 0.5) * cell).collect()
        } else {
            vec![]
        };
        let balls = ids
            .iter()
            .enumerate()
            .filter_map(|(k, i)| {
                let j = m.parts[*i].joint();
                // As big as the ball that fits inside there.
                let r = -field.whole(j, 1e3);
                let r = deep.as_ref().map_or(r, |d| r.max(d[*i]));
                let worn = outside.iter().map(|p| p.distance_squared(j)).min_by(f32::total_cmp);
                let r = worn.filter(|_| r > 0.0).map_or(r, |d| r.max(d.sqrt() + cell * 0.5));
                Some((k, up[k]?, j, r)).filter(|b| b.3 > 0.0)
            })
            .collect();
        Self { ids, own, up, balls }
    }

    /// The rig's parts from the voxels of the model at rest, in order.
    /// `under` are cells of parts that others hide there: each part is
    /// whole, so that no hole opens where two of them touched.
    fn parts(&self, m: &Model, filled: Filled, detail: u8) -> Vec<RigPart> {
        let alone: HashSet<(IVec3, usize)> = filled.alone.iter().map(|c| (c.0, self.own[c.1 as usize])).collect();
        let cell = (VOXEL / detail as f64) as f32;
        let mut out: Vec<Vec<(IVec3, Paint)>> = vec![Vec::new(); self.ids.len()];
        for (p, c, part) in filled.cells {
            let k = self.own[part as usize];
            out[k].push((p, c));
            let mid = (p.as_vec3() + 0.5) * cell;
            for (kid, par, j, r) in &self.balls {
                if (k == *kid || k == *par) && *r > cell * 0.5 && (mid - *j).length() < *r {
                    let to = if k == *kid { *par } else { *kid };
                    if !alone.contains(&(p, to)) {
                        out[to].push((p, c));
                    }
                }
            }
        }
        for (p, c, part) in filled.under {
            out[self.own[part as usize]].push((p, c));
        }
        self.ids
            .iter()
            .zip(out)
            .enumerate()
            .map(|(k, (i, mut c))| {
                c.sort_by_key(|c| c.0.to_array());
                c.dedup_by_key(|c| c.0);
                RigPart {
                    name: m.parts[*i].name.clone(),
                    parent: self.up[k],
                    joint: m.parts[*i].joint(),
                    detail,
                    cells: boxed(c),
                }
            })
            .collect()
    }
}

/// Matt, metal or glowing.
/// Textures for the surfaces Clay can name, where the voxels do not
/// already show the pattern themselves.
const TEXTURES: [Option<&str>; 7] = [
    None,
    Some("skin"),
    Some("leather"),
    Some("fur"),
    Some("bark"),
    Some("cloth"),
    Some("worn_metal"),
];

/// Kinds from here on are see-through, a tenth more each.
const CLEAR: usize = 3 * TEXTURES.len();
const ALL_KINDS: usize = CLEAR + 10;

/// How much light goes through a kind.
fn clear_of(kind: usize) -> f32 {
    if kind < CLEAR { 0.0 } else { (kind - CLEAR + 1) as f32 / 10.0 }
}

/// Matt, metal, glowing or see-through, as in [`KINDS`].
fn sort(kind: usize) -> usize {
    if kind < CLEAR { kind % 3 } else { 3 }
}

/// Plain, metal or glowing, for each of the textures.
fn kind(p: &Paint) -> usize {
    let texture = match p.surface {
        Surface::Skin | Surface::Pores => 1,
        Surface::Leather => 2,
        Surface::Fur | Surface::Hair => 3,
        Surface::Bark | Surface::Horn => 4,
        Surface::Cloth => 5,
        Surface::Worn | Surface::Hammered | Surface::Corrugated => 6,
        _ => 0,
    };
    // Glass is glass, whatever it feels like: a kind for each tenth.
    if p.clear > 0.0 {
        return CLEAR + ((p.clear * 10.0).round() as usize).clamp(1, 10) - 1;
    }
    texture * 3 + if p.glow > 0.25 { 2 } else { (p.metal > 0.5) as usize }
}

fn rgb(p: &Paint) -> [u8; 3] {
    // A little coarser than the eye sees: grain does not need materials.
    p.rgb.to_array().map(|v| ((v * 51.0).round() * 5.0) as u8)
}

impl Session {
    fn clay_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("clay"))
    }

    /// The text of a saved model.
    pub fn clay_source(&self, name: &str) -> ApiResult<String> {
        voxel_project::validate_name("model", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.clay_dir()?.join(format!("{name}.clay"));
        std::fs::read_to_string(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                let have = self.clay_list().unwrap_or_default();
                let have = if have.is_empty() {
                    "none yet; make one with model_write".to_string()
                } else {
                    have.join(", ")
                };
                ApiError::new(ErrorCode::NotFound, format!("there is no Clay model '{name}'"))
                    .with_field("name")
                    .with_hint(format!("models: {have}"))
            }
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })
    }

    /// Names of the saved models.
    pub fn clay_list(&self) -> ApiResult<Vec<String>> {
        let mut out = Vec::new();
        if let Ok(d) = std::fs::read_dir(self.clay_dir()?) {
            for e in d.flatten() {
                if let Some(n) = e.file_name().to_str().and_then(|n| n.strip_suffix(".clay")) {
                    out.push(n.to_string());
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Checks that saving can work, before the long build.
    pub fn clay_check(&self, name: &str, overwrite: bool) -> ApiResult<()> {
        self.writable_check()?;
        voxel_project::validate_name("model", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if !overwrite && (self.models.prefab(name).is_ok() || self.clay_dir()?.join(format!("{name}.clay")).exists()) {
            return Err(
                ApiError::new(ErrorCode::AlreadyExists, format!("a model or prefab '{name}' already exists"))
                    .with_field("name")
                    .with_hint("pass overwrite: true to replace it"),
            );
        }
        Ok(())
    }

    /// Saves a built model: its text, a prefab, and a rig if it has joints.
    /// Its colours become at most `colours` project materials.
    pub fn clay_save(&mut self, name: &str, b: &Built, colours: u32, overwrite: bool) -> ApiResult<ClaySaved> {
        self.clay_check(name, overwrite)?;
        if !(1..=128).contains(&colours) {
            return Err(ApiError::invalid("colours", "must be 1 to 128"));
        }
        let about: String = b.model.about.chars().take(200).collect();
        check_description(&about)?;
        let old = self.clay_old(name)?;
        let mut saved: HashSet<String> = b.rig.iter().map(|p| part_prefab(name, &p.name)).collect();
        saved.insert(name.to_string());
        let made = self.clay_materials(name, &b.whole.cells, colours as usize, &old, &saved)?;
        let map = made.map;
        let mut notes = Vec::new();
        let source = format!(
            "written in Clay (assets/clay/{name}.clay){}",
            if blocky(&b.model) { AS_BLOCKY } else { "" }
        );
        let prefab = self.clay_prefab(name, &b.whole, &map, b.detail, &about, source, overwrite)?;
        let dir = self.clay_dir()?;
        let io = |e: String| ApiError::new(ErrorCode::Io, e);
        let was = std::fs::read_to_string(dir.join(format!("{name}.clay"))).unwrap_or_default();
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| io(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&dir.join(format!("{name}.clay")), b.source.as_bytes()).map_err(|e| io(e.to_string()))?;
        let shown = self.clay_show(name, b, &was)?;
        let mut rig = None;
        if !b.rig.is_empty() {
            let mut parts = Vec::new();
            for p in &b.rig {
                let model = part_prefab(name, &p.name);
                let desc = format!("part of the model {name}");
                self.clay_prefab(
                    &model,
                    &p.cells,
                    &map,
                    p.detail,
                    &desc,
                    format!("part of assets/clay/{name}.clay"),
                    true,
                )?;
                let from = p.parent.map_or(glam::Vec3::new(0.0, b.floor, 0.0), |q| b.rig[q].joint);
                let mid = (p.cells.lo.as_dvec3() + p.cells.size.as_dvec3() * 0.5) * (VOXEL / p.detail as f64);
                parts.push(voxel_anim::Part {
                    name: p.name.chars().take(40).collect(),
                    model,
                    parent: p.parent.map(|q| b.rig[q].name.chars().take(40).collect()),
                    pivot: (p.joint - from).as_dvec3().to_array(),
                    offset: (mid - p.joint.as_dvec3()).to_array(),
                    carry: None,
                });
            }
            // Moves made for it earlier stay, as far as its parts do.
            let mut clips = std::collections::BTreeMap::new();
            let mut swims = None;
            if let Ok(old) = self.rig_get(name) {
                swims = old.swims;
                for (n, mut c) in old.clips {
                    c.tracks.retain(|t, _| parts.iter().any(|p| p.name == *t));
                    clips.insert(n, c);
                }
            }
            let made = voxel_anim::Rig {
                description: about.clone(),
                smooth: shown.skin,
                swims,
                layers: Vec::new(),
                grips: Vec::new(),
                parts,
                clips,
            };
            rig = Some(self.rig_save(name, &made)?);
            if b.model.parts.len() > b.rig.len() {
                notes.push(format!(
                    "the rig has {} parts for the model's {}: empty joints and the smallest pieces joined their parent",
                    b.rig.len(),
                    b.model.parts.len()
                ));
            }
        }
        let mut sizes: Vec<u8> = b.rig.iter().map(|p| p.detail).collect();
        sizes.sort_unstable();
        sizes.dedup();
        let mm = |d: u8| format!("{:.0} mm", VOXEL * 1000.0 / d as f64);
        match sizes[..] {
            [d] => notes.push(format!("the rig shows voxels of {}", mm(d))),
            [d, .., f] => {
                let names: Vec<&str> = b.rig.iter().filter(|p| p.detail == f).map(|p| p.name.as_str()).collect();
                notes.push(format!(
                    "the rig shows voxels of {}, and of {} where people look closely: {}",
                    mm(d),
                    mm(f),
                    names.join(", ")
                ));
            }
            [] => {}
        }
        if b.detail > 1 {
            notes.push(format!(
                "as an entity the prefab shows voxels of {}; stamped into the world, {}",
                mm(b.detail),
                mm(1)
            ));
        }
        if let Some(e) = &b.why {
            notes.push(format!("in voxels, though the game's look is smooth: {e}"));
        }
        // The colours it names, for entities drawn in others.
        let named = named_colours(&b.model, &b.whole.cells, &map);
        for n in std::iter::once(name.to_string()).chain(b.rig.iter().map(|p| part_prefab(name, &p.name))) {
            let mut p = self.models.prefab(&n)?;
            if p.colours != named {
                p.colours = named.clone();
                self.models.prefab_save(&n, &p)?;
            }
        }
        self.clay_forget(&old, &saved, &made.left)?;
        notes.extend(self.materials().nearly_full());
        Ok(ClaySaved {
            file: format!("assets/clay/{name}.clay"),
            prefab,
            rig,
            new_materials: made.new,
            notes,
            smooth: shown.smooth,
            person: shown.person,
        })
    }

    /// Saves how a built model is shown when it is not in voxels, or
    /// removes that. `was`: the text it had before.
    fn clay_show(&self, name: &str, b: &Built, was: &str) -> ApiResult<Shown> {
        let glb = self.clay_dir()?.join(format!("{name}.glb"));
        let mut out = Shown::default();
        match &b.smooth {
            Some(bytes) => {
                voxel_project::fsutil::atomic_write(&glb, bytes).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
                out.smooth = Some(format!("assets/clay/{name}.glb"));
                out.skin = Some(format!("{CLAY}{name}"));
            }
            // One saved before, when it still was smooth.
            None => drop(std::fs::remove_file(&glb)),
        }
        if b.rig.is_empty() {
            return Ok(out);
        }
        // A dressed person chosen for the rig stays, unless the text said
        // before who it was, or says so now.
        let ours = |s: &str| s.starts_with(CLAY) || s == name && voxel_clay::parse(was).is_ok_and(|m| m.dress.is_some());
        if let Some(old) = self.rig_get(name).ok().and_then(|r| r.smooth) {
            if !ours(&old) {
                out.skin = Some(old);
            } else if old == name && b.person.is_none() {
                self.person_forget(name)?;
            }
        }
        if let Some(p) = &b.person {
            let p = Person {
                clay: out.smooth.as_ref().map(|_| name.to_string()),
                ..p.clone()
            };
            out.person = Some(self.person_save(name, &p)?);
            out.skin = Some(name.to_string());
        }
        Ok(out)
    }

    /// Whether a saved model was drawn in plain boxes.
    fn clay_blocky(&self, name: &str) -> bool {
        self.models.prefab(name).is_ok_and(|p| p.source.ends_with(AS_BLOCKY))
    }

    /// Whether a saved model is shown smooth, whether it is as the game's
    /// look and its text ask for, and whether the text says so itself.
    fn clay_look(&self, name: &str) -> ApiResult<(bool, bool, bool)> {
        let text = self.clay_source(name)?;
        let mut m = voxel_clay::parse(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{name}: {e}")))?;
        follow(&mut m, self.project()?.manifest().look);
        let glb = self.clay_dir()?.join(format!("{name}.glb")).exists();
        let person = m.dress.is_some() && self.rig_get(name).is_ok_and(|r| r.smooth.as_deref() == Some(name));
        let is = glb || person;
        Ok((is, is == m.smooth && self.clay_blocky(name) == blocky(&m), m.told))
    }

    /// How the game shows its models; `look` changes it first.
    pub fn project_look(&mut self, look: Option<Look>) -> ApiResult<Looks> {
        if let Some(l) = look {
            self.writable_check()?;
            self.project.as_mut().expect("open").set_look(l)?;
        }
        let mut out = Looks {
            look: self.project()?.manifest().look,
            smooth: vec![],
            voxels: vec![],
            own: vec![],
            left: vec![],
            notes: vec![],
        };
        for n in self.clay_list()? {
            match self.clay_look(&n) {
                Ok((is, follows, own)) => {
                    if !follows {
                        out.left.push(n.clone());
                    }
                    if own {
                        out.own.push(n.clone());
                    }
                    if is { &mut out.smooth } else { &mut out.voxels }.push(n);
                }
                Err(e) => out.notes.push(e.message),
            }
        }
        Ok(out)
    }

    /// Shows a saved model as `b`, built again from its text, says; its
    /// voxels, colours and clips stay. Only between a blocky and a real
    /// body the voxels are new too, and what to do about clips is returned.
    pub fn clay_reshow(&mut self, name: &str, b: &Built) -> ApiResult<Option<String>> {
        self.writable_check()?;
        if self.clay_blocky(name) != blocky(&b.model) {
            let saved = self.clay_save(name, b, 32, true)?;
            let clips = saved.rig.map_or(0, |r| r.clips.len());
            return Ok((clips > 0).then(|| {
                format!("{name} has other proportions now: write its {clips} clips again (motion_write, rig '{name}', overwrite: true)")
            }));
        }
        let shown = self.clay_show(name, b, &b.source)?;
        if !b.rig.is_empty()
            && let Ok(mut rig) = self.rig_get(name)
        {
            rig.smooth = shown.skin;
            self.rig_save(name, &rig)?;
        }
        Ok(None)
    }

    /// What the last version of a model left in the project.
    fn clay_old(&self, name: &str) -> ApiResult<Old> {
        let part_of = format!("part of assets/clay/{name}.clay");
        let mut old = Old::default();
        for n in self.models.prefab_names()? {
            if n != name && !n.contains("--") {
                continue;
            }
            // One that cannot be read is not ours to clean up.
            let Ok(p) = self.models.prefab(&n) else { continue };
            if n == name || p.source == part_of {
                old.models.insert(p.model);
                old.models.extend(p.fine.map(|f| f.model));
                old.without.prefabs.insert(n);
            }
        }
        if !old.without.prefabs.is_empty() {
            old.without.rig = Some(name.to_string());
            let root = self.project()?.root().to_path_buf();
            old.used = crate::clean::usage(&root, self.materials(), &self.models, &old.without)?;
        }
        Ok(old)
    }

    /// After a model's prefab or rig was deleted: once both are gone, its
    /// parts go too, and always the colours made for it that nothing uses
    /// any more. Its text stays.
    pub(crate) fn clay_release(&mut self, name: &str) -> ApiResult<()> {
        if !self.materials().project().iter().any(|m| made_for(m) == Some(name)) {
            return Ok(());
        }
        let root = self.project()?.root().to_path_buf();
        let gone = self.models.prefab(name).is_err() && !self.rigs_dir()?.join(format!("{name}.toml")).exists();
        let mut old = if gone { self.clay_old(name)? } else { Old::default() };
        if old.without.prefabs.is_empty() {
            old.used = crate::clean::usage(&root, self.materials(), &self.models, &old.without)?;
        }
        let left = self
            .materials()
            .project()
            .iter()
            .filter(|m| made_for(m) == Some(name) && !old.used.materials.contains(&m.id))
            .map(|m| m.id)
            .collect();
        self.clay_forget(&old, &HashSet::new(), &left)
    }

    /// Removes what the last version had and neither the new one nor
    /// anything else uses: parts, stored models and materials.
    fn clay_forget(&mut self, old: &Old, saved: &HashSet<String>, left: &HashSet<u16>) -> ApiResult<()> {
        for n in old
            .without
            .prefabs
            .iter()
            .filter(|n| !saved.contains(*n) && !old.used.named.contains(*n))
        {
            self.models.prefab_delete(n)?;
        }
        let mut kept = HashSet::new();
        for n in saved.iter().chain(&old.without.prefabs) {
            if let Ok(p) = self.models.prefab(n) {
                kept.insert(p.model);
                kept.extend(p.fine.map(|f| f.model));
            }
        }
        // A part something else names stays, with its colours.
        let mut left = left.clone();
        for h in &kept {
            for i in self.models.materials_in(h)?.iter().flat_map(|m| m.iter()) {
                left.remove(i);
            }
        }
        for h in old.models.iter().filter(|h| !kept.contains(*h) && !old.used.models.contains(*h)) {
            self.models.forget(h)?;
        }
        if !left.is_empty() {
            let mut mats = self.materials().clone();
            mats.remove(&left);
            self.commit_materials(mats)?;
        }
        Ok(())
    }

    /// A project material for each colour, reduced to about `most`: one
    /// that is there already and looks the same, else one that only the
    /// last version of the model used, else a new one.
    fn clay_materials(
        &mut self,
        name: &str,
        cells: &[(IVec3, Paint)],
        most: usize,
        old: &Old,
        saved: &HashSet<String>,
    ) -> ApiResult<Colours> {
        let mut hist: [HashMap<[u8; 3], u64>; ALL_KINDS] = Default::default();
        let mut rough = [(0.0f64, 0u64); ALL_KINDS];
        for (_, p) in cells {
            let k = kind(p);
            *hist[k].entry(rgb(p)).or_default() += 1;
            rough[k].0 += p.rough as f64;
            rough[k].1 += 1;
        }
        let kinds = hist.iter().filter(|h| !h.is_empty()).count();
        // Plain colours share by how much of the model they cover.
        let plain: u64 = rough[..CLEAR].iter().step_by(3).map(|r| r.1).sum();
        let base: String = name.chars().take(56).collect();
        let mut mats = self.materials().clone();
        // The model's own, as it made them.
        let own: HashSet<u16> = mats.project().iter().filter(|m| made_for(m) == Some(name)).map(|m| m.id).collect();
        // A part of the last version that something else names stays as it
        // is, unless this one has it too.
        let mut busy = old.used.materials.clone();
        for n in old.used.named.difference(saved) {
            if let Ok(p) = self.models.prefab(n) {
                for h in std::iter::once(p.model).chain(p.fine.map(|f| f.model)) {
                    busy.extend(self.models.materials_in(&h)?.iter().flat_map(|m| m.iter().copied()));
                }
            }
        }
        let mut free: BTreeSet<u16> = own.difference(&busy).copied().collect();
        struct Want {
            kind: usize,
            colour: [u8; 3],
            look: crate::textures::Surface,
            rough: f32,
            id: Option<u16>,
        }
        let mut wants: Vec<Want> = Vec::new();
        let mut to_want: HashMap<(usize, [u8; 3]), usize> = HashMap::new();
        for (k, h) in hist.iter().enumerate().filter(|h| !h.1.is_empty()) {
            // Metal and light need few shades.
            let share = if kinds == 1 {
                most
            } else if sort(k) == 0 {
                ((most * 3 * rough[k].1 as usize).div_ceil(4 * plain.max(1) as usize)).max(2)
            } else {
                (most / 8).max(4).min(most.max(1))
            };
            let look = crate::textures::Surface {
                texture: TEXTURES.get(k / 3).copied().flatten().map(String::from),
                ..crate::textures::Surface::rounded()
            };
            let less = few_colours(h, share);
            let mut order: Vec<_> = less.iter().collect();
            order.sort_unstable();
            let mut at: HashMap<[u8; 3], usize> = HashMap::new();
            for (from, to) in order {
                let i = *at.entry(*to).or_insert_with(|| {
                    wants.push(Want {
                        kind: k,
                        colour: *to,
                        look: look.clone(),
                        rough: ((rough[k].0 / rough[k].1.max(1) as f64) as f32).clamp(0.05, 1.0),
                        id: None,
                    });
                    wants.len() - 1
                });
                to_want.insert((k, *from), i);
            }
        }
        // The same colour first, then one so close that nobody sees it.
        let mut used = HashSet::new();
        let mut changed = false;
        let (near, rougher) = near(mats.project().len());
        for far in [0.0, near] {
            for w in wants.iter_mut().filter(|w| w.id.is_none()) {
                let want = looks(w.colour);
                let off = |m: &ProjectMaterial| Some(looks(m.rgb()?).distance(want));
                let fits = |m: &&ProjectMaterial| {
                    m.metal == (sort(w.kind) == 1)
                        && (m.emission > 0.0) == (sort(w.kind) == 2)
                        && !m.liquid
                        && (m.transparency - clear_of(w.kind)).abs() < 0.01
                        && !used.contains(&m.id)
                        && off(m).is_some_and(|d| d <= far)
                };
                let all = mats.project();
                // The model's own colours keep the texture they were given;
                // others only fit when they look the same.
                let have = all
                    .iter()
                    .filter(fits)
                    .filter(|m| m.surface.as_ref() == Some(&w.look) && m.strands.is_none())
                    .filter(|m| own.contains(&m.id) || (m.roughness - w.rough).abs() <= rougher)
                    .min_by(|a, b| {
                        off(a)
                            .unwrap_or(f32::MAX)
                            .total_cmp(&off(b).unwrap_or(f32::MAX))
                            .then(a.id.cmp(&b.id))
                    })
                    .or_else(|| all.iter().filter(fits).find(|m| own.contains(&m.id)))
                    .map(|m| (m.id, m.name.clone(), m.surface.is_none(), m.roughness));
                if let Some((id, n, plain, rough)) = have {
                    if plain {
                        mats.set_surface(&n, w.look.clone());
                        changed = true;
                    }
                    used.insert(id);
                    if free.remove(&id) && (rough - w.rough).abs() > 0.02 {
                        mats.set_roughness(id, w.rough);
                        changed = true;
                    }
                    w.id = Some(id);
                }
            }
        }
        let (mut new, mut n) = (0, 0);
        for w in wants.iter_mut().filter(|w| w.id.is_none()) {
            let again = free.pop_first().and_then(|i| mats.name_of(i));
            let called = again.unwrap_or_else(|| {
                while mats.name_of_str(&format!("{base}_{n}")) {
                    n += 1;
                }
                new += 1;
                format!("{base}_{n}")
            });
            changed = true;
            w.id = Some(mats.define_full(&MaterialSpec {
                surface: Some(w.look.clone()),
                name: called,
                color: format!("#{:02x}{:02x}{:02x}", w.colour[0], w.colour[1], w.colour[2]),
                roughness: w.rough,
                emission: if sort(w.kind) == 2 { 0.8 } else { 0.0 },
                metal: sort(w.kind) == 1,
                variation: 0.06,
                liquid: false,
                transparency: clear_of(w.kind),
                strands: None,
                description: about(KINDS[sort(w.kind)], name),
            })?);
        }
        if changed {
            self.commit_materials(mats)?;
        }
        Ok(Colours {
            map: to_want.into_iter().filter_map(|(k, i)| Some((k, wants[i].id?))).collect(),
            new,
            left: free.into_iter().collect(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn clay_prefab(
        &mut self,
        name: &str,
        c: &Cells,
        map: &HashMap<(usize, [u8; 3]), u16>,
        detail: u8,
        about: &str,
        source: String,
        overwrite: bool,
    ) -> ApiResult<PrefabInfo> {
        let s = c.size;
        let mut voxels = vec![0u16; s.x as usize * s.y as usize * s.z as usize];
        for (p, paint) in &c.cells {
            let q = *p - c.lo;
            voxels[(q.x + s.x * (q.y + s.y * q.z)) as usize] = material_of(map, paint);
        }
        let model = VoxelModel::new(s, voxels).ok_or_else(|| {
            let m = VOXEL / detail as f64;
            ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "{name} is {} x {} x {} voxels of {:.1} mm ({:.1} x {:.1} x {:.1} m): more than one prefab holds (at most {MAX_MODEL_EDGE} on a side and {MAX_MODEL_VOXELS} in its box)",
                    s.x,
                    s.y,
                    s.z,
                    m * 1000.0,
                    s.x as f64 * m,
                    s.y as f64 * m,
                    s.z as f64 * m,
                ),
            )
            .with_field("detail")
            .with_hint("give a coarser detail (leave detail out, or detail=2 or 1), or make that part smaller or several parts")
        })?;
        self.save_prefab_detail(name, model, detail, about, source, overwrite)
    }
}

/// The material a voxel of `paint` is saved as.
fn material_of(map: &HashMap<(usize, [u8; 3]), u16>, paint: &Paint) -> u16 {
    let key = (kind(paint), rgb(paint));
    map.get(&key).copied().unwrap_or_else(|| {
        // Joint balls bring in colours of the rest pose that may be new.
        let far = |k: &(usize, [u8; 3])| {
            (0..3).map(|i| (k.1[i] as i32 - key.1[i] as i32).pow(2)).sum::<i32>() + if k.0 == key.0 { 0 } else { 40_000 }
        };
        map.iter()
            .min_by_key(|m| (far(m.0), *m.0))
            .map_or(map.values().next().copied().unwrap_or(1), |m| *m.1)
    })
}

/// The colours the text names and the materials each became: a material
/// belongs to the name most of its voxels were painted with. A dressed
/// `person` also names its `skin`, `eyes`, `hair`, `lips`, `beard`, `brows`
/// and each thing it wears by its kind (`top`, `trousers`; a second of a
/// kind `top_2`).
fn named_colours(model: &Model, cells: &[(IVec3, Paint)], map: &HashMap<(usize, [u8; 3]), u16>) -> Vec<crate::models::PrefabColour> {
    let hex = |v: glam::Vec3| {
        let [r, g, b] = v.to_array().map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let rgb_of = |h: &str| voxel_clay::model::hex(h);
    // Name, colour as written, and where it runs to.
    let mut names: Vec<(String, glam::Vec3, Option<glam::Vec3>)> = Vec::new();
    let put = |names: &mut Vec<(String, glam::Vec3, Option<glam::Vec3>)>, n: String, c: glam::Vec3, to: Option<glam::Vec3>| match names
        .iter_mut()
        .find(|x| x.0 == n)
    {
        Some(x) => *x = (n, c, to),
        None => names.push((n, c, to)),
    };
    let mut own: HashMap<usize, usize> = HashMap::new();
    for c in model.items.iter().map(|i| i.colour).filter(|c| *c < model.colours.len()) {
        let col = &model.colours[c];
        if col.name.is_empty() || own.contains_key(&c) {
            continue;
        }
        put(&mut names, col.name.clone(), col.rgb, col.to.map(|t| t.0));
        own.insert(c, names.iter().position(|x| x.0 == col.name).unwrap_or(0));
    }
    if let Ok(Some(p)) = text::person(model) {
        let mut add = |n: &str, h: Option<&String>| {
            if let Some(c) = h.and_then(|h| rgb_of(h)) {
                put(&mut names, n.to_string(), c, None);
            }
        };
        add("skin", Some(&p.skin));
        add("eyes", Some(&p.eyes));
        add("hair", Some(&p.hair_colour));
        add("lips", p.lips.as_ref());
        add("beard", p.beard_colour.as_ref());
        add("brows", p.brow_colour.as_ref());
        let mut seen: HashMap<String, usize> = HashMap::new();
        for w in &p.wear {
            let kind = serde_json::to_value(w.kind)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            let k = seen.entry(kind.clone()).or_default();
            *k += 1;
            let n = if *k == 1 { kind } else { format!("{kind}_{k}") };
            add(&n, Some(&w.colour));
        }
    }
    if names.is_empty() {
        return Vec::new();
    }
    let far = |a: glam::Vec3, b: glam::Vec3| {
        let (sa, sb) = (a.element_sum().max(1e-3), b.element_sum().max(1e-3));
        (a / sa - b / sb).length() * 6.0 + (sa - sb).abs() / 3.0
    };
    // A voxel whose shape does not say which colour gave it belongs to the
    // nearest in hue, then in lightness.
    let nearest = |rgb: glam::Vec3| {
        let d = |n: &(String, glam::Vec3, Option<glam::Vec3>)| n.2.map_or(far(rgb, n.1), |to| far(rgb, n.1).min(far(rgb, to)));
        (0..names.len()).min_by(|x, y| d(&names[*x]).total_cmp(&d(&names[*y])))
    };
    let mut by: HashMap<u16, HashMap<usize, u64>> = HashMap::new();
    for (_, p) in cells {
        let mine = model.items.get(p.item as usize).and_then(|i| own.get(&i.colour)).copied();
        let Some(n) = mine.or_else(|| nearest(p.rgb)) else {
            continue;
        };
        *by.entry(material_of(map, p)).or_default().entry(n).or_default() += 1;
    }
    let mut mats: Vec<(u16, usize)> = by
        .iter()
        .filter_map(|(m, h)| h.iter().max_by_key(|(c, n)| (**n, std::cmp::Reverse(**c))).map(|(c, _)| (*m, *c)))
        .collect();
    mats.sort_unstable();
    let mut out: Vec<crate::models::PrefabColour> = Vec::new();
    for (m, n) in mats {
        let (name, rgb, _) = &names[n];
        match out.iter_mut().find(|o| o.name == *name) {
            Some(o) => o.materials.push(m),
            None => out.push(crate::models::PrefabColour {
                name: name.clone(),
                color: hex(*rgb),
                materials: vec![m],
            }),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_bright_colour_is_kept() {
        // Many shades of orange and a few blue dots.
        let mut hist: HashMap<[u8; 3], u64> = (0..60).map(|i| ([200 + i / 2, 120 + i, 40 + i / 3], 500)).collect();
        hist.insert([59, 224, 200], 12);
        let few = few_colours(&hist, 3);
        assert_eq!(few[&[59, 224, 200]], [59, 224, 200]);
        let mut left: Vec<_> = few.values().collect();
        left.sort_unstable();
        left.dedup();
        assert_eq!(left.len(), 3);
    }

    #[test]
    fn models_name_their_colours() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        let text = "model dummy\ncolor skin #e0b090\ncolor shirt #406030\ncolor unused #ff00ff\n\
            box base size=0.3,0.8,0.4 color=shirt\nball at=0,1.05,0 size=0.4 color=skin";
        s.clay_save("dummy", &build(text, Default::default(), false).unwrap(), 16, true)
            .unwrap();
        let named = s.prefab_colours("dummy");
        let names: Vec<(&str, &str)> = named.iter().map(|c| (c.name.as_str(), c.color.as_str())).collect();
        assert_eq!(names, [("shirt", "#406030"), ("skin", "#e0b090")]);
        // Each material is one name's.
        let all: HashSet<u16> = named.iter().flat_map(|c| c.materials.iter().copied()).collect();
        assert_eq!(all.len(), named.iter().map(|c| c.materials.len()).sum::<usize>());
        let p = s.models.prefab("dummy").unwrap();
        assert!(p.materials.iter().all(|m| all.contains(&m.0)), "every material has a name");
        // A dressed person names its hair and clothes too.
        let text = "model guy\nperson man height=1.75\nskin #c99474\nhair crop #3a2a1a\nwear top #35503a\nwear trousers #2a2a40";
        s.clay_save("guy", &build(text, Default::default(), false).unwrap(), 64, true)
            .unwrap();
        let named = s.prefab_colours("guy");
        for n in ["skin", "hair", "top", "trousers"] {
            assert!(named.iter().any(|c| c.name == n && !c.materials.is_empty()), "{n}: {named:?}");
        }
    }

    #[test]
    fn glass_becomes_see_through_blocks() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        let text = "model jar\noutput voxels\ncolor glass #a0d0ff clear=0.72\ncolor red #ff0000\n\
            box size=1 at=0,0.5,0 color=glass\npart ball at=0,0.5,0\n  ball size=0.4 color=red";
        let b = build(text, Default::default(), false).unwrap();
        s.clay_save("jar", &b, 8, true).unwrap();
        let mut found: Vec<f32> = s
            .materials()
            .project()
            .iter()
            .filter(|m| m.description.ends_with("of the model jar"))
            .map(|m| m.transparency)
            .collect();
        found.sort_by(f32::total_cmp);
        assert_eq!((found[0], *found.last().unwrap()), (0.0, 0.7), "{found:?}");
        // Written again, it finds its own glass back.
        let count = s.materials().project().len();
        s.clay_save("jar", &b, 8, true).unwrap();
        assert_eq!(s.materials().project().len(), count);
    }
}
