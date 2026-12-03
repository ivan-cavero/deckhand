//! What a key press does.
//!
//! The crate separates two things on purpose:
//!
//! * **Decoding** an action from configuration - pure, tested, no I/O.
//! * **Performing** it - behind a [`Executor`] trait, so tests assert on what
//!   would happen instead of actually typing into the machine.
//!
//! The real executor is Windows-only (input injection and `ShellExecuteW`);
//! everything above it is portable and testable anywhere.

// `unsafe` is confined to `windows_exec`: the Windows calls need it and are
// annotated there. Everything else stays safe, and the deny below catches any
// stray block outside that module.
#![deny(unsafe_code)]

#[cfg(all(feature = "win32", target_os = "windows"))]
mod windows_exec;

#[cfg(all(feature = "win32", target_os = "windows"))]
pub use windows_exec::WindowsExecutor;

use serde::{Deserialize, Serialize};

/// Virtual-key name to Windows virtual-key code, for the keys a deck action is
/// likely to need. Extending this table is a one-line change.
const VIRTUAL_KEYS: &[(&str, u16)] = &[
    ("enter", 0x0D),
    ("return", 0x0D),
    ("tab", 0x09),
    ("escape", 0x1B),
    ("esc", 0x1B),
    ("space", 0x20),
    ("backspace", 0x08),
    ("delete", 0x2E),
    ("insert", 0x2D),
    ("home", 0x24),
    ("end", 0x23),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("up", 0x26),
    ("down", 0x28),
    ("left", 0x25),
    ("right", 0x27),
    ("f1", 0x70),
    ("f2", 0x71),
    ("f3", 0x72),
    ("f4", 0x73),
    ("f5", 0x74),
    ("f6", 0x75),
    ("f7", 0x76),
    ("f8", 0x77),
    ("f9", 0x78),
    ("f10", 0x79),
    ("f11", 0x7A),
    ("f12", 0x7B),
];

/// Modifier bits, matching the Windows flag layout so the conversion is free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modifier {
    Control,
    Shift,
    Alt,
    /// The Windows key.
    Meta,
}

/// One step of a key's action chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    /// Start a program or open a document, with optional arguments.
    Launch {
        path: String,
        #[serde(default)]
        arguments: Vec<String>,
    },
    /// Open a URL in the default browser.
    Url { url: String },
    /// Send a key combination, optionally repeating it.
    Hotkey {
        key: String,
        #[serde(default)]
        modifiers: Vec<Modifier>,
        #[serde(default = "one")]
        repeat: u8,
    },
    /// Type text into the focused window.
    TypeText { text: String },
    /// Press a media key.
    Media { key: MediaKey },
    /// Wait, so a chain can settle between steps.
    Wait { millis: u64 },
    /// Press a key (and modifiers) and keep it down until a matching `KeyUp` (push to talk).
    KeyDown {
        key: String,
        #[serde(default)]
        modifiers: Vec<Modifier>,
    },
    /// Release a key pressed by `KeyDown`.
    KeyUp {
        key: String,
        #[serde(default)]
        modifiers: Vec<Modifier>,
    },
    /// Make another profile the active one. Handled by the daemon, not by an executor.
    SwitchProfile { name: String },
}

const fn one() -> u8 {
    1
}

/// Media keys the panel can send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKey {
    PlayPause,
    Next,
    Previous,
    Stop,
    Mute,
    VolumeUp,
    VolumeDown,
}

/// Problems an action can have before it is ever performed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ActionError {
    /// A profile switch with no profile named.
    #[error("a profile switch needs a profile name")]
    EmptyProfileName,
    /// The key name is not in [`VIRTUAL_KEYS`].
    #[error("unknown key {0:?}; add it to VIRTUAL_KEYS")]
    UnknownKey(String),
    /// A hotkey with no key is meaningless.
    #[error("a hotkey needs a key")]
    EmptyHotkey,
    /// A URL that does not parse would be handed to the shell anyway, which is
    /// how a typo becomes a browser search instead of the intended page.
    #[error("invalid url {url:?}: {reason}")]
    InvalidUrl { url: String, reason: String },
    /// A launch with no path cannot start anything.
    #[error("a launch needs a path")]
    EmptyLaunch,
    /// The platform refused the operation.
    #[error("the platform rejected the action: {0}")]
    Platform(String),
    /// Repeat counts are clamped to something a person can perceive.
    #[error("repeat must be 1..=50, got {0}")]
    InvalidRepeat(u8),
}

/// Perform an action. Tests implement this to record intent.
pub trait Executor {
    /// Run one action.
    ///
    /// # Errors
    ///
    /// Returns [`ActionError::Platform`] when the OS rejects the operation.
    fn perform(&self, action: &Action) -> Result<(), ActionError>;
}

/// Decode a key name such as `"enter"` or `"a"` into a virtual-key code.
///
/// # Errors
///
/// Returns [`ActionError::UnknownKey`] for a name that is neither a single
/// printable character nor present in [`VIRTUAL_KEYS`].
pub fn virtual_key(name: &str) -> Result<u16, ActionError> {
    let lower = name.to_ascii_lowercase();
    if let Some((_, code)) = VIRTUAL_KEYS.iter().find(|(key, _)| *key == lower) {
        return Ok(*code);
    }
    let mut chars = lower.chars();
    if let (Some(single), None) = (chars.next(), chars.next()) {
        // Letters and digits use their uppercase ASCII code as the virtual key.
        if single.is_ascii_alphanumeric() {
            let code = u16::from(single.to_ascii_uppercase() as u8);
            return Ok(code);
        }
    }
    Err(ActionError::UnknownKey(name.to_owned()))
}

