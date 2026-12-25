//! What is wrong with screens, a line for each file: glass_check FILE.glass...
//! The name, how many things are bad, how many are weak, then the notes.

use std::sync::Arc;
use voxel_glass::{Fonts, builtin_look, check, parse};

fn main() {
    let fonts = Arc::new(Fonts::new(vec![], vec![]));
    for f in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        match parse(&text, &builtin_look) {
            Err(e) => println!("{f}\t-\t-\t{e}"),
            Ok(g) => {
                let notes = check(&g, &fonts, &g.preview);
                let bad = notes.iter().filter(|n| n.level == "bad").count();
                let what: Vec<String> = notes.iter().map(|n| format!("{} {}: {}", n.level, n.line, n.what)).collect();
                println!("{f}\t{bad}\t{}\t{}", notes.len() - bad, what.join(" | "));
            }
        }
    }
}
