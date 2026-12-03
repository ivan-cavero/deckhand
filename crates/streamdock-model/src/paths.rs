//! Where the app keeps its files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Directory name under the platform config root.
const APP_DIR: &str = "StreamDockStudio";
/// Directory the Tauri build used, so an existing config is not lost.
const LEGACY_DIR: &str = "com.streamdock.studio";

/// The config directory: `%APPDATA%\StreamDockStudio` on Windows,
/// `$XDG_CONFIG_HOME/streamdock-studio` (or `~/.config/...`) elsewhere.
///
/// `STREAMDOCK_CONFIG_DIR` overrides it, which is how tests and a second
/// profile of the app avoid touching the real one.
///
/// `None` when the platform gives no home to anchor on.
#[must_use]
pub fn default_config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("STREAMDOCK_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    config_root().map(|root| {
        root.join(if cfg!(windows) {
            APP_DIR
        } else {
            "streamdock-studio"
        })
    })
}

/// Where imported images, animations and baked faces are kept: `<config>/assets`.
#[must_use]
pub fn assets_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("assets")
}

fn config_root() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}

/// Copy a config written by the Tauri build into `target`, once.
///
/// Does nothing when `target` already has a config or there is nothing to
/// migrate. Returns whether a migration happened. The old directory is left
/// alone: this never deletes user data.
///
/// # Errors
///
/// Returns the IO error if the copy fails part-way.
pub fn migrate_legacy(target: &Path) -> io::Result<bool> {
    let Some(root) = target.parent() else {
        return Ok(false);
    };
    let legacy = root.join(LEGACY_DIR);
    if target.join("config.json").exists() || !legacy.join("config.json").exists() {
        return Ok(false);
    }
    copy_dir(&legacy, target)?;
    Ok(true)
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let destination = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &destination)?;
        } else {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("streamdock-paths-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn a_legacy_config_is_copied_once_and_left_in_place() {
        let root = scratch("legacy");
        let legacy = root.join(LEGACY_DIR);
        fs::create_dir_all(legacy.join("images")).expect("legacy dir");
        fs::write(legacy.join("config.json"), "{}").expect("config");
        fs::write(legacy.join("images").join("a.png"), "x").expect("image");

        let target = root.join(APP_DIR);
        assert!(migrate_legacy(&target).expect("migrate"));
        assert!(target.join("config.json").exists());
        assert!(target.join("images").join("a.png").exists());
        assert!(legacy.join("config.json").exists(), "the source is kept");
        assert!(
            !migrate_legacy(&target).expect("again"),
            "second run is a no-op"
        );
    }

    #[test]
    fn nothing_to_migrate_is_not_an_error() {
        let root = scratch("empty");
        assert!(!migrate_legacy(&root.join(APP_DIR)).expect("no legacy"));
    }
}
