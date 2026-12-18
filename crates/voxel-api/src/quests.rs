//! Quests: tasks a game gives a player, saved as
//! `assets/quests/<name>.toml`. A quest is a title, a description, a list
//! of steps done in order (each with one goal) and rewards. A player's
//! progress lives in their saved data under the keys below, so it lasts
//! between sessions, and dialogue choices can start and check quests with
//! their `set` and `if`. The game kit's `kit/quests` behaviour moves
//! players through the steps.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;
use crate::session::dialogue::{check_key, check_value};

/// Most quests a project may hold.
pub const MAX_QUESTS: usize = 200;
/// Most steps of one quest.
pub const MAX_STEPS: usize = 32;
/// Most characters of a quest's name (its data keys must fit 64).
pub const MAX_NAME: usize = 32;
/// Most characters of a step id.
pub const MAX_STEP_ID: usize = 24;
/// Most characters of a title or a step's text.
pub const MAX_LINE: usize = 120;
/// Most characters of a description.
pub const MAX_TEXT: usize = 600;
/// Largest `count` of a step.
pub const MAX_COUNT: u32 = 1_000_000;
/// What every quest data key starts with.
pub const KEY_PREFIX: &str = "quest_";
/// The value of [`key`] while the quest is being done.
pub const ACTIVE: &str = "active";
/// The value of [`key`] once it is finished.
pub const DONE: &str = "done";

/// The player data key that says where a player is with a quest: not set
/// (never started), "active" or "done". Setting it to "active" (a dialogue
/// choice's `set`) starts the quest.
pub fn key(quest: &str) -> String {
    format!("{KEY_PREFIX}{quest}")
}

/// The key of the step an active quest is at, counted from 1.
pub fn key_step(quest: &str) -> String {
    format!("{KEY_PREFIX}{quest}_step")
}

/// The key of how far the current step is (items held, enemies beaten).
pub fn key_count(quest: &str) -> String {
    format!("{KEY_PREFIX}{quest}_count")
}

/// The key that is true once the quest is finished.
pub fn key_done(quest: &str) -> String {
    format!("{KEY_PREFIX}{quest}_done")
}

/// The key that is true while the step with this id is the current one.
pub fn key_at(quest: &str, step_id: &str) -> String {
    format!("{KEY_PREFIX}{quest}_{step_id}")
}

/// What a step asks of the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// Have a conversation: `target` is the dialogue's name.
    #[default]
    TalkTo,
    /// Hold `count` of the item `target`.
    Collect,
    /// Come within `radius` metres of the entity named `target` (walking
    /// into a trigger of that name counts too), or of the point `at`.
    Reach,
    /// Beat `count` entities whose kind or name is `target`.
    Defeat,
    /// The player's saved value `target` is set (a script or a dialogue
    /// choice sets it), or a script calls `game.quest_progress`.
    Flag,
}

impl Goal {
    pub fn word(self) -> &'static str {
        match self {
            Goal::TalkTo => "talk_to",
            Goal::Collect => "collect",
            Goal::Reach => "reach",
            Goal::Defeat => "defeat",
            Goal::Flag => "flag",
        }
    }
}

fn one() -> u32 {
    1
}
fn is_one(n: &u32) -> bool {
    *n == 1
}
fn is_false(b: &bool) -> bool {
    !*b
}

/// One step of a quest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Optional name of the step (a-z, 0-9, '-', '_'; not "step", "count"
    /// or "done"): while it is the current step the player's saved value
    /// `quest_<quest>_<id>` is true, so a dialogue choice can ask for it
    /// with `if`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// What the quest log shows for this step ("Find 3 herbs").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// "talk_to", "collect", "reach", "defeat" or "flag".
    pub goal: Goal,
    /// talk_to: a dialogue's name. collect: an item's name. reach: an
    /// entity's name. defeat: an entity kind or name. flag: a saved data key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// collect and defeat: how many (default 1).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub count: u32,
    /// reach: a point [x, y, z] in metres instead of an entity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// reach: how close counts, metres (default 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// collect: take the items from the player when the step is done.
    #[serde(default, skip_serializing_if = "is_false")]
    pub take: bool,
}

