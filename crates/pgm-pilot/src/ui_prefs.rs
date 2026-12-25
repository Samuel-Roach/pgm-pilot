//! Interface choices that hold for every map, in `~/.pgm-pilot/ui.json`:
//! whether the Regions view's bottom panel is hidden.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// The Regions view's panel (map.xml, problems) is folded away.
    pub dock_collapsed: bool,
    /// Look for a new release once a day (PGM Pilot › Check for Updates Automatically).
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// When that last happened, in seconds since 1970.
    pub last_update_check: u64,
    /// A folder of PGM include files the user picked (`gapple-kill-reward.xml`…).
    pub includes_dir: Option<PathBuf>,
}

fn yes() -> bool {
    true
}

impl Default for UiPrefs {
    fn default() -> Self {
        UiPrefs { dock_collapsed: false, check_updates: true, last_update_check: 0, includes_dir: None }
    }
}

fn file() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".pgm-pilot").join("ui.json"))
}

pub fn load() -> UiPrefs {
    file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(prefs: &UiPrefs) {
    let Some(f) = file() else { return };
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string_pretty(prefs) {
        let _ = std::fs::write(f, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_read_back_and_tolerate_old_files() {
        let p = UiPrefs { dock_collapsed: true, ..UiPrefs::default() };
        let s = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<UiPrefs>(&s).unwrap(), p);
        // A file from a later version with other keys, or an empty one, still loads.
        assert_eq!(serde_json::from_str::<UiPrefs>(r#"{"other": 1}"#).unwrap(), UiPrefs::default());
    }
}
