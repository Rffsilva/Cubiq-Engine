//! Fighters made of sticks with their effects, quickly: a scene without a
//! world, to try effects on movement.
//!
//! `cargo run --release -p voxel-render --example flare_fight -- SCENE_DIR OUT.png|OUT.mp4 [from to [count]] [--size 640] [--fps 24]`
//!
//! SCENE_DIR/scene.json: `{"seconds": 6, "a": {"at": [x,z], "face": deg, "scale": 1}, "b": ..}` with
//! a.kata, b.kata.. beside it (`"kata": "file or ready move"` to name another), and
//! SCENE_DIR/flares.json: `{"camera": [..], "flares": [..]}`, see `Cue` and `Key` below. Effects are
//! `NAME.flare` in SCENE_DIR, else ready ones. (Software GPU: `WGPU_BACKEND=vulkan`.)

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use glam::{DQuat, DVec3, Vec3};
use serde_json::Value;
use voxel_flare::{Flare, Frame, Limb, Play, Spot, Stage, View};
use voxel_kata::motion::{Motion, Placed};
use voxel_render::GpuContext;
use voxel_render::flare::{Backdrop, FlarePass};

struct Fighter {
    motion: Motion,
    at: DVec3,
    turn: DQuat,
    scale: f64,
    color: Vec3,
    /// Seconds it shows.
    show: [f64; 2],
    ghost: bool,
}

const THICK: &[(&str, f64)] = &[
    ("hips", 0.12),
    ("spine", 0.12),
    ("chest", 0.14),
    ("neck", 0.05),
    ("head", 0.1),
    ("collar", 0.06),
    ("arm", 0.05),
    ("elbow", 0.042),
    ("hand", 0.045),
    ("leg", 0.08),
    ("knee", 0.055),
    ("foot", 0.045),
    ("toe", 0.035),
];

impl Fighter {
    fn placed(&self, t: f64) -> Placed {
        let (root, turns) = self.motion.at(t.max(0.0));
        voxel_kata::motion::place(&self.motion.body, root, &turns)
    }
    fn world(&self, p: DVec3) -> DVec3 {
        self.at + self.turn * (p * self.scale)
    }
    fn limbs(&self, t: f64) -> Vec<Limb> {
        let body = &self.motion.body;
        let p = self.placed(t);
        let thick = |i: usize| THICK.iter().find(|x| body.bones[i].name.starts_with(x.0)).map_or(0.04, |x| x.1) * self.scale;
        let joints = (0..body.bones.len()).filter_map(|i| {
            let q = body.bones[i].parent?;
            Some((q, p.at[q], p.at[i]))
        });
        let ends = (0..body.bones.len())
            .filter(|i| !body.bones.iter().any(|b| b.parent == Some(*i)))
            .map(|i| (i, p.at[i], p.end(body, i)));
        joints
            .chain(ends)
            .map(|(i, a, b)| Limb {
                ends: [self.world(a), self.world(b)],
                radius: thick(i) as f32,
            })
            .collect()
    }
    fn spot(&self, name: &str, t: f64) -> Option<Spot> {
        let body = &self.motion.body;
        let p = self.placed(t);
        let height = (body.height() * self.scale) as f32;
        let feet = self.world(DVec3::new(p.at[0].x, voxel_kata::motion::lowest(body, &p), p.at[0].z));
        let yaw = voxel_kata::motion::heading(p.rot[0]);
        let ahead = self.turn * (DQuat::from_rotation_y(-yaw) * DVec3::X);
        let whole = |s: Spot| Spot {
            height,
            breadth: height * 0.3,
            ..s
        };
        if name == "body" {
            return Some(whole(Spot {
                dir: ahead.as_vec3(),
                ..Spot::at(feet)
            }));
        }
        if let Some(h) = self.motion.body.held.iter().find(|h| h.name == name) {
            let ends = [self.world(h.fist(&p)), self.world(h.tip(&p))];
            return Some(whole(Spot {
                dir: (ends[1] - ends[0]).normalize().as_vec3(),
                line: Some(ends),
                ..Spot::at(ends[1])
            }));
        }
        let i = body.bones.iter().position(|b| b.name == name)?;
        let ends = [self.world(p.at[i]), self.world(p.end(body, i))];
        Some(whole(Spot {
            dir: (ends[1] - ends[0]).normalize_or(DVec3::Y).as_vec3(),
            line: Some(ends),
            ..Spot::at(if name.starts_with("hand") || name.starts_with("foot") {
                ends[1]
            } else {
                (ends[0] + ends[1]) * 0.5
            })
        }))
    }
}

