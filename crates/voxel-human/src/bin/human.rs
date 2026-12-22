//! `human make WORDS.. OUT.glb [still] [parts=skin,eye]` and `human changes`.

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
        _ => Err("human make WORDS.. OUT.glb [still] [parts=skin,eye]\nhuman changes".into()),
    }
}
