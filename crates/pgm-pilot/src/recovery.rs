//! Crash recovery. While a map.xml has unsaved changes, a copy of the text is kept
//! in `~/.pgm-pilot/recovery`, one file per map. Saving, or choosing Don't Save,
//! removes it; if the app closes any other way, the copy is offered back the next
//! time the world is opened. The real map.xml is only ever written by Save.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Recovered {
    /// The map.xml these changes belong to.
    pub path: PathBuf,
    /// Seconds since 1970 when the copy was written.
    pub saved_at: u64,
    pub text: String,
}

fn dir() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".pgm-pilot").join("recovery"))
}

/// FNV-1a, so a map's file name stays the same between builds of the app
/// (the standard library's hasher may change between Rust releases).
fn key(path: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}.json")
}

fn file_in(dir: &Path, path: &Path) -> PathBuf {
    dir.join(key(path))
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn write_in(dir: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let rec = Recovered { path: path.to_path_buf(), saved_at: now(), text: text.to_string() };
    let json = serde_json::to_vec(&rec).map_err(std::io::Error::other)?;
    // Write then rename, so a crash mid-write never leaves half a copy.
    let file = file_in(dir, path);
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, file)
}

fn load_in(dir: &Path, path: &Path) -> Option<Recovered> {
    let bytes = std::fs::read(file_in(dir, path)).ok()?;
    let rec: Recovered = serde_json::from_slice(&bytes).ok()?;
    (rec.path == path).then_some(rec)
}

/// Keeps a copy of a map's unsaved text.
pub fn write(path: &Path, text: &str) {
    if let Some(d) = dir() {
        if let Err(e) = write_in(&d, path, text) {
            log::warn!("couldn't write the recovery copy of {}: {e}", path.display());
        }
    }
}

/// The unsaved copy of a map, if the app closed before it was saved.
pub fn load(path: &Path) -> Option<Recovered> {
    load_in(&dir()?, path)
}

/// Whether a map has unsaved changes waiting.
pub fn has(path: &Path) -> bool {
    dir().is_some_and(|d| file_in(&d, path).exists())
}

/// Forgets a map's copy (after Save, Don't Save, Restore or Discard).
pub fn discard(path: &Path) {
    if let Some(d) = dir() {
        let _ = std::fs::remove_file(file_in(&d, path));
    }
}

/// "2 minutes ago", for the restore prompt.
pub fn ago(saved_at: u64) -> String {
    let s = now().saturating_sub(saved_at);
    let n = |v: u64, unit: &str| format!("{v} {unit}{} ago", if v == 1 { "" } else { "s" });
    match s {
        0..60 => "less than a minute ago".into(),
        60..3600 => n(s / 60, "minute"),
        3600..86400 => n(s / 3600, "hour"),
        _ => n(s / 86400, "day"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_comes_back_until_it_is_discarded() {
        let d = std::env::temp_dir().join(format!("pgm-pilot-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (a, b) = (Path::new("/maps/a/map.xml"), Path::new("/maps/b/map.xml"));
        write_in(&d, a, "<map>a</map>").unwrap();
        write_in(&d, a, "<map>a2</map>").unwrap();
        assert_eq!(load_in(&d, a).unwrap().text, "<map>a2</map>");
        assert!(load_in(&d, b).is_none());
        std::fs::remove_file(file_in(&d, a)).unwrap();
        assert!(load_in(&d, a).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keys_are_stable() {
        assert_eq!(key(Path::new("/maps/a/map.xml")), key(Path::new("/maps/a/map.xml")));
        assert_ne!(key(Path::new("/maps/a/map.xml")), key(Path::new("/maps/b/map.xml")));
        assert_eq!(key(Path::new("")), "cbf29ce484222325.json");
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(ago(now()), "less than a minute ago");
        assert_eq!(ago(now() - 60), "1 minute ago");
        assert_eq!(ago(now() - 7200), "2 hours ago");
    }
}
