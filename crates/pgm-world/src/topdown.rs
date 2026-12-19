//! A top-down view of a world: the highest block in every column, plus
//! which chunks exist. This drives the 2D map view, the height view and
//! chunk pruning until the 3D renderer exists.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result, bail};
use fastanvil::{Chunk as _, JavaChunk, Region};

use crate::colors::{block_color, is_see_through};
use crate::{ChunkFormat, Dimension, find_region_dir, legacy, parse_region_name};

/// The top of one column. `y == EMPTY` means the column has no blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub y: i16,
    /// Index into [`TopDown::names`].
    pub block: u16,
}

impl Column {
    pub const EMPTY_Y: i16 = i16::MIN;
    pub const EMPTY: Column = Column { y: Self::EMPTY_Y, block: 0 };
    pub fn is_empty(self) -> bool {
        self.y == Self::EMPTY_Y
    }
}

/// One stored chunk.
#[derive(Debug, Clone, Copy)]
pub struct ChunkInfo {
    pub format: ChunkFormat,
    /// Blocks that are not air.
    pub non_air: u32,
}

/// The highest block of every column of every stored chunk.
#[derive(Debug, Default)]
pub struct TopDown {
    pub dimension: Dimension,
    /// Block coordinates of the north-west corner of the grid.
    pub min_x: i32,
    pub min_z: i32,
    /// Grid size in blocks (a multiple of 16).
    pub width: usize,
    pub depth: usize,
    /// `width * depth` columns, row by row (z major).
    pub columns: Vec<Column>,
    pub names: Vec<String>,
    pub colors: Vec<[u8; 3]>,
    pub chunks: BTreeMap<(i32, i32), ChunkInfo>,
    /// Lowest and highest top block, for the height view.
    pub min_y: i16,
    pub max_y: i16,
    pub failures: Vec<(i32, i32, String)>,
}

impl TopDown {
    /// The column at block coordinates, if it is inside a stored chunk.
    pub fn column(&self, x: i32, z: i32) -> Option<Column> {
        let (dx, dz) = (x - self.min_x, z - self.min_z);
        if dx < 0 || dz < 0 || dx as usize >= self.width || dz as usize >= self.depth {
            return None;
        }
        Some(self.columns[dz as usize * self.width + dx as usize]).filter(|c| !c.is_empty())
    }

    pub fn block_name(&self, c: Column) -> &str {
        &self.names[c.block as usize]
    }

    /// Chunk bounds as (min_cx, min_cz, max_cx, max_cz), inclusive.
    pub fn chunk_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let mut it = self.chunks.keys();
        let &(x0, z0) = it.next()?;
        Some(self.chunks.keys().fold((x0, z0, x0, z0), |(a, b, c, d), &(x, z)| (a.min(x), b.min(z), c.max(x), d.max(z))))
    }
}

struct Builder {
    names: Vec<String>,
    lookup: HashMap<String, u16>,
    chunks: HashMap<(i32, i32), (ChunkInfo, Box<[Column; 256]>)>,
}

impl Builder {
    fn intern(&mut self, name: &str) -> u16 {
        if let Some(&i) = self.lookup.get(name) {
            return i;
        }
        let i = self.names.len() as u16;
        self.names.push(name.to_string());
        self.lookup.insert(name.to_string(), i);
        i
    }
}

