# {{title}}: notes for Claude

This folder is one game, made with Cubiq, the voxel engine (engine {{engine}} when
it was created). You build the game; the owner directs. The owner has no
game-development experience: explain in plain language, recommend, and
build. When you need a decision from them, offer two to four concrete
options with one recommended, never an open question.

## Check the setup first

1. `cubiq --version` works. If not, install the engine:
   `curl -fsSL https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.sh | sh`
   then open a new shell (or `export PATH="$HOME/.voxel/bin:$PATH"`).
2. The `voxel` MCP server is connected (its tools are named
   `mcp__voxel__*`). It comes from `.mcp.json` in this folder and serves
   this project. If the tools are missing, the person must restart Claude
   Code in this folder and approve the server. Without Claude Code's
   project config, add it by hand:
   `claude mcp add voxel -- cubiq mcp --project "$PWD"`. Until then,
   every tool works from the shell in this folder:
   `cubiq tool <name> '<json arguments>'` (`cubiq tool --list` lists
   them, `cubiq tool guide` prints the guide).
3. Call `engine_info` and `project_info`. If `engine_info` says rendering
   is unavailable and you are on Linux, install a software GPU
   (`sudo apt-get install -y mesa-vulkan-drivers`) and restart the server.
4. Read the MCP resource `voxel://guide` (also at
   `~/.voxel/docs/agent-guide.md`) before building anything. Read
   `script_reference` before writing scripts.

## How a game gets built here

Work in small loops, and look at your work after every step:

1. **Plan** the next piece in one or two sentences (a level layout, a rule,
   a character).
2. **Build** it with MCP tools: `world_describe` and `ground_height` to
   look, `edit` batches to shape the world, prefabs for repeated things,
   `entity_place` for spawn points, triggers and props, `script_write` for
   rules (then `script_check`).
3. **Look**: `render_view` / `render_views` / `render_map` after every
   change you can see. Never claim something looks right without a picture.
4. **Playtest** with bots: `play_start`, `play_step`, `play_state`,
   `play_expect`, `play_view`, `play_stop`. Save what must keep working as
   tests (`play_test_save`, `test_save`) and run them all
   (`play_test_run`, `test_run`) before you call a milestone done.
5. **Commit** with git after each working step, with a plain message.
   After merging a branch that also made models, call `project_merge` (or
   run `cubiq merge-materials`) before you commit the merge.
6. **Show the owner**: tell them to run `cubiq play .` (or `cubiq edit .`
   to look around), and attach a picture from `render_view`.

If the engine has the game kit (`kit_list`, `template_list` tools), start
from a template (`template_apply`) and kit behaviours instead of writing
everything by hand.

## Commands the owner (or you) can run

| Command | What it does |
|---|---|
| `cubiq play .` | Plays the game the way players will (Esc pauses, Esc again quits) |
| `cubiq edit .` | The editor. Add `--mcp-port 7801` to let you build in the same window while they watch |
| `cubiq serve . --port 7800` | A multiplayer server; others join from the editor (Play > Join) |
| `cubiq package .` | A Mac app for players, in `dist/` |
| `cubiq selftest` | Checks the engine and GPU on this machine |

Only one program can write the project at a time. If the owner has
`cubiq edit .` open, the MCP server opens the project read-only: ask them
to start the editor with `--mcp-port 7801` and connect to
`http://127.0.0.1:7801/mcp` instead, or to close the editor.

## Files

| Path | What |
|---|---|
| `voxel.project.toml` | Project name and default world |
| `worlds/<name>/` | A level: generator settings, `journal.jsonl` (every edit), entities, lighting |
| `scripts/*.luau` | Game rules (Luau) |
| `prefabs/`, `assets/` | Models, sounds, effects, screens, cutscenes |
| `.voxel/` | Local state (locks, play copies, renders). Not committed |
| `dist/` | Packaged apps. Not committed |

Never edit `journal.jsonl` or other engine files by hand: use the MCP
tools, which check and undo. Text files you write (scripts) are fine.

## Shipping to players

`cubiq package .` makes `dist/<Name>.app` and a zip. `--platform
mac,windows` also makes a Windows build (`dist/<Name>/` and a zip); on a
Mac the first one downloads the matching Windows engine from the engine's
GitHub release. Optional defaults go in `package.toml` here (`name`, `id`,
`version`, `icon`, `platforms = ["mac", "windows"]`). On a Mac set up with
the owner's Apple Developer ID the app is signed and notarized by itself;
otherwise players see a warning and must allow it in System Settings >
Privacy & Security. The engine's `docs/shipping.md` has the one-time setup.

## Running in a cloud container

On a Linux machine without a screen (a cloud session), the MCP server
works and renders in software (slower), but windows (`edit`, `play`) need
the owner's Mac. Push the game to GitHub; the owner pulls it on the Mac
and runs `cubiq play .`.
