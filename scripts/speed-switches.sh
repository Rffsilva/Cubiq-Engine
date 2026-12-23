#!/usr/bin/env bash
# Try each of the renderer's speed switches and compare it with the defaults,
# which are measured again after every few switches (shared machines drift).
# What wins depends on the GPU: run it on the one you care about.
#
#   scripts/speed-switches.sh target/release/cubiq out-folder [scenes]
set -euo pipefail
bin="$1"
out="$2"
scenes="${3:-terrain,forest,city,lattice}"
mkdir -p "$out"

run() { # name, then VAR=value pairs and extra arguments after --
  local name="$1"
  shift
  local vars=()
  while [[ $# -gt 0 && "$1" != "--" ]]; do
    vars+=("$1")
    shift
  done
  shift || true
  env ${vars[@]+"${vars[@]}"} "$bin" speed --no-calibration --scenes "$scenes" --scales 1 --frames 12 \
    --out "$out/$name.json" "$@" > "$out/$name.txt"
}

# Your own list instead: SWITCHES="name VAR=value;name VAR=value -- --width 1920"
switches=(
  "checks-none VOXEL_SHADER_CHECKS=none"
  "checks-all VOXEL_SHADER_CHECKS=all"
  "no-object-code VOXEL_WGSL_CONSTS=OPT_OBJECTS=false"
  "word-cache VOXEL_WGSL_CONSTS=OPT_WORD_CACHE=true"
  "no-pair-skip VOXEL_WGSL_CONSTS=OPT_PAIR_SKIP=false"
  "no-box-hints VOXEL_WGSL_CONSTS=BOX_HINT_MAX=0"
  "box-hints-64-up VOXEL_WGSL_CONSTS=BOX_HINT_MIN=64"
  "box-hints-overshoot VOXEL_WGSL_CONSTS=BOX_HINT_EXACT=false"
  "no-shadow-compact VOXEL_WGSL_CONSTS=SHADOW_COMPACT=false"
  "beam-4 VOXEL_BEAM_TILE=4"
  "temporal-packed-history VOXEL_WGSL_CONSTS=OPT_TEMPORAL_PACKED_HISTORY=true"
  "temporal-packed-depth VOXEL_WGSL_CONSTS=OPT_TEMPORAL_PACKED_DEPTH=true"
  "temporal-quad VOXEL_WGSL_CONSTS=OPT_TEMPORAL_QUAD=true"
  "output-1920x1200 X=1 -- --width 1920 --height 1200"
)
if [[ -n "${SWITCHES:-}" ]]; then
  IFS=';' read -r -a switches <<< "$SWITCHES"
fi
base="$out/default0.json"
run default0
i=0
for s in "${switches[@]}"; do
  # shellcheck disable=SC2086  # split into words on purpose
  run $s
  i=$((i + 1))
  if ((i % 4 == 0)); then
    run "default$i"
    base="$base,$out/default$i.json"
  fi
done
for s in "${switches[@]}"; do
  name="${s%% *}"
  echo
  echo "== $name (before = defaults) =="
  "$bin" speed-compare --before "$base" --after "$out/$name.json"
done
