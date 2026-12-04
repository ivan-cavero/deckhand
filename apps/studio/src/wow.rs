//! The WoW Forever half: reading what the Deckhand Bridge addon saved, and turning it into a
//! profile.
//!
//! The addon keeps its slots in `WTF\SavedVariables\DeckhandBridge.lua`, which WoW writes as a
//! plain Lua table on `/reload` or logout. This module finds the client, finds that file, reads
//! the table without running Lua, and maps each slot to the key the addon has bound to it.
//!
//! Everything here is pure but for finding the file: paths in, data out, so the parser is
//! tested without a game installed.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use streamdock_actions::{Action, Modifier};
use streamdock_model::{Face, IconStyle, KeySlot, Policy, Profile};

/// Size of the deck's main key grid. The addon mirrors it.
pub const SLOTS: usize = 15;
/// Name the addon writes its file under.
pub const ADDON: &str = "DeckhandBridge";
/// The addon's own folder name inside the game.
const ADDON_DIR: &str = "DeckhandBridge";

/// One slot as the addon stored it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// `spell`, `item` or `macro`.
    pub kind: String,
    /// Spell id, item id or macro index.
    pub id: u64,
    pub name: String,
    /// Icon as the game returns it: usually a fileID, sometimes a path.
    pub icon: Value,
    pub spell_id: Option<u64>,
    pub item_id: Option<u64>,
    pub label: String,
    pub body: String,
}

/// Everything the addon wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bridge {
    pub interface: u64,
    pub updated: u64,
    pub slots: Vec<(usize, Slot)>,
}

/// Where a WoW Forever install keeps its addon data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    /// The `_forever_` folder.
    pub root: PathBuf,
    /// `WTF\Account\<account>`.
    pub account: PathBuf,
}

/// The slot number a saved-variable key names, if it names one.
fn slot_index(key: &str) -> Option<usize> {
    let digits = key.strip_prefix("slot")?;
    let index: usize = digits.parse().ok()?;
    (1..=SLOTS).contains(&index).then_some(index)
}

/// The key a slot is driven by: Ctrl+Alt+F1..F12, then Ctrl+Shift+F1..F3 for the
/// last three, because the game has no F13-F24. The addon uses the same pairs.
const KEY_SPACE: usize = 12;

#[must_use]
pub fn binding(index: usize) -> (String, Vec<Modifier>) {
    if index <= KEY_SPACE {
        (format!("f{index}"), vec![Modifier::Control, Modifier::Alt])
    } else {
        (
            format!("f{}", index - KEY_SPACE),
            vec![Modifier::Control, Modifier::Shift],
        )
    }
}

/// The label a profile key shows: the addon's own label, or the name cut to the ten
/// characters the editor expects.
fn label(slot: &Slot) -> String {
    let candidate = if slot.label.is_empty() {
        &slot.name
    } else {
        &slot.label
    };
    candidate.chars().take(10).collect()
}

/// A tone per kind, so a slot that falls back to a drawn icon is not all one colour.
fn tone(slot: &Slot) -> &'static str {
    match slot.kind.as_str() {
        "spell" => "#7d3ff5",
        "item" => "#2f6b4f",
        "macro" => "#b8860b",
        _ => "#5e5a50",
    }
}

/// The face for a slot: the game's own icon when it was recorded, the nearest procedural one
/// when it was not. Either way the studio bakes it before the profile reaches the daemon.
fn face(slot: &Slot) -> Face {
    if slot.icon.as_u64().is_some() || slot.icon.as_str().is_some_and(|text| !text.is_empty()) {
        return Face::Image;
    }
    Face::Icon {
        name: match slot.kind.as_str() {
            "item" => "game/backpack",
            "macro" => "game/scroll-unfurled",
            _ => "game/spell-book",
        }
        .to_owned(),
        style: IconStyle::Arcane,
        tone: tone(slot).to_owned(),
    }
}

/// A profile the studio can send, before the icon files exist.
///
/// The image path is left empty on purpose: the studio fills it when it bakes the face, and the
/// daemon refuses a slot whose picture is missing.
#[must_use]
pub fn profile(bridge: &Bridge, name: &str) -> Profile {
    let mut profile = Profile::empty(name);
    profile.brightness = 70;
    profile.rule = Some("Wow.exe".to_owned());
    profile.policy = Some(Policy::OneInputPerPress);
    for (index, slot) in &bridge.slots {
        let (key, modifiers) = binding(*index);
        profile.put(KeySlot {
            logical: index - 1,
            label: label(slot),
            face: face(slot),
            image: String::new(),
            alt: None,
            press: vec![Action::Hotkey {
                key,
                modifiers,
                repeat: 1,
            }],
            release: Vec::new(),
        });
    }
    profile
}

