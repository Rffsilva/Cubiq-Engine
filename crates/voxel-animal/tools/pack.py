#!/usr/bin/env python3
"""Packs the prepared animals into data/animals.bin.

    python3 pack.py FOLDER ../data/animals.bin

FOLDER holds one rig_NAME.npy for each animal: its parts (points, triangles,
weights over the joints), its joints and its eye, one unit from tail to nose,
nose to +x, up +y, feet at 0. data/README.md says where each came from and
what was done to it.
"""
import glob, json, os, struct, sys, zlib
import numpy as np


def planes(a):
    """Low bytes, then high bytes: packs smaller."""
    a = np.asarray(a, np.uint16)
    return (a & 255).astype(np.uint8).tobytes() + (a >> 8).astype(np.uint8).tobytes()


def zig(a):
    a = np.asarray(a, np.int32)
    return ((a << 1) ^ (a >> 31)) & 0xFFFF


def order(t):
    """Triangles so that each shares an edge with one before it, if it can."""
    edge = {}
    for i, f in enumerate(t):
        for k in range(3):
            edge.setdefault(tuple(sorted((f[k], f[(k + 1) % 3]))), []).append(i)
    seen, out = np.zeros(len(t), bool), []
    for s in range(len(t)):
        todo = [s]
        while todo:
            i = todo.pop()
            if seen[i]:
                continue
            seen[i] = True
            out.append(i)
            for k in range(3):
                todo += [j for j in edge[tuple(sorted((t[i][k], t[i][(k + 1) % 3])))] if not seen[j]]
    return t[out]


head, blob = [], b""
for path in sorted(glob.glob(os.path.join(sys.argv[1], "rig_*.npy"))):
    o = np.load(path, allow_pickle=True).item()
    names = [j[0] for j in o["joints"]]
    every = np.concatenate([p[1] for p in o["parts"]])
    lo, size = every.min(0), float((every.max(0) - every.min(0)).max())
    h = dict(name=o["name"], joints=[[n, names.index(p) if p else -1, a, b] for n, p, a, b in o["joints"]],
             eye=o["eye"] or None, lo=[round(float(x), 5) for x in lo], size=round(size, 5), parts=[])
    for name, v, t, w in o["parts"]:
        t = order(np.asarray(t))
        new, k = np.full(len(v), -1), 0
        for i in t.reshape(-1):
            if new[i] < 0:
                new[i] = k
                k += 1
        old = np.argsort(np.where(new < 0, 1 << 30, new), kind="stable")[:k]
        v, w, t = v[old], w[old], new[t]
        q = np.round((v - lo) / size * 16383).astype(np.int32)
        for c in range(3):
            blob += planes(zig(np.diff(q[:, c], prepend=0)))
        top, code = 0, []
        for i in t.reshape(-1):
            code.append(top - i)
            top = max(top, i + 1)
        blob += planes(code)
        j = np.argsort(-w, 1)[:, :3]
        x = np.take_along_axis(w, j, 1)
        x = np.round(x / x.sum(1, keepdims=True) * 255).astype(np.uint8)
        j = np.where(x > 0, j, 0)
        blob += b"".join(j[:, c].astype(np.uint8).tobytes() for c in range(3)) + b"".join(x[:, c].tobytes() for c in range(1, 3))
        h["parts"].append([name, len(v), len(t)])
    head.append(h)
j = json.dumps(head, separators=(",", ":")).encode()
raw = struct.pack("<I", len(j)) + j + blob
open(sys.argv[2], "wb").write(zlib.compress(raw, 9))
print(len(head), "animals", len(raw), "bytes, packed", os.path.getsize(sys.argv[2]))
