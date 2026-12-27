# <img src="docs/images/cubiq-icon.png" width="44" align="top" alt=""> Cubiq

A game engine for worlds made of small cubes (6.25 cm each, 16 times finer
than Minecraft), built so that **an AI agent does the game making**. You
say what game you want; Claude builds the world, writes the rules, tests it
with robot players and hands you something to play. You need no game-dev
experience and you never have to write code.

It runs on macOS (Apple Silicon), Windows and Linux.

| Terrain | Forest | City | The editor |
|---|---|---|---|
| ![terrain](docs/images/terrain.png) | ![forest](docs/images/forest.png) | ![city](docs/images/city.png) | ![editor](docs/images/editor-library.png) |

**Highlight: people that move like people, written as text.** Kata is the
engine's language for movement: an agent writes a move as a few lines of
text, reads back what it looks like, and can copy a recorded movement into
the same kind of text.

| A front kick | A walk |
|---|---|
| ![A figure made of cubes throws a front kick, at full speed and then in slow motion](docs/images/kata-front-kick.gif) | ![A figure made of cubes walks](docs/images/kata-walk.gif) |
| Copied into Kata from a recording of a real person | Written by an AI from nothing, no recording |

Half a stride of that walk, without the four poses it names
([the whole language](crates/voxel-kata/src/LANGUAGE.md)):

```
body human height=1.75
meant walk
loop
at 0    contact: hips fwd=0 right=0 up=-0.045
at 0.11 down:    hips fwd=0.142 right=0.02 up=-0.04
at 0.28 pass:    hips fwd=0.355 right=0.03 up=-0.012
at 0.44 reach:   hips fwd=0.568 right=0.02 up=-0.012
at 0.55 mirror contact: hips fwd=0.71 right=0 up=-0.045
```

<sub>The kick: the data used in this project was obtained from
mocap.cs.cmu.edu (subject 144, take 06). The database was created with
funding from NSF EIA-0196217.</sub>

What is in the box:

- **`cubiq`** (also answers to its old name `voxel`), one program that does everything: makes projects, runs the
  editor, plays games, serves AI agents, packages a game for friends.
- **An MCP server** (`cubiq mcp`): the connection Claude uses to build
  worlds, place things, write game scripts, take pictures of the result and
  play-test with bots. More than 130 tools, with a guide written for agents.
- **AI players**: every game can be played by an AI from text alone,
  with no graphics: what the player sees, hears and holds, what changed,
  the things around it and a map of the ground, in words
  (`play_observe` and `play_turn` over MCP, `cubiq ai-play` as a plain
  text stream for any program).
- **Game templates**: coin hunt, race, arena survival, parkour and an RPG
  village with quests, working games to start from and change.
- **Endless worlds with places in them**: rivers, villages, roads with
  bridges and dungeons from a few rules in text, the same for every
  player and without using up any edits (`places_set`, `places_find`,
  `places_check`, `places_map`).
- **Drawn effects** in Flare, a small language for the hits, auras, sword
  trails and beams of anime fights: text in, crisp shapes out, checked in
  words and pictures (`flare_write`).
- **Game screens** as text with Glass: HUDs, menus and inventories in 14 looks,
  laid out for every window, checked for what players could not read or
  reach (`glass_save`, `glass_preview`).
- **An editor** (`cubiq edit`) for looking around, building by hand and
  leaving notes for the agent on the spot ("make this tower taller").

## Make a game with it

Install the engine and start a game in two commands. The Mac (Apple
silicon) is the main platform; Windows 10/11 x86_64 and Linux x86_64 are
supported too.

```sh
curl -fsSL https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.sh | sh
cubiq new my-game && cd my-game && cubiq play .
```

On Windows, in PowerShell:

```powershell
irm https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.ps1 | iex
cubiq new my-game; cd my-game; cubiq play .
```

**New Claude project? Give it [START_HERE.md](START_HERE.md).** It covers
installing, `cubiq new`, connecting Claude through MCP, the build loop,
and shipping. Giving a finished game to players: [docs/shipping.md](docs/shipping.md).
Making engine releases: [docs/releasing.md](docs/releasing.md).

**Arriving here as an AI agent?** Go to [For AI agents](#for-ai-agents).

## Run it from source

On a Mac, first install Apple's developer tools if you never have (this
also gives you `git`): open Terminal and run `xcode-select --install`.

