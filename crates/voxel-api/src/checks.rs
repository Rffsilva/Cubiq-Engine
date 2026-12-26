//! World checks: facts about a world that an agent (or CI) states and the
//! engine verifies, such as "the door is open", "a player can stand on the
//! bridge" or "no snow below 50 m". Checks read the world exactly as
//! queries do (edits included) and never change it.
//!
//! Saved tests are named lists of checks kept in the project's
//! `tests/checks/<name>.json`, so they are versioned with the game and can
//! be rerun after every change.

use std::path::{Path, PathBuf};

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::{MaterialRef, Materials};
use crate::ops::Vec3m;
use crate::session::{Cancel, Session};

/// Most checks in one call or one saved test.
pub const MAX_CHECKS: usize = 500;

/// Inclusive bounds; either end may be left out.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Range {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

impl Range {
    fn contains(&self, v: f64) -> bool {
        self.min.is_none_or(|m| v >= m) && self.max.is_none_or(|m| v <= m)
    }

    fn describe(&self) -> String {
        match (self.min, self.max) {
            (Some(a), Some(b)) => format!("between {a} and {b}"),
            (Some(a), None) => format!("at least {a}"),
            (None, Some(b)) => format!("at most {b}"),
            (None, None) => "anything".into(),
        }
    }

    fn validate(&self, field: &str) -> ApiResult<()> {
        for v in [self.min, self.max].into_iter().flatten() {
            if !v.is_finite() {
                return Err(ApiError::invalid(field, "bounds must be finite numbers"));
            }
        }
        if let (Some(a), Some(b)) = (self.min, self.max)
            && a > b
        {
            return Err(ApiError::invalid(field, "min is greater than max"));
        }
        Ok(())
    }
}

/// One fact to verify.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// The voxel containing a point is solid, empty, or a given material.
    Voxel {
        at: Vec3m,
        /// "solid", "empty", or a material name or id.
        expect: String,
    },
    /// Contents of a box: how full it is and which materials it holds.
    Region {
        min: Vec3m,
        max: Vec3m,
        /// Share of the box that is solid, 0 to 1 (0 = must be empty).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        solid_fraction: Option<Range>,
        /// Materials that must appear in the box.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        contains: Vec<MaterialRef>,
        /// Materials that must not appear in the box.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        excludes: Vec<MaterialRef>,
    },
    /// A ray from `from`, towards `to` (stops there) or along `direction`.
    /// Use `hit: false` with `to` for "line of sight is clear".
    Ray {
        from: Vec3m,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Vec3m>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Vec3m>,
        /// Only with `direction` (default 100 m).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_distance: Option<f64>,
        /// Whether the ray must hit something (default true).
        #[serde(default = "yes")]
        hit: bool,
        /// Distance to the hit, metres.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        distance: Option<Range>,
        /// Material of the hit voxel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialRef>,
    },
    /// Ground at a column [x, z]: its height and top material.
    Ground {
        at: [f64; 2],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<Range>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialRef>,
    },
    /// A character can stand at [x, z]: there is ground (optionally within
    /// a height range) and a clear box of `width` x `height` above it.
    Standable {
        at: [f64; 2],
        /// Ground height range, metres.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ground: Option<Range>,
        /// Clearance above the ground, metres (default 1.8).
        #[serde(default = "person_height")]
        height: f64,
        /// Width of the clear box, metres (default 0.6).
        #[serde(default = "person_width")]
        width: f64,
        /// Indoors and under bridges: stand on the first floor below this
        /// height (metres) instead of the topmost surface (a roof).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        below: Option<f64>,
    },
}

fn yes() -> bool {
    true
}
fn person_height() -> f64 {
    1.8
}
fn person_width() -> f64 {
    0.6
}

