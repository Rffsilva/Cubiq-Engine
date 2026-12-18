#!/bin/sh
# Build a release archive for one platform.
#
#   scripts/make-archive.sh <tag> <platform> <binary> <outdir>
#
# Writes <outdir>/voxel-<tag>-<platform>.tar.gz whose single top folder
# voxel-<tag>-<platform>/ holds bin/voxel, README.md, LICENSE (if any) and
# docs/. Windows platforms (windows-*) get bin/voxel.exe in a .zip instead,
# made with 7z (on GitHub's Windows runners) or zip. Run from anywhere;
# paths in the repo are found from this script.
set -eu

if [ $# -ne 4 ]; then
    echo "usage: $0 <tag> <platform> <binary> <outdir>" >&2
    exit 64
fi
tag=$1
platform=$2
binary=$3
outdir=$4

root=$(cd "$(dirname "$0")/.." && pwd)
[ -f "$binary" ] || { echo "error: binary not found: $binary" >&2; exit 1; }

name="voxel-$tag-$platform"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT INT TERM
dir="$stage/$name"
mkdir -p "$dir/bin" "$dir/docs"

case $platform in
    windows-*) exe=voxel.exe ;;
    *) exe=voxel ;;
esac
cp "$binary" "$dir/bin/$exe"
chmod 755 "$dir/bin/$exe"
cp "$root/README.md" "$dir/"
for f in LICENSE LICENSE.md LICENSE.txt LICENSE-MIT LICENSE-APACHE; do
    if [ -f "$root/$f" ]; then cp "$root/$f" "$dir/"; fi
done
if [ -f "$root/START_HERE.md" ]; then cp "$root/START_HERE.md" "$dir/docs/"; fi
for f in "$root"/docs/*.md; do
    case $f in */releasing.md) continue ;; esac  # maintainer-only
    if [ -f "$f" ]; then cp "$f" "$dir/docs/"; fi
done
cp "$root/crates/voxel-mcp/src/guide.md" "$dir/docs/agent-guide.md"
cp "$root/crates/voxel-script/src/api.md" "$dir/docs/scripting.md"
printf '%s\n' "$tag" > "$dir/VERSION"

mkdir -p "$outdir"
outdir=$(cd "$outdir" && pwd)
case $platform in
    windows-*)
        rm -f "$outdir/$name.zip"
        if command -v 7z >/dev/null 2>&1; then
            (cd "$stage" && 7z a -tzip -bd -bso0 "$outdir/$name.zip" "$name")
        elif command -v zip >/dev/null 2>&1; then
            (cd "$stage" && zip -q -r -X "$outdir/$name.zip" "$name")
        else
            echo "error: need 7z or zip to make $name.zip" >&2
            exit 1
        fi
        echo "$outdir/$name.zip"
        ;;
    *)
        tar -C "$stage" -czf "$outdir/$name.tar.gz" "$name"
        echo "$outdir/$name.tar.gz"
        ;;
esac
