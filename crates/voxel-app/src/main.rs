//! Cubiq, the voxel engine: interactive viewer, benchmark and self test.
//!
//!   voxel                         interactive viewer (fullscreen)
//!   cubiq bench --preset m1       benchmark, writes bench-results/*.json
//!   cubiq selftest                GPU results vs the CPU reference
//!   cubiq screenshot out.png      one headless frame
//!   cubiq edit my-game            the editor (creates the project if needed)
//!   cubiq mcp                     MCP server on stdio, for AI agents
//!   cubiq tool world_info '{}'    call one MCP tool from a shell
//!   cubiq new my-game             a new game project, ready for Claude
//!   cubiq play my-game            play a game the way players will
//!   cubiq package my-game         a Mac app players can download
//!   cubiq mcp-config              MCP settings to paste into Claude
//!   cubiq doctor                  is this machine ready?

mod agent_bench_cli;
mod ai_play_cli;
mod app;
mod bench;
mod camera;
mod check_cli;
mod collapse_bench;
mod contract_cli;
mod cpuframes;
mod dist;
mod editor;
mod engine;
mod estimate;
mod film_cli;
mod game_cli;
mod gym_cli;
mod headless;
mod icon;
mod machine;
mod mcp_render;
mod new_game;
mod npc_brain;
mod object_models;
mod objects_bench;
mod package;
mod pads;
mod people_draw;
mod platform;
mod player;
mod results;
mod review_cli;
mod ruins;
mod sign;
mod speed;
mod stats;
mod steady;

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;
use voxel_core::{Preset, Settings};
use voxel_gen::Scene;

#[derive(Parser, Debug)]
#[command(
    name = "cubiq",
    version = env!("VOXEL_LONG_VERSION"),
    about = "Cubiq voxel engine: ray-traced 6.25 cm voxels, clipmap streaming, editing"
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
    /// Dynamic internal resolution: hold 60 fps by scaling the traced
    /// resolution (0.6x to 1.0x of the preset; 1.25x on m4) in steps of 8 px.
    /// On by default in the viewer; off in bench, profile and selftest unless
    /// given (a bench then reports the scale distribution).
    #[arg(long, global = true)]
    pub dynres: bool,
    /// Turn dynamic resolution off (fixed preset resolution).
    #[arg(long, global = true, conflicts_with = "dynres")]
    pub no_dynres: bool,
    /// GPU time the controller holds, ms (default 14.0 = 16.7 minus margin;
    /// e.g. 7.0 to hold 120 fps).
    #[arg(long, global = true)]
    pub dynres_target: Option<f32>,
    /// Smallest and largest scale relative to the preset's internal size.
    #[arg(long, global = true)]
    pub dynres_min: Option<f32>,
    #[arg(long, global = true)]
    pub dynres_max: Option<f32>,
    /// Disable vsync. In a benchmark this gives real GPU times (no clock-down
    /// while waiting for the display); the results file records it.
    #[arg(long, global = true)]
    pub no_vsync: bool,
    /// Bounced light quality: 0 off (constant sky ambient), 1 one light
    /// cache ray per 8x8 pixels (m1), 2 one per 4x4 (m4). Default: the
    /// preset's.
    #[arg(long, global = true)]
    pub gi: Option<u32>,
    /// Draw water and glass solid (faster; to compare).
    #[arg(long, global = true)]
    pub no_see_through: bool,
    /// Pixels along one surface texture tile (16 to 2048, 0 = no
    /// textures). Default: as the preset (256 on m1, 512 on m4).
    #[arg(long, global = true)]
    pub textures: Option<u32>,
    /// Rounded light on materials with `round`: 0 never, 1 on moving
    /// things only (m1), 2 the world too (m4). Default: the preset's.
    #[arg(long, global = true)]
    pub round: Option<u32>,
    /// Grass, leaves and fur: 0 off, 1 near the camera (m1), 2 further and
    /// denser (m4). Default: the preset's.
    #[arg(long, global = true)]
    pub strands: Option<u32>,
    /// What lifelike effects may cost a frame before they are drawn
    /// coarser: 4 on m1, 12 on m4. Default: the preset's.
    #[arg(long, global = true)]
    pub effects_work: Option<f32>,
}

