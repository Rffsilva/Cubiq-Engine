//! MagicaVoxel `.vox` files in full: every model, the scene graph that
//! places them (moves, turns, groups, hidden objects and layers), object
//! names, the palette (MagicaVoxel's default one when the file has none)
//! and material settings (metal, glass, glowing).
//!
//! A scene becomes one prefab (everything where the artist put it) or one
//! prefab per object.

use std::collections::HashMap;

use glam::IVec3;
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};

use crate::models::VoxFile;

/// One model placed by the scene: model index, turn (rows of a signed
/// permutation matrix) and move, in MagicaVoxel's z-up axes.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub model: usize,
    pub rot: [[i32; 3]; 3],
    pub pos: [i32; 3],
    /// The object's name in MagicaVoxel, if it has one.
    pub name: Option<String>,
}

/// Material settings of one palette colour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxMaterial {
    pub metal: bool,
    /// 0 mirror .. 1 matte.
    pub roughness: f32,
    /// 0 .. 1.
    pub emission: f32,
    pub glass: bool,
}

const IDENTITY: [[i32; 3]; 3] = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];

/// MagicaVoxel's default palette (used when a file has no RGBA chunk):
/// a 6x6x6 colour cube from white down (blue changing fastest, black left
/// out), then ramps of red, green, blue and grey.
pub fn default_palette() -> [[u8; 4]; 256] {
    let mut p = [[0u8; 4]; 256];
    let steps = [0xff, 0xcc, 0x99, 0x66, 0x33, 0x00];
    let mut i = 1;
    for r in steps {
        for g in steps {
            for b in steps {
                if r == 0 && g == 0 && b == 0 {
                    continue;
                }
                p[i] = [r, g, b, 255];
                i += 1;
            }
        }
    }
    let ramp = [0xee, 0xdd, 0xbb, 0xaa, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11];
    for c in 0..4 {
        for v in ramp {
            p[i] = match c {
                0 => [v, 0, 0, 255],
                1 => [0, v, 0, 255],
                2 => [0, 0, v, 255],
                _ => [v, v, v, 255],
            };
            i += 1;
        }
    }
    debug_assert_eq!(i, 256);
    p
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
    end: usize,
}

impl Reader<'_> {
    fn i32(&mut self) -> Result<i32, String> {
        if self.i + 4 > self.end {
            return Err("a scene chunk is shorter than it says".into());
        }
        let v = i32::from_le_bytes(self.b[self.i..self.i + 4].try_into().unwrap());
        self.i += 4;
        Ok(v)
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.i32()?;
        if n < 0 || self.i + n as usize > self.end {
            return Err("a scene chunk has a bad string".into());
        }
        let s = String::from_utf8_lossy(&self.b[self.i..self.i + n as usize]).into_owned();
        self.i += n as usize;
        Ok(s)
    }
    fn dict(&mut self) -> Result<HashMap<String, String>, String> {
        let n = self.i32()?;
        if !(0..=4096).contains(&n) {
            return Err("a scene chunk has a bad dictionary".into());
        }
        let mut d = HashMap::new();
        for _ in 0..n {
            let k = self.string()?;
            let v = self.string()?;
            d.insert(k, v);
        }
        Ok(d)
    }
}

enum Node {
    Transform {
        attrs: HashMap<String, String>,
        child: i32,
        layer: i32,
        frame: HashMap<String, String>,
    },
    Group(Vec<i32>),
    Shape(Vec<i32>),
}

/// Decode MagicaVoxel's rotation byte into matrix rows.
pub fn rotation(r: u8) -> [[i32; 3]; 3] {
    let i0 = (r & 3) as usize;
    let i1 = ((r >> 2) & 3) as usize;
    if i0 > 2 || i1 > 2 || i0 == i1 {
        return IDENTITY;
    }
    let i2 = 3 - i0 - i1;
    let sign = |bit: u8| if (r >> bit) & 1 == 1 { -1 } else { 1 };
    let mut m = [[0; 3]; 3];
    m[0][i0] = sign(4);
    m[1][i1] = sign(5);
    m[2][i2] = sign(6);
    m
}

fn mul(a: &[[i32; 3]; 3], b: &[[i32; 3]; 3]) -> [[i32; 3]; 3] {
    let mut m = [[0; 3]; 3];
    for (r, row) in m.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    m
}

