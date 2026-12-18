//! Voxel engine prototype: interactive viewer, benchmark and self test.
//!
//!   voxel                         interactive viewer (fullscreen)
//!   voxel bench --preset m1       benchmark, writes bench-results/*.json
//!   voxel selftest                GPU results vs the CPU reference
//!   voxel screenshot out.png      one headless frame
//!   voxel edit my-game            the editor (creates the project if needed)
//!   voxel mcp                     MCP server on stdio, for AI agents
//!   voxel new my-game             a new game project, ready for Claude
//!   voxel play my-game            play a game the way players will
//!   voxel package my-game         a Mac app players can download

mod app;
mod bench;
mod camera;
mod editor;
mod engine;
mod estimate;
mod game_cli;
mod headless;
mod machine;
mod mcp_render;
mod new_game;
mod objects_bench;
mod package;
mod platform;
mod player;
mod results;
mod stats;

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;
use voxel_core::{Preset, Settings};
use voxel_gen::Scene;

#[derive(Parser, Debug)]
#[command(
    name = "voxel",
    version,
    about = "Voxel engine performance prototype: ray-traced 6.25 cm voxels, clipmap streaming, editing"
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
    /// Scene: terrain, forest, city or lattice.
    #[arg(long, global = true, default_value = "terrain")]
    pub scene: Scene,
    /// Edge of the calibration volume in voxels (power of two; 1024 = 128 MB).
    #[arg(long, global = true, default_value_t = 1024)]
    pub volume: i32,
    /// Scale the world pools (software GPUs and CI need small ones). The
    /// pools also shrink on their own to fit the device's limits.
    #[arg(long, global = true, default_value_t = 1.0)]
    pub pool_scale: f64,
    /// Generation threads (0 = the preset's default: cores minus two).
    #[arg(long, global = true, default_value_t = 0)]
    pub workers: u32,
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
        /// Debug view: 0 shaded, 1 normals, 2 levels, 3 step heat map,
        /// 4 fallback, 5 albedo, 6 AO, 7 shadow, 8 distance.
        #[arg(long, default_value_t = 0)]
        view: u32,
        /// Frames to accumulate (temporal upscaler) before saving.
        #[arg(long, default_value_t = 16)]
        frames: u32,
        /// Camera yaw and pitch in degrees.
        #[arg(long, default_value_t = 20.0)]
        yaw: f32,
        #[arg(long, default_value_t = -8.0)]
        pitch: f32,
        /// Camera position x,y,z in metres (default: the scene's spawn).
        #[arg(long, value_delimiter = ',')]
        at: Option<Vec<f64>>,
    },
    /// Model Context Protocol server on stdin/stdout, so Claude and other
    /// agents can build and inspect game projects. Logs go to stderr.
    Mcp {
        /// Folder that holds the game projects (created if missing).
        /// Default: VoxelGames in your home folder.
        #[arg(long)]
        projects_root: Option<PathBuf>,
        /// Name recorded in each world's journal for this server's edits.
        #[arg(long, default_value = "claude")]
        author: String,
        /// Project to open at start, relative to the projects folder.
        #[arg(long)]
        open: Option<String>,
        /// Serve one game project folder (usually `.` inside a game made
        /// with `voxel new`): sets the projects folder to its parent and
        /// opens it. Replaces --projects-root and --open.
        #[arg(long, conflicts_with_all = ["projects_root", "open"])]
        project: Option<PathBuf>,
        /// Serve without the GPU renderer (no render_* tools work; queries
        /// and edits still do).
        #[arg(long)]
        no_render: bool,
    },
    /// The editor: build a project's world by hand, alongside AI agents.
    Edit(editor::EditArgs),
    /// Go/no-go check for moving voxel objects: frame cost with 0 to 4096
    /// spinning objects in view.
    BenchObjects(objects_bench::ObjectsBenchArgs),
    /// Dedicated game server: players join from the editor (Play > Join).
    Serve(game_cli::ServeArgs),
    /// Headless players that walk around a server (network and load tests).
    Bots(game_cli::BotsArgs),
    /// Start a new game project: world, starter script, CLAUDE.md and the
    /// MCP settings Claude Code needs.
    New(new_game::NewArgs),
    /// Play a game project the way players will: no editor, just the game.
    Play(player::PlayArgs),
    /// Package a game project for players (a Mac .app, zipped).
    Package(package::PackageArgs),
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
    /// Scenes to run, comma separated (default: all four).
    #[arg(long, value_delimiter = ',')]
    pub scenes: Option<Vec<Scene>>,
    /// Short segments and few poses (CI smoke run).
    #[arg(long)]
    pub quick: bool,
    /// Minutes of 20 m/s riding at the end of the first scene (memory soak).
    #[arg(long, default_value_t = 0.0)]
    pub soak_minutes: f64,
    /// Skip the calibration kernel.
    #[arg(long)]
    pub no_calibration: bool,
}

