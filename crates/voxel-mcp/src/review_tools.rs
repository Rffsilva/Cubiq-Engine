//! Reviews over MCP: put sounds and animations up for people to judge,
//! and read what they said.

use std::time::Duration;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::reviews::{ReviewDesk, ReviewList, ReviewOpen, ReviewPage, ReviewRate, ReviewResult};

use crate::review_server::open_browser;
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Longest one call waits for answers: MCP clients give up after a minute.
const MAX_WAIT_S: f64 = 50.0;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReviewOpenArgs {
    #[serde(flatten)]
    pub review: ReviewOpen,
    /// Open the page in the browser of the computer the engine runs on.
    /// Only when the person sits there and expects it.
    #[serde(default)]
    pub open_browser: bool,
    /// Also give an address for a phone on the same Wi-Fi. Anyone on that
    /// network who has the address can answer.
    #[serde(default)]
    pub phone: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ReviewShowArgs {
    pub name: String,
    /// Default: the latest round.
    #[serde(default)]
    pub round: Option<u32>,
    /// Open the page in the browser of the computer the engine runs on.
    #[serde(default)]
    pub open_browser: bool,
    /// Also give an address for a phone on the same Wi-Fi.
    #[serde(default)]
    pub phone: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ReviewReadArgs {
    pub name: String,
    /// Default: the latest round.
    #[serde(default)]
    pub round: Option<u32>,
    /// Wait up to this many seconds (at most 50) for every item to be
    /// rated. Call again to keep waiting. Default 0: answer now.
    #[serde(default)]
    pub wait_s: f64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReviewShown {
    #[serde(flatten)]
    pub page: ReviewPage,
    /// Give this address to a person at the computer the engine runs on.
    /// It works while this engine runs; review_show gives a new one.
    pub url: String,
    /// The address for a phone on the same Wi-Fi.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_url: Option<String>,
    /// What to tell the person, and what to do next.
    pub next: String,
}

impl VoxelServer {
    async fn show_review(&self, desk: ReviewDesk, mut page: ReviewPage, open: bool, phone: bool) -> Result<ReviewShown, ToolError> {
        let (url, phone_url) = self.reviews().serve(desk, phone).await.map_err(ToolError)?;
        if open && let Err(e) = open_browser(&url) {
            page.notes
                .push(format!("could not open a browser here ({e}); give the person the address"));
        }
        let next = format!(
            "Give the person the address (or, if they are not at this computer, the file {}). Their answers save as they go: review_read {{\"name\": \"{}\", \"wait_s\": 50}} reads them.",
            page.page_file, page.name
        );
        Ok(ReviewShown {
            page,
            url,
            phone_url,
            next,
        })
    }
}

#[tool_router(router = review_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Put sounds and animations up for people to judge. The engine makes one page where they play each item (animations turn in 3D, in slow motion if wanted), rate it good, okay or bad, pick tags and write a note; review_read gives you the answers. You cannot hear or feel a thing the way a player does, so do this before calling a set of sounds or moves finished. Every item says what it is `meant` to be. Show one thing, 2 to 4 versions to choose between, or a copy next to its `original`. Same name again = next round, with the last answers shown. Fix what your own checks find first (sound_listen, rig_preview). Example: {\"name\": \"combat\", \"items\": [{\"meant\": \"sword hitting a wooden shield\", \"show\": [{\"sound\": \"clang\"}]}, {\"meant\": \"heavy front kick\", \"show\": [{\"rig\": \"player\", \"clip\": \"kick\", \"sound\": \"thud\", \"sound_at_s\": 0.4}]}, {\"id\": \"jump\", \"meant\": \"small hop\", \"show\": [{\"sound\": \"jump_a\"}, {\"sound\": \"jump_b\"}]}]}."
    )]
    async fn review_open(&self, ct: CancellationToken, Parameters(a): Parameters<ReviewOpenArgs>) -> Result<Json<ReviewShown>, ToolError> {
        let Json((desk, page)) = self
            .run(ct, Duration::from_secs(120), move |s, _, _| {
                let page = s.review_open(&a.review)?;
                Ok((s.review_desk(&page.name, Some(page.round))?.0, page))
            })
            .await?;
        self.show_review(desk, page, a.open_browser, a.phone).await.map(Json)
    }

    #[tool(
        description = "Serve the page of an earlier review again (its address changes when the engine restarts), open it in the browser, or get its address for a phone. Example: {\"name\": \"combat\", \"phone\": true}.",
        annotations(idempotent_hint = true)
    )]
    async fn review_show(&self, ct: CancellationToken, Parameters(a): Parameters<ReviewShowArgs>) -> Result<Json<ReviewShown>, ToolError> {
        let Json((desk, page)) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.review_desk(&a.name, a.round))
            .await?;
        self.show_review(desk, page, a.open_browser, a.phone).await.map(Json)
    }

    #[tool(
        description = "What people said about a review: a summary, then every item, bad first, with rating, tags, note and picked version, what each problem tag usually means and how to fix it (`do_next`), what they said in the round before, and where the engine's own ears were wrong (`ears_wrong`: trust the person). The note outranks the tags. `wait_s` waits for the person to finish. Fix the bad and okay ones, then review_open the same name with the same ids for the next round. Example: {\"name\": \"combat\", \"wait_s\": 50}.",
        annotations(read_only_hint = true)
    )]
    async fn review_read(&self, ct: CancellationToken, Parameters(a): Parameters<ReviewReadArgs>) -> Result<Json<ReviewResult>, ToolError> {
        let until = tokio::time::Instant::now() + Duration::from_secs_f64(if a.wait_s > 0.0 { a.wait_s.min(MAX_WAIT_S) } else { 0.0 });
        let (name, round) = (a.name.clone(), a.round);
        if a.wait_s > 0.0 {
            let (name, round) = (name.clone(), round);
            let desk = self.session_call(move |s| s.review_find(&name, round)).await.map_err(ToolError)?;
            // The session stays free for other calls while this one waits.
            while tokio::time::Instant::now() < until && !ct.is_cancelled() {
                let (rated, all) = desk.progress().map_err(ToolError)?;
                if rated == all {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        self.run(ct, Duration::from_secs(60), move |s, _, _| s.review_read(&name, round))
            .await
    }

    #[tool(
        description = "Record what a person told you in words, or the text they pasted from the page's \"Copy my answers\" button. Record only what a person really said, never your own guess. Example: {\"name\": \"combat\", \"answers\": [{\"item\": \"clang\", \"rating\": \"bad\", \"tags\": [\"sounds synthetic\"], \"note\": \"like a crystal glass\"}]} or {\"name\": \"combat\", \"pasted\": \"{...}\"}.",
        annotations(idempotent_hint = true)
    )]
    async fn review_rate(&self, ct: CancellationToken, Parameters(a): Parameters<ReviewRate>) -> Result<Json<ReviewResult>, ToolError> {
        self.run(ct, Duration::from_secs(60), move |s, _, _| s.review_rate(&a)).await
    }

    #[tool(
        description = "Every review of the project, and the taste of the people here over all rounds, per kind of item: how often they said good, okay or bad, the problems and praise they pick most, and their notes. Read it before you make new sounds or animations, so you do not repeat what they already turned down.",
        annotations(read_only_hint = true)
    )]
    async fn review_list(&self, ct: CancellationToken) -> Result<Json<ReviewList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| s.review_list()).await
    }
}
