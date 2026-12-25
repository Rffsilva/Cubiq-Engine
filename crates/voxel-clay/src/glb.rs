//! Writes a model as a GLB file, for other engines and programs: one
//! node for each part, hung on its parent at its joint, with colours on
//! the corners.

use std::fmt::Write;

use glam::Vec3;

use crate::mesh::Mesh;
use crate::model::Model;

/// Clay looks forward along x with right along z; glTF looks along z.
fn turn(p: Vec3) -> [f32; 3] {
    [-p.z, p.y, p.x]
}

fn lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The mesh must have been made from this model.
pub fn glb(mesh: &Mesh, m: &Model) -> Vec<u8> {
    let normals = mesh.normals();
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut slots, mut meshes, mut nodes) = (String::new(), String::new(), String::new(), String::new());
    let (mut n_views, mut n_meshes) = (0, 0);
    // Faces as rough, as much of a metal, as clear and glowing share a
    // material; roughness and metal in steps of a twentieth.
    let step = |v: f32| (v.clamp(0.0, 1.0) * 20.0).round() as u8;
    let mut kinds: std::collections::BTreeMap<[u8; 4], usize> = Default::default();
    let looks: Vec<usize> = (0..mesh.faces.len())
        .map(|f| {
            let p = mesh.paint[mesh.faces[f][0] as usize];
            let k = [step(p.rough), step(p.metal), (p.glow > 0.25) as u8, (p.clear > 0.0) as u8];
            let n = kinds.len();
            *kinds.entry(k).or_insert(n)
        })
        .collect();
    let mut by = vec![vec![Vec::new(); kinds.len()]; m.parts.len()];
    for f in 0..mesh.faces.len() {
        if let Some(b) = by.get_mut(mesh.part[f] as usize) {
            b[looks[f]].push(f);
        }
    }
    let mut materials: Vec<(usize, String)> = kinds
        .iter()
        .map(|([rough, metal, glow, clear], n)| {
            let name = match (clear, glow, *metal > 10) {
                (1, ..) => "clear",
                (_, 1, _) => "glow",
                (.., true) => "metal",
                _ => "matt",
            };
            let more = match (clear, glow) {
                (1, _) => r#""alphaMode":"BLEND","#,
                (_, 1) => r#""emissiveFactor":[0.4,0.4,0.4],"#,
                _ => "",
            };
            let (r, k) = (*rough as f32 / 20.0, *metal as f32 / 20.0);
            let text = format!(r#"{{"name":"{name}{n}",{more}"pbrMetallicRoughness":{{"metallicFactor":{k},"roughnessFactor":{r}}}}}"#);
            (*n, text)
        })
        .collect();
    materials.sort_unstable();
    let materials: Vec<String> = materials.into_iter().map(|m| m.1).collect();
    for (i, p) in m.parts.iter().enumerate() {
        let joint = p.joint();
        let mut prims = String::new();
        for (k, faces) in by[i].iter().enumerate().filter(|f| !f.1.is_empty()) {
            let from = bin.len();
            // Corners that are the same in all are there once.
            let mut known: std::collections::HashMap<[u32; 10], u32> = Default::default();
            let mut list: Vec<u32> = Vec::with_capacity(faces.len() * 3);
            let mut all: Vec<[u32; 10]> = Vec::new();
            for f in faces {
                let (at, way) = (mesh.corners(*f), normals[*f]);
                for c in 0..3 {
                    let v = mesh.paint[mesh.faces[*f][c] as usize];
                    let (p, w) = (turn(at[c] - joint), turn(way[c].normalize_or(Vec3::Y)));
                    let rgb = v.rgb.to_array().map(|x| (lin(x) * 65535.0).round());
                    let one = [
                        p[0],
                        p[1],
                        p[2],
                        w[0],
                        w[1],
                        w[2],
                        rgb[0],
                        rgb[1],
                        rgb[2],
                        ((1.0 - v.clear) * 65535.0).round(),
                    ];
                    let one = one.map(f32::to_bits);
                    list.push(*known.entry(one).or_insert_with(|| {
                        all.push(one);
                        all.len() as u32 - 1
                    }));
                }
            }
            let (n, faces) = (all.len(), list.len());
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for c in &all {
                for a in 0..3 {
                    let q = f32::from_bits(c[a]);
                    lo[a] = lo[a].min(q);
                    hi[a] = hi[a].max(q);
                }
            }
            bin.extend(all.iter().flat_map(|c| &c[..3]).flat_map(|v| v.to_le_bytes()));
            bin.extend(all.iter().flat_map(|c| &c[3..6]).flat_map(|v| v.to_le_bytes()));
            bin.extend(
                all.iter()
                    .flat_map(|c| &c[6..])
                    .flat_map(|v| (f32::from_bits(*v) as u16).to_le_bytes()),
            );
            bin.extend(list.iter().flat_map(|v| v.to_le_bytes()));
            let sep = if n_views > 0 { "," } else { "" };
            let _ = write!(
                views,
                r#"{sep}{{"buffer":0,"byteOffset":{from},"byteLength":{l}}},{{"buffer":0,"byteOffset":{b},"byteLength":{l}}},{{"buffer":0,"byteOffset":{c},"byteLength":{d}}},{{"buffer":0,"byteOffset":{e},"byteLength":{g}}}"#,
                l = n * 12,
                b = from + n * 12,
                c = from + n * 24,
                d = n * 8,
                e = from + n * 32,
                g = faces * 4
            );
            let _ = write!(
                slots,
                r#"{sep}{{"bufferView":{n_views},"componentType":5126,"count":{n},"type":"VEC3","min":{lo:?},"max":{hi:?}}},{{"bufferView":{},"componentType":5126,"count":{n},"type":"VEC3"}},{{"bufferView":{},"componentType":5123,"normalized":true,"count":{n},"type":"VEC4"}},{{"bufferView":{},"componentType":5125,"count":{faces},"type":"SCALAR"}}"#,
                n_views + 1,
                n_views + 2,
                n_views + 3
            );
            let sep = if prims.is_empty() { "" } else { "," };
            let _ = write!(
                prims,
                r#"{sep}{{"attributes":{{"POSITION":{n_views},"NORMAL":{},"COLOR_0":{}}},"indices":{},"material":{k}}}"#,
                n_views + 1,
                n_views + 2,
                n_views + 3
            );
            n_views += 4;
        }
        let at = turn(joint - p.parent.map_or(Vec3::ZERO, |q| m.parts[q].joint()));
        let kids: Vec<usize> = (0..m.parts.len()).filter(|k| m.parts[*k].parent == Some(i)).collect();
        let sep = if i > 0 { "," } else { "" };
        let _ = write!(nodes, r#"{sep}{{"name":"{}","translation":{at:?}"#, p.name);
        if !kids.is_empty() {
            let _ = write!(nodes, r#","children":{kids:?}"#);
        }
        if !prims.is_empty() {
            let sep = if n_meshes > 0 { "," } else { "" };
            let _ = write!(meshes, r#"{sep}{{"name":"{}","primitives":[{prims}]}}"#, p.name);
            let _ = write!(nodes, r#","mesh":{n_meshes}"#);
            n_meshes += 1;
        }
        nodes.push('}');
    }
    let roots: Vec<usize> = (0..m.parts.len()).filter(|i| m.parts[*i].parent.is_none()).collect();
    let mut json = format!(
        concat!(
            r#"{{"asset":{{"version":"2.0","generator":"Clay"}},"scene":0,"scenes":[{{"nodes":{:?}}}],"nodes":[{}],"meshes":[{}],"#,
            r#""materials":[{}],"#,
            r#""buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#
        ),
        roots,
        nodes,
        meshes,
        materials.join(","),
        bin.len(),
        views,
        slots
    );
    while !json.len().is_multiple_of(4) {
        json.push(' ');
    }
    let mut out = Vec::with_capacity(json.len() + bin.len() + 28);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((28 + json.len() as u32 + bin.len() as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json.as_bytes());
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}
