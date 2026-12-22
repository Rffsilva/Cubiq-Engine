#!/usr/bin/env python3
"""Packs MakeHuman's base human (CC0) into data/human.bin.

    git clone --depth 1 https://github.com/makehumancommunity/makehuman mh
    python3 -I pack.py mh/makehuman/data ../data/human.bin

Only data files are read; nothing of MakeHuman's program is used. Adults
only: the shape changes for babies and children stay out, and so do those
for breasts and genitals.
"""
import glob, heapq, itertools, json, os, struct, sys, zlib
import numpy as np

D, OUT = sys.argv[1].rstrip("/") + "/", sys.argv[2]

# ---- the base: corners, texture places, faces by group
V, VT, groups, g = [], [], {}, None
for line in open(D + "3dobjs/base.obj"):
    t = line.split()
    if not t:
        continue
    if t[0] == "v":
        V.append([float(x) for x in t[1:4]])
    elif t[0] == "vt":
        VT.append([float(x) for x in t[1:3]])
    elif t[0] == "g":
        g = t[1]
    elif t[0] == "f":
        groups.setdefault(g, []).append([[int(k or 0) - 1 for k in x.split("/")[:2]] for x in t[1:]])
V, VT = np.array(V), np.array(VT)

PARTS = {
    "skin": ["body"],
    "eye": ["helper-l-eye", "helper-r-eye"],
    "lashes": [k for k in groups if "eyelashes" in k],
    "teeth": ["helper-upper-teeth", "helper-lower-teeth"],
    "tongue": ["helper-tongue"],
    "tights": ["helper-tights"],
    "skirt": ["helper-skirt"],
    "hair": ["helper-hair"],
}


def target(name):
    i, d = [], []
    for line in open(D + "targets/" + name + ".target"):
        t = line.split()
        if len(t) == 4 and t[0][0] != "#":
            i.append(int(t[0]))
            d.append([float(x) for x in t[1:]])
    return np.array(i, int), np.array(d).reshape(-1, 3)


# ---- joints: ours, from its skeleton
skel = json.load(open(D + "rigs/default.mhskel"))
weights = json.load(open(D + "rigs/default_weights.mhw"))["weights"]
FINGERS = ["thumb", "index", "middle", "ring", "little"]
J = [("hips", None, "upperleg"), ("spine", "hips", "spine04"), ("chest", "spine", "spine02"), ("neck", "chest", "neck01"),
     ("head", "neck", "head"), ("jaw", "head", "jaw")]
for s, S in (("_l", ".L"), ("_r", ".R")):
    J += [("eye" + s, "head", "eye" + S), ("collar" + s, "chest", "clavicle" + S), ("arm" + s, "collar" + s, "upperarm01" + S),
          ("arm_twist" + s, "arm" + s, "upperarm02" + S), ("elbow" + s, "arm" + s, "lowerarm01" + S),
          ("elbow_twist" + s, "elbow" + s, "lowerarm02" + S), ("hand" + s, "elbow" + s, "wrist" + S)]
    for n, f in enumerate(FINGERS, 1):
        up = "hand" + s
        for k in range(3):
            me = f + ("" if k == 0 else str(k + 1)) + s
            J.append((me, up, f"finger{n}-{k + 1}{S}"))
            up = me
    J += [("leg" + s, "hips", "upperleg01" + S), ("knee" + s, "leg" + s, "lowerleg01" + S), ("foot" + s, "knee" + s, "foot" + S),
          ("toe" + s, "foot" + s, "toe2-1" + S)]
names = [j[0] for j in J]
own = {j[2]: i for i, j in enumerate(J)}
own["root"] = 0


def home(bone):
    # The spine's lowest two belong to the hips; the rest go to the next one up that we have.
    if bone in ("spine05",):
        return 0
    if bone.startswith(("toe", "finger")) and bone not in own:
        if bone.startswith("toe"):
            return names.index("toe" + ("_l" if bone.endswith("L") else "_r"))
    while bone not in own:
        bone = skel["bones"][bone]["parent"]
    return own[bone]


W = np.zeros((len(V), len(J)))
for b, l in weights.items():
    for i, w in l:
        W[i, home(b)] += w


def cube(j):
    if j == "upperleg":
        return skel["joints"]["upperleg01.L____head"] + skel["joints"]["upperleg01.R____head"]
    return skel["joints"][skel["bones"][j]["head"]]


