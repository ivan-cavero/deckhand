//! The real Windows executor: input injection and `ShellExecuteW`.
//!
//! `windows` crate calls are `unsafe`, so the crate-level `deny(unsafe_code)` is
//! relaxed here only, and every block states why it is sound.

#![cfg(all(feature = "win32", target_os = "windows"))]
#![allow(unsafe_code)]

use std::thread::sleep;
use std::time::Duration;

use crate::{virtual_key, Action, ActionError, Executor, MediaKey, Modifier};

/// Performs actions on this Windows desktop.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsExecutor;

impl Executor for WindowsExecutor {
    fn perform(&self, action: &Action) -> Result<(), ActionError> {
        match action {
            Action::Launch { path, arguments } => launch(path, arguments),
            Action::Url { url } => launch(url, &[]),
            Action::Hotkey {
                key,
                modifiers,
                repeat,
            } => hotkey(key, modifiers, *repeat),
            Action::TypeText { text } => type_text(text),
            Action::Media { key } => media(*key),
            Action::Wait { millis } => {
                sleep(Duration::from_millis(*millis));
                Ok(())
            }
            Action::KeyDown { key, modifiers } => key_edge(key, modifiers, false),
            Action::KeyUp { key, modifiers } => key_edge(key, modifiers, true),
            // Switching profiles is the daemon's business; reaching an executor is a bug in the caller.
            Action::SwitchProfile { .. } => Err(ActionError::Platform(
                "a profile switch is handled by the daemon".to_owned(),
            )),
        }
    }
}

mod win {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
        VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
    };

    /// Send a batch of keyboard inputs.
    ///
    /// `SendInput` reads `inputs.len()` records from the slice and writes
    /// nothing back; the slice is stack-owned and fully initialised, so the
    /// read is in bounds.
    pub fn send(inputs: &[INPUT]) -> Result<(), String> {
        if inputs.is_empty() {
            return Ok(());
        }
        // SAFETY: `inputs` is a live, initialised slice; `SendInput` only reads
        // it, and `cbsize` is the size of one element as the API requires.
        // `size_of::<INPUT>()` is a small constant that always fits `i32`.
        let size = i32::try_from(std::mem::size_of::<INPUT>()).unwrap_or(i32::MAX);
        let sent = unsafe { SendInput(inputs, size) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err(format!(
                "SendInput accepted {sent} of {} events (blocked by UIPI?)",
                inputs.len()
            ))
        }
    }

    /// One virtual-key record.
    pub const fn key(code: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(code),
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// One Unicode character record, for text that is not on the keyboard.
    pub const fn unicode(unit: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: if up {
                        KEYBD_EVENT_FLAGS(KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0)
                    } else {
                        KEYEVENTF_UNICODE
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Virtual-key code for a media key.
    pub const fn media_code(key: super::MediaKey) -> VIRTUAL_KEY {
        match key {
            super::MediaKey::PlayPause => VK_MEDIA_PLAY_PAUSE,
            super::MediaKey::Next => VK_MEDIA_NEXT_TRACK,
            super::MediaKey::Previous => VK_MEDIA_PREV_TRACK,
            super::MediaKey::Stop => VK_MEDIA_STOP,
            super::MediaKey::Mute => VK_VOLUME_MUTE,
            super::MediaKey::VolumeUp => VK_VOLUME_UP,
            super::MediaKey::VolumeDown => VK_VOLUME_DOWN,
        }
    }
}

/// Start a program or open a document through the shell.
fn launch(path: &str, arguments: &[String]) -> Result<(), ActionError> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let mut full = path.to_owned();
    if !arguments.is_empty() {
        full.push(' ');
        full.push_str(&arguments.join(" "));
    }
    let wide: Vec<u16> = full.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is NUL-terminated and lives for the call. The other
    // handles are null, which ShellExecuteW documents as valid for the
    // file/parameters/directory arguments.
    let result = unsafe {
        ShellExecuteW(
            None,
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR(wide.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports failure as a value below or equal to 32.
    let code = result.0 as usize;
    if code <= 32 {
        Err(ActionError::Platform(format!(
            "ShellExecuteW failed with code {code} for {path:?}"
        )))
    } else {
        Ok(())
    }
}

/// Send a key combination `repeat` times.
fn hotkey(key: &str, modifiers: &[Modifier], repeat: u8) -> Result<(), ActionError> {
    let code = virtual_key(key)?;
    for _ in 0..repeat {
        let mut inputs = Vec::with_capacity(modifiers.len() * 2 + 2);
        for modifier in modifiers {
            inputs.push(win::key(modifier_code(*modifier), false));
        }
        inputs.push(win::key(code, false));
        inputs.push(win::key(code, true));
        for modifier in modifiers.iter().rev() {
            inputs.push(win::key(modifier_code(*modifier), true));
        }
        win::send(&inputs).map_err(ActionError::Platform)?;
        // A gap between repeats, otherwise a double-press reads as one hold.
        if repeat > 1 {
            sleep(Duration::from_millis(40));
        }
    }
    Ok(())
}

/// Press (`up == false`) or release a key and its modifiers, without the other half.
fn key_edge(key: &str, modifiers: &[Modifier], up: bool) -> Result<(), ActionError> {
    let code = virtual_key(key)?;
    let mut inputs = Vec::with_capacity(modifiers.len() + 1);
    if up {
        inputs.push(win::key(code, true));
        for modifier in modifiers.iter().rev() {
            inputs.push(win::key(modifier_code(*modifier), true));
        }
    } else {
        for modifier in modifiers {
            inputs.push(win::key(modifier_code(*modifier), false));
        }
        inputs.push(win::key(code, false));
    }
    win::send(&inputs).map_err(ActionError::Platform)
}

const fn modifier_code(modifier: Modifier) -> u16 {
    match modifier {
        // VK_CONTROL, VK_SHIFT, VK_MENU (Alt), VK_LWIN.
        Modifier::Control => 0x11,
        Modifier::Shift => 0x10,
        Modifier::Alt => 0x12,
        Modifier::Meta => 0x5B,
    }
}

/// Type text as Unicode, so it works regardless of the keyboard layout.
fn type_text(text: &str) -> Result<(), ActionError> {
    let mut inputs = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        inputs.push(win::unicode(unit, false));
        inputs.push(win::unicode(unit, true));
    }
    win::send(&inputs).map_err(ActionError::Platform)
}

fn media(key: MediaKey) -> Result<(), ActionError> {
    let code = win::media_code(key);
    let inputs = [win::key(code.0, false), win::key(code.0, true)];
    win::send(&inputs).map_err(ActionError::Platform)
}