/// What a player gets when the quest is finished.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rewards {
    /// Items given: {name: count}.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, u32>,
    /// Saved player data set: {key: number, text or true/false}.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, serde_json::Value>,
    /// Points (kit/score).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub score: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Rewards {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.data.is_empty() && self.score == 0.0
    }
}

/// A quest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Quest {
    /// Its name in the quest log.
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Done in order; the quest is finished after the last.
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Rewards::is_empty")]
    pub rewards: Rewards,
}

fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_STEP_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

impl Step {
    /// The step's line in the quest log: its text, or one made from the goal.
    pub fn line(&self) -> String {
        if !self.text.trim().is_empty() {
            return self.text.clone();
        }
        match self.goal {
            Goal::TalkTo => format!("Talk to {}", self.target),
            Goal::Collect => format!("Collect {} {}", self.count, self.target),
            Goal::Reach if self.target.is_empty() => "Go to the marked place".into(),
            Goal::Reach => format!("Go to {}", self.target),
            Goal::Defeat => format!("Defeat {} {}", self.count, self.target),
            Goal::Flag => format!("Do: {}", self.target),
        }
    }

    /// How many the step counts up to (1 for goals without a count).
    pub fn need(&self) -> u32 {
        match self.goal {
            Goal::Collect | Goal::Defeat => self.count.max(1),
            _ => 1,
        }
    }
}

