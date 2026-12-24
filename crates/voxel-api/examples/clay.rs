//! `cubiq clay` without building the whole engine:
//! `cargo run --release -p voxel-api --example clay -- draw IN.clay OUT.png`

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = voxel_api::session::clay::command(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