/// Check an action before performing it.
///
/// # Errors
///
/// Returns the first structural problem: unknown key, empty launch or hotkey,
/// unparsable URL, or an out-of-range repeat count.
pub fn validate(action: &Action) -> Result<(), ActionError> {
    match action {
        Action::Launch { path, .. } => {
            if path.trim().is_empty() {
                Err(ActionError::EmptyLaunch)
            } else {
                Ok(())
            }
        }
        Action::Url { url } => match url::Url::parse(url) {
            Ok(parsed) if parsed.scheme().is_empty() => Err(ActionError::InvalidUrl {
                url: url.clone(),
                reason: "missing scheme".to_owned(),
            }),
            Ok(_) => Ok(()),
            Err(error) => Err(ActionError::InvalidUrl {
                url: url.clone(),
                reason: error.to_string(),
            }),
        },
        Action::Hotkey {
            key,
            modifiers,
            repeat,
        } => {
            if key.trim().is_empty() {
                return Err(ActionError::EmptyHotkey);
            }
            if !(1..=50).contains(repeat) {
                return Err(ActionError::InvalidRepeat(*repeat));
            }
            virtual_key(key).map(|_| ()).inspect(|()| {
                debug_assert!(!modifiers.contains(&Modifier::Meta) || modifiers.len() > 1);
            })
        }
        Action::KeyDown { key, .. } | Action::KeyUp { key, .. } => {
            if key.trim().is_empty() {
                return Err(ActionError::EmptyHotkey);
            }
            virtual_key(key).map(|_| ())
        }
        Action::SwitchProfile { name } => {
            if name.trim().is_empty() {
                Err(ActionError::EmptyProfileName)
            } else {
                Ok(())
            }
        }
        Action::TypeText { .. } | Action::Media { .. } | Action::Wait { .. } => Ok(()),
    }
}

/// Run a chain of actions, stopping at the first failure.
///
/// A failing step is reported with its index so the UI can point at the step
/// the user configured rather than the whole chain.
///
/// # Errors
///
/// Returns `(index, error)` for the first action that fails validation or
/// execution.
pub fn run_chain(actions: &[Action], executor: &dyn Executor) -> Result<(), (usize, ActionError)> {
    for (index, action) in actions.iter().enumerate() {
        validate(action).map_err(|error| (index, error))?;
        executor.perform(action).map_err(|error| (index, error))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        seen: RefCell<Vec<Action>>,
        fail_at: Option<usize>,
    }

    impl Executor for Recorder {
        fn perform(&self, action: &Action) -> Result<(), ActionError> {
            let index = self.seen.borrow().len();
            self.seen.borrow_mut().push(action.clone());
            if Some(index) == self.fail_at {
                return Err(ActionError::Platform("boom".to_owned()));
            }
            Ok(())
        }
    }

    #[test]
    fn common_key_names_resolve_to_virtual_keys() {
        assert_eq!(virtual_key("enter"), Ok(0x0D));
        assert_eq!(virtual_key("ENTER"), Ok(0x0D));
        assert_eq!(virtual_key("f5"), Ok(0x74));
        assert_eq!(virtual_key("a"), Ok(0x41));
        assert_eq!(virtual_key("7"), Ok(0x37));
        assert_eq!(
            virtual_key("nope"),
            Err(ActionError::UnknownKey("nope".to_owned()))
        );
    }

    #[test]
    fn a_bad_url_is_rejected_before_the_shell_sees_it() {
        let action = Action::Url {
            url: "not a url".to_owned(),
        };
        assert!(validate(&action).is_err());
        let action = Action::Url {
            url: "https://example.com/a".to_owned(),
        };
        assert!(validate(&action).is_ok());
    }

    #[test]
    fn empty_launches_and_hotkeys_are_rejected() {
        assert_eq!(
            validate(&Action::Launch {
                path: "  ".to_owned(),
                arguments: Vec::new()
            }),
            Err(ActionError::EmptyLaunch)
        );
        assert_eq!(
            validate(&Action::Hotkey {
                key: String::new(),
                modifiers: vec![Modifier::Control],
                repeat: 1
            }),
            Err(ActionError::EmptyHotkey)
        );
    }

    #[test]
    fn repeat_counts_are_bounded() {
        for repeat in [0, 51] {
            assert!(matches!(
                validate(&Action::Hotkey {
                    key: "enter".to_owned(),
                    modifiers: Vec::new(),
                    repeat,
                }),
                Err(ActionError::InvalidRepeat(_))
            ));
        }
    }

    #[test]
    fn a_chain_runs_in_order_and_stops_at_the_failing_step() {
        let chain = vec![
            Action::Launch {
                path: "notepad.exe".to_owned(),
                arguments: Vec::new(),
            },
            Action::Wait { millis: 500 },
            Action::TypeText {
                text: "hello".to_owned(),
            },
        ];
        let recorder = Recorder::default();
        assert!(run_chain(&chain, &recorder).is_ok());
        assert_eq!(recorder.seen.borrow().len(), 3);

        let failing = Recorder {
            fail_at: Some(1),
            ..Recorder::default()
        };
        assert_eq!(
            run_chain(&chain, &failing),
            Err((1, ActionError::Platform("boom".to_owned())))
        );
        assert_eq!(failing.seen.borrow().len(), 2, "it stopped at the failure");
    }

    #[test]
    fn a_chain_reports_the_index_of_an_invalid_step() {
        let chain = vec![
            Action::Wait { millis: 0 },
            Action::Url {
                url: "no-scheme".to_owned(),
            },
        ];
        let recorder = Recorder::default();
        let result = run_chain(&chain, &recorder);
        assert!(matches!(result, Err((1, ActionError::InvalidUrl { .. }))));
        assert_eq!(recorder.seen.borrow().len(), 1);
    }
}