impl Quest {
    /// What is wrong, as (field, message); empty when it can be played.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut p = |f: String, m: String| out.push((f, m));
        if self.title.trim().is_empty() {
            p("title".into(), "give the quest a title (shown in the quest log)".into());
        }
        if self.title.chars().count() > MAX_LINE {
            p("title".into(), format!("at most {MAX_LINE} characters"));
        }
        if self.description.chars().count() > MAX_TEXT {
            p("description".into(), format!("at most {MAX_TEXT} characters"));
        }
        if self.steps.is_empty() {
            p(
                "steps".into(),
                "give at least one step, like {goal = \"collect\", target = \"herb\", count = 3}".into(),
            );
        }
        if self.steps.len() > MAX_STEPS {
            p("steps".into(), format!("at most {MAX_STEPS} steps"));
        }
        for (i, s) in self.steps.iter().enumerate() {
            let f = |n: &str| format!("steps[{i}].{n}");
            let goal = s.goal.word();
            if !s.id.is_empty() {
                if !id_ok(&s.id) {
                    p(
                        f("id"),
                        format!("'{}': step ids are 1 to {MAX_STEP_ID} characters of a-z, 0-9, '-' or '_'", s.id),
                    );
                } else if ["step", "count", "done"].contains(&s.id.as_str()) {
                    p(
                        f("id"),
                        format!("\"{}\" is taken by the quest's own saved values; pick another id", s.id),
                    );
                } else if self.steps[..i].iter().any(|o| o.id == s.id) {
                    p(f("id"), format!("two steps are called '{}'", s.id));
                }
            }
            if s.text.chars().count() > MAX_LINE {
                p(f("text"), format!("at most {MAX_LINE} characters"));
            }
            let needs_target = s.goal != Goal::Reach || s.at.is_none();
            if s.target.trim().is_empty() && needs_target {
                let what = match s.goal {
                    Goal::TalkTo => "the name of the dialogue to have (dialogue_list shows them)",
                    Goal::Collect => "the name of the item to hold",
                    Goal::Reach => "the name of the entity to walk to, or give `at` = [x, y, z]",
                    Goal::Defeat => "the kind or name of the entities to beat, like \"wolf\"",
                    Goal::Flag => "the saved data key that finishes the step when it is set",
                };
                p(f("target"), format!("a {goal} step needs a target: {what}"));
            } else if !s.target.is_empty()
                && let Err(e) = check_key(&s.target)
            {
                p(f("target"), e);
            }
            if s.goal == Goal::Reach && s.at.is_some() && !s.target.is_empty() {
                p(f("at"), "give either target (an entity's name) or at (a point), not both".into());
            }
            if s.at.is_some() && s.goal != Goal::Reach {
                p(f("at"), format!("only reach steps have a point; this one is {goal}"));
            }
            if let Some(at) = s.at
                && !at.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
            {
                p(f("at"), "must be [x, y, z] in metres".into());
            }
            if s.radius.is_some() && s.goal != Goal::Reach {
                p(f("radius"), format!("only reach steps have a radius; this one is {goal}"));
            }
            if let Some(r) = s.radius
                && !(r.is_finite() && (0.5..=200.0).contains(&r))
            {
                p(f("radius"), "0.5 to 200 metres".into());
            }
            let counted = matches!(s.goal, Goal::Collect | Goal::Defeat);
            if s.count == 0 || s.count > MAX_COUNT {
                p(f("count"), format!("1 to {MAX_COUNT}"));
            } else if s.count != 1 && !counted {
                p(
                    f("count"),
                    format!("only collect and defeat steps count; a {goal} step is done at once (leave count out)"),
                );
            }
            if s.take && s.goal != Goal::Collect {
                p(f("take"), format!("only collect steps can take items; this one is {goal}"));
            }
        }
        if self.rewards.items.len() > 16 {
            p("rewards.items".into(), "at most 16 different items".into());
        }
        for (k, n) in &self.rewards.items {
            if let Err(e) = check_key(k) {
                p(format!("rewards.items.{k}"), e);
            } else if *n == 0 || *n > MAX_COUNT {
                p(format!("rewards.items.{k}"), format!("1 to {MAX_COUNT}"));
            }
        }
        if self.rewards.data.len() > 16 {
            p("rewards.data".into(), "at most 16 values".into());
        }
        for (k, v) in &self.rewards.data {
            if let Err(e) = check_key(k).and_then(|_| check_value(v)) {
                p(format!("rewards.data.{k}"), e);
            }
        }
        if !(self.rewards.score.is_finite() && self.rewards.score.abs() <= 1e9) {
            p("rewards.score".into(), "a number of points".into());
        }
        out
    }

    /// The quest as numbered lines, to read it through without playing.
    pub fn outline(&self) -> String {
        let mut out = format!("{}\n", self.title);
        for (i, s) in self.steps.iter().enumerate() {
            let mut goal = format!("{} {}", s.goal.word(), s.target);
            if let Some(at) = s.at {
                goal = format!("reach [{}, {}, {}]", at[0], at[1], at[2]);
            }
            if s.need() > 1 {
                goal.push_str(&format!(" x{}", s.count));
            }
            if s.take {
                goal.push_str(", taken");
            }
            let id = if s.id.is_empty() { String::new() } else { format!(" [{}]", s.id) };
            out.push_str(&format!("  {}.{id} {} ({})\n", i + 1, s.line(), goal.trim()));
        }
        let mut r = Vec::new();
        r.extend(self.rewards.items.iter().map(|(k, n)| format!("{n} {k}")));
        r.extend(self.rewards.data.iter().map(|(k, v)| format!("{k} = {v}")));
        if self.rewards.score != 0.0 {
            r.push(format!("{} points", self.rewards.score));
        }
        if !r.is_empty() {
            out.push_str(&format!("  rewards: {}\n", r.join(", ")));
        }
        out
    }
}

pub fn parse(text: &str) -> Result<Quest, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

pub fn to_text(q: &Quest) -> Result<String, String> {
    toml::to_string(q).map_err(|e| e.to_string())
}

