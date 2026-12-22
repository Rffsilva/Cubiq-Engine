#!/usr/bin/env python3
"""What see-through water and glass cost: GPU ms of four views of a pool and
a glass house, drawn see-through and solid, in alternating rounds.

    python3 scripts/see-through-bench.py target/release/cubiq [m1|m4] [rounds]

No window. Makes the game "see-through-bench" in a temporary folder.
"""
import json
import statistics
import subprocess
import sys
import tempfile


def box(lo, hi):
    return {"kind": "box", "min": lo, "max": hi}


OPS = [
    {"op": "fill", "shape": box([-8, -4, -6], [8, 0, 6]), "material": "sand"},
    {"op": "carve", "shape": box([-6, -0.75, -4], [6, 0, 4])},
    {"op": "carve", "shape": box([-3, -1.75, -4], [6, 0, 4])},
    {"op": "carve", "shape": box([1, -3.25, -4], [6, 0, 4])},
    {"op": "fill", "shape": box([3, -3.25, 0], [4, -2.25, 1]), "material": "placed"},
    {"op": "fill_water", "at": [4, -0.5, -2], "level": -0.25},
    {"op": "fill", "shape": box([-4, 0, 10], [4, 3.25, 17]), "material": "glass"},
    {"op": "carve", "shape": box([-3.75, 0, 10.25], [3.75, 3, 16.75])},
    {"op": "fill", "shape": box([-2, 0, 13], [-1, 1, 14]), "material": "bark"},
]
VIEWS = {
    "no water in view": ([-30, 6, -30], [-60, 0, -60]),
    "pool": ([-7, 3.2, -7.5], [1.5, -1.2, 0]),
    "pool fills the picture": ([3, 2.2, -3.5], [2.6, -2, 0.5]),
    "under water": ([-2, -1.1, -2.5], [4, -1.9, 1]),
    "glass house": ([-3, 1.8, 6], [0, 1.3, 13]),
}


class Engine:
    def __init__(self, exe, root, *args):
        self.p = subprocess.Popen(
            [exe, *args, "mcp", "--projects-root", root], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL
        )
        self.id = 0
        self.rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "bench", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, m):
        self.p.stdin.write((json.dumps(m) + "\n").encode())
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                sys.exit("the engine stopped")
            m = json.loads(line)
            if m.get("id") == self.id:
                return m["result"]

    def call(self, tool, args):
        r = self.rpc("tools/call", {"name": tool, "arguments": args})
        if r.get("isError"):
            sys.exit(f"{tool}: {r}")
        return r["structuredContent"]


def passes(p):
    ms = {q["name"]: q["ms_median"] for q in p["profile"]["passes"]}
    ms["total"] = sum(ms.values())
    ms["frame"] = p["profile"]["frame_ms_median"]
    return ms


def main():
    exe = sys.argv[1]
    preset = sys.argv[2] if len(sys.argv) > 2 else "m1"
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    got = {}
    for r in range(rounds):
        for mode, flags in (("see-through", []), ("solid", ["--no-see-through"])):
            with tempfile.TemporaryDirectory() as root:
                e = Engine(exe, root, "--preset", preset, *flags)
                e.call("project_create", {"path": "see-through-bench"})
                e.call("world_create", {"name": "w", "generator": "flat", "params": {"height": 0}})
                e.call("edit", {"ops": OPS})
                for view, (eye, at) in VIEWS.items():
                    p = e.call("perf_probe", {"camera": {"position": eye, "look_at": at}, "width": 1280, "height": 800, "frames": 200})
                    for name, ms in passes(p).items():
                        got.setdefault((view, name), {}).setdefault(mode, []).append(ms)
                e.p.kill()
                e.p.wait()
    print(f"{preset}: median GPU ms of {rounds} rounds\n{'view':<24}{'pass':<12}{'see-through':>12}{'solid':>8}")
    for (view, name), by in got.items():
        a, b = (statistics.median(by[m]) if m in by else 0.0 for m in ("see-through", "solid"))
        print(f"{view:<24}{name:<12}{a:>12.2f}{b:>8.2f}")


if __name__ == "__main__":
    main()
