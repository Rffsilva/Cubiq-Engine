#!/usr/bin/env bash
# Install Cubiq, the voxel engine, on macOS or Linux: check for Rust (and offer to
# install it), build the release program, and put `cubiq` (and `voxel`) on your PATH.
#
#   ./scripts/install-from-source.sh            # asks before installing anything
#   ./scripts/install-from-source.sh --yes      # no questions (for AI agents and CI)
#
# Options:
#   --yes, -y        answer yes to every question
#   --bin-dir DIR    where to put `cubiq` (default: ~/.local/bin, or
#                    ~/.cargo/bin when that is on your PATH and ~/.local/bin is not)
#   --copy           copy the program instead of linking to the build
#   --no-build       skip the build (use the program already in target/release)
#   --help           this text
#
# Nothing is installed system-wide and nothing needs sudo. To remove it:
# delete the `cubiq` and `voxel` files from the bin folder, and this repository.
set -euo pipefail

yes=0
copy=0
build=1
bin_dir=""
while [ $# -gt 0 ]; do
  case "$1" in
    -y | --yes) yes=1 ;;
    --copy) copy=1 ;;
    --no-build) build=0 ;;
    --bin-dir)
      [ $# -ge 2 ] || { echo "install-from-source.sh: --bin-dir needs a folder" >&2; exit 2; }
      bin_dir="$2"
      shift
      ;;
    -h | --help)
      sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "install-from-source.sh: unknown option '$1' (see --help)" >&2
      exit 2
      ;;
  esac
  shift
done

repo="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo"
os="$(uname -s)"
case "$os" in
  Darwin | Linux) ;;
  *)
    echo "install-from-source.sh: this script supports macOS and Linux, not $os." >&2
    exit 1
    ;;
esac

say() { printf '\n== %s\n' "$*"; }

# Ask a yes/no question; --yes answers it. Without a terminal and without
# --yes the answer is no, so nothing is installed unasked.
confirm() {
  if [ "$yes" = 1 ]; then return 0; fi
  if [ ! -t 0 ]; then
    echo "$1 [y/N] (no terminal to ask on: run again with --yes to allow it)"
    return 1
  fi
  printf '%s [y/N] ' "$1"
  read -r answer
  case "$answer" in y | Y | yes | YES) return 0 ;; *) return 1 ;; esac
}

# ---------------------------------------------------------------- 1. tools
say "1/4 Checking tools"
if [ "$os" = Darwin ]; then
  if ! xcode-select -p >/dev/null 2>&1; then
    echo "The Xcode Command Line Tools (the C compiler and linker) are missing."
    echo "Run this, wait for the window it opens to finish, then run install-from-source.sh again:"
    echo "  xcode-select --install"
    exit 1
  fi
  echo "Xcode Command Line Tools: $(xcode-select -p)"
else
  if ! command -v cc >/dev/null 2>&1; then
    echo "No C compiler (cc) found. Install your system's build tools first, for example:"
    echo "  Debian/Ubuntu:  sudo apt-get install -y build-essential"
    echo "  Fedora:         sudo dnf install -y gcc gcc-c++ make"
    exit 1
  fi
  echo "C compiler: $(command -v cc)"
fi

# ----------------------------------------------------------------- 2. Rust
say "2/4 Checking Rust"
# rustup installs here without changing the PATH of this shell.
if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi
need="$(sed -n 's/^rust-version *= *"\(.*\)"/\1/p' Cargo.toml | head -n 1)"
need="${need:-1.88}"

# Is version $1 at least version $2 (major.minor)?
at_least() {
  local a_major a_minor b_major b_minor
  a_major="${1%%.*}"
  a_minor="${1#*.}"
  a_minor="${a_minor%%.*}"
  b_major="${2%%.*}"
  b_minor="${2#*.}"
  b_minor="${b_minor%%.*}"
  [ "$a_major" -gt "$b_major" ] || { [ "$a_major" -eq "$b_major" ] && [ "$a_minor" -ge "$b_minor" ]; }
}

if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust is not installed. The engine is built with it (version $need or newer)."
  echo "The official installer, rustup, puts it in ~/.cargo and ~/.rustup (no sudo)."
  if confirm "Download and run rustup from https://sh.rustup.rs now?"; then
    command -v curl >/dev/null 2>&1 || { echo "curl is needed to download rustup; install curl first." >&2; exit 1; }
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  else
    echo "Not installing Rust. Install it yourself (https://rustup.rs), then run install-from-source.sh again."
    exit 1
  fi
fi
have="$(rustc --version | awk '{print $2}')"
if ! at_least "$have" "$need"; then
  echo "Rust $have is older than the $need the engine needs."
  if command -v rustup >/dev/null 2>&1; then
    if confirm "Update Rust with 'rustup update stable'?"; then
      rustup update stable
      have="$(rustc --version | awk '{print $2}')"
    fi
  fi
  if ! at_least "$have" "$need"; then
    echo "Update Rust to $need or newer (rustup update stable, or your package manager), then run install-from-source.sh again." >&2
    exit 1
  fi
