//! `game.ask`: rule replies, fallback lines, the live brain and the
//! budget, on a real game server core. One test, because the live brain
//! is per process.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::core::{LogLine, ServerCore};
use voxel_script::brain::{CannedBrain, NpcAi, Provider, set_live_brain};
use voxel_script::{Script, ScriptRules, check};

const PATIENT: std::time::Duration = std::time::Duration::from_secs(20);

const SCRIPT: &str = r#"
local qs = {"hi there", "where are the coins?", "and the well?", "tell me a joke"}
for i, q in qs do
  game.after(i * 0.5, function()
    game.ask("baker", 7, q, function(reply, info)
      game.log("ANSWER", q, "=", reply, "|", info.source, "|", info.reason, "|", info.tokens_out)
    end)
  end)
end
"#;

fn server(dir: &Path, ai: &NpcAi) -> ServerCore {
    let src = (0..).map(|i| dir.join(format!("src{i}"))).find(|p| !p.exists()).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(src.clone()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let root = src.join("g");
    std::fs::write(root.join("npc_ai.toml"), ai.to_toml()).unwrap();
    let scripts = vec![Script {
        name: "s".into(),
        source: SCRIPT.into(),
    }];
    assert_eq!(check(&scripts), Vec::new(), "the checker knows game.ask");
    let mut core = ServerCore::new(&dir.join(format!("game{}", src.display().to_string().len())), &world, files, "t").unwrap();
    core.rules = Some(Box::new(
        ScriptRules::new(scripts)
            .unwrap()
            .with_tick_budget(PATIENT)
            .with_project_root(&root),
    ));
    core
}

fn answers(core: &mut ServerCore) -> Vec<String> {
    for _ in 0..120 {
        core.tick();
    }
    let mut out = Vec::new();
    for l in core.log.drain(..) {
        match l {
            LogLine::Info(s) if s.contains("ANSWER") => out.push(s),
            LogLine::Error(e) => panic!("script error: {e}"),
            _ => {}
        }
    }
    out
}

#[test]
fn rules_fallbacks_live_brain_and_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ai = NpcAi::example();
    ai.persona.get_mut("baker").unwrap().memory = 2;

    // Rules only: the greeting matches a rule, the rest get fallback lines in turn.
    let a = answers(&mut server(tmp.path(), &ai));
    assert_eq!(a.len(), 4, "{a:#?}");
    assert!(a[0].contains("Hello, dear! Fresh bread today. | rules"), "{a:#?}");
    assert!(
        a[1].contains("Mm? Sorry, the oven needs me. | fallback | provider is rules"),
        "{a:#?}"
    );
    assert!(a[2].contains("Ask me again later"), "{a:#?}");

    // Claude wanted but no live brain in this process: fallback, saying why.
    ai.provider = Provider::Claude;
    let a = answers(&mut server(tmp.path(), &ai));
    assert!(a[1].contains("no live AI here"), "{a:#?}");

    // A live brain: answers from it, with memory of earlier exchanges,
    // until the per-minute budget runs out.
    ai.calls_per_minute = 2;
    let brain = Arc::new(CannedBrain::new(&["In the cave, dear.", "Middle of the village."]));
    set_live_brain(Some(brain.clone()));
    let a = answers(&mut server(tmp.path(), &ai));
    set_live_brain(None);
    assert!(a[0].contains("| rules"), "{a:#?}");
    assert!(a[1].contains("In the cave, dear. | ai"), "{a:#?}");
    assert!(a[2].contains("Middle of the village. | ai"), "{a:#?}");
    assert!(a[3].contains("| fallback | budget: 2 model calls a minute"), "{a:#?}");
    let sent = brain.sent.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].system.contains("Mira, the village baker"));
    assert!(sent[0].system.contains("Three coins are hidden"));
    // Memory keeps 2 exchanges: the rule greeting and the first answer.
    assert_eq!(sent[1].history.len(), 2, "{:?}", sent[1].history);
    assert_eq!(sent[1].history[1].1, "In the cave, dear.");
}
