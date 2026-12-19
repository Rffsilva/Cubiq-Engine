//! Game servers (`cubiq serve`, Play in the editor) give `game.ask` a live
//! brain when the project's npc_ai.toml asks for Claude and the machine
//! has Anthropic credentials. Without them characters answer with their
//! rules and fallback lines, and the console says why.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use voxel_script::brain::{NpcAi, Provider, set_live_brain};

/// Install the live brain once per process, if the project wants one.
pub fn install(project: &Path) {
    static DONE: OnceLock<()> = OnceLock::new();
    let wants = matches!(NpcAi::load(project), Ok(Some(ai)) if ai.provider == Provider::Claude);
    if !wants {
        return;
    }
    DONE.get_or_init(|| match voxel_brain::ClaudeBrain::from_env() {
        Ok(b) => {
            set_live_brain(Some(Arc::new(b)));
            println!("npc_ai: characters answer with Claude (budget in npc_ai.toml)");
        }
        Err(e) => eprintln!("npc_ai: {e}; characters use their rule and fallback lines"),
    });
}
