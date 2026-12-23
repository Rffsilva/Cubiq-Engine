#!/bin/sh
# Install Cubiq, the voxel engine, from a GitHub release.
#
#   curl -fsSL https://github.com/Rffsilva/Cubiq-Engine/releases/latest/download/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --version v0.1.0
#
# Each GitHub release also carries this script as an asset.
#
# Options:
#   --version <tag>     install this release (default: newest, prereleases included)
#   --no-modify-path    do not add the Cubiq bin folder to your shell startup files
#   --uninstall         remove the install folder and the PATH lines this script added
#   -h, --help          show this help
#
# Environment:
#   VOXEL_VERSION       same as --version
#   VOXEL_HOME          install folder (default: ~/.voxel)
#
# Safe to run again: it replaces the installed binary and docs, and adds the
# PATH line only once.
set -eu

REPO="Rffsilva/Cubiq-Engine"
MARKER="# added by the voxel installer"

say() { printf '%s\n' "$*"; }
err() { printf 'cubiq install: error: %s\n' "$*" >&2; exit 1; }

usage() {
    cat <<EOF
Install Cubiq, the voxel engine, from a GitHub release.

  curl -fsSL https://github.com/$REPO/releases/latest/download/install.sh | sh
  curl -fsSL .../install.sh | sh -s -- [options]

Options:
  --version <tag>     install this release (default: newest, prereleases included)
  --no-modify-path    do not add the Cubiq bin folder to your shell startup files
  --uninstall         remove the install folder and the PATH lines this script added
  -h, --help          show this help

Environment: VOXEL_VERSION (same as --version), VOXEL_HOME (default ~/.voxel)
EOF
}

version="${VOXEL_VERSION:-}"
modify_path=1
uninstall=0
while [ $# -gt 0 ]; do
    case $1 in
        --version) [ $# -ge 2 ] || err "--version needs a value, like v0.1.0"; version=$2; shift 2 ;;
        --version=*) version=${1#--version=}; shift ;;
        --no-modify-path) modify_path=0; shift ;;
        --uninstall) uninstall=1; shift ;;
        -h|--help) usage; say "See https://github.com/$REPO"; exit 0 ;;
        *) err "unknown option: $1 (try --help)" ;;
    esac
done

