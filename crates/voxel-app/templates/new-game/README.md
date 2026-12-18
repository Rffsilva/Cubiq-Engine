# {{title}}

A game made with [Cubiq](https://github.com/Rffsilva/Voxel-engine-), the voxel engine.

| Do this | Command |
|---|---|
| Play it | `cubiq play .` |
| Build it by hand (the editor) | `cubiq edit .` |
| Build it with Claude | open Claude Code in this folder (see `CLAUDE.md`) |
| Make a Mac app for players | `cubiq package .` (the app lands in `dist/`) |
| Also make a Windows build | `cubiq package . --platform mac,windows` |
| Host a multiplayer game | `cubiq serve . --port 7800` |

Install or update the engine:

```sh
curl -fsSL https://github.com/Rffsilva/Voxel-engine-/releases/latest/download/install.sh | sh
```