/// The account folders under a `WTF` directory, newest first.
fn accounts(wtf: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(wtf.join("Account")) else {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let time = entry.metadata().ok()?.modified().ok()?;
            Some((time, entry.path()))
        })
        .collect();
    found.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    found.into_iter().map(|(_, path)| path).collect()
}

/// Find the install and the account that has the addon installed.
///
/// `STREAMDOCK_WOW_DIR` names a folder to use instead of looking, which is how the tests and a
/// second install are kept apart.
#[must_use]
pub fn find_client() -> Option<Client> {
    if let Some(dir) = std::env::var_os("STREAMDOCK_WOW_DIR") {
        return from_root(PathBuf::from(dir));
    }
    candidate_roots().into_iter().find_map(from_root)
}

fn candidate_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(var) {
            let candidate = PathBuf::from(base)
                .join("World of Warcraft")
                .join("_forever_");
            if candidate.is_dir() {
                roots.push(candidate);
            }
        }
    }
    for drive in ["C", "D", "E", "F"] {
        for folder in ["World of Warcraft", "Games", "Blizzard"] {
            let candidate = PathBuf::from(format!("{drive}:\\"))
                .join(folder)
                .join("_forever_");
            if candidate.is_dir() && !roots.contains(&candidate) {
                roots.push(candidate);
            }
        }
    }
    roots
}

fn from_root(root: PathBuf) -> Option<Client> {
    if !root.join("Wow.exe").is_file() {
        return None;
    }
    let installed = root.join("Interface").join("AddOns").join(ADDON_DIR);
    if !installed.join(format!("{ADDON_DIR}.toc")).is_file() {
        return None;
    }
    let account = accounts(&root.join("WTF")).into_iter().find(|account| {
        account
            .join("SavedVariables")
            .join(format!("{ADDON}.lua"))
            .is_file()
    })?;
    Some(Client { root, account })
}

/// The install folder, even before the game has written the addon's file (for installing it).
#[must_use]
pub fn find_client_game() -> Option<PathBuf> {
    let root = if let Some(dir) = std::env::var_os("STREAMDOCK_WOW_DIR") {
        PathBuf::from(dir)
    } else {
        candidate_roots().into_iter().next()?
    };
    root.join("Wow.exe").is_file().then_some(root)
}

/// The addon's file for a client, if the game has written it at least once.
#[must_use]
pub fn save_path(client: &Client) -> PathBuf {
    client
        .account
        .join("SavedVariables")
        .join(format!("{ADDON}.lua"))
}

/// Read the addon's file. `Ok(None)` means the game has not written it yet, which is not an error.
///
/// # Errors
///
/// The IO error when the file exists but cannot be read.
pub fn read(client: &Client) -> std::io::Result<Option<Bridge>> {
    let path = save_path(client);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(parse(&text))
}

/// Read the `DeckhandBridgeDB` table out of a saved variables file.
///
/// The game writes Lua, not JSON. Rather than embedding a Lua interpreter, this accepts the one
/// spelling the game produces for plain data (quoted keys, strings, numbers, nested tables) and
/// refuses anything else, so a hand-edited file with code in it is unreadable instead of being
/// half-understood. The file contains no executable data when the game wrote it.
#[must_use]
pub fn parse(text: &str) -> Option<Bridge> {
    let table = table_after(text, "DeckhandBridgeDB")?;
    let object = lua_value(&table)?.as_object()?.clone();
    let slots = object.get("slots")?.as_object()?;

    let mut out = Vec::new();
    for (key, entry) in slots {
        let Some(index) = slot_index(key) else {
            continue;
        };
        let Some(slot) = read_slot(entry) else {
            continue;
        };
        out.push((index, slot));
    }
    out.sort_by_key(|(index, _)| *index);

    Some(Bridge {
        interface: number(object.get("interface")).unwrap_or(0),
        updated: number(object.get("updated")).unwrap_or(0),
        slots: out,
    })
}

fn number(value: Option<&Value>) -> Option<u64> {
    value.and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_f64().map(|float| float.max(0.0) as u64))
    })
}

fn read_slot(value: &Value) -> Option<Slot> {
    let object = value.as_object()?;
    let kind = object.get("kind")?.as_str()?.to_owned();
    if !matches!(kind.as_str(), "spell" | "item" | "macro") {
        return None;
    }
    Some(Slot {
        spell_id: number(object.get("spellID")),
        item_id: number(object.get("itemID")),
        id: number(object.get("id"))?,
        name: text_of(object, "name"),
        label: text_of(object, "label"),
        body: text_of(object, "body"),
        icon: object.get("icon").cloned().unwrap_or(Value::Null),
        kind,
    })
}