#[derive(Args, Debug)]
struct SoundIndexArgs {
    /// The folder of recordings (an index.tsv there, with columns path,
    /// licence, author, source and tags, gives each file's licence).
    folder: PathBuf,
    /// Write the index here instead of into the folder.
    #[arg(long)]
    index_file: Option<PathBuf>,
    /// Licence of files index.tsv does not name ("CC0-1.0", "CC-BY-4.0").
    #[arg(long)]
    licence: Option<String>,
    #[arg(long)]
    author: Option<String>,
    #[arg(long)]
    source: Option<String>,
    /// Files measured at once.
    #[arg(long, default_value_t = 2)]
    threads: usize,
}

fn sound_index(a: &SoundIndexArgs) -> i32 {
    let o = voxel_audio::library::IndexOptions {
        licence: a.licence.clone(),
        author: a.author.clone(),
        source: a.source.clone(),
        threads: a.threads,
        index_file: a.index_file.clone(),
    };
    match voxel_audio::library::build_index(&a.folder, &o) {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[derive(Args, Debug)]
struct MergeMaterialsArgs {
    /// The game's folder.
    #[arg(default_value = ".")]
    project: std::path::PathBuf,
    /// The other side: a commit, a branch or a folder with that copy of the
    /// game. Left out: what git is merging, picking or rebasing, or what the
    /// last commit merged.
    #[arg(long)]
    theirs: Option<String>,
    /// This side as it was before the merge, given the same way.
    #[arg(long)]
    ours: Option<String>,
}

fn merge_materials(a: &MergeMaterialsArgs) -> i32 {
    let go = || {
        let path = std::fs::canonicalize(&a.project).map_err(|e| format!("{}: {e}", a.project.display()))?;
        let merge = voxel_api::merge::Merge {
            path: Some(path.display().to_string()),
            theirs: a.theirs.clone(),
            ours: a.ours.clone(),
        };
        let mut s = voxel_api::Session::new(Default::default());
        s.project_merge(&merge).map_err(|e| match &e.hint {
            Some(h) => format!("{} ({h})", e.message),
            None => e.message.clone(),
        })
    };
    match go() {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("cubiq merge-materials: {e}");
            1
        }
    }
}

#[derive(Args, Debug)]
struct SoundInstallArgs {
    /// The library's version: a commit or branch of Rffsilva/Cubiq-Sounds
    /// (default: the one this engine was tested with).
    #[arg(long = "ref")]
    git_ref: Option<String>,
}

fn sound_install(a: &SoundInstallArgs) -> i32 {
    eprintln!("downloading the Cubiq sound library (about 640 MB)...");
    match voxel_api::session::sound_pack::install(a.git_ref.as_deref()) {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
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
    /// Draw a film (a JSON file with models, actors, camera and sound) to
    /// pictures and a video.
    Film(film_cli::FilmArgs),
    /// Draw, check, compare and export 3D models written in Clay, without
    /// an agent or a window (`cubiq clay help`). People come dressed.
    Clay {
        /// What to do, and its files: draw IN.clay OUT.png, look IN.clay,
        /// glb IN.clay OUT.glb ...
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Render one frame headless and save it as PNG.
    Screenshot {
        path: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 800)]
        height: u32,
        /// Debug view: 0 shaded, 1 normals, 2 levels, 3 step heat map,
        /// 4 fallback, 5 albedo, 6 AO, 7 shadow, 8 distance, 9 bounced light. 9 bounced light.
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
        /// Fixed upscale: render width/x by height/x internally and let the
        /// temporal upscaler fill the output (0 = the preset's dynamic start).
        #[arg(long, default_value_t = 0.0)]
        upscale: f32,
        /// World light as lighting_set JSON, e.g. '{"time": 18, "bloom":
        /// 0.4}', or "stylised" for the engine's stylised look (default:
        /// the classic light).
        #[arg(long)]
        lighting: Option<String>,
    },
    /// CPU reference walk: where primary-ray steps go, by level and skip size.
    Stepstats {
        /// Camera height above the spawn point, metres.
        #[arg(long, default_value_t = 0.0)]
        rise: f64,
        #[arg(long, default_value_t = 320)]
        width: u32,
        #[arg(long, default_value_t = 200)]
        height: u32,
        #[arg(long, default_value_t = 20.0)]
        yaw: f32,
        #[arg(long, default_value_t = -8.0)]
        pitch: f32,
    },
    /// Main-thread CPU time per frame while walking, teleporting, editing
    /// and switching scenes (no window, no render).
    Cpuframes(CpuFramesArgs),
    /// Headless per-pass GPU profile with features toggled off one by one.
    /// No window; takes about a minute per scene.
    Profile {
        /// Scenes, comma separated (default: all four).
        #[arg(long, value_delimiter = ',')]
        scenes: Option<Vec<Scene>>,
        /// Internal render size (the M1 target is 1280x800).
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 800)]
        height: u32,
        /// Frames per view and variant.
        #[arg(long, default_value_t = 24)]
        frames: u32,
        /// Camera directions per scene, spread around the spawn.
        #[arg(long, default_value_t = 4)]
        views: u32,
        /// Output size = internal size x this (the temporal upscaler runs
        /// at output size; 2 matches an M1 Air's 2560x1600 panel).
        #[arg(long, default_value_t = 2.0)]
        upscale: f32,
        /// Camera speed in m/s along the view (with a slow yaw), so reuse
        /// of the previous frame is measured with real motion. 0 = static.
        #[arg(long = "move", default_value_t = 6.0)]
        move_speed: f32,
        /// World light as lighting_set JSON, or "stylised" (default: the
        /// classic light, which runs no bloom pass).
        #[arg(long)]
        lighting: Option<String>,
    },
    /// How fast this machine draws the game, for any GPU (also Macs without
    /// GPU timers, like GitHub's): frame time, frames a second, the
    /// resolution that holds 60 fps and the time per pass. No window.
    Speed(speed::SpeedArgs),
    /// Compare `cubiq speed` results: every before file against every after
    /// file, best run of each.
    SpeedCompare(speed::CompareArgs),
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
        /// with `cubiq new`): sets the projects folder to its parent and
        /// opens it. Replaces --projects-root and --open.
        #[arg(long, conflicts_with_all = ["projects_root", "open"])]
        project: Option<PathBuf>,
        /// Serve without the GPU renderer (no render_* tools work; queries
        /// and edits still do).
        #[arg(long)]
        no_render: bool,
        /// Serve over Streamable HTTP at http://<addr>/mcp instead of stdin
        /// and stdout, so several agents can work on one project at once
        /// (each connection joins with its own name: team_join). Loopback
        /// only, e.g. 127.0.0.1:7878.
        #[arg(long)]
        http: Option<std::net::SocketAddr>,
    },
    /// Call one MCP tool from a shell, without an MCP client: prints the
    /// tool's answer as JSON (exit code 1 when the tool reports an error).
    /// `cubiq tool --list` lists the tools; `cubiq tool guide` prints the
    /// agent guide.
    Tool {
        /// The tool's name (`world_info`, `edit`, `play_start`...), or
        /// `guide` for the agent guide (voxel://guide).
        #[arg(required_unless_present = "list")]
        name: Option<String>,
        /// The tool's arguments as JSON (default `{}`); `-` reads them
        /// from stdin.
        #[arg(default_value = "{}")]
        args: String,
        /// List the tools with one line each.
        #[arg(long)]
        list: bool,
        /// The game project folder (default: the current folder, when it
        /// is one).
        #[arg(long)]
        project: Option<PathBuf>,
        /// Name recorded in each world's journal for this call's edits.
        #[arg(long, default_value = "claude")]
        author: String,
        /// Without the GPU renderer (render_* tools then refuse).
        #[arg(long)]
        no_render: bool,
    },
    /// The editor: build a project's world by hand, alongside AI agents.
    Edit(editor::EditArgs),
    /// Go/no-go check for moving voxel objects: frame cost with 0 to 4096
    /// spinning objects in view.
    BenchObjects(objects_bench::ObjectsBenchArgs),
    /// How fast this machine draws a town whose houses all fall within a
    /// few seconds (`game.collapse`). No window.
    BenchCollapse(collapse_bench::CollapseBenchArgs),
    /// Does the game run without a stumble here? Walks, looks round, rides,
    /// digs, meets people and sees explosions in each scene with automatic
    /// sharpness, and counts the pictures too late for a 60 Hz screen. No
    /// window.
    Steady(steady::SteadyArgs),
    /// Dedicated game server: players join with `cubiq play --join`, or
    /// from the game's own menu. Serves a project or a packaged game.
    Serve(game_cli::ServeArgs),
    /// Headless players that walk around a server (network and load tests).
    Bots(game_cli::BotsArgs),
    /// Bots play every world of a game to the end and every saved play
    /// test: PASS/FAIL table, exit code 1 when something fails.
    Check(check_cli::CheckArgs),
    /// After a git merge of two branches that both made materials (every new
    /// model does): give the other branch's clashing ones free numbers and
    /// save its prefabs and worlds with them. Run it in the middle of the
    /// merge, with materials.toml in conflict, or after committing it.
    MergeMaterials(MergeMaterialsArgs),
    /// For work on the engine itself: list what games rely on (files,
    /// scripts, built-in names, MCP tools), or check that nothing an older
    /// engine had is gone.
    Contract(contract_cli::ContractArgs),
    /// Make or refresh a sound library's index (cubiq-sounds.tsv) so Hum
    /// takes can play its recordings: ids, licences, lengths, tags and
    /// measures of every WAV, OGG and FLAC file under the folder.
    SoundIndex(SoundIndexArgs),
    /// Download the Cubiq sound library (about 11,000 real CC0 and CC-BY
    /// recordings) into ~/.voxel/sounds; every game then makes sounds from
    /// words with it (MCP: sound_library {"install": true}).
    SoundInstall(SoundInstallArgs),
    /// Judge sounds and animations an agent put up: opens the review page
    /// in the browser and keeps the answers for the agent.
    Review(review_cli::ReviewArgs),
    /// Play a game as a text stream, for AI players without MCP: writes
    /// what the player perceives, reads one turn per line (JSON, like
    /// {"go_to": "B"}), writes again. No window or GPU needed.
    AiPlay(ai_play_cli::AiPlayArgs),
    /// Start a new game project: world, starter script, CLAUDE.md and the
    /// MCP settings Claude Code needs.
    New(new_game::NewArgs),
    /// Play a game project the way players will: no editor, just the game.
    /// WASD walk, Space jump, Shift run, hold the right mouse button to
    /// look, Esc quits.
    Play(player::PlayArgs),
    /// Package a game project for players (a Mac .app, zipped).
    Package(package::PackageArgs),
    /// Print ready-to-paste MCP settings for Claude Code and Claude Desktop.
    McpConfig(dist::McpConfigArgs),
    /// Check this machine (GPU, projects folder, scripting) and print the
    /// MCP settings.
    Doctor(dist::DoctorArgs),
    /// Which game controllers this computer sees, and what is pressed on
    /// them, in words.
    Pads {
        /// How long to watch.
        #[arg(long, default_value_t = 20.0)]
        seconds: f64,
    },
    /// The agent benchmark: game-making tasks with automatic scores
    /// (list, prompt, setup, score, replay).
    AgentBench(agent_bench_cli::AgentBenchArgs),
    /// A project's games as training environments (reset, step,
    /// observation, reward) over JSON lines, several at once, as fast as
    /// the machine runs.
    Gym(gym_cli::GymArgs),
}

