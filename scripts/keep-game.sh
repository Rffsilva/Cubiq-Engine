#!/usr/bin/env bash
# Make a game with an engine and keep it, with what a player saved in it,
# as a test for every later engine (crates/voxel-script/tests/kept_games.rs):
#
#   scripts/keep-game.sh path/to/cubiq [project]     # writes compat/games/<version>
#
# Without a project it makes the village template, which has the most kinds
# of files. Give one that uses what is new since the last kept game.
#
# Do this with the last release before a change to how projects or saves
# are written to disk, so that the old way of writing them stays tested.
# Kept games are never edited: they are what players have on their disks.
set -euo pipefail

ENGINE="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
project="${2:+$(cd "$2" && pwd)}"
cd "$(dirname "$0")/.."
version="$("$ENGINE" --version | awk '{print $2}')"
out="compat/games/$version"
[ ! -e "$out" ] || { echo "keep-game: $out is there already" >&2; exit 1; }
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

game="$tmp/game"
if [ -n "$project" ]; then
    # Without what the engine keeps for itself in .voxel.
    mkdir "$game"
    tar -C "$project" --exclude ./.voxel -cf - . | tar -C "$game" -xf -
else
    "$ENGINE" new "$game" --template village --seed 1 --no-git >/dev/null
fi
world="$(sed -n 's/^default_world = "\(.*\)"/\1/p' "$game/voxel.project.toml")"
cp compat/keep.luau "$game/scripts/keep.luau"
# The setting goes first: after [params] it would be the generator's.
toml="$game/worlds/$world/world.toml"
{ echo 'save_world = true'; grep -v '^save_world = ' "$toml"; } >"$tmp/world.toml"
mv "$tmp/world.toml" "$toml"

port=$((20000 + RANDOM % 20000))
"$ENGINE" serve "$game" --port "$port" --key keep --seconds 9 --no-telemetry >"$tmp/serve.log" 2>&1 &
sleep 2
"$ENGINE" bots "127.0.0.1:$port" --count 1 --key keep --seconds 4 >"$tmp/bots.log" 2>&1 || true
wait
grep -o 'kept: visit 1.*' "$tmp/serve.log" >"$tmp/said.txt" || { cat "$tmp/serve.log" "$tmp/bots.log" >&2; exit 1; }

mkdir -p "$out/game"
cp -R "$game/.voxel/serve/server/saves" "$out/saves"
cp "$tmp/said.txt" "$out/said.txt"
tar -C "$game" --exclude ./.voxel --exclude ./.claude --exclude ./.mcp.json --exclude ./CLAUDE.md --exclude ./README.md -cf - . |
    tar -C "$out/game" -xf -
echo "keep-game: $out ($(du -sh "$out" | cut -f1)): $(cat "$out/said.txt")"
