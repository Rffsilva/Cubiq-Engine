//! `voxel package`: a game project as an app players can download.

#[derive(clap::Args, Debug, Clone)]
pub struct PackageArgs {
    /// The game project folder.
    pub project: std::path::PathBuf,
}

pub fn run(_a: &PackageArgs) -> i32 {
    eprintln!("voxel package: not built yet");
    1
}