impl BenchArgs {
    pub fn plan(&self) -> bench::BenchPlan {
        let scenes = self.scenes.clone().unwrap_or_else(|| Scene::ALL.to_vec());
        if self.quick {
            bench::BenchPlan::quick(scenes)
        } else {
            bench::BenchPlan::full(scenes, self.soak_minutes)
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // A packaged game (`voxel package`) starts straight into the game.
    if std::env::args_os().len() <= 1
        && let Some(game) = player::bundled_game()
    {
        std::process::exit(player::run_bundled(&game));
    }
    let cli = Cli::parse();
    let code = match cli.command.unwrap_or(Command::Run) {
        Command::Run => app::run(cli.common, None),
        Command::Edit(a) => editor::run(cli.common, a),
        Command::BenchObjects(a) => objects_bench::run(&cli.common, &a),
        Command::Serve(a) => game_cli::serve(&a),
        Command::Bots(a) => game_cli::bots(&a),
        Command::New(a) => new_game::run(&a),
        Command::Play(a) => player::run(cli.common, &a),
        Command::Package(a) => package::run(&a),
        Command::Bench(b) if b.headless => headless::bench(&cli.common, &b),
        Command::Bench(b) => app::run(cli.common, Some(b)),
        Command::Selftest { image } => headless::selftest(&cli.common, image.as_deref()),
        Command::Screenshot {
            path,
            width,
            height,
            view,
            frames,
            yaw,
            pitch,
            at,
        } => headless::screenshot(&cli.common, &path, (width, height), view, frames, (yaw, pitch), at),
        Command::Mcp {
            projects_root,
            author,
            open,
            project,
            no_render,
        } => {
            let (projects_root, open) = match project {
                Some(p) => match one_project(&p) {
                    Ok((root, name)) => (Some(root), Some(name)),
                    Err(e) => {
                        eprintln!("voxel mcp: {e}");
                        std::process::exit(2);
                    }
                },
                None => (projects_root, open),
            };
            mcp(&cli.common, projects_root, author, open, no_render)
        }
    };
    std::process::exit(code);
}

/// `--project <dir>`: the folder's parent becomes the projects folder and
/// the folder's name the project to open.
fn one_project(p: &std::path::Path) -> Result<(PathBuf, String), String> {
    let full = p.canonicalize().map_err(|e| format!("--project {}: {e}", p.display()))?;
    if !full.join(voxel_project::project::MANIFEST_FILE).exists() {
        return Err(format!(
            "{} is not a game project (no {}); make one with `voxel new <name>`",
            full.display(),
            voxel_project::project::MANIFEST_FILE
        ));
    }
    let parent = full.parent().ok_or("the project folder needs a parent folder")?.to_path_buf();
    let name = full
        .file_name()
        .ok_or("the project folder has no name")?
        .to_string_lossy()
        .to_string();
    Ok((parent, name))
}

fn mcp(common: &Common, projects_root: Option<PathBuf>, author: String, open: Option<String>, no_render: bool) -> i32 {
    let root = match projects_root.or_else(|| platform::home_dir().map(|h| h.join("VoxelGames"))) {
        Some(r) => r,
        None => {
            eprintln!("voxel mcp: no --projects-root given and no home folder is set (HOME, or USERPROFILE on Windows)");
            return 2;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&root) {
        eprintln!("voxel mcp: cannot create {}: {e}", root.display());
        return 2;
    }
    // Started before the server so the first render does not pay for the
    // GPU context; without a GPU it answers render calls with gpu_unavailable.
    let renderer = (!no_render).then(|| {
        let settings = common.settings();
        let r: std::sync::Arc<dyn voxel_api::render::WorldRenderer> =
            mcp_render::GpuRenderer::start(common.preset, common.pool_scale, common.workers(&settings));
        r
    });
    let opts = voxel_mcp::ServerOptions {
        projects_root: Some(root),
        author,
        open,
        renderer,
        live_view: None,
        engine_exe: std::env::current_exe().ok(),
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("voxel mcp: {e}");
            return 2;
        }
    };
    match rt.block_on(voxel_mcp::serve_stdio(opts)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("voxel mcp: {e}");
            1
        }
    }
}

impl Common {
    pub fn settings(&self) -> Settings {
        Settings::preset(self.preset)
    }

    pub fn workers(&self, settings: &Settings) -> usize {
        if self.workers > 0 {
            return self.workers as usize;
        }
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        settings.resolved_workers(cores)
    }
}
