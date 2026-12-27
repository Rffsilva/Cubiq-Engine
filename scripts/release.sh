#!/bin/sh
# Prepare a release: bump the workspace version, commit, tag.
#
#   scripts/release.sh 0.1.0         # or 0.2.0-rc.1 for a prerelease
#
# It does not push. It prints the push command; running that starts the
# Release workflow (.github/workflows/release.yml). See docs/releasing.md.
set -eu

if [ $# -ne 1 ]; then
    echo "usage: $0 <version>   (for example 0.1.0 or 0.2.0-rc.1)" >&2
    exit 64
fi
version=${1#v}
case $version in
    [0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "error: version must look like 1.2.3 or 1.2.3-rc.1, got '$1'" >&2; exit 64 ;;
esac
tag="v$version"

cd "$(dirname "$0")/.."

if [ -n "$(git status --porcelain)" ]; then
    echo "error: the working tree has uncommitted changes; commit or stash them first" >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    echo "error: tag $tag already exists" >&2
    exit 1
fi

# Set version = "..." inside [workspace.package] only.
tmp=$(mktemp)
awk -v v="$version" '
    /^\[/ { in_pkg = ($0 == "[workspace.package]") }
    in_pkg && /^version[[:space:]]*=/ && !done { print "version = \"" v "\""; done = 1; next }
    { print }
    END { if (!done) exit 3 }
' Cargo.toml > "$tmp" || { rm -f "$tmp"; echo "error: no version in [workspace.package] of Cargo.toml" >&2; exit 1; }
cat "$tmp" > Cargo.toml
rm -f "$tmp"

# Refresh the workspace crates' versions in Cargo.lock.
cargo metadata --format-version 1 >/dev/null

# Nothing that games made with the last release rely on may be gone. What
# is new since then is kept from now on (docs/compatibility.md).
if ! cargo run --release -p voxel-app -- contract --against compat/contract.json \
    --allowed compat/allowed.toml --out compat/contract.json; then
    git checkout -- Cargo.toml Cargo.lock
    echo "error: this release would break games; see above" >&2
    exit 1
fi
# The breaks that were allowed are in the new list; start over.
sed '/^\[\[allow\]\]/,$d' compat/allowed.toml > compat/allowed.tmp
mv compat/allowed.tmp compat/allowed.toml

git add Cargo.toml Cargo.lock compat
git commit -m "Release $tag"
git tag -a "$tag" -m "Release $tag"

echo
echo "Committed and tagged $tag. To publish, run:"
echo
echo "  git push origin HEAD $tag"
