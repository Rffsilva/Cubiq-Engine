# AGENTS.md: working on this repository

For AI coding agents (and people) changing the engine's own code. If you
are here to **make a game** with the engine, you want the "For AI agents"
section of [README.md](README.md) and the agent guide
[crates/voxel-mcp/src/guide.md](crates/voxel-mcp/src/guide.md) instead.

## What this is

A voxel game engine in Rust (edition 2024, wgpu 31, egui 0.38, Luau via
mlua) whose owner has no game-dev experience and makes games entirely
through AI agents over MCP. One program, `cubiq` (crate `voxel-app`; `voxel` is its old name and still works), is
the editor, the game, the MCP server and the tools.

## AI first

Cubiq's goal is to be the best game engine for AI: AI agents make the
games, and AI can play them. Agents are the users the engine is built
for; support for people (the editor, windows, buttons) is optional and
comes after. When choosing between designs, pick the one an agent can
use and check best: typed commands with clear errors, text and numbers
an agent can read (not only pictures), deterministic results, and
everything a player can perceive also available as words (see
`play_observe` and `play_turn`, and `cubiq ai-play` for AI players
without MCP).

## The MCP-first rule

Every feature must be fully usable by an agent through MCP tools; the
editor's buttons and the command line come second and call the same
commands. For a new feature:

1. Put the logic in `voxel-api` as a `Session` command: typed arguments,
   checked against limits, errors (`ApiError`) that name the `field` at
   fault and give a `hint` saying how to fix it.
2. Expose it in `crates/voxel-mcp`: a `*_tools.rs` file with its own
   `#[tool_router(router = ..._router)]`, a `mod` line in `lib.rs`, and
   the router added to the sum in `tools.rs`.
3. Describe it in `crates/voxel-mcp/src/guide.md` (served to agents as
   `voxel://guide`): what it is for and when to use it, not only its name.
4. Test it over MCP (`crates/voxel-mcp/tests/`), then add the editor UI or
   CLI on top if a person needs it.

## Build

```sh
export CARGO_INCREMENTAL=0                      # always: incremental data fills the disk
cargo build -p voxel-app                        # debug build: target/debug/voxel
cargo build --release -p voxel-app              # what users run: target/release/cubiq
./scripts/install-from-source.sh                            # release build + `cubiq` on PATH (users)
```

- Rust 1.94 or newer. Build only the crates you need with `-p`; a full
  debug `target/` is many GB and the debug `cubiq` binary is about 900 MB.
- macOS: if linking fails with "tapi error ... unknown architecture
  arm64e.x1-macos" (the macOS 27 SDK), build with the 26.x SDK:
  `export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk`.
  `scripts/install-from-source.sh` does this retry by itself.

## Test and check

Before a change is done, all of these pass:

```sh
cargo fmt --all -- --check
cargo clippy -p <crates you touched> --all-targets -- -D warnings
cargo test -p <crates you touched>
```

CI (`.github/workflows/ci.yml`) runs the same on everything
(`cargo clippy --all-targets -- -D warnings`, `cargo test --all`), plus on
a software GPU:

```sh
WGPU_BACKEND=vulkan cargo run --release -p voxel-app -- selftest            # GPU output against the CPU reference
WGPU_BACKEND=vulkan cargo test -p voxel-app --test mcp_render -- --ignored  # MCP render tools; needs a GPU
```

Useful single suites: `cargo test -p voxel-api`, `cargo test -p voxel-mcp`,
`cargo test -p voxel-app --test dist_cli` (the `new`, `package`,
`mcp-config` and `doctor` commands).