Then three commands:

```sh
git clone https://github.com/Rffsilva/Cubiq-Engine.git cubiq
cd cubiq
./scripts/install-from-source.sh
```

The script checks for Rust (the language the engine is written in) and asks
before installing it, builds the engine (several minutes the first time),
puts the `cubiq` command on your PATH and checks your machine. Nothing
needs `sudo`. If it says a folder was added to your PATH, open a new
Terminal window afterwards.

Check any time with:

```sh
cubiq doctor
```

## Make your first game

```sh
cubiq new ~/VoxelGames/my-game --template coin_hunt
cubiq play ~/VoxelGames/my-game
```

That is a working game: find the coins before the time runs out.

| Key | Does |
|---|---|
| W A S D | Walk |
| Space | Jump |
| Shift | Run |
| Hold the right mouse button, move the mouse | Look around |
| Left click | Dig, or press a button on the screen |
| Shift + left click | Build |
| Esc | Quit |

Other templates: `race`, `arena_survival`, `parkour`, `village`, or `empty` for a
world with no game in it. `--world-style terrain` (or `layered`, `forest`,
`city`) puts it in a landscape instead of on flat ground.

## Make it yours, with Claude

Connect Claude to the engine once:

```sh
cubiq mcp-config
```

This prints two things to paste. For **Claude Code**, a `claude mcp add ...`
command to run in the terminal. For **Claude Desktop**, a piece of JSON for
its settings file (the output says which file). Then start a new Claude
session and just ask:

> Open my-game. Put the coins on a small island with a lighthouse, make it
> dusk, and add a second level that is a race along the beach.

Claude finds your games in `~/VoxelGames`. To watch it work, open the
editor on the same project (`cubiq edit ~/VoxelGames/my-game`); to tell it
what to change, point at the spot in the editor and leave a pin note.

## Give the game to someone

```sh
cubiq package ~/VoxelGames/my-game --out ~/Desktop/my-game-package
```

This makes one folder with the engine, the game, a start file
(`play.command` on a Mac, double-click it; `play.sh` on Linux) and a
`README.txt` for players. Zip the folder and send it. It runs on the same
kind of computer it was made on (a package made on an Apple Silicon Mac is
for Apple Silicon Macs). Claude can do this for you too: ask it to package
the game.

## All the commands

| Command | Does |
|---|---|
| `cubiq new <folder> [--template T] [--world-style S]` | Create a project, optionally from a game template |
| `cubiq play <project> [--world W]` | Play the game; no editor |
| `cubiq play <project> --host` / `--join ADDRESS --key KEY` | Play it with friends |
| `cubiq edit <project> [--mcp-port 7781]` | The editor; with the port, an agent can share its world |
| `cubiq mcp [--projects-root DIR] [--open P]` | MCP server for AI agents (Claude starts this itself) |
| `cubiq mcp --project P --http 127.0.0.1:7878` | One MCP server shared by several agents (team board, region claims) |
| `cubiq mcp-config [--project P]` | Print the MCP settings to paste into Claude |
| `cubiq tool <name> '<json>'` | Call one MCP tool from a shell, no MCP client needed (`--list` lists them) |
| `cubiq package <project> --out <dir>` | A folder players can run |
| `cubiq serve <project or packaged game>` | Dedicated multiplayer server |
| `cubiq review <project> [name]` | Judge the sounds and animations an agent put up: play, rate, tag and comment in the browser (`--phone` for a phone on the same Wi-Fi) |
| `cubiq check <project>` | Bots play every level to its win; PASS/FAIL table |
| `cubiq doctor` | Check GPU, folders, scripting; print MCP settings |
| `cubiq pads` | Which game controllers this computer sees, and what is pressed on them |
| `cubiq selftest`, `cubiq bench`, `cubiq screenshot` | Renderer checks and the benchmark ([docs/engine.md](docs/engine.md)) |

Every command explains itself with `--help`.

## For AI agents

You were given this repository's link and asked to set the engine up or
make a game. Do exactly this.

**1. Install.** Needs `git`, a C/C++ compiler (macOS: Xcode Command Line
Tools; Linux: `build-essential`) and Rust 1.94 or newer.

