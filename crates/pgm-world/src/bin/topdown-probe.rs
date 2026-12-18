//! Renders a world's top-down view to a PNG, and optionally tests pruning.
//!
//! `topdown-probe <world> <out.png> [--prune-to <dir>]`

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn write_png(path: &PathBuf, w: u32, h: u32, rgb: &[u8]) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for row in rgb.chunks(w as usize * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw)?;
    let idat = z.finish()?;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"\x89PNG\r\n\x1a\n")?;
    let mut chunk = |kind: &[u8], data: &[u8]| -> std::io::Result<()> {
        f.write_all(&(data.len() as u32).to_be_bytes())?;
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        f.write_all(&body)?;
        f.write_all(&crc32(&body).to_be_bytes())
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr)?;
    chunk(b"IDAT", &idat)?;
    chunk(b"IEND", &[])
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let world = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    let t = Instant::now();
    let td = pgm_world::topdown::render_top_down(&world)?;
    println!(
        "{}: {} chunks, {}x{} blocks, y {}..{}, {} block kinds, {} failures, {:?}",
        world.display(),
        td.chunks.len(),
        td.width,
        td.depth,
        td.min_y,
        td.max_y,
        td.names.len(),
        td.failures.len(),
        t.elapsed()
    );
    let mut rgb = vec![0u8; td.width * td.depth * 3];
    for (i, c) in td.columns.iter().enumerate() {
        let px = if c.is_empty() { [12, 13, 16] } else { td.colors[c.block as usize] };
        rgb[i * 3..i * 3 + 3].copy_from_slice(&px);
    }
    write_png(&out, td.width as u32, td.depth as u32, &rgb)?;
    if let Some(i) = args.iter().position(|a| a == "--prune-to") {
        // Keep only chunks that have any blocks.
        let dest = PathBuf::from(&args[i + 1]);
        let report = pgm_world::topdown::prune_copy(&world, &dest, |cx, cz| td.chunks.get(&(cx, cz)).is_some_and(|c| c.non_air > 0))?;
        let again = pgm_world::topdown::render_top_down(&dest)?;
        println!("pruned copy: {report:?}; re-read {} chunks, {} failures", again.chunks.len(), again.failures.len());
    }
    Ok(())
}