#[derive(Args, Debug, Clone)]
pub struct CpuFramesArgs {
    /// Seconds per scenario.
    #[arg(long, default_value_t = 12.0)]
    pub seconds: f64,
    /// Run one scenario only: walk6, walk20, walk60, teleport, edit, scene.
    #[arg(long)]
    pub only: Option<String>,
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

fn clay_cli(args: &[String]) -> i32 {
    match voxel_api::session::clay::command(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cubiq clay: {e}");
            2
        }
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // A packaged game (`cubiq package`) starts straight into the game.
    if player::for_the_game(&std::env::args_os().skip(1).collect::<Vec<_>>())
        && let Some(game) = player::bundled_game()
    {
        std::process::exit(player::run_bundled(&game));
    }
    let cli = Cli::parse();
    let code = match cli.command.unwrap_or(Command::Run) {
        Command::Run => app::run(cli.common, None),
        Command::Edit(a) => editor::run(cli.common, a),
        Command::BenchObjects(a) => objects_bench::run(&cli.common, &a),
        Command::Steady(a) => steady::run(&cli.common, &a),
        Command::BenchCollapse(a) => collapse_bench::run(&cli.common, &a),
        Command::Serve(a) => game_cli::serve(&a),
        Command::Bots(a) => game_cli::bots(&a),
        Command::Check(a) => check_cli::check(&a),
        Command::MergeMaterials(a) => merge_materials(&a),
        Command::Contract(a) => contract_cli::run(&a),
        Command::SoundIndex(a) => sound_index(&a),
        Command::SoundInstall(a) => sound_install(&a),
        Command::Review(a) => review_cli::run(&a),
        Command::AiPlay(a) => ai_play_cli::run(&a),
        Command::New(a) => new_game::run(&a),
        Command::Play(a) => player::run(cli.common, &a),
        Command::Package(a) => package::run(&a),
        Command::McpConfig(a) => dist::mcp_config(&a),
        Command::Doctor(a) => dist::doctor(&a),
        Command::Pads { seconds } => pads::watch(seconds),
        Command::AgentBench(a) => agent_bench_cli::run(&a),
        Command::Gym(a) => gym_cli::run(&a),
        Command::Bench(b) if b.headless => headless::bench(&cli.common, &b),
        Command::Bench(b) => app::run(cli.common, Some(b)),
        Command::Speed(a) => speed::run(&cli.common, &a),
        Command::SpeedCompare(a) => speed::compare(&a),
        Command::Cpuframes(a) => cpuframes::run(&cli.common, &a),
        Command::Selftest { image } => headless::selftest(&cli.common, image.as_deref()),
        Command::Film(a) => film_cli::run(&cli.common, &a),
        Command::Clay { args } => clay_cli(&args),
        Command::Screenshot {
            path,
            width,
            height,
            view,
            frames,
            yaw,
            pitch,
            at,
            upscale,
            lighting,
        } => headless::screenshot(
            &cli.common,
            &path,
            (width, height, upscale),
            view,
            frames,
            (yaw, pitch),
            (at, lighting.as_deref()),
        ),
        Command::Stepstats {
            rise,
            width,
            height,
            yaw,
            pitch,
        } => headless::stepstats(&cli.common, (width, height), (yaw, pitch), rise),
        Command::Profile {
            scenes,
            width,
            height,
            frames,
            views,
            upscale,
            move_speed,
            lighting,
        } => {
            let scenes = scenes.unwrap_or_else(|| Scene::ALL.to_vec());
            headless::profile(
                &cli.common,
                &scenes,
                (width, height),
                (frames, views),
                upscale,
                move_speed,
                lighting.as_deref(),
            )
        }
        Command::Tool {
            name,
            args,
            list,
            project,
            author,
            no_render,
        } => tool(&cli.common, name, &args, list, project, author, no_render),
        Command::Mcp {
            projects_root,
            author,
            open,
            project,
            no_render,
            http,
        } => {
            let (projects_root, open) = match project {
                Some(p) => match one_project(&p) {
                    Ok((root, name)) => (Some(root), Some(name)),
                    Err(e) => {
                        eprintln!("cubiq mcp: {e}");
                        std::process::exit(2);
                    }
                },
                None => (projects_root, open),
            };
            mcp(&cli.common, projects_root, author, open, no_render, http)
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
            "{} is not a game project (no {}); make one with `cubiq new <name>`",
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

/// `cubiq tool`: one MCP request in this process (see
/// [`voxel_mcp::request`]).
fn tool(common: &Common, name: Option<String>, args: &str, list: bool, project: Option<PathBuf>, author: String, no_render: bool) -> i32 {
    let project = project.or_else(|| {
        std::env::current_dir()
            .ok()
            .filter(|d| d.join(voxel_project::project::MANIFEST_FILE).exists())
    });
    let (root, open) = match &project {
        Some(p) => match one_project(p) {
            Ok((root, name)) => (Some(root), Some(name)),
            Err(e) => {
                eprintln!("cubiq tool: {e}");
                return 2;
            }
        },
        None => (platform::home_dir().map(|h| h.join("VoxelGames")), None),
    };
    let (method, params) = if list {
        ("tools/list", serde_json::json!({}))
    } else if name.as_deref() == Some("guide") {
        ("resources/read", serde_json::json!({"uri": "voxel://guide"}))
    } else {
        let text = if args == "-" {
            let mut t = String::new();
            if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut t) {
                eprintln!("cubiq tool: reading the arguments from stdin: {e}");
                return 2;
            }
            t
        } else {
            args.to_string()
        };
        let arguments: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v @ serde_json::Value::Object(_)) => v,
            Ok(_) => {
                eprintln!("cubiq tool: the arguments must be a JSON object, like '{{\"name\": \"main\"}}'");
                return 2;
            }
            Err(e) => {
                eprintln!("cubiq tool: the arguments are not JSON: {e}");
                return 2;
            }
        };
        (
            "tools/call",
            serde_json::json!({"name": name.unwrap_or_default(), "arguments": arguments}),
        )
    };
    // Lists and the guide need no GPU.
    let renderer = (!no_render && method == "tools/call").then(|| {
        let settings = common.settings();
        let r: std::sync::Arc<dyn voxel_api::render::WorldRenderer> =
            mcp_render::GpuRenderer::start(settings.clone(), common.pool_scale, common.workers(&settings));
        r
    });
    let opts = voxel_mcp::ServerOptions {
        projects_root: root,
        author,
        open,
        renderer,
        live_view: None,
        engine_exe: std::env::current_exe().ok(),
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cubiq tool: {e}");
            return 2;
        }
    };
    let result = match rt.block_on(voxel_mcp::request(opts, method, params)) {
        Ok(r) => r,
        Err(e) if e.contains("tool not found") => {
            eprintln!("cubiq tool: there is no tool with that name; `cubiq tool --list` lists them");
            return 2;
        }
        Err(e) => {
            eprintln!("cubiq tool: {e}");
            return 2;
        }
    };
    // `cubiq tool ... | head` closes the pipe early: that is fine.
    let print = |text: &str| {
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), "{text}");
    };
    match method {
        "tools/list" => {
            for t in result["tools"].as_array().into_iter().flatten() {
                let desc = t["description"].as_str().unwrap_or("");
                let first = desc.split(". ").next().unwrap_or(desc).trim_end_matches('.');
                print(&format!("{:<24} {first}", t["name"].as_str().unwrap_or("?")));
            }
            0
        }
        "resources/read" => {
            for c in result["contents"].as_array().into_iter().flatten() {
                print(c["text"].as_str().unwrap_or(""));
            }
            0
        }
        _ => {
            let failed = result["isError"].as_bool().unwrap_or(false);
            print(&tool_output(&result));
            i32::from(failed)
        }
    }
}

