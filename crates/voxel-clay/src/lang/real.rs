//! `real armchair_01 height=0.9 color=oak`: a real thing (voxel-real) as a
//! shape like any other, in its own colours or in another one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use glam::{Affine3A, Vec3};
use voxel_real::{Real, Thing};

use super::*;
use crate::skin::Pictured;

/// For the list of words: everything there is, sort by sort, or what fits
/// some words best.
pub fn words(find: Option<&str>) -> String {
    let one = |t: &Thing| {
        let s = t.size;
        format!("- `{}` ({:.2} long, {:.2} high, {:.2} wide): {}", t.name, s.x, s.y, s.z, t.about)
    };
    if let Some(words) = find {
        let tones = |t: &'static Thing| {
            let r = t.real();
            let all: Vec<String> = r
                .tones
                .iter()
                .map(|(c, share)| {
                    let [r, g, b] = (*c * 255.0).to_array().map(|v| v.round() as u8);
                    format!("#{r:02x}{g:02x}{b:02x} {:.0}%", share * 100.0)
                })
                .collect();
            let pieces = if r.pieces > 1 {
                format!("; {} loose pieces", r.pieces)
            } else {
                String::new()
            };
            format!("{}; colours {}{pieces}", one(t), all.join(", "))
        };
        let all: Vec<String> = voxel_real::find(words).into_iter().take(12).map(tones).collect();
        return if all.is_empty() {
            format!("Nothing real fits '{words}'.")
        } else {
            all.join("\n")
        };
    }
    let mut sorts: std::collections::BTreeMap<&str, Vec<&str>> = Default::default();
    for t in voxel_real::things() {
        sorts.entry(&t.kind).or_default().push(&t.name);
    }
    let all: Vec<String> = sorts.iter().map(|(k, l)| format!("- {k}: {}", l.join(" "))).collect();
    include_str!("../REAL.md").replace("ALL_THINGS", &all.join("\n"))
}

pub(super) fn shape(a: &Args) -> Res<(Shape, Affine3A)> {
    let eg = "for example: real sofa_02 at=0,0,0 height=0.8, with color=red for another colour";
    let known = a.flags.iter().find_map(|f| voxel_real::thing(f.trim_matches('"')).map(|t| (*f, t)));
    let Some((flag, t)) = known else {
        let Some(said) = a.flags.first() else {
            return fault(a.line, "real needs the name of a thing", eg);
        };
        let said = said.trim_matches('"').replace('_', " ");
        let near: Vec<&str> = voxel_real::find(&said).iter().take(8).map(|t| t.name.as_str()).collect();
        let hint = if near.is_empty() {
            "model_language {\"example\": \"real\"} lists them all; write it from shapes when there is none".to_string()
        } else {
            format!("the nearest are: {}", near.join(" "))
        };
        return fault(a.line, format!("there is no real thing called '{said}'"), hint);
    };
    a.used.borrow_mut().push(flag.into());
    let piece = a.num("piece", 0.0)?;
    let coloured = ["color", "colour", "color1", "color2", "color3"].iter().any(|k| a.raw(k).is_some());
    let keep = a.num("keep", if coloured { 0.0 } else { 1.0 })?;
    if !(0.0..=1.0).contains(&keep) {
        return a.bad("keep", "how much of its own colour stays, 0 to 1".into());
    }
    let r = t.real();
    if piece < 0.0 || piece as usize > r.pieces {
        return a.bad("piece", format!("it has {} loose pieces: 1 is the largest", r.pieces));
    }
    let skin = skin(t, &r, piece as usize, keep);
    // Its size: as it is, by one side, or each side on its own.
    let (lo, hi) = skin.points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let e = (hi - lo).max(Vec3::splat(1e-6));
    let mut by = [None; 3];
    for (k, key) in ["long", "height", "wide"].into_iter().enumerate() {
        if a.raw(key).is_some() {
            let v = a.num(key, 0.0)?;
            if v <= 0.0 {
                return a.bad(key, "must be more than 0".into());
            }
            by[k] = Some(v / e[k]);
        }
    }
    let given: Vec<f32> = by.iter().flatten().copied().collect();
    let all = if given.is_empty() {
        t.metres
    } else {
        given.iter().product::<f32>().powf(1.0 / given.len() as f32)
    };
    let scale = Vec3::from_array(by.map(|b| b.unwrap_or(all)));
    Ok((Shape::Skin(skin), Affine3A::from_scale(scale)))
}

/// `color1=green color3=black`: new colours for its main ones.
pub(super) fn recolour(a: &Args, shape: &mut Shape, new: [Option<Vec3>; 3]) -> Res<()> {
    let Shape::Skin(s) = shape else { return Ok(()) };
    let Some(k) = (0..3).rev().find(|k| new[*k].is_some()) else {
        return Ok(());
    };
    let tones = s.picture.as_ref().map_or(0, |o| o.real.tones.len());
    if k >= tones {
        return a.bad(
            ["color1", "color2", "color3"][k],
            format!("it has {tones} main colour{}", if tones == 1 { "" } else { "s" }),
        );
    }
    // Copies share it. The old skin is kept too: its address is the key.
    type Kept = HashMap<(usize, [u32; 9]), (Arc<Skin>, Arc<Skin>)>;
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let bits = std::array::from_fn(|i| new[i / 3].map_or(u32::MAX, |c| c[i % 3].to_bits()));
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_default();
    if kept.len() > 200 {
        kept.clear();
    }
    let made = kept.entry((Arc::as_ptr(s) as usize, bits)).or_insert_with(|| {
        let mut one = (**s).clone();
        if let Some(o) = &mut one.picture {
            o.new = new;
        }
        (s.clone(), Arc::new(one))
    });
    *s = made.1.clone();
    Ok(())
}

/// The thing, or one loose piece of it, as a skin that stands on 0. Kept:
/// copies share it.
fn skin(t: &'static Thing, r: &Arc<Real>, piece: usize, keep: f32) -> Arc<Skin> {
    type Key = (&'static str, usize, u32);
    static KEPT: Mutex<Option<HashMap<Key, Arc<Skin>>>> = Mutex::new(None);
    let key = (t.name.as_str(), piece, keep.to_bits());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_default();
    if let Some(s) = kept.get(&key) {
        return s.clone();
    }
    let faces: Vec<u32> = (0..r.faces.len() as u32)
        .filter(|f| piece == 0 || r.piece[*f as usize] as usize == piece - 1)
        .collect();
    let mut new: HashMap<u32, u32> = HashMap::new();
    let mut points: Vec<Vec3> = Vec::new();
    let index = faces
        .iter()
        .map(|f| {
            r.faces[*f as usize].map(|i| {
                let at = *new.entry(i).or_insert_with(|| {
                    points.push(r.points[i as usize]);
                    points.len() as u32 - 1
                });
                (at, 0)
            })
        })
        .collect();
    if piece > 0 {
        let (lo, hi) = points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let foot = Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5);
        points.iter_mut().for_each(|p| *p -= foot);
    }
    let mut s = Skin::new(points, index, vec![[0; 3]], 0.002, 40.0);
    s.picture = Some(Pictured {
        real: r.clone(),
        faces,
        keep,
        light: r.light(),
        new: [None; 3],
        shell: 0.0,
    });
    let s = Arc::new(s);
    // Not without end, in a server that runs for days.
    if kept.len() > 200 {
        kept.clear();
    }
    kept.insert(key, s.clone());
    s
}
