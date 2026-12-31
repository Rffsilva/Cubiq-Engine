//! MCP server for Cubiq, the voxel engine.
//!
//! A thin adapter: each tool checks nothing itself and calls one command of
//! the [`voxel_api`] session, which validates, journals and applies it.
//! Tool input and output schemas come from the same Rust types the session
//! uses. Commands run on the session thread, off the protocol's async
//! runtime; each has a time limit and stops early when the client cancels.

pub mod agentbench;
mod agentbench_tools;
mod argcheck;
mod assetgen_tools;
pub mod calllog;
mod clay_tools;
pub mod client;
mod combat_tools;
mod contraption;
mod cutscene_tools;
mod describe_tools;
mod design_tools;
mod dialogue_tools;
mod dist_tools;
mod entity_tools;
mod film_tools;
mod flare_compare_tools;
mod flare_tools;
mod fx_tools;
mod gamecheck;
mod gamecheck_tools;
mod glass_tools;
mod graph_tools;
pub mod gym;
mod gym_tools;
mod hum_tools;
pub mod image;
mod import_tools;
mod job_tools;
mod kit_tools;
mod library_tools;
mod load_tools;
mod look_tools;
mod motion_tools;
mod nav_tools;
mod npc_tools;
mod onboard_tools;
mod people_tools;
mod perf_tools;
mod physics_tools;
mod pin_tools;
mod places_tools;
pub mod play;
mod play_tools;
mod playtest_tools;
mod prefab_tools;
mod press_tools;
mod quest_tools;
mod record_tools;
mod render_tools;
mod report_tools;
mod review_server;
mod review_tools;
mod rig_tools;
mod scene_tools;
mod screen_tools;
mod script_tools;
mod sound_tools;
mod soundcheck_tools;
mod spline_tools;
mod team_tools;
mod telemetry_tools;
mod test_tools;
mod texture_tools;
mod timetravel_tools;
mod tools;
mod voxels_tools;
mod water_tools;
mod workshop_tools;
mod world_tools;
mod worldsave_tools;

pub mod contract;

pub use gamecheck_tools::{CheckRow, GameCheckAll};
pub use onboard_tools::STARTER_SETS;
pub use review_server::open_browser;
pub use tools::{ServerOptions, VoxelServer};

use rmcp::ServiceExt;

/// `game_check_all` on one project without an MCP client (the `voxel
/// check` command and the nightly bot farm): every world played to the
/// end by bots with its saved check settings, and every saved play test.
pub async fn check_project(
    projects_root: std::path::PathBuf,
    project: String,
    players: Option<usize>,
    time_limit_s: Option<f64>,
    max_minutes: Option<f64>,
) -> Result<GameCheckAll, String> {
    let (server, thread) = VoxelServer::new(ServerOptions {
        projects_root: Some(projects_root),
        ..Default::default()
    });
    let r = server.check_all_direct(project, players, time_limit_s, max_minutes).await;
    drop(server);
    drop(thread);
    r.map_err(|e| match e.hint {
        Some(h) => format!("{} ({h})", e.message),
        None => e.message,
    })
}

/// A review page being served by this process (`cubiq review`).
pub struct ServedReview {
    pub name: String,
    pub round: u32,
    pub rated: usize,
    pub items: usize,
    pub url: String,
    pub phone_url: Option<String>,
}

/// Serve a project's review page (the newest one without a `name`) for as
/// long as the runtime lives. Works beside an open editor or agent.
pub async fn serve_review(project: &std::path::Path, name: Option<&str>, round: Option<u32>, phone: bool) -> Result<ServedReview, String> {
    let words = |e: voxel_api::ApiError| match e.hint {
        Some(h) => format!("{} ({h})", e.message),
        None => e.message,
    };
    let desk = voxel_api::session::reviews::ReviewDesk::open(project, name, round).map_err(words)?;
    let (rated, items) = desk.progress().map_err(words)?;
    let (name, round) = (desk.name.clone(), desk.round);
    let (url, phone_url) = review_server::ReviewServer::default().serve(desk, phone).await.map_err(words)?;
    Ok(ServedReview {
        name,
        round,
        rated,
        items,
        url,
        phone_url,
    })
}

/// One MCP request from the shell (`cubiq tool`): starts a server in this
/// process, says hello the way an MCP client does, sends `method` with
/// `params` (`tools/call` with a tool's name and arguments, `tools/list`,
/// `resources/read`...) and returns the JSON-RPC result. A JSON-RPC
/// error comes back as `Err` with its message. No client and no session
/// restart are needed, so an agent whose MCP tools are not connected
/// (yet) can still use every tool.
pub async fn request(opts: ServerOptions, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    let mut c = client::InProcess::start(opts).await?;
    c.request(method, params).await
}

/// Serve MCP over stdin and stdout until the client disconnects.
/// Nothing else may write to stdout: logs go to stderr.
pub async fn serve_stdio(opts: ServerOptions) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (server, thread) = VoxelServer::new(opts);
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    drop(thread);
    Ok(())
}

