//! Voxel engine prototype: interactive viewer, benchmark and self test.
//!
//!   voxel                         interactive viewer (fullscreen)
//!   voxel bench --preset m1       benchmark, writes bench-results/*.json
//!   voxel selftest                GPU results vs the CPU reference
//!   voxel screenshot out.png      one headless frame

mod app;
mod camera;
mod estimate;
mod headless;
mod machine;
mod results;
mod stats;

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;
use voxel_core::Preset;

#[derive(Parser, Debug)]
#[command(
    name = "voxel",
    version,
    about = "Voxel engine performance prototype (P0: scaffold and calibration)"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    common: Common,
}

#[derive(Args, Debug, Clone)]
pub struct Common {
    /// Settings preset: m1, m4 or reference.
    #[arg(long, global = true, default_value = "m1")]
    pub preset: Preset,
    /// Scene name. P0 only has the calibration test volume; terrain, forest,
    /// city and lattice arrive in P1-P2.
    #[arg(long, global = true, default_value = "calibration")]
    pub scene: String,
    /// Edge of the P0 test volume in voxels (power of two; 1024 = 128 MB).
    #[arg(long, global = true, default_value_t = 1024)]
    pub volume: i32,
    /// Run in a window instead of borderless fullscreen.
    #[arg(long, global = true)]
    pub windowed: bool,
    /// Disable vsync (interactive viewer only; benchmarks keep the preset).
    #[arg(long, global = true)]
    pub no_vsync: bool,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Interactive viewer (default).
    Run,
    /// Calibration plus a scripted frame-time run; writes a results file.
    Bench(BenchArgs),
    /// Compare GPU output with the CPU reference. Exit 0 pass, 1 fail, 2 no GPU.
    Selftest {
        /// Also save the rendered test image here.
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Render one frame headless and save it as PNG.
    Screenshot {
        path: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 800)]
        height: u32,
        /// Debug view: 0 shaded, 1 normals, 2 step heat map.
        #[arg(long, default_value_t = 0)]
        view: u32,
    },
}

#[derive(Args, Debug, Clone)]
pub struct BenchArgs {
    /// Where results files go.
    #[arg(long, default_value = "bench-results")]
    pub out: PathBuf,
    /// Seconds of scripted camera motion to measure.
    #[arg(long, default_value_t = 20.0)]
    pub seconds: f64,
    /// No window: offscreen frames (CI, software GPUs). Frame pacing is not
    /// measured in this mode.
    #[arg(long)]
    pub headless: bool,
    /// Headless output size.
    #[arg(long, default_value_t = 2560)]
    pub width: u32,
    #[arg(long, default_value_t = 1600)]
    pub height: u32,
    /// Calibration resolution (the plan's M1 internal resolution).
    #[arg(long, default_value_t = 1280)]
    pub calib_width: u32,
    #[arg(long, default_value_t = 800)]
    pub calib_height: u32,
    /// Calibration repeats per step count.
    #[arg(long, default_value_t = 7)]
    pub repeats: usize,
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let cli = Cli::parse();
    if cli.common.scene != "calibration" {
        eprintln!(
            "note: scene '{}' arrives in a later phase; P0 shows the calibration volume",
            cli.common.scene
        );
    }
    let code = match cli.command.unwrap_or(Command::Run) {
        Command::Run => app::run(cli.common, None),
        Command::Bench(b) if b.headless => headless::bench(&cli.common, &b),
        Command::Bench(b) => app::run(cli.common, Some(b)),
        Command::Selftest { image } => headless::selftest(&cli.common, image.as_deref()),
        Command::Screenshot { path, width, height, view } => headless::screenshot(&cli.common, &path, (width, height), view),
    };
    std::process::exit(code);
}
