//! Game icons for the WoW integration.
//!
//! A spell, item or macro arrived from the addon with a *fileID*, the number the game uses for a
//! texture. To paint it on a deck key it has to become a picture. The file's real name is not
//! exposed by the client, so this uses the community listfile (the mapping Blizzard's own client
//! uses too) filtered to `Interface/ICONS`, embedded here so no download is needed for the names.
//!
//! The picture itself is fetched once per icon from a public CDN that serves Blizzard's icon art,
//! then stored under the app's own cache. That is a network call from the user's machine; the
//! studio only makes it when the user has switched the integration on, and a miss falls back to
//! the drawn faces.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use streamdock_model::IconStyle;

use crate::assets;

/// The icon-name table, gzipped: `fileID\ticon_name` per line for every icon in the client,
/// with a newline before the first row, so a plain search does not special-case it.
const TABLE: &[u8] = include_bytes!("../assets/wow-icons.tsv.gz");
/// Where the art is served from. The file name is the icon name, lower case, with no extension.
const CDN: &str = "https://wow.zamimg.com/images/wow/icons/large/";
/// A user agent the CDN can identify the app by.
const AGENT: &str = concat!("Deckhand/", env!("CARGO_PKG_VERSION"));

/// The icon name for a fileID, if it is one of the client's icons.
#[must_use]
pub fn icon_name(file_id: u64) -> Option<String> {
    // A tab before and after the number, so 1 does not match 132089 or 21.
    let wanted = format!("\n{file_id}\t");
    let text = table();
    let start = text.find(&wanted)?;
    let rest = &text[start + wanted.len()..];
    let end = rest.find('\n').unwrap_or(rest.len());
    Some(rest[..end].trim_end_matches('\r').to_owned())
}

fn table() -> Cow<'static, str> {
    static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    Cow::Borrowed(CACHE.get_or_init(|| {
        let mut decoder = flate2::read::GzDecoder::new(TABLE);
        let mut text = String::new();
        decoder.read_to_string(&mut text).ok();
        text
    }))
}

/// The cache folder for game icons.
#[must_use]
pub fn cache_dir() -> PathBuf {
    assets::assets_dir().join("wow-icons")
}

/// A stored icon for a fileID, if it has already been downloaded.
#[must_use]
pub fn cached(file_id: u64, name: &str) -> Option<PathBuf> {
    let path = cache_dir().join(format!("{file_id}-{}.jpg", sanitize(name)));
    path.is_file().then_some(path)
}

fn sanitize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect()
}

/// Download one icon into the cache. Returns the stored file, or the reason it could not be had.
///
/// # Errors
///
/// The HTTP error, or the IO error while storing the file.
pub fn download(file_id: u64, name: &str) -> Result<PathBuf, String> {
    let url = format!("{CDN}{}.jpg", sanitize(name).to_ascii_lowercase());
    let body = http_get(&url)?;
    let dir = cache_dir();
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{file_id}-{}.jpg", sanitize(name)));
    let temp = path.with_extension("part");
    fs::write(&temp, body).map_err(|error| error.to_string())?;
    fs::rename(&temp, &path).map_err(|error| error.to_string())?;
    Ok(path)
}

fn http_get(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .user_agent(AGENT)
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut response = agent.get(url).call().map_err(|error| error.to_string())?;
    let bytes = response
        .body_mut()
        .read_to_vec()
        .map_err(|error| error.to_string())?;
    if bytes.len() < 512 {
        return Err(format!(
            "the server sent {} bytes, not a picture",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// Make the deck image for one slot: the game's own icon when it can be had, the drawn face
/// otherwise. Both are baked to the key size, so the profile only ever points at a local file.
#[must_use]
pub fn face_image(
    file_id: Option<u64>,
    fallback: (&str, IconStyle, &str),
    label: &str,
) -> Option<PathBuf> {
    if let Some(id) = file_id {
        if let Some(name) = icon_name(id) {
            if let Some(path) = cached(id, &name) {
                // The game icon is a square with its own border; cover keeps the whole tile.
                return assets::bake_still(&path, streamdock_model::Fit::Cover).ok();
            }
        }
    }
    let (icon, style, tone) = fallback;
    assets::bake_icon(icon, style, crate::ui::tone_rgb(tone), label)
}

/// The icons a bridge needs that are neither cached nor drawn yet, so the caller can ask before
/// going to the network.
#[must_use]
pub fn missing(bridge: &crate::wow::Bridge) -> Vec<(u64, String)> {
    let mut seen = HashMap::new();
    let mut out = Vec::new();
    for (_, slot) in &bridge.slots {
        let Some(id) = slot.icon.as_u64() else {
            continue;
        };
        let Some(name) = icon_name(id) else {
            continue;
        };
        if let std::collections::hash_map::Entry::Vacant(entry) = seen.entry(id) {
            entry.insert(());
            if cached(id, &name).is_none() {
                out.push((id, name));
            }
        }
    }
    out
}

fn _unused(_: io::Error) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_table_maps_icon_file_ids_to_names() {
        assert_eq!(icon_name(135812).as_deref(), Some("Spell_Fire_FlameBolt"));
        assert_eq!(icon_name(134400).as_deref(), Some("INV_Misc_QuestionMark"));
        assert!(icon_name(1).is_none());
    }

    #[test]
    fn a_name_never_escapes_the_folder() {
        assert_eq!(sanitize("../../etc/passwd"), "etcpasswd");
        assert_eq!(sanitize("Spell_Fire_FlameBolt"), "Spell_Fire_FlameBolt");
    }
}

// Exercises the live path, run only when asked.
#[cfg(test)]
mod live {
    use super::*;

    #[test]
    fn an_icon_downloads_and_bakes_at_key_size() {
        if std::env::var_os("STREAMDOCK_NETWORK_TESTS").is_none() {
            return;
        }
        let file_id = 135_812;
        let name = icon_name(file_id).expect("name");
        let path = download(file_id, &name).expect("download");
        assert!(path.is_file());
        let baked = face_image(
            Some(file_id),
            ("game/spell-book", IconStyle::Arcane, "#7d3ff5"),
            "Fireball",
        )
        .expect("baked");
        let image = tiny_skia::Pixmap::load_png(&baked).expect("png");
        assert_eq!((image.width(), image.height()), (assets::KEY, assets::KEY));
    }
}