def ends(j):
    return skel["joints"][skel["bones"][j]["tail"]]


cubes = [cube(j[2]) for j in J]
tips = [[] if j[2] == "upperleg" else ends(j[2]) for j in J]

# ---- keep only the corners in use
used = set(itertools.chain(*cubes, *tips))
for p in PARTS.values():
    for k in p:
        used.update(v for f in groups[k] for v, _ in f)
keep = np.array(sorted(used))
new = np.full(len(V), -1)
new[keep] = np.arange(len(keep))

# ---- shape changes
TOPS = ["armslegs", "cheek", "chin", "ears", "eyebrows", "eyes", "forehead", "head", "hip", "macrodetails", "measure", "mouth", "neck",
        "nose", "pelvis", "stomach", "torso"]
blob, targets, face = [], [], []


def zig(a):
    a = a.astype(np.int32)
    return ((a << 1) ^ (a >> 31)).astype("<u2")


mean = V.copy()
for f in sorted(glob.glob(D + "targets/**/*.target", recursive=True)):
    n = f[len(D + "targets/"):-7]
    if n.split("/")[0] not in TOPS or "baby" in n or "child" in n or "bust" in n or "nipple" in n:
        continue
    i, d = target(n)
    if n.startswith("macrodetails/caucasian") and "young" in n:
        mean[i] += d * 0.5
    if n.startswith("macrodetails/universal") and n.endswith("young-averagemuscle-averageweight"):
        mean[i] += d * 0.5
    ok = (new[i] >= 0) if len(i) else np.zeros(0, bool)
    i, d = new[i[ok]], np.rint(d[ok] * 1000).astype(np.int32)  # tenths of a millimetre
    ok = np.abs(d).max(1) > 0 if len(i) else ok[:0]
    i, d = i[ok], d[ok]
    if not len(i):
        # The base itself is one of the mixes: it moves nothing, but is asked for.
        if n.startswith("macrodetails"):
            print("empty:", n)
            targets.append(["macrodetails", n.split("/")[-1], 0])
        continue
    o = np.argsort(i)
    i, d = i[o], d[o]
    di = np.diff(i, prepend=0).astype("<u2")
    u = zig(np.diff(d, axis=0, prepend=np.zeros((1, 3), int))).T.copy()
    raw = di.tobytes() + (u & 255).astype("u1").tobytes() + (u >> 8).astype("u1").tobytes()
    name = n.split("/", 1)[1].split("/")[-1]
    targets.append([n.split("/")[0], name, len(i)])
    blob.append(raw)

# ---- brows: a strip of skin over each eye
eye = mean[np.unique([v for v, t in sum(groups["helper-l-eye"], [])])].mean(0)
print("eye at", eye)


def is_brow(vs):
    p = mean[vs].mean(0)
    x, y = abs(p[0]), p[1] - eye[1]
    return 0.09 < x < 0.56 and 0.09 + 0.06 * min(1, x / 0.3) < y < 0.27 and p[2] > 0.8

# ---- points: a corner with a place in the texture
points, at_point, lists = [], {}, {}


def point(v, uv, lift=0):
    k = (v, uv, lift)
    if k not in at_point:
        at_point[k] = len(points)
        points.append((v, uv, lift))
    return at_point[k]


def split(q):
    if len(q) == 3 or q[2] == q[3]:
        return [q[:3]]
    p = [mean[points[k][0]] for k in q]
    if np.linalg.norm(p[0] - p[2]) <= np.linalg.norm(p[1] - p[3]):
        return [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]
    return [[q[0], q[1], q[3]], [q[1], q[2], q[3]]]


for part, gs in PARTS.items():
    l = []
    for k in gs:
        for f in groups[k]:
            l += split([point(v, tuple(VT[t])) for v, t in f])
    lists[part] = l
brow = []
for f in groups["body"]:
    if is_brow([v for v, _ in f]):
        brow.append([v for v, _ in f])
l = []
for s in (1, -1):
    mine = [f for f in brow if np.sign(mean[f][:, 0].mean()) == s]
    x = np.abs(mean[np.unique(mine)][:, 0])
    y = mean[np.unique(mine)][:, 1]
    print("brow", s, len(mine), "faces", x.min(), x.max(), y.min(), y.max())
    put = lambda v: ((abs(mean[v][0]) - x.min()) / np.ptp(x), (mean[v][1] - y.min()) / np.ptp(y))
    for f in mine:
        l += split([point(v, put(v), 1) for v in f])
