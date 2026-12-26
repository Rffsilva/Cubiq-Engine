//! `animal tiger height=0.95 pose=walk`: a real animal's body (voxel-animal)
//! with its joints as parts. The kinds, their colours and marks are Clay
//! text: kit/animals.clay.

use std::sync::{Arc, OnceLock};

use glam::{Affine3A, Mat3, Quat, Vec3};
use voxel_animal::{Body, Form, Size};

use super::*;

/// The kinds of animals there are.
pub fn kinds() -> &'static [Def] {
    static K: OnceLock<Vec<Def>> = OnceLock::new();
    K.get_or_init(|| {
        let mut defs = Vec::new();
        if let Err(e) = tree(&lines(include_str!("../kit/animals.clay"), true), &mut 0, &mut defs, None) {
            eprintln!("clay animals: {e}");
        }
        defs
    })
}

/// Setting, the least and the most it may be, what it is.
pub const FORM: &[(&str, f32, f32, &str)] = &[
    ("leg", 0.3, 3.0, "length of the legs; two numbers: hind, fore"),
    ("bulk", 0.3, 3.0, "the trunk; two numbers: how wide, how deep"),
    ("trunk", 0.4, 2.5, "length of the trunk"),
    ("thick", 0.4, 3.0, "thickness of the legs"),
    ("neck", 0.3, 5.0, "length of the neck"),
    ("head", 0.4, 2.5, "size of the head"),
    ("muzzle", 0.3, 2.5, "length of the face before the eyes"),
    ("ear", 0.2, 4.0, "size of the ears"),
    ("tail", 0.1, 4.0, "length of the tail"),
    ("brush", 0.3, 4.0, "thickness of the tail"),
    ("eye", 0.3, 4.0, "size of the eyes"),
    ("soft", 0.0, 1.0, "smooths muscles and folds away, for toys; 0 as usual"),
];

/// Tones for `coat=` which need no `color` line.
pub const COATS: [(&str, [u8; 3]); 8] = [
    ("black", [30, 27, 26]),
    ("brown", [82, 50, 29]),
    ("chestnut", [122, 62, 32]),
    ("golden", [196, 138, 68]),
    ("cream", [228, 206, 162]),
    ("white", [236, 232, 222]),
    ("grey", [122, 120, 116]),
    ("blue", [84, 92, 102]),
];

const SIZES: [&str; 3] = ["height", "tall", "long"];

/// For the list of words: every kind, pose and setting.
pub fn words() -> String {
    let all: Vec<String> = kinds()
        .iter()
        .filter(|d| !d.about.is_empty())
        .map(|d| {
            let set = d.params.iter().filter(|p| p.0 != "like" && p.0 != "base");
            let set: Vec<String> = set.map(|(k, v)| format!("{k}={v}")).collect();
            format!("- `{}`: {} ({})", d.name, d.about, set.join(" "))
        })
        .collect();
    let poses: Vec<String> = voxel_animal::poses()
        .iter()
        .map(|p| format!("- `{}`: {}", p.name, p.about))
        .collect();
    let form: Vec<String> = FORM.iter().map(|f| format!("- `{}` ({} to {}): {}", f.0, f.1, f.2, f.3)).collect();
    let bases: Vec<&str> = voxel_animal::bases().iter().map(|b| b.name.as_str()).collect();
    include_str!("../ANIMAL.md")
        .replace("ALL_KINDS", &all.join("\n"))
        .replace("ALL_POSES", &poses.join("\n"))
        .replace("ALL_SETTINGS", &form.join("\n"))
        .replace("ALL_BASES", &bases.join(", "))
}

/// The fins on one joint, in its frame.
struct Fins {
    joint: usize,
    part: usize,
    points: Vec<Vec3>,
    faces: Vec<[(u32, u32); 3]>,
    colours: Vec<usize>,
}

