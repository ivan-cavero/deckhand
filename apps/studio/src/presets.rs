//! Profiles that ship with the app. They are ordinary profiles: adding one copies it into the
//! user's config, draws its icon faces, and from then on it is theirs to change.

use streamdock_model::{
    Action, AltFace, Face, IconStyle, KeySlot, MediaKey, Modifier, Policy, Profile, WidgetKind,
};

use crate::{assets, ui};

pub struct Preset {
    pub name: &'static str,
    pub blurb: &'static str,
    /// Index into the library's categories.
    pub cat: usize,
    pub profile: Profile,
}

fn hot(key: &str, mods: &[Modifier]) -> Action {
    Action::Hotkey {
        key: key.to_owned(),
        modifiers: mods.to_vec(),
        repeat: 1,
    }
}

const C: Modifier = Modifier::Control;
const A: Modifier = Modifier::Alt;
const S: Modifier = Modifier::Shift;

fn icon(
    logical: usize,
    name: &str,
    style: IconStyle,
    tone: &str,
    label: &str,
    press: Vec<Action>,
) -> KeySlot {
    KeySlot {
        logical,
        label: label.to_owned(),
        face: Face::Icon {
            name: name.to_owned(),
            style,
            tone: tone.to_owned(),
        },
        image: String::new(),
        alt: None,
        press,
        release: Vec::new(),
    }
}

fn widget(logical: usize, kind: WidgetKind, text: &str, label: &str) -> KeySlot {
    KeySlot {
        logical,
        label: label.to_owned(),
        face: Face::Widget {
            widget: kind,
            text: text.to_owned(),
        },
        image: String::new(),
        alt: None,
        press: Vec::new(),
        release: Vec::new(),
    }
}

fn toggled(mut slot: KeySlot, name: &str, tone: &str, label: &str) -> KeySlot {
    let style = match &slot.face {
        Face::Icon { style, .. } => *style,
        _ => IconStyle::Plain,
    };
    slot.alt = Some(AltFace {
        label: label.to_owned(),
        face: Face::Icon {
            name: name.to_owned(),
            style,
            tone: tone.to_owned(),
        },
        image: String::new(),
    });
    slot
}

fn held(mut slot: KeySlot, key: &str, mods: &[Modifier]) -> KeySlot {
    slot.press = vec![Action::KeyDown {
        key: key.to_owned(),
        modifiers: mods.to_vec(),
    }];
    slot.release = vec![Action::KeyUp {
        key: key.to_owned(),
        modifiers: mods.to_vec(),
    }];
    slot
}

fn profile(name: &str, rule: Option<&str>, policy: Option<Policy>, keys: Vec<KeySlot>) -> Profile {
    let mut p = Profile::empty(name);
    p.rule = rule.map(str::to_owned);
    p.policy = policy;
    for k in keys {
        p.put(k);
    }
    p
}

const BLUE: &str = "#1f4fd8";
const RED: &str = "#e5391f";
const GREEN: &str = "#2f6b4f";
const INK: &str = "#1b1a17";
const SAND: &str = "#d9c9a3";
const IVORY: &str = "#f2eee3";
const GOLD: &str = "#e8a317";
const VIOLET: &str = "#8a3ffc";
const OLIVE: &str = "#e8a317";

