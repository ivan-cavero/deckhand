//! Everything `PutProfile` checks before it touches the config.
//!
//! Messages name the key (as the panel numbers them for a person: 1 to 18) and the
//! step, so an editor can show them next to the thing that is wrong.

use std::collections::BTreeMap;
use std::path::Path;

use streamdock_actions::{Action, Modifier};
use streamdock_core::MODEL_293SV3;
use streamdock_model::config::MAX_FPS;
use streamdock_model::{Face, KeySlot, Policy, Profile};

use crate::looks::{key_size, media_fit, resolve};

/// What a profile is checked against.
pub struct Context<'a> {
    /// Config directory, which relative image paths are relative to.
    pub dir: &'a Path,
    /// The profiles that exist now.
    pub existing: &'a BTreeMap<String, Profile>,
    /// The name the editor loaded it under, so a rename is not a duplicate.
    pub previous: Option<&'a str>,
}

/// Check a whole profile.
///
/// # Errors
///
/// The first problem found, worded for a person.
pub fn profile(profile: &Profile, context: &Context<'_>) -> Result<(), String> {
    let name = profile.name.trim();
    if name.is_empty() {
        return Err("a profile needs a name".to_owned());
    }
    if context.existing.contains_key(name) && context.previous != Some(name) {
        return Err(format!("a profile named {name:?} already exists"));
    }
    if let Some(rule) = &profile.rule {
        let rule = rule.trim();
        if rule.is_empty() || rule.contains(['\\', '/']) {
            return Err(format!(
                "the app rule {rule:?} must be an executable name such as Wow.exe, not a path"
            ));
        }
    }
    if profile.brightness > 100 {
        return Err(format!(
            "brightness is {}; it must be 0 to 100",
            profile.brightness
        ));
    }
    let mut seen = Vec::new();
    for slot in &profile.keys {
        let key = slot.logical + 1;
        if slot.logical >= MODEL_293SV3.key_count() {
            return Err(format!(
                "key {key} does not exist; the panel has {} keys",
                MODEL_293SV3.key_count()
            ));
        }
        if seen.contains(&slot.logical) {
            return Err(format!("key {key} is assigned twice"));
        }
        seen.push(slot.logical);
        face(context.dir, slot.logical, &slot.face, &slot.image)
            .map_err(|error| format!("key {key}: {error}"))?;
        if let Some(alt) = &slot.alt {
            face(context.dir, slot.logical, &alt.face, &alt.image)
                .map_err(|error| format!("key {key} second state: {error}"))?;
        }
        for (label, chain) in [("press", &slot.press), ("release", &slot.release)] {
            for (index, action) in chain.iter().enumerate() {
                streamdock_actions::validate(action)
                    .map_err(|error| format!("key {key}, {label} step {}: {error}", index + 1))?;
            }
        }
    }
    if profile.policy == Some(Policy::OneInputPerPress) {
        for slot in &profile.keys {
            one_input_per_press(slot)?;
        }
    }
    Ok(())
}

