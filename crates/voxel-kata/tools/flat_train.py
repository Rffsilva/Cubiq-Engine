"""Teaches the net in src/flat.rs to tell near from far in a flat picture.

    cargo run --release -p voxel-kata --example flat_poses -- p.f32 p.tsv < LIST
    python flat_train.py p.f32 p.tsv out.net [steps]        (needs jax, optax)

Every example is a second of a real recording, filmed by a made-up camera,
with the errors and gaps pose programs have. Subjects whose number ends in 7
are never learned from: they are for measuring.
"""
import sys, time, functools
import numpy as np, jax, jax.numpy as jnp, optax

W, J, HID, BLOCKS = 17, 16, 512, 3
data = np.fromfile(sys.argv[1], np.float32).reshape(-1, J, 3)
rows = [l.rstrip("\n").split("\t") for l in open(sys.argv[2])]
steps = int(sys.argv[4]) if len(sys.argv) > 4 else 30000
B = 1024

first, count, val = [], [], []
at = 0
for f, v, n in rows:
    n = int(n); s = int(f.split("/")[-1].split("_")[0])
    first.append(at); count.append(n); val.append(s % 10 == 7); at += n
first, count, val = map(np.array, (first, count, val))
assert at == len(data)
variant = np.array([int(r[1]) for r in rows])
# Which poses are asked for how often: every take counts, long ones not in
# proportion, and bodies that lean, crouch or lie more than standing ones.
mid_s, mid_h = data[:, 0:2].mean(1), data[:, 6:8].mean(1)
t = mid_s - mid_h
up = t[:, 1] / np.maximum(np.linalg.norm(t, axis=1), 1e-6)
bent = 1 + 3 * (up < 0.85) + 4 * (up < 0.4) + 2 * (mid_h[:, 1] < 0.4)
w = np.repeat(np.sqrt(count) / count, count) * bent
owner = np.repeat(np.arange(len(first)), count)
def table(mask):
    p = np.where(mask[owner], w, 0); c = np.cumsum(p); return c / c[-1]
train_c, val_c = table(~val), table(val & (variant == 0))
print("poses", at, "takes", len(rows), "held out", int(val.sum()), flush=True)
D = jnp.asarray(data)
SWAP = np.array([1, 0, 3, 2, 5, 4, 7, 6, 9, 8, 11, 10, 12, 13, 15, 14])

