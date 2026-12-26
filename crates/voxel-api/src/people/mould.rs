//! A smooth Clay model (`output smooth`), read back from the GLB file it was
//! saved as and moved by a rig: every joint goes where the rig's part of the
//! same name goes. Things without a rig stand as their text poses them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use glam::{DAffine3, Mat4, Vec2, Vec3, Vec4};
use serde_json::Value;
use voxel_anim::{LocalPose, Rig};
use voxel_core::smooth::{Rod, SmoothLook, SmoothMesh, SmoothPart, Surface};
use voxel_human::Figure;

use super::paint::Picture;
use super::shape::Corner;
use super::{Named, ScenePerson, key};

struct Joint {
    name: String,
    parent: Option<usize>,
    /// From the parent's joint, and from the model's origin, at rest.
    at: Vec3,
    whole: Vec3,
    undo: Mat4,
}

pub struct Mould {
    joints: Vec<Joint>,
    meshes: Vec<Named<SmoothMesh>>,
    pictures: Vec<Named<Picture>>,
    /// The simple body: a rod with the joint it is on, in the joint's space.
    rods: Vec<(usize, Rod)>,
    /// A ball round the corners of each joint, in its space.
    balls: Vec<(usize, Vec3, f32)>,
    /// How the joints stand in the model's own pose.
    stand: Vec<Mat4>,
    /// Middle of the voxel model that stands for it.
    middle: Vec3,
    height: f32,
    /// It has the hands of a `person`.
    person: bool,
    /// Joints whose shapes are not drawn, and the one they shrink into.
    gone: Vec<Option<usize>>,
    id: u64,
}

/// Most rods a figure has: each costs a little on every dot it covers.
const RODS: usize = 24;

/// glTF looks along z, we look along x.
fn turn(p: [f32; 3]) -> Vec3 {
    Vec3::new(p[2], p[1], -p[0])
}

/// The inside of a GLB file.
struct File<'a> {
    j: Value,
    bin: &'a [u8],
}

impl<'a> File<'a> {
    fn open(b: &'a [u8]) -> Option<Self> {
        let word = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
        if b.get(..4)? != b"glTF" {
            return None;
        }
        let n = word(12)?;
        let j = serde_json::from_slice(b.get(20..20usize.checked_add(n)?)?).ok()?;
        let bin = b.get(28 + n..(28 + n).checked_add(word(20 + n)?)?)?;
        Some(File { j, bin })
    }

    fn view(&self, i: &Value) -> Option<&'a [u8]> {
        let v = &self.j["bufferViews"][i.as_u64()? as usize];
        let from = v["byteOffset"].as_u64()? as usize;
        self.bin.get(from..from.checked_add(v["byteLength"].as_u64()? as usize)?)
    }

    fn bytes(&self, slot: &Value) -> Option<&'a [u8]> {
        self.view(&self.j["accessors"][slot.as_u64()? as usize]["bufferView"])
    }

    /// Numbers of an accessor: floats, or whole numbers that stand for
    /// fractions, rows maybe spread apart.
    fn floats<const N: usize>(&self, slot: &Value) -> Option<Vec<[f32; N]>> {
        let a = &self.j["accessors"][slot.as_u64()? as usize];
        let all = self.bytes(slot)?;
        let kind = a["componentType"].as_u64().unwrap_or(5126);
        let size = match kind {
            5126 => 4,
            5122 | 5123 => 2,
            5120 | 5121 => 1,
            _ => return None,
        };
        let stride = self.j["bufferViews"][a["bufferView"].as_u64()? as usize]["byteStride"]
            .as_u64()
            .map_or(N * size, |s| s as usize);
        let count = a["count"].as_u64().map_or(all.len() / stride.max(1), |c| c as usize);
        if stride < N * size || count > 0 && (count - 1) * stride + N * size > all.len() {
            return None;
        }
        let one = |b: &[u8]| -> f32 {
            match kind {
                5126 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                5122 => (i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.0).max(-1.0),
                5123 => u16::from_le_bytes([b[0], b[1]]) as f32 / 65535.0,
                5120 => (b[0] as i8 as f32 / 127.0).max(-1.0),
                _ => b[0] as f32 / 255.0,
            }
        };
        Some(
            (0..count)
                .map(|r| std::array::from_fn(|i| one(&all[r * stride + i * size..])))
                .collect(),
        )
    }

    fn picture(&self, i: usize) -> Option<image::RgbImage> {
        let b = self.view(&self.j["images"][i]["bufferView"])?;
        Some(image::load_from_memory(b).ok()?.into_rgb8())
    }
}

