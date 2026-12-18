#!/usr/bin/env bash
# Build in release mode, run the GPU self test, then the benchmark (all four
# scenes, about 4 to 5 minutes per preset). Extra arguments go to `voxel bench`,
# e.g. `--scenes terrain,city` or `--soak-minutes 10`.
#
#   ./scripts/bench.sh            # m1 preset (the default target)
#   ./scripts/bench.sh m4         # high settings
#   ./scripts/bench.sh all        # both presets, one after the other
#
# Before running: plugged in, Low Power Mode off, other apps closed, built-in
# display, lid open on a hard surface, hands off the keyboard and trackpad.
# Results land in bench-results/; send the JSON file(s) back in the thread.
set -euo pipefail
cd "$(dirname "$0")/.."

preset="${1:-m1}"
shift || true

cargo build --release -p voxel-app
bin=./target/release/voxel

echo "== self test =="
"$bin" selftest

run() {
  local p="$1"
  shift
  echo "== benchmark, preset $p =="
  "$bin" bench --preset "$p" "$@"
}

if [[ "$preset" == "all" ]]; then
  run m1 "$@"
  sleep 20 # let the machine cool between runs
  run m4 "$@"
else
  run "$preset" "$@"
fi

echo
echo "Results files:"
ls -1t bench-results/*.json | head -n 2