def windows(rng, c, n):
    i = np.minimum(np.searchsorted(c, rng.random(n)), at - 1)
    o = owner[i]
    ix = np.clip(i[:, None] + np.arange(W) - W // 2, first[o][:, None], (first[o] + count[o] - 1)[:, None])
    return ix.astype(np.int32)

def rot_y(p, a):
    c, s = jnp.cos(a), jnp.sin(a)
    return jnp.stack([p[..., 0] * c + p[..., 2] * s, p[..., 1], -p[..., 0] * s + p[..., 2] * c], -1)

def norm(v): return v / jnp.maximum(jnp.linalg.norm(v, axis=-1, keepdims=True), 1e-9)

def film(key, ix):
    """Inputs and answers for windows of poses."""
    k = jax.random.split(key, 24); n = ix.shape[0]
    P = D[ix]                                   # n W J 3
    u = lambda i, *s: jax.random.uniform(k[i], (n, *s))
    g = lambda i, *s: jax.random.normal(k[i], (n, *s))
    # The other hand's version of the same movement.
    M = P[:, :, SWAP] * jnp.array([1., 1., -1.])
    P = jnp.where(u(0, 1, 1, 1) < 0.5, M, P)
    P = rot_y(P, u(1, 1, 1) * 2 * jnp.pi)
    c = W // 2
    hip = P[:, :, 6:8].mean(2)
    foot = P[:, :, 10:12]
    speed = jnp.linalg.norm(foot[:, c + 1] - foot[:, c - 1], axis=-1) * 1.75 * 7.5
    stand = (speed < 0.35) & (foot[:, c, :, 1] < 0.09)
    # The camera, in heights of the body: it looks along +x.
    pitch = jnp.clip(jnp.where(u(2) < 0.7, -6 + 8 * g(3), -10 + 22 * g(3)), -55, 40) * jnp.pi / 180
    roll = jnp.where(u(4) < 0.3, g(5) * 0.05, 0.)
    far = jnp.exp(jnp.log(1.3) + u(6) * jnp.log(8.0))
    off = g(7, 2) * 0.12
    fwd = jnp.stack([jnp.cos(pitch), jnp.sin(pitch), 0 * pitch], -1)
    upv = jnp.stack([-jnp.sin(pitch), jnp.cos(pitch), 0 * pitch], -1)
    right = jnp.broadcast_to(jnp.array([0., 0., 1.]), fwd.shape)
    r2 = right * jnp.cos(roll)[:, None] - upv * jnp.sin(roll)[:, None]
    u2 = upv * jnp.cos(roll)[:, None] + right * jnp.sin(roll)[:, None]
    mid = P[:, c].mean(1)
    eye = mid - (fwd + r2 * off[:, :1] + u2 * off[:, 1:]) * far[:, None]
    # Some cameras move in ways nobody wrote down.
    tt = (jnp.arange(W) - c) / 15.0
    drift = jnp.where(u(8, 1) < 0.25, g(9, 3) * 0.25, 0.)[:, None, :] * tt[None, :, None]
    v = P - (eye[:, None] + drift)[:, :, None]
    def cam(v): return jnp.stack([(v * fwd[:, None, None]).sum(-1), (v * u2[:, None, None]).sum(-1), (v * r2[:, None, None]).sum(-1)], -1)
    q = cam(v)
    x = jnp.maximum(q[..., 0], 0.15)
    ray = jnp.stack([q[..., 2] / x, q[..., 1] / x], -1)     # n W J 2
    # What pose programs get wrong.
    sig = jnp.exp(jnp.log(0.006) + 0.7 * g(10)) / far
    jit = g(11, W, J, 2); jit = 0.6 * jit + 0.4 * jnp.roll(jit, 1, 1) + 0.3 * jnp.roll(jit, 2, 1)
    ray = ray + jit * sig[:, None, None, None] + (g(12, J, 2) * (0.010 / far)[:, None, None])[:, None]
    ray = ray * jnp.where(u(13) < 0.5, 1., jnp.exp(0.2 * g(14)))[:, None, None, None]
    # Joints that are never there, or gone for a while.
    never = u(15, J) < 0.03
    never = never.at[:, 14:].set(jnp.where(u(16, 1) < 0.5, True, never[:, 14:]))
    never = never.at[:, 12].set(never[:, 12] | (u(17) < 0.25))
    never = never.at[:, 13].set(never[:, 13] | (u(18) < 0.25))
    a, l = u(19, J) * (W + 8) - 8, 2 + u(20, J) * 8
    f = jnp.arange(W)[None, :, None]
    gone = (u(21, J) < 0.15)[:, None] & (f >= a[:, None]) & (f < (a + l)[:, None])
    see = ~(never[:, None] | gone)
    # In the frame that looks at the body: either level with the ground, or,
    # when nobody says how the camera is tilted, as if it were level.
    known = u(22) < 0.7
    lev = lambda r: jnp.stack([jnp.ones_like(r[..., 0]), r[..., 1], r[..., 0]], -1)
    d = lev(ray)
    def axes(kn):
        # world axes written in the camera's (forward, up, right)
        e = jnp.eye(3)
        world = jnp.stack([jnp.stack([fwd[:, i], u2[:, i], r2[:, i]], -1) for i in range(3)], -1)  # n 3(cam) 3(world)
        return jnp.where(kn[:, None, None], world, e)
    A = axes(known)
    d = jnp.einsum("nwjc,nca->nwja", d, A)
    sc = see[:, c].astype(jnp.float32)
    m = norm((norm(d[:, c]) * sc[..., None]).sum(1) + jnp.array([1e-6, 0, 0]))
    z = norm(jnp.cross(m, jnp.broadcast_to(jnp.array([0., 1., 0.]), m.shape)))
    y = jnp.cross(z, m)
    L = jnp.stack([m, y, z], 1)                 # rows
    e = jnp.einsum("nac,nwjc->nwja", L, d)
    xy = jnp.stack([e[..., 2], e[..., 1]], -1) / jnp.maximum(e[..., :1], 0.2)
    sf = see.astype(jnp.float32)[..., None]
    cen = (xy * sf).sum(2, keepdims=True) / jnp.maximum(sf.sum(2, keepdims=True), 1)
    s = jnp.sqrt((((xy - cen) ** 2) * sf).sum((1, 2, 3)) / jnp.maximum(sf.sum((1, 2, 3)), 1) + 1e-9)
    inp = jnp.concatenate([(xy / s[:, None, None, None] * sf), sf], -1).reshape(n, -1)
    k01 = known.astype(jnp.float32)
    inp = jnp.concatenate([inp, (m[:, 1] * k01)[:, None], k01[:, None], (jnp.log(s) + 2)[:, None]], -1)
    # The answers in that same frame.
    q3 = cam(P[:, c:c + 1] - hip[:, c][:, None, None])[:, 0]
    ans = jnp.einsum("nac,njc->nja", L, jnp.einsum("njc,nca->nja", q3, A))
    upw = jnp.stack([fwd[:, 1], u2[:, 1], r2[:, 1]], -1)
    upw = jnp.einsum("nac,nc->na", L, jnp.einsum("nc,nca->na", upw, A))
    return inp, ans, stand.astype(jnp.float32), upw

IN = W * J * 3 + 3
OUT = J * 5 + 2 + 3
def init(key):
    k = jax.random.split(key, 2 * BLOCKS + 2)
    he = lambda k, i, o, s=1.: (jax.random.normal(k, (i, o)) * s * np.sqrt(2 / i), jnp.zeros(o))
    p = [he(k[0], IN, HID)]
    for b in range(BLOCKS):
        p += [he(k[1 + 2 * b], HID, HID), he(k[2 + 2 * b], HID, HID, 0.1)]
    return p + [he(k[-1], HID, OUT, 0.1)]
def net(p, x):
    lin = lambda q, x: x @ q[0] + q[1]
    h = jax.nn.relu(lin(p[0], x))
    for b in range(BLOCKS):
        h = h + lin(p[2 + 2 * b], jax.nn.relu(lin(p[1 + 2 * b], h)))
    return lin(p[-1], jax.nn.relu(h))

def split(y):
    n = y.shape[0]
    return y[:, :48].reshape(n, J, 3) * 0.2, y[:, 48:80].reshape(n, J, 2), y[:, 80:82], y[:, 82:85]
def loss(p, key, ix):
    inp, ans, stand, up = film(key, ix)
    pos, b, st, u = split(net(p, inp))
    b = jnp.clip(b, -4, 4)
    e = pos - ans
    dz, dx = jnp.abs(e[..., 0]), jnp.sqrt(e[..., 1] ** 2 + e[..., 2] ** 2 + 1e-8)
    lb = b - 3.5
    nll = dz / jnp.exp(lb[..., 0]) + lb[..., 0] + dx / jnp.exp(lb[..., 1]) + 2 * lb[..., 1]
    err = jnp.sqrt((e ** 2).sum(-1) + 1e-8)
    feet = optax.sigmoid_binary_cross_entropy(st, stand).mean()
    total = nll.mean() * 0.3 + err.mean() * 15 + feet * 0.3 + jnp.abs(u - up).mean() * 1.0
    return total, (err[:, :12].mean() * 175, dz[:, :12].mean() * 175, ((st > 0) == (stand > .5)).mean(), jnp.abs(u - up).mean())

p = init(jax.random.PRNGKey(0))
sched = optax.warmup_cosine_decay_schedule(1e-4, 1e-3, 500, steps, 1e-5)
opt = optax.chain(optax.clip_by_global_norm(5.0), optax.adamw(sched, weight_decay=1e-3))
s = opt.init(p); ema = p
@jax.jit
def step(p, s, ema, key, ix):
    (l, m), g = jax.value_and_grad(loss, has_aux=True)(p, key, ix)
    up, s = opt.update(g, s, p); p = optax.apply_updates(p, up)
    return p, s, jax.tree.map(lambda a, b: a * 0.999 + b * 0.001, ema, p), l, m
ev = jax.jit(loss)
rng = np.random.default_rng(1); vr = np.random.default_rng(2)
VAL = [(jax.random.PRNGKey(900 + i), windows(vr, val_c, 2048)) for i in range(6)]
def save(p):
    with open(sys.argv[3], "wb") as f:
        for a, b in p:
            a, b = np.asarray(a).T, np.asarray(b)
            k = np.maximum(np.abs(a).max(1), 1e-9) / 127
            f.write(np.array(a.shape, np.uint32).tobytes()); f.write(k.astype(np.float32).tobytes()); f.write(b.astype(np.float32).tobytes())
            f.write(np.round(a / k[:, None]).astype(np.int8).tobytes())
t0 = time.time(); key = jax.random.PRNGKey(5); run = []
for i in range(1, steps + 1):
    key, k = jax.random.split(key)
    p, s, ema, l, m = step(p, s, ema, k, windows(rng, train_c, B))
    if i % 1000 == 0 or i == 200:
        v = [ev(ema if i > 3000 else p, *x) for x in VAL]
        r = lambda j: float(np.mean([x[1][j] for x in v]))
        print(f"{i} {time.time()-t0:.0f}s train {float(m[0]):.1f} cm | held out {r(0):.2f} cm, depth {r(1):.2f}, feet {r(2):.3f}, up {r(3):.3f}", flush=True)
        save(ema if i > 3000 else p)