/// What the model's materials are to the renderer.
fn look(m: &Value, pictures: &[Named<Picture>]) -> SmoothLook {
    let of = |v: &Value, or: f32| v.as_f64().map_or(or, |v| v as f32);
    let name = m["name"].as_str().unwrap_or("");
    let pbr = &m["pbrMetallicRoughness"];
    let own = SmoothLook {
        colour: [1.0; 3],
        rough: of(&pbr["roughnessFactor"], 0.6),
        two_sided: m["doubleSided"] == true,
        ..Default::default()
    };
    match name {
        "bare" => SmoothLook {
            surface: Surface::Skin,
            ..own
        },
        "tights" => SmoothLook {
            surface: Surface::Cloth,
            ..own
        },
        "eye" => SmoothLook {
            surface: Surface::Eye,
            ..own
        },
        "lashes" => own,
        _ => SmoothLook {
            rough: of(&m["extras"]["rough"], 0.6),
            metal: of(&m["extras"]["metal"], 0.0),
            glow: of(&m["emissiveFactor"][0], 0.0),
            picture: pictures.first().map(|p| p.key),
            relief: pictures.get(1).map(|p| p.key),
            // Older files say it once for all of a glass.
            glass: if m["alphaMode"] == "BLEND" {
                of(&pbr["baseColorFactor"][3], 1.0)
            } else {
                0.0
            },
            ..own
        },
    }
}

impl Mould {
    /// From the bytes of a file that Clay wrote.
    pub fn read(bytes: &[u8]) -> Result<Mould, String> {
        Self::open(bytes).ok_or_else(|| "this is not a smooth model that Clay wrote; write it again with model_write".into())
    }