/// Meshes of a base which are thin sheets, or plates with fine gaps.
const THIN: [&str; 5] = ["fin", "ray", "feeler", "shell", "plate"];

impl Reader {
    /// The kind and those it is like, itself last.
    fn kind(&self, l: &Line, name: &str) -> Res<Vec<Def>> {
        let find = |n: &str| {
            let own = self.defs.get(n).filter(|d| d.params.iter().any(|p| p.0 == "like" || p.0 == "base"));
            own.or_else(|| kinds().iter().find(|d| d.name == n)).cloned()
        };
        let mut out: Vec<Def> = Vec::new();
        let mut next = Some(name.to_string());
        while let Some(n) = next {
            let Some(d) = find(&n) else {
                let all: Vec<&str> = kinds().iter().filter(|d| !d.about.is_empty()).map(|d| d.name.as_str()).collect();
                return fault(
                    l,
                    format!("there is no animal '{n}'"),
                    format!(
                        "there are: {}. Take the nearest and change it, or write your own: def NAME like=wolf leg=1.2 ... end",
                        all.join(" ")
                    ),
                );
            };
            if out.len() > 8 {
                return fault(l, format!("'{n}' is like itself"), "`like=` names another animal");
            }
            next = d.params.iter().find(|p| p.0 == "like").map(|p| p.1.clone());
            out.push(d);
        }
        out.reverse();
        Ok(out)
    }