Bots play the games: `cubiq check <project>` plays every world of a
project to its win and every saved play test (exit 0 = all passed).
`scripts/bot-farm.sh [voxel] [out]` makes a fresh game from every
starter template (two seeds each) and checks it, plus every game in
`examples/games`; `.github/workflows/bot-farm.yml` runs it nightly on
Linux and macOS and opens an issue when a game breaks. Run the farm after
changing the sim, scripting, kit behaviours, templates or `game_check`.
The agent benchmark scores how well an AI makes games with the engine:
`cubiq agent-bench replay` replays each task's reference solution
(`crates/voxel-mcp/agent-bench/`) and must score full marks (CI runs it);
`scripts/agent-bench.sh` runs a live agent on every task. When you change
a tool's answer, a template or the guide, run the replay; when you add a
feature an agent should use, consider a task for it.
Games made with older releases have to keep working
(`docs/compatibility.md`). `cargo test -p voxel-mcp --test contract` fails
when a file field, script function, built-in name or tool argument that
the last release had is gone or stricter; `cargo test -p voxel-script
--test kept_games` opens real old projects and saves; `scripts/old-games.sh`
plays the starter games of every older release and the studio's games
(every night, and before a release is published). Never make these pass by
editing `compat/`: keep the old way working beside the new one.
`examples/games` holds three small games built only through MCP tools
(coin hunt, arena, quest village); keep them passing.
`examples/demos/breakers-yard` shows what blows break and what never
breaks: `cubiq play examples/demos/breakers-yard`.
`examples/demos/contraptions` shows joints, vehicles and ragdolls
(solver: `crates/voxel-sim/src/solver.rs`; try one with `physics_test`).

New behaviour needs new tests. Prefer tests through the public surface: a
`Session` call, an MCP tool call, or the `cubiq` program.

Changing the renderer? The workflow "Speed on an M1" times your pull
request against its base on a real M1 and puts a table in the run's summary
(`cubiq speed`, see "Measuring on a real M1" in `docs/engine.md`). The
minimum spec is an M1 at 60 fps, so read it before you merge.

## Running the editor and the game without a screen (Linux)

Cloud machines have no display and no GPU. Install a virtual display and
the software Vulkan renderer (lavapipe) once:

```sh
sudo apt-get install -y xvfb mesa-vulkan-drivers
```

Then run the windowed commands under `xvfb-run`, small, and let them save
a picture of the window and quit:

```sh
V=target/debug/voxel
$V new /tmp/demo --template coin_hunt
WGPU_BACKEND=vulkan xvfb-run -a -s "-screen 0 1600x1000x24" \
  $V edit /tmp/demo --windowed --pool-scale 0.25 --capture /tmp/editor.png --capture-after 10
WGPU_BACKEND=vulkan xvfb-run -a -s "-screen 0 1600x1000x24" \
  $V play /tmp/demo --windowed --pool-scale 0.25 --capture /tmp/play.png --capture-after 25
```

Look at the PNG to see what the window showed. `--pool-scale 0.25` keeps
the world pools inside lavapipe's limits; frame times on a software GPU
say nothing about real speed. No window needed at all for: `cubiq mcp`
(its `render_view` tools draw offscreen), `cubiq screenshot out.png`,
`cubiq selftest`, `cubiq bench --headless --quick`, and
`cubiq doctor`, which says which GPU is in use.

## Crate map