    fn open(bytes: &[u8]) -> Option<Mould> {
        let id = key(bytes);
        let f = File::open(bytes)?;
        let skin = &f.j["skins"][0];
        let undo = f.floats::<16>(&skin["inverseBindMatrices"])?;
        let look_z = Mat4::from_cols_array(&[0., 0., 1., 0., 0., 1., 0., 0., -1., 0., 0., 0., 0., 0., 0., 1.]);
        let nodes = f.j["nodes"].as_array()?;
        // The joints are the first nodes, parents first.
        let mut parent = vec![None; undo.len()];
        for (i, n) in nodes.iter().enumerate().take(undo.len()) {
            for k in n["children"].as_array().into_iter().flatten() {
                *parent.get_mut(k.as_u64()? as usize)? = Some(i);
            }
        }
        let mut joints: Vec<Joint> = Vec::new();
        for (i, u) in undo.iter().enumerate() {
            let n = nodes.get(i)?;
            let t: Vec<f32> = n["translation"]
                .as_array()?
                .iter()
                .filter_map(|v| v.as_f64())
                .map(|v| v as f32)
                .collect();
            let at = turn(t.try_into().ok()?);
            let up = parent[i].filter(|u| *u < i);
            joints.push(Joint {
                name: n["name"].as_str()?.into(),
                parent: up,
                at,
                whole: at + up.map_or(Vec3::ZERO, |u| joints[u].whole),
                undo: look_z.inverse() * Mat4::from_cols_array(u) * look_z,
            });
        }
        let mut pictures = Vec::new();
        if let (Some(colour), Some(lean), Some(shine)) = (f.picture(0), f.picture(1), f.picture(2)) {
            let size = colour.dimensions();
            // How solid each dot of glass is.
            let solid = f
                .view(&f.j["images"][3]["bufferView"])
                .and_then(|b| image::load_from_memory(b).ok());
            let solid = solid.map(|p| p.into_rgba8()).filter(|p| p.dimensions() == size);
            let rgba = colour
                .enumerate_pixels()
                .flat_map(|(x, y, p)| {
                    let a = solid.as_ref().map_or(255, |s| s.get_pixel(x, y).0[3]);
                    // Nothing there stands for what is no glass.
                    let a = if a == 0 { 255 } else { a };
                    [p.0[0], p.0[1], p.0[2], a]
                })
                .collect();
            // The renderer adds x and y to the face's own way out.
            let slope = |v: u8, z: f32| (((v as f32 / 127.5 - 1.0) / z).clamp(-1.0, 1.0) * 127.5 + 127.5).round() as u8;
            let relief = lean
                .pixels()
                .zip(shine.pixels())
                .flat_map(|(l, s)| {
                    let z = (l.0[2] as f32 / 127.5 - 1.0).max(0.05);
                    // Openness 0 says that the dot glows.
                    let open = if s.0[0] == 0 { 255 } else { s.0[0] };
                    [slope(l.0[0], z), slope(l.0[1], z), open, 255]
                })
                .collect();
            for (what, rgba, colour) in [("colour", rgba, true), ("relief", relief, false)] {
                pictures.push(Named {
                    key: key((id, what)),
                    is: Arc::new(Picture { size, rgba, colour }),
                });
            }
        }
        // One mesh for each set of corners.
        let mut sets: Vec<(Value, SmoothMesh)> = Vec::new();
        // What each joint holds, in its own space.
        let mut held: Vec<Vec<Vec3>> = vec![Vec::new(); joints.len()];
        for m in f.j["meshes"].as_array()? {
            let p = &m["primitives"][0];
            let a = &p["attributes"];
            let set = match sets.iter().position(|s| s.0 == a["POSITION"]) {
                Some(i) => i,
                None => {
                    let corners = corners(&f, a, joints.len())?;
                    for c in &corners {
                        for k in (0..4).filter(|k| c.weight[*k] > 0.35) {
                            let j = c.joint[k] as usize;
                            held[j].push(joints[j].undo.transform_point3(c.at));
                        }
                    }
                    sets.push((
                        a["POSITION"].clone(),
                        SmoothMesh {
                            vertices: corners.iter().map(Corner::packed).collect(),
                            parts: Vec::new(),
                        },
                    ));
                    sets.len() - 1
                }
            };
            let mesh = &mut sets[set].1;
            let n = mesh.vertices.len() as u32;
            let faces: Vec<[u32; 3]> = f
                .bytes(&p["indices"])?
                .as_chunks::<12>()
                .0
                .iter()
                .map(|c| std::array::from_fn(|i| u32::from_le_bytes([c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]])))
                .collect();
            if faces.iter().flatten().any(|i| *i >= n) {
                return None;
            }
            // "head", then "head.1" to "head.3" for farther away.
            let (_, level) = m["name"].as_str()?.rsplit_once('.').unwrap_or(("", "0"));
            let level = level.parse::<usize>().ok().filter(|l| *l < 4)?;
            let look = look(&f.j["materials"][p["material"].as_u64()? as usize], &pictures);
            match mesh.parts.iter_mut().find(|q| q.look == look) {
                Some(q) => q.levels[level].extend(faces),
                None => {
                    let mut levels: [Vec<[u32; 3]>; 4] = Default::default();
                    levels[level] = faces;
                    mesh.parts.push(SmoothPart { look, levels });
                }
            }
        }
        let meshes: Vec<Named<SmoothMesh>> = sets
            .into_iter()
            .enumerate()
            .map(|(i, (_, m))| Named {
                key: key((id, i)),
                is: Arc::new(m),
            })
            .collect();
        let mut rods: Vec<(usize, Rod)> = held.iter().enumerate().filter_map(|(i, at)| Some((i, rod(at)?))).collect();
        rods.sort_by(|a, b| size(&b.1).total_cmp(&size(&a.1)));
        rods.truncate(RODS);
        let balls: Vec<(usize, Vec3, f32)> = held
            .iter()
            .enumerate()
            .filter(|h| !h.1.is_empty())
            .map(|(i, at)| {
                let (lo, hi) = bounds(at);
                let mid = (lo + hi) * 0.5;
                (i, mid, at.iter().map(|p| p.distance(mid)).fold(0.0, f32::max))
            })
            .collect();
        let extras = &f.j["asset"]["extras"];
        let list = |v: &Value| -> Vec<f32> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_f64())
                .map(|v| v as f32)
                .collect()
        };
        let stand: Vec<Mat4> = extras["stand"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| Some(Mat4::from_cols_array(&list(m).try_into().ok()?)))
            .collect();
        let height = held
            .iter()
            .zip(&joints)
            .flat_map(|(h, j)| h.iter().map(|p| p.y + j.whole.y))
            .fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
        Some(Mould {
            stand: if stand.len() == joints.len() {
                stand
            } else {
                joints.iter().map(|j| Mat4::from_translation(j.whole) * j.undo).collect()
            },
            middle: <[f32; 3]>::try_from(list(&extras["middle"])).map_or(Vec3::ZERO, Vec3::from),
            height: (height.1 - height.0).max(0.0),
            joints,
            meshes,
            pictures,
            rods,
            balls,
            person: extras["person"] == true,
            gone: Vec::new(),
            id,
        })
    }

    /// From the lowest point to the highest, metres.
    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn joint_names(&self) -> Vec<(&str, Option<usize>)> {
        self.joints.iter().map(|j| (j.name.as_str(), j.parent)).collect()
    }

    /// Has joints for a rig to move.
    pub fn jointed(&self) -> bool {
        self.joints.len() > 1
    }

    fn scene(&self, place: DAffine3, joints: Vec<Mat4>) -> ScenePerson {
        // From a joint's own space to the figure's.
        let to = |i: usize| joints[i] * self.joints[i].undo.inverse();
        let balls: Vec<(Vec3, f32)> = self.balls.iter().map(|(i, c, r)| (to(*i).transform_point3(*c), *r)).collect();
        let lo = balls.iter().map(|b| b.0 - b.1).fold(Vec3::MAX, Vec3::min);
        let hi = balls.iter().map(|b| b.0 + b.1).fold(Vec3::MIN, Vec3::max);
        let mid = if balls.is_empty() { Vec3::ZERO } else { (lo + hi) * 0.5 };
        let far = balls.iter().map(|b| b.0.distance(mid) + b.1).fold(0.0, f32::max);
        let rods = self
            .rods
            .iter()
            .map(|(i, r)| {
                let m = to(*i);
                Rod {
                    a: m.transform_point3(r.a),
                    b: m.transform_point3(r.b),
                    r: r.r,
                }
            })
            .collect();
        ScenePerson {
            meshes: self.meshes.clone(),
            pictures: self.pictures.clone(),
            place,
            joints,
            rods,
            ball: (mid, far + 0.02),
        }
    }

    /// Moved by a rig made from the same text. `full`: the left and the
    /// right hand hold something.
    pub fn posed(&self, rig: &Rig, local: &LocalPose, place: DAffine3, full: [bool; 2]) -> ScenePerson {
        let (now, rest) = (rig.pose(local), rig.pose(&rig.rest()));
        let joint = |p: &[voxel_anim::PartPose], k: usize| (p[k].warp * glam::DMat3::from_quat(p[k].rot), p[k].joint(rig.parts[k].offset));
        // Rigs keep the first 40 letters of a name.
        let part: Vec<Option<usize>> = self
            .joints
            .iter()
            .map(|j| rig.part_index(&j.name.chars().take(40).collect::<String>()))
            .collect();
        // Rigs stand on the ground, whatever the text says.
        let down = part
            .iter()
            .zip(&self.joints)
            .find_map(|(k, j)| Some(joint(&rest, (*k)?).1.as_vec3() - j.whole))
            .unwrap_or(Vec3::ZERO);
        let own = |i: usize| {
            let (turn, at) = joint(&now, part[i]?);
            let mut m = Mat4::from_mat3(turn.as_mat3());
            m.w_axis = at.as_vec3().extend(1.0);
            Some(m)
        };
        self.stood(place, own, down, full)
    }

    /// Moved joint by joint. `own`: where a joint is and how it is turned;
    /// those it does not know (empty joints, the smallest pieces) go with
    /// their parent. `shift`: how far the figure stands from the text's
    /// origin. Fingers of a person that nothing moves hang loosely, or
    /// close round what the hand holds.
    pub fn stood(&self, place: DAffine3, own: impl Fn(usize) -> Option<Mat4>, shift: Vec3, full: [bool; 2]) -> ScenePerson {
        // As told, and with the fingers bent.
        let mut raw: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        let mut to: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for (i, j) in self.joints.iter().enumerate() {
            let m = match (own(i), j.parent) {
                (Some(m), _) => m,
                (None, Some(u)) => raw[u] * Mat4::from_translation(j.at),
                (None, None) => Mat4::from_translation(j.whole + shift),
            };
            let mut now = j.parent.map_or(m, |u| to[u] * raw[u].inverse() * m);
            if let Some(u) = j.parent.filter(|_| self.person) {
                let still = (raw[u].inverse() * m).to_scale_rotation_translation().1.w.abs() > 0.99999;
                if still {
                    now *= Mat4::from_quat(super::finger(&j.name, full[j.name.ends_with("_r") as usize]));
                }
            }
            raw.push(m);
            to.push(now);
        }
        let shown = |(i, m): (usize, &Mat4)| match self.gone.get(i) {
            Some(Some(into)) => Mat4::from_cols(Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, to[*into].w_axis),
            _ => *m * self.joints[i].undo,
        };
        let joints = to.iter().enumerate().map(shown).collect();
        self.scene(place, joints)
    }

    pub fn pictures(&self) -> &[Named<Picture>] {
        &self.pictures
    }

    /// The meshes bound to the joints of a figure with joints of the same
    /// names, and how far they reach from theirs. What a joint of its own
    /// holds goes with the next one up that the figure has.
    pub fn worn(&self, f: &Figure) -> (Vec<Named<SmoothMesh>>, f32) {
        let to: Vec<(u8, Mat4)> = self
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| {
                let mut up = Some(i);
                while let Some(u) = up {
                    let own = &self.joints[u];
                    if let Some(k) = f.find(&own.name.chars().take(40).collect::<String>()) {
                        let shift = Mat4::from_translation(j.whole - own.whole);
                        return (k as u8, f.joints[k].undo.inverse() * shift * j.undo);
                    }
                    up = own.parent;
                }
                (0, Mat4::IDENTITY)
            })
            .collect();
        let joints: Vec<_> = to.iter().map(|t| (t.0, t.1.to_cols_array().map(f32::to_bits))).collect();
        let mut reach = 0.0f32;
        let meshes = self
            .meshes
            .iter()
            .map(|m| {
                let mut mesh = (*m.is).clone();
                for v in &mut mesh.vertices {
                    let k = (0..4).fold(Mat4::ZERO, |s, a| s + to[v.joint[a] as usize].1 * (v.weight[a] as f32 / 255.0));
                    v.at = k.transform_point3(v.at.into()).into();
                    v.normal = k.transform_vector3(v.normal.into()).normalize_or(Vec3::Y).into();
                    let [x, y, z, w] = v.tangent;
                    v.tangent = k.transform_vector3(Vec3::new(x, y, z)).normalize_or(Vec3::X).extend(w).into();
                    v.joint = v.joint.map(|j| to[j as usize].0);
                    let from = f.joints[v.joint[0] as usize].bound;
                    reach = reach.max(Vec3::from(v.at).distance(from));
                }
                Named {
                    key: key((m.key, &joints)),
                    is: Arc::new(mesh),
                }
            })
            .collect();
        (meshes, (reach - 0.3).max(0.0))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.joints.iter().map(|j| j.name.as_str())
    }

    /// Without a rig, in the pose of its text. `place`: from the space of
    /// the voxel model that stands for it, its middle at the origin.
    pub fn still(&self, place: DAffine3) -> ScenePerson {
        self.scene(place * DAffine3::from_translation(-self.middle.as_dvec3()), self.stand.clone())
    }
}

