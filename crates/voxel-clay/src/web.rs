//! A model packed small, for web pages that turn it around.

use std::collections::HashMap;

use glam::Vec3;

use crate::compare::as_skin;
use crate::mesh::{Mesh, fewer};
use crate::original::weld;

pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16 | (c.get(1).copied().unwrap_or(0) as u32) << 8 | c.get(2).copied().unwrap_or(0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() {
                A[(v >> (18 - 6 * k) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    s
}

/// `{lo, size, n, p, c, m}`: corners of every face as 16-bit places with
/// 8-bit normals (`m`: normal x y z and shine), 8-bit colours. Returns the
/// JSON and the number of faces.
pub fn pack(m: &Mesh, want: usize) -> (String, usize) {
    let mut out;
    let m = if m.faces.len() > want {
        let (at, tri) = weld(m);
        let keep: Vec<usize> = (0..tri.len())
            .filter(|i| tri[*i][0] != tri[*i][1] && tri[*i][1] != tri[*i][2] && tri[*i][2] != tri[*i][0])
            .collect();
        let tri: Vec<[u32; 3]> = keep.iter().map(|i| tri[*i]).collect();
        let tint: Vec<Vec3> = keep
            .iter()
            .map(|f| m.faces[*f].iter().map(|i| m.paint[*i as usize].rgb).sum::<Vec3>() / 3.0)
            .collect();
        let (p, f, from) = fewer(
            &at,
            &tri,
            &|a, b| {
                let d = (tint[a] - tint[b]).abs().max_element();
                if d > 0.04 { d * 1.5 } else { 0.0 }
            },
            want,
            f32::MAX,
        );
        let look = as_skin(m);
        out = Mesh::default();
        for (t, o) in f.iter().zip(&from) {
            let c = t.map(|i| p[i as usize]);
            let mid = (c[0] + c[1] + c[2]) / 3.0;
            let n = out.at.len() as u32;
            let o = keep[*o];
            for q in c {
                let mut paint = m.paint[m.faces[o][0] as usize];
                paint.rgb = Vec3::from_array(look.colour(q.lerp(mid, 0.15)));
                out.at.push(q);
                out.paint.push(paint);
            }
            out.faces.push([n, n + 1, n + 2]);
            out.part.push(m.part[o]);
            out.crease.push(m.crease[o]);
        }
        &out
    } else {
        m
    };
    let (lo, hi) = m.bounds();
    let size = (hi - lo).max_element().max(1e-9);
    let normals = m.normals();
    let (mut p, mut c, mut s) = (Vec::new(), Vec::new(), Vec::new());
    for (f, n) in m.faces.iter().zip(&normals) {
        for (i, n) in f.iter().zip(n) {
            let q = (m.at[*i as usize] - lo) / size * 65535.0;
            for v in q.to_array() {
                p.extend((v.round() as u16).to_le_bytes());
            }
            let a = m.paint[*i as usize];
            c.extend((a.rgb * 255.0).round().to_array().map(|v| v as u8));
            c.push((a.glow * 255.0) as u8);
            s.extend(n.to_array().map(|v| (v * 127.0).round() as i8 as u8));
            s.push((a.metal.round() * 128.0 + a.rough * 127.0) as u8);
        }
    }
    let j = format!(
        r#"{{"lo":[{},{},{}],"size":{size},"n":{},"p":"{}","c":"{}","m":"{}"}}"#,
        lo.x,
        lo.y,
        lo.z,
        m.faces.len(),
        base64(&p),
        base64(&c),
        base64(&s)
    );
    (j, m.faces.len())
}

/// The same for a baked model: places, normals and picture places, each
/// corner once, and the faces; the pictures go beside it.
pub fn pack_baked(b: &crate::bake::Baked) -> String {
    let m = &b.mesh;
    let (lo, hi) = m.bounds();
    let size = (hi - lo).max_element().max(1e-9);
    let (mut p, mut s, mut u, mut faces) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut known: HashMap<([u16; 3], [i8; 3], [u16; 2]), u32> = HashMap::new();
    for (f, c) in m.faces.iter().enumerate() {
        for k in 0..3 {
            let at = ((m.at[c[k] as usize] - lo) / size * 65535.0).to_array().map(|v| v.round() as u16);
            let n = b.normals[f][k].to_array().map(|v| (v * 127.0).round() as i8);
            let t = b.uv[f][k].to_array().map(|v| (v * 65535.0).round() as u16);
            let next = known.len() as u32;
            let id = *known.entry((at, n, t)).or_insert_with(|| {
                p.extend(at.iter().flat_map(|v| v.to_le_bytes()));
                s.extend(n.map(|v| v as u8));
                s.push(0);
                u.extend(t.iter().flat_map(|v| v.to_le_bytes()));
                next
            });
            faces.extend(id.to_le_bytes());
        }
    }
    format!(
        r#"{{"size":{size},"n":{},"p":"{}","m":"{}","u":"{}","f":"{}"}}"#,
        m.faces.len(),
        base64(&p),
        base64(&s),
        base64(&u),
        base64(&faces)
    )
}