/// One effect of flares.json:
/// `{"name", "at": s, "until": s, "on": "a" or "a.hand_r", "pos": [x,y,z], "dir": [x,y,z], "target": "b" or "b.chest" or [x,y,z],
///   "stay": true (stays where it began), "scale", "colors": {"main": "#.."}}`.
struct Cue {
    flare: Flare,
    play: Play,
    on: Option<String>,
    pos: Option<DVec3>,
    dir: Option<Vec3>,
    target: Option<Value>,
    stay: bool,
}

/// A camera key: `{"t", "pos": [x,y,z], "look": [x,y,z] or "a" or "ab" (between them), "fov": deg, "cut": true}`; between
/// keys it glides. Without keys it stands to the side and holds everyone in view.
struct Key {
    t: f64,
    pos: DVec3,
    look: Value,
    fov: f64,
    cut: bool,
}

struct World {
    who: BTreeMap<String, Fighter>,
}

fn vec3(v: &Value) -> Option<DVec3> {
    let a = v.as_array()?;
    Some(DVec3::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?))
}

impl World {
    fn place(&self, who: &str, t: f64) -> Option<Spot> {
        let (a, part) = who.split_once('.').unwrap_or((who, "body"));
        self.who.get(a)?.spot(part, t)
    }
    fn point(&self, v: &Value, t: f64) -> Option<Spot> {
        vec3(v).map(Spot::at).or_else(|| self.place(v.as_str()?, t))
    }
}

struct On<'a>(&'a Cue, &'a World);

impl Stage for On<'_> {
    fn spot(&self, name: &str, t: f64) -> Option<Spot> {
        let (c, w) = (self.0, self.1);
        let owner = c.on.as_deref().map(|o| o.split('.').next().unwrap_or(o));
        match name {
            "here" => {
                let t = if c.stay || (!c.flare.loops && c.on.as_deref().is_some_and(|o| !o.contains('.'))) {
                    t.min(c.play.start)
                } else {
                    t
                };
                let mut s = match (&c.on, c.pos) {
                    (_, Some(p)) => Spot::at(p),
                    (Some(o), _) => w.place(o, t)?,
                    _ => return None,
                };
                if let Some(d) = c.dir {
                    s.dir = d.normalize_or(Vec3::Y);
                }
                Some(s)
            }
            "target" => w.point(c.target.as_ref()?, t),
            "ground" => Some(Spot::at(DVec3::ZERO)),
            part => match part.split_once('.') {
                // A film may also name another fighter's part.
                Some(_) => w.place(part, t),
                None => w.who.get(owner?)?.spot(part, t),
            },
        }
    }
    fn limbs(&self, name: &str, t: f64) -> Vec<Limb> {
        let id = if name == "target" {
            self.0.target.as_ref().and_then(|v| v.as_str())
        } else {
            self.0.on.as_deref()
        };
        id.and_then(|o| self.1.who.get(o.split('.').next()?))
            .map(|f| f.limbs(t))
            .unwrap_or_default()
    }
}

