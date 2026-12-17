//! `voxel play` and packaged games: the game without the editor.

use std::path::{Path, PathBuf};

use crate::Common;

#[derive(clap::Args, Debug, Clone)]
pub struct PlayArgs {
    /// The game project folder.
    pub project: PathBuf,
}

/// The game inside a packaged app, if this binary is one.
pub fn bundled_game() -> Option<PathBuf> {
    None
}

pub fn run_bundled(_game: &Path) -> i32 {
    1
}

pub fn run(_common: Common, _a: &PlayArgs) -> i32 {
    eprintln!("voxel play: not built yet");
    1
}
