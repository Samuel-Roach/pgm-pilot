//! Read-only access to Minecraft Anvil worlds for PGM Pilot.
//!
//! Covers 1.8 worlds (numeric block ids, no `DataVersion`) through current
//! versions. Pre-1.13 chunks are decoded by our own [`legacy`] module;
//! `fastanvil` reads the region files and decodes 1.13+ chunks.

pub mod colors;
pub mod legacy;
pub mod topdown;
pub mod voxels;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use fastanvil::{Chunk, JavaChunk, Region};
use serde::Deserialize;

/// The Minecraft version a world was saved with, from `level.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McVersion {
    /// No `DataVersion` in `level.dat`: saved by 1.8 or earlier.
    Legacy,
    /// Saved by 1.9 or later.
    Known { data_version: i32, name: Option<String> },
}

impl McVersion {
    /// Worlds before 1.13 store numeric block ids (the "flattening" came in 1.13, data version 1519).
    pub fn uses_numeric_block_ids(&self) -> bool {
        match self {
            McVersion::Legacy => true,
            McVersion::Known { data_version, .. } => *data_version < 1519,
        }
    }

    pub fn label(&self) -> String {
        match self {
            McVersion::Legacy => "1.8 or earlier".into(),
            McVersion::Known { name: Some(n), .. } => n.clone(),
            McVersion::Known { data_version, .. } => format!("data version {data_version}"),
        }
    }
}

/// The parts of `level.dat` PGM Pilot cares about.
#[derive(Debug, Clone)]
pub struct LevelDat {
    pub level_name: Option<String>,
    pub version: McVersion,
    pub spawn: Option<(i32, i32, i32)>,
    pub generator: Option<String>,
}

#[derive(Deserialize)]
struct LevelRoot {
    #[serde(rename = "Data")]
    data: LevelData,
}

#[derive(Deserialize)]
struct LevelData {
    #[serde(rename = "LevelName")]
    level_name: Option<String>,
    #[serde(rename = "DataVersion")]
    data_version: Option<i32>,
    #[serde(rename = "Version")]
    version: Option<VersionTag>,
    #[serde(rename = "SpawnX")]
    spawn_x: Option<i32>,
    #[serde(rename = "SpawnY")]
    spawn_y: Option<i32>,
    #[serde(rename = "SpawnZ")]
    spawn_z: Option<i32>,
    #[serde(rename = "generatorName")]
    generator_name: Option<String>,
}

#[derive(Deserialize)]
struct VersionTag {
    #[serde(rename = "Name")]
    name: Option<String>,
}

/// Reads and decodes a gzip-compressed `level.dat`.
pub fn read_level_dat(path: &Path) -> Result<LevelDat> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(file)
        .read_to_end(&mut bytes)
        .with_context(|| format!("decompressing {}", path.display()))?;
    let root: LevelRoot = fastnbt::from_bytes(&bytes).context("parsing level.dat NBT")?;
    let d = root.data;
    let version = match d.data_version {
        None => McVersion::Legacy,
        Some(dv) => McVersion::Known { data_version: dv, name: d.version.and_then(|v| v.name) },
    };
    let spawn = match (d.spawn_x, d.spawn_y, d.spawn_z) {
        (Some(x), Some(y), Some(z)) => Some((x, y, z)),
        _ => None,
    };
    Ok(LevelDat { level_name: d.level_name, version, spawn, generator: d.generator_name })
}

/// How a chunk was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChunkFormat {
    /// Numeric block ids (1.12 and earlier, including 1.8).
    Pre13,
    /// Block palettes, 1.13 to 1.17.
    Pre18,
    /// 1.18 and later.
    Current,
}

/// One stored chunk.
#[derive(Debug, Clone)]
pub struct ChunkSummary {
    /// Chunk coordinates (block coordinate / 16).
    pub cx: i32,
    pub cz: i32,
    pub format: ChunkFormat,
    /// Blocks that are not air.
    pub non_air: u32,
}

