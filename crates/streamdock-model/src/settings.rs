//! What the window remembers between runs: theme, size, last view. Not profile data.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "ui.json";

/// Window and appearance settings.
#[allow(clippy::struct_excessive_bools)] // independent on/off choices, not a state machine
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiSettings {
    /// Night theme.
    pub dark: bool,
    /// Last window size in logical pixels.
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    /// Icon pack last used in the picker.
    pub pack: usize,
    /// The window's X hides it in the tray instead of quitting.
    pub close_to_tray: bool,
    /// First-run set-up (start-up at sign-in) has been offered once.
    pub setup_done: bool,
    /// Watch the World of Warcraft Forever `DeckhandBridge` addon and download its icons.
    pub wow_bridge: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            dark: false,
            width: 1360.0,
            height: 860.0,
            maximized: false,
            pack: 0,
            close_to_tray: true,
            setup_done: false,
            wow_bridge: false,
        }
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Read the settings; a missing or unreadable file gives the defaults.
#[must_use]
pub fn load(dir: &Path) -> UiSettings {
    fs::read_to_string(path(dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Write the settings atomically.
///
/// # Errors
///
/// The IO error from writing.
pub fn save(dir: &Path, settings: &UiSettings) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let temp = path(dir).with_extension("json.tmp");
    let text = serde_json::to_string_pretty(settings)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    fs::write(&temp, text)?;
    fs::rename(&temp, path(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart_and_unknown_files_give_defaults() {
        let dir = std::env::temp_dir().join(format!("streamdock-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), UiSettings::default());
        let wanted = UiSettings {
            dark: true,
            width: 1200.0,
            height: 800.0,
            maximized: true,
            pack: 2,
            close_to_tray: false,
            setup_done: true,
            wow_bridge: true,
        };
        save(&dir, &wanted).expect("save");
        assert_eq!(load(&dir), wanted);
        fs::write(path(&dir), "not json").expect("junk");
        assert_eq!(load(&dir), UiSettings::default());
    }
}
