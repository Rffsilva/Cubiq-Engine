#!/usr/bin/env bash
# The bot farm: make a fresh game from every starter template (with a few
# seeds, so the random layouts differ), let bots play each one to the end
# with `voxel check`, and write a report. Run nightly by
# .github/workflows/bot-farm.yml on macOS and Linux; run it by hand with
#
#   scripts/bot-farm.sh [path/to/voxel] [output folder]
#
# Exit code 0 when every game passes (known gaps aside), 1 otherwise.
# report.md is a table for people; results.json has every row.
set -u

VOXEL="${1:-target/release/voxel}"
OUT="${2:-bot-farm}"
TEMPLATES="${FARM_TEMPLATES:-coin_hunt race arena_survival parkour village}"
SEEDS="${FARM_SEEDS:-1 2}"
# Templates the bots cannot finish yet, for a reason written down here:
# they are played and reported, but do not fail the farm.
#   parkour: the bots' path finder does not plan jumps across gaps or
#   rides on moving platforms yet.
KNOWN_GAPS="${FARM_KNOWN_GAPS:-parkour}"

if [ ! -x "$VOXEL" ]; then
    echo "bot-farm: no voxel program at $VOXEL (build it: cargo build --release -p voxel-app)" >&2
    exit 2
fi
rm -rf "$OUT"
mkdir -p "$OUT/games"
OUT="$(cd "$OUT" && pwd)"

failed=0
rows=""
json="["
sep=""
for t in $TEMPLATES; do
    for seed in $SEEDS; do
        name="$(echo "$t" | tr '_' '-')-seed$seed"
        dir="$OUT/games/$name"
        log="$OUT/$name.log"
        known=no
        case " $KNOWN_GAPS " in *" $t "*) known=yes ;; esac
        start=$(date +%s)
        if ! "$VOXEL" new "$dir" --template "$t" --seed "$seed" >"$log" 2>&1; then
            result="FAIL"
            detail="voxel new failed (see $name.log)"
            code=2
        else
            "$VOXEL" check "$dir" --json "$OUT/$name.json" >>"$log" 2>&1
            code=$?
            case $code in
                0) result="PASS"; detail="" ;;
                1) result="FAIL"; detail="$(grep -m1 '^FAIL |' "$log" | cut -d'|' -f6- | sed 's/^ *//')" ;;
                *) result="FAIL"; detail="the check could not run: $(tail -n1 "$log")" ;;
            esac
        fi
        secs=$(( $(date +%s) - start ))
        if [ "$result" = "FAIL" ]; then
            if [ "$known" = yes ]; then
                result="KNOWN GAP"
            else
                failed=1
            fi
        fi
        detail="$(printf '%s' "$detail" | tr '|\n' '/ ' | cut -c1-300)"
        echo "$result  $name  ${secs}s  $detail"
        rows="$rows| $result | $t | $seed | ${secs}s | $detail |"$'\n'
        esc="$(printf '%s' "$detail" | sed 's/\\/\\\\/g; s/"/\\"/g')"
        json="$json$sep{\"template\":\"$t\",\"seed\":$seed,\"result\":\"$result\",\"seconds\":$secs,\"detail\":\"$esc\"}"
        sep=","
    done
done
# The finished example games in examples/games: copied, then checked with
# the settings each one saved in tests/checks/.
EXAMPLES="${FARM_EXAMPLES:-examples/games}"
if [ -d "$EXAMPLES" ]; then
    for src in "$EXAMPLES"/*/; do
        [ -f "$src/voxel.project.toml" ] || continue
        name="example-$(basename "$src")"
        dir="$OUT/games/$name"
        log="$OUT/$name.log"
        start=$(date +%s)
        cp -R "$src" "$dir"
        "$VOXEL" check "$dir" --json "$OUT/$name.json" >"$log" 2>&1
        code=$?
        case $code in
            0) result="PASS"; detail="" ;;
            1) result="FAIL"; detail="$(grep -m1 '^FAIL |' "$log" | cut -d'|' -f6- | sed 's/^ *//')" ;;
            *) result="FAIL"; detail="the check could not run: $(tail -n1 "$log")" ;;
        esac
        [ "$result" = "FAIL" ] && failed=1
        secs=$(( $(date +%s) - start ))
        detail="$(printf '%s' "$detail" | tr '|\n' '/ ' | cut -c1-300)"
        echo "$result  $name  ${secs}s  $detail"
        rows="$rows| $result | $name | - | ${secs}s | $detail |"$'\n'
        esc="$(printf '%s' "$detail" | sed 's/\\/\\\\/g; s/"/\\"/g')"
        json="$json$sep{\"template\":\"$name\",\"seed\":null,\"result\":\"$result\",\"seconds\":$secs,\"detail\":\"$esc\"}"
        sep=","
    done
fi
echo "$json]" >"$OUT/results.json"

{
    echo "# Bot farm: $(uname -s) $(uname -m)"
    echo
    echo "Every starter template made fresh with \`voxel new\`, and every game in examples/games, played to the end by bots with \`voxel check\`."
    echo "Engine: $("$VOXEL" --version 2>/dev/null || echo unknown), $(date -u '+%Y-%m-%d %H:%M UTC')."
    echo
    echo "| Result | Template | Seed | Time | First problem |"
    echo "|---|---|---|---|---|"
    printf '%s' "$rows"
    echo
    if [ $failed = 0 ]; then
        echo "Every game passed."
    else
        echo "Something broke: the logs and each game's full JSON result are in the run's artifacts."
    fi
    if [ -n "$KNOWN_GAPS" ]; then
        echo
        echo "Known gaps (reported, not failing): $KNOWN_GAPS. See the comment at the top of scripts/bot-farm.sh."
    fi
} >"$OUT/report.md"
cat "$OUT/report.md"
exit $failed
