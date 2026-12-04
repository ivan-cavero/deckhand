//! The WoW sync: when the window asks, read the addon's file and bring the profile up to date.
//!
//! The read itself is quick (a few kilobytes of Lua), so it runs on the window thread. Icon
//! downloads are the slow part: they happen on a worker thread, and the window is told when the
//! profile is ready, never blocked waiting for the network.

use std::path::Path;

use streamdock_model::{Face, Fit, KeySlot, Profile, WidgetKind};

use crate::{wow, wow_icons};

/// The profile name the integration writes. A player can rename it afterwards; the integration
/// then creates its own again on the next sync, rather than overwriting a hand-made profile.
pub const PROFILE: &str = "WoW Forever";

/// What the studio found when it looked at the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Available {
    /// No client, or the addon is not installed.
    NoGame,
    /// The addon is installed but the game has not written its file yet.
    NoData,
    /// A file to read.
    Ready,
}

/// The state of the integration, as the settings panel shows it.
#[derive(Debug, Clone)]
pub struct Status {
    pub available: Available,
    /// The client folder, when one was found.
    #[allow(dead_code)] // shown by diagnostics and kept for error messages
    pub root: Option<String>,
    /// The account folder that owns the saved variables.
    pub account: Option<String>,
    /// How many slots the addon has filled, when its file has been read.
    pub filled: usize,
    /// When those slots were last saved from the game.
    pub updated: u64,
}

impl Status {
    fn probe(client: Option<wow::Client>) -> Self {
        let Some(client) = client else {
            return Self {
                available: Available::NoGame,
                root: None,
                account: None,
                filled: 0,
                updated: 0,
            };
        };
        let root = Some(client.root.display().to_string());
        let account = Some(client.account.display().to_string());
        match wow::read(&client) {
            Ok(Some(bridge)) => Self {
                available: Available::Ready,
                root,
                account,
                filled: bridge.slots.len(),
                updated: bridge.updated,
            },
            _ => Self {
                available: Available::NoData,
                root,
                account,
                filled: 0,
                updated: 0,
            },
        }
    }
}

/// Look at the game without reading anything heavy.
#[must_use]
pub fn status() -> Status {
    Status::probe(wow::find_client())
}

/// The profile the integration would write, with faces and no images yet. Used for the preview in
/// Settings and for building the real one, so the two can never disagree about the keys.
#[must_use]
pub fn preview(name: &str) -> Option<Profile> {
    let bridge = wow::find_client().and_then(|client| wow::read(&client).ok().flatten())?;
    Some(wow::profile(&bridge, name))
}

/// Download every icon a bridge needs and that is not in the cache yet. Runs off the UI thread.
/// Returns how many were fetched and the first thing that went wrong, if anything did.
#[must_use]
pub fn fetch_icons() -> (usize, Option<String>) {
    let Some(bridge) = wow::find_client().and_then(|client| wow::read(&client).ok().flatten())
    else {
        return (0, None);
    };
    let mut fetched = 0;
    let mut failure = None;
    for (file_id, name) in wow_icons::missing(&bridge) {
        match wow_icons::download(file_id, &name) {
            Ok(_) => fetched += 1,
            Err(error) => {
                failure = failure.or(Some(error));
            }
        }
    }
    (fetched, failure)
}

/// Build the profile from the current bridge, drawing every face so the daemon can accept it.
///
/// Slots whose icon could not be had fall back to a drawn face, so a missing download never
/// leaves a profile the daemon refuses. Returns `None` when the addon has not saved anything.
#[must_use]
pub fn build(name: &str) -> Option<Profile> {
    let bridge = wow::find_client().and_then(|client| wow::read(&client).ok().flatten())?;
    let mut profile = wow::profile(&bridge, name);
    for slot in &mut profile.keys {
        slot.image = image_for(slot, &bridge);
    }
    Some(profile)
}

