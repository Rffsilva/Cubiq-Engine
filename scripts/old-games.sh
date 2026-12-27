#!/usr/bin/env bash
# Does this engine still play the games of older ones? Bots play, with
# `cubiq check`,
#
#   - every starter game as every release made it (the real old program is
#     downloaded and makes it), and
#   - every game of the studio (github.com/Rffsilva/Cubiq-game-studio).
#
#   scripts/old-games.sh [path/to/cubiq] [output folder]
#
# A game counts as broken when this engine fails it twice and the engine it
# worked with (its own release; for the studio's games the latest release)
# passes it. A game that fails with both has a fault of its own: reported,
# not counted. Exit code 0: nothing broke, 1: something did, 2: could not
# run. report.md says what.
#
# Runs before every release and every night (.github/workflows/old-games.yml).
# Needs curl, tar, git and python3. Settings:
#   OLD_RELEASES="v0.2.0 v0.9.0"   only these releases (default: all)
#   STUDIO=folder                  a checkout of the studio's repository
#                                  (default: a fresh clone; "none": skip it)
#   GH_TOKEN                       for GitHub's API limits, if set
set -uo pipefail

ENGINE="${1:-target/release/cubiq}"
OUT="${2:-old-games}"
REPO="Rffsilva/Cubiq-Engine"
STUDIO="${STUDIO:-}"
TEMPLATES="coin_hunt race arena_survival parkour village"
JOBS="${JOBS:-3}"

die() { echo "old-games: $*" >&2; exit 2; }
[ -x "$ENGINE" ] || die "no engine at $ENGINE (build it: cargo build --release -p voxel-app)"
ENGINE="$(cd "$(dirname "$ENGINE")" && pwd)/$(basename "$ENGINE")"
mkdir -p "$OUT" || die "cannot make $OUT"
OUT="$(cd "$OUT" && pwd)"
[ -z "$(ls -A "$OUT")" ] || die "$OUT is not empty; give a new folder"
mkdir "$OUT/engines" "$OUT/games" "$OUT/logs"

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) platform=linux-x86_64 ;;
    Darwin-arm64) platform=macos-arm64 ;;
    *) die "releases have no program for $(uname -s) $(uname -m)" ;;
esac

# --- the old engines

auth=()
[ -z "${GH_TOKEN:-}" ] || auth=(-H "Authorization: Bearer $GH_TOKEN")
# Tag and archive of every published release for this platform, oldest
# first. The archives' names changed once, so they are asked for.
curl -fsSL --retry 3 ${auth[@]+"${auth[@]}"} "https://api.github.com/repos/$REPO/releases?per_page=100" >"$OUT/releases.json" ||
    die "could not list the releases of $REPO"
python3 - "$OUT/releases.json" "$platform" >"$OUT/releases.txt" <<'E' || die "could not read the list of releases"
import json, sys
found = []
for r in json.load(open(sys.argv[1])):
    if r["draft"] or r["prerelease"]:
        continue
    for a in r["assets"]:
        if a["name"].endswith(sys.argv[2] + ".tar.gz"):
            found.append(([int(n) for n in r["tag_name"].lstrip("v").split(".")], r["tag_name"], a["browser_download_url"]))
for _, tag, url in sorted(found):
    print(tag, url)
E
[ -s "$OUT/releases.txt" ] || die "no releases for $platform"
latest="$(tail -n1 "$OUT/releases.txt" | cut -d' ' -f1)"

# The program of a release: old_engine v0.5.0
old_engine() {
    local f
    for f in "$OUT/engines/$1"/*/bin/cubiq "$OUT/engines/$1"/*/bin/voxel; do
        [ -x "$f" ] && { echo "$f"; return; }
    done
}
while read -r tag url; do
    if [ -n "${OLD_RELEASES:-}" ] && [ "$tag" != "$latest" ]; then
        case " $OLD_RELEASES " in *" $tag "*) ;; *) continue ;; esac
    fi
    mkdir "$OUT/engines/$tag"
    curl -fsSL --retry 3 "$url" | tar -xz -C "$OUT/engines/$tag" || die "could not download $url"
    [ -n "$(old_engine "$tag")" ] || die "no program in $url"
done <"$OUT/releases.txt"

# --- the games: one line each in todo.txt, "name<tab>folder<tab>its engine"

