//! MCP server for Cubiq, the voxel engine.
//!
//! A thin adapter: each tool checks nothing itself and calls one command of
//! the [`voxel_api`] session, which validates, journals and applies it.
//! Tool input and output schemas come from the same Rust types the session
//! uses. Commands run on the session thread, off the protocol's async
//! runtime; each has a time limit and stops early when the client cancels.

mod combat_tools;
mod cutscene_tools;
mod describe_tools;
mod dialogue_tools;
mod dist_tools;
mod entity_tools;
mod fx_tools;
mod gamecheck;
mod gamecheck_tools;
mod graph_tools;
pub mod image;
mod import_tools;
mod job_tools;
mod kit_tools;
mod library_tools;
mod look_tools;
mod nav_tools;
mod onboard_tools;
mod perf_tools;
mod physics_tools;
mod pin_tools;
pub mod play;
mod play_tools;
mod prefab_tools;
mod quest_tools;
mod record_tools;
mod render_tools;
mod report_tools;
mod rig_tools;
mod scene_tools;
mod screen_tools;
mod script_tools;
mod sound_tools;
mod spline_tools;
mod test_tools;
mod tools;
mod water_tools;
mod workshop_tools;
mod world_tools;

pub use gamecheck_tools::{CheckRow, GameCheckAll};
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
) -> Result<GameCheckAll, String> {
    let (server, thread) = VoxelServer::new(ServerOptions {
        projects_root: Some(projects_root),
        ..Default::default()
    });
    let r = server.check_all_direct(project, players, time_limit_s).await;
    drop(server);
    drop(thread);
    r.map_err(|e| match e.hint {
        Some(h) => format!("{} ({h})", e.message),
        None => e.message,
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
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (server, thread) = VoxelServer::new(opts);
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let serving = tokio::spawn(async move {
        if let Ok(s) = server.serve(tokio::io::split(theirs)).await {
            let _ = s.waiting().await;
        }
    });
    let (read, mut write) = tokio::io::split(ours);
    let mut lines = BufReader::new(read).lines();
    let mut send = async |v: serde_json::Value| -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        write.write_all(line.as_bytes()).await.map_err(|e| e.to_string())
    };
    send(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "cubiq-tool", "version": env!("CARGO_PKG_VERSION")}
        }
    }))
    .await?;
    let mut answer = async |id: u64| -> Result<serde_json::Value, String> {
        while let Some(line) = lines.next_line().await.map_err(|e| e.to_string())? {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if v.get("id").and_then(serde_json::Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = v.get("error") {
                return Err(e.get("message").and_then(|m| m.as_str()).unwrap_or("error").to_string());
            }
            return Ok(v.get("result").cloned().unwrap_or(serde_json::Value::Null));
        }
        Err("the MCP server stopped without answering".into())
    };
    answer(1).await?;
    send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await?;
    send(serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params})).await?;
    let r = answer(2).await;
    serving.abort();
    drop(thread);
    r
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
    let service = StreamableHttpService::new(
        move || Ok(server.clone()),
        std::sync::Arc::new(LocalSessionManager::default()),
        config,
    );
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
/// defaults to the first bot), or empty to wait one turn. The output is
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
    let mut game = rt.block_on(server.start_play(world, bots)).map_err(|e| e.to_string())?;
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