fn text_of(object: &Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Text inside the first `NAME = { ... }` assignment, braces included.
fn table_after(text: &str, name: &str) -> Option<String> {
    let start = text.find(name)?;
    let open = text[start..].find('{')? + start;
    let mut depth = 0_i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (offset, ch) in text[open..].char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(text[open..=open + offset].to_owned());
                }
            }
            _ => {}
        }
    }
    None
}

/// A small reader for the Lua subset WoW writes for saved variables.
struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self { rest: text }
    }

    fn skip(&mut self) {
        loop {
            self.rest = self.rest.trim_start();
            if let Some(after) = self.rest.strip_prefix("--") {
                self.rest = after.find('\n').map_or("", |newline| &after[newline..]);
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn value(&mut self) -> Option<Value> {
        self.skip();
        if self.eat("{") {
            return self.table();
        }
        if self.eat("[[") {
            let end = self.rest.find("]]")?;
            let text = self.rest[..end].to_owned();
            self.rest = &self.rest[end + 2..];
            return Some(Value::String(text));
        }
        let first = self.rest.chars().next()?;
        if first == '"' || first == '\'' {
            return self.string(first);
        }
        self.atom()
    }

    fn string(&mut self, quote: char) -> Option<Value> {
        self.rest = self.rest.strip_prefix(quote)?;
        let mut out = String::new();
        let mut chars = self.rest.char_indices();
        while let Some((offset, ch)) = chars.next() {
            if ch == quote {
                self.rest = &self.rest[offset + ch.len_utf8()..];
                return Some(Value::String(out));
            }
            if ch == '\\' {
                let (_, escaped) = chars.next()?;
                out.push(match escaped {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
            } else {
                out.push(ch);
            }
        }
        None
    }

    fn atom(&mut self) -> Option<Value> {
        let end = self
            .rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_')))
            .unwrap_or(self.rest.len());
        if end == 0 {
            return None;
        }
        let token = &self.rest[..end];
        self.rest = &self.rest[end..];
        match token {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            "nil" => Some(Value::Null),
            _ => token
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| token.parse::<f64>().map(Value::from))
                .ok(),
        }
    }

    fn table(&mut self) -> Option<Value> {
        let mut map = Map::new();
        loop {
            self.skip();
            if self.eat("}") {
                return Some(Value::Object(map));
            }
            let save = self.rest;
            // `["key"] = value` and `key = value` are both how the game writes a table.
            let key = if self.eat("[") {
                let key = self.value()?;
                if !self.eat("]") {
                    return None;
                }
                Some(key)
            } else {
                self.atom()
            };
            let matched = match key {
                Some(Value::String(name)) if self.eat("=") => {
                    let entry = self.value()?;
                    map.insert(name, entry);
                    true
                }
                Some(Value::Number(_)) if self.eat("=") => {
                    self.value()?;
                    true
                }
                _ => {
                    self.rest = save;
                    self.value()?;
                    true
                }
            };
            if !matched {
                return None;
            }
            self.eat(",");
        }
    }
}

fn lua_value(text: &str) -> Option<Value> {
    Reader::new(text).value()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"
DeckhandBridgeDB = {
	["interface"] = 16001,
	["mod"] = 1,
	["updated"] = 1764781200,
	["version"] = 1,
	["slots"] = {
		["slot1"] = {
			["kind"] = "spell",
			["id"] = 133,
			["name"] = "Fireball",
			["icon"] = 135812,
			["label"] = "Fireball",
			["spellID"] = 133,
		},
		["slot3"] = {
			["kind"] = "macro",
			["id"] = 2,
			["name"] = "Pull",
			["icon"] = 134400,
			["body"] = "/cast Charge",
			["label"] = "Pull",
		},
		["slot12"] = {
			["kind"] = "item",
			["id"] = 13446,
			["name"] = "Major Healing Potion",
			["icon"] = 134831,
			["itemID"] = 13446,
		},
	},
}
"#;

    /// Exactly what the game writes for the addon's own table, produced by running the
    /// addon against a stand-in client: quoted keys, tabs, trailing commas, no spaces.
    /// This is the contract between `addon/DeckhandBridge` and this reader.
    #[test]
    fn the_games_writer_output_is_read() {
        const WRITTEN: &str = r#"	DeckhandBridgeDB = {
		["interface"] = 16001,
		["slots"] = {
			["slot1"] = {
				["icon"] = 135812,
				["id"] = 133,
				["kind"] = "spell",
				["label"] = "Fireball",
				["name"] = "Fireball",
				["spellID"] = 133,
			},
			["slot7"] = {
				["body"] = "/cast Charge",
				["icon"] = 134400,
				["id"] = 3,
				["kind"] = "macro",
				["label"] = "Pull",
				["name"] = "Pull",
			},
			["slot8"] = {
				["icon"] = 134400,
				["id"] = 5,
				["itemID"] = 5,
				["kind"] = "item",
				["label"] = "Healthst",
				["name"] = "Healthstone|r",
			},
		},
		["updated"] = 1764781200,
		["version"] = 1,
	}
"#;
        let bridge = parse(WRITTEN).expect("the game's own output is readable");
        assert_eq!(bridge.interface, 16001);
        assert_eq!(bridge.slots.len(), 3);
        assert_eq!(bridge.slots[0].0, 1);
        assert_eq!(bridge.slots[0].1.name, "Fireball");
        assert_eq!(bridge.slots[0].1.spell_id, Some(133));
        assert_eq!(bridge.slots[1].1.body, "/cast Charge");
        assert_eq!(bridge.slots[2].1.item_id, Some(5));
    }

    #[test]
    fn the_games_own_spelling_is_read() {
        let bridge = parse(SAVED).expect("parsed");
        assert_eq!(bridge.interface, 16001);
        assert_eq!(bridge.updated, 1764781200);
        assert_eq!(bridge.slots.len(), 3);
        let (index, fireball) = &bridge.slots[0];
        assert_eq!(*index, 1);
        assert_eq!(fireball.kind, "spell");
        assert_eq!(fireball.name, "Fireball");
        assert_eq!(fireball.spell_id, Some(133));
        assert_eq!(fireball.icon.as_u64(), Some(135812));
    }

    #[test]
    fn the_three_kinds_become_one_input_each() {
        let bridge = parse(SAVED).expect("parsed");
        let profile = profile(&bridge, "WoW Forever");
        assert_eq!(profile.policy, Some(Policy::OneInputPerPress));
        assert_eq!(profile.rule.as_deref(), Some("Wow.exe"));
        assert_eq!(profile.keys.len(), 3);
        let first = profile.slot(0).expect("slot 1");
        assert_eq!(first.press.len(), 1);
        assert!(matches!(
            &first.press[0],
            Action::Hotkey { key, modifiers, repeat: 1 }
                if key == "f1" && modifiers.contains(&Modifier::Control)
        ));
        assert_eq!(
            profile.slot(11).map(|slot| slot.label.clone()),
            Some("Major Heal".to_owned())
        );
    }

    #[test]
    fn the_last_slots_reuse_f1_to_f3() {
        assert_eq!(binding(13).0, "f1");
        assert_eq!(binding(14).0, "f2");
        assert_eq!(binding(15).1, vec![Modifier::Control, Modifier::Shift]);
        assert_eq!(binding(11).0, "f11");
        assert_eq!(binding(12).1, vec![Modifier::Control, Modifier::Alt]);
    }

    #[test]
    fn another_addons_table_is_not_mistaken_for_ours() {
        let other = "OtherAddonDB = { [\"slots\"] = { [\"slot1\"] = {} } }";
        assert!(parse(other).is_none());
    }

    #[test]
    fn a_hand_edited_file_with_code_is_refused() {
        let hostile = r#"DeckhandBridgeDB = { ["slots"] = os.execute("whoami") }"#;
        assert!(parse(hostile).is_none());
    }

    #[test]
    fn braces_and_quotes_inside_text_do_not_break_the_reader() {
        let text = r#"DeckhandBridgeDB = { ["interface"] = 1, ["slots"] = {
	["slot2"] = { ["kind"] = "macro", ["id"] = 9, ["name"] = "O'Brien", ["body"] = "/cast \"x\" { }" }
} }"#;
        let bridge = parse(text).expect("parsed");
        assert_eq!(bridge.slots.len(), 1);
        assert_eq!(bridge.slots[0].1.body, "/cast \"x\" { }");
    }

    #[test]
    fn an_empty_bridge_is_a_profile_with_no_keys() {
        let text = r#"DeckhandBridgeDB = { ["interface"] = 16001, ["mod"] = 2, ["slots"] = {} }"#;
        let bridge = parse(text).expect("parsed");
        assert!(bridge.slots.is_empty());
        let profile = profile(&bridge, "Empty");
        assert!(profile.keys.is_empty());
        assert_eq!(profile.policy, Some(Policy::OneInputPerPress));
    }
}