fn corners(f: &File, a: &Value, joints: usize) -> Option<Vec<Corner>> {
    let at = f.floats::<3>(&a["POSITION"])?;
    let normal = f.floats::<3>(&a["NORMAL"])?;
    let weight = f.floats::<4>(&a["WEIGHTS_0"])?;
    let joint = f.bytes(&a["JOINTS_0"])?;
    let tangent = f.floats::<4>(&a["TANGENT"]);
    let uv = f.floats::<2>(&a["TEXCOORD_0"]);
    let tint = f.floats::<3>(&a["COLOR_0"]);
    let n = at.len();
    if normal.len() != n || weight.len() != n || joint.len() != n * 4 || joint.iter().any(|j| *j as usize >= joints) {
        return None;
    }
    (0..n)
        .map(|i| {
            let normal = turn(normal[i]);
            Some(Corner {
                at: turn(at[i]),
                normal,
                tangent: match &tangent {
                    Some(t) => {
                        let [x, y, z, w] = *t.get(i)?;
                        turn([x, y, z]).extend(w)
                    }
                    None => normal.any_orthonormal_vector().extend(1.0),
                },
                uv: match &uv {
                    Some(u) => Vec2::from(*u.get(i)?),
                    None => Vec2::ZERO,
                },
                joint: std::array::from_fn(|k| joint[i * 4 + k]),
                weight: weight[i],
                tint: match &tint {
                    Some(t) => Vec3::from(*t.get(i)?),
                    None => Vec3::ONE,
                },
                open: 1.0,
            })
        })
        .collect()
}