/// What `cubiq tool` prints for a tool's answer: its structured result
/// when it has one, else its text; pictures as a note (tools that draw
/// also save the picture and give its path).
fn tool_output(result: &serde_json::Value) -> String {
    if let Some(s) = result.get("structuredContent").filter(|v| !v.is_null()) {
        return serde_json::to_string_pretty(s).unwrap_or_default();
    }
    let mut out = Vec::new();
    for c in result["content"].as_array().into_iter().flatten() {
        match c["type"].as_str() {
            Some("text") => {
                let t = c["text"].as_str().unwrap_or("");
                // JSON text is printed pretty.
                out.push(match serde_json::from_str::<serde_json::Value>(t) {
                    Ok(v) if v.is_object() || v.is_array() => serde_json::to_string_pretty(&v).unwrap_or_else(|_| t.to_string()),
                    _ => t.to_string(),
                });
            }
            Some("image") => out.push(format!(
                "(a {} picture, {} bytes as base64)",
                c["mimeType"].as_str().unwrap_or("image"),
                c["data"].as_str().map_or(0, str::len)
            )),
            Some(other) => out.push(format!("({other} content)")),
            None => {}
        }
    }
    out.join("\n")
}

fn mcp(
    common: &Common,
    projects_root: Option<PathBuf>,
    author: String,
    open: Option<String>,
    no_render: bool,
    http: Option<std::net::SocketAddr>,
) -> i32 {
    let root = match projects_root.or_else(|| platform::home_dir().map(|h| h.join("VoxelGames"))) {
        Some(r) => r,
        None => {
            eprintln!("cubiq mcp: no --projects-root given and no home folder is set (HOME, or USERPROFILE on Windows)");
            return 2;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&root) {
        eprintln!("cubiq mcp: cannot create {}: {e}", root.display());
        return 2;
    }
    // Started before the server so the first render does not pay for the
    // GPU context; without a GPU it answers render calls with gpu_unavailable.
    let renderer = (!no_render).then(|| {
        let settings = common.settings();
        let r: std::sync::Arc<dyn voxel_api::render::WorldRenderer> =
            mcp_render::GpuRenderer::start(settings.clone(), common.pool_scale, common.workers(&settings));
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
            eprintln!("cubiq mcp: {e}");
            return 2;
        }
    };
    if let Some(addr) = http {
        return rt.block_on(async move {
            let (server, _thread) = voxel_mcp::VoxelServer::new(opts);
            let stop = tokio_util::sync::CancellationToken::new();
            match voxel_mcp::serve_http(server, addr, stop.clone()).await {
                Ok((bound, task)) => {
                    // stdout carries nothing else here: say where to connect.
                    println!("cubiq mcp: serving http://{bound}/mcp (Ctrl+C stops)");
                    let _ = tokio::signal::ctrl_c().await;
                    stop.cancel();
                    let _ = task.await;
                    0
                }
                Err(e) => {
                    eprintln!("cubiq mcp: cannot listen on {addr}: {e}");
                    2
                }
            }
        });
    }
    match rt.block_on(voxel_mcp::serve_stdio(opts)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cubiq mcp: {e}");
            1
        }
    }
}

