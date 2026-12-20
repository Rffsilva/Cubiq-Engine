// Embed the git commit so every results file names the build it measured.
use std::process::Command;

fn main() {
    let commit = Command::new("git")
        .args(["rev-parse", "--short=10", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    let dirty = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(false);
    // The commit's date, so `cubiq --version` changes with every update
    // (the package version stays until a release).
    let date = Command::new("git")
        .args(["log", "-1", "--format=%cs"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let dirty_mark = if dirty { "-dirty" } else { "" };
    let long = if date.is_empty() {
        format!("{} ({commit}{dirty_mark})", env!("CARGO_PKG_VERSION"))
    } else {
        format!("{} ({commit}{dirty_mark}, {date})", env!("CARGO_PKG_VERSION"))
    };
    println!("cargo:rustc-env=VOXEL_LONG_VERSION={long}");
    println!("cargo:rustc-env=VOXEL_GIT_COMMIT={commit}{}", if dirty { "-dirty" } else { "" });
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/index");
}
