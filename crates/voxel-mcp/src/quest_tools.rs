//! Quests over MCP: save, read, list, delete, and a check that lists what
//! is wrong (with the field), what looks wrong next to the rest of the
//! project, and the saved player data keys dialogues can use.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::session::quests::{Quest, QuestCheck, QuestInfo};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct QuestList {
    pub quests: Vec<QuestInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuestName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct QuestFile {
    pub name: String,
    pub quest: Quest,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuestSave {
    /// a-z, 0-9, '-', '_', at most 32 characters. Prefer '_' over '-':
    /// the name is part of saved data keys (quest_<name>).
    pub name: String,
    pub quest: Quest,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct QuestDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuestCheckArgs {
    /// A saved quest's name, or the name `quest` will be saved under.
    pub name: String,
    /// A quest to check without saving; left out: the saved one.
    #[serde(default)]
    pub quest: Option<Quest>,
}

#[tool_router(router = quest_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The project's quests: name, title, description, step count, and the saved player data keys that hold each quest's state (key: \"active\" or \"done\"; done_key: true when finished).",
        annotations(read_only_hint = true)
    )]
    async fn quest_list(&self, ct: CancellationToken) -> Result<Json<QuestList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(QuestList { quests: s.quest_list()? }))
            .await
    }

    #[tool(
        description = "One saved quest (assets/quests/<name>.toml), to read or change.",
        annotations(read_only_hint = true)
    )]
    async fn quest_get(&self, ct: CancellationToken, Parameters(a): Parameters<QuestName>) -> Result<Json<QuestFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(QuestFile {
                quest: s.quest_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a quest (assets/quests/<name>.toml): a task for players with steps done in order and rewards. quest: {title, description, steps, rewards}. Each step: {goal, target, text (the line in the quest log; made from the goal when left out), id (optional name of the step)} with one goal: \"talk_to\" (target: a dialogue's name; done when the player has had that conversation), \"collect\" (target: an item's name, count: how many to hold; take: true takes them when the step is done), \"reach\" (target: the name of an entity or trigger to come near, or at: [x, y, z]; radius: metres, default 3), \"defeat\" (target: the kind or name of entities to beat, count: how many), \"flag\" (target: a saved player data key; done once it is set by a script or a dialogue choice, or when a script calls game.quest_progress). rewards: {items: {name: count}, data: {key: value}, score: points}. The game runs quests by itself (kit/quests loads when a project has quest files); progress is saved player data, so it survives leaving and server restarts. Start a quest from a dialogue choice with set = {\"quest_<name>\": \"active\"} or from a script with game.quest_start(player, name). Dialogue `if` keys: \"!quest_<name>\" (not started yet), \"quest_<name>_<step id>\" (that step is the current one), \"quest_<name>_done\" (finished). Players see their quests on the inventory screen (I); bots in play_state under `quests`. Refused with the field at fault when something is wrong (quest_check lists everything at once). Example: {\"name\":\"herbs\",\"quest\":{\"title\":\"Herbs for the healer\",\"description\":\"The healer needs three herbs.\",\"steps\":[{\"id\":\"gather\",\"text\":\"Find 3 herbs\",\"goal\":\"collect\",\"target\":\"herb\",\"count\":3},{\"id\":\"return\",\"text\":\"Bring the herbs to the healer\",\"goal\":\"flag\",\"target\":\"herbs_given\"}],\"rewards\":{\"items\":{\"coin\":10},\"score\":5}}}; the healer's dialogue then has the choices {\"text\":\"Can I help?\",\"if\":\"!quest_herbs\",\"set\":{\"quest_herbs\":\"active\"}} and {\"text\":\"Here are your herbs.\",\"if\":\"quest_herbs_return\",\"set\":{\"herbs_given\":true}}. Herbs are entities with script kit/pickup and props {\"item\":\"herb\"}; someone to talk to is an entity with script kit/talker and props {\"dialogue\":\"healer\"}.",
        annotations(idempotent_hint = true)
    )]
    async fn quest_save(&self, ct: CancellationToken, Parameters(a): Parameters<QuestSave>) -> Result<Json<QuestInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.quest_save(&a.name, &a.quest)).await
    }

    #[tool(
        description = "Delete a saved quest. Players who started it keep its saved values, but it no longer shows or moves on.",
        annotations(destructive_hint = true)
    )]
    async fn quest_delete(&self, ct: CancellationToken, Parameters(a): Parameters<QuestName>) -> Result<Json<QuestDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.quest_delete(&a.name)?;
            Ok(QuestDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Review a quest without playing it. problems: everything that must be fixed, each with its field (\"steps[1].target\"). warnings: things that look wrong next to the project but may be fine: a talk_to dialogue that does not exist, a reach or defeat target no entity of the open world has, an item no pickup gives. outline: the steps as numbered lines with goals and the rewards. keys: every saved player data key the quest uses and what it means, for dialogue `set` and `if`. Give the name of a saved quest, or name and a quest object to check before saving.",
        annotations(read_only_hint = true)
    )]
    async fn quest_check(&self, ct: CancellationToken, Parameters(a): Parameters<QuestCheckArgs>) -> Result<Json<QuestCheck>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let q = match a.quest {
                Some(q) => q,
                None => s.quest_get(&a.name).map_err(|e: ApiError| {
                    e.with_hint("give `quest` to check one that is not saved yet; quest_list shows the saved ones")
                })?,
            };
            s.quest_check(&a.name, &q)
        })
        .await
    }
}