fn cap_hit(o: Vec3, d: Vec3, a: Vec3, b: Vec3, r: f32) -> Option<(f32, Vec3)> {
    let (ba, oa) = (b - a, o - a);
    let (baba, bard, baoa) = (ba.dot(ba), ba.dot(d), ba.dot(oa));
    let (rdoa, oaoa) = (d.dot(oa), oa.dot(oa));
    let k = baba - bard * bard;
    let kb = baba * rdoa - baoa * bard;
    let kc = baba * oaoa - baoa * baoa - r * r * baba;
    let h = kb * kb - k * kc;
    if h < 0.0 {
        return None;
    }
    let t = (-kb - h.sqrt()) / k.max(1e-9);
    let y = baoa + t * bard;
    let (t, y) = if y > 0.0 && y < baba {
        (t, y)
    } else {
        let oc = if y <= 0.0 { oa } else { o - b };
        let (b1, c1) = (d.dot(oc), oc.dot(oc) - r * r);
        let h = b1 * b1 - c1;
        if h <= 0.0 {
            return None;
        }
        (-b1 - h.sqrt(), y.clamp(0.0, baba))
    };
    (t > 0.0).then(|| (t, (o + d * t - (a + ba * (y / baba.max(1e-9)))) / r))
}

fn srgb(c: Vec3) -> [u8; 4] {
    let f = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        ((if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }) * 255.0
            + 0.5) as u8
    };
    [f(c.x), f(c.y), f(c.z), 255]
}

type Stick = (Vec3, Vec3, f32, Vec3);

/// The fighters over a floor, flat shaded, and how far everything is.
fn backdrop(v: &View, size: (u32, u32), sticks: &[Stick], lamps: &[voxel_flare::Lamp], night: f32) -> (Vec<u8>, Vec<f32>) {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let half = (v.hfov * 0.5).tan();
    let (r, u) = (v.right * half, v.up * half * h as f32 / w as f32);
    let mut px = vec![0u8; w * h * 4];
    let mut far = vec![1e9f32; w * h];
    let sun = Vec3::new(-0.4, 0.8, 0.45).normalize();
    let eye = v.eye;
    // Which pixels a stick can touch.
    let rects: Vec<[f32; 4]> = sticks
        .iter()
        .map(|s| {
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for p in [s.0, s.1] {
                let z = p.dot(v.forward);
                if z < s.2 + 0.05 {
                    return [0.0, 0.0, w as f32, h as f32];
                }
                let (x, y) = (p.dot(v.right) / (z * half), p.dot(v.up) / (z * half * h as f32 / w as f32));
                let (x, y) = ((x * 0.5 + 0.5) * w as f32, (0.5 - y * 0.5) * h as f32);
                let m = s.2 / (z * half) * 0.5 * w as f32 * 1.6 + 2.0;
                b = [b[0].min(x - m), b[1].min(y - m), b[2].max(x + m), b[3].max(y + m)];
            }
            b
        })
        .collect();
    let rows = h.div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get()));
    std::thread::scope(|s| {
        for (part, (px, far)) in px.chunks_mut(rows * w * 4).zip(far.chunks_mut(rows * w)).enumerate() {
            let rects = &rects;
            s.spawn(move || {
                for (i, far) in far.iter_mut().enumerate() {
                    let (x, y) = (i % w, part * rows + i / w);
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let d = (v.forward + r * (fx / w as f32 * 2.0 - 1.0) + u * (1.0 - fy / h as f32 * 2.0)).normalize();
                    let up = d.y.max(0.0);
                    let mut c = Vec3::new(0.42, 0.33, 0.36).lerp(Vec3::new(0.10, 0.14, 0.30), (up * 2.0).min(1.0)) * night;
                    let mut hit = 1e9f32;
                    let mut n = Vec3::Y;
                    let mut paint = None;
                    let t = -(eye.y as f32) / d.y;
                    if t > 0.0 && t < 300.0 {
                        hit = t;
                        let (gx, gz) = (eye.x + (d.x * t) as f64, eye.z + (d.z * t) as f64);
                        let odd = (gx.floor() + gz.floor()).rem_euclid(2.0) as f32;
                        paint = Some(Vec3::splat(0.17 + 0.05 * (odd - 0.5) * (1.0 - t / 60.0).max(0.0)));
                    }
                    for (st, q) in sticks.iter().zip(rects) {
                        if fx < q[0] || fy < q[1] || fx > q[2] || fy > q[3] {
                            continue;
                        }
                        if let Some((t, m)) = cap_hit(Vec3::ZERO, d, st.0, st.1, st.2)
                            && t < hit
                        {
                            (hit, n, paint) = (t, m, Some(st.3));
                        }
                    }
                    if let Some(p) = paint {
                        let lit = n.dot(sun);
                        let mut light = Vec3::splat(if lit > 0.35 { 1.0 } else { 0.55 }) * night;
                        let at = eye + (d * hit).as_dvec3();
                        for l in lamps {
                            let to = (l.pos - at).as_vec3();
                            let k = (1.0 - to.length() / l.radius).max(0.0);
                            light += Vec3::from(l.color) * (l.strength * k * k * (0.35 + 0.65 * n.dot(to.normalize_or(n)).max(0.0)));
                        }
                        let mut q = p * light;
                        if hit > 40.0 {
                            q = q.lerp(c, ((hit - 40.0) / 120.0).min(1.0));
                        }
                        c = q;
                        *far = hit;
                    }
                    px[i * 4..i * 4 + 4].copy_from_slice(&srgb(c));
                }
            });
        }
    });
    (px, far)
}

