//! Persisted configuration: profiles of key assignments plus panel settings.
//!
//! One JSON file, versioned, written through a temporary file and renamed into
//! place so a crash mid-write cannot leave a half document behind. Everything
//! here is pure (`&Path` in, data out) so it can be tested without a running app.
//!
//! Format 2 adds faces (icon, image, motion, widget), a second face for keys that
//! toggle, release actions, an app rule and a game policy. Format 1 files still
//! load: a v1 slot is an image plus a press chain.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use streamdock_actions::Action;

/// File name inside the app config directory.
const CONFIG_FILE: &str = "config.json";
/// Version of the on-disk format. Bumped when a field changes meaning.
pub const FORMAT: u32 = 2;
/// Most frames per second a moving face may ask for.
pub const MAX_FPS: u32 = 30;

/// How an icon is dressed. The icon itself is a shape; the style is the art direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IconStyle {
    /// A flat coloured tile with a white or ink glyph.
    #[default]
    Plain,
    /// A painted fantasy ability icon: bevelled gold frame, glow, gloss.
    Arcane,
    /// A tactical plate: olive stencil on dark steel.
    Tactical,
}

/// How a picture of another shape is fitted into the square key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Stretch,
}

/// A face the app draws and redraws by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    Clock,
    Date,
    Text,
}

/// What a key shows. The `image` of the slot is what is actually sent; the face
/// is how it was made, so it can be edited again.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Face {
    /// A picture the user provided; `KeySlot::image` points at the stored copy.
    #[default]
    Image,
    /// A named icon with a style and a colour (`#rrggbb`); `KeySlot::image` is the baked result.
    Icon {
        name: String,
        #[serde(default)]
        style: IconStyle,
        tone: String,
    },
    /// An animation (GIF, `WebP`, APNG or a video converted to frames); `KeySlot::image` is the file.
    Motion {
        #[serde(default = "default_fps")]
        fps: u32,
        #[serde(default)]
        fit: Fit,
    },
    /// Clock, date or a text; the daemon redraws it.
    Widget {
        widget: WidgetKind,
        #[serde(default)]
        text: String,
    },
}

const fn default_fps() -> u32 {
    10
}

/// The second face of a key that toggles (mute / unmuted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AltFace {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub face: Face,
    /// Ready-to-send image for the second state. Empty until the app has drawn the face.
    #[serde(default)]
    pub image: String,
}

/// A rule the app enforces for a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Policy {
    /// A game that limits automation: one key press sends one input, no waits, no repeats.
    OneInputPerPress,
}

/// One key assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySlot {
    /// Logical control index, `0..key_count()`.
    pub logical: usize,
    /// Short name shown in the editor.
    #[serde(default)]
    pub label: String,
    /// How the face was made.
    #[serde(default)]
    pub face: Face,
    /// Path to the file that is sent to the key (a still, a GIF, ...). Kept as a path rather
    /// than pixels so a profile stays small. Empty for an icon face that has not been drawn yet:
    /// the app draws it when it imports the profile.
    #[serde(default)]
    pub image: String,
    /// Second state, for keys that toggle.
    #[serde(default)]
    pub alt: Option<AltFace>,
    /// What happens when the key goes down. (`actions` in format 1.)
    #[serde(default, alias = "actions")]
    pub press: Vec<Action>,
    /// What happens when the key comes back up (push to talk).
    #[serde(default)]
    pub release: Vec<Action>,
}

impl KeySlot {
    /// A slot showing a still image, with no actions.
    #[must_use]
    pub fn still(logical: usize, image: &str) -> Self {
        Self {
            logical,
            label: String::new(),
            face: Face::Image,
            image: image.to_owned(),
            alt: None,
            press: Vec::new(),
            release: Vec::new(),
        }
    }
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
    /// Executable name of the program that makes this profile active by itself (for example `Wow.exe`).
    #[serde(default)]
    pub rule: Option<String>,
    /// A rule the app enforces for this profile.
    #[serde(default)]
    pub policy: Option<Policy>,
}

