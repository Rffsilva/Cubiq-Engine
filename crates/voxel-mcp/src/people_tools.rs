//! Dressed people for a game, over MCP: data that a rig's `smooth` names,
//! drawn as one smooth figure.
//!
//! - `person_save`, `person_file`: write one, read them back.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::people::Person;

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonSaveArgs {
    /// Name of the person (a-z, 0-9, '-', '_').
    pub name: String,
    pub person: Person,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonSaved {
    /// Relative to the project.
    pub file: String,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonFileArgs {
    /// Left out: only the names.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonFile {
    /// Every dressed person of the project.
    pub names: Vec<String>,
    pub person: Option<Person>,
}

#[tool_router(router = people_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Save a dressed person for a game: assets/people/<name>.json with body (words as after `person` in Clay, see model_language {\"example\": \"person\"}), skin, eyes, hair and clothes from the skin outward. A rig whose `smooth` is this name (rig_save) is drawn as this person, moved by the same clips, instead of its voxel parts. Replaces a person of the same name. Example: {\"name\": \"ronin\", \"person\": {\"body\": \"man athletic height=1.75\", \"hair\": \"topknot\", \"wear\": [{\"kind\": \"trousers\", \"colour\": \"#14141a\"}, {\"kind\": \"top\", \"colour\": \"#14141a\", \"neck\": \"crossed\"}]}}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn person_save(&self, ct: CancellationToken, Parameters(a): Parameters<PersonSaveArgs>) -> Result<Json<PersonSaved>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(PersonSaved {
                file: s.person_save(&a.name, &a.person)?,
                next: format!("put \"smooth\": \"{}\" in a rig with rig_save to see them in the game", a.name),
            })
        })
        .await
    }

    #[tool(
        description = "The project's dressed people (made with person_save): their names, and one of them in full to change and save again.",
        annotations(read_only_hint = true)
    )]
    async fn person_file(&self, ct: CancellationToken, Parameters(a): Parameters<PersonFileArgs>) -> Result<Json<PersonFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(PersonFile {
                names: s.person_list()?,
                person: a.name.map(|n| s.person_get(&n)).transpose()?.map(|p| (*p).clone()),
            })
        })
        .await
    }
}
