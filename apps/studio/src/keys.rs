//! Turning keyboard events into the key names and modifiers a hotkey step stores.

use streamdock_model::Modifier;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// A key combination as the daemon understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub key: String,
    pub modifiers: Vec<Modifier>,
}

impl Chord {
    /// `Ctrl + Alt + K`.
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = self
            .modifiers
            .iter()
            .map(|m| match m {
                Modifier::Control => "Ctrl",
                Modifier::Shift => "Shift",
                Modifier::Alt => "Alt",
                Modifier::Meta => "Win",
            })
            .map(str::to_owned)
            .collect();
        parts.push(pretty(&self.key));
        parts.join(" + ")
    }
}

fn pretty(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Modifiers held right now, in a fixed order.
pub fn modifiers(state: ModifiersState) -> Vec<Modifier> {
    let mut out = Vec::new();
    if state.control_key() {
        out.push(Modifier::Control);
    }
    if state.alt_key() {
        out.push(Modifier::Alt);
    }
    if state.shift_key() {
        out.push(Modifier::Shift);
    }
    if state.super_key() {
        out.push(Modifier::Meta);
    }
    out
}

/// The chord for a key press, or `None` for a bare modifier or a key the daemon cannot send.
pub fn chord(key: &Key, state: ModifiersState) -> Option<Chord> {
    let name = match key {
        Key::Named(named) => match named {
            NamedKey::Enter => "enter",
            NamedKey::Tab => "tab",
            NamedKey::Space => "space",
            NamedKey::Backspace => "backspace",
            NamedKey::Delete => "delete",
            NamedKey::Insert => "insert",
            NamedKey::Home => "home",
            NamedKey::End => "end",
            NamedKey::PageUp => "pageup",
            NamedKey::PageDown => "pagedown",
            NamedKey::ArrowUp => "up",
            NamedKey::ArrowDown => "down",
            NamedKey::ArrowLeft => "left",
            NamedKey::ArrowRight => "right",
            NamedKey::F1 => "f1",
            NamedKey::F2 => "f2",
            NamedKey::F3 => "f3",
            NamedKey::F4 => "f4",
            NamedKey::F5 => "f5",
            NamedKey::F6 => "f6",
            NamedKey::F7 => "f7",
            NamedKey::F8 => "f8",
            NamedKey::F9 => "f9",
            NamedKey::F10 => "f10",
            NamedKey::F11 => "f11",
            NamedKey::F12 => "f12",
            _ => return None,
        }
        .to_owned(),
        Key::Character(text) => {
            let mut chars = text.chars();
            let (Some(only), None) = (chars.next(), chars.next()) else {
                return None;
            };
            if !only.is_ascii_alphanumeric() {
                return None;
            }
            only.to_ascii_lowercase().to_string()
        }
        _ => return None,
    };
    Some(Chord {
        key: name,
        modifiers: modifiers(state),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_with_modifiers_becomes_a_labelled_chord() {
        let mut state = ModifiersState::empty();
        state |= ModifiersState::CONTROL | ModifiersState::ALT;
        let c = chord(&Key::Character("k".into()), state).expect("chord");
        assert_eq!(c.key, "k");
        assert_eq!(c.label(), "Ctrl + Alt + K");
    }

    #[test]
    fn function_keys_and_named_keys_map_and_bare_modifiers_do_not() {
        let none = ModifiersState::empty();
        assert_eq!(
            chord(&Key::Named(NamedKey::F8), none).map(|c| c.key),
            Some("f8".to_owned())
        );
        assert_eq!(
            chord(&Key::Named(NamedKey::Enter), none).map(|c| c.key),
            Some("enter".to_owned())
        );
        assert!(chord(&Key::Named(NamedKey::Shift), none).is_none());
        assert!(chord(&Key::Character("€".into()), none).is_none());
    }
}
