//! `cubiq review <project> [name]`: open a review page (made by an agent
//! with review_open) in the browser and take the answers, without an
//! agent running.

use std::path::PathBuf;

#[derive(clap::Args, Debug, Clone)]
pub struct ReviewArgs {
    /// The project folder.
    pub project: PathBuf,
    /// The review (default: the newest one).
    pub name: Option<String>,
    /// Which round (default: the latest).
    #[arg(long)]
    pub round: Option<u32>,
    /// Also print an address for a phone on the same Wi-Fi.
    #[arg(long)]
    pub phone: bool,
    /// Print the address only; do not open a browser.
    #[arg(long)]
    pub no_open: bool,
}

pub fn run(a: &ReviewArgs) -> i32 {
    let fail = |e: String| {
        eprintln!("cubiq review: {e}");
        2
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => return fail(e.to_string()),
    };
    match rt.block_on(voxel_mcp::serve_review(&a.project, a.name.as_deref(), a.round, a.phone)) {
        Ok(p) => {
            println!("{} (round {}): {} of {} rated", p.name, p.round, p.rated, p.items);
            println!("  {}", p.url);
            if let Some(u) = &p.phone_url {
                println!("  phone on the same Wi-Fi: {u}");
            }
            if !a.no_open
                && let Err(e) = voxel_mcp::open_browser(&p.url)
            {
                eprintln!("could not open a browser ({e}); open the address yourself");
            }
            println!("Answers save as you go. Press Ctrl-C when you are finished.");
            loop {
                std::thread::park();
            }
        }
        Err(e) => fail(e),
    }
}
