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
                // PROBE_FIND=glass,ladder prints where each first appears.
                if let Ok(find) = std::env::var("PROBE_FIND") {
                    for want in find.split(',') {
                        let ids: Vec<u16> = v.names.iter().enumerate().filter(|(_, n)| n.contains(want)).map(|(i, _)| i as u16).collect();
                        let mut hits = Vec::new();
                        'outer: for (&(cx, cz), chunk) in &v.chunks {
                            for (si, s) in chunk.sections.iter().enumerate() {
                                let Some(s) = s else { continue };
                                for (i, b) in s.iter().enumerate() {
                                    if ids.contains(b) {
                                        hits.push((cx * 16 + (i & 15) as i32, v.min_y + si as i32 * 16 + (i >> 8) as i32, cz * 16 + ((i >> 4) & 15) as i32, v.names[*b as usize].clone(), v.props[*b as usize].clone()));
                                        if hits.len() >= 3 {
                                            break 'outer;
                                        }
                                    }
                                }
                            }
                        }
                        println!("  {want}: {hits:?}");
                    }
                }
            }
            Err(e) => println!("{arg}: {e:#}"),
        }
    }
}
