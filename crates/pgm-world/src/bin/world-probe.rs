//! Prints what PGM Pilot can read from a world folder.
//!
//! Usage: world-probe <world-folder> [<world-folder> ...]

use std::path::Path;

use pgm_world::{ChunkFormat, read_level_dat, scan_regions};

fn main() -> anyhow::Result<()> {
    let worlds: Vec<String> = std::env::args().skip(1).collect();
    if worlds.is_empty() {
        eprintln!("usage: world-probe <world-folder> ...");
        std::process::exit(2);
    }
    for w in worlds {
        let world = Path::new(&w);
        println!("== {}", world.display());
        let level = read_level_dat(&world.join("level.dat"))?;
        println!(
            "level.dat: name={:?} version={} numeric_ids={} spawn={:?} generator={:?}",
            level.level_name,
            level.version.label(),
            level.version.uses_numeric_block_ids(),
            level.spawn,
            level.generator
        );
        let started = std::time::Instant::now();
        let scan = scan_regions(world)?;
        let elapsed = started.elapsed();
        let count = |f: ChunkFormat| scan.chunks.iter().filter(|c| c.format == f).count();
        let with_blocks = scan.chunks.iter().filter(|c| c.non_air > 0).count();
        println!(
            "regions ({:?}): {} files, {} chunks stored ({} with blocks), formats: pre13={} pre18={} current={}, failures={}, scanned in {:.0?}",
            scan.dimension,
            scan.region_files.len(),
            scan.chunks.len(),
            with_blocks,
            count(ChunkFormat::Pre13),
            count(ChunkFormat::Pre18),
            count(ChunkFormat::Current),
            scan.failures.len(),
            elapsed
        );
        for (cx, cz, why) in scan.failures.iter().take(5) {
            println!("  failed chunk {cx},{cz}: {why}");
        }
        let mut top: Vec<_> = scan.block_counts.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        let total: u64 = scan.block_counts.values().sum();
        println!("blocks: {total} non-air, {} kinds. Top 12:", top.len());
        for (name, n) in top.iter().take(12) {
            println!("  {n:>8}  {name}");
        }
        let unknown: Vec<_> = top.iter().filter(|(n, _)| n.contains("unknown")).collect();
        if !unknown.is_empty() {
            println!("unmapped block names: {:?}", unknown.iter().take(10).collect::<Vec<_>>());
        }
        println!();
    }
    Ok(())
}