impl Profile {
    /// A profile with no assignments.
    #[must_use]
    pub fn empty(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            keys: Vec::new(),
            brightness: 70,
            rule: None,
            policy: None,
        }
    }

    /// Replace (or add) the slot for `slot.logical`, keeping the list sorted.
    pub fn put(&mut self, slot: KeySlot) {
        self.keys
            .retain(|existing| existing.logical != slot.logical);
        self.keys.push(slot);
        self.keys.sort_by_key(|existing| existing.logical);
    }

    /// Assign a still image to a control, replacing any previous image.
    ///
    /// The chains already on that control are kept: changing a picture must not
    /// silently delete what the key does.
    pub fn set(&mut self, logical: usize, image: &str) {
        let mut slot = self
            .keys
            .iter()
            .find(|slot| slot.logical == logical)
            .cloned()
            .unwrap_or_else(|| KeySlot::still(logical, image));
        image.clone_into(&mut slot.image);
        slot.face = Face::Image;
        self.put(slot);
    }

    /// Remove an assignment.
    pub fn clear(&mut self, logical: usize) {
        self.keys.retain(|slot| slot.logical != logical);
    }

    /// The slot for a control, if one is assigned.
    #[must_use]
    pub fn slot(&self, logical: usize) -> Option<&KeySlot> {
        self.keys.iter().find(|slot| slot.logical == logical)
    }

    /// Image for a control, if one is assigned and already drawn.
    #[must_use]
    pub fn get(&self, logical: usize) -> Option<&str> {
        self.slot(logical).map(|slot| slot.image.as_str())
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
/// for inspection instead of losing it to an overwrite. A format 1 file is read
/// as is and written back as format 2 on the next save.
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

    if let Ok(mut config) = serde_json::from_str::<Config>(&text) {
        config.format = FORMAT;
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
    fn replacing_an_image_keeps_both_chains() {
        let mut profile = Profile::empty("Work");
        profile.set(2, "/a.png");
        profile.keys[0].press = vec![Action::Wait { millis: 5 }];
        profile.keys[0].release = vec![Action::Wait { millis: 6 }];
        profile.set(2, "/b.png");
        assert_eq!(profile.get(2), Some("/b.png"));
        assert_eq!(profile.keys[0].press.len(), 1);
        assert_eq!(profile.keys[0].release.len(), 1);
    }

    #[test]
    fn a_missing_file_loads_the_default_profile() {
        let dir = scratch("missing");
        let config = load(&dir).expect("default");
        assert_eq!(config.format, FORMAT);
        assert!(config.profiles.contains_key("Default"));
        assert_eq!(config.active.as_deref(), Some("Default"));
    }

    #[test]
    fn a_format_one_file_still_loads() {
        let dir = scratch("v1");
        fs::write(
            config_path(&dir),
            r#"{"format":1,"profiles":{"Old":{"name":"Old","brightness":60,"keys":[
                {"logical":3,"image":"C:/x.jpg","actions":[{"kind":"wait","millis":10}]}]}},
                "active":"Old","bootBackground":null}"#,
        )
        .expect("write");
        let config = load(&dir).expect("load v1");
        let slot = config.profiles["Old"].slot(3).expect("slot");
        assert_eq!(slot.image, "C:/x.jpg");
        assert_eq!(slot.face, Face::Image);
        assert_eq!(slot.press.len(), 1, "`actions` became `press`");
        assert!(slot.release.is_empty());
        assert_eq!(config.format, FORMAT);
    }

    #[test]
    fn every_kind_of_face_round_trips() {
        let dir = scratch("faces");
        let mut config = Config::default();
        let mut profile = Profile::empty("Faces");
        profile.policy = Some(Policy::OneInputPerPress);
        profile.rule = Some("Wow.exe".into());
        let faces = [
            Face::Image,
            Face::Icon {
                name: "game/crossed-swords".into(),
                style: IconStyle::Arcane,
                tone: "#e5391f".into(),
            },
            Face::Motion {
                fps: 12,
                fit: Fit::Contain,
            },
            Face::Widget {
                widget: WidgetKind::Text,
                text: "LIVE".into(),
            },
        ];
        for (i, face) in faces.into_iter().enumerate() {
            let mut slot = KeySlot::still(i, "x.png");
            slot.face = face;
            slot.alt = Some(AltFace {
                label: "On".into(),
                face: Face::Image,
                image: "y.png".into(),
            });
            profile.put(slot);
        }
        config
            .profiles
            .insert(profile.name.clone(), profile.clone());
        save(&dir, &config).expect("save");
        assert_eq!(load(&dir).expect("load").profiles["Faces"], profile);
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
