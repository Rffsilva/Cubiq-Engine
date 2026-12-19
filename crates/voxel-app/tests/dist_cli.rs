//! The set-up and distribution commands of the `cubiq` program: `new`,
//! `mcp-config`, `doctor`, `check` and the help of `play` (`package` is
//! tested in package.rs).

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use voxel_api::{Session, SessionConfig};

fn voxel(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cubiq")).args(args).output().expect("run voxel")
}

fn ok(args: &[&str]) -> String {
    let o = voxel(args);
    assert!(
        o.status.success(),
        "voxel {args:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

/// The error text of a command that must fail.
fn refused(args: &[&str]) -> String {
    let o = voxel(args);
    assert!(!o.status.success(), "voxel {args:?} should have failed");
    String::from_utf8(o.stderr).unwrap()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// What the MCP tool script_check reports: script mistakes, and entities
/// that name a script that does not exist.
fn script_problems(session: &Session, root: &Path) -> Vec<String> {
    let scripts = voxel_script::load_dir(root).unwrap();
    let mut out: Vec<String> = voxel_script::check(&scripts)
        .into_iter()
        .map(|p| format!("{}: {}", p.script, p.message))
        .collect();
    for e in session.entity_list().unwrap() {
        if let Some(name) = e.script.filter(|n| !n.is_empty())
            && !scripts.iter().any(|x| x.name == name)
            && voxel_script::kit::source(&name).is_none()
        {
            out.push(format!("entity {} uses the missing script {name}", e.id));
        }
    }
    out
}

#[test]
fn new_makes_a_valid_project_from_every_template() {
    let d = tempfile::tempdir().unwrap();
    for template in ["coin_hunt", "race", "arena_survival", "parkour", "village", "empty"] {
        let dir = d.path().join(format!("game-{}", template.replace('_', "-")));
        let out = ok(&["new", s(&dir), "--template", template]);
        assert!(out.contains("cubiq play"), "{out}");
        assert!(dir.join(voxel_project::project::MANIFEST_FILE).is_file());

        let mut session = Session::new(SessionConfig { projects_root: None });
        let info = session.project_open(s(&dir)).unwrap();
        assert_eq!(info.default_world.as_deref(), Some("main"), "{template}");
        assert!(info.notes.is_empty(), "{template}: {:?}", info.notes);
        let report = session.project_validate().unwrap();
        assert!(report.ok, "{template}: {:?}", report.issues);
        assert_eq!(session.world_name().unwrap(), "main");

        let entities = session.entity_list().unwrap();
        let scripts = session.script_list().unwrap();
        if template == "empty" {
            // A spawn point and a starter script, no game.
            assert!(entities.iter().any(|e| e.kind == "spawn"), "empty has no spawn point");
            assert_eq!(scripts.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["main"]);
        } else {
            assert!(entities.iter().any(|e| e.kind == "spawn"), "{template} has no spawn point");
            assert!(entities.iter().any(|e| e.name == template), "{template} has no settings entity");
            assert!(scripts.iter().any(|x| x.name == template), "{template} has no game script");
        }
        if template == "village" {
            assert!(out.contains("Quests: village_herbs, village_wolves"), "{out}");
            assert_eq!(session.quest_list().unwrap().len(), 2);
            assert_eq!(session.dialogue_list().unwrap().len(), 3);
        }
        assert_eq!(script_problems(&session, &dir), Vec::<String>::new(), "{template}");
    }
}

#[test]
fn new_takes_a_world_style_and_names_bad_choices() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("hills");
    ok(&[
        "new",
        s(&dir),
        "--template",
        "coin_hunt",
        "--world-style",
        "terrain",
        "--world",
        "level-1",
        "--seed",
        "7",
    ]);
    let mut session = Session::new(SessionConfig { projects_root: None });
    session.project_open(s(&dir)).unwrap();
    let w = session.world_info("test").unwrap();
    assert_eq!((w.name.as_str(), w.generator.as_str(), w.seed), ("level-1", "terrain", 7));
    session.close();

    // Bad choices are refused before anything is written, with the list.
    let e = refused(&["new", s(&d.path().join("a")), "--template", "chess"]);
    assert!(e.contains("coin_hunt") && e.contains("empty"), "{e}");
    assert!(!d.path().join("a").exists());
    let e = refused(&["new", s(&d.path().join("b")), "--world-style", "moon"]);
    assert!(e.contains("--world-style") && e.contains("terrain"), "{e}");
    assert!(!d.path().join("b").exists());
    // A folder that already holds a project is not touched.
    let e = refused(&["new", s(&dir)]);
    assert!(e.contains("not empty"), "{e}");
}

#[test]
fn mcp_config_prints_settings_that_start_this_program() {
    let d = tempfile::tempdir().unwrap();
    let project = d.path().join("my-game");
    ok(&["new", s(&project)]);
    let exe = Path::new(env!("CARGO_BIN_EXE_cubiq")).canonicalize().unwrap();
    let root = d.path().canonicalize().unwrap();

    // Claude Desktop JSON, alone.
    let json: Value = serde_json::from_str(&ok(&["mcp-config", "--json", "--project", s(&project)])).unwrap();
    let server = &json["mcpServers"]["voxel"];
    assert_eq!(server["command"], s(&exe));
    assert!(Path::new(server["command"].as_str().unwrap()).is_absolute());
    assert_eq!(
        server["args"],
        serde_json::json!(["mcp", "--projects-root", s(&root), "--open", "my-game"])
    );

    // Those arguments are ones `cubiq mcp` takes.
    let help = ok(&["mcp", "--help"]);
    for flag in ["--projects-root", "--open", "--author", "--no-render"] {
        assert!(help.contains(flag), "cubiq mcp has no {flag}");
    }

    // Both forms for people, with the same command.
    let text = ok(&["mcp-config", "--project", s(&project)]);
    let line = format!(
        "claude mcp add -s user voxel -- {} mcp --projects-root {} --open my-game",
        s(&exe),
        s(&root)
    );
    assert!(text.contains(&line), "{text}\nwanted: {line}");
    assert!(
        text.contains("\"mcpServers\"") && text.contains("claude_desktop_config.json"),
        "{text}"
    );

    // No project: the server's defaults; a name of one's own.
    let json: Value = serde_json::from_str(&ok(&["mcp-config", "--json", "--name", "games"])).unwrap();
    assert_eq!(json["mcpServers"]["games"]["args"], serde_json::json!(["mcp"]));
    let json: Value = serde_json::from_str(&ok(&["mcp-config", "--json", "--projects-root", s(&root)])).unwrap();
    assert_eq!(
        json["mcpServers"]["voxel"]["args"],
        serde_json::json!(["mcp", "--projects-root", s(&root)])
    );

    let e = refused(&["mcp-config", "--project", s(d.path())]);
    assert!(e.contains("not a game project"), "{e}");
}

#[test]
fn doctor_reports_and_play_explains_itself() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("games");
    // Exit 0 (ready) or 1 (no GPU on this machine): either way a report.
    let o = voxel(&["doctor", "--projects-root", s(&root)]);
    let text = String::from_utf8(o.stdout).unwrap();
    assert!(matches!(o.status.code(), Some(0 | 1)), "{text}");
    for part in [
        "GPU:",
        "[ ok ] Projects folder",
        "[ ok ] Luau scripting",
        "claude mcp add",
        "\"mcpServers\"",
        "Result:",
    ] {
        assert!(text.contains(part), "doctor does not print {part}:\n{text}");
    }
    assert_eq!(o.status.code() == Some(1), text.contains("[FAIL]"), "{text}");

    let help = ok(&["play", "--help"]);
    assert!(help.contains("--world") && help.contains("Esc"), "{help}");
    let e = refused(&["play", s(&d.path().join("nothing"))]);
    assert!(e.contains("cubiq new"), "{e}");
}

#[test]
fn check_lets_bots_play_a_new_game() {
    let d = tempfile::tempdir().unwrap();
    let project = d.path().join("arena");
    ok(&["new", s(&project), "--template", "arena_survival", "--seed", "1"]);
    let json = d.path().join("result.json");
    let out = ok(&["check", s(&project), "--json", s(&json)]);
    assert!(out.contains("PASS"), "{out}");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(v["passed"], true, "{v}");
    // No project there: exit code 2, not a FAIL table.
    let o = voxel(&["check", s(&d.path().join("nothing"))]);
    assert_eq!(o.status.code(), Some(2));
}

/// `cubiq tool` calls one MCP tool from a shell, no MCP client needed.
#[test]
fn tool_calls_one_mcp_tool_from_the_shell() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("shell-game");
    ok(&["new", s(&dir), "--world-style", "flat", "--no-git"]);
    let list = ok(&["tool", "--list", "--project", s(&dir)]);
    assert!(list.lines().any(|l| l.starts_with("world_info ")), "{list}");
    let info: Value = serde_json::from_str(&ok(&["tool", "world_info", "{}", "--project", s(&dir), "--no-render"])).unwrap();
    assert_eq!(info["name"], "main", "{info}");
    let guide = ok(&["tool", "guide", "--project", s(&dir)]);
    assert!(guide.contains("## Start here"));
    // A tool's own error: exit code 1, the error in the output.
    let o = voxel(&["tool", "world_open", "{\"name\": \"nope\"}", "--project", s(&dir), "--no-render"]);
    assert_eq!(o.status.code(), Some(1), "{}", String::from_utf8_lossy(&o.stdout));
    assert!(refused(&["tool", "no_such_tool", "--project", s(&dir), "--no-render"]).contains("--list"));
    assert!(refused(&["tool", "world_info", "[1]", "--project", s(&dir)]).contains("JSON object"));
}