[ -n "${HOME:-}" ] || err "HOME is not set"
VOXEL_HOME="${VOXEL_HOME:-$HOME/.voxel}"
case $VOXEL_HOME in
    /*) ;;
    *) VOXEL_HOME="$(pwd)/$VOXEL_HOME" ;;
esac
VOXEL_HOME=${VOXEL_HOME%/}
if [ -z "$VOXEL_HOME" ] || [ "$VOXEL_HOME" = "${HOME%/}" ]; then
    err "VOXEL_HOME must be its own folder, not / or your home folder"
fi

os=$(uname -s)
arch=$(uname -m)

# Shell startup files that get the PATH line.
rc_files() {
    if [ "$os" = Darwin ]; then
        say "$HOME/.zshrc"
        if [ -f "$HOME/.bash_profile" ]; then say "$HOME/.bash_profile"; fi
    else
        say "$HOME/.bashrc"
        say "$HOME/.profile"
        if [ -f "$HOME/.zshrc" ]; then say "$HOME/.zshrc"; fi
    fi
}

remove_path_lines() {
    rc_files | while IFS= read -r rc; do
        if [ -f "$rc" ] && grep -qF "$MARKER" "$rc"; then
            tmp_rc=$(mktemp)
            grep -vF "$MARKER" "$rc" > "$tmp_rc" || true
            cat "$tmp_rc" > "$rc"   # keeps the file's permissions and symlinks
            rm -f "$tmp_rc"
            say "Removed the PATH line from $rc"
        fi
    done
}

if [ "$uninstall" = 1 ]; then
    if [ -d "$VOXEL_HOME" ]; then
        if [ -f "$VOXEL_HOME/VERSION" ] || [ -f "$VOXEL_HOME/bin/cubiq" ] || [ -f "$VOXEL_HOME/bin/voxel" ]; then
            rm -rf "$VOXEL_HOME"
            say "Removed $VOXEL_HOME"
        else
            err "$VOXEL_HOME does not look like a cubiq install (no VERSION or bin/cubiq); not removing it"
        fi
    else
        say "Nothing installed at $VOXEL_HOME"
    fi
    remove_path_lines
    say "Your games (for example in ~/VoxelGames or your project folders) were not touched."
    exit 0
fi

# Platform.
platform=""
case "$os/$arch" in
    Darwin/arm64) platform=macos-arm64 ;;
    Linux/x86_64|Linux/amd64) platform=linux-x86_64 ;;
esac
case $os in
    MINGW*|MSYS*|CYGWIN*)
        cat >&2 <<EOF
cubiq install: on Windows, use the PowerShell installer instead:

  irm https://github.com/$REPO/releases/latest/download/install.ps1 | iex
EOF
        exit 1 ;;
esac
if [ -z "$platform" ]; then
    cat >&2 <<EOF
cubiq install: there is no prebuilt binary for $os $arch.
Prebuilt binaries exist for macOS on Apple Silicon (arm64), Windows x86_64
(install.ps1) and Linux x86_64.
Build from source instead (needs Rust 1.89 or newer, https://rustup.rs):

  git clone https://github.com/$REPO.git
  cd Cubiq-Engine
  cargo build --release -p voxel-app --locked
  mkdir -p ~/.voxel/bin && cp target/release/cubiq ~/.voxel/bin/
  ln -sf cubiq ~/.voxel/bin/voxel
  export PATH="\$HOME/.voxel/bin:\$PATH"

On macOS, if linking fails with "unknown architecture arm64e.x1-macos",
build with: export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk
EOF
    exit 1
fi

# Download helpers.
if command -v curl >/dev/null 2>&1; then
    fetch() { curl -fsSL --retry 3 -o "$2" "$1"; }
    fetch_stdout() { curl -fsSL --retry 3 "$1"; }
elif command -v wget >/dev/null 2>&1; then
    fetch() { wget -q -O "$2" "$1"; }
    fetch_stdout() { wget -q -O - "$1"; }
else
    err "need curl or wget"
fi

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    err "need sha256sum or shasum to check the download"
fi

base="${VOXEL_RELEASE_BASE:-https://github.com/$REPO/releases/download}"
base=${base%/}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# Version: flag, then VOXEL_VERSION, then the newest release (prereleases too)
# that already has its files. A release gets its files about 40 minutes
# after it is published, so the newest one may still be empty: skip it.
if [ -z "$version" ]; then
    api="https://api.github.com/repos/$REPO/releases?per_page=5"
    json=$(fetch_stdout "$api") || err "could not ask GitHub for the newest release ($api). Pass --version v0.1.0 to choose one."
    tags=$(printf '%s\n' "$json" | tr ',' '\n' | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
    [ -n "$tags" ] || err "no releases found for $REPO yet. Pass --version to choose one."
    for tag in $tags; do
        if fetch "$base/$tag/SHA256SUMS" "$tmp/SHA256SUMS" 2>/dev/null &&
            grep -q -e "cubiq-$tag-$platform.tar.gz" -e "voxel-$tag-$platform.tar.gz" "$tmp/SHA256SUMS"; then
            version=$tag
            break
        fi
        say "Release $tag has no $platform files yet; trying an older one."
    done
    [ -n "$version" ] || err "none of the newest releases of $REPO has $platform files yet. Pass --version to choose one."
fi
case $version in
    v*) ;;
    *) version="v$version" ;;
esac

say "Installing Cubiq $version for $platform into $VOXEL_HOME"
[ -s "$tmp/SHA256SUMS" ] || fetch "$base/$version/SHA256SUMS" "$tmp/SHA256SUMS" || err "download failed: $base/$version/SHA256SUMS (does release $version exist?)"
# Releases before the rename (v0.1.0) were called voxel-<version>-<platform>.
exe=cubiq
name="cubiq-$version-$platform"
if ! grep -q "$name.tar.gz" "$tmp/SHA256SUMS"; then
    exe=voxel
    name="voxel-$version-$platform"
fi
archive="$name.tar.gz"
fetch "$base/$version/$archive" "$tmp/$archive" || err "download failed: $base/$version/$archive"

expected=$(awk -v f="$archive" '{ n = $2; sub(/^\*/, "", n); if (n == f) { print $1; exit } }' "$tmp/SHA256SUMS")
[ -n "$expected" ] || err "SHA256SUMS has no line for $archive"
actual=$(sha256 "$tmp/$archive")
if [ "$expected" != "$actual" ]; then
    err "checksum mismatch for $archive (expected $expected, got $actual). Nothing was installed."
