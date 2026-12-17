//! `voxel new`: a new game project, ready for Claude Code.

#[derive(clap::Args, Debug, Clone)]
pub struct NewArgs {
    /// Folder to create (its name becomes the project name).
    pub path: std::path::PathBuf,
}

pub fn run(_a: &NewArgs) -> i32 {
    eprintln!("voxel new: not built yet");
    1
}