fn image_for(slot: &KeySlot, bridge: &wow::Bridge) -> String {
    let Some((index, saved)) = bridge
        .slots
        .iter()
        .find(|(index, _)| *index == slot.logical + 1)
    else {
        return String::new();
    };
    let _ = index;
    let fallback: (&str, streamdock_model::IconStyle, &str) = match &slot.face {
        Face::Icon { name, style, tone } => (name.as_str(), *style, tone.as_str()),
        _ => (
            "game/spell-book",
            streamdock_model::IconStyle::Arcane,
            "#7d3ff5",
        ),
    };
    let file_id = saved.icon.as_u64();
    wow_icons::face_image(file_id, fallback, &slot.label)
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Keep the folder the user picked, so a client in an unusual place is found next time too.
///
/// # Errors
///
/// A message for a person when the folder is not a WoW Forever install.
pub fn use_folder(path: &Path) -> Result<(), String> {
    let folder = if path.file_name().is_some_and(|name| name == "_forever_") {
        path.to_path_buf()
    } else {
        path.join("_forever_")
    };
    if !folder.join("Wow.exe").is_file() {
        return Err(format!(
            "{} is not a WoW Forever folder (no Wow.exe inside).",
            folder.display()
        ));
    }
    std::env::set_var("STREAMDOCK_WOW_DIR", &folder);
    Ok(())
}

/// The addon's files, compiled into the binary so a packaged build can still install it
/// without shipping a folder next to the exe.
const ADDON_FILES: &[(&str, &str)] = &[
    (
        "DeckhandBridge.toc",
        include_str!("../../../addon/DeckhandBridge/DeckhandBridge.toc"),
    ),
    (
        "Core.lua",
        include_str!("../../../addon/DeckhandBridge/Core.lua"),
    ),
    (
        "Bindings.lua",
        include_str!("../../../addon/DeckhandBridge/Bindings.lua"),
    ),
    (
        "UI.lua",
        include_str!("../../../addon/DeckhandBridge/UI.lua"),
    ),
    (
        "Slash.lua",
        include_str!("../../../addon/DeckhandBridge/Slash.lua"),
    ),
    (
        "Compat.lua",
        include_str!("../../../addon/DeckhandBridge/Compat.lua"),
    ),
];

/// Install the bundled addon into the client. Fails when there is no client to install into.
///
/// # Errors
///
/// The reason the copy did not work, worded for a person.
pub fn install_addon() -> Result<String, String> {
    let Some(client) = wow::find_client_game() else {
        return Err(
            "No WoW Forever install was found. Pick the game folder in Settings.".to_owned(),
        );
    };
    let target = client
        .join("Interface")
        .join("AddOns")
        .join("DeckhandBridge");
    std::fs::create_dir_all(&target).map_err(|error| error.to_string())?;
    for (name, body) in ADDON_FILES {
        let path = target.join(name);
        std::fs::write(&path, body).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(format!("Addon installed in {}", target.display()))
}

/// `Face` is not `Clone`-cheap; a slot with no picture is still a valid face once the studio
/// draws it, so the caller never sees an empty path except when drawing failed entirely.
fn _keep_imports(_: Face, _: WidgetKind, _: Fit) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bridge_round_trips_through_a_scratch_client_folder() {
        let dir = std::env::temp_dir().join(format!("deckhand-wow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("_forever_");
        let account = root.join("WTF").join("Account").join("ACC#1");
        std::fs::create_dir_all(root.join("Interface").join("AddOns").join("DeckhandBridge"))
            .expect("addon dir");
        std::fs::write(root.join("Wow.exe"), b"x").expect("exe");
        std::fs::write(
            root.join("Interface")
                .join("AddOns")
                .join("DeckhandBridge")
                .join("DeckhandBridge.toc"),
            b"## Interface: 16001",
        )
        .expect("toc");
        std::fs::create_dir_all(account.join("SavedVariables")).expect("saved");
        std::fs::write(
            account.join("SavedVariables").join("DeckhandBridge.lua"),
            r#"DeckhandBridgeDB = { ["interface"] = 16001, ["mod"] = 1, ["slots"] = {
                ["slot2"] = { ["kind"] = "spell", ["id"] = 133, ["name"] = "Fireball",
                ["icon"] = 135812, ["spellID"] = 133 } } }"#,
        )
        .expect("saved file");
        let _guard = crate::WOW_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY of the env change: the lock keeps every WoW test out of it at the same time.
        unsafe { std::env::set_var("STREAMDOCK_WOW_DIR", &root) };
        let client = wow::find_client().expect("client");
        assert_eq!(client.root, root);
        let bridge = wow::read(&client).expect("read").expect("bridge");
        assert_eq!(bridge.slots.len(), 1);
        assert_eq!(bridge.slots[0].1.name, "Fireball");
        assert_eq!(
            wow::save_path(&client),
            account.join("SavedVariables").join("DeckhandBridge.lua")
        );
    }

    /// The packaged build has no addon folder next to the exe: the files come from the
    /// binary. Installing must therefore write the whole addon where the game reads it.
    #[test]
    fn the_embedded_addon_is_written_into_the_client() {
        let dir = std::env::temp_dir().join(format!("deckhand-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("_forever_");
        std::fs::create_dir_all(root.join("Interface").join("AddOns")).expect("addons");
        std::fs::write(root.join("Wow.exe"), b"x").expect("exe");
        let _guard = crate::WOW_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY of the env change: the lock keeps every WoW test out of it at the same time.
        unsafe { std::env::set_var("STREAMDOCK_WOW_DIR", &root) };
        let installed = install_addon().expect("install");
        assert_eq!(ADDON_FILES.len(), 6);
        let target = root.join("Interface").join("AddOns").join("DeckhandBridge");
        for (name, body) in ADDON_FILES {
            let written = std::fs::read_to_string(target.join(name)).expect(name);
            assert_eq!(&written, body, "{name} was not written whole");
        }
        let toc = std::fs::read_to_string(target.join("DeckhandBridge.toc")).expect("toc");
        assert!(toc.contains("SavedVariables: DeckhandBridgeDB"), "{toc}");
        let core = std::fs::read_to_string(target.join("Core.lua")).expect("core");
        assert!(
            core.contains("DeckhandBridgeAPI"),
            "the API table is missing"
        );
        assert!(installed.contains("DeckhandBridge"), "{installed}");
    }

    /// Runs the real addon against a stand-in client (`addon/test/client.lua`) and
    /// checks what it does: the drop payloads it stores, the attributes it puts on the
    /// secure buttons, the key bindings it claims, and the shape of the file the game
    /// writes for us. Lua is compiled into the test binary, so this needs no game and
    /// no interpreter on the machine.
    #[test]
    fn the_addon_works_against_a_stand_in_client() {
        let lua = mlua::Lua::new();
        lua.load(include_str!("../../../addon/test/client.lua"))
            .set_name("client.lua")
            .exec()
            .expect("the stand-in client loads");
        for (name, body) in ADDON_FILES {
            lua.globals()
                .set(format!("__SRC_{name}"), *body)
                .expect("addon source");
        }
        let outcome = lua
            .load(include_str!("../../../addon/test/addon-test.lua"))
            .set_name("addon-test.lua")
            .eval::<mlua::Table>()
            .expect("the addon runs against the stand-in client");

        let results = outcome.get::<mlua::Table>("results").expect("results");
        let mut failures = Vec::new();
        for pair in results.pairs::<mlua::Value, mlua::Table>() {
            let (_, result) = pair.expect("a result");
            let name = result.get::<String>("name").expect("name");
            let ok = result.get::<bool>("ok").expect("ok");
            if !ok {
                let detail = result.get::<String>("detail").unwrap_or_default();
                failures.push(format!("{name} [{detail}]"));
            }
        }

        let saved = outcome.get::<String>("savedFile").expect("saved file");
        let bridge = wow::parse(&saved).expect("the file the game writes is readable");
        assert_eq!(bridge.slots.len(), 3, "the addon saved three slots");
        assert_eq!(bridge.slots[0].1.kind, "spell");
        assert_eq!(bridge.slots[1].1.kind, "macro");
        assert_eq!(bridge.slots[2].1.item_id, Some(5));

        assert!(
            failures.is_empty(),
            "{} addon check(s) failed:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