: >"$OUT/todo.txt"
for tag in $(cut -d' ' -f1 "$OUT/releases.txt"); do
    [ -d "$OUT/engines/$tag" ] || continue
    case " ${OLD_RELEASES:-$tag} " in *" $tag "*) ;; *) continue ;; esac
    old="$(old_engine "$tag")"
    # v0.1.0 could not make games from templates yet.
    "$old" new --help 2>/dev/null | grep -q -- --template || continue
    for t in $TEMPLATES; do
        dir="$OUT/games/$tag/$t"
        mkdir -p "$OUT/games/$tag"
        "$old" new "$dir" --template "$t" --seed 1 --no-git >"$OUT/logs/$tag-$t.new.log" 2>&1 ||
            die "$tag could not make $t (see $OUT/logs/$tag-$t.new.log)"
        printf '%s\t%s\t%s\n' "$tag-$t" "$dir" "$old" >>"$OUT/todo.txt"
    done
done
if [ "$STUDIO" != none ]; then
    if [ -z "$STUDIO" ]; then
        STUDIO="$OUT/studio"
        git clone -q --depth 1 https://github.com/Rffsilva/Cubiq-game-studio "$STUDIO" || die "could not clone the studio's games"
    fi
    for src in "$STUDIO"/games/*/; do
        [ -f "$src/voxel.project.toml" ] || continue
        name="$(basename "$src")"
        mkdir -p "$OUT/games/studio"
        cp -R "${src%/}" "$OUT/games/studio/$name"
        printf '%s\t%s\t%s\n' "studio-$name" "$OUT/games/studio/$name" "$(old_engine "$latest")" >>"$OUT/todo.txt"
    done
fi
[ -s "$OUT/todo.txt" ] || die "no games to play"

# --- play them

# judge NAME FOLDER OLD_ENGINE: writes logs/NAME.result, "RESULT<tab>why".
# Each run gets a fresh copy: an engine may write into the project.
judge() {
    local name="$1" dir="$2" old="$3" result=PASS why="" log="$OUT/logs/$1"
    try() {
        cp -R "$dir" "$dir.$2" && "$1" check "$dir.$2" >"$log.$2.log" 2>&1
        local code=$?
        rm -rf "${dir:?}.${2:?}"
        return $code
    }
    if ! try "$ENGINE" new && ! try "$ENGINE" again; then
        why="$(grep -m1 '^FAIL |' "$log.again.log" | cut -d'|' -f2- | tr '|\t' '/ ' | sed 's/^ *//' | cut -c1-300)"
        [ -n "$why" ] || why="$(tail -n1 "$log.again.log" | tr '|\t' '/ ' | cut -c1-300)"
        if try "$old" old; then result=BROKEN; else result="OWN FAULT"; fi
    fi
    printf '%s\t%s\n' "$result" "$why" >"$log.result"
    echo "$result  $name  $why"
}
while IFS=$'\t' read -r name dir old; do
    while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do sleep 0.1; done
    judge "$name" "$dir" "$old" &
done <"$OUT/todo.txt"
wait

# --- say so

broken=0 total=0 rows=""
while IFS=$'\t' read -r name _ _; do
    total=$((total + 1))
    IFS=$'\t' read -r result why <"$OUT/logs/$name.result" || die "$name was not judged"
    [ "$result" = PASS ] && continue
    [ "$result" = BROKEN ] && broken=$((broken + 1))
    rows="$rows| $result | $name | $why |"$'\n'
done <"$OUT/todo.txt"
{
    echo "# Old games on this engine"
    echo
    echo "$("$ENGINE" --version) on $(uname -s) $(uname -m) played $total games: starter games as older releases made them, and the studio's games."
    echo
    if [ $broken = 0 ]; then
        echo "None broke."
    else
        echo "**$broken broke**: they pass with the engine they were made with and fail with this one."
    fi
    if [ -n "$rows" ]; then
        echo
        echo "| Result | Game | First problem |"
        echo "|---|---|---|"
        printf '%s' "$rows"
        case "$rows" in *"OWN FAULT"*)
            echo
            echo "OWN FAULT: the game fails with its old engine too."
            ;;
        esac
    fi
} >"$OUT/report.md"
cat "$OUT/report.md"
[ $broken = 0 ]
