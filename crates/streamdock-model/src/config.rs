//! Persisted configuration: profiles of key assignments plus panel settings.
//!
//! The store is deliberately plain: one JSON file, versioned, written through a
//! temporary file and renamed into place so a crash mid-write cannot leave a
//! half document behind. Everything here is pure (`&Path` in, data out) so it
//! can be tested without a running app.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// File name inside the app config directory.
const CONFIG_FILE: &str = "config.json";
/// Version of the on-disk format. Bumped when a field changes meaning.
const FORMAT: u32 = 1;

/// One key assignment: which image is shown on a logical control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySlot {
    /// Logical control index, `0..key_count()`.
    pub logical: usize,
    /// Absolute path to the image file. Kept as a path rather than the pixels
    /// so a profile stays small and the user can move images on disk.
    pub image: String,
    /// What pressing this key does, if anything.
    #[serde(default)]
    pub actions: Vec<streamdock_actions::Action>,
}

/// A named set of key assignments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    /// Sorted by `logical` so the file has a stable shape.
    pub keys: Vec<KeySlot>,
    /// Brightness to apply when this profile becomes active.
    pub brightness: u8,
}

impl Profile {
    /// A profile with no assignments.
    #[must_use]
    pub fn empty(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            keys: Vec::new(),
            brightness: 70,
        }
    }

    /// Assign an image to a control, replacing any previous image.
    ///
    /// The action chain already on that control is kept: changing a picture
    /// must not silently delete what the key does.
    pub fn set(&mut self, logical: usize, image: &str) {
        let actions = self
            .keys
            .iter()
            .find(|slot| slot.logical == logical)
            .map(|slot| slot.actions.clone())
            .unwrap_or_default();
        self.keys.retain(|slot| slot.logical != logical);
        self.keys.push(KeySlot {
            logical,
            image: image.to_owned(),
            actions,
        });
        self.keys.sort_by_key(|slot| slot.logical);
    }

    /// Remove an assignment.
    pub fn clear(&mut self, logical: usize) {
        self.keys.retain(|slot| slot.logical != logical);
    }

    /// Image for a control, if one is assigned.
    #[must_use]
    pub fn get(&self, logical: usize) -> Option<&str> {
        self.keys
            .iter()
            .find(|slot| slot.logical == logical)
            .map(|slot| slot.image.as_str())
    }
}

/// The whole persisted document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub format: u32,
    /// Profile names are unique; the map keeps the file stable and makes
    /// lookup by name trivial.
    pub profiles: BTreeMap<String, Profile>,
    /// Profile to apply when the app starts.
    pub active: Option<String>,
    /// Boot background image, if the user set one.
    pub boot_background: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        let profile = Profile::empty("Default");
        profiles.insert(profile.name.clone(), profile);
        Self {
            format: FORMAT,
            profiles,
            active: Some("Default".to_owned()),
            boot_background: None,
        }
    }
}

/// Where the config lives, given the app config directory.
#[must_use]
pub fn config_path(app_config_dir: &Path) -> PathBuf {
    app_config_dir.join(CONFIG_FILE)
}

/// Read the config, or fall back to the default when nothing is stored.
///
/// A corrupt file is not fatal: it is moved aside so the user keeps their data
/// for inspection instead of losing it to an overwrite.
///
/// # Errors
///
/// Returns the IO error when the file exists but cannot be read or moved aside.
pub fn load(app_config_dir: &Path) -> io::Result<Config> {
    let path = config_path(app_config_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => return Err(error),
    };

    if let Ok(config) = serde_json::from_str::<Config>(&text) {
        return Ok(config);
    }
    let aside = path.with_extension("json.corrupt");
    fs::rename(&path, &aside)?;
    Ok(Config::default())
}

/// Write the config atomically: temp file first, then rename over the original.
///
/// # Errors
///
/// Returns the IO error if the directory cannot be created or the write fails.
pub fn save(app_config_dir: &Path, config: &Config) -> io::Result<()> {
    fs::create_dir_all(app_config_dir)?;
    let path = config_path(app_config_dir);
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    fs::write(&temp, text)?;
    fs::rename(&temp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "streamdock-config-test-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn a_profile_keeps_assignments_sorted_and_replaceable() {
        let mut profile = Profile::empty("Work");
        profile.set(5, "/a.png");
        profile.set(1, "/b.png");
        profile.set(5, "/c.png");
        assert_eq!(profile.keys.len(), 2);
        assert_eq!(profile.get(5), Some("/c.png"));
        assert_eq!(profile.get(1), Some("/b.png"));
        profile.clear(1);
        assert_eq!(profile.get(1), None);
    }

    #[test]
    fn replacing_an_image_keeps_the_action_chain() {
        let mut profile = Profile::empty("Work");
        profile.set(2, "/a.png");
        profile.keys[0].actions = vec![streamdock_actions::Action::Wait { millis: 5 }];
        profile.set(2, "/b.png");
        assert_eq!(profile.get(2), Some("/b.png"));
        assert_eq!(profile.keys[0].actions.len(), 1);
    }

    #[test]
    fn an_missing_file_loads_the_default_profile() {
        let dir = scratch("missing");
        let config = load(&dir).expect("default");
        assert_eq!(config.format, FORMAT);
        assert!(config.profiles.contains_key("Default"));
        assert_eq!(config.active.as_deref(), Some("Default"));
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = scratch("roundtrip");
        let mut config = Config::default();
        let mut profile = Profile::empty("Streaming");
        profile.set(3, "/images/overlay.png");
        profile.brightness = 90;
        config.profiles.insert(profile.name.clone(), profile);
        config.boot_background = Some("/images/boot.jpg".to_owned());

        save(&dir, &config).expect("save");
        let loaded = load(&dir).expect("load");
        assert_eq!(
            loaded.profiles["Streaming"].get(3),
            Some("/images/overlay.png")
        );
        assert_eq!(loaded.profiles["Streaming"].brightness, 90);
        assert_eq!(loaded.boot_background.as_deref(), Some("/images/boot.jpg"));
    }

    #[test]
    fn saving_leaves_no_temporary_file_behind() {
        let dir = scratch("atomic");
        save(&dir, &Config::default()).expect("save");
        assert!(!config_path(&dir).with_extension("json.tmp").exists());
        assert!(config_path(&dir).exists());
    }

    #[test]
    fn a_corrupt_file_is_moved_aside_instead_of_overwritten() {
        let dir = scratch("corrupt");
        let path = config_path(&dir);
        fs::write(&path, "{ this is not json").expect("write");
        let config = load(&dir).expect("falls back");
        assert!(config.profiles.contains_key("Default"));
        assert!(!path.exists(), "the bad file was moved");
        assert!(path.with_extension("json.corrupt").exists(), "and kept");
    }
}
