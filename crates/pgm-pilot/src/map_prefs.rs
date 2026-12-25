//! What PGM Pilot remembers about a map that isn't part of map.xml: region
//! folders, regions hidden from the view, and the map's centre for turned
//! copies, and how it was last viewed (camera, view mode, layers, collapsed
//! groups). One JSON file per world in `~/.pgm-pilot/maps/`.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    /// Region ids, in the order they're listed.
    pub regions: Vec<String>,
    /// Hidden from the view, with every region in it (including ones filed later).
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapPrefs {
    pub folders: Vec<Folder>,
    /// Region ids hidden from the 3D view and the map.
    pub hidden: BTreeSet<String>,
    /// The point (x, z) copies turn and mirror about.
    pub center: Option<[f64; 2]>,
    /// How the map was last viewed, to open it the same way.
    pub view: ViewPrefs,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPrefs {
    /// Outliner groups and folders closed (`Regions`, `folder:Spawns`…).
    pub collapsed: Vec<String>,
    /// The view mode's name: Render, Map, Height…
    pub mode: Option<String>,
    /// Regions, labels, selected label only, spawns, grid.
    pub layers: Option<[bool; 5]>,
    /// The Y slice's top.
    pub slice_max: Option<i32>,
    /// Target x, y, z, yaw, pitch, distance.
    pub camera: Option<[f32; 6]>,
    /// The Objectives layer (kept apart from `layers` so older files still read).
    pub objectives: Option<bool>,
    /// X-ray shows only the objectives' blocks.
    pub xray_objectives: Option<bool>,
    /// The blocks X-ray hides, when chosen by hand (otherwise the most common).
    pub xray_hidden: Option<Vec<String>>,
}

fn file(world: &Path) -> Option<PathBuf> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    world.hash(&mut h);
    let name = world.file_name().map(|n| n.to_string_lossy().replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_")).unwrap_or_default();
    std::env::home_dir().map(|home| home.join(".pgm-pilot").join("maps").join(format!("{name}-{:016x}.json", h.finish())))
}

impl MapPrefs {
    pub fn load(world: &Path) -> MapPrefs {
        let mut p: MapPrefs = file(world).and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        p.tidy();
        p
    }

    /// Each region in at most one folder, once: the first place it's filed wins.
    pub fn tidy(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for f in &mut self.folders {
            f.regions.retain(|r| seen.insert(r.clone()));
        }
    }

    pub fn save(&self, world: &Path) {
        let Some(f) = file(world) else { return };
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(body) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(f, body);
        }
    }

    /// Whether a region is hidden, on its own or by its folder.
    pub fn is_hidden(&self, id: &str) -> bool {
        self.hidden.contains(id) || self.folder_of(id).is_some_and(|f| self.folders[f].hidden)
    }

    /// The folder a region is filed in.
    pub fn folder_of(&self, id: &str) -> Option<usize> {
        self.folders.iter().position(|f| f.regions.iter().any(|r| r == id))
    }

    /// Files `id` in folder `to` (or takes it out of folders with `None`), before `before` if given.
    pub fn file_region(&mut self, id: &str, to: Option<usize>, before: Option<&str>) {
        for f in &mut self.folders {
            f.regions.retain(|r| r != id);
        }
        if let Some(f) = to.and_then(|i| self.folders.get_mut(i)) {
            let at = before.and_then(|b| f.regions.iter().position(|r| r == b)).unwrap_or(f.regions.len());
            f.regions.insert(at, id.to_string());
        }
    }

    /// A region was renamed: follow it.
    pub fn rename(&mut self, old: &str, new: &str) {
        for f in &mut self.folders {
            for r in &mut f.regions {
                if r == old {
                    *r = new.to_string();
                }
            }
        }
        // The new name may already be filed (a region deleted, then another
        // renamed to its name): keep it in one place.
        self.tidy();
        if self.hidden.remove(old) {
            self.hidden.insert(new.to_string());
        }
    }

    /// A new folder's name: "Folder", "Folder 2"…
    pub fn new_folder_name(&self) -> String {
        let taken = |n: &str| self.folders.iter().any(|f| f.name == n);
        if !taken("Folder") {
            return "Folder".into();
        }
        (2..).map(|n| format!("Folder {n}")).find(|n| !taken(n)).expect("unbounded")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filing_moves_between_folders() {
        let mut p = MapPrefs { folders: vec![Folder { name: "A".into(), regions: vec!["x".into(), "y".into()], hidden: false }, Folder { name: "B".into(), regions: vec![], hidden: true }], ..Default::default() };
        p.file_region("x", Some(1), None);
        assert_eq!(p.folder_of("x"), Some(1));
        assert!(p.is_hidden("x"), "folder B is hidden, so what's filed in it is");
        assert_eq!(p.folders[0].regions, vec!["y".to_string()]);
        p.file_region("x", Some(0), Some("y"));
        assert_eq!(p.folders[0].regions, vec!["x".to_string(), "y".to_string()]);
        p.rename("y", "z");
        assert_eq!(p.folders[0].regions, vec!["x".to_string(), "z".to_string()]);
        let back: MapPrefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        assert_eq!(serde_json::from_str::<MapPrefs>("{}").unwrap(), MapPrefs::default());
    }

    #[test]
    fn a_name_is_filed_once_even_after_reuse() {
        let mut p = MapPrefs::default();
        p.folders.push(Folder { name: "A".into(), regions: vec!["spawn".into(), "region-1".into()], hidden: false });
        // `spawn` was deleted (still filed), then `region-1` renamed to it.
        p.rename("region-1", "spawn");
        assert_eq!(p.folders[0].regions, vec!["spawn".to_string()]);
    }
}