/// Serve MCP over Streamable HTTP at `http://<addr>/mcp` until `stop` is
/// cancelled. Only loopback hosts are accepted (rmcp's default Host check
/// against DNS rebinding). Returns the bound address once listening, which
/// matters when `addr` asks for port 0.
pub async fn serve_http(
    server: VoxelServer,
    addr: std::net::SocketAddr,
    stop: tokio_util::sync::CancellationToken,
) -> std::io::Result<(std::net::SocketAddr, tokio::task::JoinHandle<()>)> {
    use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager};
    if !addr.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the MCP server only listens on loopback addresses (127.0.0.1 or ::1)",
        ));
    }
    let mut config = StreamableHttpServerConfig::default();
    config.cancellation_token = stop.child_token();
    // An agent may think, or write a long script, for longer than the five
    // minutes a session is kept by default; after that every call is a bare
    // 404. A day is long enough, and forgotten sessions still go away.
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = Some(std::time::Duration::from_secs(24 * 3600));
    let service = StreamableHttpService::new(move || Ok(server.for_connection()), std::sync::Arc::new(sessions), config);
    let router = axum::Router::new().route_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { stop.cancelled().await })
            .await;
    });
    Ok((bound, task))
}

/// `cubiq ai-play`: a game as a stream for an AI player that does not
/// speak MCP. Starts the open project's game (`world`, or the open world)
/// with `bots`, writes the first bot's observation, then for each line of
/// `input` plays one turn and writes the observation again, until the
/// input ends or a line says `quit`.
///
/// A line is a play_turn as JSON (`{"go_to": "B", "ticks": 120}`; `bot`
/// defaults to the first bot), a play_intent (`{"intent": {"do":
/// "pick_up", "target": "B"}}`), or empty to wait one turn. The output is
/// text observations, each followed by a line `---` (or one JSON object
/// per line with the json format). A line that cannot be played answers
/// `ERROR <field>: <message>` (or `{"error": ...}`) and nothing runs.
pub fn ai_play(
    opts: ServerOptions,
    world: Option<String>,
    bots: Vec<String>,
    look: play::observe::ObserveOptions,
    input: &mut dyn std::io::BufRead,
    out: &mut dyn std::io::Write,
) -> Result<(), String> {
    use play::observe::{ObserveFormat, TurnSpec};
    look.validate().map_err(|e| e.to_string())?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (server, thread) = VoxelServer::new(opts);
    let bots = if bots.is_empty() { vec!["ai".to_string()] } else { bots };
    let first = bots[0].clone();
    let mut game = rt.block_on(server.start_play(world, bots, None)).map_err(|e| e.to_string())?;
    let json = look.format == ObserveFormat::Json;
    let write = |out: &mut dyn std::io::Write, obs: &play::observe::Observation| -> Result<(), String> {
        let r = if json {
            writeln!(out, "{}", serde_json::to_string(obs).unwrap_or_default())
        } else {
            writeln!(out, "{}---", obs.text())
        };
        r.and_then(|_| out.flush()).map_err(|e| e.to_string())
    };
    let obs = game.observe(&first, &look).map_err(|e| e.to_string())?;
    write(out, &obs)?;
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let l = line.trim();
        if l == "quit" || l == "exit" {
            break;
        }
        let v: serde_json::Value = if l.is_empty() {
            serde_json::json!({})
        } else {
            match serde_json::from_str(l) {
                Ok(v @ serde_json::Value::Object(_)) => v,
                _ => serde_json::Value::Null,
            }
        };
        // A line with an `intent` plays it ({"intent": {"do": "pick_up", "target": "B"}}).
        if let serde_json::Value::Object(m) = &v
            && m.contains_key("intent")
        {
            let mut m = m.clone();
            m.entry("bot").or_insert(serde_json::Value::String(first.clone()));
            if let Ok(serde_json::Value::Object(d)) = serde_json::to_value(&look) {
                for (k, v) in d {
                    m.entry(k).or_insert(v);
                }
            }
            let r = serde_json::from_value::<play::intent::IntentSpec>(serde_json::Value::Object(m))
                .map_err(|e| ("intent".to_string(), e.to_string()))
                .and_then(|spec| {
                    game.intent(&spec, &voxel_api::Cancel::new(Some(play_tools::PLAY_TIMEOUT)))
                        .map_err(|e| (e.field.clone().unwrap_or_default(), e.to_string()))
                });
            match r {
                Ok(rep) => write(out, &rep.observation)?,
                Err((field, msg)) => {
                    let r = if json {
                        writeln!(out, "{}", serde_json::json!({"error": msg, "field": field}))
                    } else {
                        writeln!(out, "ERROR {field}: {msg}\n---")
                    };
                    r.and_then(|_| out.flush()).map_err(|e| e.to_string())?;
                }
            }
            continue;
        }
        let turn = match v {
            serde_json::Value::Object(mut m) => {
                m.entry("bot").or_insert(serde_json::Value::String(first.clone()));
                // The stream's look settings, unless the line changes them.
                if let Ok(serde_json::Value::Object(d)) = serde_json::to_value(&look) {
                    for (k, v) in d {
                        m.entry(k).or_insert(v);
                    }
                }
                serde_json::from_value::<TurnSpec>(serde_json::Value::Object(m)).map_err(|e| ("turn".to_string(), e.to_string()))
            }
            _ => Err((
                "turn".to_string(),
                "a line is a JSON object, like {\"go_to\": \"B\"}, or empty to wait".to_string(),
            )),
        };
        let r = turn.and_then(|t| {
            game.turn(&t, &voxel_api::Cancel::new(Some(play_tools::PLAY_TIMEOUT)))
                .map_err(|e| (e.field.clone().unwrap_or_default(), e.to_string()))
        });
        match r {
            Ok((_, obs)) => write(out, &obs)?,
            Err((field, msg)) => {
                let r = if json {
                    writeln!(out, "{}", serde_json::json!({"error": msg, "field": field}))
                } else {
                    writeln!(out, "ERROR {field}: {msg}\n---")
                };
                r.and_then(|_| out.flush()).map_err(|e| e.to_string())?;
            }
        }
    }
    drop(game);
    drop(server);
    drop(thread);
    Ok(())
}
