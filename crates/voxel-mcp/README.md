# voxel-mcp: drive the engine from Claude

An MCP server that lets Claude (or any MCP client) create game projects,
build worlds, look at them and test them. It is a thin layer over
`voxel-api`: every tool is a typed command with an undo journal, limits
and readable errors.

## Set up on your Mac

```sh
cargo build --release -p voxel-app
claude mcp add -s user voxel -- "$PWD/target/release/voxel" mcp
```

Then start a new Claude Code session. Rust 1.89 or newer is needed
(`brew install rust`). If linking fails with "tapi error ... unknown
architecture arm64e.x1-macos" (the macOS 27.0 SDK), build with the 26.5
SDK: `export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk`.

For Claude Desktop, add to `claude_desktop_config.json`:

```json
{ "mcpServers": { "voxel": { "command": "/path/to/target/release/voxel", "args": ["mcp"] } } }
```

Projects go in `~/VoxelGames` unless you pass `--projects-root <folder>`.
Useful flags: `--open <project>` opens a project at start, `--author <name>`
names this server's edits in the journal (undo is per author),
`--preset m1|m4`, `--no-render` to serve without the GPU renderer.

## What Claude can do with it

- Projects and worlds: create, open, validate; generators `flat`, `empty`,
  `terrain`, `forest`, `city`, `lattice`.
- Building: `edit` batches of fill, carve, paint and replace with boxes,
  spheres, cylinders and capsules; undo, redo, checkpoints, revert;
  `world_compact` for worlds with long histories.
- Materials: built-ins plus the project's own exact colours
  (`material_define`); .vox imports keep their exact colours.
- Looking: `voxel_get`, `raycast`, `ground_height`, `region_stats`.
- Prefabs: `prefab_from_region` (copy what you built), `prefab_import_vox`
  (MagicaVoxel), `prefab_preview`, list, info, delete; place copies with
  the `stamp` op (rotate, mirror), stored by content hash so placed copies
  never change.
- Seeing: `render_view` (with labelled markers), `render_views` (turntable
  contact sheet), `render_map` (top-down with grid), `pixel_pick`,
  `image_compare`, camera bookmarks, and the editor's viewport when the
  editor is connected. Pictures show entities as a player sees them:
  props and debris as their models, rigged characters posed by their
  clip.
- Playtesting: `play_start` (real game server plus bot players in
  memory), `play_step`, `play_state`, `play_events`, `play_expect`,
  `play_view` (bot's eye or any camera, figures posed at the current
  tick, digging and building shown), `play_record`, saved play tests (`play_test_save`,
  `play_test_run`), `play_stop`.
- Engine runs as background jobs: `selftest_run`, `bench_run`,
  `job_status` (waits up to a minute), `job_cancel`, `bench_results`,
  `bench_compare` (flags regressions). Results go to
  `<projects folder>/bench-results/`.
- Testing: `world_check`, saved tests with `test_save` / `test_run`,
  `golden_check` image regression, `perf_probe` frame budgets with
  baselines.

The server's own guide for agents is the resource `voxel://guide`
(`src/guide.md`).

## Tests

```sh
cargo test -p voxel-api -p voxel-mcp
WGPU_BACKEND=vulkan cargo test -p voxel-app --test mcp_render -- --ignored   # needs a GPU
```
