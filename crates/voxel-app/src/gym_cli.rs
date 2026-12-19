//! `cubiq gym <project>`: the project's games as training environments
//! over JSON lines (see `voxel_mcp::gym::PROTOCOL`). Several environments
//! can run at once; `step_all` steps them in parallel, one thread each.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{Value, json};
use voxel_api::{ApiError, Cancel};
use voxel_mcp::gym::{Env, PROTOCOL, RewardSpec};
use voxel_mcp::play::StepSpec;

#[derive(clap::Args, Debug, Clone)]
#[command(after_help = PROTOCOL)]
pub struct GymArgs {
    /// The game project folder.
    pub project: PathBuf,
}

fn fail(e: &ApiError) -> Value {
    let mut v = json!({"ok": false, "error": e.message});
    if let Some(f) = &e.field {
        v["field"] = json!(f);
    }
    if let Some(h) = &e.hint {
        v["hint"] = json!(h);
    }
    v
}

fn bad(msg: &str) -> Value {
    json!({"ok": false, "error": msg})
}

pub fn run(a: &GymArgs) -> i32 {
    let project = match a.project.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cubiq gym: {}: {e}", a.project.display());
            return 2;
        }
    };
    let base = project.join(".voxel").join("play").join(format!("gym-{}", std::process::id()));
    let mut envs: BTreeMap<String, Env> = BTreeMap::new();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(out, "{}", bad(&format!("not JSON: {e}")));
                continue;
            }
        };
        let cmd = msg["cmd"].as_str().unwrap_or("");
        let env_name = msg["env"].as_str().unwrap_or("default").to_string();
        let answer = match cmd {
            "quit" => break,
            "info" => json!({"ok": true, "protocol": PROTOCOL}),
            "list" => json!({"ok": true, "envs": envs.keys().collect::<Vec<_>>()}),
            "make" => {
                let bots: Vec<String> = match msg.get("bots") {
                    Some(b) => serde_json::from_value(b.clone()).unwrap_or_default(),
                    None => vec!["p1".into()],
                };
                let spec: Result<RewardSpec, _> = serde_json::from_value(msg.get("reward").cloned().unwrap_or(json!({})));
                match spec {
                    Err(e) => bad(&format!("reward: {e}")),
                    Ok(spec) => {
                        let made = Env::start_from_project(&project, msg["world"].as_str(), &bots)
                            .and_then(|start| Env::new(start, base.join(&env_name), spec))
                            .and_then(|mut env| env.reset().map(|obs| (env, obs)));
                        match made {
                            Ok((env, obs)) => {
                                envs.insert(env_name.clone(), env);
                                json!({"ok": true, "env": env_name, "obs": obs})
                            }
                            Err(e) => fail(&e),
                        }
                    }
                }
            }
            "reset" => match envs.get_mut(&env_name) {
                None => bad("no such environment: make it first"),
                Some(env) => match env.reset() {
                    Ok(obs) => json!({"ok": true, "obs": obs}),
                    Err(e) => fail(&e),
                },
            },
            "close" => {
                envs.remove(&env_name);
                json!({"ok": true})
            }
            "step" => match (envs.get_mut(&env_name), serde_json::from_value::<StepSpec>(strip(&msg))) {
                (None, _) => bad("no such environment: make it first"),
                (_, Err(e)) => bad(&format!("step: {e}")),
                (Some(env), Ok(step)) => match env.step(&step, &Cancel::new(None)) {
                    Ok(t) => {
                        let mut v = serde_json::to_value(t).unwrap_or_default();
                        v["ok"] = json!(true);
                        v
                    }
                    Err(e) => fail(&e),
                },
            },
            "step_all" => step_all(&mut envs, &msg),
            other => bad(&format!(
                "unknown cmd {other:?}: make, reset, step, step_all, close, list, info, quit"
            )),
        };
        if writeln!(out, "{answer}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    drop(envs);
    let _ = std::fs::remove_dir_all(&base);
    0
}

/// The step fields of a message (without cmd and env).
fn strip(msg: &Value) -> Value {
    let mut m = msg.clone();
    if let Some(o) = m.as_object_mut() {
        o.remove("cmd");
        o.remove("env");
    }
    m
}

fn step_all(envs: &mut BTreeMap<String, Env>, msg: &Value) -> Value {
    let Some(steps) = msg["steps"].as_object() else {
        return bad("step_all needs steps: {\"env name\": {\"ticks\": ..., \"inputs\": [...]}}");
    };
    let mut plan: Vec<(String, StepSpec)> = Vec::new();
    for (name, v) in steps {
        if !envs.contains_key(name) {
            return bad(&format!("no environment {name:?}"));
        }
        match serde_json::from_value::<StepSpec>(v.clone()) {
            Ok(s) => plan.push((name.clone(), s)),
            Err(e) => return bad(&format!("steps.{name}: {e}")),
        }
    }
    let mut results = serde_json::Map::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (name, env) in envs.iter_mut() {
            let Some((_, step)) = plan.iter().find(|(n, _)| n == name) else {
                continue;
            };
            let step = step.clone();
            let name = name.clone();
            handles.push(scope.spawn(move || {
                let r = match env.step(&step, &Cancel::new(None)) {
                    Ok(t) => {
                        let mut v = serde_json::to_value(t).unwrap_or_default();
                        v["ok"] = json!(true);
                        v
                    }
                    Err(e) => fail(&e),
                };
                (name, r)
            }));
        }
        for h in handles {
            if let Ok((n, r)) = h.join() {
                results.insert(n, r);
            }
        }
    });
    json!({"ok": true, "results": results})
}