/// Reads every chunk of the world's region folder and keeps the top of each column.
pub fn render_top_down(world: &Path) -> Result<TopDown> {
    let Some((dimension, dir)) = find_region_dir(world) else {
        bail!("{} has no region, DIM-1/region or DIM1/region folder", world.display());
    };
    let mut b = Builder { names: Vec::new(), lookup: HashMap::new(), chunks: HashMap::new() };
    let mut failures = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| parse_region_name(p).is_some()).collect();
    files.sort();

    for path in &files {
        let (rx, rz) = parse_region_name(path).expect("filtered above");
        let mut region = Region::from_stream(File::open(path)?).with_context(|| format!("reading {}", path.display()))?;
        for chunk in region.iter() {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    failures.push((rx * 32, rz * 32, e.to_string()));
                    continue;
                }
            };
            let (cx, cz) = (rx * 32 + chunk.x as i32, rz * 32 + chunk.z as i32);
            let mut cols = Box::new([Column::EMPTY; 256]);
            let mut non_air = 0u32;
            let format;
            if let Some(legacy) = legacy::LegacyChunk::from_bytes(&chunk.data) {
                let lc = match legacy {
                    Ok(lc) => lc,
                    Err(e) => {
                        failures.push((cx, cz, e));
                        continue;
                    }
                };
                format = ChunkFormat::Pre13;
                let mut sections: Vec<_> = lc.sections.iter().collect();
                sections.sort_by_key(|s| std::cmp::Reverse(s.y));
                for z in 0..16 {
                    for x in 0..16 {
                        'column: for s in &sections {
                            for y in (0..16).rev() {
                                let block = s.block(x, y, z);
                                if !block.is_air() && block.id != 166 {
                                    let key = block.display_key();
                                    let id = b.intern(&key);
                                    cols[z * 16 + x] = Column { y: s.y as i16 * 16 + y as i16, block: id };
                                    break 'column;
                                }
                            }
                        }
                    }
                }
                lc.for_each_block(|_, _, _, _| non_air += 1);
            } else {
                let parsed = match JavaChunk::from_bytes(&chunk.data) {
                    Ok(p) => p,
                    Err(e) => {
                        failures.push((cx, cz, e.to_string()));
                        continue;
                    }
                };
                format = match &parsed {
                    JavaChunk::Post18(_) => ChunkFormat::Current,
                    JavaChunk::Pre18(_) => ChunkFormat::Pre18,
                    JavaChunk::Pre13(_) => ChunkFormat::Pre13,
                };
                let range = parsed.y_range();
                for z in 0..16 {
                    for x in 0..16 {
                        for y in range.clone().rev() {
                            let Some(block) = parsed.block(x, y, z) else { continue };
                            let name = block.name();
                            if is_see_through(name) {
                                continue;
                            }
                            let id = b.intern(name.strip_prefix("minecraft:").unwrap_or(name));
                            cols[z * 16 + x] = Column { y: y as i16, block: id };
                            break;
                        }
                        for y in range.clone() {
                            if parsed.block(x, y, z).is_some_and(|b| !is_see_through(b.name())) {
                                non_air += 1;
                            }
                        }
                    }
                }
            }
            b.chunks.insert((cx, cz), (ChunkInfo { format, non_air }, cols));
        }
    }

    let mut td = TopDown { dimension, failures, ..Default::default() };
    if b.chunks.is_empty() {
        td.names = b.names;
        return Ok(td);
    }
    let min_cx = b.chunks.keys().map(|k| k.0).min().unwrap();
    let max_cx = b.chunks.keys().map(|k| k.0).max().unwrap();
    let min_cz = b.chunks.keys().map(|k| k.1).min().unwrap();
    let max_cz = b.chunks.keys().map(|k| k.1).max().unwrap();
    td.min_x = min_cx * 16;
    td.min_z = min_cz * 16;
    td.width = ((max_cx - min_cx + 1) * 16) as usize;
    td.depth = ((max_cz - min_cz + 1) * 16) as usize;
    td.columns = vec![Column::EMPTY; td.width * td.depth];
    let (mut lo, mut hi) = (i16::MAX, i16::MIN);
    for (&(cx, cz), (info, cols)) in &b.chunks {
        td.chunks.insert((cx, cz), *info);
        let ox = ((cx - min_cx) * 16) as usize;
        let oz = ((cz - min_cz) * 16) as usize;
        for z in 0..16 {
            for x in 0..16 {
                let c = cols[z * 16 + x];
                if !c.is_empty() {
                    lo = lo.min(c.y);
                    hi = hi.max(c.y);
                }
                td.columns[(oz + z) * td.width + ox + x] = c;
            }
        }
    }
    td.min_y = if lo == i16::MAX { 0 } else { lo };
    td.max_y = if hi == i16::MIN { 0 } else { hi };
    td.colors = b.names.iter().map(|n| block_color(n)).collect();
    td.names = b.names;
    Ok(td)
}

/// What [`prune_copy`] did.
#[derive(Debug, Default, Clone, Copy)]
pub struct PruneReport {
    pub kept: usize,
    pub removed: usize,
    pub region_files: usize,
}

/// Copies `world` to `dest`, keeping only the chunks `keep` accepts.
///
/// Never touches the original. Region-format folders (`region`, `entities`,
/// `poi`) of the map's dimension are rewritten; everything else is copied as
/// is. `dest` must not exist yet.
pub fn prune_copy(world: &Path, dest: &Path, keep: impl Fn(i32, i32) -> bool) -> Result<PruneReport> {
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    let world = world.canonicalize()?;
    let Some((_, region_dir)) = find_region_dir(&world) else { bail!("no region folder in {}", world.display()) };
    let dim_root = region_dir.parent().unwrap().to_path_buf();
    let pruned_dirs: Vec<_> = ["region", "entities", "poi"].iter().map(|d| dim_root.join(d)).collect();
    let mut report = PruneReport::default();

    fn walk(src: &Path, dst: &Path, pruned: &[std::path::PathBuf], keep: &dyn Fn(i32, i32) -> bool, report: &mut PruneReport, count: bool) -> Result<()> {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            let target = dst.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                walk(&path, &target, pruned, keep, report, count)?;
            } else if entry.file_name() == "session.lock" {
                continue;
            } else if pruned.iter().any(|p| p == src) && parse_region_name(&path).is_some() {
                // Only the block region folder counts towards the report.
                let count_this = count && src.file_name().is_some_and(|n| n == "region");
                prune_region(&path, &target, keep, report, count_this)?;
            } else {
                std::fs::copy(&path, &target)?;
            }
        }
        Ok(())
    }

    walk(&world, dest, &pruned_dirs, &keep, &mut report, true)?;
    Ok(report)
}