/// A face's file must exist and be readable; a motion file must decode.
fn face(dir: &Path, logical: usize, face: &Face, image: &str) -> Result<(), String> {
    match face {
        Face::Widget { .. } => Ok(()),
        Face::Image | Face::Icon { .. } => {
            let path = existing_file(dir, image)?;
            // Only the header is read: a corrupt body shows up when it is painted.
            image::ImageReader::open(&path)
                .and_then(image::ImageReader::with_guessed_format)
                .map_err(|error| format!("{}: {error}", path.display()))?
                .into_dimensions()
                .map(|_| ())
                .map_err(|error| format!("{} is not a usable image: {error}", path.display()))
        }
        Face::Motion { fps, fit } => {
            if !(1..=MAX_FPS).contains(fps) {
                return Err(format!("fps is {fps}; it must be 1 to {MAX_FPS}"));
            }
            let path = existing_file(dir, image)?;
            let size = key_size(logical)?;
            streamdock_media::load(&path, size, media_fit(*fit))
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
    }
}

fn existing_file(dir: &Path, path: &str) -> Result<std::path::PathBuf, String> {
    if path.trim().is_empty() {
        return Err("it has no image file".to_owned());
    }
    let resolved = resolve(dir, path);
    if resolved.is_file() {
        Ok(resolved)
    } else {
        Err(format!("the file {} does not exist", resolved.display()))
    }
}

fn same_key(a: &(&str, &[Modifier]), b: &(&str, &[Modifier])) -> bool {
    a.0.eq_ignore_ascii_case(b.0)
        && a.1.len() == b.1.len()
        && a.1.iter().all(|modifier| b.1.contains(modifier))
}

/// A game that limits automation: one press sends one input.
///
/// Waits, repeated hotkeys and profile switches are refused (they would send more than
/// one input from one press). `KeyDown` and its matching `KeyUp` count as one input
/// held, which is how push to talk works. The release chain may only let go of what the
/// press chain pressed.
///
/// # Errors
///
/// A message naming the key, the chain and the step.
pub fn one_input_per_press(slot: &KeySlot) -> Result<(), String> {
    let key = slot.logical + 1;
    let mut inputs = 0_u32;
    let mut open: Vec<(&str, &[Modifier])> = Vec::new();
    for (index, action) in slot.press.iter().enumerate() {
        let step = index + 1;
        let refuse = |why: &str| {
            Err(format!(
                "key {key}, press step {step}: {why} (profile policy: one input per press)"
            ))
        };
        match action {
            Action::Wait { .. } => return refuse("a Wait is not allowed"),
            Action::SwitchProfile { .. } => return refuse("a profile switch is not allowed"),
            Action::Hotkey { repeat, .. } if *repeat > 1 => {
                return refuse(&format!(
                    "a hotkey repeated {repeat} times sends {repeat} inputs"
                ));
            }
            Action::Hotkey { .. }
            | Action::TypeText { .. }
            | Action::Launch { .. }
            | Action::Url { .. }
            | Action::Media { .. } => inputs += 1,
            Action::KeyDown { key, modifiers } => {
                inputs += 1;
                open.push((key, modifiers));
            }
            Action::KeyUp { key, modifiers } => {
                let this = (key.as_str(), modifiers.as_slice());
                if let Some(position) = open.iter().position(|held| same_key(held, &this)) {
                    // The pair is one input held and released.
                    open.remove(position);
                } else {
                    inputs += 1;
                }
            }
        }
        if inputs > 1 {
            return refuse("it sends a second input; a press may send exactly one");
        }
    }
    for (index, action) in slot.release.iter().enumerate() {
        let step = index + 1;
        let allowed = match action {
            Action::KeyUp { key, modifiers } => {
                let this = (key.as_str(), modifiers.as_slice());
                open.iter().any(|held| same_key(held, &this))
            }
            _ => false,
        };
        if !allowed {
            return Err(format!(
                "key {key}, release step {step}: only the KeyUp of a key the press chain holds is allowed \
                 (profile policy: one input per press)"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use streamdock_actions::MediaKey;

    use super::*;

    fn slot(press: Vec<Action>, release: Vec<Action>) -> KeySlot {
        let mut slot = KeySlot::still(2, "x.png");
        slot.press = press;
        slot.release = release;
        slot
    }

    fn hotkey(repeat: u8) -> Action {
        Action::Hotkey {
            key: "f1".into(),
            modifiers: vec![],
            repeat,
        }
    }

    fn down() -> Action {
        Action::KeyDown {
            key: "v".into(),
            modifiers: vec![],
        }
    }

    fn up() -> Action {
        Action::KeyUp {
            key: "V".into(),
            modifiers: vec![],
        }
    }

    #[test]
    fn one_input_is_fine_and_names_nothing() {
        for press in [
            vec![hotkey(1)],
            vec![Action::TypeText { text: "gg".into() }],
            vec![Action::Media {
                key: MediaKey::Mute,
            }],
            vec![],
        ] {
            assert!(one_input_per_press(&slot(press, vec![])).is_ok());
        }
    }

    #[test]
    fn waits_repeats_switches_and_second_inputs_are_refused_with_the_step() {
        let wait = one_input_per_press(&slot(vec![hotkey(1), Action::Wait { millis: 10 }], vec![]))
            .expect_err("wait");
        assert!(
            wait.contains("key 3") && wait.contains("press step 2"),
            "{wait}"
        );

        let repeat = one_input_per_press(&slot(vec![hotkey(3)], vec![])).expect_err("repeat");
        assert!(
            repeat.contains("press step 1") && repeat.contains("3 inputs"),
            "{repeat}"
        );

        let switch = one_input_per_press(&slot(
            vec![Action::SwitchProfile { name: "x".into() }],
            vec![],
        ))
        .expect_err("switch");
        assert!(switch.contains("profile switch"), "{switch}");

        let two = one_input_per_press(&slot(vec![hotkey(1), hotkey(1)], vec![])).expect_err("two");
        assert!(
            two.contains("press step 2") && two.contains("second input"),
            "{two}"
        );
    }

    #[test]
    fn push_to_talk_is_one_input_held() {
        assert!(one_input_per_press(&slot(vec![down()], vec![up()])).is_ok());
        assert!(
            one_input_per_press(&slot(vec![down(), up()], vec![])).is_ok(),
            "a pair in one chain is one input"
        );
        let stray = one_input_per_press(&slot(vec![down()], vec![hotkey(1)])).expect_err("stray");
        assert!(stray.contains("release step 1"), "{stray}");
        let wrong_key = Action::KeyUp {
            key: "b".into(),
            modifiers: vec![],
        };
        assert!(one_input_per_press(&slot(vec![down()], vec![wrong_key])).is_err());
        assert!(
            one_input_per_press(&slot(vec![down(), down()], vec![])).is_err(),
            "two presses are two inputs"
        );
    }
}