/// A check with an optional label that names it in reports.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CheckSpec {
    /// What this check means, such as "door is open". Shown in reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(flatten)]
    pub check: Check,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckResult {
    pub index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub check: String,
    pub passed: bool,
    /// What was expected and what was found, in words.
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckReport {
    pub world: String,
    pub passed: bool,
    pub total: usize,
    pub failed: usize,
    /// Failures first, then passes, each in input order.
    pub results: Vec<CheckResult>,
}

fn finite(field: &str, v: Vec3m) -> ApiResult<DVec3> {
    crate::ops::finite3_pub(field, v)
}

/// Validate a list of checks without running them (bad material names, bad
/// ranges), so a saved test cannot hold a check that can never run.
pub fn validate(checks: &[CheckSpec], materials: &Materials) -> ApiResult<()> {
    if checks.is_empty() || checks.len() > MAX_CHECKS {
        return Err(ApiError::invalid("checks", format!("give 1 to {MAX_CHECKS} checks")));
    }
    for (i, c) in checks.iter().enumerate() {
        let f = |s: &str| format!("checks[{i}].{s}");
        if let Some(l) = &c.label
            && (l.chars().count() > 200 || l.chars().any(char::is_control))
        {
            return Err(ApiError::invalid(f("label"), "at most 200 printable characters"));
        }
        match &c.check {
            Check::Voxel { at, expect } => {
                finite(&f("at"), *at)?;
                parse_expect(&f("expect"), expect, materials)?;
            }
            Check::Region {
                min,
                max,
                solid_fraction,
                contains,
                excludes,
            } => {
                let (a, b) = (finite(&f("min"), *min)?, finite(&f("max"), *max)?);
                if (a.max(b) - a.min(b)).min_element() <= 0.0 {
                    return Err(ApiError::invalid(f("max"), "the box has no volume"));
                }
                if let Some(r) = solid_fraction {
                    r.validate(&f("solid_fraction"))?;
                }
                for (j, m) in contains.iter().enumerate() {
                    materials.resolve(&f(&format!("contains[{j}]")), m)?;
                }
                for (j, m) in excludes.iter().enumerate() {
                    materials.resolve(&f(&format!("excludes[{j}]")), m)?;
                }
            }
            Check::Ray {
                from,
                to,
                direction,
                max_distance,
                distance,
                material,
                ..
            } => {
                finite(&f("from"), *from)?;
                match (to, direction) {
                    (Some(t), None) => {
                        finite(&f("to"), *t)?;
                    }
                    (None, Some(d)) => {
                        if finite(&f("direction"), *d)?.length_squared() == 0.0 {
                            return Err(ApiError::invalid(f("direction"), "must not be zero"));
                        }
                    }
                    _ => return Err(ApiError::invalid(f("to"), "give exactly one of `to` and `direction`")),
                }
                if let Some(m) = max_distance
                    && !(m.is_finite() && *m > 0.0 && *m <= crate::limits::MAX_RAY_DISTANCE)
                {
                    return Err(ApiError::invalid(f("max_distance"), "out of range"));
                }
                if let Some(r) = distance {
                    r.validate(&f("distance"))?;
                }
                if let Some(m) = material {
                    materials.resolve(&f("material"), m)?;
                }
            }
            Check::Ground { at, height, material } => {
                finite(&f("at"), [at[0], 0.0, at[1]])?;
                if let Some(r) = height {
                    r.validate(&f("height"))?;
                }
                if let Some(m) = material {
                    materials.resolve(&f("material"), m)?;
                }
            }
            Check::Standable {
                at,
                ground,
                height,
                width,
                below,
            } => {
                finite(&f("at"), [at[0], below.unwrap_or(0.0), at[1]])?;
                if let Some(r) = ground {
                    r.validate(&f("ground"))?;
                }
                if !(height.is_finite() && (0.1..=20.0).contains(height)) {
                    return Err(ApiError::invalid(f("height"), "must be 0.1 to 20 m"));
                }
                if !(width.is_finite() && (0.1..=20.0).contains(width)) {
                    return Err(ApiError::invalid(f("width"), "must be 0.1 to 20 m"));
                }
            }
        }
    }
    Ok(())
}

enum Expect {
    Solid,
    Empty,
    Material(u16),
}

fn parse_expect(field: &str, s: &str, materials: &Materials) -> ApiResult<Expect> {
    match s {
        "solid" => Ok(Expect::Solid),
        "empty" | "air" => Ok(Expect::Empty),
        other => {
            let m = match other.parse::<u16>() {
                Ok(i) => MaterialRef::Id(i),
                Err(_) => MaterialRef::Name(other.to_string()),
            };
            materials
                .resolve(field, &m)
                .map(Expect::Material)
                .map_err(|e| e.with_hint("expect is \"solid\", \"empty\", or a material name from material_list"))
        }
    }
}

/// Run checks against the open world. Bad arguments fail the whole call
/// before anything runs; a check that runs and fails is a result, not an error.
pub fn run(session: &Session, checks: &[CheckSpec], cancel: &Cancel) -> ApiResult<CheckReport> {
    validate(checks, session.materials())?;
    let world = session.world_name()?;
    let mut results = Vec::with_capacity(checks.len());
    for (i, c) in checks.iter().enumerate() {
        cancel.check()?;
        let (kind, passed, detail) = run_one(session, &c.check, cancel)?;
        results.push(CheckResult {
            index: i,
            label: c.label.clone(),
            check: kind.into(),
            passed,
            detail,
        });
    }
    let failed = results.iter().filter(|r| !r.passed).count();
    results.sort_by_key(|r| (r.passed, r.index));
    Ok(CheckReport {
        world,
        passed: failed == 0,
        total: results.len(),
        failed,
        results,
    })
}

/// The nearest place to `at` (x, z) where a person (1.8 m tall, 0.6 m
/// wide) can stand on the ground with room above, out from `at` in rings
/// 1 m apart up to `radius` metres: [x, ground y, z]. None when there is
/// no such place. Used to put a new world's spawn point somewhere good.
pub fn standable_near(s: &Session, at: [f64; 2], radius: f64, cancel: &Cancel) -> ApiResult<Option<[f64; 3]>> {
    for ring in 0..=(radius.max(0.0) as usize) {
        let n = if ring == 0 { 1 } else { 8 * ring };
        for k in 0..n {
            cancel.check()?;
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            let p = [at[0] + ring as f64 * a.cos(), at[1] + ring as f64 * a.sin()];
            let Some(g) = s.ground_height(&[p], cancel)?.remove(0).height else {
                continue;
            };
            let c = Check::Standable {
                at: p,
                ground: None,
                height: 1.8,
                width: 0.6,
                below: Some(g + 0.5),
            };
            if run_one(s, &c, cancel)?.1 {
                return Ok(Some([p[0], g, p[1]]));
            }
        }
    }
    Ok(None)
}

fn run_one(s: &Session, c: &Check, cancel: &Cancel) -> ApiResult<(&'static str, bool, String)> {
    let materials = s.materials();
    let mat_name = |m: u16| materials.label(m);
    Ok(match c {
        Check::Voxel { at, expect } => {
            let got = s.voxel_get(&[*at])?.remove(0);
            let found = if got.solid { got.material_name.clone() } else { "empty".into() };
            let ok = match parse_expect("expect", expect, materials)? {
                Expect::Solid => got.solid,
                Expect::Empty => !got.solid,
                Expect::Material(m) => got.material == m,
            };
            ("voxel", ok, format!("expected {expect} at {at:?}, found {found}"))
        }
        Check::Region {
            min,
            max,
            solid_fraction,
            contains,
            excludes,
        } => {
            let st = s.region_stats(*min, *max, cancel)?;
            let mut problems = Vec::new();
            if let Some(r) = solid_fraction
                && !r.contains(st.solid_fraction)
            {
                problems.push(format!("solid fraction {:.4} is not {}", st.solid_fraction, r.describe()));
            }
            let present = |m: u16| st.materials.iter().any(|c| c.material == m && c.voxels > 0);
            for m in contains {
                let id = materials.resolve("contains", m)?;
                if !present(id) {
                    problems.push(format!("no {}", mat_name(id)));
                }
            }
            for m in excludes {
                let id = materials.resolve("excludes", m)?;
                if present(id) {
                    problems.push(format!("has {}", mat_name(id)));
                }
            }
            let top: Vec<String> = st
                .materials
                .iter()
                .take(4)
                .map(|m| format!("{} {:.1}%", m.name, m.fraction * 100.0))
                .collect();
            let coarse = if st.level > 0 {
                format!(" (sampled at {} m voxels)", st.voxel_size)
            } else {
                String::new()
            };
            let found = format!(
                "solid {:.1}%{}{coarse}",
                st.solid_fraction * 100.0,
                if top.is_empty() {
                    String::new()
                } else {
                    format!(": {}", top.join(", "))
                }
            );
            let ok = problems.is_empty();
            let detail = if ok {
                found
            } else {
                format!("{}; found {found}", problems.join("; "))
            };
            ("region", ok, detail)
        }
        Check::Ray {
            from,
            to,
            direction,
            max_distance,
            hit,
            distance,
            material,
        } => {
            let (dir, max) = match (to, direction) {
                (Some(t), _) => {
                    let d = DVec3::from_array(*t) - DVec3::from_array(*from);
                    (d.to_array(), d.length().max(1e-6))
                }
                (None, Some(d)) => (*d, max_distance.unwrap_or(100.0)),
                (None, None) => unreachable!("validated"),
            };
            let r = s.raycast(*from, dir, max, cancel)?;
            match r {
                None => (
                    "ray",
                    !hit,
                    format!("no hit within {max:.2} m (expected {})", if *hit { "a hit" } else { "none" }),
                ),
                Some(h) => {
                    let mut problems = Vec::new();
                    if !hit {
                        problems.push("expected no hit".to_string());
                    }
                    if let Some(rg) = distance
                        && !rg.contains(h.distance)
                    {
                        problems.push(format!("distance is not {}", rg.describe()));
                    }
                    if let Some(m) = material {
                        let id = materials.resolve("material", m)?;
                        if h.material != id {
                            problems.push(format!("expected {}", mat_name(id)));
                        }
                    }
                    let found = format!(
                        "hit {} at {:.2} m, point [{:.2}, {:.2}, {:.2}]",
                        h.material_name, h.distance, h.point[0], h.point[1], h.point[2]
                    );
                    let ok = problems.is_empty();
                    ("ray", ok, if ok { found } else { format!("{}; {found}", problems.join("; ")) })
                }
            }
        }
        Check::Ground { at, height, material } => {
            let g = s.ground_height(&[*at], cancel)?.remove(0);
            match g.height {
                None => ("ground", false, format!("no ground under [{}, {}]", at[0], at[1])),
                Some(h) => {
                    let mut problems = Vec::new();
                    if let Some(r) = height
                        && !r.contains(h)
                    {
                        problems.push(format!("height is not {}", r.describe()));
                    }
                    let name = g.material_name.unwrap_or_default();
                    if let Some(m) = material {
                        let id = materials.resolve("material", m)?;
                        if materials.name_of(id).as_deref() != Some(name.as_str()) {
                            problems.push(format!("expected {}", mat_name(id)));
                        }
                    }
                    let found = format!("ground {name} at {h:.3} m");
                    let ok = problems.is_empty();
                    ("ground", ok, if ok { found } else { format!("{}; {found}", problems.join("; ")) })
                }
            }
        }
        Check::Standable {
            at,
            ground,
            height,
            width,
            below,
        } => {
            let (h, floor_name) = match below {
                Some(y) => match s.raycast([at[0], *y, at[1]], [0.0, -1.0, 0.0], 2000.0, cancel)? {
                    Some(hit) if hit.distance <= 0.0 => {
                        return Ok((
                            "standable",
                            false,
                            format!("[{}, {y}, {}] is inside solid {}", at[0], at[1], hit.material_name),
                        ));
                    }
                    Some(hit) => (hit.point[1], hit.material_name),
                    None => return Ok(("standable", false, format!("no floor below [{}, {y}, {}]", at[0], at[1]))),
                },
                None => {
                    let g = s.ground_height(&[*at], cancel)?.remove(0);
                    let Some(h) = g.height else {
                        return Ok(("standable", false, format!("no ground under [{}, {}]", at[0], at[1])));
                    };
                    (h, g.material_name.unwrap_or_default())
                }
            };
            if let Some(r) = ground
                && !r.contains(h)
            {
                return Ok(("standable", false, format!("ground at {h:.3} m is not {}", r.describe())));
            }
            // Start a hair above the surface so the ground voxel itself
            // is not counted.
            let w = width / 2.0;
            let lo = [at[0] - w, h + 0.01, at[1] - w];
            let hi = [at[0] + w, h + height, at[1] + w];
            let st = s.region_stats(lo, hi, cancel)?;
            if st.solid_fraction > 0.0 {
                let what: Vec<String> = st.materials.iter().take(3).map(|m| m.name.clone()).collect();
                let low = st.solid_y_range.map(|r| format!(", lowest at {:.2} m", r[0])).unwrap_or_default();
                (
                    "standable",
                    false,
                    format!(
                        "ground {} at {h:.3} m but the {height} m above is blocked ({:.1}% solid: {}{low})",
                        floor_name,
                        st.solid_fraction * 100.0,
                        what.join(", ")
                    ),
                )
            } else {
                (
                    "standable",
                    true,
                    format!("ground {floor_name} at {h:.3} m, {height} m clear above"),
                )
            }
        }
    })
}

// ------------------------------------------------------------ saved tests

/// A saved test: checks (and optionally goldens) against one world.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TestSpec {
    #[serde(default)]
    pub description: String,
    /// World to run against; default: whichever world is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    #[serde(default)]
    pub checks: Vec<CheckSpec>,
    /// Golden images (from golden_check) to compare as part of this test.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub goldens: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TestSummary {
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    pub checks: usize,
    pub goldens: Vec<String>,
}

