# {{title}}

A game made with the [Voxel engine](https://github.com/Rffsilva/Voxel-engine-).

| Do this | Command |
|---|---|
| Play it | `voxel play .` |
| Build it by hand (the editor) | `voxel edit .` |
| Build it with Claude | open Claude Code in this folder (see `CLAUDE.md`) |
| Make a Mac app for players | `voxel package .` (the app lands in `dist/`) |
| Also make a Windows build | `voxel package . --platform mac,windows` |
| Host a multiplayer game | `voxel serve . --port 7800` |

Install or update the engine:

```sh
curl -fsSL https://github.com/Rffsilva/Voxel-engine-/releases/latest/download/install.sh | sh
```
