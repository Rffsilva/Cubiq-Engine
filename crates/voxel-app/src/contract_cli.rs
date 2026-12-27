//! `cubiq contract`: what games rely on in this engine, and whether it
//! still holds what an older engine promised (see
//! `voxel_mcp::contract`). For people and agents who change the engine:
//! the check runs with the tests, and `scripts/release.sh` writes
//! `compat/contract.json` anew for each release.

use std::path::{Path, PathBuf};

use voxel_mcp::contract::{AllowedFile, Contract};

#[derive(clap::Args, Debug, Clone)]
pub struct ContractArgs {
    /// Compare with this contract (compat/contract.json) and list what
    /// games would lose. Exit code 1 when there is anything.
    #[arg(long)]
    pub against: Option<PathBuf>,
    /// Breaks that were decided on, with their reasons
    /// (compat/allowed.toml): they do not count.
    #[arg(long, requires = "against")]
    pub allowed: Option<PathBuf>,
    /// Write this engine's contract to a file. With --against, only when
    /// nothing is broken.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

pub fn run(a: &ContractArgs) -> i32 {
    match check(a) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("cubiq contract: {e}");
            2
        }
    }
}

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn check(a: &ContractArgs) -> Result<bool, String> {
    let now = Contract::now();
    if let Some(p) = &a.against {
        let old = Contract::parse(&read(p)?).map_err(|e| format!("{}: {e}", p.display()))?;
        let allowed = match &a.allowed {
            Some(p) => AllowedFile::parse(&read(p)?).map_err(|e| format!("{}: {e}", p.display()))?.allow,
            None => Vec::new(),
        };
        let all = old.broken_by(&now);
        for x in &allowed {
            if !all.contains(&x.change) {
                println!("not needed any more in the list of allowed breaks: {}", x.change);
            }
        }
        let broken: Vec<&String> = all.iter().filter(|b| !allowed.iter().any(|x| x.change == **b)).collect();
        if !broken.is_empty() {
            println!("Games made with Cubiq {} rely on things this engine changes:\n", old.engine);
            for b in &broken {
                println!("  {b}");
            }
            println!(
                "\nKeep the old way working next to the new one: read the old field or name and turn it into the new one, \
                 give a new field a default that behaves as before, or raise the file's format number and add a migration. \
                 If it has to break, add the line to compat/allowed.toml with the reason."
            );
            return Ok(false);
        }
        println!("Nothing that games made with Cubiq {} rely on is gone.", old.engine);
    }
    match &a.out {
        Some(p) => std::fs::write(p, now.text()).map_err(|e| format!("{}: {e}", p.display()))?,
        None if a.against.is_none() => print!("{}", now.text()),
        None => {}
    }
    Ok(true)
}