fn tests_dir(root: &Path) -> PathBuf {
    root.join("tests").join("checks")
}

fn test_path(root: &Path, name: &str) -> ApiResult<PathBuf> {
    voxel_project::validate_name("test", name)?;
    Ok(tests_dir(root).join(format!("{name}.json")))
}

impl TestSpec {
    pub fn validate(&self, materials: &Materials) -> ApiResult<()> {
        if self.checks.is_empty() && self.goldens.is_empty() {
            return Err(ApiError::invalid("checks", "a test needs at least one check or golden"));
        }
        if !self.checks.is_empty() {
            validate(&self.checks, materials)?;
        }
        if self.description.chars().count() > 500 {
            return Err(ApiError::invalid("description", "at most 500 characters"));
        }
        if let Some(w) = &self.world {
            voxel_project::validate_name("world", w)?;
        }
        for g in &self.goldens {
            voxel_project::validate_name("golden", g)?;
        }
        Ok(())
    }
}

pub fn test_save(root: &Path, name: &str, spec: &TestSpec, materials: &Materials) -> ApiResult<PathBuf> {
    spec.validate(materials)?;
    let p = test_path(root, name)?;
    voxel_project::fsutil::create_dir_all(&tests_dir(root))?;
    let text = serde_json::to_string_pretty(spec).map_err(|e| ApiError::internal(e.to_string()))?;
    voxel_project::fsutil::atomic_write(&p, text.as_bytes())?;
    Ok(p)
}