/// Which dimension folder the blocks were read from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Dimension {
    #[default]
    Overworld,
    /// `DIM-1/region`
    Nether,
    /// `DIM1/region`
    End,
}

/// Finds the folder that holds the world's region files. PGM maps can be
/// overworld (`region/`), Nether (`DIM-1/region/`) or End (`DIM1/region/`).
pub fn find_region_dir(world: &Path) -> Option<(Dimension, PathBuf)> {
    [(Dimension::Overworld, "region"), (Dimension::Nether, "DIM-1/region"), (Dimension::End, "DIM1/region")]
        .into_iter()
        .map(|(d, rel)| (d, world.join(rel)))
        .find(|(_, p)| p.is_dir())
}

/// Everything found in a world's region folder.
#[derive(Debug, Default)]
pub struct RegionScan {
    pub dimension: Dimension,
    pub region_files: Vec<PathBuf>,
    pub chunks: Vec<ChunkSummary>,
    /// Block name to count, over every non-air block.
    pub block_counts: BTreeMap<String, u64>,
    /// Chunks that could not be decoded, with the reason.
    pub failures: Vec<(i32, i32, String)>,
}

fn parse_region_name(path: &Path) -> Option<(i32, i32)> {
    let name = path.file_name()?.to_str()?;
    let mut parts = name.strip_prefix("r.")?.strip_suffix(".mca")?.split('.');
    let rx = parts.next()?.parse().ok()?;
    let rz = parts.next()?.parse().ok()?;
    Some((rx, rz))
}

fn is_air(name: &str) -> bool {
    matches!(name, "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
}

/// Decodes every chunk in `<world>/region` and counts its blocks.
pub fn scan_regions(world: &Path) -> Result<RegionScan> {
    let Some((dimension, dir)) = find_region_dir(world) else {
        bail!("{} has no region, DIM-1/region or DIM1/region folder", world.display());
    };
    let mut scan = RegionScan { dimension, ..Default::default() };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| parse_region_name(p).is_some())
        .collect();
    files.sort();

    for path in &files {
        let (rx, rz) = parse_region_name(path).expect("filtered above");
        let file = File::open(path)?;
        let mut region = Region::from_stream(file)
            .with_context(|| format!("reading region header of {}", path.display()))?;
        for chunk in region.iter() {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    scan.failures.push((rx * 32, rz * 32, e.to_string()));
                    continue;
                }
            };
            let cx = rx * 32 + chunk.x as i32;
            let cz = rz * 32 + chunk.z as i32;
            if let Some(legacy) = legacy::LegacyChunk::from_bytes(&chunk.data) {
                match legacy {
                    Ok(lc) => {
                        let mut non_air = 0u32;
                        lc.for_each_block(|_, _, _, b| {
                            non_air += 1;
                            *scan.block_counts.entry(format!("1.8 {}", b.display_key())).or_default() += 1;
                        });
                        scan.chunks.push(ChunkSummary { cx, cz, format: ChunkFormat::Pre13, non_air });
                    }
                    Err(e) => scan.failures.push((cx, cz, e)),
                }
                continue;
            }
            let parsed = match JavaChunk::from_bytes(&chunk.data) {
                Ok(p) => p,
                Err(e) => {
                    scan.failures.push((cx, cz, e.to_string()));
                    continue;
                }
            };
            let format = match &parsed {
                JavaChunk::Post18(_) => ChunkFormat::Current,
                JavaChunk::Pre18(_) => ChunkFormat::Pre18,
                JavaChunk::Pre13(_) => ChunkFormat::Pre13,
            };
            let mut non_air = 0u32;
            for y in parsed.y_range() {
                for z in 0..16 {
                    for x in 0..16 {
                        if let Some(block) = parsed.block(x, y, z) {
                            let name = block.name();
                            if !is_air(name) {
                                non_air += 1;
                                *scan.block_counts.entry(name.to_string()).or_default() += 1;
                            }
                        }
                    }
                }
            }
            scan.chunks.push(ChunkSummary { cx, cz, format, non_air });
        }
    }
    scan.region_files = files;
    Ok(scan)
}