lists["brows"] = l
front = max((p for t in lists["eye"] for p in t if V[points[p][0]][0] > 0), key=lambda p: V[points[p][0]][2])
print("middle of the left eye in the texture", points[front][1], "all", *(f([points[p][1][k] for t in lists["eye"] for p in t]) for k in (0, 1) for f in (min, max)))


# ---- coarser copies: whole corners folded into neighbours, so that nothing
# but the list of triangles changes
def coarser(tris, wants):
    tris = [list(t) for t in tris]
    alive = [True] * len(tris)
    corner = lambda p: points[p][0]
    pos = mean
    around, wedges = {}, {}
    for n, t in enumerate(tris):
        for p in t:
            around.setdefault(corner(p), set()).add(n)
            wedges.setdefault(corner(p), set()).add(p)
    Q = {v: np.zeros((4, 4)) for v in around}
    edges = {}
    for t in tris:
        a, b, c = (pos[corner(p)] for p in t)
        n = np.cross(b - a, c - a)
        area = np.linalg.norm(n)
        if area < 1e-12:
            continue
        n /= area
        q = np.append(n, -n @ a)
        for p in t:
            Q[corner(p)] += np.outer(q, q) * area
        for k in range(3):
            e = tuple(sorted((corner(t[k]), corner(t[(k + 1) % 3]))))
            edges[e] = edges.get(e, 0) + 1
    rim = set()
    for (a, b), n in edges.items():
        if n == 1:
            rim.update((a, b))
            # A wall along the rim keeps it where it is.
            d = pos[b] - pos[a]
            t = next(t for t in (tris[k] for k in around[a] & around[b]))
            p = [pos[corner(x)] for x in t]
            w = np.cross(np.cross(p[1] - p[0], p[2] - p[0]), d)
            w /= np.linalg.norm(w) + 1e-12
            q = np.append(w, -w @ pos[a])
            for v in (a, b):
                Q[v] += np.outer(q, q) * (d @ d) * 4
    top = pos[:, 1].max()

    def dear(v):
        p = pos[v]
        if p[1] > top - 2.3 and p[2] > 0.55:
            return 9.0  # the face
        if p[1] > top - 2.3:
            return 3.0
        return 4.0 if abs(p[0]) > 4.1 else 1.0  # hands

    def cost(u, v):
        p = np.append(pos[v], 1)
        return float(p @ (Q[u] + Q[v]) @ p) * dear(u) + 1e-7 * float(((pos[u] - pos[v]) ** 2).sum())

    def near(v):
        return {corner(p) for n in around[v] for p in tris[n]} - {v}

    heap = [(cost(u, v), u, v, 0, 0) for e in edges for u, v in (e, e[::-1])]
    heapq.heapify(heap)
    age = dict.fromkeys(around, 0)
    count, out = len(tris), []
    for want in wants:
        while count > want and heap:
            c, u, v, au, av = heapq.heappop(heap)
            if u not in around or v not in around or age[u] != au or age[v] != av:
                continue
            both = around[u] & around[v]
            if not both or (u in rim and (v not in rim or len(both) != 1)):
                continue
            if len(near(u) & near(v)) > len(both):
                continue
            # Every texture place of the one must have its match on the other.
            to = {}
            for n in both:
                pu = next(p for p in tris[n] if corner(p) == u)
                pv = next(p for p in tris[n] if corner(p) == v)
                to[pu] = pv
            live = {p for n in around[u] for p in tris[n] if corner(p) == u}
            if not live <= set(to):
                continue
            bad = False
            for n in around[u] - both:
                p = [pos[corner(x)] for x in tris[n]]
                q = [pos[v] if corner(x) == u else pos[corner(x)] for x in tris[n]]
                a, b = np.cross(p[1] - p[0], p[2] - p[0]), np.cross(q[1] - q[0], q[2] - q[0])
                if a @ b < 0.25 * np.linalg.norm(a) * np.linalg.norm(b) or np.linalg.norm(b) < 1e-9:
                    bad = True
                    break
            if bad:
                continue
            for n in both:
                alive[n] = False
                count -= 1
                for p in tris[n]:
                    around[corner(p)].discard(n)
            for n in list(around[u]):
                tris[n] = [to[p] if corner(p) == u else p for p in tris[n]]
                around[v].add(n)
            del around[u]
            Q[v] = Q[v] + Q[u]
            age[v] += 1
            for w in near(v):
                heapq.heappush(heap, (cost(v, w), v, w, age[v], age[w]))
                heapq.heappush(heap, (cost(w, v), w, v, age[w], age[v]))
        out.append([t for t, a in zip(tris, alive) if a])
        print("  ", want, "->", count)
    return out