fi
say "Checksum OK"

mkdir -p "$tmp/x"
tar -xzf "$tmp/$archive" -C "$tmp/x"
src="$tmp/x/$name"
[ -x "$src/bin/$exe" ] || err "archive does not contain $name/bin/$exe"
# Both names work: cubiq, and voxel from before the rename.
if [ "$exe" = cubiq ]; then ln -sf cubiq "$src/bin/voxel"; else ln -sf voxel "$src/bin/cubiq"; fi

if [ "$os" = Darwin ] && command -v xattr >/dev/null 2>&1; then
    xattr -dr com.apple.quarantine "$src" 2>/dev/null || true
fi

# Move into place: new copies sit beside the old ones, then swap.
mkdir -p "$VOXEL_HOME"
rm -rf "$VOXEL_HOME/bin.new" "$VOXEL_HOME/docs.new"
mv "$src/bin" "$VOXEL_HOME/bin.new"
if [ -d "$src/docs" ]; then mv "$src/docs" "$VOXEL_HOME/docs.new"; else mkdir "$VOXEL_HOME/docs.new"; fi
for f in README.md LICENSE LICENSE.md LICENSE.txt LICENSE-MIT LICENSE-APACHE; do
    if [ -f "$src/$f" ]; then cp "$src/$f" "$VOXEL_HOME/docs.new/"; fi
done
rm -rf "${VOXEL_HOME:?}/bin" "${VOXEL_HOME:?}/docs"
mv "$VOXEL_HOME/bin.new" "$VOXEL_HOME/bin"
mv "$VOXEL_HOME/docs.new" "$VOXEL_HOME/docs"
printf '%s\n' "$version" > "$VOXEL_HOME/VERSION"

# PATH.
bindir="$VOXEL_HOME/bin"
path_line="export PATH=\"$bindir:\$PATH\" $MARKER"
if [ "$modify_path" = 1 ]; then
    rc_files | while IFS= read -r rc; do
        if [ -f "$rc" ] && grep -qF "$MARKER" "$rc"; then
            continue
        fi
        printf '\n%s\n' "$path_line" >> "$rc"
        say "Added $bindir to PATH in $rc"
    done
fi

say ""
"$bindir/cubiq" --version || err "the installed binary did not run: $bindir/cubiq --version"

say ""
say "Done. Next steps:"
case ":${PATH:-}:" in
    *":$bindir:"*) ;;
    *) say "  - Open a new terminal, or run:  export PATH=\"$bindir:\$PATH\"" ;;
esac
say "  - cubiq new my-game"
say "  - cd my-game"
say "  - Start Claude Code there (run: claude). It reads the .mcp.json that"
say "    'cubiq new' wrote, so it can build the game with the voxel tools."
say "  Docs: $VOXEL_HOME/docs (START_HERE.md, agent-guide.md, scripting.md)"
if [ "$platform" = linux-x86_64 ]; then
    say ""
    say "  Linux without a GPU: rendering needs software Vulkan."
    say "  Install it with: sudo apt-get install -y mesa-vulkan-drivers"
    say "  then run with WGPU_BACKEND=vulkan if needed."
fi
if [ "$modify_path" = 0 ]; then
    say ""
    say "  PATH was not changed (--no-modify-path). Add $bindir to PATH yourself."
fi
