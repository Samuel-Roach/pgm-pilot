//! Loads every block of each world given and prints what the 3D view would get.
//!
//! `cargo run --release -p pgm-world --bin voxel-probe -- <world>...`

use std::time::Instant;

use pgm_world::voxels::{RenderKind, load_voxels};

fn main() {
    for arg in std::env::args().skip(1) {
        let t = Instant::now();
        match load_voxels(std::path::Path::new(&arg)) {
            Ok(v) => {
                let sections: usize = v.chunks.values().map(|c| c.sections.iter().filter(|s| s.is_some()).count()).sum();
                let mut kinds = [0usize; 5];
                for &k in &v.kinds {
                    kinds[k as usize] += 1;
                }
                println!(
                    "{arg}: {} chunks, {sections} sections, y {}..{}, used {:?}, {} block types, {} failures, {:?}",
                    v.chunks.len(),
                    v.min_y,
                    v.max_y(),
                    v.used_y_range(),
                    v.names.len(),
                    v.failures.len(),
                    t.elapsed()
                );
                println!("  kinds invisible/thin/opaque/see-through/liquid: {kinds:?}");
                let thin: Vec<_> = v.names.iter().filter(|n| pgm_world::voxels::render_kind(n) == RenderKind::Thin).take(30).collect();
                println!("  thin: {thin:?}");
            }
            Err(e) => println!("{arg}: {e:#}"),
        }
    }
}
