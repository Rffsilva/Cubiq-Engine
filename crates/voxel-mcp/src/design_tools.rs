//! The game design as data: `design.toml` in the project folder says what
//! the game must be (its worlds, what each holds, how it is won, how it
//! should pace) and `design_check` measures the project against it,
//! listing what is done and what is still missing, with the call that
//! starts each missing piece. "Make me a game" becomes a loop with an end:
//! write the design, build, check, repeat until every line passes.

use std::path::{Path, PathBuf};

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use voxel_api::{ApiError, ApiResult, ErrorCode};

use crate::agentbench::{Check, judge};
use crate::client::InProcess;
use crate::gamecheck::WinCondition;
use crate::tools::{ServerOptions, ToolError, VoxelServer};

/// The design file, in the project folder.
pub const DESIGN_FILE: &str = "design.toml";

/// How many of something a world (or the project) must have.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Count {
    /// An entity kind ("coin", "wolf", "spawn"), or with `prefab` a prefab
    /// name whose stamps are counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Count entities with this script ("kit/pickup") instead of a kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Count stamps of this prefab ("cottage") instead of entities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
    /// Why, in words (shown in the check).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// How a world should play, measured by playtest_report.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pacing {
    /// A casual player (walking) wins in at least this many seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_min_s: Option<f64>,
    /// ... and at most this many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_max_s: Option<f64>,
    /// The first goal is reached within this many seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_goal_max_s: Option<f64>,
    /// Never longer than this without reaching anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub longest_wait_max_s: Option<f64>,
    /// Novices must be able to win.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub novices_win: Option<bool>,
    /// playtest_report's overall score at least this (0-100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overall_min: Option<u32>,
}

/// One world (level) of the game.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Level {
    /// The world's name.
    pub world: String,
    /// What happens here, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// The world generator it must use ("flat", "terrain", ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    /// Things the world must hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub has: Vec<Count>,
    /// Light: the hour must be in [from, to] (e.g. [17, 20] for dusk).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<[f64; 2]>,
    /// Bots must be able to play it to the win (game_check passes).
    #[serde(default = "yes")]
    pub playable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<Pacing>,
}

fn yes() -> bool {
    true
}

/// Assets the project must have, by name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Assets {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutscenes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogues: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefabs: Vec<String>,
}

/// The whole design.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub title: String,
    /// The game in one or two sentences.
    pub pitch: String,
    /// "coin hunt", "platformer", "arena survival"...
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub genre: String,
    /// What a player does again and again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub core_loop: String,
    /// How a player wins, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub win: String,
    /// How a player loses, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lose: String,
    /// What winning looks like to the bots (for every level without its
    /// own saved check settings), e.g. {"hud_contains": "wins"}.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_condition: Option<WinCondition>,
    /// Players at once, [min, max].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<[u32; 2]>,
    #[serde(default, rename = "level", skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<Level>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<Assets>,
    /// Anything else, as raw checks: a tool call and what its answer must
    /// say (the agent benchmark's check format).
    #[serde(default, rename = "check", skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Check>,
}

impl Design {
    fn validate(&self) -> ApiResult<()> {
        if self.title.trim().is_empty() {
            return Err(ApiError::invalid("title", "give the game a title"));
        }
        if self.levels.len() > 64 {
            return Err(ApiError::invalid("level", "at most 64 levels"));
        }
        for (i, l) in self.levels.iter().enumerate() {
            if l.world.trim().is_empty() {
                return Err(ApiError::invalid(format!("level[{i}].world"), "name the world"));
            }
            for (j, c) in l.has.iter().enumerate() {
                let n = [c.kind.is_some(), c.script.is_some(), c.prefab.is_some()]
                    .iter()
                    .filter(|b| **b)
                    .count();
                if n != 1 {
                    return Err(ApiError::invalid(
                        format!("level[{i}].has[{j}]"),
                        "give exactly one of kind, script or prefab",
                    ));
                }
                if c.min.is_none() && c.max.is_none() {
                    return Err(ApiError::invalid(format!("level[{i}].has[{j}]"), "give min, max or both"));
                }
            }
            if let Some([a, b]) = l.time_of_day
                && !((0.0..=24.0).contains(&a) && (0.0..=24.0).contains(&b))
            {
                return Err(ApiError::invalid(format!("level[{i}].time_of_day"), "hours from 0 to 24"));
            }
        }
        if let Some(w) = &self.win_condition {
            w.validate()?;
        }
        Ok(())
    }
}

