//! A figure as a GLB file: one skin, each part a mesh with a material of
//! its own name, the coarser copies as extra meshes (`skin.1` to `skin.3`).

use glam::{Mat4, Vec3};
use serde_json::{Value, json};

use crate::figure::Figure;

/// We look along x; glTF looks along z.
pub fn turn(p: Vec3) -> Vec3 {
    Vec3::new(-p.z, p.y, p.x)
}

/// Plain colours, for programs that bring no materials of their own.
pub const COLOURS: &[(&str, [f32; 3], f32)] = &[
    ("skin", [0.56, 0.32, 0.22], 0.55),
    ("bare", [0.56, 0.32, 0.22], 0.55),
    ("eye", [0.80, 0.77, 0.73], 0.1),
    ("lashes", [0.02, 0.014, 0.01], 0.6),
    ("brows", [0.04, 0.025, 0.018], 0.7),
    ("teeth", [0.75, 0.7, 0.6], 0.25),
    ("tongue", [0.45, 0.14, 0.12], 0.4),
    ("tights", [0.03, 0.045, 0.07], 0.85),
    ("skirt", [0.08, 0.02, 0.02], 0.85),
    ("hair", [0.03, 0.02, 0.015], 0.6),
];

/// The inside of a GLB file while it is written.
#[derive(Default)]
pub struct File {
    pub bin: Vec<u8>,
    pub views: Vec<Value>,
    pub slots: Vec<Value>,
}

impl File {
    /// Bytes that are not numbers, as pictures.
    pub fn view(&mut self, bytes: Vec<u8>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.views
            .push(json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()}));
        self.bin.extend(bytes);
        self.views.len() - 1
    }

    /// The joints' `undo` matrices, for glTF's way of looking.
    pub fn undo(&mut self, all: impl Iterator<Item = Mat4>) -> usize {
        let look = Mat4::from_cols_array(&[0., 0., 1., 0., 0., 1., 0., 0., -1., 0., 0., 0., 0., 0., 0., 1.]);
        let v: Vec<f32> = all.flat_map(|m| (look * m * look.inverse()).to_cols_array()).collect();
        self.put(floats(v.iter().copied()), v.len() / 16, "MAT4", 5126, None)
    }

    /// The file: `j` is all but the buffers.
    pub fn finish(mut self, mut j: Value) -> Vec<u8> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        j["bufferViews"] = self.views.into();
        j["accessors"] = self.slots.into();
        j["buffers"] = json!([{"byteLength": self.bin.len()}]);
        let mut text = j.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = Vec::with_capacity(text.len() + self.bin.len() + 28);
        out.extend(b"glTF");
        out.extend(2u32.to_le_bytes());
        out.extend((28 + text.len() as u32 + self.bin.len() as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(text);
        out.extend((self.bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(self.bin);
        out
    }

    /// A list of `count` things; its number.
    pub fn put(&mut self, bytes: Vec<u8>, count: usize, kind: &str, of: u32, target: Option<u32>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()});
        if let Some(t) = target {
            v["target"] = t.into();
        }
        self.views.push(v);
        self.slots
            .push(json!({"bufferView": self.views.len() - 1, "componentType": of, "count": count, "type": kind}));
        self.bin.extend(bytes);
        self.slots.len() - 1
    }
}

fn floats(v: impl Iterator<Item = f32>) -> Vec<u8> {
    v.flat_map(f32::to_le_bytes).collect()
}

