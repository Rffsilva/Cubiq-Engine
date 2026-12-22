//! `human make WORDS.. OUT.glb [still] [parts=skin,eye]` `human check WORDS..` and `human changes`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("changes") => {
            for (name, k) in voxel_human::changes() {
                println!("{}: {name}{}", k.group, if k.down.is_empty() { " (0 to 1)" } else { "" });
            }
            Ok(())
        }
        Some("make") => {
            let out = args.iter().find(|a| a.ends_with(".glb")).ok_or("which .glb file to write?")?;
            let still = args.iter().any(|a| a == "still");
            let parts = args.iter().find_map(|a| a.strip_prefix("parts=")).unwrap_or("");
            let parts: Vec<&str> = parts.split(',').filter(|p| !p.is_empty()).collect();
            let words: Vec<&str> = args[1..]
                .iter()
                .filter(|a| !a.ends_with(".glb") && *a != "still" && !a.starts_with("parts="))
                .map(String::as_str)
                .collect();
            let p = voxel_human::parse(&words.join(" "))?;
            let f = voxel_human::Figure::new(&p);
            std::fs::write(out, voxel_human::glb::glb(&f, still, &parts)).map_err(|e| e.to_string())
        }
        Some("check") => {
            let c = voxel_human::check(&voxel_human::Figure::new(&voxel_human::parse(&args[1..].join(" "))?));
            println!("{:.2} m, {:.1} heads", c.height, c.heads);
            for m in &c.measures {
                println!(
                    "  {:34} {:5.1} cm  {:.3}  ({} to {})",
                    m.name,
                    m.metres * 100.0,
                    m.share,
                    m.low,
                    m.high
                );
            }
            println!(
                "{}",
                if c.problems.is_empty() {
                    "built like a real person".into()
                } else {
                    c.problems.join("\n")
                }
            );
            Ok(())
        }
        _ => Err("human make WORDS.. OUT.glb [still] [parts=skin,eye]\nhuman check WORDS..\nhuman changes".into()),
    }
}
