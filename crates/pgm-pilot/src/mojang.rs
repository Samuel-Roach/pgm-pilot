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

// --- Heads ----------------------------------------------------------------------

#[derive(Deserialize)]
struct FullProfile {
    #[serde(default)]
    properties: Vec<Property>,
}

#[derive(Deserialize)]
struct Property {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct TexturesValue {
    textures: TextureMap,
}

#[derive(Deserialize)]
struct TextureMap {
    #[serde(rename = "SKIN")]
    skin: Option<Texture>,
}

#[derive(Deserialize)]
struct Texture {
    url: String,
}

/// Standard base64, as Mojang's `textures` property uses.
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// The face of a skin (8×8 at 8,8) with its hat layer (8×8 at 40,8) laid over it.
pub fn face_of(skin: &image::RgbaImage) -> Option<image::RgbaImage> {
    if skin.width() < 64 || skin.height() < 32 {
        return None;
    }
    let mut face = image::imageops::crop_imm(skin, 8, 8, 8, 8).to_image();
    let hat = image::imageops::crop_imm(skin, 40, 8, 8, 8).to_image();
    // Old 64×32 skins often fill the hat with solid colour; Minecraft ignores it then.
    let legacy_solid = skin.height() == 32 && hat.pixels().all(|p| p.0[3] == 255);
    if !legacy_solid {
        image::imageops::overlay(&mut face, &hat, 0, 0);
    }
    Some(face)
}

fn heads() -> &'static Mutex<HashMap<String, Option<image::RgbaImage>>> {
    static HEADS: OnceLock<Mutex<HashMap<String, Option<image::RgbaImage>>>> = OnceLock::new();
    HEADS.get_or_init(Default::default)
}

/// The player's face from their current skin, 8×8; `None` with no custom skin.
/// Only Mojang's own servers are asked: the profile, then the skin it points to.
/// Blocking: call from a background task.
pub fn head_for_uuid(uuid: &str) -> Result<Option<image::RgbaImage>, String> {
    let key = uuid.to_ascii_lowercase();
    if let Some(hit) = heads().lock().unwrap().get(&key) {
        return Ok(hit.clone());
    }
    let compact: String = uuid.chars().filter(|c| *c != '-').collect();
    if compact.len() != 32 || !compact.chars().all(|c| c.is_ascii_hexdigit()) || compact.chars().all(|c| c == '0') {
        return Ok(None);
    }
    let profile: Option<FullProfile> = match agent().get(&format!("https://sessionserver.mojang.com/session/minecraft/profile/{compact}")).call() {
        Ok(mut resp) if resp.status() == 204 => {
            let _ = resp.body_mut();
            None
        }
        Ok(mut resp) => Some(resp.body_mut().read_json::<FullProfile>().map_err(|e| e.to_string())?),
        Err(ureq::Error::StatusCode(404)) => None,
        Err(e) => return Err(e.to_string()),
    };
    let url = profile
        .and_then(|p| p.properties.into_iter().find(|p| p.name == "textures"))
        .and_then(|p| base64_decode(&p.value))
        .and_then(|b| serde_json::from_slice::<TexturesValue>(&b).ok())
        .and_then(|t| t.textures.skin)
        .map(|s| s.url)
        // Skins are only fetched from Mojang's texture server, over https.
        .filter(|u| u.starts_with("http://textures.minecraft.net/") || u.starts_with("https://textures.minecraft.net/"))
        .map(|u| u.replacen("http://", "https://", 1));
    let face = match url {
        Some(url) => {
            let bytes = agent().get(&url).call().map_err(|e| e.to_string())?.body_mut().read_to_vec().map_err(|e| e.to_string())?;
            let skin = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
            face_of(&skin)
        }
        None => None,
    };
    heads().lock().unwrap().insert(key, face.clone());
    Ok(face)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_mojangs_alphabet() {
        assert_eq!(base64_decode("eyJhIjoxfQ==").unwrap(), br#"{"a":1}"#);
        assert_eq!(base64_decode("TWFu").unwrap(), b"Man");
        assert_eq!(base64_decode("TWE=").unwrap(), b"Ma");
    }

    #[test]
    fn the_hat_layer_sits_over_the_face() {
        let mut skin = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        for y in 8..16 {
            for x in 8..16 {
                skin.put_pixel(x, y, image::Rgba([200, 150, 100, 255]));
            }
        }
        // One hat pixel over the face's top-left corner.
        skin.put_pixel(40, 8, image::Rgba([10, 20, 30, 255]));
        let face = face_of(&skin).unwrap();
        assert_eq!(face.dimensions(), (8, 8));
        assert_eq!(face.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(face.get_pixel(1, 1).0, [200, 150, 100, 255]);
    }
}