fn wait<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut c = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut c) {
            return v;
        }
        std::thread::yield_now();
    }
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut opt = |name: &str, usual: f64| -> f64 {
        match a.iter().position(|x| x == name) {
            Some(i) => {
                let v = a[i + 1].parse().expect("a number");
                a.drain(i..i + 2);
                v
            }
            None => usual,
        }
    };
    let (width, fps) = (opt("--size", 640.0) as u32 / 2 * 2, opt("--fps", 24.0));
    if a.len() < 2 {
        eprintln!("flare_fight SCENE_DIR OUT.png|OUT.mp4 [from to [count]] [--size W] [--fps F]");
        std::process::exit(2);
    }
    let dir = Path::new(&a[0]);
    let read = |p: &str| -> Value {
        let t = std::fs::read_to_string(dir.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
        serde_json::from_str(&t).unwrap_or_else(|e| panic!("{p}: {e}"))
    };
    let scene = read("scene.json");
    let plan = if dir.join("flares.json").exists() {
        read("flares.json")
    } else {
        Value::Null
    };
    let colors = [0x5a96ff, 0xff9646, 0xaa6eff, 0x6edc8c, 0xf0dc5a, 0xe66ea0];
    let mut w = World { who: BTreeMap::new() };
    let mut last = 0.0f64;
    for (i, k) in ["a", "b", "c", "d", "e", "f"].into_iter().enumerate() {
        let s = &scene[k];
        let file = s["kata"].as_str().map_or(format!("{k}.kata"), Into::into);
        let text = std::fs::read_to_string(dir.join(&file))
            .ok()
            .or_else(|| voxel_kata::moves::source(&file).map(Into::into));
        let (true, Some(text)) = (s.is_object(), text) else { continue };
        let kata = voxel_kata::lang::parse(&text).unwrap_or_else(|e| panic!("{file}: {e:?}"));
        let motion = kata.motion(120.0);
        last = last.max(motion.length());
        let c = colors[i];
        let lin = |s: u32| (((c >> s) & 255) as f32 / 255.0).powf(2.2);
        let show = s["show"]
            .as_array()
            .map_or([0.0, 1e9], |a| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(1e9)]);
        w.who.insert(
            k.into(),
            Fighter {
                motion,
                at: DVec3::new(
                    s["at"][0].as_f64().unwrap_or(0.0),
                    s["at"][2].as_f64().unwrap_or(0.0),
                    s["at"][1].as_f64().unwrap_or(0.0),
                ),
                turn: DQuat::from_rotation_y(-s["face"].as_f64().unwrap_or(0.0).to_radians()),
                scale: s["scale"].as_f64().unwrap_or(1.0),
                color: Vec3::new(lin(16), lin(8), lin(0)),
                show,
                ghost: s["hidden"].as_bool().unwrap_or(false),
            },
        );
    }
    let find = |n: &str| {
        std::fs::read_to_string(dir.join(format!("{n}.flare")))
            .ok()
            .or_else(|| voxel_flare::BUILTIN.iter().find(|b| b.0 == n).map(|b| b.1.into()))
    };
    let mut cues = Vec::new();
    for (i, f) in plan["flares"].as_array().into_iter().flatten().enumerate() {
        let name = f["name"].as_str().expect("every flare has a name");
        let text = find(name).unwrap_or_else(|| panic!("no effect {name}"));
        let flare = voxel_flare::parse_with(&text, &find).unwrap_or_else(|e| panic!("{name}.flare, {e}\n  {}", e.hint));
        cues.push(Cue {
            flare,
            play: Play {
                start: f["at"].as_f64().unwrap_or(0.0),
                stop: f["until"].as_f64(),
                seed: i as u32 + 1,
                scale: f["scale"].as_f64().unwrap_or(1.0) as f32,
                colors: f["colors"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| voxel_flare::hex(v.as_str()?).map(|c| (k.clone(), [c[0], c[1], c[2]])))
                    .collect(),
            },
            on: f["on"].as_str().map(Into::into),
            pos: vec3(&f["pos"]),
            dir: vec3(&f["dir"]).map(|d| d.as_vec3()),
            target: (!f["target"].is_null()).then(|| f["target"].clone()),
            stay: f["stay"].as_bool().unwrap_or(false),
        });
    }
    let keys: Vec<Key> = plan["camera"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|k| Key {
            t: k["t"].as_f64().unwrap_or(0.0),
            pos: vec3(&k["pos"]).expect("a camera key has pos"),
            look: k["look"].clone(),
            fov: k["fov"].as_f64().unwrap_or(55.0),
            cut: k["cut"].as_bool().unwrap_or(false),
        })
        .collect();
    let night = plan["light"].as_f64().unwrap_or(1.0) as f32;
    let seconds = scene["seconds"].as_f64().unwrap_or(last);
    let arg = |i: usize, usual: f64| a.get(i).map_or(usual, |s| s.parse().expect("a number"));
    let (from, to) = (arg(2, 0.0), arg(3, seconds));
    let size = (width, width * 9 / 16 / 2 * 2);
    let aspect = size.0 as f32 / size.1 as f32;

    let middle = |who: &str, t: f64| {
        let list: Vec<DVec3> = w
            .who
            .iter()
            .filter(|(k, f)| (who.is_empty() || who.contains(k.as_str())) && !f.ghost && f.scale < 2.5)
            .filter_map(|(_, f)| f.spot("chest", t).map(|s| s.pos))
            .collect();
        let n = list.len().max(1) as f64;
        let mid = list.iter().copied().sum::<DVec3>() / n;
        (mid, list.iter().map(|p| p.distance(mid)).fold(0.0, f64::max))
    };
    let look = |v: &Value, t: f64| {
        vec3(v).unwrap_or_else(|| {
            let s = v.as_str().unwrap_or("");
            w.place(s, t).filter(|_| s.contains('.')).map_or_else(|| middle(s, t).0, |p| p.pos)
        })
    };
    let camera = |t: f64| -> View {
        let (eye, at, fov) = if keys.is_empty() {
            let soft: Vec<_> = (-6..=6).map(|i| middle("", (t + i as f64 * 0.06).max(0.0))).collect();
            let n = soft.len() as f64;
            let mid = soft.iter().map(|s| s.0).sum::<DVec3>() / n;
            let wide = soft.iter().map(|s| s.1).sum::<f64>() / n;
            (mid + DVec3::new(-0.6, 0.5, (wide * 1.7 + 3.2).max(4.2)), mid + DVec3::Y * 0.1, 55.0)
        } else {
            let i = keys.partition_point(|k| k.t <= t).max(1);
            let a = &keys[i - 1];
            match keys.get(i).filter(|b| !b.cut) {
                Some(b) => {
                    let x = ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0.0, 1.0);
                    let x = x * x * (3.0 - 2.0 * x);
                    (
                        a.pos.lerp(b.pos, x),
                        look(&a.look, t).lerp(look(&b.look, t), x),
                        a.fov + (b.fov - a.fov) * x,
                    )
                }
                None => (a.pos, look(&a.look, t), a.fov),
            }
        };
        let f = (at - eye).normalize().as_vec3();
        let r = f.cross(Vec3::Y).normalize();
        View {
            eye: DVec3::new(eye.x, eye.y.max(0.15), eye.z),
            forward: f,
            right: r,
            up: r.cross(f),
            hfov: fov.to_radians() as f32,
            aspect,
        }
    };

    let ctx = wait(GpuContext::new(&GpuContext::instance(), None)).expect("a GPU (WGPU_BACKEND=vulkan on a software one)");
    let mut pass = FlarePass::new(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut most = 0;
    let mut draw = |t: f64| -> Vec<u8> {
        let mut v = camera(t);
        let mut f = Frame::default();
        for c in &cues {
            voxel_flare::play(&c.flare, &c.play, t, &v, &On(c, &w), &mut f);
        }
        f.finish();
        most = most.max(f.quads.len());
        // The picture shakes, the effects with it.
        let [x, y, roll] = f.screen.shake;
        let tall = 2.0 * (v.hfov * 0.5).tan() / v.aspect;
        let fw = (v.forward + v.right * x * tall + v.up * y * tall).normalize();
        let turn = glam::Quat::from_rotation_arc(v.forward, fw) * glam::Quat::from_axis_angle(v.forward, roll);
        (v.forward, v.right, v.up) = (turn * v.forward, turn * v.right, turn * v.up);
        let mut sticks: Vec<Stick> = Vec::new();
        for g in w.who.values().filter(|g| !g.ghost && t >= g.show[0] && t <= g.show[1]) {
            let rel = |p: DVec3| (p - v.eye).as_vec3();
            for l in g.limbs(t) {
                sticks.push((rel(l.ends[0]), rel(l.ends[1]), l.radius, g.color));
            }
            for h in &g.motion.body.held {
                if let Some([p, q]) = g.spot(&h.name, t).and_then(|s| s.line) {
                    sticks.push((rel(p), rel(q), 0.02 * g.scale as f32, Vec3::splat(0.8)));
                }
            }
        }
        let (px, far) = backdrop(&v, size, &sticks, &f.lamps, night);
        pass.picture(&ctx, &f, &v, size, Backdrop::Scene(&px, &far))
    };
    let out = &a[1];
    if out.ends_with(".mp4") {
        let mut ff = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{}x{}", size.0, size.1),
                "-r",
                &fps.to_string(),
                "-i",
                "-",
            ])
            .args(["-pix_fmt", "yuv420p", "-crf", "17", out])
            .stdin(Stdio::piped())
            .spawn()
            .expect("ffmpeg");
        let n = ((to - from) * fps).round() as usize;
        for i in 0..n {
            let p = draw(from + i as f64 / fps);
            ff.stdin.as_mut().expect("a pipe").write_all(&p).expect("written");
        }
        drop(ff.stdin.take());
        assert!(ff.wait().expect("ffmpeg ran").success());
    } else {
        // A sheet of moments, left to right, top to bottom.
        let n = arg(4, 12.0) as usize;
        let cols = if n <= 4 { 2.min(n) } else { 3 };
        let rows = n.div_ceil(cols);
        let (sw, sh) = (size.0 as usize * cols, size.1 as usize * rows);
        let mut sheet = vec![0u8; sw * sh * 4];
        for i in 0..n {
            let t = from + (to - from) * i as f64 / (n.max(2) - 1) as f64;
            let p = draw(t);
            println!("picture {} at {t:.3} s", i + 1);
            let (x, y) = (i % cols * size.0 as usize, i / cols * size.1 as usize);
            for r in 0..size.1 as usize {
                let o = ((y + r) * sw + x) * 4;
                let row = size.0 as usize * 4;
                sheet[o..o + row].copy_from_slice(&p[r * row..(r + 1) * row]);
            }
        }
        let file = std::fs::File::create(out).expect("the picture's file");
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), sw as u32, sh as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Fast);
        e.write_header().and_then(|mut w| w.write_image_data(&sheet)).expect("written");
    }
    println!("most shapes in one picture: {most}");
}
