//! The call log: one JSON line per tool call, for measuring how an agent
//! works (the agent benchmark counts calls, errors, bytes and time from
//! it). Turned on with the environment variable `CUBIQ_CALL_LOG=<file>`;
//! lines are appended, so several servers can share one file.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The environment variable that names the log file.
pub const ENV: &str = "CUBIQ_CALL_LOG";

/// One logged call.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CallRecord {
    /// When the call started, in milliseconds since 1970 (UTC).
    pub t_ms: u64,
    pub tool: String,
    /// The arguments as sent.
    #[serde(default)]
    pub args: serde_json::Value,
    /// False when the tool reported an error.
    pub ok: bool,
    /// Size of the arguments, in bytes of JSON.
    pub in_bytes: usize,
    /// Size of the answer, in bytes of JSON (pictures included).
    pub out_bytes: usize,
    /// How long the call took.
    pub ms: u64,
    /// The first line of the error, when `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub(crate) struct CallLog {
    path: PathBuf,
    lock: Mutex<()>,
}

impl CallLog {
    /// The log named by `CUBIQ_CALL_LOG`, if set and not empty.
    pub(crate) fn from_env() -> Option<Self> {
        let p = std::env::var_os(ENV).filter(|v| !v.is_empty())?;
        Some(Self {
            path: PathBuf::from(p),
            lock: Mutex::new(()),
        })
    }

    pub(crate) fn write(&self, rec: &CallRecord) {
        let Ok(mut line) = serde_json::to_string(rec) else {
            return;
        };
        line.push('\n');
        let _g = self.lock.lock();
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::OpenOptions::new().create(true).append(true).open(&self.path) {
            Ok(mut f) => {
                let _ = f.write_all(line.as_bytes());
            }
            Err(e) => log::warn!("call log {}: {e}", self.path.display()),
        }
    }
}

/// A call being timed.
pub(crate) struct Started {
    t_ms: u64,
    at: Instant,
    tool: String,
    args: serde_json::Value,
}

pub(crate) fn start(tool: &str, args: Option<&serde_json::Map<String, serde_json::Value>>) -> Started {
    Started {
        t_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        at: Instant::now(),
        tool: tool.to_string(),
        args: args
            .map(|m| serde_json::Value::Object(m.clone()))
            .unwrap_or(serde_json::Value::Null),
    }
}

impl Started {
    pub(crate) fn finish(self, answer: &rmcp::model::CallToolResponse) -> CallRecord {
        let (ok, out_bytes, error) = match answer {
            rmcp::model::CallToolResponse::Complete(r) => {
                let ok = r.is_error != Some(true);
                let error = (!ok)
                    .then(|| r.content.first().and_then(|c| c.as_text()).map(|t| first_line(&t.text)))
                    .flatten();
                (ok, serde_json::to_string(r).map(|s| s.len()).unwrap_or(0), error)
            }
            #[allow(unreachable_patterns)]
            _ => (true, 0, None),
        };
        CallRecord {
            t_ms: self.t_ms,
            in_bytes: if self.args.is_null() { 2 } else { self.args.to_string().len() },
            tool: self.tool,
            args: self.args,
            ok,
            out_bytes,
            ms: self.at.elapsed().as_millis() as u64,
            error,
        }
    }
}

fn first_line(s: &str) -> String {
    let l = s.lines().next().unwrap_or("");
    l.chars().take(300).collect()
}

/// Read a call log (bad lines are skipped).
pub fn read(path: &std::path::Path) -> std::io::Result<Vec<CallRecord>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}