fn apply(m: &[[i32; 3]; 3], v: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

pub fn parse(b: &[u8]) -> Result<VoxFile, String> {
    if b.get(0..4) != Some(b"VOX ") {
        return Err("not a MagicaVoxel .vox file".into());
    }
    let rd = |i: usize| -> Result<u32, String> {
        b.get(i..i + 4)
            .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
            .ok_or_else(|| "truncated .vox file".to_string())
    };
    if b.get(8..12) != Some(b"MAIN") {
        return Err("missing MAIN chunk".into());
    }
    let mut sizes: Vec<[u32; 3]> = Vec::new();
    let mut shapes: Vec<([u32; 3], Vec<[u8; 4]>)> = Vec::new();
    let mut palette = default_palette();
    let mut own_palette = false;
    let mut nodes: HashMap<i32, Node> = HashMap::new();
    let mut hidden_layers: Vec<i32> = Vec::new();
    let mut materials = HashMap::new();
    let mut i = 20 + rd(12)? as usize;
    while i + 12 <= b.len() {
        let id = &b[i..i + 4];
        let n = rd(i + 4)? as usize;
        let kids = rd(i + 8)? as usize;
        let body = i + 12;
        let end = body
            .checked_add(n)
            .filter(|&e| e <= b.len())
            .ok_or("chunk runs past the end of the file")?;
        let mut r = Reader { b, i: body, end };
        match id {
            b"SIZE" => sizes.push([rd(body)?, rd(body + 4)?, rd(body + 8)?]),
            b"XYZI" => {
                let count = rd(body)? as usize;
                if body + 4 + count * 4 > end {
                    return Err("XYZI chunk is shorter than its count".into());
                }
                let size = *sizes.get(shapes.len()).ok_or("XYZI chunk without a SIZE chunk")?;
                let v = (0..count)
                    .map(|k| {
                        let o = body + 4 + k * 4;
                        [b[o], b[o + 1], b[o + 2], b[o + 3]]
                    })
                    .collect::<Vec<_>>();
                shapes.push((size, v));
            }
            b"RGBA" => {
                if n < 1024 {
                    return Err("RGBA chunk too short".into());
                }
                // Palette entry k describes colour index k + 1.
                for k in 0..255 {
                    let o = body + k * 4;
                    palette[k + 1] = [b[o], b[o + 1], b[o + 2], b[o + 3]];
                }
                own_palette = true;
            }
            b"nTRN" => {
                let nid = r.i32()?;
                let attrs = r.dict()?;
                let child = r.i32()?;
                let _reserved = r.i32()?;
                let layer = r.i32()?;
                let frames = r.i32()?;
                let frame = if frames > 0 { r.dict()? } else { HashMap::new() };
                nodes.insert(
                    nid,
                    Node::Transform {
                        attrs,
                        child,
                        layer,
                        frame,
                    },
                );
            }
            b"nGRP" => {
                let nid = r.i32()?;
                let _attrs = r.dict()?;
                let k = r.i32()?;
                if !(0..=65536).contains(&k) {
                    return Err("a group has a bad child count".into());
                }
                let kids = (0..k).map(|_| r.i32()).collect::<Result<Vec<_>, _>>()?;
                nodes.insert(nid, Node::Group(kids));
            }
            b"nSHP" => {
                let nid = r.i32()?;
                let _attrs = r.dict()?;
                let k = r.i32()?;
                if !(0..=65536).contains(&k) {
                    return Err("a shape has a bad model count".into());
                }
                let mut models = Vec::new();
                for _ in 0..k {
                    models.push(r.i32()?);
                    let _ = r.dict()?;
                }
                nodes.insert(nid, Node::Shape(models));
            }
            b"LAYR" => {
                let lid = r.i32()?;
                let attrs = r.dict()?;
                if attrs.get("_hidden").is_some_and(|v| v == "1") {
                    hidden_layers.push(lid);
                }
            }
            b"MATL" => {
                let mid = r.i32()?;
                let d = r.dict()?;
                let f = |k: &str| d.get(k).and_then(|v| v.parse::<f32>().ok());
                let kind = d.get("_type").map(String::as_str).unwrap_or("_diffuse");
                if (1..=255).contains(&mid) {
                    let m = VoxMaterial {
                        metal: kind == "_metal" && f("_metal").unwrap_or(1.0) > 0.25,
                        roughness: f("_rough").unwrap_or(0.85).clamp(0.0, 1.0),
                        emission: if kind == "_emit" {
                            (f("_emit").unwrap_or(1.0) * (1.0 + f("_flux").unwrap_or(0.0))).clamp(0.2, 1.0)
                        } else {
                            0.0
                        },
                        glass: kind == "_glass",
                    };
                    if m != VoxMaterial::default() && (m.metal || m.glass || m.emission > 0.0) {
                        materials.insert(mid as u8, m);
                    }
                }
            }
            _ => {}
        }
        i = end + kids;
    }
    if shapes.is_empty() {
        return Err(if sizes.is_empty() { "no SIZE chunk" } else { "no XYZI chunk" }.into());
    }
    let mut instances = Vec::new();
    if nodes.contains_key(&0) {
        walk(&nodes, &hidden_layers, 0, IDENTITY, [0; 3], None, shapes.len(), &mut instances, 0)?;
    }
    let (size, voxels) = shapes[0].clone();
    Ok(VoxFile {
        size,
        voxels,
        palette,
        models: shapes.len(),
        shapes,
        instances,
        materials,
        own_palette,
    })
}

#[allow(clippy::too_many_arguments)]
fn walk(
    nodes: &HashMap<i32, Node>,
    hidden_layers: &[i32],
    id: i32,
    rot: [[i32; 3]; 3],
    pos: [i32; 3],
    name: Option<String>,
    models: usize,
    out: &mut Vec<Instance>,
    depth: u32,
) -> Result<(), String> {
    if depth > 64 {
        return Err("the scene graph is too deep (or loops)".into());
    }
    if out.len() > 4096 {
        return Err("the scene has more than 4096 objects".into());
    }
    match nodes.get(&id) {
        None => Ok(()),
        Some(Node::Transform {
            attrs,
            child,
            layer,
            frame,
        }) => {
            if attrs.get("_hidden").is_some_and(|v| v == "1") || hidden_layers.contains(layer) {
                return Ok(());
            }
            let r = frame.get("_r").and_then(|v| v.parse::<u8>().ok()).map_or(IDENTITY, rotation);
            let t: Vec<i32> = frame
                .get("_t")
                .map(|v| v.split_whitespace().filter_map(|x| x.parse().ok()).collect())
                .unwrap_or_default();
            let t = if t.len() == 3 { [t[0], t[1], t[2]] } else { [0; 3] };
            let moved = apply(&rot, t);
            let pos2 = [pos[0] + moved[0], pos[1] + moved[1], pos[2] + moved[2]];
            let name = attrs.get("_name").cloned().or(name);
            walk(nodes, hidden_layers, *child, mul(&rot, &r), pos2, name, models, out, depth + 1)
        }
        Some(Node::Group(kids)) => {
            for k in kids {
                walk(nodes, hidden_layers, *k, rot, pos, name.clone(), models, out, depth + 1)?;
            }
            Ok(())
        }
        Some(Node::Shape(ms)) => {
            for &m in ms {
                if m >= 0 && (m as usize) < models {
                    out.push(Instance {
                        model: m as usize,
                        rot,
                        pos,
                        name: name.clone(),
                    });
                }
            }
            Ok(())
        }
    }
}

/// Coloured voxels of some instances in engine axes (y up): positions
/// (shifted so the smallest is 0), palette index, and the box size.
pub fn place(v: &VoxFile, instances: &[Instance]) -> Result<(IVec3, Vec<(IVec3, u8)>), String> {
    let mut pts: Vec<(IVec3, u8)> = Vec::new();
    // The box covers every model's whole box (as the artist sized it),
    // not only its solid voxels.
    let (mut lo, mut hi) = (IVec3::splat(i32::MAX), IVec3::splat(i32::MIN));
    for inst in instances {
        let (size, voxels) = &v.shapes[inst.model];
        let s = [size[0] as i32, size[1] as i32, size[2] as i32];
        // Voxel centres relative to the model's centre, doubled to stay
        // in whole numbers, turned, then moved; MagicaVoxel is z-up:
        // engine x = x, y = z, z = -y.
        let cell = |x: i32, y: i32, z: i32| {
            let w = apply(&inst.rot, [2 * x + 1 - s[0], 2 * y + 1 - s[1], 2 * z + 1 - s[2]]);
            let w = [0, 1, 2].map(|k| (w[k] + 2 * inst.pos[k]).div_euclid(2));
            IVec3::new(w[0], w[2], -w[1])
        };
        if s.iter().any(|&d| d < 1) {
            continue;
        }
        for k in 0..8 {
            let c = cell(
                if k & 1 == 0 { 0 } else { s[0] - 1 },
                if k & 2 == 0 { 0 } else { s[1] - 1 },
                if k & 4 == 0 { 0 } else { s[2] - 1 },
            );
            lo = lo.min(c);
            hi = hi.max(c);
        }
        for &[x, y, z, ci] in voxels {
            if ci == 0 || x as i32 >= s[0] || y as i32 >= s[1] || z as i32 >= s[2] {
                continue;
            }
            pts.push((cell(x as i32, y as i32, z as i32), ci));
        }
        if pts.len() > MAX_MODEL_VOXELS {
            return Err("the scene has too many voxels".into());
        }
    }
    if pts.is_empty() {
        return Err("the scene has no visible voxels".into());
    }
    let size = hi - lo + IVec3::ONE;
    if size.max_element() > MAX_MODEL_EDGE {
        return Err(format!(
            "the scene is {} x {} x {} voxels; at most {MAX_MODEL_EDGE} along each side (import objects separately)",
            size.x, size.y, size.z
        ));
    }
    if size.x as usize * size.y as usize * size.z as usize > MAX_MODEL_VOXELS {
        return Err("the scene's box is too large; import objects separately".into());
    }
    for p in &mut pts {
        p.0 -= lo;
    }
    Ok((size, pts))
}

/// What to import from a file: the whole visible scene as it is laid
/// out, or each object on its own. Files without a scene graph list
/// their models side by side.
pub fn groups(v: &VoxFile, separate: bool) -> Vec<(Option<String>, Vec<Instance>)> {
    let instances: Vec<Instance> = if v.instances.is_empty() {
        // No scene: models in a row along x, 2 voxels apart.
        let mut x = 0;
        v.shapes
            .iter()
            .enumerate()
            .map(|(k, (s, _))| {
                let pos = [x + s[0] as i32 / 2, 0, s[2] as i32 / 2];
                x += s[0] as i32 + 2;
                Instance {
                    model: k,
                    rot: IDENTITY,
                    pos,
                    name: None,
                }
            })
            .collect()
    } else {
        v.instances.clone()
    };
    if !separate {
        return vec![(None, instances)];
    }
    instances.into_iter().map(|i| (i.name.clone(), vec![i])).collect()
}

/// Build a model from placed voxels, mapping palette indices with `map`.
pub fn to_model(size: IVec3, pts: &[(IVec3, u8)], map: &HashMap<u8, u16>) -> Result<VoxelModel, String> {
    let mut voxels = vec![0u16; (size.x * size.y * size.z) as usize];
    for (p, ci) in pts {
        if let Some(&m) = map.get(ci) {
            voxels[(p.x + size.x * (p.y + size.y * p.z)) as usize] = m;
        }
    }
    VoxelModel::new(size, voxels).ok_or_else(|| "bad model".into())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn chunk(id: &[u8; 4], body: Vec<u8>) -> Vec<u8> {
        let mut c = id.to_vec();
        c.extend((body.len() as u32).to_le_bytes());
        c.extend(0u32.to_le_bytes());
        c.extend(body);
        c
    }

    fn s(v: &str) -> Vec<u8> {
        let mut o = (v.len() as i32).to_le_bytes().to_vec();
        o.extend(v.as_bytes());
        o
    }

    fn dict(pairs: &[(&str, &str)]) -> Vec<u8> {
        let mut o = (pairs.len() as i32).to_le_bytes().to_vec();
        for (k, v) in pairs {
            o.extend(s(k));
            o.extend(s(v));
        }
        o
    }

    fn i(v: i32) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }

    /// Two one-voxel-thick 2x1x1 models placed by a scene: the second
    /// moved 10 voxels along x and turned a quarter about z, named
    /// "lamp"; a third object hidden. No RGBA chunk: default palette.
    pub fn scene_vox() -> Vec<u8> {
        let mut c = Vec::new();
        for _ in 0..3 {
            let mut size = Vec::new();
            for d in [2u32, 1, 1] {
                size.extend(d.to_le_bytes());
            }
            c.extend(chunk(b"SIZE", size));
            let mut xyzi = 2u32.to_le_bytes().to_vec();
            xyzi.extend([0, 0, 0, 1]);
            xyzi.extend([1, 0, 0, 216]);
            c.extend(chunk(b"XYZI", xyzi));
        }
        let trn = |id: i32, child: i32, attrs: &[(&str, &str)], frame: &[(&str, &str)]| {
            let mut b = i(id);
            b.extend(dict(attrs));
            b.extend(i(child));
            b.extend(i(-1));
            b.extend(i(0));
            b.extend(i(1));
            b.extend(dict(frame));
            chunk(b"nTRN", b)
        };
        let shp = |id: i32, model: i32| {
            let mut b = i(id);
            b.extend(dict(&[]));
            b.extend(i(1));
            b.extend(i(model));
            b.extend(dict(&[]));
            chunk(b"nSHP", b)
        };
        c.extend(trn(0, 1, &[], &[]));
        let mut g = i(1);
        g.extend(dict(&[]));
        g.extend(i(3));
        g.extend(i(2));
        g.extend(i(4));
        g.extend(i(6));
        c.extend(chunk(b"nGRP", g));
        c.extend(trn(2, 3, &[("_name", "post")], &[("_t", "0 0 0")]));
        c.extend(shp(3, 0));
        // Rotation byte 17: rows pick columns 1, 0 (with the first row
        // negated): a quarter turn about z.
        c.extend(trn(4, 5, &[("_name", "lamp")], &[("_t", "10 0 0"), ("_r", "17")]));
        c.extend(shp(5, 1));
        c.extend(trn(6, 7, &[("_hidden", "1")], &[("_t", "40 0 0")]));
        c.extend(shp(7, 2));
        let mut m = i(216);
        m.extend(dict(&[("_type", "_emit"), ("_emit", "0.8")]));
        c.extend(chunk(b"MATL", m));
        let mut f = b"VOX ".to_vec();
        f.extend(200u32.to_le_bytes());
        f.extend(b"MAIN");
        f.extend(0u32.to_le_bytes());
        f.extend((c.len() as u32).to_le_bytes());
        f.extend(c);
        f
    }

    #[test]
    fn default_palette_matches_magicavoxel() {
        let p = default_palette();
        assert_eq!(p[1], [255, 255, 255, 255]);
        assert_eq!(p[2], [255, 255, 204, 255]);
        assert_eq!(p[215], [0, 0, 51, 255]);
        assert_eq!(p[216], [238, 0, 0, 255]);
        assert_eq!(p[255], [17, 17, 17, 255]);
    }

    #[test]
    fn rotation_bytes_decode() {
        assert_eq!(rotation(4), IDENTITY);
        let r = rotation(17);
        assert_eq!(r, [[0, -1, 0], [1, 0, 0], [0, 0, 1]]);
    }

    #[test]
    fn scenes_place_turn_hide_and_name() {
        let v = parse(&scene_vox()).unwrap();
        assert!(!v.own_palette);
        assert_eq!(v.models, 3);
        assert_eq!(v.instances.len(), 2, "the hidden object is left out");
        assert_eq!(v.instances[1].name.as_deref(), Some("lamp"));
        assert!(v.materials.get(&216).is_some_and(|m| m.emission > 0.5));
        let (size, pts) = place(&v, &v.instances).unwrap();
        // The post lies along x at the origin; the lamp, turned, lies
        // along y (vox) = along z (engine), 10 voxels away.
        assert_eq!(size.y, 1);
        assert_eq!(pts.len(), 4);
        assert!(size.x >= 10 && size.z == 2, "{size}");
        let sep = groups(&v, true);
        assert_eq!(sep.len(), 2);
        assert_eq!(sep[0].0.as_deref(), Some("post"));
        let (s1, _) = place(&v, &sep[1].1).unwrap();
        assert_eq!(s1, IVec3::new(1, 1, 2));
    }
}
