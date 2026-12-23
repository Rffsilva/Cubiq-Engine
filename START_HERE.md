# Start here: make a game with Cubiq

This page is written for **Claude** (or any AI coding agent) in a brand-new
project, given only a link to this repository. Follow it top to bottom. It
is also fine for people.

The engine is a program called `cubiq` (its old name, `voxel`, still works). You do not build the engine and
you do not copy its source into the game. You install the program once,
then each game is its own small folder (and its own git repository) that
the program reads.

```
engine (this repo)  --GitHub release-->  ~/.voxel/bin/cubiq   (installed once)
                                              |
                       cubiq new my-game      v
                                         my-game/            (one folder per game)
                                           CLAUDE.md          how to work on this game
                                           .mcp.json          connects Claude to the engine
                                           worlds/ scripts/   the game itself
```

## 1. Install the engine (one command)

On a Mac with Apple silicon (M1 or newer), the main platform, or on Linux
x86_64:

```sh
curl -fsSL https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.sh | sh
```

It downloads the newest release that has its files, checks its checksum, installs to
`~/.voxel` (`bin/cubiq` plus `docs/`) and adds `~/.voxel/bin` to the PATH
in your shell's startup file. Open a new shell (or run
`export PATH="$HOME/.voxel/bin:$PATH"`), then check:

```sh
cubiq --version
cubiq selftest        # GPU check: exit 0 pass, 1 fail, 2 no GPU
```

Run the same command again later to update. Options: `--version v0.1.0`
for a specific release (`... | sh -s -- --version v0.1.0`),
`--uninstall`. Intel Macs have no prebuilt release yet: build from source
(section 6).

On Windows 10 or 11 (64-bit), in PowerShell:

```powershell
irm https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.ps1 | iex
```

It installs to `%USERPROFILE%\.voxel` (`bin\cubiq.exe` plus `docs\`) and
adds `bin` to your user PATH; open a new terminal, then run the same
`cubiq --version` and `cubiq selftest`. Everything below works the same on
Windows (paths use `\`). Releases from v0.2.0 on carry the Windows build.

**Cloud containers (Linux, no GPU, no screen):** install as above, then
`sudo apt-get install -y mesa-vulkan-drivers` so the engine can render
pictures in software. You can build worlds, script, take pictures and
playtest with bots there. Windows (the editor, playing) need a real
screen: the owner's Mac, or a Windows PC.

## 2. Make the game

```sh
cubiq new my-game                       # terrain world; or --world-style flat|forest|city|empty, --template coin_hunt|race|village|...
cd my-game
```

This makes a playable starting point: a world called `main`, a spawn
point, `scripts/main.luau`, and the files Claude needs: `CLAUDE.md`,
`.mcp.json`, `.claude/settings.json`, `.gitignore`, and an empty git
repository. To keep the game on GitHub, create an empty repository and
push this folder to it.

## 3. Connect Claude to the engine

Claude Code reads `.mcp.json` when it starts in the game folder and
offers to enable the `voxel` server (already switched on by
`.claude/settings.json`). So: **start (or restart) Claude Code inside the
game folder.** The tools then appear as `mcp__voxel__*`.

Other ways, if that does not apply:

- Claude Code started elsewhere: `claude mcp add voxel -- cubiq mcp --project /full/path/to/my-game`
- Claude Desktop: add to `claude_desktop_config.json`:
  `{"mcpServers": {"voxel": {"command": "/Users/<you>/.voxel/bin/cubiq", "args": ["mcp", "--project", "/Users/<you>/my-game"]}}}`

Check with the `engine_info` and `project_info` tools.

No session restart possible right now? Every MCP tool also runs from a
shell inside the game folder: `cubiq tool engine_info`,
`cubiq tool world_info '{}'`, `cubiq tool --list`, `cubiq tool guide`.

## 4. Build the game

Read the game's `CLAUDE.md` and follow it. In short: read the MCP
resource `voxel://guide`, then loop **plan, build, look (render_view),
playtest with bots, save tests, commit**, and show the owner with
`cubiq play .`. The guides are also installed as files in
`~/.voxel/docs/`: `agent-guide.md` (building with MCP), `scripting.md`
(game rules in Luau), `editor.md` (the editor), `shipping.md` (giving the
game to players).

| Command | What it does |
|---|---|
| `cubiq play .` | Plays the game the way players will |
| `cubiq edit .` | The editor (add `--mcp-port 7801` to let Claude build in the same window) |
| `cubiq serve . --port 7800` | Multiplayer server |
| `cubiq package .` | A Mac app for players in `dist/` (`--platform mac,windows` adds a Windows build) |

## 5. Give the game to players

`cubiq package .` on a Mac makes `dist/<Name>.app` and a zip to upload
(itch.io, your website, Steam later). `cubiq package . --platform
mac,windows` also makes `dist/<Name>/<Name>.exe` and a Windows zip. See `docs/shipping.md` for signing,
notarizing and stores.

## 6. Build the engine from source (only if no release fits)

```sh
xcode-select --install                                   # Mac only
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
git clone https://github.com/Rffsilva/Cubiq-Engine.git
cd Cubiq-Engine
cargo build --release -p voxel-app                        # about 10 minutes
mkdir -p ~/.voxel/bin && cp target/release/cubiq ~/.voxel/bin/
```

If linking fails on macOS 27 with "tapi error ... unknown architecture
arm64e", build with
`SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk`.