pub fn all() -> Vec<Preset> {
    use IconStyle::{Arcane, Plain, Tactical};
    vec![
        Preset {
            name: "Streaming",
            blurb: "Scenes, record and mute for OBS: set the same shortcuts in OBS.",
            cat: 1,
            profile: profile("Streaming", Some("obs64.exe"), None, vec![
                icon(0, "layers", Plain, BLUE, "Scene 1", vec![hot("1", &[C, A])]),
                icon(1, "layers", Plain, BLUE, "Scene 2", vec![hot("2", &[C, A])]),
                icon(2, "layers", Plain, BLUE, "Scene 3", vec![hot("3", &[C, A])]),
                icon(3, "circle-dot", Plain, RED, "Record", vec![hot("r", &[C, A])]),
                toggled(icon(4, "mic", Plain, INK, "Mic", vec![hot("m", &[C, A])]), "mic-off", RED, "Muted"),
                icon(5, "video", Plain, GREEN, "Camera", vec![hot("c", &[C, A])]),
                icon(6, "scissors", Plain, SAND, "Clip", vec![hot("k", &[C, A])]),
                icon(7, "message-square", Plain, IVORY, "Chat", vec![Action::Url { url: "https://example.com/".into() }]),
                icon(8, "play", Plain, INK, "Music", vec![Action::Media { key: MediaKey::PlayPause }]),
                icon(9, "volume-2", Plain, GREEN, "Volume", vec![Action::Media { key: MediaKey::VolumeUp }]),
                widget(15, WidgetKind::Clock, "", "Clock"),
                widget(16, WidgetKind::Date, "", "Date"),
                widget(17, WidgetKind::Text, "LIVE", "Live"),
            ]),
        },
        Preset {
            name: "WoW Raid",
            blurb: "Fantasy-style ability keys. One key sends one keybind; macros stay in the game.",
            cat: 2,
            profile: profile("WoW Raid", Some("Wow.exe"), Some(Policy::OneInputPerPress), vec![
                icon(0, "game/crossed-swords", Arcane, RED, "Pull", vec![hot("f1", &[])]),
                icon(1, "game/health-potion", Arcane, GREEN, "Potion", vec![hot("f2", &[])]),
                icon(2, "game/healing-shield", Arcane, BLUE, "Defensive", vec![hot("f3", &[])]),
                icon(3, "game/targeting", Arcane, GOLD, "Focus", vec![hot("f4", &[])]),
                icon(4, "game/skull-crossed-bones", Arcane, INK, "Mark", vec![hot("f5", &[])]),
                icon(5, "game/fire-spell-cast", Arcane, RED, "Burst", vec![hot("f6", &[])]),
                icon(6, "game/healing", Arcane, GREEN, "Heal", vec![hot("f7", &[])]),
                icon(7, "game/scroll-unfurled", Arcane, SAND, "Macro", vec![hot("f8", &[])]),
                icon(8, "game/horse-head", Arcane, GOLD, "Mount", vec![hot("f9", &[])]),
                icon(9, "game/backpack", Arcane, INK, "Bags", vec![hot("f10", &[])]),
                icon(10, "game/treasure-map", Arcane, SAND, "Map", vec![hot("f11", &[])]),
                icon(11, "game/teleport", Arcane, BLUE, "Hearth", vec![hot("f12", &[])]),
                icon(12, "game/hunting-horn", Arcane, GOLD, "Call", vec![hot("f1", &[S])]),
                icon(13, "game/ice-spell-cast", Arcane, BLUE, "Frost", vec![hot("f2", &[S])]),
                icon(14, "game/wolf-head", Arcane, VIOLET, "Pet", vec![hot("f3", &[S])]),
                widget(15, WidgetKind::Clock, "", "Clock"),
                widget(17, WidgetKind::Text, "RAID", "Raid"),
            ]),
        },
        Preset {
            name: "WARDOGS",
            blurb: "Tactical keys for the game's default binds. Set the game's executable in Profile settings.",
            cat: 2,
            profile: profile("WARDOGS", None, Some(Policy::OneInputPerPress), vec![
                held(icon(0, "game/pocket-radio", Tactical, OLIVE, "Squad", vec![]), "j", &[]),
                held(icon(1, "game/megaphone", Tactical, OLIVE, "Nearby", vec![]), "k", &[]),
                icon(2, "mic", Tactical, OLIVE, "Voice", vec![hot("u", &[])]),
                icon(3, "hand", Tactical, OLIVE, "Interact", vec![hot("f", &[])]),
                icon(4, "game/plain-dagger", Tactical, RED, "Melee", vec![hot("v", &[])]),
                icon(5, "message-square", Tactical, OLIVE, "Chat", vec![hot("enter", &[])]),
                icon(6, "game/coins", Tactical, OLIVE, "Tip", vec![hot("f1", &[])]),
                icon(7, "game/binoculars", Tactical, OLIVE, "Spot", vec![]),
                icon(8, "game/helicopter", Tactical, OLIVE, "Heli", vec![]),
                icon(9, "game/grenade", Tactical, RED, "Grenade", vec![]),
                icon(10, "game/medicines", Tactical, GREEN, "Medic", vec![]),
                icon(11, "game/radar-sweep", Tactical, OLIVE, "Radar", vec![]),
                widget(15, WidgetKind::Clock, "", "Clock"),
                widget(17, WidgetKind::Text, "SQUAD", "Squad"),
            ]),
        },
        Preset {
            name: "Discord",
            blurb: "Mute, deafen, talk, camera. Set the same shortcuts under Discord > Keybinds.",
            cat: 6,
            profile: profile("Discord", Some("Discord.exe"), None, vec![
                toggled(icon(0, "mic", Plain, IVORY, "Mute", vec![hot("m", &[C, S])]), "mic-off", RED, "Muted"),
                toggled(icon(1, "headphones", Plain, IVORY, "Deafen", vec![hot("d", &[C, S])]), "headphone-off", RED, "Deafened"),
                held(icon(2, "radio", Plain, BLUE, "Talk", vec![]), "t", &[C, A]),
                toggled(icon(3, "video", Plain, IVORY, "Camera", vec![hot("v", &[C, A])]), "video-off", INK, "Cam off"),
                icon(4, "screen-share", Plain, GREEN, "Share", vec![hot("s", &[C, A])]),
                icon(5, "phone-off", Plain, RED, "Leave", vec![hot("l", &[C, A])]),
                icon(6, "volume-x", Plain, INK, "Quiet", vec![hot("m", &[C, S]), Action::Wait { millis: 100 }, hot("m", &[C, A])]),
                widget(15, WidgetKind::Clock, "", "Clock"),
            ]),
        },
        Preset {
            name: "Dev",
            blurb: "Terminal, git, debug and build for an editor with the usual shortcuts.",
            cat: 3,
            profile: profile("Dev", Some("Code.exe"), None, vec![
                icon(0, "square-terminal", Plain, INK, "Terminal", vec![hot("2", &[C])]),
                icon(1, "git-branch", Plain, BLUE, "Source", vec![hot("g", &[C, S])]),
                icon(2, "bug", Plain, RED, "Debug", vec![hot("f5", &[])]),
                icon(3, "play", Plain, GREEN, "Run", vec![hot("f5", &[C])]),
                icon(4, "package", Plain, SAND, "Build", vec![hot("b", &[C, S])]),
                icon(5, "search", Plain, IVORY, "Search", vec![hot("f", &[C, S])]),
                widget(15, WidgetKind::Clock, "", "Clock"),
            ]),
        },
        Preset {
            name: "Desktop",
            blurb: "Files, browser, notes, media and volume.",
            cat: 5,
            profile: profile("Desktop", None, None, vec![
                icon(0, "folder", Plain, SAND, "Files", vec![Action::Launch { path: "explorer.exe".into(), arguments: vec![] }]),
                icon(1, "globe", Plain, BLUE, "Browser", vec![Action::Url { url: "https://www.example.com/".into() }]),
                icon(2, "type", Plain, IVORY, "Notes", vec![Action::Launch { path: "notepad.exe".into(), arguments: vec![] }]),
                icon(3, "play", Plain, INK, "Music", vec![Action::Media { key: MediaKey::PlayPause }]),
                icon(4, "volume-2", Plain, GREEN, "Volume", vec![Action::Media { key: MediaKey::VolumeUp }]),
                icon(5, "volume-x", Plain, RED, "Mute", vec![Action::Media { key: MediaKey::Mute }]),
                widget(15, WidgetKind::Clock, "", "Clock"),
                widget(16, WidgetKind::Date, "", "Date"),
            ]),
        },
        Preset {
            name: "Showcase",
            blurb: "Real pictures and animations on the keys, generated by the app: see what your deck can show.",
            cat: 0,
            profile: profile("Showcase", None, None, showcase()),
        },
    ]
}