/// A starting point: fetch three herbs and bring them back.
pub fn example() -> Quest {
    Quest {
        title: "Herbs for the healer".into(),
        description: "The healer needs three herbs from the meadow.".into(),
        steps: vec![
            Step {
                id: "gather".into(),
                text: "Find 3 herbs".into(),
                goal: Goal::Collect,
                target: "herb".into(),
                count: 3,
                ..Default::default()
            },
            Step {
                id: "return".into(),
                text: "Bring the herbs to the healer".into(),
                goal: Goal::Flag,
                target: "herbs_given".into(),
                count: 1,
                ..Default::default()
            },
        ],
        rewards: Rewards {
            items: [("coin".to_string(), 10)].into(),
            data: BTreeMap::new(),
            score: 5.0,
        },
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct QuestInfo {
    pub name: String,
    pub title: String,
    pub description: String,
    pub steps: usize,
    /// The saved player data key that holds its state ("active" or
    /// "done"); a dialogue choice starts the quest with set = {<key>: "active"}.
    pub key: String,
    /// The key that is true once it is finished.
    pub done_key: String,
}

impl QuestInfo {
    fn of(name: &str, q: &Quest) -> Self {
        Self {
            name: name.into(),
            title: q.title.clone(),
            description: q.description.clone(),
            steps: q.steps.len(),
            key: key(name),
            done_key: key_done(name),
        }
    }
}

/// One thing a check found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct QuestProblem {
    /// Where, such as "steps[1].target".
    pub field: String,
    pub message: String,
}

/// What `quest_check` found.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct QuestCheck {
    /// No problems: it can be saved and played.
    pub ok: bool,
    /// What must be fixed.
    pub problems: Vec<QuestProblem>,
    /// Things that look wrong in this project but may be fine: a dialogue
    /// or entity that does not exist (yet), an item nothing gives.
    pub warnings: Vec<QuestProblem>,
    /// The steps as numbered lines with their goals, and the rewards.
    pub outline: String,
    /// The saved player data keys the quest uses, with what each means.
    pub keys: Vec<QuestProblem>,
}

fn name_ok(name: &str) -> ApiResult<()> {
    voxel_project::validate_name("quest", name).map_err(|e| ApiError::from(e).with_field("name"))?;
    if name.len() > MAX_NAME {
        return Err(ApiError::invalid(
            "name",
            format!("quest names are at most {MAX_NAME} characters (they are part of saved data keys)"),
        ));
    }
    Ok(())
}