| Crate | Owns |
|---|---|
| `voxel-app` | The `cubiq` program: CLI (`src/main.rs`), editor (`src/editor/`), viewer, benchmark, `new`/`play`/`package`/`mcp-config`/`doctor` (`src/dist.rs`), `serve`/`bots` (`src/game_cli.rs`) |
| `voxel-mcp` | The MCP server: one `*_tools.rs` per area, the agent guide (`src/guide.md`) |
| `voxel-api` | The command layer everything goes through: `Session`, validation, undo journal, templates (`src/templates.rs`), packaging (`src/dist.rs`) |
| `voxel-project` | The project folder on disk: manifest (`voxel.project.toml`), worlds, journal, lock, atomic saves |
| `voxel-script` | Luau game scripts: sandbox, the `game.` API (`src/api.md`), the game kit behaviours |
| `voxel-net` | Game server and predicting clients; the wire protocol (`src/proto.rs`, bump `VERSION` when it changes) |
| `voxel-sim` | Game simulation: entities, fixed tick, character controller, voxel collision |
| `voxel-core` | Coordinates, byte formats, materials, presets, pool allocators |
| `voxel-gen` | World generators and the chunk builder; `src/places/` puts villages, roads, rivers and dungeons into the land by rules (integer hashing and plain float arithmetic only, so every computer gets the same world) |
| `voxel-stream` | Clipmap streaming: workers, priorities, uploads, eviction |
| `voxel-render` | wgpu device, GPU pools, WGSL shaders, frame passes |
| `voxel-trace-cpu` | CPU reference tracer the GPU is tested against |
| `voxel-mesh` | glTF/GLB/OBJ import and voxelizing |
| `voxel-anim` | Rigs, clips and the character state machine |
| `voxel-kata` | Kata, the animation language: parser and player, the "eyes" that describe movement in words, the BVH matcher and comparison, ready moves (`src/moves/*.kata`), reference (`src/LANGUAGE.md`); depends on no other crate; `kata` binary |
| `voxel-flare` | Flare, the language for drawn effects: parser, player (shapes for a camera at a moment), report in words, ready effects and sets, reference (`src/LANGUAGE.md`); depends on no renderer. `voxel_api::flare_run` runs them in a moving world for every viewer; `game.flare` and `voxel-net/src/flares.rs` tell who starts what |
| `voxel-glass` | Glass, the language for game screens: parser, layout, looks (`looks/*.look`), ready screens (`screens/*.glass`), focus and clicks, a checker for what makes a screen hard to use, and a painter without a GPU; reference `src/LANGUAGE.md`; depends on no renderer. `voxel_egui::glass` (`glass.wgsl`) draws the same shapes on the GPU: change both painters together |
| `voxel-audio` | Sounds, 3D mixer with occlusion |
| `voxel-fx` | Particle effects |
| `voxel-cutscene` | Camera cutscenes |
| `voxel-api/src/film` | Films: a scene file with actors (Clay body, Kata movement), cloth simulation, drawn effects, camera, sound; drawn by `cubiq film` and `film_look` |
| `voxel-ui` | Game screens (HUD, menus) |
| `voxel-clay` | Clay, the 3D model language: text to model, report, drawing, copies of model files (no engine code in it) |
| `voxel-grain` | Grain, the surface texture language: text to a repeating picture with relief, report, the built-in textures (no engine code in it) |
| `voxel-human` | Real people from words: MakeHuman's CC0 base (packed by `tools/pack.py`), shape changes, joints, skin weights, checks against real adults; `human` binary (no engine code in it). Clay's `person` line uses it |
| `voxel-real` | Real things from words: 2,140 free (CC0) models with small pictures (`data/things.bin`, sources in `data/README.md`, packed by `tools/pack.py`), found by name or words. Clay's `real` line uses it |
| `voxel-animal` | Real animals from words: 25 bodies made from CC0 models (sources in `data/README.md`, packed by `tools/pack.py`), joints, skin weights, proportions, poses as text (`data/poses.txt`). Clay's `animal` line uses it; its kinds and coats are Clay text (`voxel-clay/src/kit/animals.clay`) |
| `voxel-library` | The starter library: props, characters, sounds and effects made from code (no outside art) |
| `voxel-net/src/pad.rs` | Game controllers: buttons, defaults, `game.set_pad`, and the reader that turns a held controller into play; the window (`voxel-app/src/pads.rs` reads real ones) and bots (`play_step` `pad`) both use it |
| `voxel-egui` | egui painter for the pinned wgpu, winit input glue |

Docs: `docs/editor.md` (the editor, for people), `docs/engine.md`
(renderer internals and the benchmark), `crates/voxel-mcp/README.md`.

## Conventions

- `CARGO_INCREMENTAL=0` for every cargo command.
- Never force-push, never rewrite pushed history, never push to `main`
  without being asked. Work on a branch; commit with a clear message.
- Do not change GitHub settings or the repository's visibility.
- Small additive changes to shared registration files (`mod` lines, router
  sums, enum variants, match arms); new code in new files. Several agents
  often work on the repository at once.
- Formatting is `rustfmt.toml` (140 columns). No clippy warnings.
- wgpu is pinned exactly (`Cargo.toml`); do not upgrade it in passing.
- Errors are for the reader who has to fix them: say which argument, what
  is wrong, and what to do instead. Plain words, no jargon; the owner is
  not a game developer.
- Scripts are deterministic (no clock, no files); game state changes go
  through the journal so undo, replay and multiplayer keep working.
- A game project's files are written by the engine. Change projects through
  MCP tools or `Session` commands, not by editing their files by hand.
- Document only what exists: when you add or change a command, run it and
  update `README.md`, `guide.md` and this file in the same change.