fn bounds(at: &[Vec3]) -> (Vec3, Vec3) {
    at.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)))
}

fn size(r: &Rod) -> f32 {
    r.r * r.r * (r.a.distance(r.b) + r.r)
}

/// The round-ended rod that fits these points best.
fn rod(at: &[Vec3]) -> Option<Rod> {
    if at.len() < 12 {
        return None;
    }
    let mid = at.iter().sum::<Vec3>() / at.len() as f32;
    let (lo, hi) = bounds(at);
    // The way they stretch the farthest.
    let mut way = (hi - lo).normalize_or(Vec3::Y) + Vec3::new(0.01, 0.02, 0.03);
    for _ in 0..24 {
        way = at
            .iter()
            .map(|p| (*p - mid) * (*p - mid).dot(way))
            .sum::<Vec3>()
            .normalize_or(Vec3::Y);
    }
    let mut along: Vec<f32> = at.iter().map(|p| (*p - mid).dot(way)).collect();
    let mut off: Vec<f32> = at.iter().zip(&along).map(|(p, d)| (*p - mid - way * *d).length()).collect();
    along.sort_by(f32::total_cmp);
    off.sort_by(f32::total_cmp);
    let r = off[off.len() / 2].max(0.004);
    let (a, b) = (along[at.len() / 50] + r, along[at.len() - 1 - at.len() / 50] - r);
    let (a, b) = if a < b { (a, b) } else { ((a + b) * 0.5, (a + b) * 0.5) };
    Some(Rod {
        a: mid + way * a,
        b: mid + way * b,
        r,
    })
}

