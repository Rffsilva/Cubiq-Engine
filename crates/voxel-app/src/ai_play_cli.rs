//! `cubiq ai-play [project]`: play a game as a text stream, for AI players
//! that do not speak MCP (any program that reads and writes lines). The
//! game writes what the player perceives; each line read back is one turn
//! (see [`voxel_mcp::ai_play`]). No window and no GPU.

use std::path::PathBuf;

#[derive(clap::Args, Debug, Clone)]
pub struct AiPlayArgs {
    /// The game project folder (default: the current folder).
    pub project: Option<PathBuf>,
    /// World to play (default: the project's first world).
    #[arg(long)]
    pub world: Option<String>,
    /// Bot players, comma separated; the stream is the first one's
    /// (default "ai"). Steer the others with "others" in a turn.
    #[arg(long, value_delimiter = ',')]
    pub bots: Vec<String>,
    /// text (default; each observation ends with a line `---`) or json
    /// (one object per line).
    #[arg(long, default_value = "text")]
    pub format: String,
    /// Map cells from the player to the map's edge (0 = no map).
    #[arg(long, default_value_t = 10)]
    pub map: u32,
    /// Things farther than this many metres are only counted.
    #[arg(long, default_value_t = 32.0)]
    pub radius: f64,
}

pub fn run(a: &AiPlayArgs) -> i32 {
    let dir = match a.project.clone().or_else(|| std::env::current_dir().ok()) {
        Some(d) => d,
        None => {
            eprintln!("cubiq ai-play: give the project folder");
            return 2;
        }
    };
    let (root, name) = match crate::one_project(&dir) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("cubiq ai-play: {e}");
            return 2;
        }
    };
    let format = match a.format.as_str() {
        "text" => voxel_mcp::play::observe::ObserveFormat::Text,
        "json" => voxel_mcp::play::observe::ObserveFormat::Json,
        other => {
            eprintln!("cubiq ai-play: --format {other}: text or json");
            return 2;
        }
    };
    let look = voxel_mcp::play::observe::ObserveOptions {
        map: a.map,
        radius: a.radius,
        format,
        ..Default::default()
    };
    let opts = voxel_mcp::ServerOptions {
        projects_root: Some(root),
        open: Some(name),
        ..Default::default()
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout();
    match voxel_mcp::ai_play(opts, a.world.clone(), a.bots.clone(), look, &mut input, &mut out) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("cubiq ai-play: {e}");
            2
        }
    }
}
