//! An MCP client and server in one process, talking over an in-memory
//! pipe exactly as a real client would (initialize, then requests). Used
//! by `cubiq tool` (one call), the agent benchmark (setup calls, replayed
//! reference solutions and scoring checks) and anything else that wants
//! to drive the engine through its public MCP surface without spawning a
//! process. State (the open project, a running game) carries over between
//! calls on the same [`InProcess`].

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf};

use crate::tools::{ServerOptions, VoxelServer};

/// One tool call's answer, as the client sees it.
#[derive(Debug, Clone)]
pub struct ToolAnswer {
    /// False when the tool reported an error (`isError: true`).
    pub ok: bool,
    /// The structured result (or the structured error), else `Null`.
    pub structured: Value,
    /// The text blocks joined with newlines.
    pub text: String,
    /// The whole JSON-RPC result.
    pub raw: Value,
}

impl ToolAnswer {
    fn from_result(raw: Value) -> Self {
        let ok = raw.get("isError").and_then(Value::as_bool) != Some(true);
        let structured = raw.get("structuredContent").cloned().unwrap_or(Value::Null);
        let text = raw["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        // Tools without an output schema answer in text only; use it as
        // the structured value when it is JSON.
        let structured = if structured.is_null() {
            serde_json::from_str(&text).unwrap_or(Value::Null)
        } else {
            structured
        };
        Self { ok, structured, text, raw }
    }

    /// The answer's size in bytes, as an agent would read it.
    pub fn bytes(&self) -> usize {
        self.raw.to_string().len()
    }
}

/// A server in this process and a connected client.
pub struct InProcess {
    write: WriteHalf<DuplexStream>,
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    next_id: u64,
    serving: tokio::task::JoinHandle<()>,
    server: VoxelServer,
    /// The session thread, kept alive while any client of it is.
    _thread: std::sync::Arc<std::sync::Mutex<Box<dyn std::any::Any + Send>>>,
}

impl InProcess {
    /// Start a server with `opts` and say hello the way an MCP client does.
    pub async fn start(opts: ServerOptions) -> Result<Self, String> {
        let (server, thread) = VoxelServer::new(opts);
        let thread: std::sync::Arc<std::sync::Mutex<Box<dyn std::any::Any + Send>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Box::new(thread)));
        Self::connect(server, thread).await
    }

    /// One more client on the same server, the way a second agent connects
    /// to a shared HTTP server: same project, its own author name and play
    /// session.
    pub async fn another(&self) -> Result<Self, String> {
        Self::connect(self.server.for_connection(), self._thread.clone()).await
    }

    async fn connect(server: VoxelServer, thread: std::sync::Arc<std::sync::Mutex<Box<dyn std::any::Any + Send>>>) -> Result<Self, String> {
        use rmcp::ServiceExt;
        let (ours, theirs) = tokio::io::duplex(1 << 22);
        let serving_server = server.clone();
        let serving = tokio::spawn(async move {
            if let Ok(s) = serving_server.serve(tokio::io::split(theirs)).await {
                let _ = s.waiting().await;
            }
        });
        let (read, write) = tokio::io::split(ours);
        let mut me = Self {
            write,
            lines: BufReader::new(read).lines(),
            next_id: 1,
            serving,
            server,
            _thread: thread,
        };
        me.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "cubiq-in-process", "version": env!("CARGO_PKG_VERSION")}
            }),
        )
        .await?;
        me.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await?;
        Ok(me)
    }

    async fn send(&mut self, v: Value) -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        self.write.write_all(line.as_bytes()).await.map_err(|e| e.to_string())
    }

    /// Any JSON-RPC request; a JSON-RPC error comes back as `Err`.
    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        while let Some(line) = self.lines.next_line().await.map_err(|e| e.to_string())? {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = v.get("error") {
                return Err(e.get("message").and_then(|m| m.as_str()).unwrap_or("error").to_string());
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
        Err("the MCP server stopped without answering".into())
    }

    /// Call one tool. `Err` only when the call could not be made (no such
    /// tool, the server stopped); a tool's own error is `ok: false`.
    pub async fn call(&mut self, tool: &str, args: Value) -> Result<ToolAnswer, String> {
        let args = if args.is_null() { json!({}) } else { args };
        let raw = self.request("tools/call", json!({"name": tool, "arguments": args})).await?;
        Ok(ToolAnswer::from_result(raw))
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        self.serving.abort();
    }
}
