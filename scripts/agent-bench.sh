#!/usr/bin/env bash
# The agent benchmark, live: give every task's brief to a real agent
# (Claude Code, `claude -p`), let it work through the cubiq MCP tools only,
# then score its game. Writes report.md (a table for people) and
# results.json (every score, with the agent's effort).
#
#   scripts/agent-bench.sh [path/to/cubiq] [output folder] [task...]
#
# Needs the `claude` program and ANTHROPIC_API_KEY (or a signed-in claude).
# AGENT_MODEL picks the model (default: claude's own default);
# AGENT_MAX_TURNS caps each attempt (default 120).
# `cubiq agent-bench replay` checks the tasks themselves without an agent
# (CI runs that on every change).
set -u

CUBIQ="${1:-target/release/cubiq}"
OUT="${2:-agent-bench-results}"
shift 2 2>/dev/null || shift $#
TASKS="$*"

if [ ! -x "$CUBIQ" ]; then
    echo "agent-bench: no cubiq program at $CUBIQ (build it: cargo build --release -p voxel-app)" >&2
    exit 2
fi
if ! command -v claude >/dev/null 2>&1; then
    echo "agent-bench: the claude program is not installed (npm install -g @anthropic-ai/claude-code)" >&2
    exit 2
fi
CUBIQ="$(cd "$(dirname "$CUBIQ")" && pwd)/$(basename "$CUBIQ")"
if [ -z "$TASKS" ]; then
    TASKS="$("$CUBIQ" agent-bench list | awk '{print $1}')"
fi
rm -rf "$OUT"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

model_args=()
if [ -n "${AGENT_MODEL:-}" ]; then
    model_args=(--model "$AGENT_MODEL")
fi

rows=""
json="["
sep=""
total=0
max=0
for t in $TASKS; do
    dir="$OUT/$t/game"
    log="$OUT/$t/calls.jsonl"
    mkdir -p "$OUT/$t"
    if ! "$CUBIQ" agent-bench setup "$t" "$dir" >"$OUT/$t/setup.log" 2>&1; then
        echo "$t: set-up failed (see $OUT/$t/setup.log)"
        rows="$rows| $t | set-up failed | | | | |\n"
        continue
    fi
    cat >"$OUT/$t/mcp.json" <<JSON
{"mcpServers": {"cubiq": {"command": "$CUBIQ", "args": ["mcp", "--project", "$dir", "--no-render"],
  "env": {"CUBIQ_CALL_LOG": "$log"}}}}
JSON
    echo "$t: agent working..."
    start=$(date +%s)
    (cd "$dir" && claude -p "$("$CUBIQ" agent-bench prompt "$t")" \
        --mcp-config "$OUT/$t/mcp.json" --strict-mcp-config \
        --allowedTools "mcp__cubiq" --disallowedTools "mcp__cubiq__agent_bench_list,mcp__cubiq__agent_bench_score,Bash,Edit,Write,NotebookEdit,WebFetch,WebSearch" \
        --max-turns "${AGENT_MAX_TURNS:-120}" \
        --output-format json "${model_args[@]}") >"$OUT/$t/agent.json" 2>"$OUT/$t/agent.err"
    secs=$(( $(date +%s) - start ))
    "$CUBIQ" agent-bench score "$t" "$dir" --log "$log" --json "$OUT/$t/score.json" | tee "$OUT/$t/score.txt"
    points=$(python3 -c "import json;print(json.load(open('$OUT/$t/score.json'))['points'])" 2>/dev/null || echo 0)
    tmax=$(python3 -c "import json;print(json.load(open('$OUT/$t/score.json'))['max_points'])" 2>/dev/null || echo 100)
    calls=$(python3 -c "import json;print(json.load(open('$OUT/$t/score.json')).get('effort',{}).get('calls',0))" 2>/dev/null || echo 0)
    cost=$(python3 -c "import json;d=json.load(open('$OUT/$t/agent.json'));print(round(d.get('total_cost_usd',0),2))" 2>/dev/null || echo "?")
    turns=$(python3 -c "import json;d=json.load(open('$OUT/$t/agent.json'));print(d.get('num_turns','?'))" 2>/dev/null || echo "?")
    total=$((total + points))
    max=$((max + tmax))
    rows="$rows| $t | $points / $tmax | $calls | $turns | $secs s | \$$cost |\n"
    json="$json$sep$(cat "$OUT/$t/score.json" 2>/dev/null || echo null)"
    sep=","
done
json="$json]"
echo "$json" >"$OUT/results.json"
{
    echo "# Agent benchmark"
    echo
    echo "Total: **$total / $max** points. Model: ${AGENT_MODEL:-default}. $(date -u +%Y-%m-%dT%H:%MZ)"
    echo
    echo "| task | points | tool calls | turns | time | cost |"
    echo "|---|---|---|---|---|---|"
    printf "%b" "$rows"
} >"$OUT/report.md"
cat "$OUT/report.md"