/// One line of the design, checked.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DesignItem {
    /// The level's world, or "project".
    pub r#where: String,
    /// What the design asks for.
    pub what: String,
    pub done: bool,
    /// What the project has.
    pub detail: String,
    /// How to make it pass, when it does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DesignCheck {
    pub title: String,
    pub done: usize,
    pub total: usize,
    /// 0-100.
    pub percent: u32,
    /// Every line passes: the game is what the design says.
    pub complete: bool,
    pub items: Vec<DesignItem>,
    /// The first thing to do next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignGot {
    /// False when the project has no design yet (`design` is then an example).
    pub exists: bool,
    pub path: String,
    pub design: Design,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DesignSaveArgs {
    pub design: Design,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DesignSaved {
    pub path: String,
    pub levels: usize,
    /// Lines design_check will check.
    pub lines: usize,
    pub next: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignCheckArgs {
    /// Also play: game_check for `playable` levels and playtest_report for
    /// `pacing` (default true). False checks only what is built, in a
    /// second or two.
    #[serde(default)]
    pub play: Option<bool>,
}

pub(crate) fn example() -> Design {
    Design {
        title: "Meadow Coins".into(),
        pitch: "Race your friends to collect the most coins scattered over rolling hills before the timer runs out.".into(),
        genre: "coin hunt".into(),
        core_loop: "spot a coin, run to it, grab it, look for the next".into(),
        win: "most coins when the 3-minute round ends, or all coins taken".into(),
        lose: "someone else has more coins".into(),
        win_condition: Some(serde_json::from_value(json!({"hud_contains": "wins"})).expect("example win")),
        players: Some([1, 4]),
        levels: vec![Level {
            world: "main".into(),
            about: "rolling hills with coins in the open and some behind hills".into(),
            generator: Some("terrain".into()),
            has: vec![
                Count {
                    kind: Some("coin".into()),
                    script: None,
                    prefab: None,
                    min: Some(30),
                    max: None,
                    why: "enough to keep searching for 3 minutes".into(),
                },
                Count {
                    kind: Some("spawn".into()),
                    script: None,
                    prefab: None,
                    min: Some(4),
                    max: None,
                    why: "four players".into(),
                },
            ],
            time_of_day: None,
            playable: true,
            pacing: Some(Pacing {
                first_goal_max_s: Some(15.0),
                longest_wait_max_s: Some(30.0),
                novices_win: Some(true),
                overall_min: Some(80),
                ..Default::default()
            }),
        }],
        assets: Some(Assets {
            screens: vec!["coin_hunt_hud".into()],
            ..Default::default()
        }),
        checks: Vec::new(),
    }
}

fn design_path(root: &Path) -> PathBuf {
    root.join(DESIGN_FILE)
}

pub(crate) fn read_design(root: &Path) -> ApiResult<Option<Design>> {
    let p = design_path(root);
    match std::fs::read_to_string(&p) {
        Ok(t) => toml::from_str(&t).map(Some).map_err(|e| {
            ApiError::new(ErrorCode::Corrupt, format!("{DESIGN_FILE}: {e}"))
                .with_hint("fix the file, or save a new design with design_save")
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ApiError::internal(format!("{}: {e}", p.display()))),
    }
}

/// A planned check: where, what, the check, and how to fix it.
struct Line {
    r#where: String,
    what: String,
    check: Check,
    how: String,
}

fn check(tool: &str, args: Value, path: &str) -> Check {
    Check {
        name: String::new(),
        points: 1,
        tool: tool.into(),
        args,
        path: path.into(),
        ok: None,
        eq: None,
        one_of: vec![],
        gte: None,
        lte: None,
        contains: None,
        count_where: None,
        count_like: None,
        sum: None,
    }
}

/// The lines to check, in the design's order. Level lines run with that
/// level's world open.
fn plan(d: &Design, play: bool) -> Vec<Line> {
    let mut out = Vec::new();
    for l in &d.levels {
        let w = l.world.clone();
        let mut c = check("world_list", json!({}), "/worlds");
        c.count_where = Some(("name".into(), json!(w)));
        c.gte = Some(1.0);
        out.push(Line {
            r#where: w.clone(),
            what: format!("the world {w} exists"),
            check: c,
            how: format!(
                "world_create {{\"name\": \"{w}\", \"generator\": \"{}\"}}",
                l.generator.as_deref().unwrap_or("flat")
            ),
        });
        if let Some(g) = &l.generator {
            let mut c = check("world_info", json!({}), "/generator");
            c.eq = Some(json!(g));
            out.push(Line {
                r#where: w.clone(),
                what: format!("made with the {g} generator"),
                check: c,
                how: format!("the generator is chosen at world_create; make a new world with \"generator\": \"{g}\" and move the content (world_copy cannot change it)"),
            });
        }
        for h in &l.has {
            let range = match (h.min, h.max) {
                (Some(a), Some(b)) if a == b => format!("exactly {a}"),
                (Some(a), Some(b)) => format!("{a} to {b}"),
                (Some(a), None) => format!("at least {a}"),
                (None, Some(b)) => format!("at most {b}"),
                (None, None) => String::new(),
            };
            let (mut c, thing, how) = if let Some(p) = &h.prefab {
                let mut c = check("world_describe", json!({}), "/stamps");
                c.count_where = Some(("prefab".into(), json!(p)));
                c.sum = Some("count".into());
                (
                    c,
                    format!("stamps of {p}"),
                    format!(
                        "edit {{\"ops\": [{{\"op\": \"stamp\", \"prefab\": \"{p}\", \"at\": [x, y, z]}}]}} (library_add it first if it is a library item)"
                    ),
                )
            } else if let Some(s) = &h.script {
                let mut c = check("entity_list", json!({}), "/entities");
                c.count_where = Some(("script".into(), json!(s)));
                (
                    c,
                    format!("entities with script {s}"),
                    format!("entity_place {{\"kind\": \"...\", \"script\": \"{s}\", \"pos\": [x, y, z]}} or entity_update"),
                )
            } else {
                let k = h.kind.clone().unwrap_or_default();
                let mut c = check("entity_list", json!({}), "/entities");
                c.count_where = Some(("kind".into(), json!(k)));
                (
                    c,
                    format!("{k} entities"),
                    format!("entity_place {{\"kind\": \"{k}\", \"pos\": [x, y, z]}} (or a template or scatter that makes them)"),
                )
            };
            c.gte = h.min.map(f64::from);
            c.lte = h.max.map(f64::from);
            out.push(Line {
                r#where: w.clone(),
                what: format!(
                    "{range} {thing}{}",
                    if h.why.is_empty() { String::new() } else { format!(" ({})", h.why) }
                ),
                check: c,
                how,
            });
        }
        if let Some([a, b]) = l.time_of_day {
            let mut c = check("lighting_get", json!({}), "/lighting/time");
            c.gte = Some(a);
            c.lte = Some(b);
            out.push(Line {
                r#where: w.clone(),
                what: format!("the light is at {a}:00 to {b}:00"),
                check: c,
                how: format!("lighting_set {{\"time\": {}}}", (a + b) / 2.0),
            });
        }
        if play && l.playable {
            let mut args = json!({"world": w});
            if let Some(win) = &d.win_condition {
                args["win"] = serde_json::to_value(win).unwrap_or(Value::Null);
            }
            let mut c = check("game_check", args, "/passed");
            c.eq = Some(json!(true));
            out.push(Line {
                r#where: w.clone(),
                what: "bots can play it to the win".into(),
                check: c,
                how: format!("game_check {{\"world\": \"{w}\"}} and fix its first suggestion; save the win with \"remember\": true"),
            });
        }
        if play && let Some(p) = &l.pacing {
            let pt = |path: &str| check("playtest_report", json!({"world": w}), path);
            let mut add = |what: String, c: Check, how: &str| {
                out.push(Line {
                    r#where: w.clone(),
                    what,
                    check: c,
                    how: how.into(),
                })
            };
            // runs: expert, casual, novice (playtest_report's default order).
            if let Some(v) = p.win_min_s {
                let mut c = pt("/runs/1/seconds_to_win");
                c.gte = Some(v);
                add(
                    format!("a casual player needs at least {v:.0} s to win"),
                    c,
                    "add more to do: more goals, a larger area, a score target",
                );
            }
            if let Some(v) = p.win_max_s {
                let mut c = pt("/runs/1/seconds_to_win");
                c.lte = Some(v);
                add(
                    format!("a casual player wins within {v:.0} s"),
                    c,
                    "fewer or closer goals, shorter paths, a shorter round",
                );
            }
            if let Some(v) = p.first_goal_max_s {
                let mut c = pt("/runs/1/first_progress_s");
                c.lte = Some(v);
                add(
                    format!("the first goal within {v:.0} s"),
                    c,
                    "put something to reach or pick up near the spawn",
                );
            }
            if let Some(v) = p.longest_wait_max_s {
                let mut c = pt("/runs/1/longest_wait_s");
                c.lte = Some(v);
                add(
                    format!("never more than {v:.0} s without reaching anything"),
                    c,
                    "add pickups or checkpoints along the long stretches (playtest_report {\"pin\": true} marks them)",
                );
            }
            if p.novices_win == Some(true) {
                let mut c = pt("/runs/2/passed");
                c.eq = Some(json!(true));
                add(
                    "novice players can win".into(),
                    c,
                    "playtest_report shows where novices get stuck: make that spot easier",
                );
            }
            if let Some(v) = p.overall_min {
                let mut c = pt("/scores/overall");
                c.gte = Some(v as f64);
                add(
                    format!("playtest score at least {v}"),
                    c,
                    "fix playtest_report's problems, most important first",
                );
            }
        }
    }
    if let Some(a) = &d.assets {
        let lists: [(&str, &str, &Vec<String>, &str); 8] = [
            ("script", "script_list", &a.scripts, "script_write"),
            ("screen", "screen_list", &a.screens, "screen_save"),
            ("cutscene", "cutscene_list", &a.cutscenes, "cutscene_save"),
            ("dialogue", "dialogue_list", &a.dialogues, "dialogue_save"),
            ("quest", "quest_list", &a.quests, "quest_save"),
            ("sound", "sound_list", &a.sounds, "sound_import or library_add"),
            ("effect", "effect_list", &a.effects, "effect_save or library_add"),
            (
                "prefab",
                "prefab_list",
                &a.prefabs,
                "prefab_from_region, prefab_from_shapes or library_add",
            ),
        ];
        for (kind, tool, names, make) in lists {
            for n in names {
                // Drawn effects are listed as "name.flare".
                let (n, tool, make) = match n.strip_suffix(".flare") {
                    Some(n) if kind == "effect" => (n, "flare_list", "flare_write"),
                    _ => (n.as_str(), tool, make),
                };
                let mut c = check(tool, json!({}), &format!("/{kind}s"));
                c.count_where = Some(("name".into(), json!(n)));
                c.gte = Some(1.0);
                out.push(Line {
                    r#where: "project".into(),
                    what: format!("a {kind} named {n}"),
                    check: c,
                    how: format!("{make} \"{n}\""),
                });
            }
        }
    }
    for c in &d.checks {
        out.push(Line {
            r#where: "project".into(),
            what: c.name.clone(),
            check: c.clone(),
            how: format!("make {}{} pass", c.tool, c.path),
        });
    }
    out
}

/// Check the project at `root` against `d` with a second, read-only
/// server (so the agent's own server and its running game are left alone).
async fn run_check(root: &Path, d: &Design, play: bool) -> Result<DesignCheck, String> {
    let parent = root.parent().ok_or("the project folder needs a parent folder")?;
    let name = root
        .file_name()
        .ok_or("the project folder has no name")?
        .to_string_lossy()
        .into_owned();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(parent.to_path_buf()),
        author: "design-check".into(),
        open: Some(name),
        ..Default::default()
    })
    .await?;
    let mut items = Vec::new();
    let mut open_world: Option<String> = None;
    let mut playtests: std::collections::HashMap<String, crate::client::ToolAnswer> = Default::default();
    for l in plan(d, play) {
        if l.r#where != "project" && open_world.as_deref() != Some(&l.r#where) && l.check.tool != "world_list" {
            let a = c.call("world_open", json!({"name": l.r#where})).await?;
            if !a.ok {
                items.push(DesignItem {
                    r#where: l.r#where.clone(),
                    what: l.what,
                    done: false,
                    detail: format!("the world {} does not open", l.r#where),
                    how: Some(format!("world_create {{\"name\": \"{}\"}}", l.r#where)),
                });
                continue;
            }
            open_world = Some(l.r#where.clone());
        }
        // One playtest per world answers all its pacing lines.
        let answer = if l.check.tool == "playtest_report" {
            match playtests.get(&l.r#where) {
                Some(a) => a.clone(),
                None => {
                    let a = c.call(&l.check.tool, l.check.args.clone()).await?;
                    playtests.insert(l.r#where.clone(), a.clone());
                    a
                }
            }
        } else {
            c.call(&l.check.tool, l.check.args.clone()).await?
        };
        let (done, detail) = judge(&l.check, &answer);
        items.push(DesignItem {
            r#where: l.r#where,
            what: l.what,
            done,
            detail,
            how: (!done).then_some(l.how),
        });
    }
    let done = items.iter().filter(|i| i.done).count();
    let total = items.len();
    let mut notes = Vec::new();
    if !play {
        notes.push("play: false: playability and pacing were not checked".into());
    }
    if total == 0 {
        notes.push("the design names no levels, assets or checks: add [[level]] entries".into());
    }
    Ok(DesignCheck {
        title: d.title.clone(),
        done,
        total,
        percent: (done * 100).checked_div(total).unwrap_or(0) as u32,
        complete: total > 0 && done == total,
        next: items
            .iter()
            .find(|i| !i.done)
            .map(|i| format!("{}: {} -> {}", i.r#where, i.what, i.how.clone().unwrap_or_default())),
        items,
        notes,
    })
}

#[tool_router(router = design_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The game's design as data (design.toml in the project folder): title, pitch, core loop, win and lose, and per level (world) what it must hold (counts of entity kinds, scripts or prefab stamps), the time of day, whether bots must win it, and pacing targets; plus named assets and raw checks. No design yet: returns an example to start from (exists: false). Write the design first, then build until design_check passes.",
        annotations(read_only_hint = true)
    )]
    async fn design_get(&self) -> Result<Json<DesignGot>, ToolError> {
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let got = read_design(&root).map_err(ToolError)?;
        Ok(Json(DesignGot {
            exists: got.is_some(),
            path: DESIGN_FILE.into(),
            design: got.unwrap_or_else(example),
        }))
    }

    #[tool(
        description = "Save the game's design (design.toml), replacing the old one. Checked first: a title, every level names a world, every `has` gives one of kind/script/prefab and a min or max. Then build and run design_check. Example: design_get's example, changed to your game."
    )]
    async fn design_save(&self, Parameters(a): Parameters<DesignSaveArgs>) -> Result<Json<DesignSaved>, ToolError> {
        a.design.validate().map_err(|e| {
            let f = e.field.clone().map(|f| format!("design.{f}")).unwrap_or_else(|| "design".into());
            ToolError(e.with_field(f))
        })?;
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let text = toml::to_string_pretty(&a.design).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
        let path = design_path(&root);
        std::fs::write(
            &path,
            format!("# The game's design: design_check measures the project against it.\n\n{text}"),
        )
        .map_err(|e| ToolError(ApiError::internal(format!("{}: {e}", path.display()))))?;
        Ok(Json(DesignSaved {
            path: DESIGN_FILE.into(),
            levels: a.design.levels.len(),
            lines: plan(&a.design, true).len(),
            next: "build it, then design_check {} (design_check {\"play\": false} for a quick look at what is built)".into(),
        }))
    }

    #[tool(
        description = "Is the game what its design says? Checks every line of design.toml against the project: worlds exist with the right generator, each holds the counts asked for, the light, named assets, bots can win (game_check) and pacing targets (playtest_report), raw checks. Returns done/total, each line with what was found and how to fix it, and `next`: the first thing to do. Changes nothing (it reads the saved project, so the open world's unsaved state does not matter). play: false skips playing for a quick look. Repeat build -> design_check until complete.",
        annotations(read_only_hint = true)
    )]
    async fn design_check(&self, Parameters(a): Parameters<DesignCheckArgs>) -> Result<Json<DesignCheck>, ToolError> {
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let Some(d) = read_design(&root).map_err(ToolError)? else {
            return Err(ToolError(
                ApiError::new(ErrorCode::NotFound, "this project has no design yet")
                    .with_hint("design_get {} shows an example; design_save {\"design\": {...}} saves yours"),
            ));
        };
        run_check(&root, &d, a.play.unwrap_or(true))
            .await
            .map(Json)
            .map_err(|e| ToolError(ApiError::new(ErrorCode::FailedPrecondition, e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_round_trips_and_plans() {
        let d = example();
        d.validate().unwrap();
        let text = toml::to_string_pretty(&d).unwrap();
        let back: Design = toml::from_str(&text).unwrap();
        assert_eq!(back, d);
        let lines = plan(&d, true);
        // world, generator, 2 counts, playable, 4 pacing, 1 screen.
        assert_eq!(lines.len(), 10, "{:?}", lines.iter().map(|l| &l.what).collect::<Vec<_>>());
        assert_eq!(plan(&d, false).len(), 5);
    }

    #[test]
    fn bad_designs_are_refused() {
        let mut d = example();
        d.levels[0].has[0].script = Some("kit/pickup".into());
        let e = d.validate().unwrap_err();
        assert_eq!(e.field.as_deref(), Some("level[0].has[0]"));
        let mut d = example();
        d.title = " ".into();
        assert!(d.validate().is_err());
    }
}