WANT = {"skin": [7000, 2300, 580], "eye": [160, 40, 0], "tights": [2200, 800, 240], "skirt": [600, 260, 100], "hair": [200, 120, 60],
        "teeth": [60, 0, 0], "tongue": [0, 0, 0], "lashes": [90, 0, 0], "brows": [30, 16, 0]}
head = {"scale": 0.0001, "corners": len(keep), "points": 0, "joints": [], "targets": targets, "parts": []}
body = []
for part, l in lists.items():
    print(part, len(l))
    levels = [l] + ([[]] * 3 if not any(WANT[part]) else coarser(l, [w for w in WANT[part] if w]))
    levels += [[]] * (4 - len(levels))
    if part == "skin":
        skins = levels
    head["parts"].append([part, [len(x) for x in levels]])
    body.append(np.array([k for x in levels for t in x for k in t], "<u2").tobytes())
# ---- the skin that shows when the tights are worn: head, neck, hands
tri = np.array([[points[p][0] for p in t] for t in lists["tights"]])
w = np.array([(a, b, 6 - a - b) for a in range(7) for b in range(7 - a)]) / 6
cloth = np.einsum("kj,tjc->tkc", w, mean[tri]).reshape(-1, 3)
sides = {}
for t in tri:
    for a, b in ((0, 1), (1, 2), (2, 0)):
        e = tuple(sorted((t[a], t[b])))
        sides[e] = sides.get(e, 0) + 1
hem = np.array([mean[a] * k + mean[b] * (1 - k) for (a, b), n in sides.items() if n == 1 for k in (0, 0.25, 0.5, 0.75)])
far = lambda p, q: np.sqrt(((p[:, None] - q[None]) ** 2).sum(2).min(1))
open_ = [i for i, n in enumerate(names) if n.startswith(("head", "jaw", "eye", "hand", *FINGERS))]
under = {}
vs = np.unique([points[p][0] for t in lists["skin"] for p in t])
for k in range(0, len(vs), 200):
    p = mean[vs[k : k + 200]]
    for v, a, b in zip(vs[k : k + 200], far(p, cloth), far(p, hem)):
        under[v] = a < 0.35 and b > 0.22 and W[v, open_].sum() < 0.3
bare = [[t for t in l if not all(under[points[p][0]] for p in t)] for l in skins]
head["parts"].append(["bare", [len(x) for x in bare]])
print("bare", [len(x) for x in bare])
body.append(np.array([k for x in bare for t in x for k in t], "<u2").tobytes())
assert len(points) < 65536
head["points"] = len(points)
for (n, up, _), c, t in zip(J, cubes, tips):
    head["joints"].append([n, names.index(up) if up else -1, new[c].tolist(), new[t].tolist() if t else []])

top = np.argsort(-W, axis=1)[:, :4]
val = np.take_along_axis(W, top, 1)
val /= np.maximum(val.sum(1, keepdims=True), 1e-9)
data = [np.rint(V[keep] * 1000).astype("<i4").tobytes(), top[keep].astype("u1").tobytes(), np.rint(val[keep] * 65535).astype("<u2").tobytes(),
        new[[p[0] for p in points]].astype("<u2").tobytes(), np.array([p[2] for p in points], "u1").tobytes(),
        np.array([p[1] for p in points], "<f4").tobytes()] + body + blob
h = json.dumps(head, separators=(",", ":")).encode()
raw = struct.pack("<I", len(h)) + h + b"".join(data)
open(OUT, "wb").write(zlib.compress(raw, 9))
print(len(keep), "corners", len(points), "points", len(targets), "changes", len(raw), "->", os.path.getsize(OUT))
