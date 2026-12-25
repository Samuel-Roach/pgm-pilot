//! Where PGM Pilot finds include files, which no map folder holds: PGM reads
//! them from its server's includes folder. In order of preference:
//! an `includes` folder near the map (as in a clone of a maps repository),
//! a folder the user picked, and a copy downloaded on request from the
//! public maps repository into `~/.pgm-pilot/includes`. Nothing is bundled.

use std::path::{Path, PathBuf};
use std::time::Duration;

use pgm_xml::includes::{Request, Resolved};
use serde::Deserialize;

/// The public includes PGM servers use, downloaded only when asked.
pub const PUBLIC_REPO: &str = "OvercastCommunity/PublicMaps";
const PUBLIC_LIST: &str = "https://api.github.com/repos/OvercastCommunity/PublicMaps/contents/includes";

/// Whether a folder holds at least one `.xml` file.
fn has_xml(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut it| it.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "xml"))))
}

/// An `includes` folder beside the map or a few folders up, as maps repositories keep them.
pub fn near(world: &Path) -> Option<PathBuf> {
    world.ancestors().skip(1).take(5).flat_map(|d| ["includes", "Includes"].map(|n| d.join(n))).find(|d| d.is_dir() && has_xml(d))
}

/// The downloaded copy's folder.
pub fn downloaded() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".pgm-pilot").join("includes"))
}

/// The folders to look in, best first, that exist and hold include files.
pub fn folders(world: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let picked = crate::ui_prefs::load().includes_dir;
    for d in [world.and_then(near), picked, downloaded()].into_iter().flatten() {
        if d.is_dir() && has_xml(&d) && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Finds `<id>.xml` in the first folder that has it.
pub fn load(folders: &[PathBuf], id: &str) -> Option<(PathBuf, String)> {
    // An id is a file name, never a path.
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return None;
    }
    folders.iter().map(|d| d.join(format!("{id}.xml"))).find_map(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
}

/// A map's includes as last worked out, and what they were worked out from.
#[derive(Default)]
pub struct IncludeState {
    key: Option<(Vec<String>, Vec<PathBuf>)>,
    pub folders: Vec<PathBuf>,
    pub requests: Vec<Request>,
    pub resolved: Resolved,
}

impl IncludeState {
    /// Reads the include files again if the map asks for different ones or the folders changed.
    pub fn refresh(&mut self, doc: &pgm_xml::Document, world: Option<&Path>, force: bool) {
        let requests = pgm_xml::includes::requests(doc);
        // Looking through folders is only redone when asked (or the first time), not per keystroke.
        let folders = if force || self.key.is_none() { folders(world) } else { self.folders.clone() };
        let key = (requests.iter().map(|r| r.name.clone()).collect(), folders.clone());
        if !force && self.key.as_ref() == Some(&key) {
            self.requests = requests;
            return;
        }
        self.resolved = pgm_xml::includes::resolve(doc, &|id| load(&folders, id));
        self.folders = folders;
        self.requests = requests;
        self.key = Some(key);
    }

    /// Whether references can be checked: every include found, none in the old form.
    pub fn complete(&self) -> bool {
        self.resolved.complete() && !self.requests.iter().any(|r| r.legacy)
    }
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    download_url: Option<String>,
}

/// Downloads the public includes into `~/.pgm-pilot/includes`, replacing an
/// older copy only once every file has arrived. Returns how many there are.
pub fn download() -> anyhow::Result<usize> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent(concat!("pgm-pilot/", env!("CARGO_PKG_VERSION"))).build().into();
    let list: Vec<Entry> = agent.get(PUBLIC_LIST).header("Accept", "application/vnd.github+json").call()?.body_mut().read_json()?;
    let dest = downloaded().ok_or_else(|| anyhow::anyhow!("no home folder"))?;
    let part = dest.with_extension("part");
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part)?;
    let mut n = 0;
    for e in list.iter().filter(|e| e.kind == "file" && e.name.ends_with(".xml") && !e.name.contains(['/', '\\'])) {
        let Some(url) = &e.download_url else { continue };
        let text = agent.get(url).call()?.body_mut().read_to_string()?;
        std::fs::write(part.join(&e.name), text)?;
        n += 1;
    }
    if n == 0 {
        anyhow::bail!("the repository listed no include files");
    }
    std::fs::write(part.join("SOURCE.txt"), format!("Downloaded by PGM Pilot from https://github.com/{PUBLIC_REPO}/tree/main/includes\n"))?;
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&part, &dest)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_are_found_near_the_map_and_by_id_only() {
        let root = std::env::temp_dir().join(format!("pgm-pilot-inc-{}", std::process::id()));
        let world = root.join("ctw").join("Some Map");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::create_dir_all(root.join("includes")).unwrap();
        std::fs::write(root.join("includes").join("gapple.xml"), "<map/>").unwrap();
        assert_eq!(near(&world), Some(root.join("includes")));
        let dirs = vec![root.join("includes")];
        assert!(load(&dirs, "gapple").is_some());
        assert!(load(&dirs, "../includes/gapple").is_none() && load(&dirs, "missing").is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
