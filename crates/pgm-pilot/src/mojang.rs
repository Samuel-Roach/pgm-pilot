//! Player lookups through Mojang's public API: username to UUID (adding an
//! author) and UUID to current username (showing authors by name). Results
//! are cached for the session. Nothing is ever published.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

fn cache() -> &'static Mutex<HashMap<String, Option<Profile>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Profile>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// `0123…` (32 hex) to `01234567-89ab-…` form, as map.xml uses.
pub fn dashed(id: &str) -> String {
    let id: String = id.chars().filter(|c| *c != '-').collect();
    if id.len() != 32 {
        return id;
    }
    format!("{}-{}-{}-{}-{}", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..])
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).user_agent("pgm-pilot").build().into()
}

fn get(url: &str) -> Result<Option<Profile>, String> {
    match agent().get(url).call() {
        Ok(mut resp) => {
            if resp.status() == 204 {
                return Ok(None);
            }
            resp.body_mut().read_json::<Profile>().map(Some).map_err(|e| e.to_string())
        }
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Blocking: call from a background task.
pub fn uuid_for_name(name: &str) -> Result<Option<Profile>, String> {
    let key = format!("name:{}", name.to_ascii_lowercase());
    if let Some(hit) = cache().lock().unwrap().get(&key) {
        return Ok(hit.clone());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.is_empty() || name.len() > 16 {
        return Ok(None);
    }
    let found = get(&format!("https://api.mojang.com/users/profiles/minecraft/{name}"))?.map(|p| Profile { id: dashed(&p.id), name: p.name });
    cache().lock().unwrap().insert(key, found.clone());
    Ok(found)
}

/// Blocking: call from a background task.
pub fn name_for_uuid(uuid: &str) -> Result<Option<String>, String> {
    let key = format!("uuid:{}", uuid.to_ascii_lowercase());
    if let Some(hit) = cache().lock().unwrap().get(&key) {
        return Ok(hit.as_ref().map(|p| p.name.clone()));
    }
    let compact: String = uuid.chars().filter(|c| *c != '-').collect();
    if compact.len() != 32 || !compact.chars().all(|c| c.is_ascii_hexdigit()) || compact.chars().all(|c| c == '0') {
        return Ok(None);
    }
    let found = get(&format!("https://sessionserver.mojang.com/session/minecraft/profile/{compact}"))?;
    cache().lock().unwrap().insert(key, found.clone());
    Ok(found.map(|p| p.name))
}
