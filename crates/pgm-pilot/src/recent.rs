//! Recently opened worlds, one path per line in `~/.pgm-pilot/recent`.

use std::path::{Path, PathBuf};

fn file() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".pgm-pilot").join("recent"))
}

pub fn load() -> Vec<PathBuf> {
    let Some(f) = file() else { return Vec::new() };
    std::fs::read_to_string(f).unwrap_or_default().lines().map(PathBuf::from).filter(|p| p.is_dir()).take(8).collect()
}

pub fn push(path: &Path) {
    let mut list = load();
    list.retain(|p| p != path);
    list.insert(0, path.to_path_buf());
    save(&list);
}

/// Empties the list (File › Open Recent › Clear Menu). The worlds are left alone.
pub fn clear() {
    save(&[]);
}

/// Takes a world off the list. The world itself is left alone.
pub fn remove(path: &Path) {
    let mut list = load();
    list.retain(|p| p != path);
    save(&list);
}

fn save(list: &[PathBuf]) {
    let Some(f) = file() else { return };
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let body: String = list.iter().take(8).map(|p| format!("{}\n", p.display())).collect();
    let _ = std::fs::write(f, body);
}
