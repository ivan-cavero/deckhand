//! The resident process behind Stream Dock Studio.
//!
//! The deck belongs to this process, not to a window: it paints profiles, plays
//! animated keys, runs key actions, follows the foreground application and
//! reconnects after a replug whether or not a UI is open. The UI is one of
//! several clients of the socket in `streamdock-ipc`.

// `unsafe` is confined to `sys` (two small Win32 calls); everything else is safe.
#![deny(unsafe_code)]

use std::sync::OnceLock;
use std::time::Instant;

pub mod autoswitch;
pub mod bootlogo;
pub mod chains;
pub mod clock;
pub mod engine;
pub mod link;
pub mod looks;
pub mod scheduler;
pub mod server;
pub mod supervisor;
#[allow(unsafe_code)] // The Win32 calls need it; every block says why it is sound.
pub mod sys;
pub mod validate;

#[cfg(test)]
mod testutil;

/// When the process started, so the first paint can report how long it took.
pub static STARTED: OnceLock<Instant> = OnceLock::new();