fn showcase() -> Vec<KeySlot> {
    let still = |logical: usize, file: &str, label: &str| KeySlot {
        logical,
        label: label.to_owned(),
        face: Face::Image,
        image: format!("example:{file}"),
        alt: None,
        press: vec![],
        release: vec![],
    };
    let motion = |logical: usize, file: &str, label: &str, fps: u32| KeySlot {
        logical,
        label: label.to_owned(),
        face: Face::Motion {
            fps,
            fit: streamdock_model::Fit::Cover,
        },
        image: format!("example:{file}"),
        alt: None,
        press: vec![],
        release: vec![],
    };
    vec![
        still(0, "sunset-lake.png", "Sunset"),
        still(1, "synthwave-grid.png", "Neon"),
        still(2, "aurora.png", "Aurora"),
        still(3, "amber-geometry.png", "Amber"),
        motion(5, "color-wheel-10f.gif", "Wheel", 30),
        motion(6, "pulse-dot-30f.gif", "Pulse", 30),
        icon(
            10,
            "game/crossed-swords",
            IconStyle::Arcane,
            RED,
            "Arcane",
            vec![],
        ),
        icon(
            11,
            "game/radar-sweep",
            IconStyle::Tactical,
            OLIVE,
            "Tactical",
            vec![],
        ),
        icon(12, "sparkles", IconStyle::Plain, BLUE, "Plain", vec![]),
        widget(15, WidgetKind::Clock, "", "Clock"),
    ]
}