impl Common {
    /// Settings for tools that must stay comparable: dynamic resolution is
    /// only on when asked for with `--dynres`.
    pub fn settings(&self) -> Settings {
        let mut s = Settings::preset(self.preset);
        s.dynamic_res = self.dynres && !self.no_dynres;
        self.apply_dynres_tuning(&mut s);
        if let Some(q) = self.gi {
            s.gi_quality = q.min(2);
        }
        if self.no_see_through {
            s.see_through = false;
        }
        if let Some(n) = self.textures {
            s.texture_size = n;
        }
        if let Some(q) = self.round {
            s.round_light = q.min(2);
        }
        if let Some(q) = self.strands {
            s.strand_quality = q.min(2);
        }
        if let Some(w) = self.effects_work {
            s.effects_work = w.clamp(0.5, 100.0);
        }
        s
    }

    fn apply_dynres_tuning(&self, s: &mut Settings) {
        if let Some(t) = self.dynres_target {
            s.dynamic_target_ms = t.clamp(2.0, 250.0);
        }
        if let Some(v) = self.dynres_min {
            s.dynamic_floor = v.clamp(0.1, 1.0);
        }
        if let Some(v) = self.dynres_max {
            s.dynamic_ceil = v.clamp(1.0, 2.0);
        }
    }

    /// Settings for the viewer: dynamic resolution on unless `--no-dynres`
    /// (a bench run follows `settings()` instead).
    pub fn viewer_settings(&self, bench: bool) -> Settings {
        let mut s = self.settings();
        if !bench {
            s.dynamic_res = !self.no_dynres;
        }
        s
    }

    pub fn workers(&self, settings: &Settings) -> usize {
        if self.workers > 0 {
            return self.workers as usize;
        }
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        settings.resolved_workers(cores)
    }
}
