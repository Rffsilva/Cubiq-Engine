//! Characters that answer in their own words: write `npc_ai.toml`
//! (personas and the budget) and try a persona before players do.
//!
//! Play sessions, game_check and playtests never call the model: there
//! `game.ask` answers with rules and fallback lines, so tests stay free
//! and repeatable. `npc_ai_test` with `live: true` is the one place an
//! agent spends a real call, to hear a persona's voice.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, ErrorCode};
use voxel_script::brain::{AskReply, AskRequest, FILE, NpcAi, Provider};

use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NpcAiGetArgs {}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NpcAiGot {
    pub exists: bool,
    /// The saved settings, or an example to start from.
    pub npc_ai: NpcAi,
    /// The most a game session can spend, as calls and output tokens.
    pub budget: String,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NpcAiSaveArgs {
    pub npc_ai: NpcAi,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NpcAiSaved {
    pub path: String,
    pub personas: Vec<String>,
    pub budget: String,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NpcAiTestArgs {
    pub persona: String,
    /// What a player says.
    pub text: String,
    /// Earlier exchanges: [player line, character line] pairs.
    #[serde(default)]
    pub history: Vec<(String, String)>,
    /// Call the model for real (costs one call; needs provider "claude"
    /// and Anthropic credentials where the MCP server runs). Off: show
    /// what a game without a live model answers, and the prompt it would send.
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NpcAiTested {
    pub reply: String,
    /// "rules", "ai" or "fallback".
    pub source: String,
    pub reason: String,
    /// The system prompt the model gets for this persona.
    pub system: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

fn budget_line(ai: &NpcAi) -> String {
    format!(
        "{}: at most {} model calls a game, {} a minute ({} per player), each up to {} output tokens ({})",
        match ai.provider {
            Provider::Rules => "provider rules (no model calls)",
            Provider::Claude => "provider claude",
        },
        ai.max_calls,
        ai.calls_per_minute,
        ai.calls_per_player_per_minute,
        ai.max_output_tokens,
        ai.model
    )
}

fn load(root: &std::path::Path) -> Result<Option<NpcAi>, ToolError> {
    NpcAi::load(root).map_err(|e| ToolError(ApiError::invalid("npc_ai", e)))
}

#[tool_router(router = npc_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The game's talking-character settings (npc_ai.toml): personas (who they are, what they know, rule replies, fallback lines, memory) and the budget for model calls. Without a file: an example to start from.",
        annotations(read_only_hint = true)
    )]
    async fn npc_ai_get(&self, Parameters(_): Parameters<NpcAiGetArgs>) -> Result<Json<NpcAiGot>, ToolError> {
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let got = load(&root)?;
        let exists = got.is_some();
        let ai = got.unwrap_or_else(NpcAi::example);
        Ok(Json(NpcAiGot {
            budget: budget_line(&ai),
            exists,
            next: if exists {
                "npc_ai_test a persona; scripts ask with game.ask(persona, player, text, fn(reply, info))".into()
            } else {
                "change the example to your characters and npc_ai_save it".into()
            },
            npc_ai: ai,
        }))
    }

    #[tool(
        description = "Save npc_ai.toml (replaces it). Checked first; errors name the field. provider \"rules\" uses rule replies and fallback lines only (free); \"claude\" asks Claude on the game server within the budget (calls a minute, per player, per game), using the server's ANTHROPIC_API_KEY, and falls back to the lines when over budget or offline. Tests and bots never call the model. Example: npc_ai_get's example."
    )]
    async fn npc_ai_save(&self, Parameters(a): Parameters<NpcAiSaveArgs>) -> Result<Json<NpcAiSaved>, ToolError> {
        a.npc_ai
            .validate()
            .map_err(|(f, m)| ToolError(ApiError::invalid(format!("npc_ai.{f}"), m)))?;
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let path = root.join(FILE);
        std::fs::write(
            &path,
            format!(
                "# Talking characters for game.ask: personas and the budget for model calls.\n\n{}",
                a.npc_ai.to_toml()
            ),
        )
        .map_err(|e| ToolError(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))))?;
        Ok(Json(NpcAiSaved {
            path: FILE.into(),
            personas: a.npc_ai.persona.keys().cloned().collect(),
            budget: budget_line(&a.npc_ai),
            next: "npc_ai_test {\"persona\": ..., \"text\": ...}; then a script: game.on(\"chat\", ...) + game.ask".into(),
        }))
    }

    #[tool(
        description = "Hear a persona answer a line before players do: a rule reply, else (live: false) the fallback line a game without the model gives, with the system prompt the model would get; live: true calls the model once for real (provider claude and credentials needed; costs one call) and returns its reply and tokens. Example: {\"persona\": \"baker\", \"text\": \"where are the coins?\", \"live\": true}."
    )]
    async fn npc_ai_test(&self, Parameters(a): Parameters<NpcAiTestArgs>) -> Result<Json<NpcAiTested>, ToolError> {
        let root = self.session_call(|s| s.project_root()).await.map_err(ToolError)?;
        let ai = load(&root)?.ok_or_else(|| {
            ToolError(
                ApiError::new(ErrorCode::NotFound, "this project has no npc_ai.toml")
                    .with_hint("npc_ai_get shows an example; npc_ai_save writes it"),
            )
        })?;
        let p = ai.persona.get(&a.persona).ok_or_else(|| {
            ToolError(ApiError::invalid(
                "persona",
                format!(
                    "no persona '{}'; personas: {}",
                    a.persona,
                    ai.persona.keys().cloned().collect::<Vec<_>>().join(", ")
                ),
            ))
        })?;
        let system = ai.system(p);
        let text: String = a.text.chars().take(ai.max_input_chars as usize).collect();
        let done = |reply: String, source: &str, reason: String, r: Option<&AskReply>| NpcAiTested {
            reply,
            source: source.into(),
            reason,
            system: system.clone(),
            input_tokens: r.map_or(0, |r| r.input_tokens),
            output_tokens: r.map_or(0, |r| r.output_tokens),
        };
        let fallback = || p.fallback.first().cloned().unwrap_or_else(|| "...".into());
        if let Some(r) = p.rule_reply(&text) {
            return Ok(Json(done(r.into(), "rules", "a rule matched".into(), None)));
        }
        if !a.live {
            return Ok(Json(done(
                fallback(),
                "fallback",
                "live: false (games without a live model answer like this)".into(),
                None,
            )));
        }
        if ai.provider != Provider::Claude {
            return Err(ToolError(
                ApiError::invalid("live", "the provider is \"rules\"")
                    .with_hint("set provider = \"claude\" with npc_ai_save to use the model"),
            ));
        }
        let client = voxel_brain::client_from_env().map_err(|e| {
            ToolError(
                ApiError::new(ErrorCode::FailedPrecondition, format!("no Anthropic credentials here: {e}"))
                    .with_hint("set ANTHROPIC_API_KEY (or run `ant auth login`) where the MCP server runs"),
            )
        })?;
        let req = AskRequest {
            id: 1,
            model: ai.model.clone(),
            effort: ai.effort.clone(),
            max_output_tokens: ai.max_output_tokens,
            system: system.clone(),
            history: a.history.clone(),
            text,
        };
        let r = voxel_brain::ask(&client, &req).await;
        Ok(Json(match &r.text {
            Some(t) => done(t.chars().take(ai.max_reply_chars as usize).collect(), "ai", String::new(), Some(&r)),
            None => done(fallback(), "fallback", r.error.clone().unwrap_or_default(), Some(&r)),
        }))
    }
}