/// Draw every icon face of a profile and resolve the picture files it refers to, so it can be
/// sent to the daemon. Faces that need no file (widgets) are left alone.
pub fn prepare(profile: &mut Profile) -> Result<(), String> {
    let mut examples: Option<Vec<std::path::PathBuf>> = None;
    for slot in &mut profile.keys {
        let label = slot.label.clone();
        resolve(&mut slot.face, &mut slot.image, &label, &mut examples)?;
        if let Some(alt) = &mut slot.alt {
            let label = alt.label.clone();
            resolve(&mut alt.face, &mut alt.image, &label, &mut examples)?;
        }
    }
    Ok(())
}

fn resolve(
    face: &mut Face,
    image: &mut String,
    label: &str,
    examples: &mut Option<Vec<std::path::PathBuf>>,
) -> Result<(), String> {
    match face {
        Face::Icon { name, style, tone } => {
            if crate::icons::svg(name).is_none() {
                return Err(format!("unknown icon {name:?}"));
            }
            let path = assets::bake_icon(name, *style, ui::tone_rgb(tone), label)
                .ok_or_else(|| format!("could not draw {name:?}"))?;
            *image = path.to_string_lossy().into_owned();
        }
        Face::Image | Face::Motion { .. } => {
            if let Some(file) = image.strip_prefix("example:") {
                if examples.is_none() {
                    *examples = Some(
                        crate::examples::write_examples(&assets::assets_dir().join("examples"))
                            .map_err(|e| format!("cannot write the example files: {e}"))?,
                    );
                }
                let src = examples
                    .as_ref()
                    .and_then(|list| {
                        list.iter()
                            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(file))
                    })
                    .ok_or_else(|| format!("no example named {file}"))?;
                *image = match face {
                    Face::Image => assets::bake_still(src, streamdock_model::Fit::Cover)?
                        .to_string_lossy()
                        .into_owned(),
                    _ => assets::import(src, "motion")
                        .map_err(|e| e.to_string())?
                        .to_string_lossy()
                        .into_owned(),
                };
            }
        }
        Face::Widget { .. } => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_names_real_icons_and_valid_actions() {
        for preset in all() {
            for slot in &preset.profile.keys {
                if let Face::Icon { name, .. } = &slot.face {
                    assert!(
                        crate::icons::svg(name).is_some(),
                        "{}: key {} uses unknown icon {name}",
                        preset.name,
                        slot.logical + 1
                    );
                }
                if let Some(AltFace {
                    face: Face::Icon { name, .. },
                    ..
                }) = &slot.alt
                {
                    assert!(
                        crate::icons::svg(name).is_some(),
                        "{}: alt icon {name}",
                        preset.name
                    );
                }
                for action in slot.press.iter().chain(&slot.release) {
                    streamdock_actions::validate(action).unwrap_or_else(|e| {
                        panic!("{} key {}: {e}", preset.name, slot.logical + 1)
                    });
                }
                assert!(slot.logical < streamdock_core::MODEL_293SV3.key_count());
            }
        }
    }

    #[test]
    fn game_presets_obey_their_own_rule() {
        for preset in all().into_iter().filter(|p| p.profile.policy.is_some()) {
            for slot in &preset.profile.keys {
                let presses = slot
                    .press
                    .iter()
                    .filter(|a| !matches!(a, Action::KeyUp { .. }))
                    .count();
                assert!(
                    presses <= 1,
                    "{} key {} sends {presses} inputs",
                    preset.name,
                    slot.logical + 1
                );
                assert!(!slot
                    .press
                    .iter()
                    .chain(&slot.release)
                    .any(|a| matches!(a, Action::Wait { .. } | Action::SwitchProfile { .. })));
            }
        }
    }
}
