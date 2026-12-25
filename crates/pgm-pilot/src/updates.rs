//! Update checks against the project's GitHub releases. Automatic checks run at
//! most once a day and can be turned off in the PGM Pilot menu; nothing is
//! downloaded, the newest release's page is opened for the user.

use std::time::Duration;

use serde::Deserialize;

pub const RELEASES: &str = "https://github.com/Samuel-Roach/pgm-pilot/releases";
const LATEST: &str = "https://api.github.com/repos/Samuel-Roach/pgm-pilot/releases/latest";

/// A release newer than this build.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// The newest release found, for the menus.
#[derive(Default)]
pub struct Available(pub Option<Release>);
impl gpui::Global for Available {}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// "v1.2.0" or "1.2" as numbers; anything after a `-` (a pre-release) is ignored.
fn parse(v: &str) -> Option<Vec<u64>> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split(['-', '+']).next()?;
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// Whether `latest` is a later version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse(latest), parse(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Asks GitHub for the newest release: `Ok(None)` when this build is up to date
/// (or there are no releases yet). Blocking; run it in the background.
pub fn check() -> anyhow::Result<Option<Release>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).user_agent(concat!("pgm-pilot/", env!("CARGO_PKG_VERSION"))).build().into();
    let release: GhRelease = match agent.get(LATEST).header("Accept", "application/vnd.github+json").call() {
        Ok(mut r) => r.body_mut().read_json()?,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if release.draft || release.prerelease || !is_newer(&release.tag_name, current()) {
        return Ok(None);
    }
    Ok(Some(Release { version: release.tag_name.trim_start_matches(['v', 'V']).to_string(), url: release.html_url }))
}

/// Whether today's automatic check is due (on, and not in the last day).
pub fn due() -> bool {
    let prefs = crate::ui_prefs::load();
    prefs.check_updates && crate::recovery::now().saturating_sub(prefs.last_update_check) > 24 * 3600
}

pub fn mark_checked() {
    let mut prefs = crate::ui_prefs::load();
    prefs.last_update_check = crate::recovery::now();
    crate::ui_prefs::save(&prefs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("v1.0.0", "0.1.0"));
        assert!(is_newer("1.10.0", "1.9.3"));
        assert!(is_newer("1.0.1", "1.0"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
        assert!(!is_newer("1.0.0-beta.2", "1.0.0"));
        assert!(!is_newer("nightly", "1.0.0"));
    }
}