/// Writes the map folder PGM loads: `level.dat`, the map's `region/` (and
/// `entities/` on 1.17+, which holds item frames, armour stands and
/// paintings) keeping only the chunks `keep` accepts, and `map.png` if the
/// world has one. Everything else in the world folder (player data, stats,
/// other dimensions…) is left out. `map.xml` is the caller's to write.
/// `dest` must not exist yet; the original is never touched.
pub fn pgm_copy(world: &Path, dest: &Path, keep: impl Fn(i32, i32) -> bool) -> Result<PruneReport> {
    if dest.exists() {
        bail!("{} already exists", dest.display());
    }
    let world = world.canonicalize()?;
    let Some((_, region_dir)) = find_region_dir(&world) else { bail!("no region folder in {}", world.display()) };
    if !world.join("level.dat").is_file() {
        bail!("no level.dat in {}", world.display());
    }
    std::fs::create_dir_all(dest)?;
    std::fs::copy(world.join("level.dat"), dest.join("level.dat"))?;
    if world.join("map.png").is_file() {
        std::fs::copy(world.join("map.png"), dest.join("map.png"))?;
    }
    // Custom map items (`data/map_3.dat`); the rest of `data/` isn't needed.
    if let Ok(entries) = std::fs::read_dir(world.join("data")) {
        for path in entries.flatten().map(|e| e.path()) {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("map_") && name.ends_with(".dat") {
                std::fs::create_dir_all(dest.join("data"))?;
                std::fs::copy(&path, dest.join("data").join(name))?;
            }
        }
    }
    // The map's dimension keeps its folder: a Nether map's region stays in `DIM-1/`.
    let dim_root = region_dir.parent().unwrap().to_path_buf();
    let rel = dim_root.strip_prefix(&world).unwrap_or(Path::new("")).to_path_buf();
    let mut report = PruneReport::default();
    for folder in ["region", "entities"] {
        let src = dim_root.join(folder);
        if !src.is_dir() {
            continue;
        }
        let dst = dest.join(&rel).join(folder);
        std::fs::create_dir_all(&dst)?;
        for entry in std::fs::read_dir(&src)? {
            let path = entry?.path();
            if parse_region_name(&path).is_some() {
                prune_region(&path, &dst.join(path.file_name().unwrap()), &keep, &mut report, folder == "region")?;
            }
        }
    }
    Ok(report)
}

fn prune_region(src: &Path, dst: &Path, keep: &dyn Fn(i32, i32) -> bool, report: &mut PruneReport, count: bool) -> Result<()> {
    let (rx, rz) = parse_region_name(src).expect("checked by caller");
    let mut region = Region::from_stream(File::open(src)?)?;
    let mut kept = Vec::new();
    for chunk in region.iter().flatten() {
        let (cx, cz) = (rx * 32 + chunk.x as i32, rz * 32 + chunk.z as i32);
        if keep(cx, cz) {
            kept.push(chunk);
        } else if count {
            report.removed += 1;
        }
    }
    if kept.is_empty() {
        return Ok(());
    }
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(dst)?;
    let mut out = Region::create(file)?;
    for chunk in &kept {
        out.write_chunk(chunk.x, chunk.z, &chunk.data)?;
    }
    if count {
        report.kept += kept.len();
        report.region_files += 1;
    }
    Ok(())
}

#[cfg(test)]
mod pgm_copy_tests {
    use super::*;

    #[test]
    fn writes_only_what_pgm_loads() {
        let base = std::env::temp_dir().join(format!("pgm-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let world = base.join("world");
        for d in ["region", "entities", "playerdata", "stats", "DIM-1/region"] {
            std::fs::create_dir_all(world.join(d)).unwrap();
        }
        std::fs::create_dir_all(world.join("data")).unwrap();
        for f in ["level.dat", "map.png", "playerdata/someone.dat", "stats/someone.json", "uid.dat", "session.lock", "data/map_3.dat", "data/raids.dat"] {
            std::fs::write(world.join(f), b"x").unwrap();
        }
        for folder in ["region", "entities"] {
            let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(world.join(folder).join("r.0.0.mca")).unwrap();
            let mut r = Region::create(file).unwrap();
            r.write_chunk(0, 0, b"kept").unwrap();
            r.write_chunk(1, 0, b"pruned").unwrap();
        }
        let dest = base.join("out");
        let report = pgm_copy(&world, &dest, |x, z| (x, z) == (0, 0)).unwrap();
        assert_eq!((report.kept, report.removed), (1, 1));
        let mut found: Vec<String> = Vec::new();
        fn list(dir: &Path, root: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    list(&p, root, out);
                } else {
                    out.push(p.strip_prefix(root).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        list(&dest, &dest, &mut found);
        found.sort();
        assert_eq!(found, ["data/map_3.dat", "entities/r.0.0.mca", "level.dat", "map.png", "region/r.0.0.mca"]);
        let _ = std::fs::remove_dir_all(&base);
    }
}