/// `body` with some parts (named as in `rig`) of other models in place of
/// its own. Made once for each choice.
pub fn mixed(body: &Arc<Mould>, faces: &[(Arc<Mould>, &[String])], rig: &Rig) -> Result<Arc<Mould>, String> {
    type Shelf = Mutex<HashMap<u64, Arc<Mould>>>;
    static SHELF: OnceLock<Shelf> = OnceLock::new();
    let names: Vec<&str> = rig.parts.iter().map(|p| p.name.as_str()).collect();
    let id = key((body.id, faces.iter().map(|f| (f.0.id, f.1)).collect::<Vec<_>>(), &names));
    let mut all = SHELF.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = all.get(&id) {
        return Ok(m.clone());
    }
    let m = Arc::new(body.mix(id, faces, &names)?);
    if all.len() > 256 {
        all.clear();
    }
    all.insert(id, m.clone());
    Ok(m)
}

impl Mould {
    /// The part of a rig a joint is in: its own, or the next one up.
    fn owner<'n>(&self, mut i: usize, names: &[&'n str]) -> Option<&'n str> {
        loop {
            let own: String = self.joints[i].name.chars().take(40).collect();
            if let Some(n) = names.iter().find(|n| **n == own) {
                return Some(n);
            }
            i = self.joints[i].parent?;
        }
    }

    fn mix(&self, id: u64, faces: &[(Arc<Mould>, &[String])], names: &[&str]) -> Result<Mould, String> {
        let count = self.joints.len() + faces.iter().map(|f| f.0.joints.len()).sum::<usize>();
        if count > 256 {
            return Err(format!("together they have {count} joints; at most 256"));
        }
        let taken = |n: Option<&str>| n.is_some_and(|n| faces.iter().any(|f| f.1.iter().any(|p| p == n)));
        let mut out = Mould {
            joints: Vec::new(),
            meshes: Vec::new(),
            pictures: Vec::new(),
            rods: Vec::new(),
            balls: Vec::new(),
            stand: Vec::new(),
            gone: Vec::new(),
            id,
            ..*self
        };
        for (n, (m, parts)) in std::iter::once((self, &[] as &[String]))
            .chain(faces.iter().map(|f| (&*f.0, f.1)))
            .enumerate()
        {
            let first = out.joints.len();
            let shown = |i: usize| {
                let own = m.owner(i, names);
                if n == 0 {
                    !taken(own)
                } else {
                    own.is_some_and(|o| parts.iter().any(|p| p == o))
                }
            };
            let shows: Vec<bool> = (0..m.joints.len()).map(shown).collect();
            // Skin that bends between two parts shrinks into the seam.
            let into = |mut i: usize| {
                if n == 0 {
                    return i;
                }
                let own = i;
                while !shows[i] {
                    match m.joints[i].parent {
                        Some(u) => i = u,
                        None => return shows.iter().position(|s| *s).unwrap_or(own),
                    }
                }
                i
            };
            for (i, j) in m.joints.iter().enumerate() {
                out.joints.push(Joint {
                    name: j.name.clone(),
                    parent: j.parent.map(|p| p + first),
                    ..*j
                });
                out.gone.push((!shows[i]).then(|| into(i) + first));
            }
            out.stand.extend(&m.stand);
            out.pictures.extend(m.pictures.iter().cloned());
            out.rods.extend(m.rods.iter().filter(|r| shows[r.0]).map(|(i, r)| (i + first, *r)));
            out.balls
                .extend(m.balls.iter().filter(|b| shows[b.0]).map(|(i, c, r)| (i + first, *c, *r)));
            for mesh in &m.meshes {
                if first == 0 {
                    out.meshes.push(mesh.clone());
                    continue;
                }
                let mut is = (*mesh.is).clone();
                for v in &mut is.vertices {
                    v.joint = v.joint.map(|j| j + first as u8);
                }
                // Nothing of the parts that are not shown.
                let on = |t: &[u32; 3]| {
                    t.iter().any(|i| {
                        let v = &is.vertices[*i as usize];
                        (0..4).any(|k| v.weight[k] > 0 && shows[v.joint[k] as usize - first])
                    })
                };
                for p in &mut is.parts {
                    for l in &mut p.levels {
                        l.retain(on);
                    }
                }
                is.parts.retain(|p| p.levels.iter().any(|l| !l.is_empty()));
                if !is.parts.is_empty() {
                    out.meshes.push(Named {
                        key: key((mesh.key, first, &shows)),
                        is: Arc::new(is),
                    });
                }
            }
        }
        out.rods.sort_by(|a, b| size(&b.1).total_cmp(&size(&a.1)));
        out.rods.truncate(RODS);
        Ok(out)
    }
}