    pub(super) fn animal(&mut self, l: &Line, env: &mut Env, scope: &Scope, here: &mut Vec<Here>) -> Res<()> {
        let eg = "for example: animal tiger height=0.95 pose=walk";
        if scope.base.is_some() || scope.frame != Affine3A::IDENTITY {
            return fault(
                l,
                "an animal stands on the model itself",
                "write the line outside of parts and pieces",
            );
        }
        let name = match l.words.get(1).map(|w| w.trim_matches('"')) {
            Some(n) if !n.contains('=') && !n.contains(',') => n.to_string(),
            _ => return fault(l, "an animal needs a kind", eg),
        };
        let kind = self.kind(l, &name)?;
        let given: Vec<String> = l.words[2..].to_vec();
        let gives = |k: &str| given.iter().any(|w| w.split_once('=').is_some_and(|w| w.0 == k));
        // What the kind says, then what the line says.
        let mut all = vec!["animal".to_string(), name.clone()];
        let mut size = None;
        for (k, v) in kind.iter().flat_map(|d| &d.params) {
            if SIZES.contains(&k.as_str()) {
                size = Some(format!("{k}={v}"));
            } else {
                all.push(format!("{k}={v}"));
            }
        }
        if !SIZES.iter().any(|k| gives(k)) {
            all.extend(size);
        }
        all.extend(given.iter().cloned());
        let line = Line { words: all, ..l.clone() };
        let a = Args::new(&line, 2, env);
        a.raw("like");
        let base = a.word("base").unwrap_or_default();
        let Some(base) = voxel_animal::base(&base) else {
            let all: Vec<&str> = voxel_animal::bases().iter().map(|b| b.name.as_str()).collect();
            return fault(l, format!("there is no base '{base}'"), format!("there are: {}", all.join(" ")));
        };
        let mut form = Form::default();
        let mut eye = 1.0;
        for (k, lo, hi, what) in FORM {
            let Some(v) = a.nums(k)? else { continue };
            let two = matches!(*k, "leg" | "bulk");
            if v.is_empty() || v.len() > 1 + two as usize || v.iter().any(|v| !(*lo..=*hi).contains(v)) {
                return a.bad(
                    k,
                    format!("{what}: {lo} to {hi}{}", if *k == "soft" { "" } else { ", 1 is as usual" }),
                );
            }
            let both = [v[0], *v.last().unwrap_or(&v[0])];
            match *k {
                "leg" => form.leg = both,
                "bulk" => form.bulk = both,
                "trunk" => form.trunk = v[0],
                "thick" => form.thick = v[0],
                "neck" => form.neck = v[0],
                "head" => form.head = v[0],
                "muzzle" => form.muzzle = v[0],
                "ear" => form.ear = v[0],
                "tail" => form.tail = v[0],
                "brush" => form.brush = v[0],
                "soft" => form.soft = v[0],
                _ => eye = v[0],
            }
        }
        let mut size = None;
        for k in SIZES {
            let v = a.num(k, 0.0)?;
            if a.raw(k).is_none() {
                continue;
            }
            if size.is_some() {
                return fault(l, "give one size: height=, tall= or long=", eg);
            }
            if !(0.01..=30.0).contains(&v) {
                return a.bad(k, "0.01 to 30 metres".into());
            }
            size = Some(match k {
                "height" => Size::Back(v),
                "tall" => Size::Tall(v),
                _ => Size::Long(v),
            });
        }
        let word = a.word("pose").unwrap_or("stand".into());
        let Some(pose) = voxel_animal::pose(&word) else {
            let all: Vec<&str> = voxel_animal::poses().iter().map(|p| p.name.as_str()).collect();
            return fault(
                l,
                format!("there is no pose '{word}' for animals"),
                format!("there are: {}", all.join(" ")),
            );
        };
        let joints = || base.joints.iter().map(|j| j.name.as_str());
        let cannot = a.word("cannot").unwrap_or_default();
        let able = |p: &voxel_animal::Pose| cannot.split(',').all(|c| c != p.name) && p.lacks(joints()).is_none();
        if !able(pose) {
            let all: Vec<&str> = voxel_animal::poses().iter().filter(|p| able(p)).map(|p| p.name.as_str()).collect();
            let why = pose
                .lacks(joints())
                .map_or(String::new(), |w| format!(": it has no {}", w.replace('|', " or ")));
            return fault(
                l,
                format!("'{name}' cannot do pose={word}{why}"),
                format!("it can: {}; or turn joints: turn_head=20", all.join(" ")),
            );
        }
        // `turn_tail=40`: joints turned further, the skin bending with them.
        let mut pose = pose.clone();
        for k in given.iter().filter_map(|w| Some(w.split_once('=')?.0)) {
            let Some(j) = k.strip_prefix("turn_") else { continue };
            if !joints().any(|n| n == j || n.strip_suffix("_r") == Some(j)) {
                let mut all: Vec<&str> = joints().map(|n| n.trim_end_matches("_r")).filter(|n| !n.ends_with("_l")).collect();
                all.dedup();
                return fault(l, format!("{k}: '{name}' has no joint '{j}'"), format!("it has: {}", all.join(" ")));
            }
            let v = a.nums(k)?.unwrap_or_default();
            if v.is_empty() || v.len() > 3 || v.iter().any(|v| v.abs() > 180.0) {
                return a.bad(k, "degrees: up, to the right, rolled to the right, one to three numbers".into());
            }
            let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
            // Up and right are where its end goes: a tail points back.
            let back = if j.starts_with("tail") { -1.0 } else { 1.0 };
            pose.more.insert(j.into(), [g(0) * back, g(1) * back, g(2)]);
        }
        let at = a.vec("at", false)?.unwrap_or(Vec3::ZERO);
        let place = Affine3A::from_rotation_translation(turn(a.vec("turn", false)?.unwrap_or(Vec3::ZERO)), at);
        let marks = a.num("marks", 1.0)? != 0.0;
        let look = a.num("look", 60.0)?;
        let pupil = match a.nums("pupil")? {
            Some(v) if v.len() == 2 => [v[0], v[1]],
            Some(_) => {
                return a.bad(
                    "pupil",
                    "two numbers, how tall and how wide, in shares of the eye: pupil=1.1,0.3".into(),
                );
            }
            None => [1.1; 2],
        };
        let (coat, collar) = (a.word("coat"), a.word("collar"));
        a.done(false)?;

        let mut body = Body::new(base, &form, &pose, size.unwrap_or(Size::Long(1.0)));
        let u = body.unit;
        let mut e = self.globals.clone();
        let numbers = [
            ("animal_long", u),
            ("animal_back", body.back),
            ("animal_tall", body.tall),
            ("neck_wide", body.neck.0),
            ("neck_deep", body.neck.1),
            ("pupil_tall", pupil[0]),
            ("pupil_wide", pupil[1]),
        ];
        for (k, v) in numbers {
            self.globals.insert(k.into(), Val::Num(v));
            env.insert(k.into(), Val::Num(v));
            e.insert(k.into(), Val::Num(v));
        }

        // Colours: the kind's, unless the text has its own of that name.
        let on = |n: &Node| matches!(n, Node::Line(l) if matches!(l.words[0].as_str(), "on" | "marks"));
        for n in kind.iter().flat_map(|d| d.body.iter().take_while(|n| !on(n))) {
            match n {
                Node::Line(c) if c.words[0] == "color" => {
                    if !self.own.contains(c.words.get(1).unwrap_or(&String::new())) {
                        self.set_colour(c, &e)?;
                    }
                }
                Node::Line(c) => {
                    return fault(
                        c,
                        "an animal's kind begins with its colours",
                        "then come `on JOINT` and shapes, places as on its base",
                    );
                }
                _ => {}
            }
        }
        if let Some(c) = coat {
            let known = self.model.colours.iter().any(|x| x.name == c);
            let usual = self.model.colours.iter().find(|x| x.name == "coat");
            let mut c = match (COATS.iter().find(|k| k.0 == c), usual) {
                // Another tone of the same fur.
                (Some((_, tone)), Some(usual)) if !known => crate::model::Colour {
                    rgb: Vec3::from(tone.map(|v| v as f32 / 255.0)),
                    to: None,
                    marks: None,
                    ..usual.clone()
                },
                _ => {
                    let k = self.colour(l, &c, env)?;
                    self.model.colours[k].clone()
                }
            };
            c.name = "coat".into();
            match self.model.colours.iter_mut().find(|x| x.name == "coat") {
                Some(x) => *x = c,
                None => self.model.colours.push(c),
            }
        }

        // Joints as parts.
        let first = self.model.parts.len();
        let mut spots: Vec<Affine3A> = Vec::new();
        for j in &body.joints {
            let (stem, side) = match (j.name.strip_suffix("_l"), j.name.strip_suffix("_r")) {
                (Some(s), _) => (s, "l"),
                (_, Some(s)) => (s, "r"),
                _ => (j.name.as_str(), ""),
            };
            let flip = if side == "l" { mirror() } else { Affine3A::IDENTITY };
            let up = j.parent.map(|p| first + p);
            let id = self.add_part(l, stem, String::new(), side, up, place * j.frame * flip)?;
            let part = &mut self.model.parts[id];
            // All of it is one skin.
            part.melt = if up.is_some() { u * 0.002 } else { 0.0 };
            if stem == "ear" {
                part.detail = 1.6;
            }
            if stem == "head" {
                part.care = 2.0;
                part.detail = 1.6;
            }
            spots.push(place * j.marks * flip);
        }
        // Fins are too thin to melt into the body: each joint's are a part of
        // their own, whose faces are kept as they are.
        let (thin, pieces): (Vec<_>, Vec<_>) = std::mem::take(&mut body.pieces)
            .into_iter()
            .partition(|p| THIN.contains(&p.mesh.as_str()));
        let mut fins: Vec<Fins> = Vec::new();
        for p in thin {
            let word = if self.model.colours.iter().any(|c| c.name == p.mesh) {
                p.mesh.as_str()
            } else {
                "coat"
            };
            let colour = self.colour(l, word, &e)?;
            if fins.iter().all(|f| f.joint != p.joint) {
                let stem = if matches!(p.mesh.as_str(), "shell" | "plate") {
                    "shell"
                } else {
                    "fins"
                };
                let n = if fins.is_empty() {
                    String::new()
                } else {
                    (fins.len() + 1).to_string()
                };
                let part = self.add_part(l, stem, n, "", Some(first + p.joint), place * body.joints[p.joint].frame)?;
                spots.push(place * body.joints[p.joint].marks);
                fins.push(Fins {
                    joint: p.joint,
                    part,
                    points: vec![],
                    faces: vec![],
                    colours: vec![],
                });
            }
            let Some(f) = fins.iter_mut().find(|f| f.joint == p.joint) else {
                continue;
            };
            let k = f.colours.iter().position(|c| *c == colour).unwrap_or_else(|| {
                f.colours.push(colour);
                f.colours.len() - 1
            }) as u32;
            let from = f.points.len() as u32;
            f.points.extend(p.points.iter().map(|q| p.along.transform_point3(*q)));
            f.faces.extend(p.faces.iter().map(|t| t.map(|c| (c + from, k))));
        }
        for f in fins {
            let rgb = |c: &usize| (self.model.colours[*c].rgb * 255.0).round().to_array().map(|v| v as u8);
            let colours = f.colours.iter().map(rgb).collect();
            let skin = Skin::new(f.points, f.faces, colours, 0.0, 50.0).as_sheet();
            let frame = self.model.parts[f.part].frame;
            self.model.items.push(self.skin_item(l, f.part, skin, frame, f.colours[0]));
        }
        for p in pieces {
            // `skin` has the coat; others the colour of their name, if any.
            let word = match p.mesh.as_str() {
                "skin" => "coat",
                w if self.model.colours.iter().any(|c| c.name == w) => w,
                _ => "mane",
            };
            let colour = self.colour(l, word, &e)?;
            let rgb = (self.model.colours[colour].rgb * 255.0).round().to_array().map(|v| v as u8);
            let faces = p.faces.iter().map(|f| f.map(|c| (c, 0))).collect();
            let frame = place * body.joints[p.joint].frame * p.along;
            let skin = Skin::new(p.points, faces, vec![rgb], 0.0, 180.0);
            self.model.items.push(self.skin_item(l, first + p.joint, skin, frame, colour));
        }

        // The nose's tip and the eyes are parts too.
        let head = first + body.joint("head").unwrap_or(0);
        let frame = body.joints[head - first].frame;
        let turned = Affine3A::from_mat3(Mat3::from(frame.matrix3));
        let nose = self.add_part(
            l,
            "nose",
            String::new(),
            "",
            Some(head),
            place * Affine3A::from_translation(body.nose) * turned,
        )?;
        spots.push({
            let (m, tip) = (body.joints[head - first].marks, base.joints[head - first].end);
            place * Affine3A::from_translation(body.nose - m.transform_point3(tip)) * m
        });
        let made = first..self.model.parts.len();
        if let Some((p, r)) = body.eye {
            let r = r * eye;
            let local = frame.inverse().transform_point3(p);
            for (side, s) in [("r", 1.0), ("l", -1.0)] {
                let way = Quat::from_rotation_y(-look.to_radians());
                let f = Affine3A::from_rotation_translation(way, local);
                let f = if s < 0.0 { mirror() * f * mirror() } else { f };
                let flip = if s < 0.0 { mirror() } else { Affine3A::IDENTITY };
                let id = self.add_part(l, "eye", String::new(), side, Some(head), place * frame * f * flip)?;
                let h = Here {
                    part: id,
                    frame: self.model.parts[id].frame,
                    n: 1.0,
                    of: 1.0,
                    side: s,
                    own: vec![],
                };
                let mut e = with_here(&e, &h);
                e.insert("r".into(), Val::Num(r));
                self.pieces += 1;
                self.within.push(self.pieces);
                let done = self.text(
                    l,
                    "ball at=-r*0.35,0,0 r=r color=eye\n\
                     paint ball at=r*0.75,0,0 size=r*1.1,pupil_tall*r,pupil_wide*r color=pupil\n\
                     paint ball at=r*0.68,r*0.42,r*0.25 size=r*0.36 color=shine",
                    &mut e,
                    h,
                );
                self.within.pop();
                done?;
            }
        }

        // Marks: places as on the base.
        for d in &kind {
            let mut to: Vec<Here> = Vec::new();
            let mut coat = false;
            for n in d.body.iter().skip_while(|n| !on(n)) {
                match n {
                    Node::Line(m) if m.words[0] == "marks" => coat = true,
                    Node::Line(m) if m.words[0] == "on" => {
                        to.clear();
                        for w in &m.words[1..] {
                            let before = to.len();
                            for i in made.clone().filter(|i| matches(&self.model.parts[*i], w)) {
                                let side = match self.model.parts[i].side {
                                    "l" => -1.0,
                                    "r" => 1.0,
                                    _ => 0.0,
                                };
                                // The nose has no skin of its own.
                                let part = if i == nose { head } else { i };
                                to.push(Here {
                                    part,
                                    frame: spots[i - first],
                                    n: 1.0,
                                    of: 1.0,
                                    side,
                                    own: vec![],
                                });
                            }
                            if to.len() == before {
                                let all: Vec<&str> = self.model.parts[made.clone()].iter().map(|p| p.name.as_str()).collect();
                                return fault(m, format!("this animal has no joint '{w}'"), format!("it has: {}", all.join(" ")));
                            }
                        }
                    }
                    _ if coat && !marks => {}
                    n => {
                        for h in to.clone() {
                            let scope = Scope {
                                prefix: String::new(),
                                base: Some(h.part),
                                frame: h.frame,
                                since: first,
                            };
                            let mut e = with_here(&e, &h);
                            self.run(std::slice::from_ref(n), &mut e, &scope, &mut vec![h])?;
                        }
                    }
                }
            }
        }
        if let Some(c) = collar {
            self.colour(l, &c, env)?;
            let (w, d, mid) = body.neck;
            let k = body.joint("neck2").or(body.joint("neck")).unwrap_or(0);
            let j = &body.joints[k];
            let way = (j.end - Vec3::from(j.frame.translation)).normalize_or(Vec3::X);
            let f = place * Affine3A::from_rotation_translation(Quat::from_rotation_arc(Vec3::Y, way), mid);
            let id = self.add_part(l, "collar", String::new(), "", Some(first + k), f)?;
            let h = Here {
                part: id,
                frame: f,
                n: 1.0,
                of: 1.0,
                side: 0.0,
                own: vec![],
            };
            let t = format!("ring r={},{} thick={},{} color={c}", d * 1.0, w * 1.0, w * 0.16, w * 0.34);
            self.text(l, &t, &mut with_here(&e, &h), h)?;
        }
        here.clear();
        Ok(())
    }

    fn skin_item(&self, l: &Line, part: usize, skin: Skin, frame: Affine3A, colour: usize) -> Item {
        let mut item = Item {
            only: None,
            part,
            op: Op::Add,
            shape: Shape::Skin(Arc::new(skin)),
            word: "skin",
            frame,
            back: frame,
            stretch: 1.0,
            blend: 0.0,
            hollow: 0.0,
            depth: 0.0,
            camo: None,
            colour,
            lay: Lay::No,
            within: self.within.clone(),
            line: l.n,
        };
        item.place(frame);
        item
    }

    /// Carries out a few lines of our own on one part.
    fn text(&mut self, l: &Line, text: &str, env: &mut Env, h: Here) -> Res<()> {
        let scope = Scope {
            prefix: String::new(),
            base: Some(h.part),
            frame: h.frame,
            since: 0,
        };
        for mut t in lines(text, true) {
            t.n = l.n;
            self.line(&t, env, &scope, &mut vec![h.clone()])?;
        }
        Ok(())
    }
}
