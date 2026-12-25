//! Effects from words, on the command line:
//! `cargo run -p voxel-flare --example flare_words -- "a small blue campfire"`.
//! With `--list FILE OUT_DIR` every line of a file becomes an effect.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [list, file, out] = &args[..]
        && list == "--list"
    {
        let text = std::fs::read_to_string(file).expect("the list");
        std::fs::create_dir_all(out).expect("the folder");
        for (i, l) in text.lines().enumerate() {
            match voxel_flare::design(l, None, &[]) {
                Ok(d) => std::fs::write(format!("{out}/w{i:04}.flare"), &d.source).expect("written"),
                Err(e) => eprintln!("{i} {l}: {e}"),
            }
        }
        return;
    }
    for l in &args {
        match voxel_flare::design(l, None, &[]) {
            Ok(d) => println!(
                "{}{}\nignored: {:?}\nothers: {:?}\n",
                d.source,
                d.understood.join("\n"),
                d.ignored,
                d.others
            ),
            Err(e) => println!("{l}: {e}\n"),
        }
    }
}