```sh
git clone https://github.com/Rffsilva/Cubiq-Engine.git cubiq
cd cubiq
./scripts/install-from-source.sh --yes     # --yes also installs rustup if Rust is missing and
                               # may add a PATH line to the shell profile: ask the
                               # user first, or run without --yes and let them answer
cubiq doctor                   # must end with "Result: ready"
```

If `cubiq` is not found afterwards, use the path the script printed
(`~/.local/bin/cubiq`), or `target/release/cubiq` in the repository.

**2. Connect MCP.** The engine is driven through its MCP server, not by
editing project files.

```sh
cubiq mcp-config               # prints the exact commands, with absolute paths
```

Run the `claude mcp add ...` line it prints (Claude Code), or put the JSON
it prints into the Claude Desktop config file it names. MCP servers load
when a session starts: **tell the user to start a new session**, and
continue there. `cubiq mcp-config --project <folder>` makes the server open
one project at start; `--json` prints only the JSON.

**3. Read the guide, then build.** In the new session read the MCP
resource `voxel://guide` (the same text is
[crates/voxel-mcp/src/guide.md](crates/voxel-mcp/src/guide.md)) before
calling tools. A first game is three calls: `project_create
{"path": "my-game"}`, `template_apply {"template": "coin_hunt", "world":
"level-1"}`, then `play_start` / `play_step` to test it with bots. Look at
what you build with `render_view`. In an existing project call `pin_list`
first: those are the owner's notes.

**4. Hand over.** The owner plays with `cubiq play <project folder>` and
looks around with `cubiq edit <project folder>`; you cannot open those
windows for them, so give them the command. `game_package` makes the folder
they can send to friends.

No MCP yet in this session? `cubiq new <folder> --template coin_hunt`
creates the same starting project from the shell, and inside a game
folder `cubiq tool <name> '<json>'` calls any MCP tool from the shell
(`cubiq tool --list`, `cubiq tool guide`), so you can keep working
without restarting the session.

Working on the engine itself (Rust): read [AGENTS.md](AGENTS.md).

## Troubleshooting

- **The build fails at "linking" on a Mac with "tapi error ... unknown
  architecture arm64e.x1-macos".** This is the macOS 27 SDK on macOS 26.
  Builds in this repository link through `scripts/macos-linker.sh`
  (set in `.cargo/config.toml`), which picks an SDK made for the Mac's
  own macOS when the newest one is for a newer macOS, so plain `cargo
  build` works. If it says no such SDK was found, install the Command
  Line Tools for your macOS, or set one by hand:

  ```sh
  export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk
  cargo build --release -p voxel-app
  ```

  (`ls /Library/Developer/CommandLineTools/SDKs` shows which you have.) A
  `SDKROOT` you set always wins.
- **`voxel: command not found`.** Open a new Terminal window. If it is
  still missing, run `./scripts/install-from-source.sh` again and say yes to the PATH
  question, or use `~/.local/bin/cubiq`.
- **`cubiq doctor` says FAIL at GPU.** Macs with Apple Silicon work as they
  are. On Linux install your graphics card's Vulkan drivers. On a machine
  with no graphics card (a server, a cloud sandbox) install the software
  renderer (`sudo apt-get install -y mesa-vulkan-drivers`) and set
  `WGPU_BACKEND=vulkan`: slow, but agents can build and take pictures.
  `cubiq mcp --no-render` works with no GPU at all, without pictures.
- **A friend's Mac refuses to open `play.command`.** Right-click it, choose
  Open, then Open again. The package's `README.txt` explains this.
- **Claude does not see the voxel tools.** Start a new session after adding
  the server. In Claude Code, `claude mcp list` should show `voxel` (the name of its MCP server).

## More to read

- [crates/voxel-mcp/src/guide.md](crates/voxel-mcp/src/guide.md): the guide
  agents read; also the best overview of what the engine can do.
- [docs/editor.md](docs/editor.md): the editor.
- [crates/voxel-script/src/api.md](crates/voxel-script/src/api.md): game
  scripting (Luau).
- [docs/engine.md](docs/engine.md): the renderer, the world format and the
  benchmark.
- [docs/compatibility.md](docs/compatibility.md): from version 1.0, updates
  keep games and players' saves working; what that covers.
- [AGENTS.md](AGENTS.md): working on the engine's own code.