fi
echo "Rust $have ($(command -v cargo))"

# ---------------------------------------------------------------- 3. build
say "3/4 Building the engine (release; the first build takes several minutes)"
bin="${CARGO_TARGET_DIR:-$repo/target}/release/cubiq"

# The newest macOS 26.x SDK of the Command Line Tools or Xcode, if any.
# (VOXEL_INSTALL_SDK_DIRS, colon separated, replaces the folders searched:
# for testing this script.)
sdk_dirs="${VOXEL_INSTALL_SDK_DIRS:-/Library/Developer/CommandLineTools/SDKs:/Applications/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs}"
find_26_sdk() {
  local d
  local IFS=:
  for d in $sdk_dirs; do
    [ -d "$d" ] || continue
    find "$d" -maxdepth 1 -name 'MacOSX26*.sdk' 2>/dev/null
  done | awk -F/ '{print $NF "\t" $0}' | sort -t. -k1,1 -k2,2n | tail -n 1 | cut -f2
}

if [ "$build" = 1 ]; then
  log="$(mktemp "${TMPDIR:-/tmp}/voxel-build.XXXXXX")"
  # Incremental build data is large and of no use for a release build.
  if ! CARGO_INCREMENTAL=0 cargo build --release -p voxel-app 2>&1 | tee "$log"; then
    # Known problem: the macOS 27 SDK makes the linker fail ("tapi error
    # ... unknown architecture arm64e.x1-macos"). Building against a 26.x
    # SDK fixes it.
    if [ "$os" = Darwin ] && [ -z "${SDKROOT:-}" ] && grep -Eqi 'tapi|unknown architecture|linking with .* failed|ld: ' "$log"; then
      sdk="$(find_26_sdk)"
      if [ -n "$sdk" ]; then
        echo
        echo "Linking failed. Trying again with the macOS 26 SDK: SDKROOT=$sdk"
        export SDKROOT="$sdk"
        CARGO_INCREMENTAL=0 cargo build --release -p voxel-app
        echo
        echo "Note: later cargo builds in this repository need the same setting:"
        echo "  export SDKROOT=$sdk"
      else
        echo
        echo "Linking failed and no macOS 26.x SDK was found in" >&2
        echo "/Library/Developer/CommandLineTools/SDKs. See 'Troubleshooting' in README.md." >&2
        exit 1
      fi
    else
      echo
      echo "The build failed (full output: $log). See 'Troubleshooting' in README.md." >&2
      exit 1
    fi
  fi
  rm -f "$log"
fi
[ -x "$bin" ] || { echo "install-from-source.sh: $bin is missing; run without --no-build." >&2; exit 1; }
echo "Built $bin"

# -------------------------------------------------------------- 4. install
say "4/4 Putting 'cubiq' (and its old name 'voxel') on your PATH"
on_path() { case ":$PATH:" in *":$1:"*) return 0 ;; *) return 1 ;; esac; }
if [ -z "$bin_dir" ]; then
  if ! on_path "$HOME/.local/bin" && on_path "$HOME/.cargo/bin"; then
    bin_dir="$HOME/.cargo/bin"
  else
    bin_dir="$HOME/.local/bin"
  fi
fi
mkdir -p "$bin_dir"
rm -f "$bin_dir/cubiq" "$bin_dir/voxel"
if [ "$copy" = 1 ]; then
  cp "$bin" "$bin_dir/cubiq"
  echo "Copied to $bin_dir/cubiq (run install-from-source.sh again after updating the engine)"
else
  ln -s "$bin" "$bin_dir/cubiq"
  echo "Linked $bin_dir/cubiq -> $bin (rebuilding updates it; keep this repository where it is)"
fi
# The old command name keeps working.
ln -s cubiq "$bin_dir/voxel"

if ! on_path "$bin_dir"; then
  case "${SHELL:-}" in
    */zsh) rc="$HOME/.zshrc" ;;
    */bash) if [ "$os" = Darwin ]; then rc="$HOME/.bash_profile"; else rc="$HOME/.bashrc"; fi ;;
    *) rc="$HOME/.profile" ;;
  esac
  line="export PATH=\"$bin_dir:\$PATH\""
  echo "$bin_dir is not on your PATH."
  if confirm "Add it to $rc?"; then
    printf '\n# Cubiq voxel engine\n%s\n' "$line" >>"$rc"
    echo "Added. Open a new terminal, or run:  $line"
  else
    echo "Until you add it, use the full path: $bin_dir/cubiq"
    echo "To add it yourself, put this line in $rc:  $line"
  fi
fi

say "Done. Checking this machine"
"$bin_dir/cubiq" doctor || true

cat <<TEXT

Next steps:
  cubiq new ~/VoxelGames/my-game --template coin_hunt   # make a first game
  cubiq play ~/VoxelGames/my-game                       # play it
  cubiq mcp-config                                      # connect Claude (see README.md)
TEXT
