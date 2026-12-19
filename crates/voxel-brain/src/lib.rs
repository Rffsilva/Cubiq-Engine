//! The live brain behind `game.ask`: Claude through the official
//! Anthropic SDK, on the game server.
//!
//! The simulation never waits for it: [`ClaudeBrain::send`] starts a
//! request on the brain's own runtime and returns; answers are picked up
//! on later ticks with [`ClaudeBrain::take`]. The budget (calls a minute,
//! per player, per game) is enforced by the script runtime before a
//! question gets here, so this only talks to the API.
//!
//! The key is the server's `ANTHROPIC_API_KEY` (or an `ant auth login`
//! profile); players never see it.

use std::sync::{Arc, Mutex};

use anthropic::types::beta::messages::{
    BetaContentBlock, BetaEffortLevel, BetaFallbacksParam, BetaMessage, BetaMessageParam, BetaOutputConfig, BetaStopReason,
    MessageCreateParams,
};
use voxel_script::brain::{AskReply, AskRequest, Brain};

/// Server-side fallback when the requested model declines: the API
/// retries on a suitable model by itself.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Claude as a [`Brain`].
pub struct ClaudeBrain {
    client: Client,
    rt: tokio::runtime::Runtime,
    ready: Arc<Mutex<Vec<AskReply>>>,
}

/// The API client from the environment (`ANTHROPIC_API_KEY` or a
/// signed-in `ant auth login` profile).
pub fn client_from_env() -> Result<Client, String> {
    Client::from_env().map_err(|e| e.to_string())
}

pub use anthropic::Client;

impl ClaudeBrain {
    /// From the environment (`ANTHROPIC_API_KEY` or a signed-in profile).
    pub fn from_env() -> Result<Self, String> {
        let client = Client::from_env().map_err(|e| format!("no Anthropic credentials: {e}"))?;
        Self::with_client(client)
    }

    pub fn with_client(client: Client) -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("npc-brain")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            client,
            rt,
            ready: Arc::default(),
        })
    }
}

impl Brain for ClaudeBrain {
    fn send(&self, req: AskRequest) {
        let client = self.client.clone();
        let ready = self.ready.clone();
        self.rt.spawn(async move {
            let r = ask(&client, &req).await;
            ready.lock().unwrap_or_else(|e| e.into_inner()).push(r);
        });
    }

    fn take(&self) -> Vec<AskReply> {
        std::mem::take(&mut *self.ready.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// The request for one question.
pub fn params(req: &AskRequest) -> MessageCreateParams {
    let mut messages: Vec<BetaMessageParam> = Vec::new();
    for (q, a) in &req.history {
        messages.push(BetaMessageParam::user(q.as_str()));
        messages.push(BetaMessageParam::assistant(a.as_str()));
    }
    messages.push(BetaMessageParam::user(req.text.as_str()));
    let effort = match req.effort.as_str() {
        "high" => BetaEffortLevel::High,
        "medium" => BetaEffortLevel::Medium,
        _ => BetaEffortLevel::Low,
    };
    MessageCreateParams::new(req.model.as_str(), messages, req.max_output_tokens as i64)
        .system(req.system.as_str())
        .output_config(BetaOutputConfig::new().effort(effort))
        .add_beta(FALLBACK_BETA)
        .fallbacks(BetaFallbacksParam::Default)
}

/// The spoken reply in a message: text after the last fallback block
/// (text before it came from a model that declined).
pub fn reply_text(m: &BetaMessage) -> String {
    let start = m
        .content
        .iter()
        .rposition(|b| matches!(b, BetaContentBlock::Fallback(_)))
        .map_or(0, |i| i + 1);
    let mut out = String::new();
    for b in &m.content[start..] {
        if let BetaContentBlock::Text(t) = b {
            out.push_str(&t.text);
        }
    }
    out.trim().to_string()
}

/// Ask once and wait for the answer (game servers go through
/// [`ClaudeBrain`]; tools that test a persona call this directly).
pub async fn ask(client: &Client, req: &AskRequest) -> AskReply {
    let mut r = AskReply {
        id: req.id,
        ..AskReply::default()
    };
    match client.beta().messages().create(params(req)).await {
        Ok(m) => {
            r.input_tokens = m.usage.input_tokens.max(0) as u64;
            r.output_tokens = m.usage.output_tokens.max(0) as u64;
            match m.stop_reason {
                Some(BetaStopReason::Refusal) => r.error = Some("the model declined to answer".into()),
                _ => {
                    let t = reply_text(&m);
                    if t.is_empty() {
                        r.error = Some("empty reply".into());
                    } else {
                        r.text = Some(t);
                    }
                }
            }
        }
        Err(e) => {
            log::warn!("npc brain: {e}");
            r.error = Some(format!("API error: {e}"));
        }
    }
    r
}
