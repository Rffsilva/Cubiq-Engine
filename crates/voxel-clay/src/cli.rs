//! The language from the command line: `clay`, and `cubiq clay`, which also
//! dresses people.

use crate::draw::{self, Picture, View, draw};
use crate::*;

pub const HELP: &str = "\
clay draw IN.clay OUT.png [yaw=0,35,200] [pitch=14] [size=640] [style=NAME] [look=PART] [fine=88] [voxel=0.015625]
clay look IN.clay|MODEL.glb [parts=true] [letters=true]    what it is, in words
clay typical THING                          what real ones measure, such as: typical office chair
clay real [WORDS]                           real things to start from: all, or those that fit the words
clay picture PICTURE                        a picture's colours, outline and style, in words
clay like IN.clay PICTURE OUT.png           how like a picture a model looks (ours left)
clay show MODEL.glb OUT.png                 a real model from four sides
clay match MODEL.glb OUT.clay OUT.png       copy it (ours left, original right)
clay compare IN.clay MODEL.glb OUT.png      ours above, original below, and 12 measures
clay glb IN.clay OUT.glb [pose=true] [cells=64 | voxel=0.0156]   for other programs; pose=true: as its pose lines say; cells: as voxels
clay smooth IN.clay OUT.glb [faces=N] [size=N] [still=true]   one bending skin (default: by the model's size) with joints and fine pictures; still=true: as its pose lines say, without joints
clay bake IN.clay OUT [size=2048] [faces=60000] [see=all@20,head@30]    fine detail as pictures; draws the views asked for
clay web IN.clay|MODEL.glb OUT.json [faces=30000] [fine=88]";

fn setting<T: std::str::FromStr>(args: &[String], key: &str, plain: T) -> T {
    args.iter()
        .find_map(|a| a.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
        .unwrap_or(plain)
}

/// Makes a model of a text, in a style of its own if one is named.
pub type Reader = fn(&str, Option<&str>) -> Result<Model, String>;

/// Only what the text says; hair and clothes are the engine's to make.
pub fn plain(text: &str, style: Option<&str>) -> Result<Model, String> {
    let style = match style {
        None => None,
        Some(s) => Some(crate::style(s).ok_or(format!("no style {s}"))?),
    };
    parse_with(text, style).map_err(|e| e.to_string())
}

fn load(path: &str, args: &[String], read: Reader) -> Result<Model, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let s = setting(args, "style", String::new());
    read(&text, Some(s.as_str()).filter(|s| !s.is_empty())).map_err(|e| format!("{path}: {e}"))
}

/// `look=head`: the box of one part and all that hangs on it.
fn near(m: &Model, me: &Mesh, args: &[String]) -> Result<Option<(glam::Vec3, glam::Vec3)>, String> {
    let name = setting(args, "look", String::new());
    if name.is_empty() {
        return Ok(None);
    }
    let mut on = vec![false; m.parts.len()];
    for i in 0..on.len() {
        let p = &m.parts[i];
        on[i] = p.name == name || p.stem == name || p.parent.is_some_and(|p| on[p]);
    }
    let b = me
        .faces
        .iter()
        .zip(&me.part)
        .filter(|(_, p)| on.get(**p as usize).copied().unwrap_or(false))
        .flat_map(|(f, _)| f);
    let b = b.fold((glam::Vec3::MAX, glam::Vec3::MIN), |(a, b), i| {
        (a.min(me.at[*i as usize]), b.max(me.at[*i as usize]))
    });
    if b.0.x > b.1.x {
        Err(format!("no part '{name}'"))
    } else {
        Ok(Some(b))
    }
}

/// Runs one command; `args` without the program's name.
pub fn run(args: &[String], read: Reader) -> Result<(), String> {
    match args.first().map(|s| s.as_str()) {
        Some("draw") if args.len() >= 3 => {
            let t = std::time::Instant::now();
            let mut m = load(&args[1], args, read)?.posed();
            let fine = Fine {
                cells: setting(args, "fine", 88.0),
                ..Fine::default()
            };
            let cell = setting(args, "voxel", 0.0f32);
            let me = if cell > 0.0 {
                // As it would stand in a game that shows it in voxels.
                m.smooth = false;
                voxels::cubes(&m, cell, true)
            } else {
                mesh(&m, fine)
            };
            let t1 = t.elapsed();
            let yaws: Vec<f32> = setting(args, "yaw", "32".to_string())
                .split(',')
                .filter_map(|v| v.parse().ok())
                .collect();
            let size = setting(args, "size", 640usize);
            let v = View {
                width: size,
                height: size,
                pitch: setting(args, "pitch", 14.0),
                frame: near(&m, &me, args)?,
                ..View::default()
            };
            let mut p = Picture::new(size * yaws.len(), size, [255; 3]);
            for (i, y) in yaws.iter().enumerate() {
                p.put(&draw(&me, &View { yaw: *y, ..v }, &m.style), i * size, 0);
            }
            std::fs::write(&args[2], p.png()).map_err(|e| e.to_string())?;
            println!(
                "{} parts, {} shapes, {} faces, build {:.2?}, total {:.2?}",
                m.parts.len(),
                m.items.len(),
                me.faces.len(),
                t1,
                t.elapsed()
            );
            Ok(())
        }
        Some("look") if args.len() >= 2 => {
            let (parts, letters) = (setting(args, "parts", true), setting(args, "letters", true));
            let r = if args[1].ends_with(".clay") {
                let m = load(&args[1], args, read)?.posed();
                let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
                report::report(&mesh(&m, Fine::default()), &names, Some(&m))
            } else {
                let o = original::load(args[1].as_ref())?;
                report::report(&o.mesh, &o.names, None)
            };
            println!("{}", r.text(parts, letters));
            Ok(())
        }
        Some("typical") if args.len() >= 2 => {
            let words = args[1..].join(" ");
            let k = typical::kind(&words).ok_or_else(|| typical::none(&words))?;
            println!("{}", k.text());
            Ok(())
        }
        Some("real") => {
            let words = args[1..].join(" ");
            println!("{}", crate::real_words((!words.is_empty()).then_some(words.as_str())));
            Ok(())
        }
        Some("picture") if args.len() >= 2 => {
            let p = picture::Seen::read(&std::fs::read(&args[1]).map_err(|e| e.to_string())?)?;
            println!("{}", picture::describe(&p));
            Ok(())
        }
        Some("like") if args.len() >= 4 => {
            let m = load(&args[1], args, read)?.posed();
            let me = mesh(&m, Fine::default());
            let p = picture::Seen::read(&std::fs::read(&args[2]).map_err(|e| e.to_string())?)?;
            let l = picture::like(&me, &m.style, &p, None);
            println!("{}", l.text);
            std::fs::write(&args[3], picture::beside(&me, &m.style, &p, &l, 480).png()).map_err(|e| e.to_string())
        }
        // Ours left, the original right, from the same places.
        Some("match") if args.len() >= 4 => {
            let t = std::time::Instant::now();
            let o = original::load(args[1].as_ref())?;
            let name = std::path::Path::new(&args[1])
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let opt = matcher::Options {
                faces: setting(args, "faces", 6000),
                off: setting(args, "off", 0.0025),
                shapes: setting(args, "shapes", true),
            };
            let c = matcher::copy(&o, &name, opt);
            std::fs::write(&args[2], &c.text).map_err(|e| e.to_string())?;
            let m = parse(&c.text).map_err(|e| e.to_string())?;
            let ours = mesh(&m, Fine::default());
            let t1 = t.elapsed();
            let (a, b) = (compare::Ready::new(ours), compare::Ready::new(o.mesh));
            let l = compare::compare(&a, &b);
            println!(
                "{name}: {:.1} (form {:.1}, colour {:.1}); {} pieces, {} as shapes ({:.0}% of the surface), {} exact faces of {}, {} KB, {t1:.2?}+{:.2?}",
                l.score,
                l.form,
                l.colour,
                c.pieces,
                c.shapes,
                c.share * 100.0,
                c.faces,
                o.faces,
                c.text.len() / 1000,
                t.elapsed() - t1
            );
            for x in &l.measures {
                println!("  {:11} {:5.1}  {}", x.name, x.score, x.measured);
            }
            let size = setting(args, "size", 560usize);
            let v = View {
                width: size,
                height: size,
                yaw: setting(args, "yaw", 32.0),
                frame: Some(b.mesh.bounds()),
                ..View::default()
            };
            let mut p = Picture::new(size * 2, size, [255; 3]);
            p.put(&draw(&a.mesh, &v, &m.style), 0, 0);
            p.put(&draw(&b.mesh, &v, &m.style), size, 0);
            std::fs::write(&args[3], p.png()).map_err(|e| e.to_string())
        }
        // A written model beside a real one.
        Some("compare") if args.len() >= 4 => {
            let m = load(&args[1], args, read)?.posed();
            let o = original::load(args[2].as_ref())?;
            let mut ours = mesh(&m, Fine::default());
            // As big as the original, standing where it stands.
            let ((a, b), (c, d)) = (ours.bounds(), o.mesh.bounds());
            if setting(args, "fit", true) {
                let k = (d - c).y / (b - a).y;
                for p in &mut ours.at {
                    let q = (*p - glam::Vec3::new((a.x + b.x) * 0.5, a.y, (a.z + b.z) * 0.5)) * k;
                    *p = q + glam::Vec3::new((c.x + d.x) * 0.5, c.y, (c.z + d.z) * 0.5);
                }
            }
            let (a, b) = (compare::Ready::new(ours), compare::Ready::new(o.mesh));
            let l = compare::compare(&a, &b);
            println!("{}: {:.1} (form {:.1}, colour {:.1})", m.name, l.score, l.form, l.colour);
            for x in &l.measures {
                println!("  {:11} {:5.1}  {}", x.name, x.score, x.measured);
            }
            let size = setting(args, "size", 420usize);
            let yaws: Vec<f32> = setting(args, "yaw", "0,35,90,200".to_string())
                .split(',')
                .filter_map(|v| v.parse().ok())
                .collect();
            let mut p = Picture::new(size * yaws.len(), size * 2, [255; 3]);
            for (i, y) in yaws.iter().enumerate() {
                let v = View {
                    width: size,
                    height: size,
                    yaw: *y,
                    frame: Some(b.mesh.bounds()),
                    ..View::default()
                };
                p.put(&draw(&a.mesh, &v, &m.style), i * size, 0);
                p.put(&draw(&b.mesh, &v, &Style::default()), i * size, size);
            }
            std::fs::write(&args[3], p.png()).map_err(|e| e.to_string())
        }
        // A real model alone, to look at.
        Some("show") if args.len() >= 3 => {
            let o = original::load(args[1].as_ref())?;
            let (a, b) = o.mesh.bounds();
            println!(
                "size {:.3} deep, {:.3} tall, {:.3} wide; lowest {:.3}; {} faces; pieces: {}",
                (b - a).x,
                (b - a).y,
                (b - a).z,
                a.y,
                o.faces,
                o.names.join(" ")
            );
            let size = setting(args, "size", 560usize);
            let v = View {
                width: size,
                height: size,
                ..View::default()
            };
            std::fs::write(
                &args[2],
                draw::sheet(&o.mesh, &[0.0, 35.0, 90.0, 200.0], &v, &Style::default()).png(),
            )
            .map_err(|e| e.to_string())
        }
        Some("glb") if args.len() >= 3 => {
            let mut m = load(&args[1], args, read)?;
            let still = m.clone();
            m = m.posed();
            let moved = m.items.iter().zip(&still.items).any(|(a, b)| a.frame != b.frame);
            if !setting(args, "pose", false) {
                if moved {
                    eprintln!("note: it stands at rest here; pose=true keeps the pose its text gives");
                }
                m = still;
            }
            // `cells=64`: voxels, so many along its longest side.
            let cells = setting(args, "cells", 0.0f32);
            let mut cell = setting(args, "voxel", 0.0f32);
            if cells > 0.0 {
                // Only its size counts here, not what is on it.
                let mut bare = m.clone();
                bare.weather.clear();
                bare.items
                    .retain(|i| i.lay == crate::model::Lay::No && i.op != crate::model::Op::Paint);
                let few = Fine {
                    cells: 48.0,
                    ..Fine::default()
                };
                let (lo, hi) = mesh(&bare, few).bounds();
                cell = (hi - lo).max_element() / cells;
            }
            let me = if cell > 0.0 {
                voxels::cubes(&m, cell, true)
            } else {
                mesh(&m, Fine::default())
            };
            std::fs::write(&args[2], glb::glb(&me, &m)).map_err(|e| e.to_string())
        }
        // One jointed skin with fine pictures, the body too.
        Some("smooth") if args.len() >= 3 => {
            let t = std::time::Instant::now();
            let m = load(&args[1], args, read)?;
            // `still=true`: in its pose, without joints and coarser copies.
            let still = setting(args, "still", false);
            let m = if still { m.posed() } else { m };
            let care = smooth::Care::fit(&m);
            let care = smooth::Care {
                faces: setting(args, "faces", if still { (care.faces * 3).min(100_000) } else { care.faces }),
                dots: setting(args, "size", if still { care.dots.max(2048) } else { care.dots }),
                copies: if still { 1 } else { care.copies },
            };
            let s = smooth::smooth(&m, care)?;
            let bytes = if still {
                smooth::still(&m, &s)
            } else {
                smooth::glb(&m, &s, true, None)
            };
            println!(
                "{} joints, {} corners, {} pieces, {} KB, {:.1?}",
                s.joints.len(),
                s.corners.len(),
                s.pieces.len(),
                bytes.len() / 1000,
                t.elapsed()
            );
            std::fs::write(&args[2], bytes).map_err(|e| e.to_string())
        }
        // For a page: fewer faces, as JSON with base64 inside.
        Some("web") if args.len() >= 3 => {
            let (m, st) = if args[1].ends_with(".clay") {
                let m = load(&args[1], args, read)?.posed();
                let fine = Fine {
                    cells: setting(args, "fine", 88.0),
                    ..Fine::default()
                };
                (mesh(&m, fine), m.style.clone())
            } else {
                (original::load(args[1].as_ref())?.mesh, Style::default())
            };
            let j = web::pack(&m, setting(args, "faces", 30_000));
            let _ = st;
            println!("{} faces, {} KB", j.1, j.0.len() / 1000);
            std::fs::write(&args[2], j.0).map_err(|e| e.to_string())
        }
        Some("bake") if args.len() >= 3 => {
            let t = std::time::Instant::now();
            let m = load(&args[1], args, read)?.posed();
            let fine = Fine {
                cells: setting(args, "fine", 88.0),
                ..Fine::default()
            };
            let b = bake::bake(&m, fine, setting(args, "faces", 60_000), setting(args, "size", 2048));
            println!("{} faces, {:.2} mm a dot, {:.1?}", b.mesh.faces.len(), b.dot * 1000.0, t.elapsed());
            let out = &args[2];
            let save = |what: &str, rgb: &[u8]| {
                let p = Picture {
                    width: b.size,
                    height: b.size,
                    rgb: rgb.to_vec(),
                };
                std::fs::write(format!("{out}.{what}.png"), p.png()).map_err(|e| e.to_string())
            };
            save("colour", &b.colour)?;
            save("normal", &b.normal)?;
            save("shine", &b.shine)?;
            std::fs::write(format!("{out}.json"), web::pack_baked(&b)).map_err(|e| e.to_string())?;
            let see = setting(args, "see", String::new());
            let see: Vec<&str> = see.split(',').filter(|s| !s.is_empty()).collect();
            let size = setting(args, "view", 900usize);
            let mut all = Picture::new(size * see.len(), size, [255; 3]);
            for (i, s) in see.iter().enumerate() {
                let (what, yaw) = s.split_once('@').unwrap_or((s, "25"));
                let look = if what == "all" { vec![] } else { vec![format!("look={what}")] };
                let v = View {
                    width: size,
                    height: size,
                    pitch: setting(args, "pitch", 6.0),
                    yaw: yaw.parse().unwrap_or(25.0),
                    frame: near(&m, &b.mesh, &look)?,
                    ..View::default()
                };
                all.put(&draw::draw_baked(&b, &v, &m.style), i * size, 0);
            }
            if !see.is_empty() {
                std::fs::write(format!("{out}.png"), all.png()).map_err(|e| e.to_string())?;
            }
            println!("in all {:.1?}", t.elapsed());
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}