/// With joints, to be moved; or `still`, as it stands at rest. `parts` names
/// what to write; none means everything.
pub fn glb(f: &Figure, still: bool, parts: &[&str]) -> Vec<u8> {
    let mut o = File::default();
    let n = f.at.len();
    let (at, normal) = if still {
        f.posed(&f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO))
    } else {
        (f.at.clone(), f.normal.clone())
    };
    let at: Vec<Vec3> = at.into_iter().map(turn).collect();
    const V: Option<u32> = Some(34962);
    let pos = o.put(floats(at.iter().flat_map(|p| p.to_array())), n, "VEC3", 5126, V);
    let (lo, hi) = at.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    o.slots[pos]["min"] = json!(lo.to_array());
    o.slots[pos]["max"] = json!(hi.to_array());
    let mut attributes = json!({
        "POSITION": pos,
        "NORMAL": o.put(floats(normal.iter().flat_map(|p| turn(*p).to_array())), n, "VEC3", 5126, V),
        "TEXCOORD_0": o.put(floats(f.uv.iter().flat_map(|p| p.to_array())), n, "VEC2", 5126, V),
    });
    if !still {
        let t = f.tangent.iter().flat_map(|t| turn(t.truncate()).extend(t.w).to_array());
        attributes["TANGENT"] = o.put(floats(t), n, "VEC4", 5126, V).into();
        attributes["JOINTS_0"] = o.put(f.joint.concat(), n, "VEC4", 5121, V).into();
        attributes["WEIGHTS_0"] = o.put(floats(f.weight.iter().flatten().copied()), n, "VEC4", 5126, V).into();
    }
    let materials: Vec<Value> = COLOURS
        .iter()
        .map(|(name, c, rough)| {
            json!({"name": name, "doubleSided": matches!(*name, "lashes" | "brows" | "skirt" | "hair"),
                "pbrMetallicRoughness": {"baseColorFactor": [c[0], c[1], c[2], 1.0], "metallicFactor": 0, "roughnessFactor": rough}})
        })
        .collect();
    let mut nodes: Vec<Value> = if still {
        vec![]
    } else {
        f.joints
            .iter()
            .enumerate()
            .map(|(i, j)| {
                let kids: Vec<usize> = (0..f.joints.len()).filter(|k| f.joints[*k].parent == Some(i)).collect();
                let mut v = json!({"name": j.name, "translation": turn(j.at).to_array()});
                if !kids.is_empty() {
                    v["children"] = json!(kids);
                }
                v
            })
            .collect()
    };
    let mut roots: Vec<usize> = if still { vec![] } else { vec![0] };
    let mut meshes = Vec::new();
    for p in f.parts.iter().filter(|p| parts.is_empty() || parts.contains(&p.name.as_str())) {
        for (l, tris) in p.levels.iter().enumerate() {
            if tris.is_empty() || (still && l > 0) {
                continue;
            }
            let bytes = tris.iter().flatten().flat_map(|i| (*i as u16).to_le_bytes()).collect();
            let list = o.put(bytes, tris.len() * 3, "SCALAR", 5123, Some(34963));
            let name = if l == 0 { p.name.clone() } else { format!("{}.{l}", p.name) };
            let material = COLOURS.iter().position(|c| c.0 == p.name).unwrap_or(0);
            meshes.push(json!({"name": name, "primitives": [{"attributes": attributes, "indices": list, "material": material}]}));
            let mut node = json!({"name": name, "mesh": meshes.len() - 1});
            if !still {
                node["skin"] = 0.into();
            }
            // The coarser copies are in the file, but not in the scene; nor is
            // the skin twice.
            if l == 0 && (p.name != "bare" || !parts.is_empty()) {
                roots.push(nodes.len());
            }
            nodes.push(node);
        }
    }
    let mut j = json!({
        "asset": {"version": "2.0", "generator": "Cubiq human", "copyright": "Base human: MakeHuman, CC0"},
        "scene": 0, "scenes": [{"nodes": roots}], "nodes": nodes, "meshes": meshes, "materials": materials,
    });
    if !still {
        let undo = o.undo(f.joints.iter().map(|j| j.undo));
        let all: Vec<usize> = (0..f.joints.len()).collect();
        j["skins"] = json!([{"joints": all, "skeleton": 0, "inverseBindMatrices": undo}]);
    }
    o.finish(j)
}
