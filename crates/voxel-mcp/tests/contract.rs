//! Nothing that games made with the last release rely on is gone
//! (`compat/contract.json`, `docs/compatibility.md`).

use std::path::Path;

use voxel_mcp::contract::{AllowedFile, Contract};

fn read(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat").join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn this_engine_keeps_what_games_rely_on() {
    let now = Contract::now();
    let old = Contract::parse(&read("contract.json")).unwrap();
    let allowed = AllowedFile::parse(&read("allowed.toml")).unwrap().allow;
    let broken: Vec<String> = old
        .broken_by(&now)
        .into_iter()
        .filter(|b| !allowed.iter().any(|a| a.change == *b))
        .collect();
    assert!(
        broken.is_empty(),
        "this change breaks games made with Cubiq {}:\n  {}\nKeep the old way working beside the new one; docs/compatibility.md says how.",
        old.engine,
        broken.join("\n  ")
    );
    assert_eq!(
        old.engine, now.engine,
        "the version changed without writing down what games may now rely on: scripts/release.sh does it, or run\n  \
         cargo run --release -p voxel-app -- contract --against compat/contract.json --allowed compat/allowed.toml --out compat/contract.json"
    );
}
