//! Dialogue over MCP: save, read, list, delete, and a check that lists
//! what is wrong and writes every path out as text, so a conversation can
//! be reviewed without playing it.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::session::dialogue::{Dialogue, DialogueInfo};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct DialogueList {
    pub dialogues: Vec<DialogueInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DialogueName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DialogueFile {
    pub name: String,
    pub dialogue: Dialogue,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DialogueSave {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    pub dialogue: Dialogue,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DialogueDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DialogueCheckArgs {
    /// A saved dialogue's name...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a dialogue to check without saving.
    #[serde(default)]
    pub dialogue: Option<Dialogue>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DialogueProblem {
    /// Where, such as "nodes[2].choices[0].goto".
    pub field: String,
    pub message: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DialogueCheck {
    /// No problems: it can be saved and played.
    pub ok: bool,
    pub problems: Vec<DialogueProblem>,
    /// Every path from the start, indented: "[node] Speaker: text", then
    /// each numbered answer with its condition (if), what it saves (set)
    /// and where it leads. A node is written out once.
    pub tree: String,
    pub nodes: usize,
    /// Nodes where the conversation can end.
    pub endings: Vec<String>,
    /// Saved player data keys and item names it reads or sets.
    pub data: Vec<String>,
}

fn check(d: &Dialogue) -> DialogueCheck {
    let problems: Vec<DialogueProblem> = d
        .problems()
        .into_iter()
        .map(|(field, message)| DialogueProblem { field, message })
        .collect();
    DialogueCheck {
        ok: problems.is_empty(),
        problems,
        tree: d.tree(),
        nodes: d.nodes.len(),
        endings: d
            .nodes
            .iter()
            .filter(|n| n.choices.is_empty() || n.choices.iter().any(|c| c.goto == "end"))
            .map(|n| n.id.clone())
            .collect(),
        data: d.data_keys(),
    }
}

#[tool_router(router = dialogue_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The project's dialogues (conversations with choices): name, description, node count, the opening node, who speaks, and the saved player data they read or set.",
        annotations(read_only_hint = true)
    )]
    async fn dialogue_list(&self, ct: CancellationToken) -> Result<Json<DialogueList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(DialogueList {
                dialogues: s.dialogue_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "One saved dialogue (its nodes, lines and choices), to read or change.",
        annotations(read_only_hint = true)
    )]
    async fn dialogue_get(&self, ct: CancellationToken, Parameters(a): Parameters<DialogueName>) -> Result<Json<DialogueFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(DialogueFile {
                dialogue: s.dialogue_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a dialogue: a conversation as nodes (what someone says) joined by choices (what the player answers). start: the opening node's id (default: the first node). starts: other nodes that scripts open it at (game.talk(player, name, node)), such as [\"again\"]. Nodes: {id (a-z, 0-9, '-', '_'), speaker, text, choices}. text may show the player's saved data or item counts with {key}, and {name} for the player's name. Choices (at most 9): {text, goto (a node id, or \"end\" to finish; default \"end\"), if (offered only while that saved value is set and not false/0/\"\", or the player holds that item; \"!key\" for the opposite), set ({key: value} saved to the player when picked; numbers, text or true/false)}. A node without choices shows one \"Continue\" that ends the conversation. Refused when a goto points nowhere, a node cannot be reached or a text is empty (dialogue_check lists everything at once). Example: {\"name\":\"guard\",\"dialogue\":{\"start\":\"halt\",\"nodes\":[{\"id\":\"halt\",\"speaker\":\"Guard\",\"text\":\"Halt, {name}! The gate is closed.\",\"choices\":[{\"text\":\"I have a pass.\",\"goto\":\"pass\",\"if\":\"pass\"},{\"text\":\"Who are you?\",\"goto\":\"who\",\"if\":\"!met_guard\",\"set\":{\"met_guard\":true}},{\"text\":\"Never mind.\"}]},{\"id\":\"who\",\"speaker\":\"Guard\",\"text\":\"I guard this gate. Find a pass.\",\"choices\":[{\"text\":\"Back\",\"goto\":\"halt\"}]},{\"id\":\"pass\",\"speaker\":\"Guard\",\"text\":\"Go on through.\",\"choices\":[{\"text\":\"Thanks.\",\"set\":{\"gate_open\":true}}]}]}}. Scripts: game.talk(player, \"guard\") starts it; the \"choice\" (player, dialogue, node, index) and \"talk_end\" (player, dialogue) events report what happened; game.data / game.give read and change what `if` and {key} see. Try it with play_start, then play_step with a bot's `choose`.",
        annotations(idempotent_hint = true)
    )]
    async fn dialogue_save(&self, ct: CancellationToken, Parameters(a): Parameters<DialogueSave>) -> Result<Json<DialogueInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.dialogue_save(&a.name, &a.dialogue))
            .await
    }

    #[tool(
        description = "Delete a saved dialogue (characters using it stop talking).",
        annotations(destructive_hint = true)
    )]
    async fn dialogue_delete(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<DialogueName>,
    ) -> Result<Json<DialogueDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.dialogue_delete(&a.name)?;
            Ok(DialogueDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Review a dialogue without playing it: every problem (a goto to a node that does not exist, nodes that can never be reached, empty text, bad ids) and a text tree of every path from the start, with each answer's condition, what it saves and where it leads. Read the tree to check the conversation makes sense and every branch ends. Give a saved name, or a dialogue object to check before saving.",
        annotations(read_only_hint = true)
    )]
    async fn dialogue_check(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<DialogueCheckArgs>,
    ) -> Result<Json<DialogueCheck>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let d = match (a.name, a.dialogue) {
                (Some(n), None) => s.dialogue_get(&n)?,
                (None, Some(d)) => d,
                _ => return Err(ApiError::invalid("name", "give name or dialogue, not both")),
            };
            Ok(check(&d))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_lists_problems_and_paths() {
        let mut d = voxel_api::session::dialogue::example();
        let c = check(&d);
        assert!(c.ok && c.problems.is_empty());
        assert_eq!(c.endings, ["hello", "directions"]);
        assert_eq!(c.data, ["met_guide"]);
        assert!(c.tree.starts_with("[hello] Guide: Hello, {name}!"), "{}", c.tree);
        d.nodes[0].choices[2].goto = "nowhere".into();
        let c = check(&d);
        assert!(!c.ok);
        assert_eq!(c.problems[0].field, "nodes[0].choices[2].goto");
        assert!(c.tree.contains("(missing node 'nowhere')"), "{}", c.tree);
    }
}