impl Session {
    fn quest_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("quests"))
    }

    /// The project's quests, by name.
    pub fn quest_list(&self) -> ApiResult<Vec<QuestInfo>> {
        let mut all = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(self.quest_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".toml")) else {
                    continue;
                };
                if let Ok(q) = self.quest_get(name) {
                    all.insert(name.to_string(), QuestInfo::of(name, &q));
                }
            }
        }
        Ok(all.into_values().collect())
    }

    pub fn quest_get(&self, name: &str) -> ApiResult<Quest> {
        name_ok(name)?;
        let p = self.quest_dir()?.join(format!("{name}.toml"));
        match std::fs::read_to_string(&p) {
            Ok(t) => parse(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(_) => Err(ApiError::new(ErrorCode::NotFound, format!("no quest '{name}'")).with_hint("quest_list shows them")),
        }
    }

    /// Check and save a quest.
    pub fn quest_save(&self, name: &str, q: &Quest) -> ApiResult<QuestInfo> {
        self.writable_root()?;
        name_ok(name)?;
        if let Some((f, m)) = q.problems().into_iter().next() {
            return Err(ApiError::invalid(format!("quest.{f}"), m).with_hint("quest_check lists every problem at once"));
        }
        let dir = self.quest_dir()?;
        let p = dir.join(format!("{name}.toml"));
        if !p.exists() && self.quest_list()?.len() >= MAX_QUESTS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_QUESTS} quests"),
            ));
        }
        let text = to_text(q).map_err(ApiError::internal)?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(QuestInfo::of(name, q))
    }

    pub fn quest_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        name_ok(name)?;
        let p = self.quest_dir()?.join(format!("{name}.toml"));
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no quest '{name}'"))
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }

    /// Review a quest: its problems, and what looks wrong next to the
    /// rest of the project (dialogues and, when a world is open, its
    /// entities). `name` is what the quest is or will be saved as.
    pub fn quest_check(&self, name: &str, q: &Quest) -> ApiResult<QuestCheck> {
        name_ok(name)?;
        let problems: Vec<QuestProblem> = q
            .problems()
            .into_iter()
            .map(|(field, message)| QuestProblem { field, message })
            .collect();
        let mut warnings = Vec::new();
        let dialogues: Vec<String> = self.dialogue_list()?.into_iter().map(|d| d.name).collect();
        let entities = self.entity_list().ok();
        for (i, s) in q.steps.iter().enumerate() {
            let mut warn = |message: String| {
                warnings.push(QuestProblem {
                    field: format!("steps[{i}].target"),
                    message,
                })
            };
            if s.target.is_empty() {
                continue;
            }
            match s.goal {
                Goal::TalkTo if !dialogues.contains(&s.target) => warn(format!(
                    "the project has no dialogue '{}' (dialogues: {}); make it with dialogue_save",
                    s.target,
                    if dialogues.is_empty() {
                        "none".into()
                    } else {
                        dialogues.join(", ")
                    }
                )),
                Goal::Reach => {
                    if let Some(list) = &entities
                        && !list.iter().any(|e| e.name == s.target)
                    {
                        warn(format!(
                            "the open world has no entity named '{}'; place one (a trigger or anything else) or use `at`",
                            s.target
                        ));
                    }
                }
                Goal::Defeat => {
                    if let Some(list) = &entities
                        && !list.iter().any(|e| e.kind == s.target || e.name == s.target)
                    {
                        warn(format!(
                            "the open world has no entity of kind or name '{}' (fine if a spawner or script makes them)",
                            s.target
                        ));
                    }
                }
                Goal::Collect => {
                    if let Some(list) = &entities
                        && !list
                            .iter()
                            .any(|e| e.props.get("item").and_then(|v| v.as_str()) == Some(s.target.as_str()))
                    {
                        warn(format!(
                            "no entity in the open world gives the item '{}' (kit/pickup with props.item); fine if a script gives it with game.give",
                            s.target
                        ));
                    }
                }
                _ => {}
            }
        }
        let mut keys = vec![
            QuestProblem {
                field: key(name),
                message: "not set: never started; \"active\": being done; \"done\": finished. A dialogue choice starts the quest with set = {this key: \"active\"}; `if` with this key is true once it was started".into(),
            },
            QuestProblem {
                field: key_done(name),
                message: "true once the quest is finished (dialogue `if`)".into(),
            },
            QuestProblem {
                field: key_step(name),
                message: "while active: the step the player is at, counted from 1".into(),
            },
            QuestProblem {
                field: key_count(name),
                message: "while active: how far the current step is (items held, enemies beaten)".into(),
            },
        ];
        for s in q.steps.iter().filter(|s| !s.id.is_empty()) {
            keys.push(QuestProblem {
                field: key_at(name, &s.id),
                message: format!("true while step '{}' is the current one (dialogue `if`)", s.id),
            });
        }
        Ok(QuestCheck {
            ok: problems.is_empty(),
            problems,
            warnings,
            outline: q.outline(),
            keys,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionConfig;

    #[test]
    fn the_example_is_sound_and_survives_its_file() {
        let q = example();
        assert_eq!(q.problems(), Vec::new());
        let text = to_text(&q).unwrap();
        assert_eq!(parse(&text).unwrap(), q, "{text}");
        assert!(
            q.outline().contains("1. [gather] Find 3 herbs (collect herb x3)"),
            "{}",
            q.outline()
        );
        assert_eq!(key_at("herbs", "gather"), "quest_herbs_gather");
        // A file written by hand, with defaults left out.
        let q = parse(
            "title = \"Wolves\"\n[[steps]]\ngoal = \"defeat\"\ntarget = \"wolf\"\ncount = 3\n[[steps]]\ngoal = \"reach\"\nat = [1, 2, 3]\n[rewards]\nitems = { coin = 5 }\n",
        )
        .unwrap();
        assert_eq!(q.problems(), Vec::new());
        assert_eq!(q.steps[0].line(), "Defeat 3 wolf");
        assert_eq!((q.steps[0].need(), q.steps[1].need()), (3, 1));
        assert!(parse("title = \"x\"\n[[steps]]\ngoal = \"dance\"\n").is_err());
    }

    #[test]
    fn problems_name_the_field() {
        let step = |goal: Goal, target: &str| Step {
            goal,
            target: target.into(),
            count: 1,
            ..Default::default()
        };
        let mut q = Quest {
            title: " ".into(),
            ..Default::default()
        };
        let fields = |q: &Quest| -> Vec<String> { q.problems().into_iter().map(|p| p.0).collect() };
        assert_eq!(fields(&q), ["title", "steps"]);
        q.title = "T".into();
        q.steps = vec![
            Step {
                id: "Bad Id".into(),
                ..step(Goal::Collect, "")
            },
            Step {
                id: "count".into(),
                count: 3,
                ..step(Goal::TalkTo, "elder")
            },
            Step {
                at: Some([0.0; 3]),
                radius: Some(0.1),
                ..step(Goal::Reach, "well")
            },
            Step {
                take: true,
                radius: Some(3.0),
                count: 0,
                ..step(Goal::Defeat, "wolf")
            },
            Step {
                at: Some([0.0, f64::NAN, 0.0]),
                ..step(Goal::Flag, "{x}")
            },
        ];
        q.rewards.items.insert("coin".into(), 0);
        q.rewards.data.insert("list".into(), serde_json::json!([1]));
        q.rewards.score = f64::INFINITY;
        assert_eq!(
            fields(&q),
            [
                "steps[0].id",
                "steps[0].target",
                "steps[1].id",
                "steps[1].count",
                "steps[2].at",
                "steps[2].radius",
                "steps[3].radius",
                "steps[3].count",
                "steps[3].take",
                "steps[4].target",
                "steps[4].at",
                "steps[4].at",
                "rewards.items.coin",
                "rewards.data.list",
                "rewards.score",
            ]
        );
        let m = &q.problems()[1].1;
        assert!(m.contains("collect step needs a target"), "{m}");
    }

    #[test]
    fn quests_are_saved_listed_checked_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(SessionConfig {
            projects_root: Some(dir.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        assert!(s.quest_list().unwrap().is_empty());
        let mut q = example();
        let info = s.quest_save("herbs", &q).unwrap();
        assert_eq!(
            (info.key.as_str(), info.done_key.as_str(), info.steps),
            ("quest_herbs", "quest_herbs_done", 2)
        );
        assert_eq!(s.quest_get("herbs").unwrap(), q);
        assert_eq!(s.quest_list().unwrap().len(), 1);
        // Names are part of data keys.
        let e = s.quest_save(&"x".repeat(40), &q).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("name"));
        let e = s.quest_save("Bad Name", &q).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("name"));
        // A broken quest is refused with the field.
        q.steps[0].target.clear();
        let e = s.quest_save("herbs", &q).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("quest.steps[0].target"), "{e}");
        let c = s.quest_check("herbs", &q).unwrap();
        assert!(!c.ok && c.problems[0].field == "steps[0].target");
        // Warnings compare with the project: no dialogue 'healer' yet.
        q = example();
        q.steps[1] = Step {
            goal: Goal::TalkTo,
            target: "healer".into(),
            count: 1,
            ..Default::default()
        };
        let c = s.quest_check("herbs", &q).unwrap();
        assert!(c.ok, "{c:?}");
        assert!(
            c.warnings
                .iter()
                .any(|w| w.field == "steps[1].target" && w.message.contains("no dialogue 'healer'")),
            "{c:?}"
        );
        assert!(c.keys.iter().any(|k| k.field == "quest_herbs_gather"));
        s.dialogue_save("healer", &crate::session::dialogue::example()).unwrap();
        let c = s.quest_check("herbs", &q).unwrap();
        assert!(!c.warnings.iter().any(|w| w.message.contains("dialogue")), "{c:?}");
        s.quest_delete("herbs").unwrap();
        assert_eq!(s.quest_delete("herbs").unwrap_err().code, ErrorCode::NotFound);
        assert_eq!(s.quest_get("herbs").unwrap_err().code, ErrorCode::NotFound);
    }
}
