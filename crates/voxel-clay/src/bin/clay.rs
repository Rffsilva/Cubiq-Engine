//! `clay`: the language from the command line.

use std::process::ExitCode;

use voxel_clay::draw::{Picture, View, draw};
use voxel_clay::*;

const HELP: &str = "clay draw IN.clay OUT.png [yaw=32,212] [pitch=14] [size=640] [style=NAME] [fine=88]";

fn setting<T: std::str::FromStr>(args: &[String], key: &str, plain: T) -> T {
    args.iter()
        .find_map(|a| a.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
        .unwrap_or(plain)
}

fn load(path: &str, args: &[String]) -> Result<Model, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let s = setting(args, "style", String::new());
    let s = if s.is_empty() { None } else { Some(style(&s).ok_or(format!("no style {s}"))?) };
    parse_with(&text, s).map_err(|e| format!("{path}: {e}"))
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(|s| s.as_str()) {
        Some("draw") if args.len() >= 3 => {
            let t = std::time::Instant::now();
            let m = load(&args[1], args)?.posed();
            let fine = Fine { cells: setting(args, "fine", 88.0), ..Fine::default() };
            let me = mesh(&m, fine);
            let t1 = t.elapsed();
            let yaws: Vec<f32> = setting(args, "yaw", "32".to_string()).split(',').filter_map(|v| v.parse().ok()).collect();
            let size = setting(args, "size", 640usize);
            let v = View { width: size, height: size, pitch: setting(args, "pitch", 14.0), ..View::default() };
            let mut p = Picture::new(size * yaws.len(), size, [255; 3]);
            for (i, y) in yaws.iter().enumerate() {
                p.put(&draw(&me, &View { yaw: *y, ..v }, &m.style), i * size, 0);
            }
            std::fs::write(&args[2], p.png()).map_err(|e| e.to_string())?;
            println!("{} parts, {} shapes, {} faces, build {:.2?}, total {:.2?}", m.parts.len(), m.items.len(), me.faces.len(), t1, t.elapsed());
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
