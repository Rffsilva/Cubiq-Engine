//! Generated chunks must stay bit-identical across generator optimisations.
//! Set `GOLDEN_PRINT=1` to print the table when regenerating the constants.
use std::sync::Arc;
use voxel_core::format::{ChunkData, SECTOR_WORDS, is_solid_ref, solid_material, solid_ref};
use voxel_core::{ChunkCoord, WorldPos};
use voxel_gen::{EditList, Scene, make_source};

fn fnv(h: &mut u64, words: &[u32]) {
    for &w in words {
        for b in w.to_le_bytes() {
            *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn scene_hash(scene: Scene, level: i8) -> u64 {
    let src = make_source(scene, 1, Arc::new(EditList::default()));
    let c = WorldPos::from_metres(src.spawn_point()).chunk_at_level(level).0;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for dz in -1..=1 {
        for dy in -2..=2 {
            for dx in -1..=1 {
                let cc = ChunkCoord([c[0] + dx, c[1] + dy, c[2] + dz]);
                match src.generate(level, cc) {
                    ChunkData::Empty => fnv(&mut h, &[0xe]),
                    ChunkData::Solid(m) => fnv(&mut h, &[0x5, m as u32]),
                    ChunkData::Mixed(p) => {
                        fnv(&mut h, &[0x3]);
                        fnv(&mut h, &p.chunk);
                        // Box hints of solid bricks (hints.rs) are extras, not content.
                        let mut sectors = p.sectors.clone();
                        for r in sectors.chunks_mut(SECTOR_WORDS).flat_map(|s| &mut s[16..]) {
                            if is_solid_ref(*r) {
                                *r = solid_ref(solid_material(*r));
                            }
                        }
                        fnv(&mut h, &sectors);
                        fnv(&mut h, &p.bricks);
                        fnv(&mut h, &p.brick_mats);
                        for b in &p.mat_blocks {
                            fnv(&mut h, &[b.len() as u32]);
                            fnv(&mut h, b);
                        }
                    }
                }
            }
        }
    }
    h
}

const GOLDEN: &[(&str, i8, u64)] = &[
    ("terrain", 0, 0x6b176af644677179),
    ("terrain", 2, 0x5c4b514961943d10),
    ("terrain", 3, 0xe59cba13f37dd442),
    ("terrain", 6, 0xa222af68b00dafe9),
    ("forest", 0, 0x14dc009162b98716),
    ("forest", 2, 0x859cb888ed12b83b),
    ("forest", 3, 0x17a78683a73c55ca),
    ("forest", 6, 0x068df7ea69cb9957),
    ("city", 0, 0x9c0d9abbf3abe511),
    ("city", 2, 0x7624a50136bd28fd),
    ("city", 3, 0x7e5e8e2382ed36c5),
    ("city", 6, 0x50cfcb4f764aae0e),
    ("lattice", 0, 0x033c18ce4d2e95a6),
    ("lattice", 2, 0xb3742092f8d32963),
    ("lattice", 3, 0x11580a1f7e53cd5f),
    ("lattice", 6, 0x9e6b622d33716f5b),
];

#[test]
fn payloads_are_bit_identical() {
    let print = std::env::var("GOLDEN_PRINT").is_ok();
    for scene in Scene::ALL {
        for level in [0i8, 2, 3, 6] {
            let h = scene_hash(scene, level);
            if print {
                println!("    (\"{}\", {}, {:#018x}),", scene.name(), level, h);
            } else {
                let want = GOLDEN.iter().find(|g| g.0 == scene.name() && g.1 == level).expect("golden entry").2;
                assert_eq!(h, want, "{} level {level}", scene.name());
            }
        }
    }
}