pub fn test_load(root: &Path, name: &str, materials: &Materials) -> ApiResult<TestSpec> {
    let p = test_path(root, name)?;
    if !p.exists() {
        return Err(ApiError::new(ErrorCode::NotFound, format!("no test named '{name}'")).with_hint("test_list shows the saved tests"));
    }
    let text = voxel_project::fsutil::read_to_string(&p)?;
    let spec: TestSpec = serde_json::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))?;
    spec.validate(materials)
        .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {}", p.display(), e.message)))?;
    Ok(spec)
}

pub fn test_delete(root: &Path, name: &str) -> ApiResult<()> {
    let p = test_path(root, name)?;
    if !p.exists() {
        return Err(ApiError::new(ErrorCode::NotFound, format!("no test named '{name}'")));
    }
    std::fs::remove_file(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))
}

/// Is this file in tests/checks/ a world's game_check settings (win, goals,
/// time limits), not a saved test? Both live in that folder.
fn is_game_check(path: &Path) -> bool {
    let Ok(text) = voxel_project::fsutil::read_to_string(path) else {
        return false;
    };
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str(&text) else {
        return false;
    };
    !o.contains_key("checks")
        && ["goals", "win", "time_limit_s", "max_minutes", "run"]
            .iter()
            .any(|k| o.contains_key(*k))
}

/// Saved tests by name. A file that does not parse is listed with its
/// error as the description, so a broken test is visible, not hidden.
/// Remembered game_check settings are no tests and are left out.
pub fn test_list(root: &Path, materials: &Materials) -> ApiResult<Vec<TestSummary>> {
    let dir = tests_dir(root);
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Ok(out);
    };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".json")).map(str::to_string))
        .filter(|n| voxel_project::validate_name("test", n).is_ok())
        .filter(|n| !is_game_check(&dir.join(format!("{n}.json"))))
        .collect();
    names.sort();
    for n in names {
        match test_load(root, &n, materials) {
            Ok(t) => out.push(TestSummary {
                name: n,
                description: t.description,
                world: t.world,
                checks: t.checks.len(),
                goldens: t.goldens,
            }),
            Err(e) => out.push(TestSummary {
                name: n,
                description: format!("BROKEN: {}", e.message),
                world: None,
                checks: 0,
                goldens: vec![],
            }),
        }
    }
    Ok(out)
}
