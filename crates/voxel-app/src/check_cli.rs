//! `cubiq check <project>`: bots play every world of a game to the end
//! (with each world's saved check settings: goals, how it is won, time)
//! and every saved play test; prints a PASS/FAIL table. Exit code 0 when
//! everything passes, 1 when something fails, 2 when the check could not
//! run. The nightly bot farm (scripts/bot-farm.sh) runs it on every
//! starter template.

use std::path::PathBuf;

#[derive(clap::Args, Debug, Clone)]
pub struct CheckArgs {
    /// The project folder.
    pub project: PathBuf,
    /// Bot players per world (1 to 8, default 2).
    #[arg(long)]
    pub players: Option<usize>,
    /// Game seconds allowed per goal (default: each world's saved
    /// settings, else 90).
    #[arg(long)]
    pub time_limit: Option<f64>,
    /// Real minutes allowed per world (default: each world's saved
    /// settings, else 5). When they are up the check reports what it saw
    /// so far.
    #[arg(long)]
    pub max_minutes: Option<f64>,
    /// Also write the whole result as JSON to this file.
    #[arg(long)]
    pub json: Option<PathBuf>,
}

pub fn check(a: &CheckArgs) -> i32 {
    let project = match a.project.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cubiq check: {}: {e}", a.project.display());
            return 2;
        }
    };
    let (Some(parent), Some(name)) = (project.parent(), project.file_name()) else {
        eprintln!("cubiq check: {} needs a parent folder", project.display());
        return 2;
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cubiq check: {e}");
            return 2;
        }
    };
    let r = rt.block_on(voxel_mcp::check_project(
        parent.to_path_buf(),
        name.to_string_lossy().into_owned(),
        a.players,
        a.time_limit,
        a.max_minutes,
    ));
    let all = match r {
        Ok(all) => all,
        Err(e) => {
            eprintln!("cubiq check: {e}");
            return 2;
        }
    };
    if let Some(path) = &a.json {
        let text = serde_json::to_string_pretty(&all).unwrap_or_default();
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("cubiq check: {}: {e}", path.display());
            return 2;
        }
    }
    println!("{}", all.table.trim_end());
    for f in &all.failures {
        println!("\n{f}");
    }
    println!(
        "\n{}: {} world(s) passed, {} failed; {} play test(s) passed, {} failed",
        if all.passed { "PASS" } else { "FAIL" },
        all.worlds_passed,
        all.worlds_failed,
        all.tests_passed,
        all.tests_failed
    );
    if all.passed { 0 } else { 1 }
}
