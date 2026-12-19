//! `cubiq agent-bench`: the agent benchmark (see `voxel_mcp::agentbench`).
//!
//! - `list`: the tasks.
//! - `prompt <task>`: the whole prompt a live agent gets.
//! - `setup <task> <folder>`: make the task's starting project.
//! - `score <task> <folder> [--log calls.jsonl]`: score an attempt.
//! - `replay [task...]`: replay every task's reference solution in a fresh
//!   project and score it; exit 1 unless every task scores full marks.
//!   CI runs this, so a change that breaks a task shows up at once.

use std::path::PathBuf;

use voxel_mcp::agentbench::{self, Score};

#[derive(clap::Args, Debug, Clone)]
pub struct AgentBenchArgs {
    #[command(subcommand)]
    pub cmd: AgentBenchCmd,
}

#[derive(clap::Subcommand, Debug, Clone)]
pub enum AgentBenchCmd {
    /// List the tasks.
    List,
    /// Print the prompt a live agent gets for a task.
    Prompt { task: String },
    /// Make a task's starting project in a new (or empty) folder.
    Setup { task: String, folder: PathBuf },
    /// Score the project in a folder against a task.
    Score {
        task: String,
        folder: PathBuf,
        /// The attempt's call log (the server's CUBIQ_CALL_LOG), for the
        /// effort numbers.
        #[arg(long)]
        log: Option<PathBuf>,
        /// Also write the score as JSON here.
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Replay the reference solutions and score them (all tasks, or the
    /// ones named). Exit 1 unless every one scores full marks.
    Replay {
        tasks: Vec<String>,
        /// Keep the projects in this folder (default: a temporary one,
        /// removed afterwards).
        #[arg(long)]
        keep: Option<PathBuf>,
        /// Also write the scores as JSON here.
        #[arg(long)]
        json: Option<PathBuf>,
    },
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

fn write_json(path: &Option<PathBuf>, v: &impl serde::Serialize) -> Result<(), String> {
    if let Some(p) = path {
        let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
        std::fs::write(p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}

pub fn run(a: &AgentBenchArgs) -> i32 {
    match go(a) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("cubiq agent-bench: {e}");
            2
        }
    }
}

fn go(a: &AgentBenchArgs) -> Result<i32, String> {
    match &a.cmd {
        AgentBenchCmd::List => {
            for t in agentbench::tasks()? {
                println!(
                    "{:<16} level {}  {:>3} points  ~{:>2} min  {}{}",
                    t.id,
                    t.level,
                    t.max_points(),
                    t.minutes,
                    t.title,
                    t.start
                        .template
                        .as_deref()
                        .map(|s| format!(" (starts from {s})"))
                        .unwrap_or_default()
                );
            }
            Ok(0)
        }
        AgentBenchCmd::Prompt { task } => {
            print!("{}", agentbench::task(task)?.prompt());
            Ok(0)
        }
        AgentBenchCmd::Setup { task, folder } => {
            let t = agentbench::task(task)?;
            runtime()?.block_on(agentbench::setup(&t, folder))?;
            println!("{}: starting project made in {}", t.id, folder.display());
            Ok(0)
        }
        AgentBenchCmd::Score { task, folder, log, json } => {
            let t = agentbench::task(task)?;
            let records = match log {
                Some(p) => Some(voxel_mcp::calllog::read(p).map_err(|e| format!("{}: {e}", p.display()))?),
                None => None,
            };
            let s = runtime()?.block_on(agentbench::score(&t, folder, records.as_deref()))?;
            write_json(json, &s)?;
            print!("{}", s.table());
            Ok(if s.passed { 0 } else { 1 })
        }
        AgentBenchCmd::Replay { tasks, keep, json } => {
            let all = agentbench::tasks()?;
            let chosen: Vec<_> = if tasks.is_empty() {
                all
            } else {
                tasks.iter().map(|id| agentbench::task(id)).collect::<Result<_, _>>()?
            };
            let tmp;
            let base = match keep {
                Some(k) => {
                    std::fs::create_dir_all(k).map_err(|e| format!("{}: {e}", k.display()))?;
                    k.clone()
                }
                None => {
                    tmp = tempdir()?;
                    tmp.0.clone()
                }
            };
            let rt = runtime()?;
            let mut scores: Vec<Score> = Vec::new();
            let mut failed = Vec::new();
            for t in &chosen {
                let dir = base.join(&t.id);
                let _ = std::fs::remove_dir_all(&dir);
                let start = std::time::Instant::now();
                match rt.block_on(agentbench::replay(t, &dir)) {
                    Ok(s) => {
                        print!("{}", s.table());
                        println!("  ({:.1} s)", start.elapsed().as_secs_f64());
                        if !s.passed {
                            failed.push(t.id.clone());
                        }
                        scores.push(s);
                    }
                    Err(e) => {
                        println!("{}: could not replay: {e}", t.id);
                        failed.push(t.id.clone());
                    }
                }
            }
            write_json(json, &scores)?;
            if failed.is_empty() {
                println!("\nPASS: {} task(s) solved by their reference solutions", chosen.len());
                Ok(0)
            } else {
                println!("\nFAIL: {}", failed.join(", "));
                Ok(1)
            }
        }
    }
}

/// A temporary folder removed when dropped.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tempdir() -> Result<TempDir, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("cubiq-agent-bench-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(TempDir(p))
}
