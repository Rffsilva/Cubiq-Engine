//! Generation speed and brick statistics per scene and level.
//! `cargo run --release -p voxel-gen --example genstats`
use std::sync::Arc;
use std::time::Instant;
use voxel_core::coords::chunk_size;
use voxel_core::format::{ChunkData, MatKind};
use voxel_core::{ChunkCoord, WorldPos};
use voxel_gen::{EditList, Region, Scene, make_source};

fn main() {
    for scene in Scene::ALL {
        let src = make_source(scene, 1, Arc::new(EditList::default()));
        let spawn = WorldPos::from_metres(src.spawn_point());
        for level in [0i8, 3, 6] {
            let c = spawn.chunk_at_level(level).0;
            let t = Instant::now();
            let (mut mixed, mut bricks, mut sectors, mut bytes, mut voxels) = (0, 0, 0, 0, 0u64);
            let mut kinds = [0usize; 4];
            // Time spent on empty-space box hints (part of generate).
            let mut hint_s = 0.0;
            for dz in -1..=1 {
                for dy in -2..=2 {
                    for dx in -1..=1 {
                        let cc = ChunkCoord([c[0] + dx, c[1] + dy, c[2] + dz]);
                        if src.classify(level, cc) != Region::Mixed {
                            continue;
                        }
                        if let ChunkData::Mixed(mut p) = src.generate(level, cc) {
                            let th = Instant::now();
                            p.add_box_hints();
                            hint_s += th.elapsed().as_secs_f64();
                            mixed += 1;
                            bricks += p.brick_count();
                            sectors += p.sector_count();
                            bytes += p.bytes();
                            voxels += p.brick_count() as u64 * 512;
                            for &m in &p.brick_mats {
                                kinds[MatKind::from_bits(m) as usize] += 1;
                            }
                        }
                    }
                }
            }
            let s = t.elapsed().as_secs_f64();
            println!(
                "{:<8} L{} chunk {:>6.0} m: {:>2} mixed chunks, {:>6} sectors, {:>7} bricks, {:>6.1} MB, {:.2} s (box hints {:.3} s), {:.1} M stored voxels/s, mats single/2/4/16 {:?}, per column {:.2}",
                scene.name(),
                level,
                chunk_size(level),
                mixed,
                sectors,
                bricks,
                bytes as f64 / 1e6,
                s - hint_s,
                hint_s,
                voxels as f64 / (s - hint_s) / 1e6,
                kinds,
                bricks as f64 / (9.0 * 32.0 * 32.0)
            );
        }
    }
}
