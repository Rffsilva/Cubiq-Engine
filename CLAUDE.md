# CLAUDE.md

Read [AGENTS.md](AGENTS.md): it has the build and test commands, the crate
map, the conventions and the MCP-first rule for this repository.

The short version:

- Making a game with the engine? Follow "For AI agents" in
  [README.md](README.md): `./scripts/install-from-source.sh`, `cubiq doctor`,
  `cubiq mcp-config`, then work through the MCP tools and read
  `voxel://guide` first.
- Changing the engine? `export CARGO_INCREMENTAL=0`; build with
  `cargo build -p voxel-app`; before finishing run
  `cargo fmt --all -- --check`, `cargo clippy -p <crate> --all-targets -- -D warnings`
  and `cargo test -p <crate>` for the crates you touched.
- AI first: agents make and play the games; human UI is optional (see
  "AI first" in AGENTS.md).
- Every feature must be usable through MCP tools and described in
  `crates/voxel-mcp/src/guide.md`.
- Never force-push. Do not change GitHub settings.