/// A file as it was when it was looked at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Saved {
    pub path: PathBuf,
    pub stamp: (SystemTime, u64),
}

type Ready = OnceLock<Result<Arc<Mould>, String>>;

/// Models read before or being read: the last version of each file.
fn slot(s: &Saved) -> (Arc<Ready>, bool) {
    type Shelf = Mutex<HashMap<PathBuf, ((SystemTime, u64), Arc<Ready>)>>;
    static SHELF: OnceLock<Shelf> = OnceLock::new();
    let mut all = SHELF.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    match all.get(&s.path) {
        Some((stamp, r)) if *stamp == s.stamp => (r.clone(), false),
        _ => {
            let r = Arc::new(Ready::default());
            all.insert(s.path.clone(), (s.stamp, r.clone()));
            (r, true)
        }
    }
}

fn load(p: &Path) -> Result<Arc<Mould>, String> {
    let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Mould::read(&bytes).map(Arc::new)
}

/// The model, read now if it has to be (part of a second).
pub fn get(s: &Saved) -> Result<Arc<Mould>, String> {
    slot(s).0.get_or_init(|| load(&s.path)).clone()
}

/// The same without waiting: none while it is read in the background.
pub fn soon(s: &Saved) -> Option<Result<Arc<Mould>, String>> {
    let (r, new) = slot(s);
    if new {
        let (r, p) = (r.clone(), s.path.clone());
        std::thread::spawn(move || {
            r.get_or_init(|| load(&p));
        });
    }
    r.get().cloned()
}
